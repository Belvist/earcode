//! One optional, non-serializable, local-only desktop session per owner turn.
//! Only an inspected control can be proposed. One approval consumes the snapshot.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

pub struct Session {
    name: String,
    state: Mutex<State>,
}
#[derive(Default)]
struct State {
    controls: Vec<String>,
    window: String,
    seq: u64,
    #[cfg(target_os = "macos")]
    selected: native::Handle,
    #[cfg(target_os = "macos")]
    native: native::Handle,
}
pub struct Proposal {
    pub title: String,
    seq: u64,
    action: String,
    target: Option<usize>,
    text: Option<String>,
}
// The system lists the app bundle, not necessarily the brand in its window.
#[cfg(target_os = "macos")]
fn permission_app_name() -> String {
    #[cfg(target_os = "macos")]
    if let Ok(path) = std::env::current_exe()
        && let Some(name) = path.ancestors().find_map(|part| {
            let is_bundle = part.extension().and_then(|e| e.to_str()) == Some("app");
            is_bundle
                .then(|| part.file_name().and_then(|n| n.to_str()))
                .flatten()
        })
    {
        return name.to_owned();
    }
    "EarCode.app".to_owned()
}

#[derive(PartialEq, Eq, Clone)]
pub struct Scope {
    root: std::path::PathBuf,
    chat: String,
    endpoint: String,
    model: String,
}
impl Scope {
    pub fn new(
        root: &std::path::Path,
        cfg: &crate::model::Settings,
        v: &Value,
        owner: bool,
    ) -> Result<Self> {
        ensure!(
            owner
                && cfg.mode == "agent"
                && v["private"] != true
                && v["sharing"] != true
                && v.get("after_turn").is_none()
                && v["root"]
                    .as_str()
                    .is_some_and(|p| std::path::Path::new(p) == root),
            "Select a window in a local, unlinked Agent chat"
        );
        let url = reqwest::Url::parse(&cfg.endpoint)?;
        ensure!(
            matches!(url.scheme(), "http" | "https")
                && matches!(url.host_str(), Some("127.0.0.1" | "[::1]")),
            "Computer Use requires a model on this Mac"
        );
        Ok(Self {
            root: root.into(),
            chat: v["id"].as_str().unwrap_or_default().into(),
            endpoint: cfg.endpoint.clone(),
            model: cfg.model.clone(),
        })
    }
}

struct Ticket {
    id: String,
    scope: Scope,
    expires: std::time::Instant,
    session: Session,
}
#[derive(Default)]
pub struct Picker(Vec<Ticket>);
impl Picker {
    pub fn grant(&mut self, id: &str, scope: &Scope) -> Result<Arc<Session>> {
        let index = self
            .0
            .iter()
            .position(|t| t.id == id)
            .context("Choose a specific window again")?;
        let ticket = self.0.swap_remove(index);
        ensure!(
            ticket.scope == *scope && ticket.expires > std::time::Instant::now(),
            "Window selection expired or chat changed. Select again."
        );
        Ok(Arc::new(ticket.session))
    }

