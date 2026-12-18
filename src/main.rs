mod agent;
mod bridge;
mod browser;
mod computer;
mod devices;
mod lab;
mod model;
mod policy;
mod product;
mod protocol;
mod provider;
mod quality;
mod runs;
mod service;
mod stop_intent;
mod transaction;
mod update;
mod vault;
mod workspace;

use agent::Project;
use anyhow::{Context, Result, bail, ensure};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use model::Settings;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    env, fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Mutex as AsyncMutex, oneshot};
use uuid::Uuid;

#[derive(Default, Serialize, Deserialize, Clone)]
struct SavedProvider {
    #[serde(default)]
    remember: bool,
    #[serde(skip)]
    session: Option<String>,
    endpoint: String,
    model: String,
}

#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
struct Preferences {
    previous_settings: Option<Settings>,
    onboarded: bool,
    lab_required: Vec<PathBuf>,
    cloud_confirmed: Option<String>,
    providers: Vec<SavedProvider>,
    settings: Settings,
    #[serde(skip)]
    connection_epoch: u64,
    recent: Vec<PathBuf>,
}
impl Preferences {
    fn public_providers(&self) -> Vec<Value> {
        self.providers
            .iter()
            .map(|p| {
                json!({"model":p.model, "endpoint":p.endpoint,
                   "remember":p.remember,"has_key":p.session.is_some()})
            })
            .collect()
    }
}
struct Shared {
    core: Arc<Core>,
    runs: Mutex<runs::Registry>,
    parent: Option<std::sync::Weak<Shared>>,
    job_id: String,
    stop_intent: Option<stop_intent::StopIntent>,
    review: Mutex<Option<agent::Review>>,
    inbox: Mutex<Option<agent::Inbox>>,
    lab_cancel: Mutex<Option<LabCancellation>>,
    cancel: Mutex<Option<(String, oneshot::Sender<()>)>>,
}
impl std::ops::Deref for Shared {
    type Target = Core;
    fn deref(&self) -> &Core {
        &self.core
    }
}
struct Core {
    changes: AsyncMutex<()>,
    _profile: fs::File,
    welcome: bool,
    recovered: bool,
    temporary: Mutex<Option<agent::PrivateChats>>,
    token: String,
    host: String,
    home: PathBuf,
    prefs: Mutex<Preferences>,
    client: reqwest::Client,
    network: Mutex<Option<devices::Network>>,
    busy: Arc<AsyncMutex<()>>,
    user_active: Mutex<std::time::Instant>,
    bg_last: Mutex<Option<std::time::Instant>>,
    bg_failures: Mutex<u32>,
    driver: AsyncMutex<()>,
    bridge: Mutex<Option<bridge::Grant>>,
    browser: Arc<browser::Browser>,
    browser_receipts: Mutex<BrowserReceipts>,
    sessions: Mutex<browser::Sessions>,
}
type App = Arc<Shared>;
#[derive(Default)]
struct BrowserReceipts(VecDeque<BrowserReceipt>);

struct BrowserReceipt {
    token: Uuid,
    scope: String,
    project: PathBuf,
    private: bool,
    expires: Instant,
}

impl BrowserReceipts {
    const MAX: usize = 16;
    const TTL: Duration = Duration::from_secs(600);

    fn issue(
        &mut self,
        scope: &str,
        expected_document: &str,
        project: PathBuf,
        private: bool,
        now: Instant,
    ) -> Option<String> {
        if expected_document.is_empty()
            || agent::public_browser_document(scope).as_deref() != Some(expected_document)
        {
            return None;
        }
        self.0.retain(|r| r.expires > now);
        if self.0.len() >= Self::MAX {
            self.0.pop_front();
        }
        let token = Uuid::new_v4();
        self.0.push_back(BrowserReceipt {
            token,
            scope: scope.into(),
            project,
            private,
            expires: now + Self::TTL,
        });
        Some(token.to_string())
    }

    fn take(
        &mut self,
        raw: &str,
        project: &std::path::Path,
        private: bool,
        now: Instant,
    ) -> Option<String> {
        self.0.retain(|r| r.expires > now);
        let token = Uuid::parse_str(raw).ok()?;
        let index = self.0.iter().position(|r| r.token == token)?;
        let r = self.0.remove(index)?;
        (r.project == project && r.private == private).then_some(r.scope)
    }
}

struct LabCancellation {
    review: Option<String>,
    request_id: Option<String>,
    sender: Option<oneshot::Sender<()>>,
}

fn lab_request_id(v: &Value) -> Result<Option<&str>> {
    if v["lab_run_id"].is_null() {
        return Ok(None);
    }
    let id = v["lab_run_id"].as_str().context("Invalid Lab run ID")?;
    ensure!(
        !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
        "Invalid Lab run ID",
    );
    Ok(Some(id))
}

/// Release the slot on cancellation, request disconnect and errors too.
struct LabLease(App);
impl Drop for LabLease {
    fn drop(&mut self) {
        self.0.lab_cancel.lock().unwrap().take();
    }
}
impl Shared {
    fn project(&self) -> Project {
        let root = self.prefs.lock().unwrap().recent[0].clone();
        Project::new(root, self.home.join("chats"))
    }
    fn update(&self, change: impl FnOnce(&mut Preferences)) -> Result<()> {
        self.update_if(|next| {
            change(next);
            true
        })
    }
    fn update_if(&self, change: impl FnOnce(&mut Preferences) -> bool) -> Result<()> {
        let mut prefs = self.prefs.lock().unwrap();
        let mut next = prefs.clone();
        if !change(&mut next) {
            return Ok(());
        }
        let bytes = serde_json::to_vec_pretty(&next)?;
        ensure!(bytes.len() <= 1_048_576, "Profile size limit exceeded");
        workspace::atomic_write(&self.home.join("preferences.json"), &bytes)?;
        let _ = workspace::atomic_write(&self.home.join("preferences.last-good.json"), &bytes);
        *prefs = next;
        Ok(())
    }
    fn resolve_key(&self, settings: &mut Settings, cfg: &Settings, v: &Value) -> Result<()> {
        settings.set_key(cfg, v)?;
        if settings.key.is_none() && v["forget_key"] != true {
            let row = self
                .prefs
                .lock()
                .unwrap()
                .providers
                .iter()
                .find(|p| p.endpoint == settings.endpoint)
                .cloned();
            if let Some(provider) = row {
                settings.key = provider.session;
            }
        }
        Ok(())
    }
    fn canonical_project_root(&self, root: PathBuf) -> Result<PathBuf> {
        let root = root.canonicalize().context("Не удалось открыть папку")?;
        ensure!(
            root.is_dir()
                && root.parent().is_some()
                && workspace::project_boundary(&root, &self.home),
            "Выберите папку проекта"
        );
        Ok(root)
    }
    fn select(&self, root: PathBuf) -> Result<()> {
        let root = self.canonical_project_root(root)?;
        self.persist_project(root)
    }
    fn persist_project(&self, root: PathBuf) -> Result<()> {
        self.update(|p| {
            p.recent.retain(|x| *x != root && x.exists());
            p.recent.insert(0, root);
            p.recent.truncate(10);
        })
    }
    async fn snapshot(&self, defer_files: bool) -> Result<Value> {
        let project = self.project();
        let files = if defer_files {
            Vec::new()
        } else {
            workspace::index(&project.root).await?
        };
        self.snapshot_project(&project, files, project.list()?)
    }
    fn snapshot_project(
        &self,
        project: &Project,
        files: Vec<String>,
        chats: Vec<Value>,
    ) -> Result<Value> {
        let prefs = self.prefs.lock().unwrap();
        ensure!(
            prefs.recent.first() == Some(&project.root),
            "Проект изменился"
        );
        Ok(
            json!({"version":env!("CARGO_PKG_VERSION"),"root":project.root,"files":files,"settings":prefs.settings,"recent":prefs.recent,
            "desktop":cfg!(target_os="macos"),"chats":chats,"driver":model::launcher().is_some()}),
        )
    }
}
fn param<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .with_context(|| format!("Нет параметра {key}"))
}

