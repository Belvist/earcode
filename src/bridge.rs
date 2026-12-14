//! Explicit, session-only OpenAI-compatible access to a local model.
//! It has no path to workspace, tools, browser, or the owner's API token.
use crate::{App, model::Settings};
use axum::{
    Json,
    body::Body,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::convert::Infallible;
use std::time::{Duration, Instant};
use tokio::sync::watch;
use uuid::Uuid;
pub(crate) struct Grant {
    key: String,
    lifetime: watch::Sender<()>,
    expires: Instant,
}
pub fn configure(app: &App, action: &str) -> Value {
    let mut active = app.bridge.lock().unwrap();
    if action == "enable" && !app.prefs.lock().unwrap().settings.cloud() {
        *active = Some(Grant {
            key: Uuid::new_v4().to_string(),
            lifetime: watch::channel(()).0,
            expires: Instant::now() + Duration::from_secs(8 * 3600),
        });
    } else if action == "disable" {
        active.take();
    }
    if active.as_ref().is_some_and(|g| g.expires <= Instant::now()) {
        active.take();
    }
    json!({"url":format!("http://{}/v1",app.host),"key":active.as_ref().map(|a|a.key.as_str())})
}
fn authorized(app: &App, h: &HeaderMap, op: &str) -> Option<(Settings, watch::Receiver<()>)> {
    if !crate::policy::Principal::Bridge.allows(op, app.prefs.lock().unwrap().settings.cloud()) {
        return None;
    }
    if h.get("host")?.to_str().ok()? != app.host || h.contains_key("origin") {
        return None;
    }
    let token = h
        .get("authorization")?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")?;
    let mut active = app.bridge.lock().unwrap();
    if active.as_ref().is_some_and(|g| g.expires <= Instant::now()) {
        active.take();
        return None;
    }
    let grant = active.as_ref()?;
    if !crate::devices::ct_eq(token, &grant.key) {
        return None;
    }
    let cfg = app.prefs.lock().unwrap().settings.clone();
    (!cfg.cloud()).then(|| (cfg, grant.lifetime.subscribe()))
}
pub async fn models(State(app): State<App>, h: HeaderMap) -> Response {
    let Some((cfg, _)) = authorized(&app, &h, "v1/models") else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    Json(json!({"object":"list","data":[{"id":cfg.model,"object":"model","owned_by":"local"}]}))
        .into_response()
}
pub async fn chat(State(app): State<App>, h: HeaderMap, Json(body): Json<Value>) -> Response {
    let Ok(lease) = app.busy.clone().try_lock_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let Some((cfg, mut revoked)) = authorized(&app, &h, "v1/chat/completions") else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Some(input) = body["messages"].as_array() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if input.is_empty()
        || input.len() > 96
        || body["model"] != cfg.model
        || body.get("tools").is_some()
        || input.iter().any(|m| {
            !matches!(m["role"].as_str(), Some("user" | "assistant" | "system"))
                || !m["content"].is_string()
        })
        || input
            .iter()
            .map(|m| m["content"].as_str().unwrap().len())
            .sum::<usize>()
            > 64000
    {
        return (StatusCode::BAD_REQUEST,Json(json!({"error":{"message":"Expected plain text messages for the active local model"}}))).into_response();
    }
    let mut cfg = cfg;
    if let Some(limit) = body["max_tokens"].as_u64() {
        cfg.max_tokens = limit.clamp(1, cfg.max_tokens as u64) as u32;
    }
    let messages: Vec<_> = input
        .iter()
        .map(|m| json!({"role":m["role"],"content":m["content"]}))
        .collect();
    let id = format!("chatcmpl-{}", Uuid::new_v4());
    let created = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if body["stream"] != true {
        let answer = tokio::select! {
            biased;
            _=revoked.changed()=>return StatusCode::UNAUTHORIZED.into_response(),
            answer=cfg.complete(&app.client,&messages,false,|_|{})=>answer,
        };
        return match answer {
            Ok((text, usage, _)) => {
                let mut usage_json = json!({"prompt_tokens":usage.prompt,"completion_tokens":usage.output,"total_tokens":usage.prompt+usage.output});
                if usage.estimated {
                    usage_json["earai_estimated"] = json!(true);
                }
                Json(json!({"id":id,"object":"chat.completion","created":created,"model":cfg.model,"choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":text}}],"usage":usage_json})).into_response()
            }
            Err(_) => StatusCode::BAD_GATEWAY.into_response(),
        };
    }
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Result<String, Infallible>>();
    tokio::spawn(async move {
        let _lock = lease;
        let send = |delta: Value, reason: Value| {
            let data = json!({"id":id,"object":"chat.completion.chunk","model":cfg.model,"created":created,"choices":[{"index":0,"delta":delta,"finish_reason":reason}]});
            let _ = tx.send(Ok(format!("data: {data}\n\n")));
        };
        send(json!({"role":"assistant"}), Value::Null);
        let mut offset = 0;
        let mut push = |text: &str| {
            let text = crate::model::visible(text);
            if let Some(delta) = text.get(offset..).filter(|s| !s.is_empty()) {
                send(json!({"content":delta}), Value::Null);
                offset = text.len();
            }
        };
        tokio::select! {
            biased;
            _=revoked.changed()=>return,
            _=tx.closed()=>return,
            result=cfg.complete(&app.client,&messages,false,&mut push)=>{
              if let Ok((text,_,_))=result {push(&text);send(json!({}),json!("stop"));}
              else{let _=tx.send(Ok("data: {\"error\":{\"message\":\"Local generation failed\"}}\n\n".into()));}
            }
        }
        let _ = tx.send(Ok("data: [DONE]\n\n".into()));
    });
    (
        [
            ("content-type", "text/event-stream"),
            ("cache-control", "no-store"),
        ],
        Body::from_stream(tokio_stream::wrappers::UnboundedReceiverStream::new(rx)),
    )
        .into_response()
}
