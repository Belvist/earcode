//! Ephemeral Chromium workers, isolated by owner chat or paired device. No listening debug port.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{env, path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::{Mutex, mpsc, watch},
    time::timeout,
};

/// Drivers are lazy. Only inactive sessions may be evicted.
#[derive(Default)]
pub(crate) struct Sessions(std::collections::VecDeque<(String, std::sync::Arc<Browser>)>);
impl Sessions {
    pub fn get(&mut self, key: &str) -> Result<std::sync::Arc<Browser>> {
        ensure!(
            key.is_empty()
                || uuid::Uuid::parse_str(key.strip_prefix("draft:").unwrap_or(key)).is_ok(),
            "Invalid browser session"
        );
        let driver = if let Some(i) = self.0.iter().position(|(k, _)| k == key) {
            self.0.remove(i).unwrap().1
        } else {
            if self.0.len() >= 4 {
                let i = self
                    .0
                    .iter()
                    .position(|(_, b)| std::sync::Arc::strong_count(b) == 1)
                    .context("All browser sessions are busy")?;
                self.0.remove(i);
            }
            std::sync::Arc::default()
        };
        self.0.push_back((key.into(), driver.clone()));
        Ok(driver)
    }
    pub fn bind(&mut self, id: &str, driver: &std::sync::Arc<Browser>) -> Result<()> {
        if let Some((key, _)) = self
            .0
            .iter_mut()
            .find(|(_, b)| std::sync::Arc::ptr_eq(b, driver))
        {
            ensure!(
                key.is_empty() || key.starts_with("draft:") || key == id,
                "This browser belongs to another task"
            );
            *key = id.into();
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct Browser {
    worker: Mutex<Option<Worker>>,
    remote: bool,
}
#[derive(Debug)]
struct Worker {
    process: Child,
    replies: mpsc::Receiver<String>,
    frames: watch::Receiver<axum::body::Bytes>,
}

impl Drop for Browser {
    fn drop(&mut self) {
        // A revoked device loses its last owner here. Give Chromium time to
        // close the temporary profile before kill_on_drop becomes necessary.
        if let Some(mut worker) = self.worker.get_mut().take() {
            worker.process.stdin.take();
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn(async move {
                    let _ = timeout(Duration::from_secs(2), worker.process.wait()).await;
                });
            }
        }
    }
}

// Largest legitimate worker line is a JSON reply carrying a base64 frame:
// the 12 MiB binary frame cap (see the '@' path below and MAX_BYTES in
// browser.cjs) encodes to 16 MiB of base64 chars, plus JSON wrapper. Cap
// lines just above that so memory stays bounded without breaking frames.
const MAX_WORKER_LINE: usize = 17 * 1024 * 1024;

/// Read one newline-terminated line, failing instead of growing past limit.
/// Protocol lines from the worker are small; a hostile or wedged worker
/// must not be able to exhaust memory with one endless line.
async fn read_bounded_line<R>(reader: &mut R, limit: usize) -> std::io::Result<Option<Vec<u8>>>
where
    R: AsyncBufReadExt + Unpin,
{
    let mut line = Vec::new();
    loop {
        let chunk = reader.fill_buf().await?;
        if chunk.is_empty() {
            return Ok((!line.is_empty()).then_some(line));
        }
        let (take, terminated) = match chunk.iter().position(|&b| b == b'\n') {
            Some(pos) => (pos + 1, true),
            None => (chunk.len(), false),
        };
        if line.len() + take > limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "worker line too long",
            ));
        }
        line.extend_from_slice(&chunk[..take]);
        reader.consume(take);
        if terminated {
            return Ok(Some(line));
        }
    }
}

