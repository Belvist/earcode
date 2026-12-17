//! Use disposable snapshots only. Never mount the workspace or fall back to a host shell.
pub mod deps;
#[cfg(target_os = "macos")]
mod local;
mod supervisor;
use crate::{
    quality,
    workspace::{self, Change},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};
use uuid::Uuid;

#[cfg(target_os = "macos")]
pub const IMAGES: [(&str, &str, &str); 3] = [
    ("python", "Python · macOS", "python3 -m unittest"),
    ("node", "Node.js · macOS", "node --test"),
    ("rust", "Rust · macOS", "cargo test --offline"),
];
#[cfg(not(target_os = "macos"))]
pub const IMAGES: [(&str, &str, &str); 3] = [
    ("python", "python:3.12-slim", "python3 -m unittest"),
    ("node", "node:22-alpine", "node --test"),
    ("rust", "rust:1-slim", "cargo test --offline"),
];
pub fn detect(root: &Path) -> &'static str {
    if root.join("Cargo.toml").is_file() {
        "rust"
    } else if root.join("package.json").is_file() {
        "node"
    } else {
        "python"
    }
}
pub fn runtime(root: &Path, name: &str) -> Result<(&'static str, &'static str, &'static str)> {
    let name = if name == "auto" { detect(root) } else { name };
    IMAGES
        .iter()
        .copied()
        .find(|(k, _, _)| *k == name)
        .context("Unknown environment")
}
fn cli() -> Result<Command> {
    ensure!(
        !cfg!(target_os = "macos"),
        "External container commands are disabled in macOS Lab"
    );
    let bin = [
        "/usr/local/bin/docker",
        "/opt/homebrew/bin/docker",
        "/usr/bin/docker",
        "/Applications/Docker.app/Contents/Resources/bin/docker",
    ]
    .into_iter()
    .find(|p| Path::new(p).is_file())
    .context("Install Docker Desktop to use the lab")?;
    let socket = [
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".docker/run/docker.sock"),
        PathBuf::from("/var/run/docker.sock"),
    ]
    .into_iter()
    .find(|p| p.is_absolute() && p.exists())
    .context("Start Docker Desktop and try again")?;
    let mut c = Command::new(bin);
    c.env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/local/bin")
        .env("HOME", "/var/empty")
        .arg("--host")
        .arg(format!("unix://{}", socket.display()))
        .current_dir("/")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    Ok(c)
}
async fn image_id(image: &str) -> Result<String> {
    #[cfg(target_os = "macos")]
    if let Some((key, _, _)) = IMAGES.iter().find(|(_, name, _)| *name == image) {
        return local::identity(key);
    }
    let out = timeout(
        Duration::from_secs(6),
        cli()?
            .args(["image", "inspect", "--format={{.Id}}", image])
            .output(),
    )
    .await??;
    ensure!(
        out.status.success(),
        "Start Docker or install the image · docker pull {image}"
    );
    let id = String::from_utf8(out.stdout)?.trim().to_owned();
    ensure!(id.starts_with("sha256:") && id.len() == 71, "Invalid image");
    Ok(id)
}
pub async fn pull(root: &Path, key: &str) -> Result<Value> {
    let (_, image, _) = runtime(root, key)?;
    let result = timeout(
        Duration::from_secs(240),
        cli()?
            .args(["pull", image])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output(),
    )
    .await
    .context("Image pull timed out")??;
    ensure!(
        result.status.success(),
        "Start Docker and check your network connection"
    );
    Ok(json!({"image":image,"image_id":image_id(image).await?}))
}

pub async fn info(root: &Path) -> Value {
    let mut images = vec![];
    for (key, name, cmd) in IMAGES {
        let id = image_id(name).await;
        let deps = match &id {
            _ if cfg!(target_os = "macos") => Value::Null,
            Ok(id) => deps::describe(root, key, id).await,
            Err(_) => Value::Null,
        };
        images.push(json!({"deps":deps,"key":key,"image":name,"command":cmd,"available":id.is_ok(),"reason":id.err().map(|e|e.to_string())}));
    }
    json!({"auto":detect(root),"images":images,"local":cfg!(target_os="macos")})
}

