//! Owner tasks outlive their UI connection. Paired and private requests
//! keep their disconnect-to-cancel semantics. No authority travels in events.
use super::*;
use std::collections::{BTreeMap, VecDeque};
use tokio::sync::{OwnedMutexGuard, mpsc};

const MAX_OBSERVERS: usize = 4;
const OBSERVER_BUFFER: usize = 512;
const MAX_REPLAY_STEPS: usize = 1024;
const MAX_REPLAY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Registry(BTreeMap<String, Run>);
struct Run {
    scope: App,
    _lease: Arc<OwnedMutexGuard<()>>,
    observers: Vec<agent::Events>,
    history: VecDeque<String>,
    history_bytes: usize,
    last: BTreeMap<String, String>,
    turn: String,
    title: String,
    sharing: Option<LinkScope>,
    relink_required: bool,
    mailbox: Vec<String>,
    pending: bool,
    claims: std::collections::BTreeSet<String>,
    outcome: tokio::sync::watch::Sender<Option<bool>>,
    waiting: Option<String>,
}

impl Run {
    fn record_step(&mut self, line: &str) {
        if line.len() > MAX_REPLAY_BYTES {
            return;
        }
        while self.history.len() >= MAX_REPLAY_STEPS
            || self.history_bytes + line.len() > MAX_REPLAY_BYTES
        {
            if let Some(old) = self.history.pop_front() {
                self.history_bytes -= old.len();
            }
        }
        self.history_bytes += line.len();
        self.history.push_back(line.to_owned());
    }
}

// A grant is per detached owner run. Recreated only by the exact
// authorized predecessor; messages from its old process are never replayed.
#[derive(Clone, PartialEq, Eq)]
struct LinkScope {
    root: PathBuf,
    endpoint: String,
    model: String,
}

impl Registry {
    pub fn contains_chat(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    pub fn listing(&self) -> Value {
        Value::Array(self.0.iter().map(|(id,r)|json!({"id":id,"turn_id":r.turn,"waiting":r.waiting,"claims":r.claims,"title":r.title,"review":r.pending,"sharing":r.sharing.is_some(),"relink_required":r.relink_required})).collect())
    }

    pub fn control(&self, op: &str, v: &Value) -> Result<Option<App>> {
        if op == "lab_stop" {
            let chat = v["run_chat"].as_str().filter(|id| !id.is_empty());
            let turn = v["run_turn"].as_str().filter(|id| !id.is_empty());
            if chat.is_none() && turn.is_none() {
                // A manual/foreground Lab request must never select a
                // detached run through the single-job fallback.
                return Ok(None);
            }
            ensure!(
                chat.is_some()
                    && turn.is_some()
                    && v["id"].as_str().is_some_and(|id| !id.is_empty()),
                "Select the active review",
            );
        }
        let id = v["run_chat"].as_str().or_else(|| {
            if matches!(op, "steer" | "compact") {
                v["id"].as_str()
            } else {
                None
            }
        });
        if self.0.is_empty() && v.get("run_chat").is_none() {
            return Ok(None);
        }
        if op == "lab_run" && v["id"].as_str().unwrap_or("").is_empty() {
            return Ok(None);
        }
        let job = if let Some(id) = id {
            self.0.get(id)
        } else if matches!(op, "review" | "lab_run") {
            self.0.values().find(|r| {
                r.scope
                    .review
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|review| v["id"] == review.id)
            })
        } else if self.0.len() == 1 {
            self.0.values().next()
        } else {
            None
        };
        let job = job.context("Select an active chat")?;
        if let Some(turn) = v["run_turn"].as_str() {
            ensure!(job.turn == turn, "This task has changed");
        }
        Ok(Some(job.scope.clone()))
    }
    pub fn watch(&mut self, id: &str, turn: Option<&str>) -> Result<Response> {
        let r = self.0.get_mut(id).context("Task has finished")?;
        ensure!(
            !r.turn.is_empty() && turn == Some(r.turn.as_str()),
            "This task has changed"
        );
        r.observers.retain(|out| !out.is_closed());
        ensure!(
            r.observers.len() < MAX_OBSERVERS,
            "Too many views are watching this task"
        );
        let (tx, rx) = mpsc::channel(r.history.len() + OBSERVER_BUFFER);
        let replay = ["begin", "accepting"]
            .into_iter()
            .filter_map(|key| r.last.get(key))
            .chain(&r.history)
            .chain(
                ["thinking", "usage", "analysis", "review", "end"]
                    .into_iter()
                    .filter_map(|key| r.last.get(key)),
            );
        for line in replay {
            tx.try_send(Ok(line.clone()))?;
        }
        r.observers.push(tx);
        Ok(stream(rx))
    }
}

