//! The owner queue waits on exact in-memory run completions. Never rebind one
//! of its dependencies to a later attempt or assume a dropped observer meant Stop.
use super::*;
use crate::stop_intent::StopIntent;
use std::{io::ErrorKind, path::Path};

const INTERRUPTED: &str =
    "Queued task did not start before the restart. Review the prerequisite before continuing.";

/// Only call without an active queue for this project (profile startup or an
/// idle project switch). An interrupted queue stays in history with its exact
/// prompt, files and turn ID. Continuing is a new explicit owner request.
pub(crate) fn close_queue(project: &Project, home: &Path) -> Result<()> {
    let entries = match fs::read_dir(&project.data) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((id, chat_uuid)) = name
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            .and_then(|s| Uuid::parse_str(s).ok().map(|uuid| (s, uuid)))
        else {
            continue;
        };
        let Ok(mut chat) = project.get(id) else {
            continue;
        };
        if chat.id != id {
            continue;
        }
        let Some(turn) = chat.turns.last_mut().filter(|t| {
            t.waiting
                && t.detached
                && t.mode == "agent"
                && t.outcome.is_none()
                && t.steps.is_empty()
        }) else {
            continue;
        };
        let intent = Uuid::parse_str(&turn.turn_id)
            .ok()
            .map(|turn| StopIntent::new(project, chat_uuid, turn));
        let stopped = match intent.as_ref().map(StopIntent::recorded).transpose() {
            Ok(stopped) => stopped.unwrap_or(false),
            Err(error) => {
                crate::log_line(home, &format!("Could not confirm queued Stop: {error}"));
                false
            }
        };
        turn.waiting = false;
        if stopped {
            turn.outcome = Some("failed".into());
            turn.error = "Остановлено".into();
        } else {
            turn.outcome = Some("incomplete".into());
            turn.error = INTERRUPTED.into();
        }
        if let Err(error) = project.save(&chat) {
            crate::log_line(
                home,
                &format!("Could not save interrupted queue entry: {error}"),
            );
        } else if stopped
            && let Some(intent) = intent
            && let Err(error) = intent.clear_after_terminal_save()
        {
            crate::log_line(home, &format!("Queued Stop marker retained: {error}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_queued_stop_is_applied_and_legacy_queue_is_safe() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path();
        let project = Project::new(home.join("one"), home.join("chats"));
        let other = Project::new(home.join("two"), home.join("chats"));
        let stopped = Uuid::new_v4();
        let after = Uuid::new_v4().to_string();
        let chat_id = Uuid::new_v4();
        let next = Uuid::new_v4();
        let prompt = "Preserve the original draft.";
        let queued = |chat: Uuid, turn: Uuid, after_turn| Chat {
            id: chat.to_string(),
            turns: vec![Turn {
                turn_id: turn.to_string(),
                detached: true,
                waiting: true,
                mode: "agent".into(),
                after_turn,
                prompt: prompt.into(),
                files: vec!["input.txt".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        project.save(&queued(chat_id, stopped, Some(after.clone())))?;
        other.save(&queued(chat_id, stopped, Some(after.clone())))?;
        let legacy_chat = Uuid::new_v4();
        project.save(&queued(legacy_chat, next, None))?;
        let intent = StopIntent::new(&project, chat_id, stopped);
        intent.record()?; // Crash boundary: only marker durable, no terminal save.
        StopIntent::new(&project, legacy_chat, stopped).record()?;

        close_queue(&project, home)?;
        let saved = project.get(&chat_id.to_string())?;
        let turn = &saved.turns[0];
        assert_eq!(turn.turn_id, stopped.to_string());
        assert_eq!(turn.outcome.as_deref(), Some("failed"));
        assert_eq!(turn.error, "Остановлено");
        assert_eq!(turn.prompt, prompt);
        assert_eq!(turn.files, ["input.txt"]);
        assert_eq!(turn.after_turn, Some(after));
        assert!(turn.steps.is_empty() && !turn.waiting && !intent.recorded()?);

        let legacy = project.get(&legacy_chat.to_string())?;
        assert_eq!(legacy.turns[0].outcome.as_deref(), Some("incomplete"));
        assert_eq!(legacy.turns[0].error, INTERRUPTED);
        assert!(!legacy.turns[0].waiting);
        assert!(other.get(&chat_id.to_string())?.turns[0].waiting);

        close_queue(&project, home)?;
        assert_eq!(project.get(&saved.id)?.public(), saved.public());
        assert_eq!(project.get(&legacy.id)?.public(), legacy.public());
        Ok(())
    }
}
