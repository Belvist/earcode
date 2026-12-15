//! Saved keys are accessed only on explicit owner actions. No Keychain
//! lookups at startup, on a status poll, or while editing a provider.
//! Early RC.15 profiles may contain a local file. Never create it or
//! migrate keys out of the system store during a read.
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

const SERVICE: &str = "com.earai.provider";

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

pub fn read(home: &Path, endpoint: &str) -> Result<String> {
    let id = account(home, endpoint);
    if let Some(key) = read_file(home)?.get(&id) {
        return validate(key);
    }
    read_platform(home, endpoint)
}

pub fn write(home: &Path, endpoint: &str, key: Option<&str>) -> Result<()> {
    let id = account(home, endpoint);
    match key {
        Some(k) => {
            // The profile file is read first, so write it before the
            // platform store: a platform failure afterwards cannot
            // resurrect a stale key over the new one. The platform
            // write is best-effort synchronization for explicit
            // unlock reads (and may prompt once on signature change).
            let mut map = read_file(home)?;
            map.insert(id, validate(k)?);
            crate::workspace::atomic_write(&vault_file(home), &serde_json::to_vec(&map)?)?;
            let _ = write_platform(home, endpoint, Some(k));
            Ok(())
        }
        None => {
            write_platform(home, endpoint, None)?;
            let mut map = read_file(home)?;
            if map.remove(&id).is_some() {
                crate::workspace::atomic_write(&vault_file(home), &serde_json::to_vec(&map)?)?;
            }
            Ok(())
        }
    }
}

fn read_platform(home: &Path, endpoint: &str) -> Result<String> {
    let id = account(home, endpoint);
    #[cfg(target_os = "macos")]
    let bytes = security_framework::passwords::get_generic_password(SERVICE, &id)
        .context("Unlock Keychain or enter the provider key again.")?;
    #[cfg(not(target_os = "macos"))]
    let bytes = secret_tool("lookup", &id, None)?;
    let key = String::from_utf8(bytes)?.trim().to_owned();
    ensure!(
        !key.is_empty() && key.len() <= 4096 && key.bytes().all(|b| b.is_ascii_graphic()),
        "Invalid saved key"
    );
    Ok(key)
}

fn write_platform(home: &Path, endpoint: &str, key: Option<&str>) -> Result<()> {
    let id = account(home, endpoint);
    #[cfg(target_os = "macos")]
    {
        use security_framework::passwords::*;
        match key {
            Some(k) => set_generic_password(SERVICE, &id, k.as_bytes()),
            None => match delete_generic_password(SERVICE, &id) {
                Err(e) if e.code() == -25300 => Ok(()),
                other => other,
            },
        }
        .context("Cannot update Keychain. Unlock it or use a session key.")?;
    }
    #[cfg(not(target_os = "macos"))]
    secret_tool(if key.is_some() { "store" } else { "clear" }, &id, key)?;
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn secret_tool(action: &str, id: &str, value: Option<&str>) -> Result<Vec<u8>> {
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
        .args(["service", SERVICE, "account", id])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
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
    ensure!(
        out.status.success(),
        "Unlock Secret Service or use a session key."
    );
    Ok(out.stdout)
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
        assert_eq!(read(home, "https://example.com/v1")?, "fixture");
        assert_eq!(read_file(home)?, map);
        std::fs::write(vault_file(home), b"{broken")?;
        assert!(read_file(home).is_err());
        Ok(())
    }
}
