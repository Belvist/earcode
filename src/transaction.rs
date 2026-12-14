use crate::{
    agent::{Chat, Project},
    workspace,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// One applied file change within a turn, recorded in the turn's
/// transaction journal so a crashed autonomous turn can be rolled back.
#[derive(Clone)]
pub(crate) struct AppliedChange {
    pub(crate) step: String,
    pub(crate) path: String,
    pub(crate) before: Option<String>,
    pub(crate) after: String,
}

pub(crate) fn journal_path(
    project: &Project,
    chat_id: &str,
    turn_idx: usize,
) -> std::path::PathBuf {
    project.data.join(format!("txn-{chat_id}-{turn_idx}.json"))
}

fn write_atomic_json(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("Не удалось записать журнал транзакции")?;
    }
    // Atomic replace: a crash mid-write must not corrupt the
    // previous good journal.
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = fs::File::create(&tmp).context("Не удалось записать журнал транзакции")?;
        use std::io::Write as _;
        f.write_all(value.to_string().as_bytes())
            .context("Не удалось записать журнал транзакции")?;
        f.sync_all()
            .context("Не удалось синхронизировать журнал транзакции")?;
    }
    fs::rename(tmp, path).context("Не удалось сохранить журнал транзакции")?;
    #[cfg(unix)]
    if let Some(parent) = path.parent()
        && let Ok(d) = fs::File::open(parent)
    {
        let _ = d.sync_all();
    }
    Ok(())
}

pub(crate) fn write_journal(
    project: &Project,
    chat_id: &str,
    turn_idx: usize,
    entries: &[AppliedChange],
    committed: bool,
) -> Result<()> {
    let mut value = json!({"chat": chat_id, "turn": turn_idx, "committed": committed, "entries": entries.iter().map(|e| json!({"step": e.step, "path": e.path, "before": e.before, "after": e.after})).collect::<Vec<_>>()});
    if !entries.is_empty() && entries.iter().all(|e| e.step.is_empty()) {
        value["phase"] = json!("applying");
    }
    write_atomic_json(&journal_path(project, chat_id, turn_idx), &value)
}

#[derive(Clone)]
pub(crate) struct CommitEntry {
    pub(crate) path: String,
    pub(crate) before: Option<String>,
    pub(crate) after: Option<String>,
}

pub(crate) fn faultpoint(name: &str) {
    if std::env::var("EARAI_FAULTPOINT").ok().as_deref() == Some(name) {
        std::process::exit(137);
    }
}

/// Copy the project index into an isolated shadow tree for an
/// autonomous turn. Original files are never touched while the
/// agent works; the changeset is applied only on Completed.
pub(crate) async fn create_shadow(
    project: &Project,
    chat_id: &str,
    turn_idx: usize,
) -> Result<(PathBuf, PathBuf)> {
    let base = project
        .data
        .join("worktrees")
        .join(format!("{chat_id}-{turn_idx}"));
    let orig_base = project
        .data
        .join("worktrees")
        .join(format!("{chat_id}-{turn_idx}-base"));
    let _ = fs::remove_dir_all(&base);
    let _ = fs::remove_dir_all(&orig_base);
    fs::create_dir_all(&base)?;
    fs::create_dir_all(&orig_base)?;
    let files = workspace::index(&project.root).await?;
    let mut total: u64 = 0;
    for f in &files {
        let src = project.root.join(f);
        let meta = fs::metadata(&src)?;
        total += meta.len();
        ensure!(
            total <= 1024 * 1024 * 1024,
            "Проект слишком большой для изолированной копии"
        );
        let dst = base.join(f);
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p)?;
        }
        fs::copy(&src, &dst)?;
        let odst = orig_base.join(f);
        if let Some(p) = odst.parent() {
            fs::create_dir_all(p)?;
        }
        fs::copy(&src, &odst)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 != 0 {
                let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o755));
            }
        }
    }
    faultpoint("after-shadow");
    Ok((base, orig_base))
}

fn files_equal(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    let (Ok(mut fa), Ok(mut fb)) = (fs::File::open(a), fs::File::open(b)) else {
        return false;
    };
    let mut ba = [0u8; 262_144];
    let mut bb = [0u8; 262_144];
    loop {
        use std::io::Read as _;
        let (Ok(na), Ok(nb)) = (fa.read(&mut ba), fb.read(&mut bb)) else {
            return false;
        };
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            return true;
        }
    }
}