fn library() -> Result<PathBuf> {
    let exe = env::current_exe()?;
    let path = if let Some(bundle) = exe
        .ancestors()
        .find(|a| a.extension().is_some_and(|x| x == "app"))
    {
        bundle.join("Contents/Resources/playwright-core")
    } else if option_env!("EARAI_PORTABLE").is_some() {
        exe.parent()
            .context("EarCode installation directory")?
            .join("node_modules/playwright-core")
    } else {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("node_modules/playwright-core")
    };
    ensure!(
        path.join("index.js").is_file(),
        "Нет Playwright. Для сборки из исходников выполните npm ci."
    );
    Ok(path)
}
impl Worker {
    fn launch(owner: &str, remote: bool) -> Result<Self> {
        let module = library()?;
        let contents = module
            .parent()
            .and_then(|p| p.parent())
            .context("Invalid runtime location")?;
        let bundled = contents.file_name().is_some_and(|name| name == "Contents")
            && contents
                .parent()
                .is_some_and(|parent| parent.extension().is_some_and(|ext| ext == "app"));
        let packaged = contents.join("Helpers/node");
        let shell = contents.join("Resources/runtime/Chromium/chrome-headless-shell");
        let node = if bundled {
            ensure!(
                packaged.is_file() && shell.is_file(),
                "Incomplete EarCode browser runtime"
            );
            packaged
        } else {
            [
                "/opt/homebrew/bin/node",
                "/usr/local/bin/node",
                "/usr/bin/node",
            ]
            .into_iter()
            .find(|n| std::path::Path::new(n).is_file())
            .unwrap_or("node")
            .into()
        };
        let mut cmd = Command::new(node);
        // Do not inherit API keys, Node startup hooks or a project working directory.
        cmd.env_clear().current_dir(&module);
        for key in [
            "PATH",
            "HOME",
            "TMPDIR",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "SystemRoot",
            "LOCALAPPDATA",
            "PROGRAMFILES",
            "PROGRAMFILES(X86)",
            "LANG",
            "XDG_RUNTIME_DIR",
            "DISPLAY",
            "WAYLAND_DISPLAY",
        ] {
            if let Some(v) = env::var_os(key) {
                cmd.env(key, v);
            }
        }
        let mut process = cmd
            .args(["-e", include_str!("browser.cjs")])
            .arg(&module)
            .arg(owner)
            .arg(if remote { "remote" } else { "owner" })
            .arg(if bundled { shell } else { PathBuf::new() })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("Браузеру нужен Node.js 20 или новее.")?;
        // Replies stay ordered. Frames can be replaced without waiting for a
        // slow client, a wheel event, page navigation or a model inspection.
        let mut lines = BufReader::with_capacity(131072, process.stdout.take().unwrap());
        let (answers, replies) = mpsc::channel(1);
        let (push, frames) = watch::channel(axum::body::Bytes::new());
        tokio::spawn(async move {
            loop {
                // Bounded: overflow breaks the loop, closing the reply
                // channel; the worker is then dropped like any other
                // protocol failure instead of growing memory without limit.
                let Ok(Some(bytes)) = read_bounded_line(&mut lines, MAX_WORKER_LINE).await else {
                    break;
                };
                let count = bytes.len();
                let Ok(line) = String::from_utf8(bytes) else {
                    break;
                };
                if line.starts_with('@') {
                    let Some(length) = line
                        .trim_end()
                        .rsplit(',')
                        .next()
                        .and_then(|n| n.parse::<usize>().ok())
                    else {
                        break;
                    };
                    if !(1..=12 * 1024 * 1024).contains(&length) || count > 96 {
                        break;
                    }
                    let mut packet = line.into_bytes();
                    packet.resize(count + length, 0);
                    if lines.read_exact(&mut packet[count..]).await.is_err() {
                        break;
                    }
                    if push.receiver_count() > 1 {
                        push.send_replace(packet.into());
                    }
                } else if answers.send(line).await.is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            process,
            replies,
            frames,
        })
    }
    async fn exchange(&mut self, request: &Value) -> Result<Value> {
        let mut line = serde_json::to_vec(request)?;
        ensure!(line.len() < 96_000, "Слишком большой ввод");
        line.push(b'\n');
        self.process
            .stdin
            .as_mut()
            .unwrap()
            .write_all(&line)
            .await?;
        let reply = self
            .replies
            .recv()
            .await
            .context("Браузер закрылся. Откройте страницу ещё раз.")?;
        Ok(serde_json::from_str(&reply)?)
    }
}
impl Browser {
    pub fn for_device() -> Self {
        Self {
            remote: true,
            worker: Mutex::default(),
        }
    }
    pub async fn reset(&self) {
        let _ = self.reset_after(|| Ok(())).await;
    }
    pub async fn reset_after<T>(&self, transition: impl FnOnce() -> Result<T>) -> Result<T> {
        let mut guard = self.worker.lock().await;
        // Failed project persistence leaves the current browser intact.
        let result = transition()?;
        // Do not start a new project worker while the old one is closing.
        // The transition callback holds no synchronous locks at this await.
        if let Some(mut worker) = guard.take() {
            worker.process.stdin.take();
            if timeout(Duration::from_secs(2), worker.process.wait())
                .await
                .is_err()
            {
                let _ = timeout(Duration::from_secs(1), worker.process.kill()).await;
            }
        }
        drop(guard);
        Ok(result)
    }
    pub async fn request(&self, host: &str, kind: &str, args: &Value) -> Result<Value> {
        self.request_if(host, kind, args, || Ok(())).await
    }
    async fn request_if(
        &self,
        host: &str,
        kind: &str,
        args: &Value,
        valid: impl FnOnce() -> Result<()>,
    ) -> Result<Value> {
        let mut guard = self.worker.lock().await;
        valid()?;
        // Taking the worker makes cancellation safe. An interrupted read can
        // never become the following request's reply.
        // Allow for the initial Linux Chrome launch plus the first navigation.
        // Do not lengthen the deadline for interaction with an existing worker.
        let deadline = if cfg!(target_os = "linux") && guard.is_none() {
            34
        } else {
            24
        };
        let mut worker = match guard.take() {
            Some(w) => w,
            None if kind == "execute" => {
                bail!("Сеанс браузера изменился. Запросите действие ещё раз.")
            }
            None if kind == "human" && args["action"] == "frame" => return Ok(json!({"tabs":[]})),
            None => Worker::launch(host, self.remote)?,
        };
        let cmd = json!({"kind":kind,"args":args});
        let mut reply = timeout(Duration::from_secs(deadline), worker.exchange(&cmd))
            .await
            .context("Браузер не ответил. Откройте страницу заново.")??;
        *guard = Some(worker);
        if let Some(error) = reply["error"].as_str() {
            bail!("{error}");
        }
        Ok(reply["value"].take())
    }
    pub async fn subscribe(&self) -> Result<watch::Receiver<axum::body::Bytes>> {
        let guard = self.worker.lock().await;
        let worker = guard.as_ref().context("Browser not running")?;
        Ok(worker.frames.clone())
    }
    pub async fn human(
        &self,
        host: &str,
        args: &Value,
        valid: impl FnOnce() -> Result<()>,
    ) -> Result<Value> {
        if args["action"] == "reset" {
            self.reset_after(valid).await?;
            return Ok(json!({"tabs":[]}));
        }
        self.request_if(host, "human", args, valid).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bounded_line_reads_and_caps() {
        // Guard the cap against shrinking below the largest legitimate
        // frame reply (12 MiB binary -> 16 MiB base64 chars, plus wrapper).
        const { assert!(MAX_WORKER_LINE >= 16 * 1024 * 1024 + 1024) }
        let mut reader = BufReader::new(&b"ok\n"[..]);
        assert_eq!(
            read_bounded_line(&mut reader, 8).await.unwrap().unwrap(),
            b"ok\n".to_vec()
        );
        let mut reader = BufReader::new(&b"123456789"[..]);
        assert!(read_bounded_line(&mut reader, 8).await.is_err());
        let mut reader = BufReader::new(&b""[..]);
        assert_eq!(read_bounded_line(&mut reader, 8).await.unwrap(), None);
        let mut reader = BufReader::new(&b"tail"[..]);
        assert_eq!(
            read_bounded_line(&mut reader, 8).await.unwrap().unwrap(),
            b"tail".to_vec()
        );
    }
}