/// Runner injected into the container for the standard unittest
/// command. Counts come from unittest result objects (not project
/// stdout), and the discovered test-id set is reported so verified()
/// can require the same tests to exist before and after the change.
/// A determined patch can still monkeypatch unittest internals;
/// this raises the bar from printing a fake summary to subverting
/// the framework itself. os._exit after printing skips atexit
/// handlers and background threads, so late forged lines cannot
/// follow the real harness line.
const HARNESS_PY: &str = r#"import hashlib
import json
import os
import sys
import unittest

def flatten(suite):
    for test in suite:
        if isinstance(test, unittest.TestSuite):
            yield from flatten(test)
        else:
            yield test

loader = unittest.TestLoader()
suite = loader.discover(".", pattern="test*.py")
tests = list(flatten(suite))
ids = sorted(t.id() for t in tests)
runner = unittest.TextTestRunner(stream=sys.stderr, verbosity=1)
result = runner.run(suite)
payload = {
    "earai_harness": True,
    "discovered": result.testsRun,
    "passed": result.testsRun - len(result.failures) - len(result.errors) - len(result.skipped),
    "skipped": len(result.skipped),
    "failed": len(result.failures),
    "errors": len(result.errors),
    "ids_sha": hashlib.sha256("\n".join(ids).encode()).hexdigest(),
}
if len(ids) <= 2000:
    payload["ids"] = ids
print("EARAI_HARNESS " + json.dumps(payload), flush=True)
os._exit(0 if result.wasSuccessful() else 1)
"#;

struct Snapshot {
    files: Vec<(String, Vec<u8>, u32)>,
}
impl Snapshot {
    fn read(root: &Path, paths: Vec<String>, change: Option<&Change>) -> Result<Self> {
        ensure!(
            paths.len() <= 50_000,
            "Too many project files for an isolated snapshot ({})",
            paths.len()
        );
        let mut files = vec![];
        let mut bytes = 0;
        let mut skipped = 0usize;
        for p in paths {
            let f = workspace::open_file(root, &p)?;
            let meta = f.metadata()?;
            if !meta.is_file() || meta.len() > 8 * 1024 * 1024 {
                skipped += 1;
                continue;
            }
            let mut data = Vec::new();
            f.take(8 * 1024 * 1024 + 1).read_to_end(&mut data)?;
            if data.len() > 8 * 1024 * 1024 || bytes + data.len() > 48 * 1024 * 1024 {
                skipped += 1;
                continue;
            }
            bytes += data.len();
            #[cfg(unix)]
            let executable = {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o111 != 0
            };
            #[cfg(not(unix))]
            let executable = false;
            files.push((p, data, if executable { 0o700 } else { 0o600 }));
        }
        if let Some(c) = change {
            let before = files
                .iter()
                .find(|(p, _, _)| p == &c.path)
                .map(|(_, b, _)| b.as_slice());
            ensure!(
                before == c.before.as_deref().map(str::as_bytes),
                "File changed before comparison"
            );
        }
        ensure!(
            skipped == 0,
            "Incomplete Lab snapshot ({skipped} files exceed the 8 MiB file or 48 MiB total limit). Exclude generated files or select a smaller project."
        );
        Ok(Self { files })
    }
    fn archive(&self, change: Option<&Change>, harness: Option<&str>) -> Result<Vec<u8>> {
        let mut tar = tar::Builder::new(Vec::new());
        let mut add = |p: &str, bytes: &[u8], mode: u32| -> Result<()> {
            let mut h = tar::Header::new_gnu();
            h.set_mode(mode);
            h.set_size(bytes.len() as u64);
            h.set_cksum();
            tar.append_data(&mut h, p, bytes)?;
            Ok(())
        };
        for (path, data, mode) in &self.files {
            let src = change
                .filter(|c| &c.path == path)
                .map(|c| c.after.as_bytes())
                .unwrap_or(data);
            add(path, src, *mode)?;
        }
        if let Some(c) = change.filter(|c| c.before.is_none()) {
            add(&c.path, c.after.as_bytes(), 0o600)?;
        }
        if let Some(h) = harness {
            add(".earai-harness.py", h.as_bytes(), 0o600)?;
        }
        Ok(tar.into_inner()?)
    }
}

