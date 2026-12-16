//! Acknowledged owner Stop must survive a process crash before the chat
//! reaches its terminal save. This is separate from filesystem rollback.
use crate::{agent::Project, transaction};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{fs, path::PathBuf};
use uuid::Uuid;

type CancelSlot = Option<(String, tokio::sync::oneshot::Sender<()>)>;

pub(crate) enum Finalization {
    Stopped,
    Sealed { owner: bool },
}

/// Both helpers run while the caller holds the same turn cancellation lock.
pub(crate) fn seal(slot: &mut CancelSlot) -> Finalization {
    match slot.take() {
        Some((actor, _)) => Finalization::Sealed {
            owner: actor.is_empty(),
        },
        None => Finalization::Stopped,
    }
}

pub(crate) fn request_stop(slot: &mut CancelSlot, intent: Option<&StopIntent>) -> Result<bool> {
    let Some((_, sender)) = slot.as_ref() else {
        ensure!(intent.is_none(), "Task is already finalizing or stopped");
        return Ok(false);
    };
    ensure!(!sender.is_closed(), "Task is already finalizing or stopped");
    if let Some(intent) = intent {
        intent.record()?;
    }
    let (_, sender) = slot.take().unwrap();
    sender
        .send(())
        .map_err(|_| anyhow::anyhow!("Task is already finalizing or stopped"))?;
    Ok(true)
}

/// A complete marker is visible, but one of the parent-directory syncs
/// failed. Do not claim either a durable acknowledgement or that it vanished.
#[derive(Debug)]
struct StopSyncUncertain(anyhow::Error);

impl std::fmt::Display for StopSyncUncertain {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            fmt,
            "Stop marker is visible but its durability is uncertain; Stop was not acknowledged: {}",
            self.0
        )
    }
}

impl std::error::Error for StopSyncUncertain {}

pub(crate) struct StopIntent {
    chat: Uuid,
    pub(crate) turn: Uuid,
    path: PathBuf,
}

impl StopIntent {
    pub(crate) fn new(project: &Project, chat: Uuid, turn: Uuid) -> Self {
        Self {
            chat,
            turn,
            path: project.data.join(format!("stop-{chat}-{turn}.json")),
        }
    }

    pub(crate) fn record(&self) -> Result<()> {
        if let Err(error) = transaction::write_atomic_json(&self.path, &json!(true)) {
            if error.is::<transaction::JournalSyncUncertain>() {
                return Err(StopSyncUncertain(error).into());
            }
            return Err(error).context("Could not save Stop");
        }
        // A Stop can precede the first chat save and create both dirs.
        // Sync their directory entries as well as the marker's own.
        for dir in self.path.ancestors().skip(1).take(2) {
            transaction::sync_journal_parent(dir).map_err(StopSyncUncertain)?;
        }
        Ok(())
    }

    pub(crate) fn recorded(&self) -> std::io::Result<bool> {
        self.path.try_exists()
    }

    pub(crate) fn suppresses_resume(project: &Project, chat: &str, turn: &str) -> bool {
        let (Ok(chat), Ok(turn)) = (Uuid::parse_str(chat), Uuid::parse_str(turn)) else {
            return false; // Legacy identifiers cannot name a Stop marker.
        };
        Self::new(project, chat, turn).recorded().unwrap_or(true)
    }

    /// Call only after the corresponding terminal chat save, under the
    /// same cancellation lock as record. Keep the marker on a sync error.
    pub(crate) fn clear_after_terminal_save(&self) -> Result<()> {
        if self.path.try_exists()? {
            let chat_path = self.path.with_file_name(format!("{}.json", self.chat));
            transaction::sync_journal_parent(&chat_path)?;
            fs::remove_file(&self.path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_and_finalization_have_one_winner() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let project = Project::new(tmp.path().join("project"), tmp.path().join("chats"));
        let stopped = StopIntent::new(&project, Uuid::new_v4(), Uuid::new_v4());
        let (signal, mut receiver) = tokio::sync::oneshot::channel();
        let mut slot = Some((String::new(), signal));
        assert!(request_stop(&mut slot, Some(&stopped))?);
        assert_eq!(receiver.try_recv(), Ok(()));
        assert!(matches!(seal(&mut slot), Finalization::Stopped));
        assert!(stopped.path.exists());

        let late = StopIntent::new(&project, Uuid::new_v4(), Uuid::new_v4());
        let (signal, _receiver) = tokio::sync::oneshot::channel();
        let mut slot = Some((String::new(), signal));
        assert!(matches!(
            seal(&mut slot),
            Finalization::Sealed { owner: true }
        ));
        assert!(request_stop(&mut slot, Some(&late)).is_err());
        assert!(!late.path.exists());

        let (signal, receiver) = tokio::sync::oneshot::channel();
        drop(receiver);
        let mut slot = Some((String::new(), signal));
        assert!(request_stop(&mut slot, Some(&late)).is_err());
        assert!(!late.path.exists());

        let (signal, mut receiver) = tokio::sync::oneshot::channel();
        let mut slot = Some((String::new(), signal));
        transaction::FAIL_PUBLISHED_JOURNAL_SYNC.with(|flag| flag.set(true));
        let error = request_stop(&mut slot, Some(&late)).unwrap_err();
        assert!(error.is::<StopSyncUncertain>());
        assert!(late.path.exists());
        assert!(slot.is_some());
        assert_eq!(
            receiver.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        );
        Ok(())
    }

    #[test]
    fn acknowledged_stop_only_suppresses_its_exact_interrupted_turn() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let base = tmp.path().join("chats");
        let project = Project::new(tmp.path().join("one"), base.clone());
        let other_project = Project::new(tmp.path().join("two"), base);
        let chat = Uuid::new_v4();
        let turn = Uuid::new_v4();
        let later = Uuid::new_v4();
        let intent = StopIntent::new(&project, chat, turn);
        let suppressed =
            |p, c: Uuid, t: Uuid| StopIntent::suppresses_resume(p, &c.to_string(), &t.to_string());
        assert!(!suppressed(&project, chat, turn));

        // Simulate the exact crash boundary: the Stop is durable but the
        // worker has not saved terminal state or overwritten the chat.
        let path = project.data.join(format!("{chat}.json"));
        fs::create_dir_all(&project.data)?;
        fs::write(&path, b"original interrupted chat bytes")?;
        intent.record()?;
        assert_eq!(fs::read(&path)?, b"original interrupted chat bytes");
        let reopened = Project::new(project.root.clone(), tmp.path().join("chats"));
        assert!(suppressed(&reopened, chat, turn));
        assert!(!suppressed(&reopened, chat, later));
        assert!(!suppressed(&reopened, Uuid::new_v4(), turn));
        assert!(!suppressed(&other_project, chat, turn));
        assert!(suppressed(&reopened, chat, turn)); // Reads never consume it.

        transaction::write_atomic_json(&path, &json!({"outcome":"failed"}))?;
        intent.clear_after_terminal_save()?;
        assert!(!suppressed(&reopened, chat, turn));
        Ok(())
    }
}
