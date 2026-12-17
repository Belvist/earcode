//! Mandatory authorization over trusted session facts. Request JSON selects an
//! operation, never a role. Object ownership, path checks, live revocation and
//! exact preview tickets remain at the resource boundary.
use crate::model::Settings;
use anyhow::{Result, bail, ensure};
use serde::Serialize;
#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Read,
    Write,
    Execute,
    Network,
    BrowserInteraction,
    DesktopInteraction,
    CloudEgress,
    ApproveChanges,
    CommitChanges,
    AccessSecrets,
    Configure,
    Generate,
    Pair,
    Session,
    Revoke,
}
use Capability::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Principal {
    Owner,
    Device { edit: bool, browser: bool },
    Bridge,
    Guest,
    Pending,
}
impl Principal {
    fn has(self, c: Capability) -> bool {
        match self {
            Self::Owner => !matches!(c, Pair | Session | Revoke),
            Self::Guest => c == Pair,
            Self::Pending => c == Session,
            Self::Bridge => c == Generate,
            Self::Device { edit, browser } => match c {
                Read | Generate | Revoke => true,
                Write | ApproveChanges => edit,
                BrowserInteraction | Network => edit && browser,
                _ => false,
            },
        }
    }
    pub fn allows(self, op: &str, cloud: bool) -> bool {
        let Some(required) = endpoint(op, cloud) else {
            return false;
        };
        required.iter().all(|cap| self.has(*cap))
            && match self {
                Self::Bridge => matches!(op, "v1/models" | "v1/chat/completions") && !cloud,
                _ => !op.starts_with("v1/"),
            }
    }
}

fn endpoint(op: &str, cloud: bool) -> Option<&'static [Capability]> {
    Some(match op {
        "pair" => &[Pair],
        "access" => &[Session],
        "logout" => &[Revoke],
        "v1/models" | "v1/chat/completions" => &[Generate],
        "init" | "read" | "files" | "list" | "chat" | "stop" => &[Read],
        "send" | "status" if cloud => &[Generate, Network, CloudEgress, AccessSecrets],
        "send" | "status" => &[Generate],
        "browser" | "frames" => &[BrowserInteraction, Network],
        "save" | "undo" => &[Write],
        "review" => &[ApproveChanges],
        "desktop_access" => &[DesktopInteraction],
        "runs" | "watch" | "steer" | "compact" => &[Configure, Generate],
        "unlock_provider" => &[Configure, AccessSecrets],
        "settings" | "restore_settings" | "bridge" => &[Configure, Network, AccessSecrets],
        "devices" => &[Configure, Network, ApproveChanges],
        "open" | "private" | "welcome" | "appearance" | "lab_require" | "lab_stop" => &[Configure],
        "memory" | "lab_info" => &[Read, Configure],
        "doctor" | "up" | "down" => &[Configure, Execute, Network],
        "rename" | "delete" => &[Configure, Write],
        "terminal" | "lab_run" => &[Execute],
        "update_check" => &[Network, Configure],
        "lab_prepare" | "lab_pull" | "update_install" => &[Configure, Execute, Network, Write],
        _ => return None,
    })
}

#[derive(Debug, Serialize, Clone, Copy)]
pub struct ToolPermission(pub &'static [Capability]);
pub fn tool(cfg: &Settings, kind: &str) -> Result<ToolPermission> {
    let agent = cfg.mode == "agent";
    let required: &[Capability] = match kind {
        "list" | "search" | "read" | "plan" | "delegate" | "await_delegate" | "git" | "doctor" => {
            &[Read]
        }
        "share" | "team_status" if agent => &[Read],
        "computer" if agent && cfg.desktop.is_some() && !cfg.cloud() => &[DesktopInteraction],
        "show_file" if agent && cfg.show_project_file => &[Read],
        "suggest_preference" if agent && cfg.suggest_theme => &[Read],
        "consult" => &[Read, Generate],
        "write" | "edit" => &[Read, Write],
        "run" | "prepare" => &[Execute],
        "browser" => &[Network, BrowserInteraction],
        _ => bail!("Tool unavailable in this mode. Give a normal reply."),
    };
    ensure!(kind != "doctor" || agent, "Doctor requires agent mode");
    ensure!(agent || cfg.mode == "plan", "Tool unavailable in this mode");
    for cap in required {
        match cap {
            Read | DesktopInteraction => {}
            Generate => ensure!(!cfg.cloud(), "Consultations require a local model"),
            Write => ensure!(agent, "Tool unavailable in this mode"),
            Execute => ensure!(
                agent && cfg.allow_shell,
                "Commands are disabled for this session"
            ),
            Network | BrowserInteraction => ensure!(
                agent && cfg.browser.is_some(),
                "Browser unavailable. Enable browser control for this request."
            ),
            _ => bail!("Permission denied"),
        }
    }
    Ok(ToolPermission(required))
}

pub fn can_commit(cfg: &Settings, private: bool, owner: bool) -> bool {
    owner
        && Principal::Owner.has(CommitChanges)
        && cfg.autonomous
        && cfg.mode == "agent"
        && !private
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_scope_never_grants_host_capabilities() {
        for edit in [false, true] {
            for browser in [false, true] {
                let who = Principal::Device { edit, browser };
                for op in [
                    "steer",
                    "unlock_provider",
                    "terminal",
                    "settings",
                    "restore_settings",
                    "lab_run",
                    "bridge",
                    "devices",
                    "open",
                    "update_install",
                    "desktop_access",
                    "unknown",
                    "v1/models",
                ] {
                    assert!(!who.allows(op, false), "{op}");
                }
                assert!(!who.allows("send", true));
                assert_eq!(who.allows("review", false), edit);
                assert_eq!(who.allows("frames", false), edit && browser);
            }
        }
        assert!(!Principal::Owner.allows("unregistered", false));
        assert!(!Principal::Bridge.allows("send", false));
        assert!(!Principal::Bridge.allows("v1/chat/completions", true));
    }
    #[test]
    fn model_has_no_commit_or_secret_tool() {
        let mut cfg = Settings {
            autonomous: true,
            allow_shell: false,
            ..Default::default()
        };
        for kind in [
            "approve",
            "commit",
            "settings",
            "secret",
            "run",
            "browser",
            "computer",
            "show_file",
            "unknown",
        ] {
            assert!(tool(&cfg, kind).is_err())
        }
        assert!(!can_commit(&cfg, true, true));
        assert!(!can_commit(&cfg, false, false));
        cfg.mode = "plan".into();
        assert!(tool(&cfg, "edit").is_err());
        assert!(!can_commit(&cfg, false, true));
    }

    #[test]
    fn commit_allowed_for_confirmed_cloud_owner() {
        let cfg = Settings {
            autonomous: true,
            endpoint: crate::model::CLOUD[2].into(),
            ..Default::default()
        };
        assert!(can_commit(&cfg, false, true));
        assert!(!can_commit(&cfg, true, true));
    }

    #[test]
    fn doctor_requires_agent_mode() {
        let plan = Settings {
            mode: "plan".into(),
            ..Default::default()
        };
        assert!(tool(&plan, "doctor").is_err());
        let agent = Settings {
            mode: "agent".into(),
            ..Default::default()
        };
        assert!(tool(&agent, "doctor").is_ok());
        assert!(tool(&agent, "git").is_ok());
    }
}