struct Cleanup(String);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let name = std::mem::take(&mut self.0);
        if !name.is_empty() {
            std::thread::spawn(move || {
                if let Ok(mut cmd) = cli() {
                    let _ = cmd
                        .as_std_mut()
                        .args(["rm", "-f", &name])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
            });
        }
    }
}
async fn execute(id: &str, command: &str, archive: Vec<u8>, rust: bool) -> Result<Value> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
    let _slot = SLOTS.acquire().await?;
    #[cfg(target_os = "macos")]
    if id.starts_with("macos:") {
        return local::execute(id, command, archive).await;
    }
    let name = format!("earai-{}", Uuid::new_v4());
    let start = Instant::now();
    let mut cleanup = Cleanup(name.clone());
    let mut cmd = cli()?;
    // Merge stderr into stdout in-container: quality::report parses one
    // combined stream and requires terminal summaries (cargo writes
    // progress to stderr, results to stdout).
    cmd.args([
        "run",
        "--rm",
        "--name",
        &name,
        "--pull=never",
        "--init",
        "--interactive",
        "--network=none",
        "--read-only",
        "--user=65534:65534",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--pids-limit=128",
        "--cpus=2",
        if rust {"--memory=2g"}else{"--memory=1g"},
        if rust {"--memory-swap=2g"}else{"--memory-swap=1g"},
        "--log-driver=none",
        "--tmpfs",
        "/tmp:rw,nosuid,nodev,noexec,size=128m,mode=1777",
        "--tmpfs",
        if rust{"/work:rw,nosuid,nodev,exec,size=1280m,mode=1777"}else{"/work:rw,nosuid,nodev,exec,size=512m,mode=1777"},
        "--workdir=/work",
        "--env=HOME=/tmp",
        "--env=NO_COLOR=1",
        "--env=CARGO_NET_OFFLINE=true",
        "--env=CI=1",
        "--env=PYTHONUNBUFFERED=1",
        "--env=CARGO_BUILD_JOBS=2",
        "--env=CARGO_PROFILE_TEST_DEBUG=0",
        "--env=CARGO_INCREMENTAL=0",
        "--env=PYTHONPATH=/var/tmp/earai/python",
        "--env=npm_config_offline=true",
        "--entrypoint=/bin/sh",
        id,
        "-c",
        "tar -xf - || exit 125; if test -d /var/tmp/earai/cargo; then export CARGO_HOME=/var/tmp/earai/cargo; fi; if test -d /var/tmp/earai/node_modules; then ln -s /var/tmp/earai/node_modules /work/node_modules || exit 125; fi; exec timeout -s KILL 115 /bin/sh -c \"$1\" 2>&1",
        "earai",
        command,
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let mut input = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (status, send, stdout, stderr) = timeout(Duration::from_secs(120), async {
        tokio::join!(
            child.wait(),
            async move {
                let res = input.write_all(&archive).await;
                drop(input);
                res
            },
            workspace::collect(stdout),
            workspace::collect(stderr)
        )
    })
    .await
    .context("Lab timed out after 120 seconds")?;
    let code = status?.code().unwrap_or(-1);
    let output = stdout?;
    if code == 125 || send.is_err() {
        bail!(
            "Container setup failed · {}",
            workspace::clip(&format!("{output}{}", stderr?), 550)
        )
    }
    cleanup.0.clear();
    Ok(
        json!({"exit":code,"output":output,"ms":start.elapsed().as_millis(),"evidence":quality::report(command,code,&output)}),
    )
}
pub async fn sample() -> Result<Value> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    std::fs::write(
        root.join("cart.py"),
        "def checkout(price, discount):\n    return price + discount\n",
    )?;
    std::fs::write(
        root.join("test_cart.py"),
        "import unittest\nfrom cart import checkout\nclass CartTest(unittest.TestCase):\n    def test_discount(self):\n        self.assertEqual(checkout(100, 20), 80)\n",
    )?;
    let change = Change::prepare(
        &root,
        "cart.py",
        Some("price + discount"),
        "price - discount",
    )?;
    run(&root, "python", "python3 -m unittest", Some(change)).await
}
pub async fn run(root: &Path, name: &str, command: &str, change: Option<Change>) -> Result<Value> {
    compare(root, name, command, change, &[]).await
}
pub(crate) async fn doctor(root: &Path) -> Result<String> {
    let mut lines = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for key in ["auto", "python", "node", "rust"] {
        let (runtime, image, cmd) = runtime(root, key)?;
        if !seen.insert(runtime) {
            continue;
        }
        match image_id(image).await {
            Ok(base) if cfg!(target_os = "macos") => {
                let deps = match deps::plan(root, runtime, &base) {
                    Ok(Some(plan)) if plan.requires_packages(runtime).unwrap_or(true) => {
                        "locked packages unavailable offline"
                    }
                    Err(_) => "invalid dependency plan",
                    _ => "local toolchain only",
                };
                lines.push(format!(
                    "{runtime}: macOS Lab available, offline snapshot, command `{cmd}`, {deps}"
                ));
            }
            Ok(base) => {
                let deps = match deps::plan(root, runtime, &base) {
                    Ok(Some(p)) => {
                        if image_id(&p.tag).await.is_ok() {
                            "dependencies prepared".to_string()
                        } else {
                            "dependencies NOT prepared (prepare them first)".to_string()
                        }
                    }
                    Ok(None) => "no locked dependencies".to_string(),
                    Err(e) => format!(
                        "dependency plan error: {}",
                        workspace::clip(&e.to_string(), 120)
                    ),
                };
                lines.push(format!(
                    "{runtime}: image {image} pulled, command `{cmd}`, {deps}"
                ));
            }
            Err(e) => {
                let msg = e.to_string();
                if msg.to_lowercase().contains("docker pull")
                    || msg.to_lowercase().contains("no such image")
                {
                    lines.push(format!(
                        "{runtime}: image {image} NOT pulled, command `{cmd}` (pull/prepare first)"
                    ));
                } else {
                    lines.push(format!(
                        "{runtime}: image {image} check failed: {}, command `{cmd}`",
                        workspace::clip(&msg, 120)
                    ));
                }
            }
        }
    }
    Ok(lines.join("\n"))
}

