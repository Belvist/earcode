//! Host-only onboarding, isolated starter workspace and configuration recovery.
use super::{App, Preferences, workspace};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub fn load(home: &Path) -> Result<(Preferences, bool)> {
    let path = home.join("preferences.json");
    if !path.try_exists()? {
        return Ok((Preferences::default(), false));
    }
    // Bounded read: an oversize file must not be loaded wholesale. It falls
    // through to the recovery branch below (which backs up this capped copy
    // and restores defaults, like corrupt preferences), because propagating
    // an error here would abort startup in the caller.
    let mut raw = Vec::new();
    fs::File::open(&path)
        .context("Cannot read EarCode preferences")?
        .take(1_048_577)
        .read_to_end(&mut raw)
        .context("Cannot read EarCode preferences")?;
    if raw.len() <= 1_048_576
        && let Ok(mut value) = serde_json::from_slice::<Value>(&raw)
        && value.is_object()
        && value["settings"].is_object()
    {
        let mut changed = false;
        // Validate fields independently so a new enum or malformed number
        // cannot erase the rest of the provider profile or project policy.
        let mut settings = json!(crate::model::Settings::default());
        // None is omitted on the wire to preserve legacy profile shape.
        // Include it in the known fields for per-field validation on restart.
        settings["update_channel"] = Value::Null;
        // A custom grant and its endpoint are validated together regardless
        // of serialized key order. Unknown hosts remain rejected by default.
        settings["custom_provider"] = json!(value["settings"]["custom_provider"] == true);
        for (name, v) in &value["settings"].as_object().unwrap().clone() {
            if name == "custom_provider" || settings.get(name).is_none() {
                continue;
            }
            let mut candidate = settings.clone();
            candidate[name] = v.clone();
            if serde_json::from_value::<crate::model::Settings>(candidate.clone())
                .is_ok_and(|mut s| s.check().is_ok())
            {
                settings = candidate;
            } else {
                changed = true;
                if name == "endpoint" {
                    value["cloud_confirmed"] = Value::Null;
                }
            }
        }
        value["settings"] = settings;
        if let Some(rows) = value.get_mut("providers").and_then(Value::as_array_mut) {
            rows.retain(|r| {
                let ok = serde_json::from_value::<crate::SavedProvider>(r.clone()).is_ok();
                changed |= !ok;
                ok
            });
        }
        if let Ok(mut prefs) = serde_json::from_value::<Preferences>(value) {
            let mut seen = std::collections::HashSet::new();
            prefs.providers.retain(|p| seen.insert(p.endpoint.clone()));
            prefs.settings.check()?;
            if changed {
                workspace::atomic_write(&home.join("preferences.salvage.json"), &raw)?;
            }
            return Ok((prefs, changed));
        }
    }
    let backup = home.join(format!("preferences.recovery-{}.json", Uuid::new_v4()));
    // Back up the original file itself (bounded stream copy), not the
    // capped in-memory prefix, so recovery keeps the full preferences
    // (up to the 64MiB bound).
    {
        let src = fs::File::open(&path).context("Cannot read EarCode preferences")?;
        let mut dst = fs::File::create(&backup)?;
        std::io::copy(&mut src.take(64 * 1024 * 1024 + 1), &mut dst)?;
        dst.sync_all()?;
    }
    // Keep only the newest recovery backup instead of accumulating
    // one (potentially large) copy per startup. Runs after the copy
    // succeeds so a failed copy never destroys the last backup.
    if let Ok(entries) = fs::read_dir(home) {
        for entry in entries.flatten() {
            if entry.path() != backup {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("preferences.recovery-") && name.ends_with(".json") {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
    let backup = home.join("preferences.last-good.json");
    if let Ok(file) = fs::File::open(backup)
        && let Ok(mut prefs) = serde_json::from_reader::<_, Preferences>(file.take(1_048_577))
        && prefs.settings.check().is_ok()
    {
        return Ok((prefs, true));
    }
    Ok((Preferences::default(), true))
}
pub fn starter(home: &Path) -> Result<PathBuf> {
    let root = home.join("Playground");
    if !root.try_exists()? {
        let stage = tempfile::Builder::new()
            .prefix("starter-")
            .tempdir_in(home)?;
        for (name, data) in [
            (
                "cart.py",
                "def checkout(price, discount):\n    return price + discount\n",
            ),
            (
                "test_cart.py",
                "import unittest\nfrom cart import checkout\n\n\nclass CartTest(unittest.TestCase):\n    def test_discount(self):\n        self.assertEqual(checkout(100, 20), 80)\n\n    def test_full_price(self):\n        self.assertEqual(checkout(25, 0), 25)\n",
            ),
            (
                "README.md",
                "# EarCode Playground\n\nFind the discount bug in cart.py. Keep both tests intact.\nOpen Lab, choose Python, then run python3 -m unittest.\n\nИсправьте расчёт скидки в cart.py. Сохраните оба теста.\nОткройте Лабораторию, выберите Python и запустите python3 -m unittest.\n",
            ),
        ] {
            workspace::atomic_write(&stage.path().join(name), data.as_bytes())?;
        }
        fs::rename(stage.path(), &root)?;
    }
    ensure!(
        !root.is_symlink() && root.is_dir(),
        "Invalid Playground directory"
    );
    Ok(root)
}
pub async fn diagnose(app: &App) -> Value {
    let root = app.project().root;
    let probe = crate::browser::Browser::default();
    let args = json!({});
    let (browser, lab) = tokio::join!(
        probe.request(&app.host, "probe", &args),
        crate::lab::info(&root)
    );
    probe.reset().await;
    let browser = browser.unwrap_or_else(|e| json!({"error":e.to_string()}));
    let prefs = app.prefs.lock().unwrap().clone();
    let project = app.project();
    let mut errors = Vec::new();
    if let Ok(chats) = project.list() {
        for chat in chats.iter().take(5) {
            if let Some(turn) = chat["turns"].as_array().and_then(|t| t.last())
                && let Some(err) = turn["error"].as_str().filter(|e| !e.is_empty())
            {
                errors.push(json!({
                    "chat": chat["id"].as_str().unwrap_or(""),
                    "outcome": turn["outcome"].as_str().unwrap_or(""),
                    "prompt": workspace::clip(turn["prompt"].as_str().unwrap_or(""), 160),
                    "error": workspace::clip(err, 300),
                }));
            }
        }
    }
    let pending_worktrees = fs::read_dir(project.data.join("worktrees"))
        .map(|rd| rd.flatten().count())
        .unwrap_or(0);
    let log_tail = fs::read(crate::log_path(&app.home))
        .map(|bytes| {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let start = text.len().saturating_sub(8000);
            let start = (start..text.len())
                .find(|i| text.is_char_boundary(*i))
                .unwrap_or(text.len());
            text[start..].to_string()
        })
        .unwrap_or_default();
    json!({"browser":browser,"lab":lab,"arch":std::env::consts::ARCH,"os":std::env::consts::OS,
        "version":env!("CARGO_PKG_VERSION"),"driver":crate::model::launcher().is_some(),
        "settings": prefs.settings, "providers": prefs.providers,
        "recent_errors": errors, "pending_worktrees": pending_worktrees,
        "log_tail": log_tail})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_profile_preserves_model_policy_and_path() -> Result<()> {
        let d = tempfile::tempdir()?;
        let path = d.path().join("preferences.json");
        let legacy = json!({"settings":{"endpoint":"https://192.168.1.5:1234/v1","model":"demo","effort":"retired","step_limit":"many","language":"en"},"recent":["/data"],"lab_required":["/data"]});
        fs::write(&path, legacy.to_string())?;
        let (prefs, repaired) = load(d.path())?;
        assert!(repaired);
        assert_eq!(prefs.settings.model, "demo");
        assert_eq!(prefs.settings.language, "en");
        assert_eq!(prefs.settings.endpoint, "https://192.168.1.5:1234/v1");
        assert!(!prefs.settings.cloud());
        assert_eq!(prefs.settings.effort, "off");
        assert_eq!(prefs.lab_required, prefs.recent);
        assert_eq!(prefs.recent.len(), 1);
        fs::write(
            d.path().join("preferences.last-good.json"),
            serde_json::to_vec(&prefs)?,
        )?;
        fs::write(path, "{")?;
        let (reloaded, recovered) = load(d.path())?;
        assert!(recovered);
        assert_eq!(reloaded.settings.model, "demo");
        assert_eq!(reloaded.lab_required, prefs.lab_required);
        Ok(())
    }

    #[test]
    fn saved_channel_survives_restarts_and_independent_repairs() -> Result<()> {
        let d = tempfile::tempdir()?;
        let path = d.path().join("preferences.json");
        for channel in ["stable", "beta"] {
            let mut stored = json!({"settings":{"update_channel":channel,"step_limit":120}});
            fs::write(&path, stored.to_string())?;
            let (prefs, repaired) = load(d.path())?;
            assert!(!repaired);
            assert_eq!(prefs.settings.update_channel.as_deref(), Some(channel));
            assert_eq!(prefs.settings.step_limit, 120);
            stored["settings"]["step_limit"] = json!(-1);
            fs::write(&path, stored.to_string())?;
            let (prefs, repaired) = load(d.path())?;
            assert!(repaired);
            assert_eq!(prefs.settings.update_channel.as_deref(), Some(channel));
        }
        fs::write(
            &path,
            br#"{"settings":{"update_channel":"unknown","step_limit":14}}"#,
        )?;
        let (prefs, repaired) = load(d.path())?;
        assert!(repaired);
        assert_eq!(prefs.settings.update_channel, None);
        assert_eq!(prefs.settings.step_limit, 14);
        Ok(())
    }

    #[test]
    fn no_overwrite() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = starter(d.path())?;
        fs::write(root.join("cart.py"), "custom")?;
        assert_eq!(
            fs::read_to_string(starter(d.path())?.join("cart.py"))?,
            "custom"
        );
        fs::write(d.path().join("preferences.json"), b"{invalid")?;
        let (_, recovered) = load(d.path())?;
        assert!(recovered);
        let file = fs::read_dir(d.path())?
            .flatten()
            .find(|f| {
                f.file_name()
                    .to_string_lossy()
                    .starts_with("preferences.recovery")
            })
            .unwrap();
        assert_eq!(fs::read(file.path())?, b"{invalid");
        Ok(())
    }
    #[test]
    fn preferences_at_cap_still_load() -> Result<()> {
        let d = tempfile::tempdir()?;
        let mut raw = serde_json::to_vec(&Preferences::default())?;
        raw.resize(1_048_576, b' ');
        fs::write(d.path().join("preferences.json"), &raw)?;
        let (_, recovered) = load(d.path())?;
        assert!(!recovered);
        Ok(())
    }
    #[test]
    fn oversize_preferences_recover() -> Result<()> {
        let d = tempfile::tempdir()?;
        fs::write(d.path().join("preferences.json"), vec![b'x'; 1_500_000])?;
        let (_, recovered) = load(d.path())?;
        assert!(recovered);
        let backup = fs::read_dir(d.path())?
            .flatten()
            .find(|f| {
                f.file_name()
                    .to_string_lossy()
                    .starts_with("preferences.recovery")
            })
            .unwrap();
        assert_eq!(fs::metadata(backup.path())?.len(), 1_500_000);
        Ok(())
    }
}
