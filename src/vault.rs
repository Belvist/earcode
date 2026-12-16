//! Saved keys are accessed only on explicit owner actions. No Keychain
//! lookups at startup, on a status poll, or while editing a provider.
//! Older profiles may contain a local file. Reads never write it and
//! saves only put new key material in the system store.
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

const LEGACY_SERVICE: &str = "com.earai.provider";
const SERVICE: &str = "com.earai.provider.v2";

fn account(home: &Path, endpoint: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(home.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(endpoint.as_bytes());
    format!("{:x}", hash.finalize())
}

fn vault_file(home: &Path) -> PathBuf {
    home.join("provider-keys.json")
}

fn read_file(home: &Path) -> Result<HashMap<String, String>> {
    let file = vault_file(home);
    if !file.try_exists()? {
        return Ok(HashMap::new());
    }
    let meta = file.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 1024 * 1024,
        "Invalid legacy key file"
    );
    Ok(serde_json::from_slice(&std::fs::read(file)?)?)
}

fn validate(key: &str) -> Result<String> {
    let key = key.trim().to_owned();
    ensure!(
        !key.is_empty() && key.len() <= 4096 && key.bytes().all(|b| b.is_ascii_graphic()),
        "Invalid saved key"
    );
    Ok(key)
}

fn remove_legacy(home: &Path, id: &str) -> Result<()> {
    let mut map = read_file(home)?;
    if map.remove(id).is_some() {
        let file = vault_file(home);
        if map.is_empty() {
            std::fs::remove_file(file)?;
        } else {
            crate::workspace::atomic_write(&file, &serde_json::to_vec(&map)?)?;
        }
    }
    Ok(())
}

fn read_with(
    home: &Path,
    id: &str,
    mut platform: impl FnMut(&str) -> Result<Option<String>>,
) -> Result<String> {
    // Old releases wrote JSON first and could leave a stale OS value.
    // The new namespace distinguishes verified new saves from those copies.
    // A locked/missing service is not proof that no newer key exists.
    // Do not silently use a potentially stale legacy key; offer a session key.
    if let Some(key) = platform(SERVICE)
        .context("Cannot check system key store; unlock it or enter a temporary session key.")?
    {
        return Ok(key);
    }
    if let Some(key) = read_file(home)?.get(id) {
        return validate(key);
    }
    platform(LEGACY_SERVICE)?.context("No saved provider key")
}

pub fn read(home: &Path, endpoint: &str) -> Result<String> {
    let id = account(home, endpoint);
    read_with(home, &id, |service| read_platform(service, &id))
}

fn write_with(
    home: &Path,
    id: &str,
    key: Option<&str>,
    mut platform: impl FnMut(&str, Option<&str>) -> Result<()>,
) -> Result<Option<String>> {
    if let Some(key) = key {
        let key = validate(key)?;
        platform(SERVICE, Some(&key))?;
        // Retire the old system entry too, but always attempt file cleanup.
        let old = platform(LEGACY_SERVICE, None);
        let file = remove_legacy(home, id);
        // The primary write has committed. Let the caller record it as
        // remembered, so users can find and forget it even after cleanup fails.
        return Ok(match (old.is_ok(), file.is_ok()) {
            (true, true) => None,
            (old, file) => Some(format!(
                "Key saved in system store; legacy cleanup incomplete (old system entry removed: {old}; legacy file cleaned: {file})."
            )),
        });
    }
    let new = platform(SERVICE, None);
    let old = platform(LEGACY_SERVICE, None);
    let file = remove_legacy(home, id);
    match (new, old, file) {
        (Ok(()), Ok(()), Ok(())) => Ok(None),
        (new, old, file) => anyhow::bail!(
            "Key removal incomplete (system store: {}; old system entry: {}; legacy file: {}).",
            new.is_ok(),
            old.is_ok(),
            file.is_ok()
        ),
    }
}

pub fn write(home: &Path, endpoint: &str, key: Option<&str>) -> Result<Option<String>> {
    let id = account(home, endpoint);
    write_with(home, &id, key, |service, key| {
        write_platform(service, &id, key)
    })
}

fn read_platform(service: &str, id: &str) -> Result<Option<String>> {
    #[cfg(target_os = "macos")]
    let bytes = match security_framework::passwords::get_generic_password(service, id) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.code() == -25300 => None,
        Err(e) => return Err(e).context("Unlock Keychain or enter the provider key again."),
    };
    #[cfg(not(target_os = "macos"))]
    let bytes = secret_tool("lookup", service, id, None)?;
    bytes
        .map(|bytes| validate(&String::from_utf8(bytes)?))
        .transpose()
}

