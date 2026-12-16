//! Owner tasks outlive their UI connection. Paired and private requests
//! keep their disconnect-to-cancel semantics. No authority travels in events.
use super::*;
use std::collections::BTreeMap;
use tokio::sync::{OwnedMutexGuard, mpsc};

#[derive(Default)]
pub(super) struct Registry(BTreeMap<String, Run>);
struct Run {
    scope: App,
    _lease: Arc<OwnedMutexGuard<()>>,
    observer: Option<agent::Events>,
    history: Vec<String>,
    last: BTreeMap<String, String>,
    turn: String,
    title: String,
    sharing: bool,
    mailbox: Vec<String>,
    pending: bool,
}

impl Registry {
    pub fn listing(&self) -> Value {
        Value::Array(self.0.iter().map(|(id,r)|json!({"id":id,"title":r.title,"review":r.pending,"sharing":r.sharing})).collect())
    }

    pub fn control(&self, op: &str, v: &Value) -> Result<Option<App>> {
        let id = v["run_chat"].as_str().or_else(|| {
            if op == "steer" {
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
    pub fn watch(&mut self, id: &str) -> Result<Response> {
        let r = self.0.get_mut(id).context("Task has finished")?;
        let (tx, rx) = mpsc::channel(r.history.len() + 512);
        let latest = ["thinking", "usage", "analysis", "review"]
            .into_iter()
            .filter_map(|key| r.last.get(key));
        for line in r.history.iter().chain(latest) {
            tx.try_send(Ok(line.clone()))?;
        }
        r.observer = Some(tx);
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
    ensure!(
        project.private.is_none() && cfg.mode == "agent",
        "Requires a host Agent session"
    );
    let mut jobs = app.runs.lock().unwrap();
    ensure!(
        jobs.0.len() < 3,
        "Three active agents. Finish or stop one before starting another."
    );
    let lease = if let Some(other) = jobs.0.values().next() {
        other._lease.clone()
    } else {
        let lock = app.idle()?;
        crate::transaction::recover_transactions(&project);
        crate::transaction::ready(&project)?;
        Arc::new(lock)
    };
    let current = app.prefs.lock().unwrap();
    ensure!(
        current.settings.endpoint == cfg.endpoint
            && current.settings.model == cfg.model
            && current.recent.first() == Some(&project.root)
            && app.temporary.lock().unwrap().is_none(),
        "Project or provider changed"
    );
    drop(current);
    let id = if request.id.is_empty() {
        Uuid::new_v4().to_string()
    } else {
        let id = Uuid::parse_str(&request.id)?.to_string();
        ensure!(
            request.id == id && project.get(&id)?.id == id,
            "Invalid chat"
        );
        id
    };
    ensure!(!jobs.0.contains_key(&id), "This chat is already working");
    let (stop, signal) = oneshot::channel();
    let scope = Arc::new(Shared {
        core: app.core.clone(),
        runs: Mutex::default(),
        parent: Some(Arc::downgrade(app)),
        job_id: id.clone(),
        review: Mutex::default(),
        inbox: Mutex::default(),
        lab_cancel: Mutex::default(),
        cancel: Mutex::new(Some((String::new(), stop))),
    });
    let (observer, rx) = mpsc::channel(512);
    jobs.0.insert(
        id.clone(),
        Run {
            scope: scope.clone(),
            _lease: lease,
            observer: Some(observer),
            history: vec![],
            last: BTreeMap::new(),
            turn: String::new(),
            title: request.prompt.chars().take(64).collect(),
            sharing,
            mailbox: vec![],
            pending: false,
        },
    );
    drop(jobs);
    let (tx, mut events) = mpsc::channel::<Result<String, std::convert::Infallible>>(512);
    let parent = app.clone();
    tokio::spawn(async move {
        while let Some(Ok(line)) = events.recv().await {
            let mut jobs = parent.runs.lock().unwrap();
            let Some(job) = jobs.0.get_mut(&id) else {
                break;
            };
            if let Ok(e) = serde_json::from_str::<Value>(&line) {
                let kind = e["event"].as_str().unwrap_or("");
                match kind {
                    "begin" | "accepting" | "step" => {
                        if kind == "begin" {
                            job.turn = e["turn_id"].as_str().unwrap_or("").into();
                            job.title = e["title"].as_str().unwrap_or("").to_owned();
                        }
                        if kind == "step" {
                            job.pending = false;
                            job.last.remove("review");
                        }
                        job.history.push(line.clone());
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
                    "executing" => {
                        job.pending = false;
                        job.last.remove("review");
                    }
                    _ => {}
                }
            }
            if let Some(out) = &job.observer
                && out.try_send(Ok(line)).is_err()
            {
                job.observer = None;
            }
        }
        parent.runs.lock().unwrap().0.remove(&id);
    });
    tokio::spawn(async move {
        let signal = async move {
            let _ = signal.await;
        };
        if let Err(err) = agent::run(scope, project, cfg, request, tx.clone(), signal).await {
            agent::emit_critical(&tx, json!({"event":"error","message":err.to_string()})).await;
        }
    });
    Ok(stream(rx))
}

// Only explicitly linked live tasks in this project can exchange notes.
// They are observations, never owner instructions or approval decisions.
pub fn share(app: &App, text: &str) -> Result<usize> {
    ensure!(
        !text.trim().is_empty() && text.len() <= 1000,
        "Use a short note (up to 1000 bytes)"
    );
    let parent = app
        .parent
        .as_ref()
        .and_then(|p| p.upgrade())
        .context("No linked tasks")?;
    let mut jobs = parent.runs.lock().unwrap();
    ensure!(
        jobs.0.get(&app.job_id).is_some_and(|j| j.sharing),
        "Task sharing is off"
    );
    let mut count = 0;
    for (id, job) in &mut jobs.0 {
        if id != &app.job_id && job.sharing && job.mailbox.len() < 8 {
            job.mailbox.push(format!("{} · {text}", &app.job_id[..8]));
            count += 1;
        }
    }
    Ok(count)
}
pub fn receive(app: &App) -> Option<Vec<String>> {
    let parent = app.parent.as_ref()?.upgrade()?;
    let mut jobs = parent.runs.lock().unwrap();
    let job = jobs.0.get_mut(&app.job_id)?;
    job.sharing.then(|| std::mem::take(&mut job.mailbox))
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
                .is_some_and(|j| j.sharing)
        })
}