// Both owner and paired endpoints carry private responses, even when they fail.
async fn private_headers(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let mut response = next.run(request).await;
    let h = response.headers_mut();
    for (name, value) in [
        ("cache-control", "no-store"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "no-referrer"),
        ("cross-origin-resource-policy", "same-origin"),
        (
            "permissions-policy",
            "camera=(), microphone=(), geolocation=(), payment=(), usb=()",
        ),
    ] {
        h.insert(name, axum::http::HeaderValue::from_static(value));
    }
    response
}
async fn api(
    State(app): State<App>,
    Path(op): Path<String>,
    headers: HeaderMap,
    Json(v): Json<Value>,
) -> Response {
    let origin = format!("http://{}", app.host);
    if headers
        .get("origin")
        .is_some_and(|v| v.as_bytes() != origin.as_bytes())
        || headers.get("host").and_then(|s| s.to_str().ok()) != Some(&app.host)
        || !headers
            .get("x-earai")
            .and_then(|s| s.to_str().ok())
            .is_some_and(|t| devices::ct_eq(t, &app.token))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !policy::Principal::Owner.allows(&op, app.prefs.lock().unwrap().settings.cloud()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if op == "devices" {
        return api_result(
            devices::manage(&app, &v)
                .await
                .map(|value| Json(value).into_response()),
        );
    }
    api_result(perform(app, &op, v, None).await)
}
fn api_result(result: Result<Response>) -> Response {
    match result {
        Ok(res) => res,
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":e.to_string()})),
        )
            .into_response(),
    }
}