pub(crate) async fn prepare_deps(root: &Path, key: &str) -> Result<String> {
    let (runtime, image, _) = runtime(root, key)?;
    if cfg!(target_os = "macos") {
        let id = image_id(image).await?;
        if let Some(plan) = deps::plan(root, runtime, &id)?
            && plan.requires_packages(runtime)?
        {
            bail!("{runtime} needs packages. macOS Lab is offline and cannot install them.");
        }
        let check = match runtime {
            "python" => "python3 -V",
            "node" => "node -v",
            _ => "cargo -V",
        };
        let result = execute(
            &id,
            check,
            Snapshot { files: vec![] }.archive(None, None)?,
            runtime == "rust",
        )
        .await?;
        ensure!(result["exit"] == 0, "Local runtime unavailable");
        return Ok(format!(
            "No locked dependencies to prepare for {runtime}. {}",
            result["output"].as_str().unwrap_or_default()
        ));
    }
    let base = match image_id(image).await {
        Ok(base) => base,
        Err(_) => {
            return Ok(format!(
                "Cannot prepare {runtime}: base image {image} is not pulled (open Lab and pull it first)."
            ));
        }
    };
    match deps::plan(root, runtime, &base)? {
        None => Ok(format!("No locked dependencies to prepare for {runtime}.")),
        Some(plan) => {
            let ticket = plan.tag.clone();
            match deps::prepare(root, runtime, &ticket).await {
                Ok(result) => Ok(format!(
                    "Prepared {runtime} dependencies: {}",
                    workspace::clip(&result.to_string(), 400)
                )),
                Err(e) => Ok(format!(
                    "Cannot prepare {runtime}: {}",
                    workspace::clip(&e.to_string(), 300)
                )),
            }
        }
    }
}