fn write_platform(service: &str, id: &str, key: Option<&str>) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        use security_framework::passwords::*;
        match key {
            Some(k) => set_generic_password(service, id, k.as_bytes()),
            None => match delete_generic_password(service, id) {
                Err(e) if e.code() == -25300 => Ok(()),
                other => other,
            },
        }
        .context("Cannot update Keychain. Unlock it or use a session key.")?;
    }
    #[cfg(not(target_os = "macos"))]
    secret_tool(
        if key.is_some() { "store" } else { "clear" },
        service,
        id,
        key,
    )?;
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn secret_tool(
    action: &str,
    service: &str,
    id: &str,
    value: Option<&str>,
) -> Result<Option<Vec<u8>>> {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut cmd = Command::new("/usr/bin/secret-tool");
    cmd.arg(action);
    if value.is_some() {
        cmd.arg("--label=EARAI provider");
    }
    let mut child = cmd
        .args(["service", service, "account", id])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Install libsecret-tools or use a session key.")?;
    if let Some(key) = value {
        child
            .stdin
            .take()
            .context("Secret Service unavailable")?
            .write_all(key.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    if matches!(action, "lookup" | "clear")
        && out.status.code() == Some(1)
        && out.stdout.is_empty()
        && out.stderr.is_empty()
    {
        return Ok(None);
    }
    ensure!(
        out.status.success(),
        "Unlock Secret Service or use a session key."
    );
    Ok(Some(out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_are_scoped() {
        let a = account(Path::new("/a"), "http://localhost/v1");
        assert_ne!(a, account(Path::new("/a"), "https://localhost/v1"));
        assert_ne!(a, account(Path::new("/b"), "http://localhost/v1"));
    }

    #[test]
    fn legacy_keys_are_explicit_and_scoped() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let id = account(home, "https://example.com/v1");
        assert!(read_file(home)?.is_empty());
        assert!(!vault_file(home).exists());
        let map = HashMap::from([(id, "fixture".to_owned())]);
        std::fs::write(vault_file(home), serde_json::to_vec(&map)?)?;
        assert_eq!(
            read_with(home, &account(home, "https://example.com/v1"), |_| Ok(None))?,
            "fixture"
        );
        assert_eq!(read_file(home)?, map);
        std::fs::write(vault_file(home), b"{broken")?;
        assert!(read_file(home).is_err());
        Ok(())
    }
    #[test]
    fn save_only_writes_system_store_and_preserves_legacy_on_failure() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        write_with(home, "id", Some(" new "), |service, key| {
            assert_eq!(key, (service == SERVICE).then_some("new"));
            Ok(())
        })?;
        assert!(!vault_file(home).exists());
        let keys = HashMap::from([("id", "old"), ("other", "other")]);
        std::fs::write(vault_file(home), serde_json::to_vec(&keys)?)?;
        assert!(write_with(home, "id", Some("new"), |_, _| anyhow::bail!("locked")).is_err());
        assert_eq!(read_file(home)?.get("id").unwrap(), "old");
        assert_eq!(read_with(home, "id", |_| Ok(None))?, "old");
        write_with(home, "id", Some("new"), |_, _| Ok(()))?;
        assert_eq!(
            read_file(home)?,
            HashMap::from([("other".into(), "other".into())])
        );
        Ok(())
    }

    #[test]
    fn new_system_value_wins_and_partial_delete_is_reported() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        std::fs::write(vault_file(home), br#"{"id":"old"}"#)?;
        assert_eq!(
            read_with(home, "id", |service| {
                assert_eq!(service, SERVICE);
                Ok(Some("new".into()))
            })?,
            "new"
        );
        assert!(read_with(home, "id", |_| anyhow::bail!("locked")).is_err());
        let mut called = vec![];
        let err = write_with(home, "id", None, |service, key| {
            assert_eq!(key, None);
            called.push(service.to_owned());
            if service == SERVICE {
                anyhow::bail!("locked")
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert_eq!(called, [SERVICE, LEGACY_SERVICE]);
        assert!(err.to_string().contains("removal incomplete"));
        assert!(!vault_file(home).exists());
        Ok(())
    }
    #[test]
    fn committed_key_with_incomplete_cleanup_returns_warning() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        std::fs::write(vault_file(home), b"{broken")?;
        let mut committed = false;
        let warning = write_with(home, "id", Some("new"), |service, key| {
            if service == SERVICE {
                assert_eq!(key, Some("new"));
                committed = true;
                Ok(())
            } else {
                anyhow::bail!("legacy store unavailable")
            }
        })?
        .expect("committed save reports incomplete cleanup");
        assert!(committed);
        assert!(warning.contains("legacy cleanup incomplete"));
        assert_eq!(std::fs::read(vault_file(home))?, b"{broken");
        Ok(())
    }
}