async fn perform(app: App, op: &str, v: Value, peer: Option<devices::Access>) -> Result<Response> {
    let app = if peer.is_none()
        && matches!(
            op,
            "review" | "lab_run" | "lab_stop" | "steer" | "compact" | "stop"
        ) {
        let target = app.runs.lock().unwrap().control(op, &v)?;
        target.unwrap_or(app)
    } else {
        app
    };
    let mut cfg = app.prefs.lock().unwrap().settings.clone();
    cfg.allow_shell = cfg.permit_commands;
    let idle = || {
        app.busy
            .clone()
            .try_lock_owned()
            .context("Дождитесь конца ответа или остановите генерацию")
    };
    let mut project = app.project();
    if matches!(op, "save" | "undo" | "delete" | "rename" | "terminal") {
        transaction::ready(&project)?;
    }
    if peer.is_none()
        && matches!(
            op,
            "send" | "chat" | "list" | "undo" | "rename" | "delete" | "memory"
        )
    {
        project.private = app.temporary.lock().unwrap().clone();
        ensure!(
            v["private"] != true || project.private.is_some(),
            "Private session ended"
        );
        if project.private.is_some() {
            if op == "memory" {
                return Ok(Json(json!([])).into_response());
            }
            cfg.memory = false;
        }
    }
    let actor = peer.as_ref().map(|p| p.id.clone()).unwrap_or_default();
    if let Some(device) = &peer {
        ensure!(
            (policy::Principal::Device {
                edit: device.edit,
                browser: device.browser.is_some()
            })
            .allows(op, cfg.cloud()),
            "Cloud access is disabled on paired devices"
        );
        ensure!(
            device.root == project.root && devices::valid(&app, device),
            "Сеанс завершён"
        );
        cfg.mode = match v["mode"].as_str() {
            Some("agent") if device.edit => "agent",
            Some("chat") => "chat",
            _ => "plan",
        }
        .into();
        cfg.allow_shell = false;
    } else if let Some(root) = v["root"].as_str() {
        ensure!(
            std::path::Path::new(root) == project.root,
            "Папка проекта изменилась. Обновите окно."
        );
    }
    let browser = match &peer {
        Some(device) => device.browser.clone(),
        None if matches!(op, "browser" | "frames" | "send")
            && (v["browser_chat"].is_string() || (op == "send" && v["background"] == true)) =>
        {
            let id = v["id"].as_str().unwrap_or("");
            let key = if op == "send" && !id.is_empty() {
                id.to_owned()
            } else if let Some(key) = v["browser_chat"].as_str() {
                ensure!(
                    op != "send" || key.is_empty() || key.starts_with("draft:"),
                    "Invalid draft browser"
                );
                key.to_owned()
            } else {
                format!("draft:{}", Uuid::new_v4())
            };
            Some(app.sessions.lock().unwrap().get(&key)?)
        }
        None => Some(app.browser.clone()),
    };
    let value = match op {
        "desktop_access" if peer.is_none() => computer::access_report(),
        "runs" if peer.is_none() => app.runs.lock().unwrap().listing(),
        "watch" if peer.is_none() => {
            return app
                .runs
                .lock()
                .unwrap()
                .watch(param(&v, "id")?, v["turn_id"].as_str());
        }
        "doctor" if peer.is_none() => product::diagnose(&app).await,
        "welcome" if peer.is_none() => {
            app.update(|p| p.onboarded = true)?;
            json!(true)
        }
        "private" if peer.is_none() => {
            let _guard = idle()?;
            let enable = v["enable"].as_bool().context("Expected session state")?;
            let mut session = app.temporary.lock().unwrap();
            if enable {
                session.get_or_insert_with(Default::default);
            } else {
                session.take();
            }
            project.private = session.clone();
            app.browser_receipts.lock().unwrap().0.clear();
            *app.sessions.lock().unwrap() = Default::default();
            json!({"active":enable,"chats":project.list()?})
        }
        "lab_info" if peer.is_none() => {
            let mut info = lab::info(&project.root).await;
            info["required"] = json!(
                app.prefs
                    .lock()
                    .unwrap()
                    .lab_required
                    .contains(&project.root)
            );
            info
        }
        "lab_require" if peer.is_none() => {
            let _guard = idle()?;
            let required = v["required"].as_bool().context("Missing policy")?;
            app.update(|p| {
                p.lab_required.retain(|path| path != &project.root);
                if required {
                    p.lab_required.push(project.root);
                }
            })?;
            json!(true)
        }
        "lab_stop" if peer.is_none() => {
            let review = v["id"].as_str().filter(|id| !id.is_empty());
            let request_id = lab_request_id(&v)?;
            let mut slot = app.lab_cancel.lock().unwrap();
            let sender = slot
                .as_mut()
                .filter(|active| {
                    active.review.as_deref() == review && active.request_id.as_deref() == request_id
                })
                .and_then(|active| active.sender.take());
            // Keep the matching lease until its request actually unwinds.
            json!(sender.is_some_and(|sender| sender.send(()).is_ok()))
        }
        "lab_prepare" | "lab_pull" if peer.is_none() => {
            let _guard = idle()?;
            let runtime = param(&v, "runtime")?;
            let ticket = v["ticket"].as_str().unwrap_or("");
            let (tx, rx) = oneshot::channel();
            *app.lab_cancel.lock().unwrap() = Some(LabCancellation {
                review: None,
                request_id: None,
                sender: Some(tx),
            });
            let _lease = LabLease(app.clone());
            tokio::select! {
                _=rx=>bail!("Остановлено"),
                data=async{if op=="lab_pull"{lab::pull(&project.root,runtime).await}else{lab::deps::prepare(&project.root,runtime,ticket).await}}=>data?,
            }
        }
        "lab_run" if peer.is_none() => {
            let id = v["id"].as_str().unwrap_or("");
            let request_id = lab_request_id(&v)?;
            let _guard = if id.is_empty() { Some(idle()?) } else { None };
            let cmd = param(&v, "command")?;
            let runtime = param(&v, "runtime")?;
            let sample = id.is_empty() && v["sample"] == true;
            let claim_lab = || -> Result<oneshot::Receiver<()>> {
                let mut slot = app.lab_cancel.lock().unwrap();
                ensure!(slot.is_none(), "Lab is busy");
                let (tx, rx) = oneshot::channel();
                *slot = Some(LabCancellation {
                    review: (!id.is_empty()).then(|| id.to_owned()),
                    request_id: request_id.map(str::to_owned),
                    sender: Some(tx),
                });
                Ok(rx)
            };
            let (change, lifetime, rx) = if id.is_empty() {
                (None, None, claim_lab()?)
            } else {
                ensure!(
                    app.cancel
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|(actor, _)| actor.is_empty()),
                    "Invalid review"
                );
                let pending = app.review.lock().unwrap();
                let review = pending
                    .as_ref()
                    .filter(|r| r.id == id)
                    .context("No matching pending change")?;
                let change = review
                    .change
                    .clone()
                    .context("No matching pending change")?;
                // Match the decision endpoint's review → Lab lock order:
                // once this review is validated it cannot be approved before
                // this comparison claims its lease.
                (
                    Some(change),
                    Some(review.lifetime.subscribe()),
                    claim_lab()?,
                )
            };
            let _lease = LabLease(app.clone());
            let review_ended = async move {
                if let Some(mut lifetime) = lifetime {
                    let _ = lifetime.changed().await;
                } else {
                    std::future::pending::<()>().await;
                }
            };
            let result = tokio::select! {
                biased;
                _=rx=>Err(anyhow::anyhow!("Остановлено")),
                _=review_ended=>Err(anyhow::anyhow!("Остановлено: проверка больше не активна")),
                r=async{ if sample {lab::sample().await} else {lab::run(&project.root,runtime,cmd,change).await} }=>r
            };
            let mut result = result?;
            result["allowed"] = json!(
                result["after"]["exit"] == 0
                    && (!app
                        .prefs
                        .lock()
                        .unwrap()
                        .lab_required
                        .contains(&project.root)
                        || lab::may_apply(&project.root, &cfg.runtime, &result)?)
            );
            if !id.is_empty() {
                let mut pending = app.review.lock().unwrap();
                let review = pending
                    .as_mut()
                    .filter(|r| r.id == id)
                    .context("Review expired")?;
                review.report = Some(result.clone());
            }
            result
        }
        "update_check" if peer.is_none() => update::check(cfg.update_channel.as_deref()).await,
        "update_install" if peer.is_none() => {
            let lock = idle()?;
            transaction::ready(&project)?;
            ensure!(
                app.temporary.lock().unwrap().is_none() && app.lab_cancel.lock().unwrap().is_none(),
                "Close private chat and stop Lab first."
            );
            let result =
                update::install(param(&v, "latest")?, cfg.update_channel.as_deref()).await?;
            // Prevent another task from starting during the scheduled exit.
            std::mem::forget(lock);
            result
        }
        "memory" if peer.is_none() => {
            let q = v["query"].as_str().unwrap_or_default().to_owned();
            json!(tokio::task::spawn_blocking(move || project.recall("", &q, 30)).await?)
        }
        "bridge" if peer.is_none() => {
            bridge::configure(&app, v["action"].as_str().unwrap_or("status"))
        }
        "init" => {
            // Only the owner's ordinary UI can resolve its OS appearance. Headless
            // reads and paired browsers never change a host's legacy preference.
            if peer.is_none()
                && let Some(theme @ ("light" | "dark")) = v["legacy_theme_hint"].as_str()
            {
                app.update_if(|p| {
                    let mut changed = false;
                    for s in std::iter::once(&mut p.settings).chain(p.previous_settings.as_mut()) {
                        if s.theme == "system" {
                            s.theme = theme.into();
                            changed = true;
                        }
                    }
                    changed
                })?;
            }
            let mut data = app.snapshot(v["deferFiles"] == true).await?;
            if peer.is_none() {
                data["forced_channel"] = json!(update::forced_channel());
                data["has_key"] = json!(cfg.key.is_some());
                data["welcome"] = json!(app.welcome && !app.prefs.lock().unwrap().onboarded);
                data["cloud_confirmed"] = json!(app.prefs.lock().unwrap().cloud_confirmed);
                data["cloudConfirmed"] = json!(app.prefs.lock().unwrap().cloud_confirmed);
                let prefs = app.prefs.lock().unwrap().clone();
                data["providers"] = json!(prefs.public_providers());
                data["previous_settings"] = json!(prefs.previous_settings);
                data["recovery_error"] = json!(if app.busy.try_lock().is_ok() {
                    transaction::ready(&project).err().map(|e| e.to_string())
                } else {
                    None
                });
                data["recovered"] = json!(app.recovered);
                if let Some(session) = app.temporary.lock().unwrap().clone() {
                    project.private = Some(session);
                    data["private"] = json!(true);
                    data["chats"] = json!(project.list()?);
                }
            }
            if let Some(device) = &peer {
                ensure!(
                    device.root == app.project().root && devices::valid(&app, device),
                    "Сеанс завершён"
                );
                data["root"] = json!(device.root.file_name().unwrap().to_string_lossy());
                data["recent"] = json!([]);
                data["driver"] = json!(false);
                data["remote"] = json!(true);
                data["session"] = json!(device.id);
                data["browser"] = json!(device.browser.is_some());
                data["edit"] = json!(device.edit);
                data["settings"]["mode"] = json!(if device.edit { "agent" } else { "plan" });
                data["settings"]["endpoint"] = json!("");
            }
            data
        }
        "open" => {
            ensure!(peer.is_none(), "Only available on the host");
            let _lock = idle()?;
            let root = app.canonical_project_root(PathBuf::from(param(&v, "path")?))?;
            let target = Project::new(root.clone(), app.home.join("chats"));
            let files = if v["deferFiles"] == true {
                // Even the deferred path must be readable before committing.
                fs::read_dir(&root).context("Не удалось открыть папку")?;
                Vec::new()
            } else {
                workspace::index(&root).await?
            };
            let chats = target.list()?;
            app.browser
                .reset_after(|| {
                    ensure!(
                        app.canonical_project_root(root.clone())? == root,
                        "Проект изменился"
                    );
                    app.persist_project(root.clone())?;
                    // Revoke old-project authority only after persistence succeeds.
                    devices::shutdown(&app);
                    app.bridge.lock().unwrap().take();
                    app.browser_receipts.lock().unwrap().0.clear();
                    *app.sessions.lock().unwrap() = Default::default();
                    app.temporary.lock().unwrap().take();
                    Ok(())
                })
                .await?;
            crate::transaction::recover_transactions(&target);
            recover_queued(&app, &target);
            // Recovery can update chat history; a second listing failure does
            // not turn a committed selection into an apparent failed switch.
            app.snapshot_project(&target, files, target.list().unwrap_or(chats))?
        }
        "files" => {
            let files = workspace::index(&project.root).await?;
            ensure!(project.root == app.project().root, "Проект изменился");
            if let Some(device) = &peer {
                ensure!(devices::valid(&app, device), "Сеанс завершён");
            }
            json!(files)
        }
        "read" => json!({"content":workspace::read(&project.root,param(&v,"path")?)?}),
        "save" => {
            let _lock = idle()?;
            let change = workspace::Change {
                path: param(&v, "path")?.into(),
                before: Some(param(&v, "before")?.into()),
                after: param(&v, "after")?.into(),
            };
            ensure!(
                change.after.len() <= 512 * 1024 && !change.after.contains('\0'),
                "Нужен текст до 512 КБ"
            );
            if peer.is_some() {
                let lab_required = {
                    let prefs = app.prefs.lock().unwrap();
                    prefs.lab_required.contains(&project.root)
                };
                ensure!(
                    !lab_required,
                    "Lab-required projects must be edited from the host"
                );
                ensure!(
                    !change
                        .path
                        .split(['/', '\\'])
                        .any(|component| component.len() > 1 && component.starts_with('.')),
                    "Hidden files can only be edited from the host"
                );
                quality::agent_check(&change, true)?;
            }
            change.apply(&project.root, false)?;
            json!(true)
        }
        "list" => json!(project.list()?),
        "chat" => {
            let id = param(&v, "id")?;
            let chat = project.get(id)?;
            let mut view = chat.public();
            if peer.is_none()
                && project.private.is_none()
                && chat.id == id
                && !app.runs.lock().unwrap().contains_chat(id)
                && let Some(last) = view["turns"]
                    .as_array_mut()
                    .and_then(|turns| turns.last_mut())
            {
                match agent::manual_draft_tail(&project, &chat) {
                    Ok(tail) if !tail.is_empty() => last["manual_draft_tail"] = json!(tail),
                    Err(_) => last["manual_draft_incomplete"] = json!(true),
                    Ok(_) => {}
                }
            }
            view
        }
        "rename" => {
            let _lock = idle()?;
            let mut c = project.get(param(&v, "id")?)?;
            c.title = param(&v, "title")?.trim().chars().take(90).collect();
            ensure!(!c.title.is_empty(), "Введите название");
            project.save(&c)?;
            c.public()
        }
        "delete" => {
            let _lock = idle()?;
            project.remove(param(&v, "id")?)?;
            json!(true)
        }
        "undo" => {
            let _lock = idle()?;
            if peer.is_some() {
                let chat = project.get(param(&v, "id")?)?;
                let change = chat
                    .undo
                    .get(param(&v, "step")?)
                    .context("Откат недоступен")?;
                ensure!(
                    !app.prefs
                        .lock()
                        .unwrap()
                        .lab_required
                        .contains(&project.root),
                    "Lab-required projects must be edited from the host"
                );
                ensure!(
                    !change
                        .path
                        .split(['/', '\\'])
                        .any(|c| c.starts_with('.') && c != "."),
                    "Hidden files require manual review"
                );
                ensure!(
                    !crate::quality::is_test_path(&change.path),
                    "Existing tests are protected"
                );
            }
            project.undo(param(&v, "id")?, param(&v, "step")?)?
        }
        "unlock_provider" if peer.is_none() => {
            let _lock = idle()?;
            let endpoint = param(&v, "endpoint")?.to_owned();
            let saved = app
                .prefs
                .lock()
                .unwrap()
                .providers
                .iter()
                .find(|p| p.endpoint == endpoint && p.remember)
                .cloned()
                .context("No saved key for this provider")?;
            let key = if let Some(session) = saved.session {
                session
            } else {
                let home = app.home.clone();
                tokio::task::spawn_blocking(move || vault::read(&home, &saved.endpoint)).await??
            };
            let mut prefs = app.prefs.lock().unwrap();
            let row = prefs
                .providers
                .iter_mut()
                .find(|p| p.endpoint == endpoint && p.remember)
                .context("Provider changed")?;
            row.session = Some(key.clone());
            if prefs.settings.endpoint == endpoint && prefs.settings.key.as_ref() != Some(&key) {
                prefs.settings.key = Some(key);
                prefs.connection_epoch = prefs.connection_epoch.wrapping_add(1);
            }
            json!({"has_key":prefs.settings.key.is_some(),"providers":prefs.public_providers()})
        }
        "compact" if peer.is_none() => app
            .inbox
            .lock()
            .unwrap()
            .as_mut()
            .context("This task is no longer accepting updates")?
            .request_compaction(&v)?,
        "steer" if peer.is_none() => {
            let mut inbox = app.inbox.lock().unwrap();
            let inbox = inbox
                .as_mut()
                .context("This task is no longer accepting updates")?;
            let receipt = inbox.push(&v);
            if inbox.pending()
                && let Some(review) = app.review.lock().unwrap().take()
            {
                let _ = review.response.send(agent::Decision::Superseded);
            }
            receipt?
        }
        "appearance" => {
            ensure!(peer.is_none(), "Only available on the host");
            let theme = param(&v, "theme")?;
            ensure!(matches!(theme, "light" | "dark"), "Invalid theme");
            // A visual preference does not change an active task or its connection grant.
            app.update_if(|p| {
                if p.settings.theme == theme {
                    return false;
                }
                p.settings.theme = theme.to_owned();
                true
            })?;
            json!({"theme": theme})
        }
        "settings" | "restore_settings" => {
            ensure!(peer.is_none(), "Only available on the host");
            let _lock = idle()?;
            let prefs = app.prefs.lock().unwrap().clone();
            let mut s: Settings = if op == "restore_settings" {
                prefs.previous_settings.context("No previous settings")?
            } else {
                serde_json::from_value(v["settings"].clone())?
            };
            // Old snapshots may predate the first ordinary UI launch. Preserve a
            // known explicit host choice on restore; headless legacy fallback is dark.
            if op == "restore_settings" && s.theme == "system" {
                s.theme = if cfg.theme == "light" {
                    "light"
                } else {
                    "dark"
                }
                .into();
            }
            ensure!(
                matches!(s.theme.as_str(), "light" | "dark"),
                "Invalid theme"
            );
            s.check()?;
            app.resolve_key(&mut s, &cfg, &v)?;
            if s.endpoint != cfg.endpoint
                || s.model != cfg.model
                || v.get("api_key").is_some()
                || v["forget_key"] == true
            {
                app.bridge.lock().unwrap().take();
            }
            if s.cloud() && s.endpoint != cfg.endpoint {
                devices::shutdown(&app);
            }
            let stored = prefs
                .providers
                .iter()
                .any(|p| p.endpoint == s.endpoint && p.remember);
            ensure!(
                prefs
                    .providers
                    .iter()
                    .filter(|p| p.remember && p.endpoint != s.endpoint)
                    .count()
                    < 12
                    || v["remember_key"] != true,
                "Forget a saved key before adding another connection."
            );
            // A typed session override must not delete or silently overwrite
            // a previously saved key. Only Forget removes an existing key.
            let save_key = v["forget_key"] != true && v["remember_key"] == true;
            let remember = v["forget_key"] != true && (stored || save_key);
            let vault_warning = if save_key && (!stored || v.get("api_key").is_some()) {
                let key = s.key.as_deref().context("Enter a key before saving it")?;
                vault::write(&app.home, &s.endpoint, Some(key))?
            } else if stored && !remember {
                vault::write(&app.home, &s.endpoint, None)?
            } else {
                None
            };
            app.update(|p| {
                if serde_json::to_value(&p.settings).ok() != serde_json::to_value(&s).ok() {
                    let mut previous = p.settings.clone();
                    previous.key = None;
                    p.previous_settings = Some(previous);
                }
                p.settings = s.clone();
                p.connection_epoch = p.connection_epoch.wrapping_add(1);
                p.providers.retain(|e| e.endpoint != s.endpoint);
                p.providers.push(SavedProvider {
                    endpoint: s.endpoint.clone(),
                    model: s.model.clone(),
                    remember,
                    session: s.key.clone(),
                });
                if p.providers.len() > 12
                    && let Some(i) = p.providers[..p.providers.len() - 1]
                        .iter()
                        .position(|p| !p.remember)
                {
                    p.providers.remove(i);
                }
            })?;
            let prefs = app.prefs.lock().unwrap();
            let mut response = json!(s);
            response["profile"] = json!({"providers":prefs.public_providers(),"has_key":s.key.is_some(),"previous_settings":prefs.previous_settings});
            if let Some(warning) = vault_warning {
                log_line(&app.home, &warning);
                response["profile"]["vault_warning"] = json!(warning);
            }
            response
        }
        "status" => {
            let ambient = peer.is_none()
                && [
                    "endpoint",
                    "model",
                    "api_key",
                    "forget_key",
                    "remember_key",
                    "mode",
                ]
                .iter()
                .all(|field| v.get(field).is_none());
            let (mut s, epoch) = if ambient {
                let prefs = app.prefs.lock().unwrap();
                (prefs.settings.clone(), Some(prefs.connection_epoch))
            } else {
                (cfg.clone(), None)
            };
            if peer.is_none()
                && let Some(url) = v["endpoint"].as_str()
            {
                s.endpoint = url.into();
                // Settings owns the custom cloud grant. A model probe must
                // not opt in an endpoint or reuse the active endpoint's grant.
                s.custom_provider =
                    cfg.custom_provider && url.trim().trim_end_matches('/') == cfg.endpoint;
                if let Some(model) = v["model"].as_str().filter(|m| !m.is_empty()) {
                    s.model = model.to_string();
                }
                s.check()?;
                app.resolve_key(&mut s, &cfg, &v)?;
            }
            match s.models(&app.client).await {
                Ok(models) if models.is_empty() => {
                    json!({"online":false,"manual":true,"models":[]})
                }
                Ok(mut models) => {
                    let selected = models.iter_mut().find(|m| m.id == s.model);
                    if let Some(m) = selected.as_deref()
                        && m.source != "runtime"
                        && let Some(limit) = s.active_context(&app.client).await
                        && let Some(m) = selected
                    {
                        m.context = Some(limit);
                        m.source = "runtime";
                    }
                    let matched = models.iter().find(|m| m.id == s.model);
                    let ctx = matched.and_then(|m| m.context);
                    let mut effective = None;
                    if let (Some(c), Some(epoch)) = (ctx, epoch) {
                        let target = c.clamp(1024, 2_097_152);
                        let synced = app.update_if(|p| {
                            let active = &mut p.settings;
                            // A Settings preview must not change another provider's budgets,
                            // including when Settings changed while discovery was in flight.
                            if p.connection_epoch != epoch
                                || !active.context_auto
                                || active.endpoint != s.endpoint
                                || active.model != s.model
                                || active.key != s.key
                                || active.context_limit == target
                            {
                                return false;
                            }
                            active.context_limit = target;
                            if active.max_tokens >= target {
                                active.max_tokens = (target / 2).clamp(256, 16384);
                            }
                            true
                        });
                        if synced.is_ok() {
                            let prefs = app.prefs.lock().unwrap();
                            let active = &prefs.settings;
                            if prefs.connection_epoch == epoch
                                && active.context_auto
                                && active.context_limit == target
                                && active.model == s.model
                                && active.endpoint == s.endpoint
                                && active.key == s.key
                            {
                                effective = Some(
                                    json!({"context_limit":target,"max_tokens":active.max_tokens}),
                                );
                            }
                        }
                    }
                    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
                    json!({"online":true,"models":ids,"model_info":models,"context":ctx,
                      "source":matched.map(|m|m.source),"trained":matched.and_then(|m|m.trained),"effective":effective})
                }
                Err(e) => json!({"online":false,"models":[],"message":e.to_string()}),
            }
        }
        "up" | "down" => {
            ensure!(peer.is_none(), "Only available on the host");
            let _guard = app.driver.try_lock().context("Драйвер уже занят")?;
            let _lock = idle()?;
            ensure!(cfg.qwen(), "Выберите профиль Qwen4");
            if op == "up" && cfg.models(&app.client).await.is_ok() {
                bail!("Сервер уже запущен");
            }
            model::driver(op).await?;
            json!(true)
        }
        "frames" => {
            let mut frames = browser
                .context("Доступ к браузеру отключён")?
                .subscribe()
                .await?;
            let (tx, rx) = tokio::sync::mpsc::channel::<
                std::result::Result<axum::body::Bytes, std::convert::Infallible>,
            >(1);
            tokio::spawn(async move {
                let end = async {
                    if let Some(device) = peer {
                        device.ended().await
                    } else {
                        std::future::pending::<()>().await
                    }
                };
                tokio::select! {
                    biased;
                    _=end=>(),
                    _=tx.closed()=>(),
                    _=async{
                        while frames.changed().await.is_ok(){
                            let Ok(slot)=tx.reserve().await else {break};
                            slot.send(Ok(frames.borrow_and_update().clone()));
                        }
                    }=>()
                }
            });
            return Ok((
                [
                    ("content-type", "application/octet-stream"),
                    ("x-accel-buffering", "no"),
                ],
                Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx)),
            )
                .into_response());
        }
        "browser" => {
            let driver = browser.context("Доступ к браузеру отключён")?;
            let view = if v["action"] == "task_scope" {
                ensure!(peer.is_none(), "Only available on the host");
                let expected = v["document"].as_str().filter(|s| !s.is_empty());
                let prior_private = app.temporary.lock().unwrap().clone();
                let scoped = driver.request(&app.host, "scope", &json!({})).await?;
                let receipt =
                    scoped["scope"]
                        .as_str()
                        .zip(expected)
                        .and_then(|(scope, expected)| {
                            if app.project().root != project.root {
                                return None;
                            }
                            let temporary = app.temporary.lock().unwrap();
                            let same_session = match (&*temporary, &prior_private) {
                                (Some(current), Some(prior)) => Arc::ptr_eq(current, prior),
                                (None, None) => true,
                                _ => false,
                            };
                            if !same_session {
                                return None;
                            }
                            app.browser_receipts.lock().unwrap().issue(
                                scope,
                                expected,
                                project.root.clone(),
                                prior_private.is_some(),
                                Instant::now(),
                            )
                        });
                json!({"scope":receipt})
            } else {
                driver
                    .human(&app.host, &v, || {
                        ensure!(
                            peer.as_ref().is_none_or(|p| devices::valid(&app, p))
                                && project.root == app.project().root,
                            "Сеанс завершён"
                        );
                        Ok(())
                    })
                    .await?
            };
            ensure!(
                peer.as_ref().is_none_or(|p| devices::valid(&app, p))
                    && project.root == app.project().root,
                "Сеанс завершён"
            );
            view
        }
        "terminal" => {
            ensure!(peer.is_none(), "Only available on the host");
            let _lock = idle()?;
            let (tx, rx) = oneshot::channel();
            *app.cancel.lock().unwrap() = Some((actor, tx));
            let result = tokio::select! {
                _=rx=>Err(anyhow::anyhow!("Остановлено")),
                r=workspace::shell(&project.root,param(&v,"command")?,cfg.language=="en")=>r
            };
            app.cancel.lock().unwrap().take();
            json!({"output":result?})
        }
        "stop" => {
            let mut cancel = app.cancel.lock().unwrap();
            ensure!(
                peer.is_none() || cancel.as_ref().is_some_and(|(id, _)| id == &actor),
                "Другой сеанс"
            );
            if stop_intent::request_stop(&mut cancel, app.stop_intent.as_ref())? {
                // End the review now, not when the agent finishes unwinding.
                // The comparison's own lease stays held until its future exits.
                app.review.lock().unwrap().take();
            }
            json!(true)
        }
        "review" => {
            ensure!(
                app.cancel
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|(id, _)| id == &actor),
                "Другой сеанс"
            );
            let mut pending = app.review.lock().unwrap();
            ensure!(
                pending.as_ref().is_some_and(|r| v["id"] == r.id),
                "Запрос больше не активен"
            );
            ensure!(app.lab_cancel.lock().unwrap().is_none(), "Lab is busy");
            let report = pending.as_ref().and_then(|r| r.report.clone());
            let decision = if v["revise"] == true {
                agent::Decision::Revise(report.context("Run a comparison first")?)
            } else if v["approve"] == true {
                if pending.as_ref().is_some_and(|r| r.change.is_some())
                    && app
                        .prefs
                        .lock()
                        .unwrap()
                        .lab_required
                        .contains(&project.root)
                {
                    ensure!(
                        report.as_ref().is_some_and(|r| r["allowed"] == true),
                        "This project requires passing tests in the agent environment"
                    );
                }
                ensure!(
                    report.as_ref().is_none_or(|r| r["after"]["exit"] == 0),
                    "Check failed. Send the results back for revision."
                );
                agent::Decision::Approve(report)
            } else {
                agent::Decision::Decline
            };
            let _ = pending.take().unwrap().response.send(decision);
            json!(true)
        }
        "send" => {
            *app.user_active.lock().unwrap() = std::time::Instant::now();
            let public_receipt = if peer.is_none() && v["browser"] == true {
                v["browser_scope"].as_str().and_then(|receipt| {
                    app.browser_receipts.lock().unwrap().take(
                        receipt,
                        &project.root,
                        project.private.is_some(),
                        Instant::now(),
                    )
                })
            } else {
                None
            };
            let background = peer.is_none()
                && v["background"] == true
                && project.private.is_none()
                && cfg.mode == "agent";
            let sharing = v["sharing"] == true;
            let lock = if background { None } else { Some(idle()?) };
            ensure!(
                cfg.endpoint == app.prefs.lock().unwrap().settings.endpoint,
                "Provider changed. Try again."
            );
            ensure!(
                !cfg.cloud()
                    || (peer.is_none()
                        && (v["confirm_endpoint"] == cfg.endpoint
                            || app.prefs.lock().unwrap().cloud_confirmed.as_deref()
                                == Some(cfg.endpoint.as_str()))),
                "Confirm the cloud provider for this request."
            );
            if peer.is_none()
                && v["remember_endpoint"] == true
                && v["confirm_endpoint"] == cfg.endpoint
            {
                app.update(|p| p.cloud_confirmed = Some(cfg.endpoint.clone()))?;
            }
            cfg.memory &= !cfg.cloud() && peer.is_none();
            if let Some(name) = v.get("desktop") {
                cfg.desktop = Some(computer::grant(
                    name.as_str().context("Expected desktop app")?,
                    &cfg.endpoint,
                    peer.is_none()
                        && cfg.mode == "agent"
                        && project.private.is_none()
                        && !sharing
                        && v.get("after_turn").is_none()
                        && v["root"]
                            .as_str()
                            .is_some_and(|s| std::path::Path::new(s) == project.root),
                )?);
            }
            cfg.show_project_file = peer.is_none() && cfg.mode == "agent";
            if v["long_task"] == true {
                ensure!(
                    peer.is_none() && cfg.mode == "agent",
                    "Long tasks require the owner in agent mode"
                );
                cfg.long_task = true;
            }
            if v["autonomous"] == true {
                ensure!(
                    peer.is_none()
                        && (!cfg.cloud()
                            || v["confirm_endpoint"] == cfg.endpoint
                            || app.prefs.lock().unwrap().cloud_confirmed.as_deref()
                                == Some(cfg.endpoint.as_str()))
                        && cfg.mode == "agent"
                        && v["root"]
                            .as_str()
                            .is_some_and(|r| std::path::Path::new(r) == project.root),
                    "Autonomy requires the owner device, agent mode and a confirmed endpoint"
                );
                cfg.autonomous = true;
                cfg.allow_untested = v["allow_untested"] == true;
                cfg.protect_tests = true;
            }
            if cfg.mode == "agent" {
                if peer.is_none()
                    && v["browser"] == true
                    && let Some(b) = &browser
                {
                    cfg.web_scope = b.request(&app.host, "scope", &json!({})).await?["scope"]
                        .as_str()
                        .filter(|scope| {
                            agent::browser_scope_for_task(
                                scope,
                                public_receipt.as_deref().or_else(|| {
                                    // Invalid receipts must not become a legacy local grant.
                                    (!v["browser_scope"].is_null()).then_some("")
                                }),
                                cfg.autonomous,
                            )
                        })
                        .map(str::to_owned);
                }
                // The browser driver is shared app state: agent-mode
                // turns may open it themselves. Without a UI-opened
                // page there is no authorized web scope, so browser
                // actions still ask the owner before running.
                cfg.browser = browser;
            }
            let request: agent::Request = serde_json::from_value(v)?;
            ensure!(
                request.team == 0 || peer.is_none(),
                "Reviewers are local only"
            );
            ensure!(
                background || request.after_turn.is_none(),
                "Dependencies require an owner Agent task"
            );
            if background {
                return runs::start(&app, project, cfg, request, sharing);
            }
            let (tx, rx) = tokio::sync::mpsc::channel(512);
            let (stop, signal) = oneshot::channel();
            *app.cancel.lock().unwrap() = Some((actor, stop));
            if peer.as_ref().is_some_and(|p| !devices::valid(&app, p)) {
                app.cancel.lock().unwrap().take();
                bail!("Сеанс завершён");
            }
            tokio::spawn(async move {
                let signal = async move {
                    if let Some(device) = peer {
                        tokio::select! { _=signal=>(), _=device.ended()=>() }
                    } else {
                        let _ = signal.await;
                    }
                };
                if let Err(e) =
                    agent::run(app.clone(), project, cfg, request, tx.clone(), signal).await
                {
                    log_line(&app.home, &format!("run failed: {e}"));
                    agent::emit(&tx, json!({"event":"error","message":e.to_string()}));
                }
                app.cancel.lock().unwrap().take();
                drop(lock);
            });
            return Ok(runs::stream(rx));
        }
        _ => bail!("Неизвестная операция"),
    };
    Ok(([("cache-control", "no-store")], Json(value)).into_response())
}