    pub fn access(&mut self, op: &str, scope: Scope) -> Result<Value> {
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (op, scope);
            anyhow::bail!("Computer Use requires macOS")
        }
        #[cfg(target_os = "macos")]
        {
            let trusted = match op {
                "status" | "list" => native::trusted(),
                "request" => native::request(),
                _ => anyhow::bail!("Invalid access request"),
            };
            let mut report = json!({"trusted":trusted,"exact_window_control_available":true,
                "app_name":permission_app_name(),"path":std::env::current_exe().ok()});
            if !trusted {
                self.0.clear();
            }
            if op == "list" && trusted {
                let windows = native::windows()?;
                let now = std::time::Instant::now();
                self.0.retain(|t| t.expires > now && t.scope != scope);
                ensure!(
                    self.0.len() + windows.len() <= 128,
                    "Too many pending selections"
                );
                let mut rows = Vec::new();
                // Identically named windows cannot be distinguished safely by the owner.
                let mut counts = std::collections::HashMap::new();
                for (name, title, _) in &windows {
                    *counts.entry((name.clone(), title.clone())).or_insert(0) += 1;
                }
                for (name, title, selected) in windows {
                    if counts[&(name.clone(), title.clone())] != 1 {
                        report["ambiguous"] = json!(true);
                        continue;
                    }
                    let id = uuid::Uuid::new_v4().to_string();
                    rows.push(json!({"id":id,"app":name,"title":title}));
                    let session = Session {
                        name,
                        state: Mutex::new(State {
                            window: title,
                            selected,
                            ..Default::default()
                        }),
                    };
                    self.0.push(Ticket {
                        id,
                        scope: scope.clone(),
                        expires: now + std::time::Duration::from_secs(300),
                        session,
                    });
                }
                report["windows"] = json!(rows);
            }
            Ok(report)
        }
    }
}
impl Session {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn prepare(&self, args: &Value) -> Result<Proposal> {
        let st = self.state.lock().unwrap();
        let action = args["action"].as_str().context("Missing desktop action")?;
        let fields = args.as_object().context("Expected object")?;
        ensure!(
            fields
                .keys()
                .all(|key| matches!(key.as_str(), "tool" | "action" | "target" | "text")),
            "Unknown desktop argument"
        );
        if action == "inspect" {
            ensure!(
                !fields.contains_key("text") && !fields.contains_key("target"),
                "Inspect takes no parameters"
            );
            return Ok(Proposal {
                title: format!("{} · {}\nInspect controls", self.name, json!(st.window)),
                action: action.to_owned(),
                seq: st.seq,
                target: None,
                text: None,
            });
        }
        let id = args["target"].as_str().context("Use target from inspect")?;
        let index = st
            .controls
            .iter()
            .enumerate()
            .position(|(n, _)| format!("{}-{}", st.seq, n + 1) == id)
            .context("Stale or unknown target. Inspect again.")?;
        let label = &st.controls[index];
        let text = if action == "insert" && self.name == "TextEdit" && label.starts_with("insert ")
        {
            let text = args["text"].as_str().context("Missing text")?;
            ensure!(
                !text.is_empty()
                    && text.len() <= 2000
                    && crate::model::find_secret(text).is_none()
                    && !text
                        .chars()
                        .any(|c| c.is_control() && c != '\n' && c != '\t'),
                "Invalid text"
            );
            Some(text.to_string())
        } else {
            ensure!(
                ((action == "press" && label.starts_with("press "))
                    || (matches!(action, "up" | "down") && label.starts_with("scroll ")))
                    && !fields.contains_key("text"),
                "Incompatible action"
            );
            None
        };
        Ok(Proposal {
            title: format!(
                "{} · {}\n{}\n{}",
                self.name,
                json!(st.window),
                json!(label),
                text.as_deref().unwrap_or(action)
            ),
            action: action.to_owned(),
            seq: st.seq,
            target: Some(index),
            text,
        })
    }
    pub fn execute(&self, proposal: Proposal) -> Result<String> {
        let mut st = self.state.lock().unwrap();
        ensure!(st.seq == proposal.seq, "Desktop snapshot expired");
        st.seq += 1;
        st.controls.clear();
        #[cfg(target_os = "macos")]
        {
            let State {
                native, selected, ..
            } = &mut *st;
            let value = native.execute(
                selected,
                &proposal.action,
                proposal.target,
                proposal.text.as_deref(),
            )?;
            if let Some(error) = value["error"].as_str() {
                anyhow::bail!("{error}")
            }
            if proposal.target.is_some() {
                ensure!(value["accepted"] == true, "Unconfirmed desktop action");
                return Ok("App accepted the action. Inspect again to verify the result.".into());
            }
            st.window = value["window"].as_str().unwrap_or_default().to_string();
            st.controls = serde_json::from_value(value["controls"].clone())?;
            let controls = st
                .controls
                .iter()
                .enumerate()
                .map(|(i, label)| json!({"target":format!("{}-{}",st.seq,i+1),"label":label}))
                .collect::<Vec<_>>();
            Ok(json!({"app":self.name,"window":st.window,"controls":controls}).to_string())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (proposal.action, proposal.text, proposal.target);
            anyhow::bail!("Computer control requires macOS")
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use std::ffi::{CStr, CString, c_char, c_void};
    unsafe extern "C" {
        fn ec_computer(
            slot: *mut *mut c_void,
            selected: *mut c_void,
            index: i32,
            action: *const c_char,
            text: *const c_char,
        ) -> *mut c_char;
        fn ec_windows(slots: *mut Handle, capacity: i32) -> *mut c_char;
        fn ec_request_trust() -> bool;
        fn ec_trusted() -> bool;
        fn ec_free(handle: *mut c_void);
        fn ec_reply_free(reply: *mut c_char);
    }
    #[derive(Default)]
    #[repr(transparent)]
    pub(super) struct Handle(*mut c_void);
    // Access is serialized by the session mutex. The retained object contains
    // only AX proxies and immutable process metadata, never AppKit views.
    unsafe impl Send for Handle {}
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { ec_free(self.0) }
        }
    }
    pub fn trusted() -> bool {
        unsafe { ec_trusted() }
    }
    pub fn request() -> bool {
        unsafe { ec_request_trust() }
    }
    fn decode(reply: *mut c_char) -> Result<Value> {
        ensure!(!reply.is_null(), "Desktop response missing");
        unsafe {
            let value = serde_json::from_slice(CStr::from_ptr(reply).to_bytes());
            ec_reply_free(reply);
            Ok(value?)
        }
    }
    pub fn windows() -> Result<Vec<(String, String, Handle)>> {
        let mut slots: [Handle; 32] = std::array::from_fn(|_| Handle::default());
        let reply = decode(unsafe { ec_windows(slots.as_mut_ptr(), slots.len() as i32) })?;
        let rows = reply
            .as_array()
            .context("Could not list windows. Check Accessibility.")?;
        ensure!(rows.len() <= slots.len(), "Invalid window list");
        rows.iter()
            .zip(slots)
            .map(|(row, slot)| {
                ensure!(!slot.0.is_null(), "Missing window handle");
                Ok((
                    row["app"].as_str().context("Missing app")?.to_owned(),
                    row["title"].as_str().context("Missing title")?.to_owned(),
                    slot,
                ))
            })
            .collect()
    }
    impl Handle {
        pub fn execute(
            &mut self,
            selected: &Handle,
            action: &str,
            target: Option<usize>,
            text: Option<&str>,
        ) -> Result<Value> {
            let action = CString::new(action)?;
            let arg = text.map(CString::new).transpose()?;
            // Both strings live until the synchronous call returns. Free even
            // malformed replies before propagating a decode error.
            unsafe {
                let reply = ec_computer(
                    &mut self.0,
                    selected.0,
                    target.map_or(-1, |i| i as i32),
                    action.as_ptr(),
                    arg.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                );
                decode(reply)
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_fresh_single_use_exact_window_ticket_in_its_original_scope() {
        let root = std::path::Path::new("/fixture");
        let mut cfg = crate::model::Settings {
            mode: "agent".into(),
            endpoint: "http://127.0.0.1:8080/v1".into(),
            ..Default::default()
        };
        let v = json!({"root":root,"id":"a"});
        let scope = Scope::new(root, &cfg, &v, true).unwrap();
        assert!(Scope::new(root, &cfg, &v, false).is_err());
        for key in ["sharing", "private", "after_turn"] {
            let mut denied = v.clone();
            denied[key] = json!(true);
            assert!(Scope::new(root, &cfg, &denied, true).is_err());
        }
        for endpoint in [
            "https://api.openai.com/v1",
            "http://192.168.1.1",
            "http://127.0.0.1.example.org",
        ] {
            cfg.endpoint = endpoint.into();
            assert!(Scope::new(root, &cfg, &v, true).is_err());
        }
        let ticket = |seconds| Ticket {
            id: "opaque".into(),
            scope: scope.clone(),
            expires: std::time::Instant::now() + std::time::Duration::from_secs(seconds),
            session: Session {
                name: "TextEdit".into(),
                state: Mutex::default(),
            },
        };
        let mut picker = Picker(vec![ticket(60)]);
        assert!(picker.grant("TextEdit", &scope).is_err());
        assert!(picker.grant("opaque", &scope).is_ok());
        assert!(picker.grant("opaque", &scope).is_err());
        picker.0.push(ticket(0));
        assert!(picker.grant("opaque", &scope).is_err());
        for other in [
            Scope {
                chat: "b".into(),
                ..scope.clone()
            },
            Scope {
                model: "another".into(),
                ..scope.clone()
            },
            Scope {
                root: "/other".into(),
                ..scope.clone()
            },
        ] {
            picker.0.push(ticket(60));
            assert!(picker.grant("opaque", &other).is_err());
            assert!(picker.grant("opaque", &scope).is_err());
        }
    }
    #[test]
    fn owner_only_scoped_one_shot_targets() {
        let s = Session {
            name: "TextEdit".into(),
            state: Mutex::new(State {
                controls: vec!["insert at cursor 2".into(), "press AXButton Example".into()],
                seq: 5,
                ..Default::default()
            }),
        };
        let a = json!({"action":"insert","target":"5-1","text":"Example"});
        let p = s.prepare(&a).unwrap();
        assert!(p.title.contains("Example"));
        for bad in [
            json!({"action":"press","target":"5-1"}),
            json!({"action":"press","target":"5-2","text":"extra"}),
            json!({"action":"inspect","key":"Enter"}),
            json!({"action":"press","target":"4-2"}),
        ] {
            assert!(s.prepare(&bad).is_err());
        }
        s.state.lock().unwrap().seq += 1;
        assert!(s.execute(p).is_err());
        assert!(s.prepare(&a).is_err());
    }
}
