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
    native: native::Handle,
}
pub struct Proposal {
    pub title: String,
    seq: u64,
    target: Option<usize>,
    text: Option<String>,
}
// The system lists the app bundle, not necessarily the brand in its window.
pub fn permission_app_name() -> String {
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

pub fn trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        native::trusted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}
// The current client can select an application, not one specific window.
const SELECTION_UNAVAILABLE: &str =
    "Computer Use is unavailable until you can choose an exact window.";

/// Report capability separately from OS permission. Do not probe the OS when
/// the capability cannot be used, including through stale clients.
pub fn access_report() -> Value {
    const EXACT_WINDOW_CONTROL_AVAILABLE: bool = false;
    json!({
        "exact_window_control_available": EXACT_WINDOW_CONTROL_AVAILABLE,
        "trusted": EXACT_WINDOW_CONTROL_AVAILABLE.then(trusted),
        "app_name": permission_app_name(),
    })
}

pub fn grant(_name: &str, _endpoint: &str, _owner: bool) -> Result<Arc<Session>> {
    // Fail closed at the server, not just in the picker. Never recover the
    // application-name grant from prefs, a previous turn, or a stale client.
    anyhow::bail!(SELECTION_UNAVAILABLE)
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
                title: format!("{} · inspect main window", self.name),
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
                action == "press" && label.starts_with("press ") && !fields.contains_key("text"),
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
                text.as_deref().unwrap_or_default()
            ),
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
            let value = st
                .native
                .execute(&self.name, proposal.target, proposal.text.as_deref())?;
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
            let _ = (proposal.text, proposal.target);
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
            app: *const c_char,
            index: i32,
            text: *const c_char,
        ) -> *mut c_char;
        fn ec_trusted() -> bool;
        fn ec_free(handle: *mut c_void);
        fn ec_reply_free(reply: *mut c_char);
    }
    #[derive(Default)]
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
    impl Handle {
        pub fn execute(
            &mut self,
            name: &str,
            target: Option<usize>,
            text: Option<&str>,
        ) -> Result<Value> {
            let app = CString::new(name)?;
            let arg = text.map(CString::new).transpose()?;
            // Both strings live until the synchronous call returns. Free even
            // malformed replies before propagating a decode error.
            unsafe {
                let reply = ec_computer(
                    &mut self.0,
                    app.as_ptr(),
                    target.map_or(-1, |i| i as i32),
                    arg.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                );
                ensure!(!reply.is_null(), "Desktop response missing");
                let value = serde_json::from_slice(CStr::from_ptr(reply).to_bytes());
                ec_reply_free(reply);
                Ok(value?)
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn app_names_cannot_grant_even_for_owner_on_loopback() {
        for app in ["Calculator", "TextEdit", "Preview"] {
            for endpoint in ["http://127.0.0.1:8080/v1", "http://[::1]:8080/v1"] {
                let error = grant(app, endpoint, true).err().expect("release must deny");
                assert_eq!(error.to_string(), SELECTION_UNAVAILABLE);
            }
        }
        let status = access_report();
        assert_eq!(status["exact_window_control_available"], false);
        assert_eq!(status["trusted"], Value::Null);
    }

    #[test]
    fn owner_only_scoped_one_shot_targets() {
        assert!(grant("Terminal", "http://127.0.0.1:8080/v1", true).is_err());
        assert!(grant("TextEdit", "https://api.openai.com/v1", true).is_err());
        assert!(grant("TextEdit", "http://127.0.0.1:8080/v1", false).is_err());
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