fn surface() -> Router<App> {
    Router::new()
        .route("/",get(|State(app):State<App>|async move{
            ([("content-security-policy","default-src 'self'; frame-ancestors 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; base-uri 'none'; form-action 'none'; object-src 'none'"),("referrer-policy","no-referrer"),("cache-control","no-store")],Html(if app.prefs.lock().unwrap().settings.language=="en"{include_str!("../ui/index.en.html")}else{include_str!("../ui/index.html")}))
        }))
        .route("/style.css",get(||async{([("content-type","text/css")],concat!(include_str!("../ui/style.css"),"\n",include_str!("../ui/studio.css")))}))
        .route("/app.js",get(||async{([("content-type","text/javascript")],include_str!("../ui/bundle.js"))}))
        .route("/app.en.js",get(||async{([("content-type","text/javascript")],include_str!("../ui/bundle.en.js"))}))
        .route("/EARAI.png",get(||async{([("content-type","image/png")],include_bytes!("../ui/EARAI.png").as_slice())}))
        .route("/cyrillic.woff2",get(||async{([("content-type","font/woff2")],include_bytes!("../ui/cyrillic.woff2").as_slice())}))
        .route("/latin.woff2",get(||async{([("content-type","font/woff2")],include_bytes!("../ui/latin.woff2").as_slice())}))
        .route("/golos-text.woff2",get(||async{([("content-type","font/woff2")],include_bytes!("../ui/golos-text.woff2").as_slice())}))
        .route("/mono-latin.woff2",get(||async{([("content-type","font/woff2")],include_bytes!("../ui/mono-latin.woff2").as_slice())}))
        .route("/mono-cyrillic.woff2",get(||async{([("content-type","font/woff2")],include_bytes!("../ui/mono-cyrillic.woff2").as_slice())}))
        .route("/icon-192.png",get(||async{([("content-type","image/png")],include_bytes!("../ui/icon-192.png").as_slice())}))
        .route("/icon-512.png",get(||async{([("content-type","image/png")],include_bytes!("../ui/icon-512.png").as_slice())}))
        .route("/manifest.webmanifest",get(||async{([("content-type","application/manifest+json")],include_str!("../ui/manifest.webmanifest"))}))
}

