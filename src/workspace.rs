//! Bounded project access, reviewable changes and local command execution.
#[cfg(unix)]
mod unix;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

const MAX_FILE: usize = 512 * 1024;
pub fn clip(s: &str, n: usize) -> &str {
    &s[..s.floor_char_boundary(n.min(s.len()))]
}

fn allowed(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    !name.chars().any(char::is_control)
        && (!n.starts_with('.')
            || matches!(
                n.as_str(),
                ".gitignore" | ".editorconfig" | ".env.example" | ".prettierrc"
            ))
        && !matches!(
            n.as_str(),
            "node_modules"
                | "target"
                | "dist"
                | "__pycache__"
                | "vendor"
                | "id_rsa"
                | "id_ed25519"
                | "credentials.json"
                | "api_keys.txt"
                | "session_keys.txt"
                | "secrets.json"
                | "secrets.yaml"
                | "secrets.yml"
                | "credentials"
                | "service-account.json"
        )
        && ![
            ".pem",
            ".key",
            ".p12",
            ".pfx",
            ".app",
            ".gguf",
            ".env",
            ".keystore",
            ".jks",
            ".sqlite",
            ".sqlite3",
        ]
        .iter()
        .any(|s| n.ends_with(s))
}

/// Keep filesystem permission prompts and slow mounts off the HTTP runtime.
pub async fn index(root: &Path) -> Result<Vec<String>> {
    static SCANS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
    let slot = SCANS
        .try_acquire()
        .context("Дождитесь окончания чтения папки")?;
    let root = root.to_path_buf();
    let scan = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        fs::read_dir(&root).context("Не удалось открыть папку. Выберите её заново.")?;
        Ok(files(&root))
    });
    tokio::time::timeout(Duration::from_secs(20), scan)
        .await
        .context("Нет ответа от папки. Проверьте доступ или выберите другой проект.")??
}

pub fn profile_dir(path: &Path) -> bool {
    path.join(".session.lock").is_file() && path.join("preferences.json").is_file()
}
fn ordinary_file(md: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if md.nlink() != 1 {
            return false;
        }
    }
    md.is_file()
}

fn files(root: &Path) -> Vec<String> {
    let mut result: Vec<_> = ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .parents(false)
        .git_global(false)
        .max_depth(Some(32))
        .filter_entry(|e| {
            (e.depth() == 0 || e.file_name().to_str().is_some_and(allowed))
                && (!e.file_type().is_some_and(|t| t.is_dir()) || !profile_dir(e.path()))
        })
        .build()
        .flatten()
        .filter(|e| {
            e.file_type().is_some_and(|f| f.is_file())
                && e.metadata().is_ok_and(|md| ordinary_file(&md))
        })
        .filter_map(|e| {
            Some(
                e.path()
                    .strip_prefix(root)
                    .ok()?
                    .to_str()?
                    .replace(std::path::MAIN_SEPARATOR, "/"),
            )
        })
        .take(5000)
        .collect();
    result.sort();
    result
}

