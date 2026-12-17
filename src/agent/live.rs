//! A follow-up belongs to one running owner turn. It never starts another
//! request, changes the provider or grants extra permissions.
use super::*;

const UNCERTAIN_ACK: &str = "Follow-up may already apply; its save could not be confirmed. Retry to confirm without sending twice.";

pub(crate) struct Inbox {
    chat: String,
    turn: String,
    remaining: usize,
    pending: Vec<Value>,
    accepted: Vec<Value>,
    journal: Option<std::path::PathBuf>,
    sync_uncertain: bool,
    compact: bool,
}

impl Inbox {
    pub(super) fn new(project: &Project, chat: &Chat, remaining: usize) -> Result<Self> {
        let turn = chat.turns.last().unwrap();
        let journal = journal_path(project, &chat.id, turn.steer_lineage.as_deref())?;
        let accepted: Vec<Value> = if let Some(path) = &journal {
            match std::fs::read(path) {
                Ok(data) => serde_json::from_slice(&data)?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => vec![],
                Err(error) => return Err(error.into()),
            }
        } else {
            vec![]
        };
        let used = accepted
            .iter()
            .map(|step| step["result"].as_str().map_or(0, |text| text.len() + 80))
            .sum();
        Ok(Self {
            chat: chat.id.clone(),
            turn: turn.turn_id.clone(),
            remaining: remaining.min(16_000).saturating_sub(used),
            pending: accepted.clone(),
            accepted,
            journal,
            sync_uncertain: false,
            compact: false,
        })
    }

    // This is a scheduling hint only. It must not invalidate an approval,
    // enter the user brief, trigger an inference or survive the task.
    pub(crate) fn request_compaction(&mut self, request: &Value) -> Result<Value> {
        ensure!(
            request["id"] == self.chat && request["turn_id"] == self.turn,
            "This task has changed"
        );
        self.compact = true;
        Ok(json!({"queued":true}))
    }

    pub(super) fn take_compaction(&mut self) -> bool {
        std::mem::take(&mut self.compact)
    }

    pub(crate) fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(crate) fn push(&mut self, request: &Value) -> Result<Value> {
        ensure!(
            request["id"] == self.chat && request["turn_id"] == self.turn,
            "This task has changed"
        );
        let id = request["message_id"]
            .as_str()
            .context("Missing message ID")?;
        ensure!(Uuid::parse_str(id)?.to_string() == id, "Invalid message ID");
        let text = request["text"].as_str().unwrap_or("").trim();
        ensure!(
            !text.is_empty() && text.len() <= 6000,
            "Use a shorter follow-up (up to 6000 bytes)"
        );
        if self.sync_uncertain {
            // Never acknowledge or overwrite a visible record until its
            // previous publication has been durably confirmed.
            crate::transaction::sync_journal_parent(self.journal.as_ref().unwrap())
                .context(UNCERTAIN_ACK)?;
            self.sync_uncertain = false;
        }
        if let Some(prior) = self.accepted.iter().find(|step| step["message_id"] == id) {
            ensure!(
                prior["result"] == text,
                "Message ID already used for different text"
            );
            return Ok(json!({"accepted":true}));
        }
        let cost = text.len() + 80;
        ensure!(
            self.accepted.len() < 32 && cost <= self.remaining,
            "Not enough context for this follow-up. Shorten it or send it after the task."
        );
        let step = json!({"kind":"instruction","message_id":id,"id":Uuid::new_v4().to_string(),"result":text,"state":"ok","title":""});
        if let Some(path) = &self.journal {
            let mut durable = self.accepted.clone();
            durable.push(step.clone());
            if let Err(error) = crate::transaction::write_atomic_json(path, &json!(durable)) {
                if !error.is::<crate::transaction::JournalSyncUncertain>() {
                    return Err(error.context("Could not save follow-up"));
                }
                // The complete record is already visible. Keep it as one
                // logical instruction; a retry must not enqueue it again.
                self.sync_uncertain = true;
            }
        }
        self.remaining -= cost;
        self.accepted.push(step.clone());
        self.pending.push(step);
        ensure!(!self.sync_uncertain, UNCERTAIN_ACK);
        Ok(json!({"accepted":true}))
    }
}

fn journal_path(
    project: &Project,
    chat: &str,
    lineage: Option<&str>,
) -> Result<Option<std::path::PathBuf>> {
    let Some(lineage) = lineage.filter(|_| project.private.is_none()) else {
        return Ok(None);
    };
    Ok(Some(project.data.join(format!(
        "steer-{}-{}.json",
        Uuid::parse_str(chat)?,
        Uuid::parse_str(lineage)?
    ))))
}

