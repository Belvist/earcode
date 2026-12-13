//! Host-only onboarding, isolated starter workspace and configuration recovery.
use super::{App, Preferences, workspace};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub fn load(home: &Path) -> Result<(Preferences, bool)> {
    let path = home.join("preferences.json");
    if !path.try_exists()? {
        return Ok((Preferences::default(), false));
    }
    let raw = fs::read(&path).context("Cannot read EARAI preferences")?;
    if let Ok(mut prefs) = serde_json::from_slice::<Preferences>(&raw)
        && prefs.settings.check().is_ok()
    {
        return Ok((prefs, false));
    }
    let backup = home.join(format!("preferences.recovery-{}.json", Uuid::new_v4()));
    workspace::atomic_write(&backup, &raw)?;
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
}