pub(crate) fn resolve(root: &Path, relative: &str) -> Result<PathBuf> {
    ensure!(
        !relative.is_empty()
            && relative.len() <= 2048
            && !relative.ends_with('/')
            && (!cfg!(windows) || !relative.contains([':', '\\'])),
        "Неверный путь"
    );
    ensure!(root.canonicalize()? == root, "Изменился путь проекта");
    let mut target = root.to_owned();
    for part in Path::new(relative).components() {
        let Component::Normal(name) = part else {
            bail!("Только относительные пути внутри проекта")
        };
        ensure!(
            name.to_str().is_some_and(allowed),
            "Закрытый путь: {relative}"
        );
        target.push(name);
        match target.symlink_metadata() {
            Ok(md) => ensure!(
                (md.is_dir() && !profile_dir(&target)) || ordinary_file(&md),
                "Ссылки и специальные файлы недоступны"
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    // Direct file requests must honour the same ignore rules as the explorer.
    for dir in target
        .ancestors()
        .skip(1)
        .take_while(|d| d.starts_with(root))
    {
        for name in [".gitignore", ".ignore"] {
            let path = dir.join(name);
            if path.symlink_metadata().is_ok_and(|m| m.is_file()) {
                let (rules, _) = ignore::gitignore::Gitignore::new(path);
                let matched = rules.matched_path_or_any_parents(&target, target.is_dir());
                ensure!(!matched.is_ignore(), "Файл исключён правилами проекта");
            }
        }
    }
    Ok(target)
}

pub fn open_file(root: &Path, relative: &str) -> Result<fs::File> {
    let path = resolve(root, relative)?;
    #[cfg(unix)]
    {
        unix::open(root, &path)
    }
    #[cfg(not(unix))]
    {
        Ok(fs::File::open(path)?)
    }
}
fn contents(file: fs::File) -> Result<String> {
    let md = file.metadata()?;
    ensure!(
        md.is_file() && md.len() <= MAX_FILE as u64,
        "Нужен текстовый файл до 512 КБ"
    );
    let mut s = String::new();
    file.take(MAX_FILE as u64 + 1)
        .read_to_string(&mut s)
        .context("Не текстовый файл UTF-8")?;
    ensure!(
        !s.contains('\0') && s.len() <= MAX_FILE,
        "Нужен текстовый файл до 512 КБ"
    );
    Ok(s)
}

pub fn read(root: &Path, relative: &str) -> Result<String> {
    contents(open_file(root, relative)?)
}

pub fn search(root: &Path, index: &[String], query: &str) -> Result<String> {
    ensure!(
        !query.is_empty() && query.len() <= 500,
        "Нужна строка для поиска"
    );
    let mut hits = String::new();
    let mut budget: usize = 16 * 1024 * 1024;
    for path in index {
        let Ok(body) = read(root, path) else { continue };
        budget = budget.saturating_sub(body.len());
        for (n, line) in body.lines().enumerate().filter(|(_, s)| s.contains(query)) {
            hits.push_str(&format!("{}:{}: {}\n", path, n + 1, clip(line.trim(), 240)));
            if hits.len() > 5000 {
                return Ok(hits);
            }
        }
        if budget == 0 {
            hits.push_str("Search truncated.");
            break;
        }
    }
    if hits.is_empty() {
        hits.push_str("No matches")
    }
    Ok(hits)
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let folder = path.parent().context("Нет папки")?;
    fs::create_dir_all(folder)?;
    let mut temp = tempfile::NamedTempFile::new_in(folder)?;
    temp.write_all(bytes)?;
    #[cfg(not(unix))]
    if let Ok(md) = path.metadata() {
        temp.as_file().set_permissions(md.permissions())?;
    }
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Change {
    pub path: String,
    pub before: Option<String>,
    pub after: String,
}
impl Change {
    pub fn prepare(root: &Path, path: &str, old: Option<&str>, new: &str) -> Result<Self> {
        let target = resolve(root, path)?;
        let before = if target.try_exists()? {
            Some(read(root, path)?)
        } else {
            None
        };
        let after = if let Some(old) = old {
            let text = before.as_deref().context("Файл не найден")?;
            ensure!(
                !old.is_empty() && text.matches(old).count() == 1,
                "Фрагмент old должен встречаться ровно один раз"
            );
            text.replacen(old, new, 1)
        } else {
            new.to_string()
        };
        ensure!(
            after.len() <= MAX_FILE && !after.contains('\0'),
            "Слишком большой или двоичный файл"
        );
        ensure!(
            before.as_ref() != Some(&after),
            "Файл уже содержит этот текст"
        );
        Ok(Self {
            path: path.to_string(),
            before,
            after,
        })
    }
    pub fn diff(&self) -> String {
        diffy::create_patch(self.before.as_deref().unwrap_or(""), &self.after).to_string()
    }
    pub fn apply(&self, root: &Path, reverse: bool) -> Result<()> {
        let path = resolve(root, &self.path)?;
        let (expected, new) = if reverse {
            (Some(&self.after), self.before.as_ref())
        } else {
            (self.before.as_ref(), Some(&self.after))
        };
        #[cfg(unix)]
        {
            unix::commit(root, &path, expected, new)
        }
        #[cfg(not(unix))]
        {
            let current = if path.try_exists()? {
                Some(read(root, &self.path)?)
            } else {
                None
            };
            ensure!(
                current.as_ref() == expected,
                "Файл изменился. Откройте его заново, чтобы не потерять правки."
            );
            match new {
                Some(text) => {
                    fs::create_dir_all(path.parent().unwrap())?;
                    resolve(root, &self.path)?;
                    atomic_write(&path, text.as_bytes())?
                }
                None => fs::remove_file(path)?,
            }
            Ok(())
        }
    }
}

pub(crate) async fn collect(mut stream: impl AsyncRead + Unpin) -> std::io::Result<String> {
    let mut buf = [0; 4096];
    let mut out = Vec::new();
    loop {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        if out.len() < 32000 {
            out.extend_from_slice(&buf[..n]);
        }
    }
    let mut text = String::from_utf8_lossy(&out).into_owned();
    if out.len() >= 32000 {
        text.push_str("\n… Вывод сокращён");
    }
    Ok(text)
}

#[cfg(unix)]
struct ProcessGroup(u32);
#[cfg(unix)]
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        // The subprocess owns a separate process group. Cancel its descendants too.
        unsafe {
            libc::kill(-(self.0 as i32), libc::SIGKILL);
        }
    }
}
pub async fn shell(root: &Path, line: &str, english: bool) -> Result<String> {
    let (exit, log) = command(root, line).await?;
    let label = if english { "exit" } else { "код" };
    Ok(format!("{log}\n[{label} {exit}]"))
}
pub async fn command(root: &Path, line: &str) -> Result<(i32, String)> {
    ensure!(
        !line.trim().is_empty() && line.len() <= 8192,
        "Проверьте команду"
    );
    let mut cmd = Command::new(if cfg!(windows) {
        "cmd.exe"
    } else if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/sh"
    });
    for (name, _) in std::env::vars_os() {
        let upper = name.to_string_lossy().to_ascii_uppercase();
        if [
            "KEY",
            "TOKEN",
            "SECRET",
            "PASSWORD",
            "CREDENTIAL",
            "COOKIE",
            "AUTH",
            "PRIVATE",
            "DATABASE_URL",
        ]
        .iter()
        .any(|s| upper.contains(s))
        {
            cmd.env_remove(name);
        }
    }
    cmd.args([if cfg!(windows) { "/C" } else { "-c" }, line])
        .current_dir(root)
        .kill_on_drop(true)
        .env_remove("EARAI_API_KEY")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd.spawn()?;
    #[cfg(unix)]
    let group = ProcessGroup(child.id().context("Нет PID")?);
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    let (status, stdout, stderr) = tokio::time::timeout(Duration::from_secs(120), async {
        tokio::try_join!(child.wait(), collect(out), collect(err))
    })
    .await
    .context("Лимит команды — 120 секунд")??;
    #[cfg(unix)]
    std::mem::forget(group);
    Ok((status.code().unwrap_or(-1), format!("{stdout}{stderr}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_project_files() {
        let root = tempfile::tempdir().unwrap();
        for bad in [
            "../escape",
            "/tmp/file",
            ".env",
            "sub/.git/config",
            "foo/key.pem",
            "./a",
        ] {
            assert!(resolve(root.path(), bad).is_err());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/tmp", root.path().join("out")).unwrap();
            assert!(Change::prepare(root.path(), "out/injected", None, "no").is_err());
        }
    }
    #[cfg(unix)]
    #[test]
    fn profile_and_linked_files_stay_out_of_projects() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        fs::create_dir(root.join("profile"))?;
        fs::write(root.join("profile/.session.lock"), "")?;
        fs::write(root.join("profile/preferences.json"), "{}")?;
        fs::write(root.join("file.txt"), "test")?;
        fs::hard_link(root.join("file.txt"), root.join("also.txt"))?;
        for name in ["file.txt", "also.txt", "profile/preferences.json"] {
            assert!(open_file(&root, name).is_err());
            assert!(Change::prepare(&root, name, None, "next").is_err());
        }
        assert!(files(&root).is_empty());
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn directory_replacement_does_not_redirect_reviewed_writes() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path().canonicalize()?;
        fs::create_dir(root.join("code"))?;
        let c = Change::prepare(&root, "code/app.py", None, "content")?;
        let target = resolve(&root, "code/app.py")?;
        fs::rename(root.join("code"), root.join("moved"))?;
        std::os::unix::fs::symlink("moved", root.join("code"))?;
        assert!(unix::commit(&root, &target, None, Some(&c.after)).is_err());
        assert!(!root.join("moved/app.py").exists());
        Ok(())
    }
    #[test]
    fn excluded_file_not_readable() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::write(root.join(".gitignore"), "private.txt\n")?;
        fs::write(root.join("private.txt"), "secret")?;
        assert!(read(&root, "private.txt").is_err());
        assert!(Change::prepare(&root, "private.txt", None, "replace").is_err());
        Ok(())
    }
    #[test]
    fn review_and_undo_guard_user_changes() -> Result<()> {
        let d = tempfile::tempdir()?;
        let r = &d.path().canonicalize()?;
        let add = Change::prepare(r, "a/b.rs", None, "abc\n")?;
        add.apply(r, false)?;
        let edit = Change::prepare(r, "a/b.rs", Some("abc"), "xyz")?;
        assert!(edit.diff().contains("+xyz"));
        edit.apply(r, false)?;
        assert!(add.apply(r, true).is_err());
        edit.apply(r, true)?;
        add.apply(r, true)?;
        assert!(!r.join("a/b.rs").exists());
        Ok(())
    }
}
