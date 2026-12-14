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
        .context("Cannot read EARAI preferences")?
        .take(1_048_577)
        .read_to_end(&mut raw)
        .context("Cannot read EARAI preferences")?;
    if raw.len() <= 1_048_576
        && let Ok(mut prefs) = serde_json::from_slice::<Preferences>(&raw)
    {
        let mut seen = std::collections::HashSet::new();
        prefs.providers.retain(|p| seen.insert(p.endpoint.clone()));
        prefs.providers.truncate(12);
        if prefs.settings.check().is_ok() {
            return Ok((prefs, false));
        }
        // Salvage: one invalid field (a retired endpoint, a new enum
        // value from a newer build) must not wipe the whole profile.
        // Keep everything else; reset only what fails validation.
        let mut salvaged = prefs.clone();
        salvaged.settings.effort.clear();
        if salvaged.settings.check().is_ok() {
            {
                let backup = home.join(format!("preferences.salvage-{}.json", Uuid::new_v4()));
                if fs::copy(&path, &backup).is_ok()
                    && let Ok(entries) = fs::read_dir(home)
                {
                    for entry in entries.flatten() {
                        if entry.path() != backup {
                            let name = entry.file_name().to_string_lossy().into_owned();
                            if name.starts_with("preferences.salvage-") {
                                let _ = fs::remove_file(entry.path());
                            }
                        }
                    }
                }
            }
            return Ok((salvaged, true));
        }
        salvaged.settings.endpoint = crate::model::LOCAL.into();
        if salvaged.settings.check().is_ok() {
            {
                let backup = home.join(format!("preferences.salvage-{}.json", Uuid::new_v4()));
                if fs::copy(&path, &backup).is_ok()
                    && let Ok(entries) = fs::read_dir(home)
                {
                    for entry in entries.flatten() {
                        if entry.path() != backup {
                            let name = entry.file_name().to_string_lossy().into_owned();
                            if name.starts_with("preferences.salvage-") {
                                let _ = fs::remove_file(entry.path());
                            }
                        }
                    }
                }
            }
            return Ok((salvaged, true));
        }
    }
    let backup = home.join(format!("preferences.recovery-{}.json", Uuid::new_v4()));
    // Back up the original file itself (bounded stream copy), not the
    // capped in-memory prefix, so recovery keeps the full preferences
    // (up to the 64MiB bound).
    {
        let src = fs::File::open(&path).context("Cannot read EARAI preferences")?;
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
                "# EARAI Playground\n\nFind the discount bug in cart.py. Keep both tests intact.\nOpen Lab, choose Python, then run python3 -m unittest.\n\nИсправьте расчёт скидки в cart.py. Сохраните оба теста.\nОткройте Лабораторию, выберите Python и запустите python3 -m unittest.\n",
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
    json!({"browser":browser,"lab":lab,"arch":std::env::consts::ARCH,"os":std::env::consts::OS,
        "version":env!("CARGO_PKG_VERSION"),"driver":crate::model::launcher().is_some()})
}
#[cfg(test)]
mod tests {
    use super::*;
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
