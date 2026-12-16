use crate::{
    agent::{Chat, Project},
    workspace,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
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

#[cfg(test)]
std::thread_local! {
    static FAIL_MARKER_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The new complete value is visible at its destination, but a power
/// failure could still undo the rename. Callers must not treat it as absent.
#[derive(Debug)]
pub(crate) struct JournalSyncUncertain(anyhow::Error);

impl std::fmt::Display for JournalSyncUncertain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
impl std::error::Error for JournalSyncUncertain {}

#[cfg(test)]
std::thread_local! {
    pub(crate) static FAIL_PUBLISHED_JOURNAL_SYNC: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

pub(crate) fn sync_journal_parent(path: &Path) -> Result<()> {
    #[cfg(test)]
    if FAIL_PUBLISHED_JOURNAL_SYNC.with(|flag| flag.replace(false)) {
        anyhow::bail!("simulated post-rename directory sync error");
    }
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        let d = fs::File::open(parent).context("Не удалось синхронизировать журнал транзакции")?;
        d.sync_all()
            .context("Не удалось синхронизировать журнал транзакции")?;
    }
    Ok(())
}

pub(crate) fn write_atomic_json(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("Не удалось записать журнал транзакции")?;
    }
    // Atomic replace: a crash mid-write must not corrupt the
    // previous good journal.
    let tmp = path.with_extension("json.tmp");
    {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options
            .open(&tmp)
            .context("Не удалось записать журнал транзакции")?;
        use std::io::Write as _;
        f.write_all(value.to_string().as_bytes())
            .context("Не удалось записать журнал транзакции")?;
        f.sync_all()
            .context("Не удалось синхронизировать журнал транзакции")?;
    }
    fs::rename(tmp, path).context("Не удалось сохранить журнал транзакции")?;
    #[cfg(test)]
    if value["committed"] == true && FAIL_MARKER_SYNC.with(|flag| flag.replace(false)) {
        anyhow::bail!("simulated post-rename directory sync error");
    }
    sync_journal_parent(path).map_err(|error| JournalSyncUncertain(error).into())
}

/// Canonical changeset identity: sha256 over lines sorted by path,
/// each line is path, NUL, before, NUL, after, LF with an absent
/// before encoded as NUL+ABSENT.
fn changeset_sha(entries: &[AppliedChange]) -> String {
    let mut sorted: Vec<&AppliedChange> = entries.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    let mut canonical = String::new();
    for e in sorted {
        canonical.push_str(&e.path);
        canonical.push('\0');
        canonical.push_str(e.before.as_deref().unwrap_or("\0ABSENT"));
        canonical.push('\0');
        canonical.push_str(&e.after);
        canonical.push('\n');
    }
    format!("{:x}", Sha256::digest(canonical.as_bytes()))
}

/// Collapse repeated edits, preserving the initial base and final bytes.
pub(crate) fn reviewed_sha(applied: &[AppliedChange]) -> String {
    let mut by_path = std::collections::BTreeMap::new();
    for e in applied {
        let row = by_path.entry(&e.path).or_insert_with(|| e.clone());
        row.after.clone_from(&e.after);
    }
    changeset_sha(
        &by_path
            .into_values()
            .filter(|e| e.before.as_ref() != Some(&e.after))
            .collect::<Vec<_>>(),
    )
}

/// Recompute the changeset identity from parsed journal entries
/// (same canonicalization; a null before/after encodes as
/// NUL+ABSENT). None on any malformed entry (treated as mismatch).
fn changeset_sha_of_values(entries: &[Value]) -> Option<String> {
    fn opt(v: &Value) -> Option<&str> {
        match v {
            Value::String(s) => Some(s.as_str()),
            Value::Null => Some("\0ABSENT"),
            _ => None,
        }
    }
    let mut rows: Vec<(&str, &str, &str)> = Vec::with_capacity(entries.len());
    for e in entries {
        rows.push((
            e.get("path")?.as_str()?,
            opt(e.get("before")?)?,
            opt(e.get("after")?)?,
        ));
    }
    rows.sort_by(|a, b| a.0.cmp(b.0));
    let mut canonical = String::new();
    for (path, before, after) in rows {
        canonical.push_str(path);
        canonical.push('\0');
        canonical.push_str(before);
        canonical.push('\0');
        canonical.push_str(after);
        canonical.push('\n');
    }
    Some(format!("{:x}", Sha256::digest(canonical.as_bytes())))
}

pub(crate) fn write_journal(
    project: &Project,
    chat_id: &str,
    turn_idx: usize,
    entries: &[AppliedChange],
    committed: bool,
    changeset_sha: Option<&str>,
) -> Result<()> {
    let mut value = json!({"kind":RecoveryKind::FilesystemRecovery,"chat": chat_id, "turn": turn_idx, "committed": committed, "entries": entries.iter().map(|e| json!({"step": e.step, "path": e.path, "before": e.before, "after": e.after})).collect::<Vec<_>>()});
    if !entries.is_empty() && entries.iter().all(|e| e.step.is_empty()) {
        value["phase"] = json!("applying");
    }
    if let Some(sha) = changeset_sha {
        value["changeset_sha"] = json!(sha);
    }
    bind_turn(project, chat_id, turn_idx, &mut value);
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

fn shadow_files(files: Vec<String>) -> Vec<String> {
    // Generated/vendor trees are never copied into the shadow even
    // when the project has no .gitignore for them: they are rebuildable
    // artifacts, not source the agent should edit.
    const SHADOW_SKIP: &[&str] = &[
        "library",
        "temp",
        "logs",
        "obj",
        "bin",
        ".git",
        "node_modules",
        "target",
        ".next",
        "deriveddata",
        "pods",
        ".gradle",
        "__pycache__",
        ".venv",
        "venv",
    ];
    files
        .into_iter()
        .filter(|f| {
            let mut parts = f.split('/');
            let first = parts.next().unwrap_or("");
            if f.contains('/') && matches!(first.to_ascii_lowercase().as_str(), "build" | "dist") {
                return false;
            }
            !f.split('/')
                .any(|c| SHADOW_SKIP.contains(&c.to_ascii_lowercase().as_str()))
        })
        .collect()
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
    let files = workspace::index(&project.root).await?;
    let files = shadow_files(files);
    ensure!(
        files.len() <= 50_000,
        "Проект слишком большой для изолированной копии: {} файлов (лимит 50000). Добавьте исключения в .gitignore (Library/, Temp/, node_modules/) или откройте подпроект поменьше.",
        files.len()
    );
    let _ = fs::remove_dir_all(&base);
    let _ = fs::remove_dir_all(&orig_base);
    fs::create_dir_all(&base)?;
    fs::create_dir_all(&orig_base)?;
    // Single read per file: the same bytes go to both the shadow
    // copy and the baseline copy, so an external edit between the
    // two writes can never make baseline != shadow.
    let copy_result = (|| -> Result<()> {
        let mut total: u64 = 0;
        for f in &files {
            let mut handle = workspace::open_file(&project.root, f)?;
            // Fail fast on the declared size before copying; the
            // streamed byte count is rechecked below.
            let meta = handle.metadata()?;
            let declared = meta.len();
            ensure!(
                total
                    .checked_add(declared)
                    .is_some_and(|t| t <= 16 * 1024 * 1024 * 1024),
                "Проект слишком большой для изолированной копии: больше 16 ГиБ после исключений. Добавьте генерируемые каталоги в .gitignore."
            );
            #[cfg(unix)]
            let exec = {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o111 != 0
            };
            let dst = base.join(f);
            if let Some(p) = dst.parent() {
                fs::create_dir_all(p)?;
            }
            let odst = orig_base.join(f);
            if let Some(p) = odst.parent() {
                fs::create_dir_all(p)?;
            }
            let mut d1 = fs::File::create(&dst)?;
            let mut d2 = fs::File::create(&odst)?;
            let mut copied: u64 = 0;
            let mut buf = [0u8; 262_144];
            loop {
                use std::io::{Read as _, Write as _};
                let n = handle.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                d1.write_all(&buf[..n])?;
                d2.write_all(&buf[..n])?;
                copied += n as u64;
            }
            ensure!(
                copied == declared,
                "Файл изменился во время копирования: {f}"
            );
            total += copied;
            #[cfg(unix)]
            if exec {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o755));
            }
        }
        Ok(())
    })();
    if let Err(e) = copy_result {
        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&orig_base);
        return Err(e);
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
    RecoveryRequired(String),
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
            ApplyError::RecoveryRequired(m) => write!(f, "Recovery required · {m}"),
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
    expected: &str,
    strict: bool,
) -> std::result::Result<(), ApplyError> {
    no_pending_journals(project)?;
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
    // Consume this exact vector below, never reopen shadow files after the check.
    if changeset_sha(&entries) != expected {
        return Err(ApplyError::Conflict(
            "Changeset changed since review".into(),
        ));
    }
    faultpoint("before-apply");
    if strict && !entries.is_empty() {
        let files = shadow_files(workspace::index(&project.root).await?);
        if files != workspace::index(base).await? {
            return Err(ApplyError::Conflict(
                "Project file list changed during Lab verification".into(),
            ));
        }
        for path in files {
            if !files_equal(&project.root.join(&path), &base.join(&path)) {
                return Err(ApplyError::Conflict(path));
            }
        }
    }
    let mut wal: Vec<AppliedChange> = Vec::new();
    let mut done: Vec<AppliedChange> = Vec::new();
    for (i, e) in entries.into_iter().enumerate() {
        wal.push(e.clone());
        // Identity of the journal as written now: a crash here
        // leaves exactly this prefix, and recovery recomputes the
        // sha over the entries present in the journal.
        let wal_sha = changeset_sha(&wal);
        if let Err(jerr) = write_journal(project, chat_id, turn_idx, &wal, false, Some(&wal_sha)) {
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
    let changeset_sha = changeset_sha(&wal);
    if let Err(jerr) = write_journal(project, chat_id, turn_idx, &wal, true, Some(&changeset_sha)) {
        // The rename may have landed before a parent-dir sync
        // failure: if the journal on disk already says committed,
        // preserve it for recovery without reporting durable success.
        let on_disk_committed = fs::read_to_string(journal_path(project, chat_id, turn_idx))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .is_some_and(|v| v["committed"].as_bool() == Some(true));
        if on_disk_committed {
            return Err(ApplyError::RecoveryRequired(jerr.to_string()));
        } else {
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
    }
    faultpoint("after-mark");
    Ok(())
}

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

#[derive(serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum RecoveryKind {
    MetadataRecovery,
    FilesystemRecovery,
}

fn bind_turn(project: &Project, id: &str, idx: usize, journal: &mut Value) {
    if let Ok(chat) = project.get(id)
        && let Some(turn) = chat.turns.get(idx)
        && !turn.turn_id.is_empty()
    {
        journal["turn_id"] = json!(turn.turn_id);
    }
}

/// Unresolved evidence is retained. Only reads and configuration may
/// continue until the project can be recovered.
pub(crate) fn ready(project: &Project) -> Result<()> {
    check_pending(project, true)
}
pub(crate) fn no_pending_journals(project: &Project) -> Result<()> {
    check_pending(project, false)
}
fn check_pending(project: &Project, check_shadows: bool) -> Result<()> {
    if !project.data.try_exists()? {
        return Ok(());
    }
    for entry in fs::read_dir(&project.data)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if check_shadows && name == "worktrees" {
            ensure!(
                fs::read_dir(entry.path())?.next().is_none(),
                "Unresolved task workspace. Reopen this project to retry recovery."
            );
        }
        if name.starts_with("txn-") && name.ends_with(".json") {
            let data = fs::read(entry.path())?;
            let journal: Value = serde_json::from_slice(&data).context(
                "Damaged transaction journal. Keep a backup and repair the journal before editing.",
            )?;
            ensure!(
                journal["phase"] != "recovery_metadata_pending",
                "Chat recovery pending. Reopen the project to retry."
            );
            anyhow::bail!(
                "Project recovery required. Check file conflicts and reopen the project before editing."
            );
        }
    }
    Ok(())
}

fn pending_metadata(chat: &str, turn: usize) -> Value {
    json!({"kind":RecoveryKind::MetadataRecovery,"phase":"recovery_metadata_pending",
           "chat":chat,"turn":turn,"committed":false,"entries":[]})
}

// No access to project.root or file operations in this phase.
fn finish_recovery(
    project: &Project,
    id: &str,
    idx: usize,
    discard_writes: bool,
    bound_turn_id: Option<&str>,
) -> bool {
    let chat_path = project.data.join(format!("{id}.json"));
    let Ok(mut chat) = project.get(id) else {
        return chat_path
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    };
    let Some(turn) = chat.turns.get_mut(idx) else {
        // Stale index (compaction/corruption): keep the journal
        // rather than claiming durable recovery.
        return false;
    };
    if !matches!(
        turn.outcome.as_deref(),
        None | Some("partial" | "recovery_required")
    ) {
        // A previous save may have renamed the chat but failed its directory
        // sync. Retain the recovery journal until eligibility is durable.
        return !turn.recovered_for_resume || sync_journal_parent(&chat_path).is_ok();
    }
    if project.private.is_none() {
        turn.mark_recovered_for_resume(bound_turn_id);
    }
    if discard_writes {
        for step in &mut turn.steps {
            if matches!(step["kind"].as_str(), Some("write" | "edit")) && step["state"] == "ok" {
                if let Some(key) = step["id"].as_str() {
                    chat.undo.remove(key);
                }
                step["state"] = json!("undone");
            }
        }
    }
    turn.outcome = Some("rolled_back".into());
    let requires_sync = turn.recovered_for_resume;
    project.save(&chat).is_ok() && (!requires_sync || sync_journal_parent(&chat_path).is_ok())
}

/// Retry pending metadata without replaying a write. Uncommitted filesystem
/// journals are unwound in reverse order, persisting progress at each step.
pub(crate) fn recover_transactions(project: &Project) -> usize {
    // Collect shadow dir names before the wholesale removal below:
    // orphan dirs (crash before any journal) still need their turn
    // marked rolled_back so history does not claim phantom applies.
    let worktree_names: Vec<String> = fs::read_dir(project.data.join("worktrees"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    // Never remove the last reference to an orphan before the metadata
    // retry is on disk. A retry can never carry shadow undo bytes.
    for name in &worktree_names {
        let key = name.strip_suffix("-base").unwrap_or(name);
        let Some((id, idx)) = key.rsplit_once('-') else {
            continue;
        };
        let Ok(idx) = idx.parse::<usize>() else {
            continue;
        };
        if uuid::Uuid::parse_str(id).is_err() {
            // Pre-UUID worktrees cannot identify a persisted chat.
            let _ = fs::remove_dir_all(project.data.join("worktrees").join(name));
            continue;
        }
        let path = journal_path(project, id, idx);
        match path.try_exists() {
            Ok(true) => {}
            Ok(false) => {
                let mut marker = pending_metadata(id, idx);
                // Older builds could create a shadow before persisting any turn.
                if let Ok(chat) = project.get(id)
                    && idx == chat.turns.len()
                {
                    let _ = fs::remove_dir_all(project.data.join("worktrees").join(name));
                    continue;
                }
                bind_turn(project, id, idx, &mut marker);
                if write_atomic_json(&path, &marker).is_err() {
                    continue;
                }
            }
            Err(_) => continue,
        }
        let _ = fs::remove_dir_all(project.data.join("worktrees").join(name));
    }
    // Only remove an empty parent. Preserve unresolved orphans on I/O failure.
    let _ = fs::remove_dir(project.data.join("worktrees"));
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
        if journal.get("turn_id").is_some()
            && !project.get(&chat_id).is_ok_and(|chat| {
                chat.turns
                    .get(turn_idx)
                    .is_some_and(|t| !t.turn_id.is_empty() && journal["turn_id"] == t.turn_id)
            })
        {
            continue;
        }
        if journal["committed"].as_bool().is_none() || !journal["entries"].is_array() {
            continue;
        }
        if let Some(k) = journal.get("kind") {
            match serde_json::from_value::<RecoveryKind>(k.clone()) {
                Ok(RecoveryKind::MetadataRecovery) => {
                    if journal["phase"] == "recovery_metadata_pending"
                        && journal["committed"] == false
                        && journal["entries"] == json!([])
                        && ((journal.get("turn_id").is_none()
                            && project
                                .get(&chat_id)
                                .is_ok_and(|c| c.turns.len() == turn_idx))
                            || finish_recovery(
                                project,
                                &chat_id,
                                turn_idx,
                                true,
                                journal["turn_id"].as_str(),
                            ))
                    {
                        let _ = fs::remove_file(&path);
                    }
                    continue;
                }
                Ok(RecoveryKind::FilesystemRecovery) => {}
                Err(_) => continue,
            }
        }
        // Changeset identity: a journal whose changeset_sha does
        // not match the recomputed value is not clean in either
        // branch — keep it, do not delete it, do not set outcome.
        // Integrity check only (unkeyed sha, absent on legacy
        // journals), not forgery resistance.
        if let Some(sha) = journal.get("changeset_sha") {
            let verified = sha
                .as_str()
                .zip(journal["entries"].as_array())
                .and_then(|(expected, list)| {
                    changeset_sha_of_values(list).map(|actual| actual == expected)
                })
                .unwrap_or(false);
            if !verified {
                continue;
            }
        }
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
                Err(_) => {
                    // Only a truly absent chat file is durable
                    // (nothing to persist; a malformed filename id
                    // can have no file either). A present but
                    // unreadable/unparseable chat keeps the journal.
                    durable = match project
                        .data
                        .join(format!("{chat_id}.json"))
                        .symlink_metadata()
                    {
                        Ok(_) => false,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
                        Err(_) => false,
                    };
                }
                Ok(chat) => {
                    if let Ok(mut v) = serde_json::to_value(&chat) {
                        let needs_set = v
                            .get_mut("turns")
                            .and_then(Value::as_array_mut)
                            .and_then(|turns| turns.get_mut(turn_idx))
                            .map(|t| {
                                if t.get("outcome").is_none_or(Value::is_null)
                                    || t["outcome"] == "recovery_required"
                                {
                                    t["outcome"] = json!("completed");
                                    true
                                } else {
                                    false
                                }
                            });
                        match needs_set {
                            // Turn index out of range (stale journal):
                            // keep it rather than dropping recovery.
                            None => durable = false,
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
            let mut value = json!({"kind":RecoveryKind::FilesystemRecovery,"chat": chat_id, "turn": turn_idx, "committed": false, "entries": remaining});
            if is_commit {
                value["phase"] = json!("applying");
            }
            // Rebind the identity to the remaining entries: the
            // journal shrank, so the previous sha would no longer
            // verify on a rerun.
            if journal.get("changeset_sha").is_some()
                && let Some(sha) = changeset_sha_of_values(&remaining)
            {
                value["changeset_sha"] = json!(sha);
            }
            if remaining.is_empty() && is_commit {
                value = pending_metadata(&chat_id, turn_idx);
            }
            if let Some(id) = journal.get("turn_id") {
                value["turn_id"] = id.clone();
            }
            if write_atomic_json(&path, &value).is_err() {
                clean = false;
                break;
            }
        }
        if clean {
            faultpoint("recovery-metadata");
            if finish_recovery(
                project,
                &chat_id,
                turn_idx,
                is_commit,
                journal["turn_id"].as_str(),
            ) {
                let _ = fs::remove_file(&path);
            }
        }
    }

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

    #[tokio::test]
    async fn protected_apply_detects_unedited_file_drift() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("root");
        fs::create_dir(&root)?;
        fs::write(root.join("main.py"), "initial")?;
        fs::write(root.join("dep.py"), "old")?;
        let p = Project::new(root.canonicalize()?, tmp.path().join("profile"));
        let (shadow, base) = create_shadow(&p, "test", 0).await?;
        fs::write(shadow.join("main.py"), "next")?;
        let sha = reviewed_sha(&[AppliedChange {
            step: "1".into(),
            path: "main.py".into(),
            before: Some("initial".into()),
            after: "next".into(),
        }]);
        for drift in ["edit", "add", "delete"] {
            match drift {
                "edit" => fs::write(root.join("dep.py"), "new")?,
                "add" => {
                    fs::write(root.join("dep.py"), "old")?;
                    fs::write(root.join("extra.py"), "add")?;
                }
                _ => {
                    fs::remove_file(root.join("extra.py"))?;
                    fs::remove_file(root.join("dep.py"))?;
                }
            }
            assert!(matches!(
                apply_changeset(&p, &shadow, &base, "test", 0, &sha, true).await,
                Err(ApplyError::Conflict(_))
            ));
            assert_eq!(fs::read_to_string(root.join("main.py"))?, "initial");
            assert!(!journal_path(&p, "test", 0).exists());
        }
        Ok(())
    }

    #[test]
    fn mismatched_turn_cannot_inherit_pending_metadata() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let p = Project::new(tmp.path().to_owned(), tmp.path().join("profile"));
        let id = "22222222-2222-4222-8222-222222222222";
        fs::create_dir_all(&p.data)?;
        seed_chat(&p, id)?;
        let mut chat = p.get(id)?;
        chat.turns[0].turn_id = "current".into();
        p.save(&chat)?;
        // Legacy orphan created before a turn existed must never attach to
        // the next interactive request in this existing chat.
        write_atomic_json(&journal_path(&p, id, 1), &pending_metadata(id, 1))?;
        recover_transactions(&p);
        ready(&p)?;
        assert!(p.get(id)?.turns[0].outcome.is_none());
        let mut marker = pending_metadata(id, 0);
        marker["turn_id"] = json!("past");
        write_atomic_json(&journal_path(&p, id, 0), &marker)?;
        recover_transactions(&p);
        assert!(ready(&p).is_err());
        assert!(p.get(id)?.turns[0].outcome.is_none());
        Ok(())
    }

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
        let err = write_journal(&project, "chat1", 0, &entries, false, None)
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
        write_journal(&project, "chat1", 0, &entries, false, None)?;
        // Simulate a crash mid-recovery: the newest entry is already
        // restored and the journal holds only the remaining entry.
        Change {
            path: "a.txt".into(),
            before: Some("one".into()),
            after: "two".into(),
        }
        .apply(&root, true)?;
        write_journal(&project, "chat1", 0, &entries[..1], false, None)?;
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
        assert!(ready(&project).is_err());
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
        write_journal(&project, "chat1", 0, &entries, false, None)?;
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
        write_journal(&project, "chat1", 0, &entries, false, None)?;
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
        write_journal(&project, chat_id, 0, &entries, false, None)?;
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
        let orphan = project.data.join("worktrees").join("orphan-9");
        fs::create_dir_all(&orphan)?;
        assert_eq!(recover_transactions(&project), 2);
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "one");
        assert!(!root.join("b.txt").exists());
        assert!(!journal_path(&project, "chat1", 0).exists());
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

    #[tokio::test]
    async fn shadow_single_read_consistency() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        fs::create_dir_all(root.join("sub"))?;
        fs::write(root.join("a.txt"), "alpha")?;
        fs::write(root.join("sub/b.txt"), "beta")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::write(root.join("run.sh"), "#!/bin/sh\n")?;
            fs::set_permissions(root.join("run.sh"), fs::Permissions::from_mode(0o755))?;
        }
        let project = Project::new(root.clone(), d.path().join("data"));
        let (shadow, base) = create_shadow(&project, "chat1", 0).await?;
        for f in ["a.txt", "sub/b.txt"] {
            let original = fs::read(root.join(f))?;
            assert_eq!(fs::read(shadow.join(f))?, original);
            assert_eq!(fs::read(base.join(f))?, original);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(shadow.join("run.sh"))?.permissions().mode();
            assert_ne!(mode & 0o111, 0);
            assert_eq!(
                fs::read(shadow.join("run.sh"))?,
                fs::read(base.join("run.sh"))?
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn shadow_handles_many_files_and_skips_generated() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        for i in 0..5100 {
            fs::write(root.join(format!("f{i}.txt")), "x")?;
        }
        fs::create_dir_all(root.join("Library"))?;
        fs::write(root.join("Library/big.bin"), vec![0u8; 1024 * 1024])?;
        let project = Project::new(root.clone(), d.path().join("data"));
        let (shadow, _base) = create_shadow(&project, "big1", 0).await?;
        assert_eq!(fs::read(shadow.join("f5099.txt"))?, b"x");
        assert!(!shadow.join("Library/big.bin").exists());
        Ok(())
    }

    #[test]
    fn recovery_keeps_journal_with_wrong_changeset_sha() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        let wrong = "0".repeat(64);
        // Uncommitted: entry must not be reverted, journal kept.
        fs::write(root.join("a.txt"), "two")?;
        let journal = json!({"chat": "chat1", "turn": 0, "committed": false, "phase": "applying", "changeset_sha": wrong, "entries": [{"path": "a.txt", "before": "one", "after": "two"}]});
        fs::write(journal_path(&project, "chat1", 0), journal.to_string())?;
        // Committed: outcome must not be persisted, journal kept.
        let chat_id = "33333333-3333-4333-8333-333333333333";
        let chat = json!({"id": chat_id, "title": "t", "updated": 1, "turns": [{"prompt": "p", "model": "m", "mode": "agent", "files": [], "steps": [], "answer": "", "error": "", "elapsed": 0}], "undo": {}});
        fs::write(
            project.data.join(format!("{chat_id}.json")),
            chat.to_string(),
        )?;
        let journal2 = json!({"chat": chat_id, "turn": 0, "committed": true, "phase": "applying", "changeset_sha": wrong, "entries": [{"path": "a.txt", "before": "one", "after": "two"}]});
        fs::write(journal_path(&project, chat_id, 0), journal2.to_string())?;
        assert_eq!(recover_transactions(&project), 0);
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "two");
        assert!(ready(&project).is_err());
        assert!(journal_path(&project, "chat1", 0).exists());
        assert!(journal_path(&project, chat_id, 0).exists());
        let chat = project.get(chat_id)?;
        assert!(chat.turns[0].outcome.is_none());
        Ok(())
    }

    #[test]
    fn recovery_accepts_correct_changeset_sha() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        fs::write(root.join("a.txt"), "two")?;
        fs::write(root.join("b.txt"), "new")?;
        let entries = vec![
            AppliedChange {
                step: String::new(),
                path: "a.txt".into(),
                before: Some("one".into()),
                after: "two".into(),
            },
            AppliedChange {
                step: String::new(),
                path: "b.txt".into(),
                before: None,
                after: "new".into(),
            },
        ];
        let sha = changeset_sha(&entries);
        write_journal(&project, "chat1", 0, &entries, false, Some(&sha))?;
        let kept: Value =
            serde_json::from_str(&fs::read_to_string(journal_path(&project, "chat1", 0))?)?;
        assert_eq!(kept["changeset_sha"].as_str(), Some(sha.as_str()));
        assert_eq!(recover_transactions(&project), 2);
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "one");
        assert!(!root.join("b.txt").exists());
        assert!(!journal_path(&project, "chat1", 0).exists());
        Ok(())
    }

    #[test]
    fn recovery_reverts_prefix_wal_journal() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        // Crash mid-apply: only the first changeset entry was
        // applied and journaled (prefix WAL with its own sha).
        fs::write(root.join("a.txt"), "two")?;
        let wal = vec![AppliedChange {
            step: String::new(),
            path: "a.txt".into(),
            before: Some("one".into()),
            after: "two".into(),
        }];
        let sha = changeset_sha(&wal);
        write_journal(&project, "chat1", 0, &wal, false, Some(&sha))?;
        assert_eq!(recover_transactions(&project), 1);
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "one");
        assert!(!root.join("b.txt").exists());
        assert!(!journal_path(&project, "chat1", 0).exists());
        Ok(())
    }

    #[test]
    fn committed_journal_durable_only_when_chat_absent() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        let project = Project::new(root.clone(), d.path().join("data"));
        fs::create_dir_all(&project.data)?;
        let entry = |path: &str| json!([{"path": path, "before": "one", "after": "two"}]);
        // Chat file truly absent: durable, journal dropped.
        let absent_id = "44444444-4444-4444-8444-444444444444";
        let j1 = json!({"chat": absent_id, "turn": 0, "committed": true, "phase": "applying", "entries": entry("a.txt")});
        fs::write(journal_path(&project, absent_id, 0), j1.to_string())?;
        // Chat file present but unparseable: get fails, journal kept.
        let corrupt_id = "55555555-5555-4555-8555-555555555555";
        fs::write(project.data.join(format!("{corrupt_id}.json")), "not json")?;
        let j2 = json!({"chat": corrupt_id, "turn": 0, "committed": true, "phase": "applying", "entries": entry("a.txt")});
        fs::write(journal_path(&project, corrupt_id, 0), j2.to_string())?;
        assert_eq!(recover_transactions(&project), 0);
        assert!(!journal_path(&project, absent_id, 0).exists());
        assert!(journal_path(&project, corrupt_id, 0).exists());
        Ok(())
    }
    #[test]
    fn m21_empty_applying_journal_finishes_metadata() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = Project::new(dir.path().canonicalize()?, dir.path().join("profile"));
        fs::create_dir_all(&p.data)?;
        let id = "22222222-2222-4222-8222-222222222222";
        seed_chat(&p, id)?;
        fs::write(
            journal_path(&p, id, 0),
            r#"{"committed":false,"phase":"applying","entries":[]}"#,
        )?;
        assert_eq!(recover_transactions(&p), 0);
        assert_eq!(p.get(id)?.turns[0].outcome.as_deref(), Some("rolled_back"));
        assert!(p.get(id)?.undo.is_empty());
        Ok(())
    }

    fn seed_chat(p: &Project, id: &str) -> Result<()> {
        fs::write(p.data.join(format!("{id}.json")),json!({"id":id,"title":"t","updated":1,
          "turns":[{"prompt":"p","mode":"agent","model":"m","files":[],"steps":[{"id":"s","kind":"edit","state":"ok"}],"answer":"","error":"","elapsed":0}],
          "undo":{"s":{"path":"a.txt","before":"one","after":"two"}}}).to_string())?;
        Ok(())
    }

    #[test]
    fn m21_orphan_retry_never_reverts_user_content() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = Project::new(dir.path().canonicalize()?, dir.path().join("profile"));
        let id = "22222222-2222-4222-8222-222222222222";
        fs::create_dir_all(p.data.join(format!("worktrees/{id}-0")))?;
        fs::write(p.root.join("a.txt"), "two")?;
        seed_chat(&p, id)?;
        let chat = p.data.join(format!("{id}.json"));
        #[cfg(target_os = "macos")]
        assert!(
            std::process::Command::new("chflags")
                .arg("uchg")
                .arg(&chat)
                .status()?
                .success()
        );
        #[cfg(not(target_os = "macos"))]
        fs::write(&chat, "unreadable")?;
        recover_transactions(&p);
        #[cfg(target_os = "macos")]
        assert!(
            std::process::Command::new("chflags")
                .arg("nouchg")
                .arg(&chat)
                .status()?
                .success()
        );
        seed_chat(&p, id)?;
        recover_transactions(&p);
        assert_eq!(fs::read_to_string(p.root.join("a.txt"))?, "two");
        assert_eq!(p.get(id)?.turns[0].outcome.as_deref(), Some("rolled_back"));
        assert!(p.get(id)?.undo.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn m21_change_after_review_never_reaches_original() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("src");
        let base = dir.path().join("base");
        let shadow = dir.path().join("shadow");
        for d in [&root, &base, &shadow] {
            fs::create_dir(d)?;
            fs::write(d.join("a.txt"), "old")?;
        }
        let p = Project::new(root.canonicalize()?, dir.path().join("metadata"));
        let sha = reviewed_sha(&[AppliedChange {
            path: "a.txt".into(),
            step: "1".into(),
            before: Some("old".into()),
            after: "reviewed".into(),
        }]);
        fs::write(shadow.join("a.txt"), "different")?;
        assert!(matches!(
            apply_changeset(&p, &shadow, &base, "test", 0, &sha, true).await,
            Err(ApplyError::Conflict(_))
        ));
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "old");
        assert!(!journal_path(&p, "test", 0).exists());
        Ok(())
    }

    #[tokio::test]
    async fn sync_error_keeps_visible_commit_pending() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().join("project");
        let base = d.path().join("base");
        let shadow = d.path().join("candidate");
        for path in [&root, &base, &shadow] {
            fs::create_dir(path)?;
            fs::write(path.join("a.txt"), "one")?;
        }
        fs::write(shadow.join("a.txt"), "two")?;
        let p = Project::new(root.canonicalize()?, d.path().join("profile"));
        fs::create_dir_all(&p.data)?;
        let id = "22222222-2222-4222-8222-222222222222";
        seed_chat(&p, id)?;
        let sha = reviewed_sha(&[AppliedChange {
            step: "s".into(),
            path: "a.txt".into(),
            before: Some("one".into()),
            after: "two".into(),
        }]);
        FAIL_MARKER_SYNC.with(|flag| flag.set(true));
        let result = apply_changeset(&p, &shadow, &base, id, 0, &sha, true).await;
        assert!(
            matches!(result, Err(ApplyError::RecoveryRequired(_))),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "two");
        assert!(journal_path(&p, id, 0).exists());
        let mut chat = p.get(id)?;
        chat.turns[0].outcome = Some("recovery_required".into());
        p.save(&chat)?;
        recover_transactions(&p);
        assert_eq!(p.get(id)?.turns[0].outcome.as_deref(), Some("completed"));
        assert!(!journal_path(&p, id, 0).exists());
        assert_eq!(fs::read_to_string(root.join("a.txt"))?, "two");
        Ok(())
    }
}
