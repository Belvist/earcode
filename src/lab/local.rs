//! Offline macOS Lab. No shell is started outside the sandbox. Never retry
//! with a less restrictive profile if a toolchain or an OS rule is missing.
use super::*;
use std::fs;

const PROFILE: &str = include_str!("mac.sb");
const CLT: &str = "/Library/Developer/CommandLineTools";

struct Tool {
    binary: PathBuf,
    libraries: PathBuf,
}
impl Tool {
    fn find(key: &str) -> Result<Self> {
        ensure!(
            Path::new("/usr/bin/sandbox-exec").is_file(),
            "macOS isolation unavailable"
        );
        let developer = PathBuf::from(CLT);
        let (binary, libraries) = match key {
            "python" => {
                let framework = PathBuf::from("/Library/Frameworks/Python.framework");
                if developer.join("usr/bin/python3").is_file() {
                    (developer.join("usr/bin/python3"), developer)
                } else {
                    (framework.join("Versions/Current/bin/python3"), framework)
                }
            }
            "node" => {
                let exe = std::env::current_exe()?;
                let bundled = exe
                    .parent()
                    .and_then(Path::parent)
                    .filter(|p| p.ends_with("Contents"))
                    .map(|p| p.join("Helpers/node"));
                if let Some(node) = bundled {
                    // Only the helper itself is readable, never its parent app directory.
                    (node, PathBuf::from("/usr/lib"))
                } else {
                    let node = PathBuf::from("/opt/homebrew/bin/node");
                    if node.is_file() {
                        (node, PathBuf::from("/opt/homebrew/Cellar"))
                    } else {
                        (
                            PathBuf::from("/usr/local/bin/node"),
                            PathBuf::from("/usr/lib"),
                        )
                    }
                }
            }
            "rust" => {
                let home = std::env::var_os("HOME").context("No local Rust toolchain")?;
                let path = PathBuf::from(home)
                    .join(".rustup/toolchains")
                    .join(format!("stable-{}-apple-darwin", std::env::consts::ARCH));
                ensure!(
                    developer.join("usr/bin/clang").is_file(),
                    "Install Xcode Command Line Tools for Rust"
                );
                (path.join("bin/cargo"), path)
            }
            _ => bail!("Unknown local runtime"),
        };
        ensure!(binary.is_file(), "Local {key} runtime not found");
        let libraries = libraries.canonicalize()?;
        ensure!(
            libraries.parent().is_some() && libraries.components().count() >= 3,
            "Invalid toolchain directory"
        );
        Ok(Self { binary, libraries })
    }
    fn id(&self, key: &str) -> Result<String> {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(&self.binary)?;
        let identity = format!(
            "{}:{}:{}:{}:{}",
            self.binary.display(),
            meta.ino(),
            meta.size(),
            meta.mtime(),
            meta.mtime_nsec()
        );
        let hash = Sha256::new()
            .chain_update(PROFILE)
            .chain_update(identity)
            .finalize();
        Ok(format!("macos:{key}:{hash:x}"))
    }
}
pub(super) fn identity(key: &str) -> Result<String> {
    Tool::find(key)?.id(key)
}

// Terminate subprocesses before deleting the private directory, including
// when Lab Stop, task cancellation or a timeout drops the awaiting future.
struct Group(i32);
impl Drop for Group {
    fn drop(&mut self) {
        unsafe {
            libc::kill(-self.0, libc::SIGKILL);
        }
    }
}

