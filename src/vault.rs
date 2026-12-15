//! Opt-in platform storage. A key belongs to one profile and one canonical endpoint.
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::path::Path;

const SERVICE: &str = "com.earai.provider";

fn account(home: &Path, endpoint: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(home.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(endpoint.as_bytes());
    format!("{:x}", hash.finalize())
}

pub fn read(home: &Path, endpoint: &str) -> Result<String> {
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

pub fn write(home: &Path, endpoint: &str, key: Option<&str>) -> Result<()> {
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
}