fn profile_home() -> PathBuf {
    env::var_os("EARAI_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(
                env::var_os("HOME")
                    .or_else(|| env::var_os("USERPROFILE"))
                    .unwrap_or_else(|| ".".into()),
            )
            .join(if cfg!(target_os = "macos") {
                "Library/Application Support/EARAI"
            } else {
                ".local/share/earai"
            })
        })
}

async fn start() -> Result<(String, bool)> {
    let mut web = false;
    let mut show_lab = false;
    let mut path = None;
    let mut port = 0;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--web" | "--worker" => web = true,
            "--lab" => show_lab = true,
            "--port" => port = args.next().context("Укажите порт")?.parse::<u16>()?,
            "-h" | "--help" => {
                println!(
                    "earai [--web | --background | --stop-service] [--lab] [--port PORT] [ПАПКА]\nearai --check-change < change.json"
                );
                std::process::exit(0)
            }
            other if other.starts_with("-psn_") => (),
            other => path = Some(PathBuf::from(other)),
        }
    }
    let home = profile_home();
    fs::create_dir_all(&home)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Best-effort: per-file 0600 permissions cover the data if this fails.
        let _ = fs::set_permissions(&home, fs::Permissions::from_mode(0o700));
    }
    let home = home.canonicalize()?;
    install_log(&home);
    let profile = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join(".session.lock"))?;
    profile
        .try_lock()
        .context("EarCode is already using this profile. Open its existing window.")?;
    let (mut prefs, recovered) = product::load(&home)?;
    prefs.settings.check()?;
    let exe = env::current_exe()?;
    let bundle = exe
        .ancestors()
        .find(|p| p.extension().is_some_and(|s| s == "app"));
    let explicit = path.is_some();
    let previous = prefs
        .recent
        .iter()
        .find(|p| {
            p.is_dir()
                && p.parent().is_some()
                && p.canonicalize()
                    .is_ok_and(|r| workspace::project_boundary(&r, &home))
        })
        .cloned();
    let welcome = !explicit
        && (recovered
            || previous.is_none()
            || !prefs.onboarded && bundle.is_some() && home.join("Playground").is_dir());
    let root = match path.or(previous) {
        Some(root) => root,
        None => product::starter(&home)?,
    };
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let host = listener.local_addr()?.to_string();
    let token = Uuid::new_v4().to_string();
    let url = format!(
        "http://{host}/{}#{token}",
        if show_lab { "?lab" } else { "" }
    );
    let app = Arc::new(Shared {
        job_id: String::new(),
        stop_intent: None,
        parent: None,
        runs: Mutex::default(),
        review: Mutex::default(),
        inbox: Mutex::default(),
        lab_cancel: Mutex::default(),
        cancel: Mutex::default(),
        core: Arc::new(Core {
            changes: AsyncMutex::default(),
            _profile: profile,
            recovered,
            welcome,
            temporary: Mutex::default(),
            token,
            host,
            home,
            prefs: Mutex::new(prefs),
            client: reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(900))
                .build()?,
            network: Mutex::default(),
            busy: Arc::default(),
            user_active: Mutex::new(std::time::Instant::now()),
            bg_last: Mutex::new(None),
            bg_failures: Mutex::new(0),
            driver: AsyncMutex::default(),
            bridge: Mutex::default(),
            browser: Arc::default(),
            browser_receipts: Mutex::default(),
            sessions: Mutex::default(),
        }),
    });
    app.select(root)?;
    let resume_jobs = scan_resumable(&app);
    let project = app.project();
    crate::transaction::recover_transactions(&project);
    recover_queued(&app, &project);
    let monitor = Arc::downgrade(&app);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let Some(app) = monitor.upgrade() else { break };
            devices::maintain(&app);
        }
    });
    let bg_app_pre = app.clone();
    for job in resume_jobs {
        if let Err(error) = resume_turn(app.clone(), job) {
            log_line(&app.home, &format!("Resume skipped: {error}"));
        }
    }
    if env::args().nth(1).as_deref() == Some("--worker") {
        service::listen(app.clone(), url.clone())?;
    }
    let router = surface()
        .route("/api/{op}", post(api))
        .route("/v1/models", get(bridge::models))
        .route("/v1/chat/completions", post(bridge::chat))
        .layer(axum::middleware::from_fn(private_headers))
        .with_state(app);
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, router).await {
            eprintln!("{e}")
        }
    });
    {
        let bg_app = bg_app_pre;
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(5)).await;
                let _ = background_cycle(bg_app.clone()).await;
            }
        });
    }
    Ok((url, web))
}