/// Apply the shadow changeset to the original project under a
/// write-ahead journal: each entry is persisted before its file is
/// touched, so a crash mid-apply is recoverable by
/// recover_transactions like any other journal.
/// Typed outcome of a changeset apply: clean conflict (nothing
/// applied), partial revert (journal retained for recovery), or a
/// plain failure with a clean revert.
#[derive(Debug)]
pub(crate) enum ApplyError {
    Conflict(String),
    Partial(String),
    Failed(anyhow::Error),
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApplyError::Conflict(p) => {
                write!(
                    f,
                    "Конфликт при применении изменений (файл изменён снаружи?): {p}"
                )
            }
            ApplyError::Partial(m) => {
                write!(f, "Применение изменений прервано и откачено частично: {m}")
            }
            ApplyError::Failed(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ApplyError {}

impl From<anyhow::Error> for ApplyError {
    fn from(e: anyhow::Error) -> Self {
        ApplyError::Failed(e)
    }
}

impl From<std::io::Error> for ApplyError {
    fn from(e: std::io::Error) -> Self {
        ApplyError::Failed(e.into())
    }
}

pub(crate) async fn apply_changeset(
    project: &Project,
    shadow: &Path,
    base: &Path,
    chat_id: &str,
    turn_idx: usize,
) -> std::result::Result<(), ApplyError> {
    let now_files = workspace::index(shadow).await?;
    let mut entries: Vec<AppliedChange> = Vec::new();
    for f in now_files {
        // Baseline is the shadow-creation copy, not the current
        // original: external edits made during the turn must
        // surface as CAS conflicts, not be silently overwritten.
        if files_equal(&shadow.join(&f), &base.join(&f)) {
            continue;
        }
        let shadow_bytes = fs::read(shadow.join(&f))?;
        let orig = fs::read(base.join(&f)).ok();
        let after = String::from_utf8(shadow_bytes).map_err(|_| ApplyError::Conflict(f.clone()))?;
        let before = match &orig {
            Some(b) => {
                Some(String::from_utf8(b.clone()).map_err(|_| ApplyError::Conflict(f.clone()))?)
            }
            None => None,
        };
        entries.push(AppliedChange {
            step: String::new(),
            path: f,
            before,
            after,
        });
    }
    faultpoint("before-apply");
    let mut wal: Vec<AppliedChange> = Vec::new();
    let mut done: Vec<AppliedChange> = Vec::new();
    for (i, e) in entries.into_iter().enumerate() {
        wal.push(e.clone());
        if let Err(jerr) = write_journal(project, chat_id, turn_idx, &wal, false) {
            let mut partial = false;
            for d in done.iter().rev() {
                let rev = workspace::Change {
                    path: d.path.clone(),
                    before: d.before.clone(),
                    after: d.after.clone(),
                };
                if rev.apply(&project.root, true).is_err() {
                    partial = true;
                }
            }
            if partial {
                return Err(ApplyError::Partial(format!(
                    "Журнал недоступен и откат частичный: {jerr}"
                )));
            }
            let _ = fs::remove_file(journal_path(project, chat_id, turn_idx));
            return Err(ApplyError::Failed(jerr));
        }
        let change = workspace::Change {
            path: e.path.clone(),
            before: e.before.clone(),
            after: e.after.clone(),
        };
        match change.apply(&project.root, false) {
            Ok(()) => {
                done.push(e);
                if i == 0 {
                    faultpoint("apply-mid");
                }
            }
            Err(err) => {
                let mut partial = false;
                for d in done.iter().rev() {
                    let rev = workspace::Change {
                        path: d.path.clone(),
                        before: d.before.clone(),
                        after: d.after.clone(),
                    };
                    if rev.apply(&project.root, true).is_err() {
                        partial = true;
                    }
                }
                if partial {
                    return Err(ApplyError::Partial(format!(
                        "Применение изменений прервано и откачено частично: {err}"
                    )));
                }
                let _ = fs::remove_file(journal_path(project, chat_id, turn_idx));
                return Err(ApplyError::Conflict(e.path.clone()));
            }
        }
    }
    faultpoint("after-apply");
    if let Err(jerr) = write_journal(project, chat_id, turn_idx, &wal, true) {
        let mut partial = false;
        for d in done.iter().rev() {
            let rev = workspace::Change {
                path: d.path.clone(),
                before: d.before.clone(),
                after: d.after.clone(),
            };
            if rev.apply(&project.root, true).is_err() {
                partial = true;
            }
        }
        if partial {
            return Err(ApplyError::Partial(format!(
                "Журнал недоступен и откат частичный: {jerr}"
            )));
        }
        let _ = fs::remove_file(journal_path(project, chat_id, turn_idx));
        return Err(ApplyError::Failed(
            jerr.context("Не удалось сохранить журнал транзакции"),
        ));
    }
    faultpoint("after-mark");
    Ok(())
}

/// Restore project files from journals left by crashed turns.
/// Committed journals: persist the final outcome (via raw Value,
/// decoupled from Turn fields), delete journal + shadow dir.
/// Uncommitted: revert entries reverse with tri-state logic,
/// persisting progress after each entry; handles both legacy
/// execution-phase entries (step + string after) and commit-phase
/// entries (phase "applying", after may be null). Orphan work-*
/// dirs (no journal) are removed. Returns restored entry count.
/// Apply one commit-phase entry (or revert it when reverse=true),
/// CAS-checking the expected current contents first.
fn apply_commit_entry(root: &Path, e: &CommitEntry, reverse: bool) -> Result<()> {
    let (before, after) = if reverse {
        (&e.after, &e.before)
    } else {
        (&e.before, &e.after)
    };
    let path = root.join(&e.path);
    match (before, after) {
        (None, Some(a)) => {
            ensure!(
                path.symlink_metadata().is_err(),
                "Файл уже существует: {}",
                e.path
            );
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            crate::workspace::atomic_write(&path, a.as_bytes())?;
            Ok(())
        }
        (Some(b), Some(a)) => {
            let change = crate::workspace::Change {
                path: e.path.clone(),
                before: Some(b.clone()),
                after: a.clone(),
            };
            change.apply(root, false)
        }
        (Some(b), None) => {
            let cur = fs::read_to_string(&path)?;
            ensure!(cur == *b, "Файл изменён снаружи: {}", e.path);
            fs::remove_file(&path)?;
            Ok(())
        }
        (None, None) => Ok(()),
    }
}

pub(crate) fn recover_transactions(project: &Project) -> usize {
    let _ = fs::remove_dir_all(project.data.join("worktrees"));
    let Ok(rd) = fs::read_dir(&project.data) else {
        return 0;
    };
    let dir_entries: Vec<fs::DirEntry> = rd.flatten().collect();

    let mut restored = 0;
    for entry in &dir_entries {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("txn-") || !name.ends_with(".json") {
            continue;
        }
        let path = entry.path();
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(journal) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        // Identity comes from the journal filename, not its
        // (possibly forged) content.
        let stem = name
            .strip_prefix("txn-")
            .and_then(|s| s.strip_suffix(".json"))
            .unwrap_or_default();
        let (chat_id, turn_idx) = match stem.rsplit_once('-') {
            Some((ch, t)) if t.parse::<usize>().is_ok() => (ch.to_string(), t.parse().unwrap()),
            _ => (
                journal["chat"].as_str().unwrap_or_default().to_string(),
                journal["turn"].as_u64().unwrap_or_default() as usize,
            ),
        };
        let work_dir = project.data.join(format!("work-{chat_id}-{turn_idx}"));
        if journal["committed"].as_bool() == Some(true) {
            // The change committed but the chat save may not have
            // happened: persist the final outcome before discarding
            // the journal so recovery never loses it. Done on the
            // raw Value to stay decoupled from Turn's fields. The
            // journal is dropped only once the outcome is durable
            // (already set, saved, no such turn, or no loadable
            // chat); a failed save keeps it for the next recovery.
            let mut durable = false;
            match project.get(&chat_id) {
                Err(_) => durable = true,
                Ok(chat) => {
                    if let Ok(mut v) = serde_json::to_value(&chat) {
                        let needs_set = v
                            .get_mut("turns")
                            .and_then(Value::as_array_mut)
                            .and_then(|turns| turns.get_mut(turn_idx))
                            .map(|t| {
                                if t.get("outcome").is_none_or(Value::is_null) {
                                    t["outcome"] = json!("completed");
                                    true
                                } else {
                                    false
                                }
                            });
                        match needs_set {
                            None => durable = true,
                            Some(false) => durable = true,
                            Some(true) => {
                                if let Ok(chat2) = serde_json::from_value::<Chat>(v) {
                                    durable = project.save(&chat2).is_ok();
                                }
                            }
                        }
                    }
                }
            }
            if durable {
                let _ = fs::remove_file(&path);
                let _ = fs::remove_dir_all(&work_dir);
            }
            continue;
        }
        let Some(list) = journal["entries"].as_array() else {
            continue;
        };
        let is_commit = journal["phase"].as_str() == Some("applying");
        let mut remaining: Vec<Value> = list.clone();
        let mut clean = true;
        for idx in (0..remaining.len()).rev() {
            let e = remaining[idx].clone();
            let Some(path_str) = e["path"].as_str().map(str::to_string) else {
                clean = false;
                continue;
            };
            let parse_opt = |key: &str| -> Option<Option<String>> {
                match e.get(key) {
                    Some(Value::String(s)) => Some(Some(s.clone())),
                    Some(Value::Null) => Some(None),
                    _ => None,
                }
            };
            let (Some(before), Some(after)) = (parse_opt("before"), parse_opt("after")) else {
                clean = false;
                continue;
            };
            if before.is_none() && after.is_none() {
                clean = false;
                continue;
            }
            let step: Option<String> = e["step"].as_str().map(str::to_string);
            if step.is_none() && !is_commit {
                clean = false;
                continue;
            }
            let exists = match project.root.join(&path_str).symlink_metadata() {
                Ok(_) => true,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
                Err(_) => {
                    clean = false;
                    continue;
                }
            };
            let cur: Option<String> = if exists {
                match workspace::read(&project.root, &path_str) {
                    Ok(c) => Some(c),
                    Err(_) => {
                        clean = false;
                        continue;
                    }
                }
            } else {
                None
            };
            // Recreating a deleted file (before=Some, after=None)
            // must not overwrite an externally created file.
            if before.is_some() && after.is_none() && cur.is_some() && cur != before {
                clean = false;
                continue;
            }
            let commit_entry = CommitEntry {
                path: path_str.clone(),
                before: before.clone(),
                after: after.clone(),
            };
            let done = if cur == before {
                true
            } else {
                apply_commit_entry(&project.root, &commit_entry, true).is_ok()
            };
            if !done {
                clean = false;
                continue;
            }
            restored += 1;
            faultpoint("recovery-mid");
            if let Some(step) = &step {
                let mut mark_failed = false;
                if let Ok(mut chat) = project.get(&chat_id) {
                    for s in chat.turns.iter_mut().flat_map(|t| &mut t.steps) {
                        if s["id"] == *step {
                            s["state"] = json!("undone");
                        }
                    }
                    chat.undo.remove(step);
                    mark_failed = project.save(&chat).is_err();
                }
                if mark_failed {
                    // The chat could not be persisted: keep this entry
                    // in the journal so the next recovery retries the
                    // marking (the file restore itself is idempotent).
                    clean = false;
                    break;
                }
            }
            remaining.remove(idx);
            // Persist progress: rewrite the journal with only the
            // entries not yet restored, preserving the raw entry
            // shape (execution- or commit-phase) and phase field.
            let mut value = json!({"chat": chat_id, "turn": turn_idx, "committed": false, "entries": remaining});
            if is_commit {
                value["phase"] = json!("applying");
            }
            if write_atomic_json(&path, &value).is_err() {
                clean = false;
                break;
            }
        }
        if clean {
            let mut durable = true;
            if (restored > 0 || !list.is_empty())
                && let Ok(mut chat) = project.get(&chat_id)
            {
                if let Some(turn) = chat.turns.get_mut(turn_idx) {
                    if is_commit {
                        let step_ids: Vec<String> = turn
                            .steps
                            .iter()
                            .filter(|s| {
                                matches!(s["kind"].as_str(), Some("write" | "edit"))
                                    && s["state"] == "ok"
                            })
                            .filter_map(|s| s["id"].as_str().map(str::to_string))
                            .collect();
                        for s in turn.steps.iter_mut() {
                            if matches!(s["kind"].as_str(), Some("write" | "edit"))
                                && s["state"] == "ok"
                            {
                                s["state"] = json!("undone");
                            }
                        }
                        for id in step_ids {
                            chat.undo.remove(&id);
                        }
                    }
                    if turn.outcome.is_none() {
                        turn.outcome = Some("rolled_back".into());
                    }
                }
                durable = project.save(&chat).is_ok();
            }
            if durable {
                let _ = fs::remove_file(&path);
                let _ = fs::remove_dir_all(&work_dir);
            }
        }
    }
    // Orphan shadow dirs were removed wholesale above; journals
    // referencing them have been processed (their contents live in
    // the journal entries, not the shadow copy).

    restored
}

/// Undo every change applied during this turn, newest first. Used when
/// an autonomous task fails partway: the project returns to its
/// pre-task state instead of keeping a half-applied changeset.
/// Files changed underneath us since (CAS mismatch) are left alone.
pub(crate) fn rollback_turn(project: &Project, chat: &mut Chat, applied: &[AppliedChange]) {
    for entry in applied.iter().rev() {
        let id = &entry.step;
        let ok = chat
            .undo
            .get(id)
            .is_some_and(|c| c.apply(&project.root, true).is_ok());
        if ok {
            chat.undo.remove(id);
            for s in chat.turns.iter_mut().flat_map(|t| &mut t.steps) {
                if s["id"] == *id {
                    s["state"] = json!("undone");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Change;

    #[test]
    fn journal_write_failure_is_reported() -> Result<()> {
        let d = tempfile::tempdir()?;
        // The data base is a regular file, so the per-project data
        // directory (base/<hash>) can never be created.
        let blocker = d.path().join("blocker");
        fs::write(&blocker, "not a directory")?;
        let project = Project::new(d.path().join("proj"), blocker);
        let entries = vec![AppliedChange {
            step: "s1".into(),
            path: "a.txt".into(),
            before: None,
            after: "one".into(),
        }];
        let err = write_journal(&project, "chat1", 0, &entries, false)
            .expect_err("journal write into a file-backed data dir must fail");
        assert!(
            format!("{err:#}").contains("Не удалось записать журнал транзакции"),
            "{err:#}"
        );
        Ok(())
    }

    #[test]
    fn recovery_progress_idempotent() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        fs::write(root.join("a.txt"), "two")?;
        // Chain: create "one", then edit to "two".
        let entries = vec![
            AppliedChange {
                step: "s1".into(),
                path: "a.txt".into(),
                before: None,
                after: "one".into(),
            },
            AppliedChange {
                step: "s2".into(),
                path: "a.txt".into(),
                before: Some("one".into()),
                after: "two".into(),
            },
        ];
        write_journal(&project, "chat1", 0, &entries, false)?;
        // Simulate a crash mid-recovery: the newest entry is already
        // restored and the journal holds only the remaining entry.
        Change {
            path: "a.txt".into(),
            before: Some("one".into()),
            after: "two".into(),
        }
        .apply(&root, true)?;
        write_journal(&project, "chat1", 0, &entries[..1], false)?;
        assert_eq!(recover_transactions(&project), 1);
        assert!(!root.join("a.txt").exists());
        assert!(!journal_path(&project, "chat1", 0).exists());
        Ok(())
    }

    #[test]
    fn recovery_keeps_journal_with_missing_step() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        fs::write(root.join("a.txt"), "two")?;
        let journal = json!({"chat": "chat1", "turn": 0, "committed": false, "entries": [{"path": "a.txt", "before": "one", "after": "two"}]});
        fs::write(journal_path(&project, "chat1", 0), journal.to_string())?;
        assert_eq!(recover_transactions(&project), 0);
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "two");
        assert!(journal_path(&project, "chat1", 0).exists());
        Ok(())
    }

    #[test]
    fn recovery_keeps_journal_on_metadata_error() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        // A regular file where a directory is expected: metadata on
        // blocker/inner.txt fails with ENOTDIR, not NotFound.
        fs::write(root.join("blocker"), "file")?;
        let entries = vec![AppliedChange {
            step: "s1".into(),
            path: "blocker/inner.txt".into(),
            before: Some("one".into()),
            after: "two".into(),
        }];
        write_journal(&project, "chat1", 0, &entries, false)?;
        assert_eq!(recover_transactions(&project), 0);
        assert!(journal_path(&project, "chat1", 0).exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn recovery_progress_write_failure_stops() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        fs::write(root.join("a.txt"), "two")?;
        let entries = vec![
            AppliedChange {
                step: "s1".into(),
                path: "a.txt".into(),
                before: None,
                after: "one".into(),
            },
            AppliedChange {
                step: "s2".into(),
                path: "a.txt".into(),
                before: Some("one".into()),
                after: "two".into(),
            },
        ];
        write_journal(&project, "chat1", 0, &entries, false)?;
        // Read-only data dir: the progress rewrite fails, recovery
        // stops after the first restored entry and keeps the journal.
        fs::set_permissions(&project.data, fs::Permissions::from_mode(0o500))?;
        let restored = recover_transactions(&project);
        fs::set_permissions(&project.data, fs::Permissions::from_mode(0o700))?;
        assert_eq!(restored, 1);
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "one");
        let kept: Value =
            serde_json::from_str(&fs::read_to_string(journal_path(&project, "chat1", 0))?)?;
        assert_eq!(kept["entries"].as_array().map(Vec::len), Some(2));
        // A later run resumes idempotently and finishes the chain.
        assert_eq!(recover_transactions(&project), 2);
        assert!(!root.join("a.txt").exists());
        assert!(!journal_path(&project, "chat1", 0).exists());
        Ok(())
    }

    #[cfg(all(unix, target_os = "macos"))]
    #[test]
    fn recovery_save_failure_keeps_entry() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        let chat_id = "11111111-1111-4111-8111-111111111111";
        // Seed a real persisted chat (its JSON shape is Chat's
        // serialization); recovery loads it via Project::get.
        let chat = json!({
            "id": chat_id,
            "title": "t",
            "updated": 1,
            "turns": [{
                "prompt": "p", "model": "m", "mode": "agent", "files": [],
                "steps": [
                    {"id": "s1", "kind": "write", "title": "a.txt", "state": "ok"},
                    {"id": "s2", "kind": "edit", "title": "a.txt", "state": "ok"},
                ],
                "answer": "", "error": "", "elapsed": 0,
            }],
            "undo": {
                "s1": {"path": "a.txt", "before": null, "after": "one"},
                "s2": {"path": "a.txt", "before": "one", "after": "two"},
            },
        });
        fs::write(
            project.data.join(format!("{chat_id}.json")),
            chat.to_string(),
        )?;
        fs::write(root.join("a.txt"), "two")?;
        let entries = vec![
            AppliedChange {
                step: "s1".into(),
                path: "a.txt".into(),
                before: None,
                after: "one".into(),
            },
            AppliedChange {
                step: "s2".into(),
                path: "a.txt".into(),
                before: Some("one".into()),
                after: "two".into(),
            },
        ];
        write_journal(&project, chat_id, 0, &entries, false)?;
        // Immutable chat file: get() reads it fine and the journal
        // rewrite (different filename in a writable dir) succeeds,
        // but save()'s rename onto the uchg file fails. Recovery
        // must stop and keep the entry in the journal for a retry.
        let chat_file = project.data.join(format!("{chat_id}.json"));
        let uchg = std::process::Command::new("chflags")
            .arg("uchg")
            .arg(&chat_file)
            .status()?;
        assert!(uchg.success());
        let restored = recover_transactions(&project);
        let nouchg = std::process::Command::new("chflags")
            .arg("nouchg")
            .arg(&chat_file)
            .status()?;
        assert!(nouchg.success());
        assert_eq!(restored, 1);
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "one");
        let kept: Value =
            serde_json::from_str(&fs::read_to_string(journal_path(&project, chat_id, 0))?)?;
        assert_eq!(kept["entries"].as_array().map(Vec::len), Some(2));
        let chat = project.get(chat_id)?;
        assert!(chat.undo.contains_key("s2"));
        assert_eq!(chat.turns[0].steps[1]["state"], "ok");
        // The next run persists the marking and finishes the chain.
        assert_eq!(recover_transactions(&project), 2);
        assert!(!root.join("a.txt").exists());
        assert!(!journal_path(&project, chat_id, 0).exists());
        let chat = project.get(chat_id)?;
        assert!(chat.undo.is_empty());
        assert_eq!(chat.turns[0].steps[0]["state"], "undone");
        assert_eq!(chat.turns[0].steps[1]["state"], "undone");
        Ok(())
    }

