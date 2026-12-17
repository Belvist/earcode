//! Owner-requested dependency preparation. Only manifests enter this networked
//! container. Test commands always run afterwards in a different, offline container.
use super::*;
use std::collections::BTreeMap;
const PY: &str = "python3 -m pip install --disable-pip-version-check --no-cache-dir --no-deps --only-binary=:all: --target /var/tmp/earai/python -r requirements.txt";
const NODE: &str = "npm ci --registry=https://registry.npmjs.org --ignore-scripts --no-audit --no-fund --cache=/tmp/npm";
const RUST: &str = r#"mkdir src && touch src/lib.rs src/main.rs && cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')""#;

pub(super) struct Plan {
    pub tag: String,
    files: BTreeMap<String, String>,
    install: &'static str,
}
impl Plan {
    pub(super) fn requires_packages(&self, key: &str) -> Result<bool> {
        Ok(match key {
            "rust" => toml::from_str::<toml::Value>(&self.files["Cargo.lock"])?
                .get("package")
                .and_then(toml::Value::as_array)
                .context("Invalid Cargo.lock")?
                .iter()
                .any(|entry| entry.get("source").is_some()),
            "node" => serde_json::from_str::<Value>(&self.files["package-lock.json"])?["packages"]
                .as_object()
                .context("Invalid package lock")?
                .keys()
                .any(|k| !k.is_empty()),
            "python" => self.files["requirements.txt"]
                .lines()
                .map(str::trim)
                .any(|l| !l.is_empty() && !l.starts_with('#')),
            _ => true,
        })
    }
}
fn registry_only(value: &toml::Value) -> bool {
    match value {
        toml::Value::Table(t) => t.iter().all(|(k, v)| {
            !matches!(k.as_str(), "git" | "registry" | "registry-index") && registry_only(v)
        }),
        toml::Value::Array(a) => a.iter().all(registry_only),
        _ => true,
    }
}
fn validate(key: &str, files: &BTreeMap<String, String>) -> Result<&'static str> {
    match key {
        "rust" => {
            let manifest: toml::Value = toml::from_str(&files["Cargo.toml"])?;
            let lock: toml::Value = toml::from_str(&files["Cargo.lock"])?;
            ensure!(
                registry_only(&manifest),
                "Only crates.io dependencies supported"
            );
            for entry in lock
                .get("package")
                .and_then(|x| x.as_array())
                .context("Invalid Cargo.lock")?
            {
                if let Some(s) = entry.get("source") {
                    ensure!(
                        s.as_str() == Some("registry+https://github.com/rust-lang/crates.io-index")
                            && entry
                                .get("checksum")
                                .and_then(|v| v.as_str())
                                .is_some_and(
                                    |s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
                                ),
                        "Only checksummed crates.io packages supported"
                    );
                }
            }
            Ok(RUST)
        }
        "node" => {
            let lock: Value = serde_json::from_str(&files["package-lock.json"])?;
            ensure!(lock["lockfileVersion"] == 3, "Use npm lockfileVersion 3");
            for (name, p) in lock["packages"]
                .as_object()
                .context("Invalid package lock")?
            {
                if name.is_empty() {
                    continue;
                }
                ensure!(
                    name.starts_with("node_modules/")
                        && !name.contains("..")
                        && p["link"] != true
                        && p["resolved"]
                            .as_str()
                            .is_some_and(|s| s.starts_with("https://registry.npmjs.org/"))
                        && p["integrity"]
                            .as_str()
                            .is_some_and(|s| s.starts_with("sha512-") || s.starts_with("sha256-")),
                    "Use npm registry packages with integrity hashes"
                );
            }
            Ok(NODE)
        }
        "python" => {
            for line in files["requirements.txt"]
                .lines()
                .map(str::trim)
                .filter(|s| !s.starts_with('#') && !s.is_empty())
            {
                let (name, v) = line
                    .split_once("==")
                    .context("Pin Python dependencies using package==version")?;
                ensure!(
                    name.starts_with(|c: char| c.is_ascii_alphanumeric())
                        && name
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                        && !v.is_empty()
                        && v.bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"-_+.".contains(&c)),
                    "Use pinned Python wheel dependencies only"
                );
            }
            Ok(PY)
        }
        _ => bail!("Unknown environment"),
    }
}
pub(super) fn plan(root: &Path, key: &str, base: &str) -> Result<Option<Plan>> {
    let names: &[&str] = match key {
        "rust" => &["Cargo.lock", "Cargo.toml"],
        "node" => &["package-lock.json", "package.json"],
        "python" => &["requirements.txt"],
        _ => bail!("Unknown environment"),
    };
    if !root.join(names[0]).is_file() {
        return Ok(None);
    }
    let mut files = BTreeMap::new();
    let mut hash = Sha256::new();
    hash.update(b"earai-deps-2");
    hash.update(base);
    for name in names {
        let data = workspace::read(root, name)?;
        hash.update((data.len() as u64).to_be_bytes());
        hash.update(data.as_bytes());
        files.insert(name.to_string(), data);
    }
    let install = validate(key, &files)?;
    hash.update(install);
    Ok(Some(Plan {
        tag: format!("earai-deps-{key}:{:x}", hash.finalize()),
        files,
        install,
    }))
}
pub(super) async fn describe(root: &Path, key: &str, base: &str) -> Value {
    match plan(root, key, base) {
        Ok(Some(p)) => {
            json!({"ready":image_id(&p.tag).await.is_ok(),"files":p.files.keys().collect::<Vec<_>>(),"ticket":p.tag})
        }
        Ok(None) => Value::Null,
        Err(e) => json!({"error":workspace::clip(&e.to_string(),160)}),
    }
}
pub async fn prepare(root: &Path, key: &str, ticket: &str) -> Result<Value> {
    let (key, image, _) = runtime(root, key)?;
    let base = image_id(image).await?;
    let p = plan(root, key, &base)?.context("No dependency manifest")?;
    ensure!(p.tag == ticket, "Dependencies changed. Reopen Lab.");
    let mut archive = tar::Builder::new(Vec::new());
    for (name, body) in &p.files {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o600);
        header.set_size(body.len() as u64);
        header.set_cksum();
        archive.append_data(&mut header, name, body.as_bytes())?;
    }
    let data = archive.into_inner()?;
    let name = format!("earai-deps-{}", Uuid::new_v4());
    let _cleanup = Cleanup(name.clone());
    // Caps mirror lab.rs test containers: memory-swap pinned to memory.
    // --pids-limit/--security-opt already set in the arg list below.
    // --tmpfs /var/tmp deliberately NOT added and --read-only omitted:
    // installs write /var/tmp/earai plus /tmp (HOME, npm cache), and that
    // tree must persist into the committed image (docker commit excludes
    // tmpfs contents), so those writes are not tmpfs-confined here.
    let mut child=cli()?.args(["run","--name",&name,"--interactive","--pull=never","--user=65534:65534","--cap-drop=ALL","--security-opt=no-new-privileges","--pids-limit=128","--cpus=2","--memory=1g","--memory-swap=1g","--log-driver=none","--env=HOME=/tmp","--env=CARGO_HOME=/var/tmp/earai/cargo","--entrypoint=/bin/sh",&base,"-c",
      "set -eu; mkdir /var/tmp/earai; cd /var/tmp/earai; tar -xf -; timeout -s KILL 225 /bin/sh -c \"$1\"; rm -f Cargo.lock Cargo.toml package-lock.json package.json requirements.txt; exit 0","earai",p.install])
       .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    let (exit, sent, _, stderr) = timeout(Duration::from_secs(240), async {
        tokio::join!(
            child.wait(),
            async move {
                let result = stdin.write_all(&data).await;
                drop(stdin);
                result
            },
            workspace::collect(out),
            workspace::collect(err)
        )
    })
    .await
    .context("Dependency preparation timed out")?;
    sent?;
    ensure!(
        exit?.success(),
        "Dependency preparation failed · {}",
        workspace::clip(&stderr?, 800)
    );
    let commit = timeout(
        Duration::from_secs(90),
        cli()?.args(["commit", &name, &p.tag]).output(),
    )
    .await??;
    ensure!(commit.status.success(), "Could not save dependencies");
    let id = image_id(&p.tag).await?;
    Ok(json!({"runtime":key,"image_id":id,"ready":true}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_supported_sources_and_exact_versions() -> Result<()> {
        let d = tempfile::tempdir()?;
        let r = d.path().canonicalize()?;
        std::fs::write(r.join("requirements.txt"), "requests==2.32.4\n")?;
        let first = plan(&r, "python", "base")?.unwrap().tag;
        std::fs::write(r.join("requirements.txt"), "requests==2.32.5\n")?;
        assert_ne!(first, plan(&r, "python", "base")?.unwrap().tag);
        std::fs::write(r.join("requirements.txt"), "-r other.txt\n")?;
        assert!(plan(&r, "python", "base").is_err());
        std::fs::write(
            r.join("Cargo.toml"),
            "[dependencies]\nfoo={git='https://example.invalid'}",
        )?;
        std::fs::write(r.join("Cargo.lock"), "package=[]")?;
        assert!(plan(&r, "rust", "base").is_err());
        Ok(())
    }
}