// Startup and an idle project switch are exclusive to this profile: no
// in-memory queue can be waiting while a saved row is reconciled here.
fn recover_queued(app: &App, project: &Project) {
    if let Err(error) = agent::recovery::close_queue(project, &app.home) {
        log_line(
            &app.home,
            &format!("Could not inspect interrupted queue: {error}"),
        );
    }
}

struct ResumeJob {
    root: PathBuf,
    chat_id: String,
    turn_id: String,
    steer_lineage: Option<String>,
    endpoint: String,
    model: String,
    prompt: String,
    files: Vec<String>,
    autonomous: bool,
}

fn scan_resumable(app: &App) -> Vec<ResumeJob> {
    let prefs = app.prefs.lock().unwrap().clone();
    if !prefs.settings.auto_resume || prefs.settings.mode != "agent" {
        return vec![];
    }
    let mut jobs = Vec::new();
    for root in prefs.recent.iter().take(1) {
        let project = Project::new(root.clone(), app.home.join("chats"));
        let Ok(chats) = project.list() else { continue };
        for chat in chats {
            let Some(id) = chat["id"].as_str() else {
                continue;
            };
            let Ok(saved) = project.get(id) else { continue };
            if !saved.turns.last().is_some_and(|turn| {
                turn.resumable_for(&prefs.settings)
                    && !stop_intent::StopIntent::suppresses_resume(&project, id, &turn.turn_id)
            }) {
                continue;
            }
            let chat = saved.public();
            let Some(turn) = chat["turns"].as_array().and_then(|t| t.last()) else {
                continue;
            };
            let lineage = turn["steer_lineage"].as_str();
            let original = lineage
                .and_then(|id| {
                    chat["turns"]
                        .as_array()?
                        .iter()
                        .find(|t| t["turn_id"] == id)
                })
                .unwrap_or(turn);
            let steps = turn["steps"].as_array().cloned().unwrap_or_default();
            // A legacy snapshot has no accepted-message journal. Do not
            // auto-run with an ambiguous instruction or silently drop a
            // possible owner restriction; the stored turn remains reviewable.
            if lineage.is_none()
                && steps
                    .iter()
                    .any(|step| step["kind"] == "instruction" && step["state"] != "ok")
            {
                continue;
            }
            let followups: Vec<String> = steps
                .iter()
                .filter(|s| lineage.is_none() && s["kind"] == "instruction")
                .filter_map(|s| s["result"].as_str().map(str::to_owned))
                .collect();
            let autonomous = turn["autonomous"] == true;
            let steps_summary = steps[steps.len().saturating_sub(12)..]
                .iter()
                .map(|s| {
                    format!(
                        "{}: {} ({})",
                        s["kind"].as_str().unwrap_or("step"),
                        s["title"].as_str().unwrap_or(""),
                        s["state"].as_str().unwrap_or("")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            let prompt = format!(
                "Продолжи задачу, прерванную перезапуском приложения. Сначала проверь текущее состояние файлов и незавершённые шаги.\n\nИсходный запрос:\n{}\n\nУточнения пользователя:\n{}\n\nПоследние шаги:\n{}",
                original["prompt"].as_str().unwrap_or(""),
                if followups.is_empty() {
                    "—".to_string()
                } else {
                    followups.join("\n")
                },
                if steps_summary.is_empty() {
                    "—".to_string()
                } else {
                    workspace::clip(&steps_summary, 2000).to_string()
                }
            );
            let job = ResumeJob {
                root: root.clone(),
                chat_id: chat["id"].as_str().unwrap_or_default().to_string(),
                turn_id: turn["turn_id"].as_str().unwrap_or_default().to_owned(),
                steer_lineage: lineage.map(str::to_owned),
                endpoint: prefs.settings.endpoint.clone(),
                model: prefs.settings.model.clone(),
                prompt,
                files: turn["files"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|f| f.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default(),
                autonomous,
            };
            jobs.push(job);
            if jobs.len() == 3 {
                break;
            }
        }
    }
    jobs
}

fn resume_turn(app: App, job: ResumeJob) -> Result<Option<runs::Completion>> {
    let project = Project::new(job.root.clone(), app.home.join("chats"));
    let mut cfg = app.prefs.lock().unwrap().settings.clone();
    if cfg.endpoint != job.endpoint || cfg.model != job.model {
        return Err(runs::StartDeferred("Project or provider changed").into());
    }
    if cfg.cloud()
        && (cfg.key.is_none()
            || app.prefs.lock().unwrap().cloud_confirmed.as_deref() != Some(cfg.endpoint.as_str()))
    {
        return Err(runs::StartDeferred("Reconnect the provider before resuming").into());
    }
    cfg.mode = "agent".into();
    cfg.allow_shell = cfg.permit_commands;
    cfg.memory &= !cfg.cloud();
    cfg.autonomous = job.autonomous;
    cfg.protect_tests |= job.autonomous;
    cfg.browser = Some(app.sessions.lock().unwrap().get(&job.chat_id)?);
    cfg.show_project_file = true;
    let previous = project.get(&job.chat_id)?;
    let last = previous.turns.last().context("Missing interrupted turn")?;
    if last.turn_id != job.turn_id || !last.resumable_for(&cfg) {
        // Recovery may have finalized a committed transaction since the scan.
        return Ok(None);
    }
    let count = last.resume_count;
    let request: agent::Request = serde_json::from_value(json!({
        "id": job.chat_id,
        "prompt": job.prompt,
        "team": last.team,
        "files": job.files,
    }))?;
    let mut request = request;
    request.resume_count = count + 1;
    request.steer_lineage = job.steer_lineage;
    let (_response, completion) =
        runs::start_tracked(&app, project, cfg, request, false, Some(&job.turn_id))?;
    Ok(Some(completion))
}

impl Shared {
    fn idle(&self) -> Result<tokio::sync::OwnedMutexGuard<()>> {
        self.busy
            .clone()
            .try_lock_owned()
            .map_err(|_| anyhow::anyhow!("Дождитесь завершения текущей операции"))
    }
}

fn log_path(home: &std::path::Path) -> PathBuf {
    home.join("logs").join("app.log")
}

fn log_line(home: &std::path::Path, msg: &str) {
    if env::var("EARAI_LOG").ok().as_deref() == Some("0") {
        return;
    }
    let path = log_path(home);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        use std::io::Write as _;
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{secs}] {msg}");
    }
}

fn install_log(home: &std::path::Path) {
    if env::var("EARAI_LOG").ok().as_deref() == Some("0") {
        return;
    }
    let path = log_path(home);
    if let Ok(meta) = fs::metadata(&path)
        && meta.len() > 1024 * 1024
    {
        let _ = fs::write(&path, []);
    }
    let hook_path = path.clone();
    std::panic::set_hook(Box::new(move |info| {
        let msg = format!("[panic] {info}");
        eprintln!("{msg}");
        if let Some(parent) = hook_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut f) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&hook_path)
        {
            use std::io::Write as _;
            let _ = writeln!(f, "{msg}");
        }
    }));
    log_line(home, "startup");
}

