//! Per-turn state derived from actual observations. Never grants permissions.
use super::*;

pub(super) fn report(turn: &mut Turn, tx: &Events, text: &str) {
    let text = clip(text, 1600);
    if turn
        .steps
        .last()
        .is_some_and(|s| s["kind"] == "progress" && s["result"] == text)
    {
        return;
    }
    let step =
        json!({"kind":"progress","id":Uuid::new_v4().to_string(),"state":"ok","result":text});
    turn.steps.push(step.clone());
    emit(tx, json!({"event":"step","step":step}));
}

pub(super) fn plan(steps: &[Value]) -> Option<&Value> {
    steps
        .iter()
        .rev()
        .take_while(|s| s["kind"] != "instruction")
        .find(|s| s["kind"] == "plan" && s["state"] == "ok" && s["items"].is_array())
}

pub(super) fn pending(steps: &[Value]) -> bool {
    plan(steps).is_some_and(|p| {
        p["done"].as_u64().unwrap_or_default() < p["items"].as_array().unwrap().len() as u64
    })
}

/// Keep just the next target and recent outcomes. Never carry raw file contents,
/// browser results or tool arguments into the pinned task.
pub(super) fn checkpoint(steps: &[Value]) -> String {
    let mut note = String::new();
    if let Some(p) = plan(steps) {
        let items = p["items"].as_array().unwrap();
        let done = p["done"].as_u64().unwrap_or_default() as usize;
        let next = items.get(done).and_then(Value::as_str).unwrap_or("");
        note = format!(
            "Plan {done}/{} next: {}. ",
            items.len(),
            json!(clip(next, 180))
        );
    }
    for step in steps
        .iter()
        .rev()
        .filter(|s| {
            matches!(
                s["kind"].as_str(),
                Some("edit" | "write" | "run" | "delegate")
            )
        })
        .take(3)
    {
        let path = if matches!(step["kind"].as_str(), Some("edit" | "write")) {
            clip(step["title"].as_str().unwrap_or_default(), 90)
        } else {
            ""
        };
        note.push_str(&format!(
            "{} {} {}. ",
            step["kind"],
            json!(path),
            step["state"]
        ));
    }
    // Carry unique paths across eviction of the original observations.
    // Ignore obsolete work after a change of task. Never pin file bodies.
    let mut paths = Vec::new();
    for s in steps
        .iter()
        .rev()
        .take_while(|s| s["kind"] != "instruction")
    {
        if s["state"] != "ok" || !matches!(s["kind"].as_str(), Some("read" | "write" | "edit")) {
            continue;
        }
        if let Some(title) = s["title"].as_str()
            && !paths.contains(&title)
        {
            paths.push(title);
            if paths.len() == 8 {
                break;
            }
        }
    }
    if !paths.is_empty() {
        let names: Vec<_> = paths.iter().map(|name| clip(name, 80)).collect();
        note.push_str(&format!(
            "Recent paths: {}. Re-read for current contents.",
            json!(names)
        ));
    }
    note
}

/// Remember a read only while its complete observation is still in context.
/// Sequence numbers count appended pairs, including repairs and verifier feedback.
#[derive(Default)]
pub(super) struct Reads(BTreeMap<String, (usize, String)>);

impl Reads {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn repeated(&self, action: &Value, pass: usize, retained: &[Value]) -> bool {
        let Some(&(index, _)) = self.0.get(&action.to_string()) else {
            return false;
        };
        let offset = (pass - index) * 2;
        retained
            .len()
            .checked_sub(offset)
            .and_then(|i| retained.get(i + 1))
            .and_then(|m| m["content"].as_str())
            .is_some_and(|s| !s.contains("[truncated untrusted data]") && !s.ends_with('…'))
    }

    pub(super) fn cached(&self, action: &Value) -> Option<String> {
        self.0
            .get(&action.to_string())
            .map(|(_, body)| body.clone())
    }

    pub(super) fn record(&mut self, action: &Value, pass: usize, content: &str) {
        self.0
            .insert(action.to_string(), (pass, clip(content, 3500).to_string()));
    }
}