// A crashed owner run can leave an acknowledged follow-up in its receipt
// journal before it enters the chat snapshot. Manual continuation must not
// silently omit it, even when automatic restart is disabled. This projection
// is for the owner's draft only: never mark the instruction delivered, mutate
// the chat, or replay it to a model.
pub(crate) fn manual_draft_tail(project: &Project, chat: &Chat) -> Result<Vec<String>> {
    let Some(turn) = chat.turns.last().filter(|turn| {
        turn.detached
            && turn.mode == "agent"
            && (turn.outcome.is_none() || turn.recovered_for_resume)
    }) else {
        return Ok(Vec::new());
    };
    let Some(path) = journal_path(project, &chat.id, turn.steer_lineage.as_deref())? else {
        return Ok(Vec::new());
    };
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    #[derive(Deserialize)]
    struct Receipt {
        message_id: String,
        result: String,
    }
    let receipts: Vec<Receipt> = serde_json::from_slice(&bytes)?;
    ensure!(receipts.len() <= 32, "Invalid receipt journal");
    let mut represented: std::collections::BTreeSet<String> = turn
        .steps
        .iter()
        .filter(|step| step["kind"] == "instruction")
        .filter_map(|step| step["message_id"].as_str().map(str::to_owned))
        .collect();
    let mut missing = Vec::new();
    for receipt in receipts {
        ensure!(
            Uuid::parse_str(&receipt.message_id)?.to_string() == receipt.message_id
                && !receipt.result.is_empty()
                && receipt.result.len() <= 6000,
            "Invalid receipt"
        );
        if represented.insert(receipt.message_id) {
            missing.push(receipt.result);
        }
    }
    Ok(missing)
}

fn remove_lineage(project: &Project, chat: &str, lineage: &str) {
    if let Ok(Some(path)) = journal_path(project, chat, Some(lineage)) {
        if !path.exists() && !path.with_extension("json.tmp").exists() {
            return;
        }
        // Do not unlink the accepted brief until the terminal chat save
        // (or requested deletion) has reached the directory.
        if let Err(error) = crate::transaction::sync_journal_parent(&path) {
            eprintln!("Could not confirm follow-up journal cleanup: {error}");
            return;
        }
        for file in [path.with_extension("json.tmp"), path] {
            if let Err(error) = std::fs::remove_file(file)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!("Could not remove follow-up journal: {error}");
            }
        }
    }
}

pub(super) fn remove_journal(project: &Project, chat: &Chat) {
    if let Some(lineage) = chat
        .turns
        .last()
        .and_then(|turn| turn.steer_lineage.as_deref())
    {
        remove_lineage(project, &chat.id, lineage);
    }
}

pub(super) fn remove_chat_journals(project: &Project, chat: &Chat) {
    let lineages: std::collections::BTreeSet<_> = chat
        .turns
        .iter()
        .filter_map(|turn| turn.steer_lineage.as_deref())
        .collect();
    for lineage in lineages {
        remove_lineage(project, &chat.id, lineage);
    }
}

/// Drain before inference and again before executing a returned action.
/// A response to the old brief must not apply a stale write.
pub(super) fn absorb(
    app: &App,
    turn: &mut Turn,
    task: &mut String,
    tx: &Events,
    seal: bool,
) -> bool {
    let pending = {
        let mut slot = app.inbox.lock().unwrap();
        let Some(inbox) = slot.as_mut() else {
            return false;
        };
        if inbox.pending.is_empty() {
            if seal {
                *slot = None;
            }
            return false;
        }
        std::mem::take(&mut inbox.pending)
    };
    for step in pending {
        task.push_str("\n\nUser follow-up (latest instruction takes precedence):\n");
        task.push_str(step["result"].as_str().unwrap());
        emit(tx, json!({"event":"step","step":step}));
        turn.steps.push(step);
    }
    turn.answer.clear();
    true
}

pub(super) fn close(app: &App, turn: &mut Turn) {
    if let Some(inbox) = app.inbox.lock().unwrap().take() {
        for mut step in inbox.pending {
            step["state"] = json!("skipped");
            turn.steps.push(step);
        }
    }
}

pub(super) fn waiting(app: &App) -> bool {
    app.inbox
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(Inbox::pending)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_followup_is_retained_without_duplicate_on_sync_retry() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let project = Project::new(dir.path().into(), dir.path().into());
        let chat_id = Uuid::new_v4().to_string();
        let turn_id = Uuid::new_v4().to_string();
        let chat = Chat {
            id: chat_id.clone(),
            turns: vec![Turn {
                turn_id: turn_id.clone(),
                steer_lineage: Some(turn_id.clone()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let request = |id: Uuid, text: &str| {
            json!({
                "id":chat_id,"turn_id":turn_id,"message_id":id.to_string(),"text":text
            })
        };
        let mut inbox = Inbox::new(&project, &chat, 4096)?;
        let first = request(Uuid::new_v4(), "One");
        crate::transaction::FAIL_PUBLISHED_JOURNAL_SYNC.with(|flag| flag.set(true));
        assert_eq!(inbox.push(&first).unwrap_err().to_string(), UNCERTAIN_ACK);
        assert_eq!(inbox.pending.len(), 1);
        let recovering = Inbox::new(&project, &chat, 4096)?;
        assert_eq!(recovering.pending, inbox.pending);

        let second = request(Uuid::new_v4(), "Two");
        crate::transaction::FAIL_PUBLISHED_JOURNAL_SYNC.with(|flag| flag.set(true));
        assert_eq!(inbox.push(&second).unwrap_err().to_string(), UNCERTAIN_ACK);
        assert_eq!(inbox.pending.len(), 1);
        assert_eq!(inbox.push(&first)?, json!({"accepted":true}));
        assert_eq!(inbox.pending.len(), 1);
        assert_eq!(inbox.push(&second)?, json!({"accepted":true}));
        let recovering = Inbox::new(&project, &chat, 4096)?;
        assert_eq!(recovering.pending, inbox.pending);
        assert_eq!(recovering.pending.len(), 2);
        Ok(())
    }
}
