use crate::{
    agent::{Chat, Project},
    workspace,
};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::fs;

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

pub(crate) fn write_journal(
    project: &Project,
    chat_id: &str,
    turn_idx: usize,
    entries: &[AppliedChange],
    committed: bool,
) -> Result<()> {
    fs::create_dir_all(&project.data).context("Не удалось записать журнал транзакции")?;
    let value = json!({"chat": chat_id, "turn": turn_idx, "committed": committed, "entries": entries.iter().map(|e| json!({"step": e.step, "path": e.path, "before": e.before, "after": e.after})).collect::<Vec<_>>()});
    let path = journal_path(project, chat_id, turn_idx);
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
    fs::rename(&tmp, &path).context("Не удалось сохранить журнал транзакции")?;
    Ok(())
}

/// Restore project files from journals left by crashed autonomous
/// turns. Committed journals are simply discarded; uncommitted ones
/// are rolled back entry by entry (CAS-checked) and removed only
/// when every entry is clean. After each restored entry the journal
/// is rewritten with the remaining entries, so a crash mid-recovery
/// resumes instead of redoing finished work. Returns restored
/// entry count.
pub(crate) fn recover_transactions(project: &Project) -> usize {
    let Ok(entries) = fs::read_dir(&project.data) else {
        return 0;
    };
    let mut restored = 0;
    for entry in entries.flatten() {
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
        if journal["committed"].as_bool() == Some(true) {
            let _ = fs::remove_file(&path);
            continue;
        }
        let Some(list) = journal["entries"].as_array() else {
            continue;
        };
        let chat_id = journal["chat"].as_str().unwrap_or_default().to_string();
        let turn_idx = journal["turn"].as_u64().unwrap_or_default() as usize;
        let mut remaining: Vec<Value> = list.clone();
        let mut clean = true;
        for idx in (0..remaining.len()).rev() {
            let e = remaining[idx].clone();
            let Some(step) = e["step"].as_str().map(str::to_string) else {
                clean = false;
                continue;
            };
            let change = workspace::Change {
                path: e["path"].as_str().unwrap_or_default().to_string(),
                before: e["before"].as_str().map(str::to_string),
                after: e["after"].as_str().unwrap_or_default().to_string(),
            };
            let exists = match project.root.join(&change.path).symlink_metadata() {
                Ok(_) => true,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
                Err(_) => {
                    clean = false;
                    continue;
                }
            };
            let cur = if exists {
                match workspace::read(&project.root, &change.path) {
                    Ok(c) => Some(c),
                    Err(_) => {
                        clean = false;
                        continue;
                    }
                }
            } else {
                None
            };
            let done = match (&change.before, &cur) {
                (Some(b), Some(c)) if b == c => true,
                (None, None) => true,
                _ => change.apply(&project.root, true).is_ok(),
            };
            if !done {
                clean = false;
                continue;
            }
            restored += 1;
            let mut mark_failed = false;
            if let Ok(mut chat) = project.get(&chat_id) {
                for s in chat.turns.iter_mut().flat_map(|t| &mut t.steps) {
                    if s["id"] == step {
                        s["state"] = json!("undone");
                    }
                }
                chat.undo.remove(&step);
                mark_failed = project.save(&chat).is_err();
            }
            if mark_failed {
                // The chat could not be persisted: keep this entry
                // in the journal so the next recovery retries the
                // marking (the file restore itself is idempotent).
                clean = false;
                break;
            }
            remaining.remove(idx);
            // Persist progress: rewrite the journal with only the
            // entries not yet restored. A remaining entry without a
            // "step" string cannot be represented by write_journal;
            // keep the original journal then (its restored entries
            // are idempotent via the CAS check above).
            let remaining_changes: Option<Vec<AppliedChange>> = remaining
                .iter()
                .map(|e| {
                    e["step"].as_str().map(|step| AppliedChange {
                        step: step.to_string(),
                        path: e["path"].as_str().unwrap_or_default().to_string(),
                        before: e["before"].as_str().map(str::to_string),
                        after: e["after"].as_str().unwrap_or_default().to_string(),
                    })
                })
                .collect();
            if let Some(remaining_changes) = remaining_changes
                && write_journal(project, &chat_id, turn_idx, &remaining_changes, false).is_err()
            {
                clean = false;
                break;
            }
        }
        if clean {
            let _ = fs::remove_file(&path);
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
}