#[derive(Debug, PartialEq, Eq)]
enum BackgroundOutcome {
    Completed,
    Stopped,
    Failed,
}

fn background_outcome(turn: &Value) -> BackgroundOutcome {
    match (turn["outcome"].as_str(), turn["error"].as_str()) {
        (Some("completed"), _) => BackgroundOutcome::Completed,
        (Some("failed" | "partial"), Some("Остановлено")) => BackgroundOutcome::Stopped,
        _ => BackgroundOutcome::Failed,
    }
}

fn record_background_outcome(app: &App, outcome: BackgroundOutcome) -> Result<()> {
    log_line(&app.home, &format!("background turn: {outcome:?}"));
    let pause = {
        let mut streak = app.bg_failures.lock().unwrap();
        match outcome {
            BackgroundOutcome::Completed => *streak = 0,
            BackgroundOutcome::Stopped => {}
            BackgroundOutcome::Failed => *streak = streak.saturating_add(1),
        }
        outcome == BackgroundOutcome::Failed && *streak >= 3
    };
    if pause {
        app.update(|p| p.settings.background_work = false)?;
        *app.bg_failures.lock().unwrap() = 0;
        log_line(&app.home, "background paused after three failed turns");
    }
    Ok(())
}

fn background_config(prefs: &Preferences) -> Option<&Settings> {
    let cfg = &prefs.settings;
    (cfg.background_work
        && cfg.mode == "agent"
        && (!cfg.cloud()
            || (cfg.key.is_some()
                && prefs.cloud_confirmed.as_deref() == Some(cfg.endpoint.as_str()))))
    .then_some(cfg)
}

fn background_launch_allowed(prefs: &Preferences, cfg: &Settings, epoch: u64) -> bool {
    prefs.connection_epoch == epoch
        && background_config(prefs).is_some_and(|active| {
            active.endpoint == cfg.endpoint
                && active.model == cfg.model
                && active.custom_provider == cfg.custom_provider
                && active.key == cfg.key
        })
}

#[cfg(test)]
mod background_policy_tests {
    use super::*;

    #[test]
    fn background_authorizes_only_the_captured_connection() {
        let mut prefs = Preferences::default();
        assert!(background_config(&prefs).is_none());
        prefs.settings.background_work = true;
        let local = background_config(&prefs).unwrap().clone();
        assert!(background_launch_allowed(&prefs, &local, 0));
        prefs.settings.endpoint = "https://provider.example/v1".into();
        prefs.settings.custom_provider = true;
        prefs.settings.key = Some("session-fixture".into());
        assert!(background_config(&prefs).is_none());
        prefs.cloud_confirmed = Some("https://other.example/v1".into());
        assert!(background_config(&prefs).is_none());
        prefs.cloud_confirmed = Some(prefs.settings.endpoint.clone());
        let approved = background_config(&prefs).unwrap().clone();
        assert!(!background_launch_allowed(&prefs, &local, 0));
        assert!(background_launch_allowed(&prefs, &approved, 0));
        prefs.connection_epoch += 1;
        assert!(!background_launch_allowed(&prefs, &approved, 0));
        prefs.settings.key = None;
        assert!(background_config(&prefs).is_none());
        prefs.settings.key = approved.key.clone();
        prefs.settings.background_work = false;
        assert!(!background_launch_allowed(&prefs, &approved, 1));
    }
}

