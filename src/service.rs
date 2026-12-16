//! Profile-local rendezvous. The owner capability never goes into argv or a token file.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::{
    fs::{MetadataExt, PermissionsExt},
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
        "EARAI requires a private profile directory (0700)"
    );
    Ok(())
}

pub fn listen(app: App, url: String) -> Result<()> {
    private_home(&app.home)?;
    let path = app.home.join(SOCKET);
    // Only this process owns the exclusive profile lock.
    if path.try_exists()? {
        fs::remove_file(&path)?;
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

pub fn connect(op: u8) -> Result<(String, UnixStream)> {
    let home = profile_home();
    let mut child = None;
    for _ in 0..150 {
        if home.exists() && home.join(SOCKET).exists() {
            private_home(&home)?;
            if let Ok(mut socket) = UnixStream::connect(home.join(SOCKET)) {
                socket.set_read_timeout(Some(Duration::from_secs(3)))?;
                socket.write_all(&[op])?;
                let mut line = String::new();
                BufReader::new((&socket).take(256)).read_line(&mut line)?;
                let line = line.trim();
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
                socket.set_read_timeout(None)?;
                return Ok((line.into(), socket));
            }
        }
        ensure!(op != b'S', "No running EARAI service");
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
            && !home.join(SOCKET).exists()
        {
            break;
        }
    }
    anyhow::bail!(
        "Cannot start EARAI service. Check the profile lock, project path and EARAI_HOME."
    )
}