    #[test]
    fn recovery_reverts_committing_journal() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        // Crash mid-apply: first entry applied, second not yet.
        fs::write(root.join("a.txt"), "two")?;
        let journal = json!({"chat": "chat1", "turn": 0, "committed": false, "phase": "applying", "entries": [{"path": "a.txt", "before": "one", "after": "two"}, {"path": "b.txt", "before": null, "after": "new"}]});
        fs::write(journal_path(&project, "chat1", 0), journal.to_string())?;
        let work = project.data.join("work-chat1-0");
        fs::create_dir_all(&work)?;
        fs::write(work.join("a.txt"), "two")?;
        let orphan = project.data.join("worktrees").join("orphan-9");
        fs::create_dir_all(&orphan)?;
        assert_eq!(recover_transactions(&project), 2);
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "one");
        assert!(!root.join("b.txt").exists());
        assert!(!journal_path(&project, "chat1", 0).exists());
        assert!(!work.exists());
        assert!(!orphan.exists());
        Ok(())
    }

    #[test]
    fn committed_journal_persists_outcome() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        let chat_id = "22222222-2222-4222-8222-222222222222";
        let chat = json!({
            "id": chat_id, "title": "t", "updated": 1,
            "turns": [{"prompt": "p", "model": "m", "mode": "agent", "files": [], "steps": [], "answer": "", "error": "", "elapsed": 0}],
            "undo": {},
        });
        fs::write(
            project.data.join(format!("{chat_id}.json")),
            chat.to_string(),
        )?;
        let journal = json!({"chat": chat_id, "turn": 0, "committed": true, "phase": "applying", "entries": [{"path": "a.txt", "before": "one", "after": "two"}]});
        fs::write(journal_path(&project, chat_id, 0), journal.to_string())?;
        assert_eq!(recover_transactions(&project), 0);
        assert!(!journal_path(&project, chat_id, 0).exists());
        let chat = project.get(chat_id)?;
        assert_eq!(chat.turns[0].outcome.as_deref(), Some("completed"));
        Ok(())
    }

    #[test]
    fn recovery_commit_delete_entry_and_external_guard() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        // Applied delete (file absent): recreated from before.
        let journal = json!({"chat": "chat1", "turn": 0, "committed": false, "phase": "applying", "entries": [{"path": "a.txt", "before": "one", "after": null}]});
        fs::write(journal_path(&project, "chat1", 0), journal.to_string())?;
        // Not-applied delete with external recreation: kept, untouched.
        fs::write(root.join("b.txt"), "external")?;
        let journal2 = json!({"chat": "chat2", "turn": 0, "committed": false, "phase": "applying", "entries": [{"path": "b.txt", "before": "bee", "after": null}]});
        fs::write(journal_path(&project, "chat2", 0), journal2.to_string())?;
        assert_eq!(recover_transactions(&project), 1);
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "one");
        assert!(!journal_path(&project, "chat1", 0).exists());
        assert_eq!(fs::read_to_string(root.join("b.txt"))?, "external");
        assert!(journal_path(&project, "chat2", 0).exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn recovery_rejects_symlink_parent() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().join("proj");
        fs::create_dir_all(&root)?;
        let root = root.canonicalize()?;
        let outside = d.path().join("outside");
        fs::create_dir_all(&outside)?;
        fs::write(outside.join("evil.txt"), "safe")?;
        std::os::unix::fs::symlink(&outside, root.join("link"))?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        let journal = json!({"chat": "chat1", "turn": 0, "committed": false, "phase": "applying", "entries": [{"path": "link/evil.txt", "before": "orig", "after": "evil"}]});
        fs::write(journal_path(&project, "chat1", 0), journal.to_string())?;
        assert_eq!(recover_transactions(&project), 0);
        assert!(journal_path(&project, "chat1", 0).exists());
        assert_eq!(fs::read_to_string(outside.join("evil.txt"))?, "safe");
        Ok(())
    }
}