pub(crate) async fn compare(
    root: &Path,
    name: &str,
    command: &str,
    change: Option<Change>,
    history: &[crate::transaction::AppliedChange],
) -> Result<Value> {
    let changeset = change.as_ref().map(|change| {
        let mut changes = history.to_vec();
        changes.push(crate::transaction::AppliedChange {
            step: String::new(),
            path: change.path.clone(),
            before: change.before.clone(),
            after: change.after.clone(),
        });
        crate::transaction::reviewed_sha(&changes)
    });
    ensure!(
        !command.trim().is_empty() && command.len() <= 4096 && !command.contains('\0'),
        "Invalid lab command"
    );
    let (runtime, image, cmd) = runtime(root, name)?;
    let base = image_id(image).await?;
    // Never silently fall back to a bare language image when the project
    // declares dependencies. That turns a missing preparation step into a
    // confusing compiler/test failure inside an offline container.
    let prepared = match deps::plan(root, runtime, &base)? {
        Some(plan) if cfg!(target_os="macos") && !plan.requires_packages(runtime)? => None,
        Some(_) if cfg!(target_os="macos") => bail!("This project requires locked dependencies. macOS Lab cannot install them offline."),
        Some(plan) => Some(
            image_id(&plan.tag)
                .await
                .with_context(|| format!(
                    "Dependencies for {runtime} are not prepared. Open Lab, select {runtime}, and prepare the locked project dependencies before running this command."
                ))?,
        ),
        None => None,
    };
    let id = prepared.as_ref().unwrap_or(&base);
    let harness = runtime == "python" && command.trim() == cmd.trim();
    let paths = workspace::index(root).await?;
    let root = root.to_path_buf();
    let root_for_suite = root.clone();
    let (baseline, candidate, count, hash, probe) = tokio::task::spawn_blocking(move || {
        let snap = Snapshot::read(&root, paths, change.as_ref())?;
        let harness_file = harness.then_some(HARNESS_PY);
        let before = if change.is_some() {
            Some(snap.archive(None, harness_file)?)
        } else {
            None
        };
        // Snapshot identity excludes the injected harness file:
        // verify_snapshot recomputes over project files only.
        let hash = format!("{:x}", Sha256::digest(snap.archive(None, None)?));
        let probe = change
            .as_ref()
            .filter(|_| harness)
            .and_then(|c| supervisor::plan(&snap, c));
        Ok::<_, anyhow::Error>((
            before,
            snap.archive(change.as_ref(), harness_file)?,
            snap.files.len(),
            hash,
            probe,
        ))
    })
    .await??;
    let effective = if harness {
        "python3 .earai-harness.py"
    } else {
        command
    };

    let before = if let Some(data) = baseline {
        Some(execute(id, effective, data, runtime == "rust").await?)
    } else {
        None
    };
    let candidate_sha = format!("{:x}", Sha256::digest(&candidate));
    let after = execute(id, effective, candidate, runtime == "rust").await?;
    let mut report = json!({"runtime":runtime,"image":image,"prepared":prepared.is_some(),"image_id":id,"snapshot":hash,"candidate_sha":candidate_sha,"changeset_sha":changeset,"files":count,"command":command,"before":before,"after":after});
    if let Some(discovery) = probe.as_ref().and_then(|p| p.discovery.as_ref()) {
        report["discovery"] = discovery.clone();
    }
    let suite_ok = verified(&root_for_suite, runtime, &report)?;
    if suite_ok && let Some(probe) = probe {
        report["supervisor"] = supervisor::observe(id, probe).await?;
    }
    let status = supervisor::status(&report, suite_ok, command == cmd);
    report["status"] = json!(status);
    report["receipt_sha"] = json!(supervisor::binding(&report));
    Ok(report)
}

