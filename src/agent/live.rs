//! A follow-up belongs to one running owner turn. It never starts another
//! request, changes the provider or grants extra permissions.
use super::*;

pub(crate) struct Inbox {
    chat: String,
    turn: String,
    remaining: usize,
    pending: Vec<Value>,
    seen: std::collections::BTreeSet<String>,
}

impl Inbox {
    pub(super) fn new(chat: &Chat, remaining: usize) -> Self {
        Self {
            chat: chat.id.clone(),
            turn: chat.turns.last().unwrap().turn_id.clone(),
            remaining: remaining.min(16_000),
            pending: vec![],
            seen: Default::default(),
        }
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
        Uuid::parse_str(id)?;
        if self.seen.contains(id) {
            return Ok(json!({"accepted":true}));
        }
        let text = request["text"].as_str().unwrap_or("").trim();
        ensure!(
            !text.is_empty() && text.len() <= 6000,
            "Use a shorter follow-up (up to 6000 bytes)"
        );
        let cost = text.len() + 80;
        ensure!(
            self.seen.len() < 32 && cost <= self.remaining,
            "Not enough context for this follow-up. Shorten it or send it after the task."
        );
        self.remaining -= cost;
        self.seen.insert(id.to_owned());
        self.pending.push(json!({"kind":"instruction","message_id":id,"id":Uuid::new_v4().to_string(),"result":text,"state":"ok","title":""}));
        Ok(json!({"accepted":true}))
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