fn unpack(archive: Vec<u8>) -> Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new()
        .prefix("earcode-lab-")
        .tempdir_in("/private/tmp")?;
    let mut tar = tar::Archive::new(archive.as_slice());
    for file in tar.entries()? {
        let mut file = file?;
        ensure!(
            file.header().entry_type().is_file() && file.unpack_in(dir.path())?,
            "Invalid snapshot file"
        );
    }
    Ok(dir)
}
pub(super) async fn execute(id: &str, command: &str, archive: Vec<u8>) -> Result<Value> {
    use tokio::io::AsyncReadExt;
    let start = Instant::now();
    let key = id.split(':').nth(1).context("Missing local runtime")?;
    let tool = Tool::find(key)?;
    ensure!(tool.id(key)? == id, "Local runtime changed. Run again.");
    let dir = tokio::task::spawn_blocking(move || unpack(archive)).await??;
    let work = dir.path().canonicalize()?;
    let tools = tool.binary.parent().context("Missing tools")?;
    let path = std::env::join_paths([
        tools,
        Path::new("/Library/Developer/CommandLineTools/usr/bin"),
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])?;
    let script = if key == "node" && command.trim() == "node --test" {
        "node --test --test-reporter=tap"
    } else {
        command
    };
    let mut cmd = Command::new("/usr/bin/sandbox-exec");
    cmd.env_clear()
        .current_dir(&work)
        .env("HOME", &work)
        .env("TMPDIR", &work)
        .env("PATH", path)
        .env("LANG", "en_US.UTF-8")
        .env("CI", "1")
        .env("NO_COLOR", "1")
        .env("PYTHONNOUSERSITE", "1")
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("CARGO_HOME", work.join(".lab-cargo"))
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_BUILD_JOBS", "2")
        .env("CARGO_PROFILE_TEST_DEBUG", "0")
        .env("CARGO_PROFILE_TEST_STRIP", "none")
        .env("CARGO_INCREMENTAL", "0")
        .env("OPENSSL_CONF", "/dev/null")
        .env("npm_config_offline", "true")
        .env("SDKROOT", format!("{CLT}/SDKs/MacOSX.sdk"))
        .arg("-D")
        .arg(format!("WORK={}", work.display()))
        .arg("-D")
        .arg(format!("TOOLS={}", tool.libraries.display()))
        .arg("-D")
        .arg(format!("BINARY={}", tool.binary.display()))
        .args([
            "-p",
            PROFILE,
            "/bin/sh",
            "-c",
            &format!("exec 2>&1\n{script}"),
            "earcode-lab",
        ])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // RLIMIT_NPROC is per real uid. Count existing processes before spawning,
    // leaving a bounded margin for the compiler without changing host limits.
    const PROC_UID_ONLY: u32 = 4;
    let mut processes = vec![0i32; 8192];
    let capacity = std::mem::size_of_val(processes.as_slice()) as i32;
    let bytes = unsafe {
        libc::proc_listpids(
            PROC_UID_ONLY,
            libc::getuid(),
            processes.as_mut_ptr().cast(),
            capacity,
        )
    };
    ensure!(
        bytes > 0 && bytes < capacity,
        "Cannot determine local process limit"
    );
    let mut existing = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    ensure!(
        unsafe { libc::getrlimit(libc::RLIMIT_NPROC, &mut existing) } == 0,
        "No process limit"
    );
    let process_limit = existing.rlim_cur.min((bytes as u64 / 4) + 64);
    // Only async-signal-safe syscalls between fork and exec. Hard limits
    // are inherited by project code and cannot be raised by an unprivileged child.
    unsafe {
        cmd.pre_exec(move || {
            for (resource, limit) in [
                (libc::RLIMIT_NPROC, process_limit),
                (libc::RLIMIT_CPU, 110),
                (libc::RLIMIT_FSIZE, 128 * 1024 * 1024),
                (libc::RLIMIT_CORE, 0),
                (libc::RLIMIT_NOFILE, 256),
            ] {
                let value = libc::rlimit {
                    rlim_cur: limit,
                    rlim_max: limit,
                };
                if libc::setrlimit(resource, &value) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().context("Cannot start macOS isolation")?;
    let group = Group(child.id().context("Missing sandbox process")? as i32);
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    let (status, stdout, stderr) = timeout(Duration::from_secs(120), async {
        tokio::join!(
            child.wait(),
            workspace::collect(out),
            workspace::collect(err.take(4096))
        )
    })
    .await
    .context("Lab timed out after 120 seconds")?;
    drop(group);
    let output = stdout?;
    let diagnostic = stderr?;
    let code = status?.code().unwrap_or(-1);
    ensure!(
        diagnostic.trim().is_empty(),
        "macOS Lab startup failed: {}",
        workspace::clip(&diagnostic, 500)
    );
    Ok(
        json!({"exit":code,"output":output,"ms":start.elapsed().as_millis(),"evidence":quality::report(command,code,&output)}),
    )
}