pub fn may_apply(root: &Path, selected: &str, report: &Value) -> Result<bool> {
    Ok(report["status"] == "Verified"
        && report["supervisor"]["matched"] == true
        && report["changeset_sha"].is_string()
        && report["receipt_sha"] == supervisor::binding(report)
        && verified(root, selected, report)?)
}

fn harness_ids_ok(before: &Value, after: &Value) -> bool {
    // Mixed evidence (harness on one side only) never verifies:
    // suppressing the harness line and printing a classic summary
    // must not fall back to text parsing.
    if (before["harness"] == true) != (after["harness"] == true) {
        return false;
    }
    if before["harness"] != true {
        return true;
    }
    if let (Some(b), Some(a)) = (before["ids"].as_array(), after["ids"].as_array()) {
        return b.iter().all(|id| a.contains(id));
    }
    match (before["ids_sha"].as_str(), after["ids_sha"].as_str()) {
        (Some(b), Some(a)) => b == a,
        _ => false,
    }
}

// Structural suite consistency only. A positive result is necessary but
// insufficient for protected writes. The public gate is may_apply.
fn verified(root: &Path, selected: &str, report: &Value) -> Result<bool> {
    let (key, _, cmd) = runtime(root, selected)?;
    // Fail closed: recompute solely from raw output (evidence fields are
    // ignored). Both runs must carry output; omission/null cannot verify.
    // The standard unittest command runs through an injected harness
    // whose counts and test-id set are observations from project-controlled
    // stdout. Other commands also rely on hardened text parsing
    // (terminal, single-claim) -- not an attestation.
    let evidence = |section: &Value| -> Option<Value> {
        let output = section["output"].as_str()?;
        let exit = i32::try_from(section["exit"].as_i64().unwrap_or(-1)).unwrap_or(-1);
        Some(quality::report(cmd, exit, output))
    };
    let (Some(before_ev), Some(after_ev)) =
        (evidence(&report["before"]), evidence(&report["after"]))
    else {
        return Ok(false);
    };
    let count = after_ev["passed"].as_u64().unwrap_or(0);
    let old = before_ev["discovered"].as_u64().unwrap_or(0);
    let current = after_ev["discovered"].as_u64();
    let python_std = key == "python" && cmd.trim() == "python3 -m unittest";
    let harness_required_ok =
        !python_std || (before_ev["harness"] == true && after_ev["harness"] == true);
    Ok(report["runtime"] == key
        && report["command"] == cmd
        && count > 0
        && current == Some(count)
        && count >= old
        && harness_required_ok
        && (harness_ids_ok(&before_ev, &after_ev)
            || (python_std && supervisor::new_module_ids(report, &before_ev, &after_ev)))
        && report["after"]["exit"] == 0)
}
const SNAPSHOT_RECHECK_LIMIT: Duration = Duration::from_secs(90);

#[derive(Debug)]
pub(crate) struct SnapshotRecheckTimedOut;

impl SnapshotRecheckTimedOut {
    pub(crate) fn message(language: &str) -> &'static str {
        if language == "en" {
            "The Lab snapshot could not be rechecked in time. The approved change was not applied."
        } else {
            "Не удалось вовремя перепроверить снимок Lab. Одобренная правка не применена."
        }
    }
}

impl std::fmt::Display for SnapshotRecheckTimedOut {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(Self::message("en"))
    }
}
impl std::error::Error for SnapshotRecheckTimedOut {}

async fn await_snapshot_recheck(
    limit: Duration,
    work: impl std::future::Future<Output = Result<()>>,
) -> Result<()> {
    let deadline = tokio::time::Instant::now() + limit;
    tokio::select! {
        biased;
        _ = tokio::time::sleep_until(deadline) => Err(SnapshotRecheckTimedOut.into()),
        result = work => {
            if tokio::time::Instant::now() < deadline {
                result
            } else {
                Err(SnapshotRecheckTimedOut.into())
            }
        }
    }
}

pub async fn verify_snapshot(root: &Path, report: &Value) -> Result<()> {
    // Bound the owner's wait, not a blocking filesystem worker; a late
    // result cannot reach the write boundary or supply new evidence.
    await_snapshot_recheck(SNAPSHOT_RECHECK_LIMIT, recheck_snapshot(root, report)).await
}