/// Only direct requests to change the workspace need evidence of a write.
/// Discussion, diagnosis and ordinary questions can finish without edits.
pub(super) fn implementation(steps: &[Value], initial: &str) -> bool {
    let latest = steps
        .iter()
        .rev()
        .find(|s| s["kind"] == "instruction")
        .and_then(|s| s["result"].as_str())
        .unwrap_or(initial);
    let text = latest.trim().to_lowercase();
    let text = text
        .strip_prefix("please ")
        .or_else(|| text.strip_prefix("пожалуйста, "))
        .unwrap_or(&text);
    !text.contains('?')
        && ![
            "create a plan",
            "create an outline",
            "создай план",
            "создай список",
        ]
        .iter()
        .any(|prefix| text.starts_with(prefix))
        && !matches!(
            (
                text.split_whitespace().next().unwrap_or(""),
                text.split_whitespace().nth(1).unwrap_or("")
            ),
            (
                "create" | "напиши" | "составь" | "подготовь",
                "summary"
                    | "list"
                    | "table"
                    | "report"
                    | "draft"
                    | "text"
                    | "overview"
                    | "comparison"
                    | "outline"
                    | "plan"
                    | "список"
                    | "таблицу"
                    | "сводку"
                    | "текст"
                    | "обзор"
                    | "план"
            )
        )
        && matches!(
            text.split_whitespace().next().unwrap_or(""),
            "implement"
                | "create"
                | "edit"
                | "fix"
                | "modify"
                | "исправь"
                | "создай"
                | "реализуй"
                | "отредактируй"
                | "измени"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_edit_request_respects_updated_scope() {
        assert!(implementation(&[], "Исправь повторное открытие"));
        assert!(implementation(&[], "Please fix parsing"));
        assert!(!implementation(&[], "Create a plan for the upgrade"));
        assert!(!implementation(&[], "Fix this?"));
        assert!(!implementation(
            &[json!({"kind":"instruction","result":"Explain only"})],
            "Fix it"
        ));
    }
    #[test]
    fn plan_uses_last_successful_update() {
        let mut steps = vec![
            json!({"kind":"plan","state":"ok","items":["read","fix"],"done":1}),
            json!({"kind":"plan","state":"error","items":[]}),
        ];
        assert!(pending(&steps));
        assert!(checkpoint(&steps).contains("fix"));
        steps.push(json!({"kind":"plan","state":"ok","items":["read","fix"],"done":2}));
        assert!(!pending(&steps));
    }

    #[test]
    fn user_followup_supersedes_pending_plan() {
        let steps = vec![
            json!({"kind":"plan","state":"ok","items":["write a file"],"done":0}),
            json!({"kind":"instruction","result":"Only explain"}),
        ];
        assert!(!pending(&steps));
        assert!(!checkpoint(&steps).contains("write a file"));
    }
    #[test]
    fn checkpoint_bounds_utf8_and_omits_command_data() {
        let steps = [
            json!({"kind":"plan","state":"ok","items":["中".repeat(100)],"done":0}),
            json!({"kind":"run","title":"cmd-data","result":"cmd-output","state":"error"}),
        ];
        let note = checkpoint(&steps);
        assert!(!note.contains("cmd-"));
        assert!(note.contains("error") && note.len() < 256);
    }

    #[test]
    fn read_cache_expires_on_eviction_truncation_and_writes() {
        let mut reads = Reads::default();
        let action = json!({"tool":"read","path":"note.txt"});
        let mut pairs = [
            action.clone(),
            json!({"content":"body"}),
            json!({}),
            json!({}),
        ];
        reads.record(&action, 0, "body");
        assert!(reads.repeated(&action, 2, &pairs));
        assert!(!reads.repeated(&action, 2, &pairs[2..]));
        pairs[1]["content"] = json!("body…");
        assert!(!reads.repeated(&action, 2, &pairs));
        reads.clear();
        pairs[1]["content"] = json!("body");
        assert!(!reads.repeated(&action, 2, &pairs));
    }
}