async fn background_cycle(app: App) -> Result<()> {
    let _guard = match app.idle() {
        Ok(g) => g,
        Err(_) => return Ok(()),
    };
    // Authorize and capture the exact provider before starting background work.
    let (mut cfg, epoch) = {
        let prefs = app.prefs.lock().unwrap();
        let Some(cfg) = background_config(&prefs) else {
            return Ok(());
        };
        (cfg.clone(), prefs.connection_epoch)
    };
    if app.temporary.lock().unwrap().is_some() {
        return Ok(());
    }
    let idle_secs: u64 = env::var("EARAI_BG_IDLE_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);
    let interval_secs: u64 = env::var("EARAI_BG_INTERVAL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(900);
    {
        let mut last = app.bg_last.lock().unwrap();
        if last.is_some_and(|t| t.elapsed().as_secs() < interval_secs) {
            return Ok(());
        }
        if app.user_active.lock().unwrap().elapsed().as_secs() < idle_secs {
            return Ok(());
        }
        *last = Some(std::time::Instant::now());
    }
    // Interrupted user work outranks self-improvement: resume it first.
    if let Some(job) = scan_resumable(&app).into_iter().next() {
        drop(_guard);
        let completion = match resume_turn(app.clone(), job) {
            Ok(Some(completion)) => completion,
            Ok(None) => return Ok(()),
            Err(error) if error.is::<runs::StartDeferred>() => {
                log_line(&app.home, &format!("background resume deferred: {error}"));
                return Ok(());
            }
            Err(error) => {
                record_background_outcome(&app, BackgroundOutcome::Failed)?;
                return Err(error);
            }
        };
        // The receipt belongs to this launch, not its chat or UI observer.
        let terminal = completion.await.ok().flatten();
        let outcome = terminal
            .as_ref()
            .map(background_outcome)
            .unwrap_or(BackgroundOutcome::Failed);
        return record_background_outcome(&app, outcome);
    }
    let project = app.project();
    let chats = project.list().unwrap_or_default();
    let chat_id = chats
        .iter()
        .find(|c| {
            c["title"]
                .as_str()
                .is_some_and(|t| t.starts_with("Фоновая проверка"))
        })
        .and_then(|c| c["id"].as_str())
        .unwrap_or("")
        .to_string();
    cfg.autonomous = true;
    cfg.memory &= !cfg.cloud();
    cfg.allow_shell = cfg.permit_commands;
    cfg.protect_tests = true;
    let request: agent::Request = serde_json::from_value(json!({
        "id": chat_id,
        "prompt": "Фоновая проверка проекта. Проверь состояние: git status, при необходимости doctor, прочитай ключевые файлы и последние изменения. Найди одно конкретное улучшение или баг с доказательствами, исправь минимально и проверь тестами. Если всё в порядке — коротко напиши, что именно проверено, и заверши. Не меняй архитектуру, публичные интерфейсы и настройки без необходимости. Не трогай секреты, ключи и файлы вне проекта.",
        "files": [],
    }))?;
    // Dispatch this exact configuration, never a later provider snapshot.
    if !background_launch_allowed(&app.prefs.lock().unwrap(), &cfg, epoch)
        || app.temporary.lock().unwrap().is_some()
    {
        return Ok(());
    }
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Result<String, std::convert::Infallible>>(512);
    let terminal = tokio::spawn(async move {
        let mut outcome = None;
        while let Some(Ok(line)) = rx.recv().await {
            if let Ok(event) = serde_json::from_str::<Value>(&line)
                && event["event"] == "end"
                && let Some(turn) = event["chat"]["turns"]
                    .as_array()
                    .and_then(|turns| turns.last())
            {
                // The agent emits end only after the turn has been saved.
                outcome = Some(background_outcome(turn));
            }
        }
        outcome
    });
    let (stop, signal) = oneshot::channel();
    *app.cancel.lock().unwrap() = Some((String::new(), stop));
    let stop_signal = async move {
        let _ = signal.await;
    };
    let result = agent::run(app.clone(), project, cfg, request, tx, stop_signal).await;
    app.cancel.lock().unwrap().take();
    let terminal = terminal.await.ok().flatten();
    let outcome = match &result {
        Ok(()) => terminal.unwrap_or(BackgroundOutcome::Failed),
        Err(_) => BackgroundOutcome::Failed,
    };
    record_background_outcome(&app, outcome)?;
    drop(_guard);
    result
}

fn main() -> Result<()> {
    if env::args().nth(1).as_deref() == Some("--check-change") {
        return quality::check_input();
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    #[cfg(target_os = "macos")]
    {
        // Apps opened from Finder have a minimal PATH. Include user toolchains for commands.
        let home = env::var("HOME")?;
        let existing = env::var("PATH").unwrap_or_default();
        let extras = [
            "/opt/homebrew/bin".to_string(),
            "/usr/local/bin".to_string(),
            format!("{home}/.cargo/bin"),
            format!("{home}/.local/bin"),
        ];
        let mut segments: Vec<String> = Vec::new();
        for segment in existing.split(':').map(str::to_owned).chain(extras) {
            if !segment.is_empty() && !segments.contains(&segment) {
                segments.push(segment);
            }
        }
        unsafe { env::set_var("PATH", segments.join(":")) };
    }
    if env::args().any(|s| s == "--stop-service") {
        println!("{}", service::connect(b'S')?.0);
        return Ok(());
    }
    let background = env::args().any(|s| s == "--background");
    #[cfg(target_os = "macos")]
    if !background
        && !env::args().any(|s| matches!(s.as_str(), "--web" | "--worker" | "--help" | "-h"))
    {
        unsafe extern "C" {
            fn earai_window(url: *const std::ffi::c_char);
        }
        if update::migrate_legacy_bundle_on_start(&profile_home(), env::args_os().skip(1))? {
            return Ok(());
        }
        let (mut url, mut link) = service::connect(b'W')?;
        if env::args().any(|s| s == "--lab") {
            url = url.replace("/#", "/?lab#");
        }
        let target = std::ffi::CString::new(url)?;
        std::thread::spawn(move || {
            // On update the service exits and launches the new app bundle.
            let _ = std::io::Read::read(&mut link, &mut [0]);
            std::process::exit(0);
        });
        unsafe {
            earai_window(target.as_ptr());
        }
        return Ok(());
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()?;
    let url = if background {
        service::connect(b'B')?.0
    } else {
        rt.block_on(start())?.0
    };
    if env::args().nth(1).as_deref() == Some("--worker") {
        return rt.block_on(std::future::pending());
    }
    println!("{url}");
    eprintln!(
        "Warning: the URL above contains a secret token. Anyone with this link can open EarCode \u{2014} do not share it."
    );
    if background {
        return Ok(());
    }
    rt.block_on(std::future::pending())
}

#[cfg(test)]
mod browser_receipt_tests {
    use super::*;

    #[test]
    fn browser_receipt_is_single_use_expiring_and_bound_to_scope_context() {
        let mut tickets = BrowserReceipts::default();
        let now = Instant::now();
        let project = PathBuf::from("/fixture");
        let scope = r#"[1,"https://example.org","fixture-document"]"#;
        assert!(
            tickets
                .issue(scope, "old-document", project.clone(), false, now)
                .is_none()
        );
        assert!(
            tickets
                .issue(
                    r#"[1,"http://localhost:8000"]"#,
                    "",
                    project.clone(),
                    false,
                    now
                )
                .is_none()
        );
        let first = tickets
            .issue(scope, "fixture-document", project.clone(), false, now)
            .unwrap();
        assert_eq!(
            tickets.take(&first, &project, false, now).as_deref(),
            Some(scope)
        );
        assert!(tickets.take(&first, &project, false, now).is_none());
        let wrong_context = tickets
            .issue(scope, "fixture-document", project.clone(), false, now)
            .unwrap();
        assert!(tickets.take(&wrong_context, &project, true, now).is_none());
        assert!(tickets.take(&wrong_context, &project, false, now).is_none());
        let expired = tickets
            .issue(scope, "fixture-document", project.clone(), false, now)
            .unwrap();
        assert!(
            tickets
                .take(&expired, &project, false, now + BrowserReceipts::TTL)
                .is_none()
        );
        let oldest = tickets
            .issue(scope, "fixture-document", project.clone(), false, now)
            .unwrap();
        for _ in 0..BrowserReceipts::MAX {
            tickets
                .issue(scope, "fixture-document", project.clone(), false, now)
                .unwrap();
        }
        assert_eq!(tickets.0.len(), BrowserReceipts::MAX);
        assert!(tickets.take(&oldest, &project, false, now).is_none());
    }
}