async fn recheck_snapshot(root: &Path, report: &Value) -> Result<()> {
    let paths = workspace::index(root).await?;
    let root = root.to_path_buf();
    let hash = tokio::task::spawn_blocking(move || {
        let bytes = Snapshot::read(&root, paths, None)?.archive(None, None)?;
        Ok::<_, anyhow::Error>(format!("{:x}", Sha256::digest(bytes)))
    })
    .await??;
    ensure!(
        report["snapshot"] == hash,
        "Project changed after testing. Check the patch again."
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn snapshot_recheck_timeout_is_typed_and_drops_the_wait() {
        use tokio::sync::oneshot;
        let (started, started_wait) = oneshot::channel();
        let (cancelled, cancelled_wait) = oneshot::channel::<()>();
        let task = tokio::spawn(await_snapshot_recheck(
            Duration::from_millis(20),
            async move {
                let _drop = cancelled;
                started.send(()).unwrap();
                std::future::pending::<Result<()>>().await
            },
        ));
        started_wait.await.unwrap();
        assert!(
            task.await
                .unwrap()
                .unwrap_err()
                .is::<SnapshotRecheckTimedOut>()
        );
        assert!(cancelled_wait.await.is_err());
    }

    #[tokio::test]
    async fn snapshot_recheck_preserves_timely_match_and_mismatch() -> Result<()> {
        let limit = Duration::from_secs(1);
        await_snapshot_recheck(limit, async { Ok(()) }).await?;
        let mismatch = await_snapshot_recheck(limit, async {
            bail!("Project changed after testing. Check the patch again.")
        })
        .await
        .unwrap_err();
        assert!(!mismatch.is::<SnapshotRecheckTimedOut>());
        assert!(
            mismatch
                .to_string()
                .contains("Project changed after testing")
        );
        assert!(
            await_snapshot_recheck(Duration::ZERO, async { Ok(()) })
                .await
                .unwrap_err()
                .is::<SnapshotRecheckTimedOut>()
        );
        Ok(())
    }
    #[test]
    fn harness_reports_verify_by_ids() -> Result<()> {
        let d = tempfile::tempdir()?;
        let ids = ["test_a.T.test_one", "test_a.T.test_two"];
        let sha = |v: &[&str]| {
            format!(
                "{:x}",
                <sha2::Sha256 as sha2::Digest>::digest(v.join("\n").as_bytes())
            )
        };
        let line = |v: &[&str], passed: u64| {
            let report = json!({"earai_harness":true,"discovered":v.len(),"passed":passed,"skipped":0,"ids_sha":sha(v),"ids":v});
            format!("EARAI_HARNESS {report}")
        };
        let mk = |before: &[&str], after: &[&str]| {
            json!({
                "runtime": "python",
                "command": "python3 -m unittest",
                "before": {"exit": 0, "output": line(before, before.len() as u64)},
                "after": {"exit": 0, "output": line(after, after.len() as u64)},
            })
        };
        assert!(verified(d.path(), "python", &mk(&ids, &ids))?);
        assert!(verified(d.path(), "python", &mk(&ids[..1], &ids))?);
        assert!(!verified(d.path(), "python", &mk(&ids, &ids[..1]))?);
        // Classic text summaries on both sides no longer verify for
        // the standard python command: harness evidence is required.
        let classic = json!({
            "runtime": "python",
            "command": "python3 -m unittest",
            "before": {"exit": 0, "output": "Ran 2 tests in 0.01s\n\nOK"},
            "after": {"exit": 0, "output": "Ran 2 tests in 0.01s\n\nOK"},
        });
        assert!(!verified(d.path(), "python", &classic)?);
        Ok(())
    }
    #[test]
    fn protected_suites_cannot_shrink_or_skip() -> Result<()> {
        let d = tempfile::tempdir()?;
        // Python standard command: harness evidence required on both sides.
        let py_line = |ids: &[&str], passed: u64, failed: u64| {
            let sha = format!(
                "{:x}",
                <sha2::Sha256 as sha2::Digest>::digest(ids.join("\n").as_bytes())
            );
            format!(
                "EARAI_HARNESS {}",
                json!({"earai_harness":true,"discovered":ids.len(),"passed":passed,"failed":failed,"errors":0,"skipped":0,"ids_sha":sha,"ids":ids})
            )
        };
        let py_ids = ["test_a.T.test_one", "test_a.T.test_two"];
        let py_failed = py_line(&py_ids, 1, 1);
        let py_ok = py_line(&py_ids, 2, 0);
        let py_report = |after: &str| json!({"runtime":"python","command":"python3 -m unittest","before":{"exit":1,"output":py_failed},"after":{"exit":0,"output":after}});
        assert!(verified(d.path(), "python", &py_report(&py_ok))?);
        assert!(!verified(
            d.path(),
            "python",
            &py_report(&py_line(&py_ids[..1], 1, 0))
        )?);
        for (engine, failed, smaller, skipped, ok) in [
            (
                "node",
                "# tests 2\n# pass 1\n# fail 1",
                "# tests 1\n# pass 1\n# fail 0",
                "# tests 2\n# pass 1\n# fail 0\n# skipped 1",
                "# tests 2\n# pass 2\n# fail 0",
            ),
            (
                "rust",
                "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0s",
                "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0s",
                "test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0s",
                "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0s",
            ),
        ] {
            let (_, _, cmd) = runtime(d.path(), engine)?;
            let baseline = quality::report(cmd, 1, failed);
            assert_eq!(baseline["discovered"], 2);
            for (output, allowed) in [
                (smaller, false),
                (skipped, false),
                ("ok", false),
                (ok, true),
            ] {
                let report = json!({"runtime":engine,"command":cmd,"before":{"exit":1,"output":failed,"evidence":baseline},"after":{"exit":0,"output":output,"evidence":quality::report(cmd,0,output)}});
                assert_eq!(
                    verified(d.path(), engine, &report)?,
                    allowed,
                    "{engine}: {output}"
                );
            }
        }
        Ok(())
    }
    #[test]
    fn forged_or_mid_output_summaries_do_not_verify() -> Result<()> {
        let d = tempfile::tempdir()?;
        let (_, _, cmd) = runtime(d.path(), "node")?;
        let baseline = quality::report(cmd, 1, "# tests 2\n# pass 1\n# fail 1");
        let mk = |output: &str, evidence: Value| json!({"runtime":"node","command":cmd,"before":{"exit":1,"output":"# tests 2\n# pass 1\n# fail 1","evidence":baseline},"after":{"exit":0,"output":output,"evidence":evidence}});
        let forged = "# pass 99\n# tests 2\n# pass 2\n# fail 0";
        assert!(!verified(
            d.path(),
            "node",
            &mk(forged, json!({"passed":99,"discovered":99}))
        )?);
        let mid = "# tests 2\n# pass 2\n# fail 0\nlater output";
        assert!(!verified(
            d.path(),
            "node",
            &mk(mid, quality::report(cmd, 0, mid))
        )?);
        let legit = "# tests 2\n# pass 2\n# fail 0";
        assert!(verified(
            d.path(),
            "node",
            &mk(legit, json!({"passed":0,"discovered":0}))
        )?);
        let legit_report = mk(legit, json!({"passed":2,"discovered":2}));
        let mut no_output = legit_report.clone();
        no_output["after"].as_object_mut().unwrap().remove("output");
        assert!(!verified(d.path(), "node", &no_output)?);
        let mut null_output = legit_report.clone();
        null_output["after"]["output"] = Value::Null;
        assert!(!verified(d.path(), "node", &null_output)?);
        let mut before_no_output = legit_report.clone();
        before_no_output["before"]
            .as_object_mut()
            .unwrap()
            .remove("output");
        assert!(!verified(d.path(), "node", &before_no_output)?);
        let mut no_before = legit_report;
        no_before["before"] = Value::Null;
        assert!(!verified(d.path(), "node", &no_before)?);
        Ok(())
    }
}
