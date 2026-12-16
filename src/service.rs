//! Profile-local rendezvous. The owner capability never goes into argv or a token file.
use super::*;
use std::io::{Read, Write};
use std::os::unix::{
    ffi::OsStrExt,
    fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
    net::UnixStream,
    process::CommandExt,
};
use std::process::{Command, Stdio};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SOCKET: &str = ".engine.sock";

fn private_home(home: &std::path::Path) -> Result<()> {
    let meta = fs::metadata(home)?;
    ensure!(
        meta.uid() == rustix::process::geteuid().as_raw() && meta.mode() & 0o077 == 0,
        "EarCode requires a private profile directory (0700)"
    );
    Ok(())
}

fn socket_path(home: &std::path::Path, create: bool) -> Result<PathBuf> {
    let direct = home.join(SOCKET);
    // Unix includes a trailing NUL in sun_path. macOS is shorter than Linux.
    #[cfg(target_os = "macos")]
    const PATH_BYTES: usize = 103;
    #[cfg(not(target_os = "macos"))]
    const PATH_BYTES: usize = 107;
    if direct.as_os_str().as_bytes().len() <= PATH_BYTES {
        return Ok(direct);
    }

    use sha2::{Digest, Sha256};
    // /tmp is short and stable for both GUI and CLI, unlike TMPDIR which
    // can differ between LaunchServices, shells, and test subprocesses.
    let uid = rustix::process::geteuid().as_raw();
    let dir = PathBuf::from(format!("/tmp/earai-sockets-{uid}"));
    if create {
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    match fs::symlink_metadata(&dir) {
        Ok(meta) => ensure!(
            meta.is_dir() && meta.uid() == uid && meta.mode() & 0o077 == 0,
            "EarCode requires a private rendezvous directory (0700)"
        ),
        Err(error) if !create && error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let key = Sha256::digest(home.as_os_str().as_bytes());
    Ok(dir.join(format!("{key:x}.sock")))
}

pub fn listen(app: App, url: String) -> Result<()> {
    private_home(&app.home)?;
    let path = socket_path(&app.home, true)?;
    // Only this process owns the exclusive profile lock.
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            ensure!(
                meta.file_type().is_socket() && meta.uid() == rustix::process::geteuid().as_raw(),
                "Invalid local engine socket"
            );
            fs::remove_file(&path)?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let listener = tokio::net::UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    tokio::spawn(async move {
        let mut clients = 0usize;
        let mut persistent = false;
        let (closed, mut disconnect) = tokio::sync::mpsc::unbounded_channel();
        let mut since = std::time::Instant::now();
        loop {
            let accepted = tokio::select! {
                result = listener.accept() => result,
                Some(()) = disconnect.recv() => {
                    clients -= 1;
                    if clients == 0 && !persistent {
                        devices::shutdown(&app);
                        app.bridge.lock().unwrap().take();
                        since = std::time::Instant::now();
                    }
                    continue;
                },
                _ = tokio::time::sleep(Duration::from_secs(1)) => {
                    if clients == 0 && !persistent && since.elapsed().as_secs() >= 15
                        && let Ok(_guard) = app.idle() {
                        let _ = fs::remove_file(&path);
                        std::process::exit(0)
                    }
                    continue;
                }
            };
            let Ok((mut socket, _)) = accepted else { break };
            if !socket
                .peer_cred()
                .is_ok_and(|c| c.uid() == rustix::process::geteuid().as_raw())
            {
                continue;
            }
            let Ok(Ok(op)) = tokio::time::timeout(Duration::from_secs(1), socket.read_u8()).await
            else {
                continue;
            };
            if op == b'S' {
                if clients == 0
                    && let Ok(_guard) = app.idle()
                {
                    let _ = fs::remove_file(&path);
                    let _ = socket.write_all(b"stopped\n").await;
                    std::process::exit(0)
                }
                let _ = socket.write_all(b"busy\n").await;
                continue;
            }
            if !matches!(op, b'W' | b'B')
                || socket
                    .write_all(format!("{url}\n").as_bytes())
                    .await
                    .is_err()
            {
                continue;
            }
            if op == b'B' {
                persistent = true;
                continue;
            }
            clients += 1;
            let closed = closed.clone();
            tokio::spawn(async move {
                let _ = socket.read_u8().await;
                let _ = closed.send(());
            });
        }
    });
    Ok(())
}

fn handshake(socket: &mut UnixStream, op: u8, max_wait: Duration) -> Result<String> {
    socket
        .write_all(&[op])
        .context("Could not send engine rendezvous request")?;
    // macOS Unix sockets can refuse a return to a zero SO_RCVTIMEO.
    // Bound the handshake without leaving a timer on the native window's
    // long-lived service link, which watches for EOF in blocking mode.
    socket.set_nonblocking(true)?;
    let timeout = std::time::Instant::now() + max_wait;
    let mut buf = [0u8; 256];
    let mut len = 0;
    loop {
        ensure!(
            std::time::Instant::now() < timeout,
            "Engine rendezvous timed out"
        );
        match socket.read(&mut buf[len..]) {
            Ok(0) => anyhow::bail!("Engine rendezvous closed before responding"),
            Ok(n) => {
                len += n;
                if let Some(newline) = buf[..len].iter().position(|&b| b == b'\n') {
                    socket.set_nonblocking(false)?;
                    return Ok(std::str::from_utf8(&buf[..newline])?.trim().to_owned());
                }
                ensure!(len < buf.len(), "Invalid local session");
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error).context("Could not read engine rendezvous response"),
        }
    }
}

pub fn connect(op: u8) -> Result<(String, UnixStream)> {
    let home = profile_home();
    let mut child = None;
    for _ in 0..150 {
        let path = match home.canonicalize() {
            Ok(canonical) => Some(socket_path(&canonical, false)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        if let Some(path) = path.as_ref()
            && let Some(meta) = match fs::symlink_metadata(path) {
                Ok(meta) => Some(meta),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
            }
        {
            private_home(&home)?;
            ensure!(
                meta.file_type().is_socket() && meta.uid() == rustix::process::geteuid().as_raw(),
                "Invalid local engine socket"
            );
            // A binder can be between bind() and chmod(); never connect
            // before its permissions are private.
            if meta.mode() & 0o077 == 0
                && let Ok(mut socket) = UnixStream::connect(path)
            {
                let line = handshake(&mut socket, op, Duration::from_secs(3))?;
                if op == b'S' {
                    ensure!(
                        line == "stopped",
                        "Service busy. Close windows and finish or stop active work first."
                    );
                } else {
                    let (host, key) = line
                        .strip_prefix("http://127.0.0.1:")
                        .and_then(|s| s.split_once("/#"))
                        .context("Invalid local session")?;
                    host.parse::<u16>()?;
                    Uuid::parse_str(key)?;
                }
                return Ok((line, socket));
            }
        }
        ensure!(op != b'S', "No running EarCode service");
        if child.is_none() {
            let mut cmd = Command::new(env::current_exe()?);
            cmd.arg("--worker")
                .args(
                    env::args_os()
                        .skip(1)
                        .filter(|a| a != "--background" && a != "--lab"),
                )
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            // Only async-signal-safe calls are allowed between fork and exec.
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setsid() < 0 {
                        Err(std::io::Error::last_os_error())
                    } else {
                        Ok(())
                    }
                });
            }
            child = Some(cmd.spawn()?);
        }
        std::thread::sleep(Duration::from_millis(80));
        if let Some(child) = child.as_mut()
            && child.try_wait()?.is_some()
            && !path.is_some_and(|path| path.exists())
        {
            break;
        }
    }
    anyhow::bail!(
        "Cannot start EarCode service. Check the profile lock, project path and EARAI_HOME."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragmented_rendezvous_restores_blocking_owner_link() -> Result<()> {
        let (mut client, mut worker) = UnixStream::pair()?;
        let mock = std::thread::spawn(move || -> Result<()> {
            let mut op = [0];
            worker.read_exact(&mut op)?;
            assert_eq!(op, [b'W']);
            worker.write_all(b"one ")?;
            worker.write_all(b"line\n")?;
            Ok(())
        });
        assert_eq!(
            handshake(&mut client, b'W', Duration::from_secs(1))?,
            "one line"
        );
        assert!(!rustix::fs::fcntl_getfl(&client)?.contains(rustix::fs::OFlags::NONBLOCK));
        mock.join().unwrap()?;
        assert_eq!(client.read(&mut [0])?, 0);
        Ok(())
    }

    #[test]
    fn partial_or_oversized_rendezvous_never_hangs() -> Result<()> {
        let (mut client, mut worker) = UnixStream::pair()?;
        worker.write_all(b"partial")?;
        assert!(
            handshake(&mut client, b'W', Duration::from_millis(35))
                .unwrap_err()
                .to_string()
                .contains("timed out")
        );
        let (mut client, mut worker) = UnixStream::pair()?;
        worker.write_all(&[b'a'; 256])?;
        assert!(
            handshake(&mut client, b'W', Duration::from_secs(1))
                .unwrap_err()
                .to_string()
                .contains("Invalid local session")
        );
        Ok(())
    }
}
