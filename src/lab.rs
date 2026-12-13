//! Project snapshots cross the container boundary over stdin only. Never mount the workspace.
pub mod deps;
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
            Ok(id) => deps::describe(root, key, id).await,
            Err(_) => Value::Null,
        };
        images.push(json!({"deps":deps,"key":key,"image":name,"command":cmd,"available":id.is_ok(),"reason":id.err().map(|e|e.to_string())}));
    }
    json!({"auto":detect(root),"images":images})
}

struct Snapshot {
    files: Vec<(String, Vec<u8>, u32)>,
}
impl Snapshot {
    fn read(root: &Path, paths: Vec<String>, change: Option<&Change>) -> Result<Self> {
        ensure!(
            paths.len() < 5000,
            "Too many project files for an isolated snapshot"
        );
        let mut files = vec![];
        let mut bytes = 0;
        for p in paths {
            let f = workspace::open_file(root, &p)?;
            let meta = f.metadata()?;
            ensure!(
                meta.is_file() && meta.len() <= 8 * 1024 * 1024,
                "File exceeds the lab limit of 8 MiB · {p}"
            );
            let mut data = Vec::new();
            f.take(8 * 1024 * 1024 + 1).read_to_end(&mut data)?;
            bytes += data.len();
            ensure!(
                bytes <= 48 * 1024 * 1024 && data.len() <= 8 * 1024 * 1024,
                "Snapshot exceeds the lab limit"
            );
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
        Ok(Self { files })
    }
    fn archive(&self, change: Option<&Change>) -> Result<Vec<u8>> {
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
    ensure!(
        !command.trim().is_empty() && command.len() <= 4096 && !command.contains('\0'),
        "Invalid lab command"
    );
    let (runtime, image, _) = runtime(root, name)?;
    let base = image_id(image).await?;
    let prepared = match deps::plan(root, runtime, &base) {
        Ok(Some(plan)) => image_id(&plan.tag).await.ok(),
        _ => None,
    };
    let id = prepared.as_ref().unwrap_or(&base);
    let paths = workspace::index(root).await?;
    let root = root.to_path_buf();
    let (baseline, candidate, count) = tokio::task::spawn_blocking(move || {
        let snap = Snapshot::read(&root, paths, change.as_ref())?;
        let before = if change.is_some() {
            Some(snap.archive(None)?)
        } else {
            None
        };
        Ok::<_, anyhow::Error>((before, snap.archive(change.as_ref())?, snap.files.len()))
    })
    .await??;
    let hash = baseline
        .as_ref()
        .map(|b| format!("{:x}", Sha256::digest(b)));
    let before = if let Some(data) = baseline {
        Some(execute(id, command, data, runtime == "rust").await?)
    } else {
        None
    };
    let after = execute(id, command, candidate, runtime == "rust").await?;
    Ok(
        json!({"runtime":runtime,"image":image,"prepared":prepared.is_some(),"image_id":id,"snapshot":hash,"files":count,"command":command,"before":before,"after":after}),
    )
}

pub fn verified(root: &Path, selected: &str, report: &Value) -> Result<bool> {
    let (key, _, cmd) = runtime(root, selected)?;
    // Fail closed: recompute solely from raw output (evidence fields are
    // ignored). Both runs must carry output; omission/null cannot verify.
    // Parsing still trusts project stdout, hardened in quality::report
    // (terminal, single-claim) -- not an attestation.
    let evidence = |section: &Value, field: &str| -> Option<u64> {
        let output = section["output"].as_str()?;
        let exit = i32::try_from(section["exit"].as_i64().unwrap_or(-1)).unwrap_or(-1);
        quality::report(cmd, exit, output)[field].as_u64()
    };
    let Some(count) = evidence(&report["after"], "passed") else {
        return Ok(false);
    };
    let Some(old) = evidence(&report["before"], "discovered") else {
        return Ok(false);
    };
    let current = evidence(&report["after"], "discovered");
    Ok(report["runtime"] == key
        && report["command"] == cmd
        && count > 0
        && current == Some(count)
        && count >= old
        && report["after"]["exit"] == 0)
}
pub async fn verify_snapshot(root: &Path, report: &Value) -> Result<()> {
    let paths = workspace::index(root).await?;
    let root = root.to_path_buf();
    let hash = tokio::task::spawn_blocking(move || {
        let bytes = Snapshot::read(&root, paths, None)?.archive(None)?;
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
    #[test]
    fn protected_suites_cannot_shrink_or_skip() -> Result<()> {
        let d = tempfile::tempdir()?;
        for (engine, failed, smaller, skipped, ok) in [
            (
                "python",
                "Ran 2 tests in 0.01s\n\nFAILED (failures=1)",
                "Ran 1 test in 0.01s\n\nOK",
                "Ran 2 tests in 0.01s\n\nOK (skipped=1)",
                "Ran 2 tests in 0.01s\n\nOK",
            ),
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