pub fn stream(rx: mpsc::Receiver<Result<String, std::convert::Infallible>>) -> Response {
    let body = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx));
    (
        [
            ("content-type", "application/x-ndjson; charset=utf-8"),
            ("x-content-type-options", "nosniff"),
            ("x-accel-buffering", "no"),
            ("cache-control", "no-store"),
        ],
        body,
    )
        .into_response()
}

pub(super) fn start(
    app: &App,
    project: Project,
    cfg: Settings,
    request: agent::Request,
    sharing: bool,
) -> Result<Response> {
    start_tracked(app, project, cfg, request, sharing, None).map(|(response, _)| response)
}

#[derive(Debug)]
pub(super) struct StartDeferred(pub(super) &'static str);

impl std::fmt::Display for StartDeferred {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for StartDeferred {}

pub(super) type Completion = oneshot::Receiver<Option<Value>>;

fn terminal_snapshot(event: &Value, turn_id: &str) -> Option<Value> {
    if event["event"] != "end" || turn_id.is_empty() {
        return None;
    }
    let turn = event["chat"]["turns"].as_array()?.last()?;
    (turn["turn_id"] == turn_id).then(|| json!({"outcome":turn["outcome"],"error":turn["error"]}))
}

pub(super) fn start_tracked(
    app: &App,
    project: Project,
    mut cfg: Settings,
    mut request: agent::Request,
    mut sharing: bool,
    predecessor: Option<&str>,
) -> Result<(Response, Completion)> {
    ensure!(
        project.private.is_none() && cfg.mode == "agent",
        "Requires a host Agent session"
    );
    let mut jobs = app.runs.lock().unwrap();
    if jobs.0.len() >= 3 {
        return Err(StartDeferred(
            "Three active agents. Finish or stop one before starting another.",
        )
        .into());
    }
    let lease = if let Some(other) = jobs.0.values().next() {
        other._lease.clone()
    } else {
        let lock = app
            .busy
            .clone()
            .try_lock_owned()
            .map_err(|_| StartDeferred("Дождитесь завершения текущей операции"))?;
        crate::transaction::recover_transactions(&project);
        crate::transaction::ready(&project)?;
        Arc::new(lock)
    };
    let current = app.prefs.lock().unwrap();
    if current.settings.endpoint != cfg.endpoint
        || current.settings.model != cfg.model
        || current.recent.first() != Some(&project.root)
        || app.temporary.lock().unwrap().is_some()
        || predecessor.is_some()
            && (!current.settings.auto_resume
                || current.settings.mode != "agent"
                || cfg.cloud()
                    && (current.settings.key.is_none()
                        || current.cloud_confirmed.as_deref() != Some(cfg.endpoint.as_str())))
    {
        return Err(StartDeferred("Project or provider changed").into());
    }
    drop(current);
    let mut relink_required = false;
    let id = if request.id.is_empty() {
        Uuid::new_v4().to_string()
    } else {
        let id = Uuid::parse_str(&request.id)?.to_string();
        let saved = project.get(&id)?;
        ensure!(request.id == id && saved.id == id, "Invalid chat");
        if let Some(predecessor) = predecessor {
            let last = saved
                .turns
                .last()
                .filter(|t| {
                    t.turn_id == predecessor
                        && t.steer_lineage == request.steer_lineage
                        && t.resumable_for(&cfg)
                        && !stop_intent::StopIntent::suppresses_resume(&project, &id, predecessor)
                })
                .ok_or(StartDeferred("Interrupted turn changed"))?;
            cfg.long_task = last.long_task;
            // Linking is explicitly scoped to the live session. Preserve
            // the user's intent for display, never the old grant/mailbox.
            relink_required = last.sharing_requested;
            sharing = false;
        }
        id
    };
    request.sharing_requested = sharing || relink_required;
    let sharing = sharing.then(|| LinkScope {
        root: project.root.clone(),
        endpoint: cfg.endpoint.clone(),
        model: cfg.model.clone(),
    });
    if jobs.0.contains_key(&id) {
        return Err(StartDeferred("This chat is already working").into());
    }
    // Dependencies can only point to an already running, exact turn.
    // No edge can be added to an existing run, so the graph is acyclic.
    let waiting = request.after_turn.clone();
    if let Some(after) = &waiting {
        ensure!(!after.is_empty(), "Missing prerequisite turn");
        let other = jobs
            .0
            .values()
            .find(|r| &r.turn == after)
            .context("The prerequisite task changed. Review its result before starting.")?;
        request.dependency = Some(other.outcome.subscribe());
    }
    if let Some(driver) = &cfg.browser {
        app.sessions.lock().unwrap().bind(&id, driver)?;
    }
    let (stop, signal) = oneshot::channel();
    let scope = Arc::new(Shared {
        core: app.core.clone(),
        runs: Mutex::default(),
        parent: Some(Arc::downgrade(app)),
        job_id: id.clone(),
        stop_intent: Some(stop_intent::StopIntent::new(
            &project,
            Uuid::parse_str(&id)?,
            Uuid::new_v4(),
        )),
        review: Mutex::default(),
        inbox: Mutex::default(),
        lab_cancel: Mutex::default(),
        cancel: Mutex::new(Some((String::new(), stop))),
    });
    let (observer, rx) = mpsc::channel(OBSERVER_BUFFER);
    jobs.0.insert(
        id.clone(),
        Run {
            scope: scope.clone(),
            _lease: lease,
            observers: vec![observer],
            history: VecDeque::new(),
            history_bytes: 0,
            last: BTreeMap::new(),
            turn: String::new(),
            title: request.prompt.chars().take(64).collect(),
            sharing,
            relink_required,
            mailbox: vec![],
            pending: false,
            waiting,
            claims: Default::default(),
            outcome: tokio::sync::watch::channel(None).0,
        },
    );
    drop(jobs);
    let (tx, mut events) = mpsc::channel::<Result<String, std::convert::Infallible>>(512);
    let parent = app.clone();
    let (finished, completion) = oneshot::channel();
    tokio::spawn(async move {
        let mut terminal = None;
        while let Some(Ok(line)) = events.recv().await {
            let mut jobs = parent.runs.lock().unwrap();
            let Some(job) = jobs.0.get_mut(&id) else {
                break;
            };
            if let Ok(e) = serde_json::from_str::<Value>(&line) {
                let kind = e["event"].as_str().unwrap_or("");
                match kind {
                    "begin" => {
                        job.turn = e["turn_id"].as_str().unwrap_or("").into();
                        job.title = e["title"].as_str().unwrap_or("").to_owned();
                        job.last.insert(kind.into(), line.clone());
                    }
                    "accepting" => {
                        job.last.insert(kind.into(), line.clone());
                    }
                    "step" => {
                        job.pending = false;
                        job.last.remove("review");
                        job.record_step(&line);
                    }
                    "review" | "thinking" | "usage" | "analysis" => {
                        if kind == "thinking" {
                            job.last.remove("analysis");
                        }
                        if kind == "review" {
                            job.pending = true;
                        }
                        job.last.insert(kind.into(), line.clone());
                    }
                    "end" => {
                        // An end record is emitted only after project.save().
                        terminal = terminal_snapshot(&e, &job.turn);
                        job.pending = false;
                        job.last.remove("review");
                        job.last.insert(kind.into(), line.clone());
                    }
                    "executing" => {
                        job.pending = false;
                        job.last.remove("review");
                    }
                    _ => {}
                }
            }
            // A disconnected or slow reader must not stall the task or evict
            // any other view. All active observers receive the same events.
            job.observers
                .retain(|out| out.try_send(Ok(line.clone())).is_ok());
        }
        if let Some(job) = parent.runs.lock().unwrap().0.remove(&id) {
            job.outcome.send_replace(Some(
                terminal
                    .as_ref()
                    .is_some_and(|t| t["outcome"] == "completed"),
            ));
        }
        let _ = finished.send(terminal);
    });
    tokio::spawn(async move {
        let signal = async move {
            let _ = signal.await;
        };
        if let Err(err) = agent::run(scope, project, cfg, request, tx.clone(), signal).await {
            agent::emit_critical(&tx, json!({"event":"error","message":err.to_string()})).await;
        }
    });
    Ok((stream(rx), completion))
}

// Only explicitly linked live tasks in this project can exchange notes.
// They are observations, never owner instructions or approval decisions.
/// The turn ID changes when a chat is reused. A stale directed message must
/// never be silently broadcast or delivered to the new task.
pub fn peers(app: &App) -> Result<Vec<Value>> {
    let parent = app
        .parent
        .as_ref()
        .and_then(|p| p.upgrade())
        .context("No linked tasks")?;
    let jobs = parent.runs.lock().unwrap();
    let scope = jobs
        .0
        .get(&app.job_id)
        .and_then(|j| j.sharing.as_ref())
        .context("Task sharing is off")?;
    Ok(jobs
        .0
        .iter()
        .filter(|(id, j)| **id != app.job_id && j.sharing.as_ref() == Some(scope))
        .map(|(id, j)| {
            json!({"turn":j.turn,"sender":&id[..8],"review":j.pending,
          "waiting":j.waiting.is_some(),"files":j.claims.iter().take(20).collect::<Vec<_>>(),
          "reserved_count":j.claims.len(),"mailbox_available":j.mailbox.len()<8})
        })
        .collect())
}

pub fn share(app: &App, text: &str, to: Option<&str>) -> Result<usize> {
    ensure!(
        !text.trim().is_empty() && text.len() <= 1000,
        "Use a short note (up to 1000 bytes)"
    );
    ensure!(
        model::find_secret(text).is_none(),
        "Cannot share a credential"
    );
    let parent = app
        .parent
        .as_ref()
        .and_then(|p| p.upgrade())
        .context("No linked tasks")?;
    let mut jobs = parent.runs.lock().unwrap();
    let scope = jobs
        .0
        .get(&app.job_id)
        .and_then(|j| j.sharing.clone())
        .context("Task sharing is off")?;
    let mut count = 0;
    for (id, job) in &mut jobs.0 {
        if id != &app.job_id
            && job.sharing.as_ref() == Some(&scope)
            && to.is_none_or(|target| target == job.turn)
            && job.mailbox.len() < 8
        {
            job.mailbox.push(format!("{} · {text}", &app.job_id[..8]));
            count += 1;
        }
    }
    ensure!(
        to.is_none() || count == 1,
        "No delivery. Refresh team status. Recipient unavailable or mailbox full."
    );
    Ok(count)
}
pub fn receive(app: &App) -> Option<Vec<String>> {
    let parent = app.parent.as_ref()?.upgrade()?;
    let mut jobs = parent.runs.lock().unwrap();
    let job = jobs.0.get_mut(&app.job_id)?;
    job.sharing
        .is_some()
        .then(|| std::mem::take(&mut job.mailbox))
}

pub fn linked(app: &App) -> bool {
    app.parent
        .as_ref()
        .and_then(|p| p.upgrade())
        .is_some_and(|p| {
            p.runs
                .lock()
                .unwrap()
                .0
                .get(&app.job_id)
                .is_some_and(|j| j.sharing.is_some())
        })
}

pub fn ready(app: &App) {
    if let Some(parent) = app.parent.as_ref().and_then(|w| w.upgrade())
        && let Some(job) = parent.runs.lock().unwrap().0.get_mut(&app.job_id)
    {
        job.waiting = None;
    }
}

// Linked editors hold their paths until finalization, including the shadow
// commit. The transaction CAS still protects independent tasks and host edits.
pub fn reserve(app: &App, path: &str) -> Result<()> {
    let Some(parent) = app.parent.as_ref().and_then(|w| w.upgrade()) else {
        return Ok(());
    };
    let mut jobs = parent.runs.lock().unwrap();
    let Some(scope) = jobs.0.get(&app.job_id).and_then(|j| j.sharing.clone()) else {
        return Ok(());
    };
    let path = path.to_lowercase();
    for (id, peer) in &jobs.0 {
        if id != &app.job_id && peer.sharing.as_ref() == Some(&scope) && peer.claims.contains(&path)
        {
            anyhow::bail!(
                "File reserved by linked task {}. Coordinate with share or work on another file.",
                &id[..8]
            );
        }
    }
    jobs.0.get_mut(&app.job_id).unwrap().claims.insert(path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_snapshot_rejects_replacement_in_same_chat() {
        let end = |id, outcome| {
            json!({
                "event": "end", "chat": {
                    "id": "same-chat",
                    "turns": [{"turn_id": id, "outcome": outcome, "error": ""}]
                }
            })
        };
        assert!(terminal_snapshot(&end("replacement", "completed"), "original").is_none());
        assert_eq!(
            terminal_snapshot(&end("original", "failed"), "original").unwrap()["outcome"],
            "failed",
        );
    }
}
