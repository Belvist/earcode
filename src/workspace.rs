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

const CODE_EXTS: &[&str] = &[
    "rs", "py", "ts", "tsx", "js", "jsx", "mjs", "cjs", "go", "java", "c", "h", "cpp", "rb", "php",
    "swift", "kt", "cs", "vue", "svelte", "sh",
];

pub(crate) fn path_visible(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && path.split('/').all(|c| !c.is_empty() && allowed(c))
}

fn allowed(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    // Keep rollback bundles out of indexing and snapshots. They are large
    // application artifacts, not source files, and may contain bundled Node.
    !n.starts_with("earai.app.old-")
        && !name.chars().any(char::is_control)
        && (!n.starts_with('.')
            || matches!(
                n.as_str(),
                ".gitignore"
                    | ".editorconfig"
                    | ".env.example"
                    | ".prettierrc"
                    | ".github"
                    | "workflows"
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
                | "secret.json"
                | "credential.json"
                | "secrets"
                | "secret"
                | "credential"
                | "api-key.json"
                | "apikey.txt"
                | "apikey.json"
                | "prod-secrets.json"
                | "secrets.yaml"
                | "secrets.yml"
                | "secrets.txt"
                | "secrets.toml"
                | "secrets.ini"
                | "secrets.cfg"
                | "secret.txt"
                | "secret.yaml"
                | "secret.yml"
                | "secret.toml"
                | "secret.ini"
                | "secret.cfg"
                | "credentials"
                | "service-account.json"
        )
        && !(n.starts_with("credentials.")
            && !n.rsplit('.').next().is_some_and(|e| CODE_EXTS.contains(&e)))
        && !(n.starts_with("credential.")
            && !n.rsplit('.').next().is_some_and(|e| CODE_EXTS.contains(&e)))
        && !(n == "access_token"
            || (n.starts_with("access_token.")
                && !n.rsplit('.').next().is_some_and(|e| CODE_EXTS.contains(&e))))
        && !(n == "access-token"
            || (n.starts_with("access-token.")
                && !n.rsplit('.').next().is_some_and(|e| CODE_EXTS.contains(&e))))
        && !n.contains(".pem.")
        && !n.contains(".key.")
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
    // File navigation and several agents can request the same index concurrently.
    // Keep three blocking scans in flight, queue brief bursts instead of failing a turn.
    let slot = tokio::time::timeout(Duration::from_secs(5), SCANS.acquire())
        .await
        .context("Дождитесь окончания чтения папки")??;
    let root = root.to_path_buf();
    let scan = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        fs::read_dir(&root).context("Не удалось открыть папку. Выберите её заново.")?;
        let paths = files(&root);
        ensure!(
            paths.len() <= 50_000,
            "Project index exceeds 50,000 files. Open a subfolder or exclude generated assets."
        );
        Ok(paths)
    });
    tokio::time::timeout(Duration::from_secs(20), scan)
        .await
        .context("Нет ответа от папки. Проверьте доступ или выберите другой проект.")??
}

/// Both inputs must already be canonical. Only the built-in sample may
/// live under the profile. Never accept a subdirectory of that exception.
pub fn project_boundary(root: &Path, home: &Path) -> bool {
    !home.starts_with(root)
        && (!root.starts_with(home) || root == home.join("Playground"))
        && !root.ancestors().any(|dir| dir != home && profile_dir(dir))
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
        .take(50_001)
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
    // .git/info/exclude is honoured by indexing but is not part of the
    // per-directory .gitignore/.ignore walk above, so check it here too.
    // Gitignore::new would root its patterns at .git/info; build with the
    // project root instead, matching how git interprets this file.
    let repo = root.to_path_buf();
    for exclude in exclude_files(&repo) {
        // Follow symlinks (metadata, not symlink_metadata): a deny rule
        // must not become bypassable through a dotfile-managed link.
        if exclude.metadata().is_ok_and(|m| m.is_file()) {
            let mut builder = ignore::gitignore::GitignoreBuilder::new(&repo);
            if builder.add(&exclude).is_none()
                && let Ok(rules) = builder.build()
            {
                let matched = rules.matched_path_or_any_parents(&target, target.is_dir());
                ensure!(!matched.is_ignore(), "Файл исключён правилами проекта");
            } else {
                // Unparseable rules: literal fallback matcher instead of
                // bricking every read or silently allowing.
                ensure!(
                    !fallback_excluded(&repo, &exclude, &target),
                    "Файл исключён правилами проекта"
                );
            }
        }
    }
    Ok(target)
}

/// `.git/info/exclude` locations: plain repo, plus linked-worktree
/// layouts (.git file pointing at the real gitdir, whose commondir
/// may redirect info/ to the shared directory).
fn glob_match(pat: &str, text: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let mut dp = vec![vec![false; t.len() + 1]; p.len() + 1];
    dp[0][0] = true;
    for i in 1..=p.len() {
        if p[i - 1] == '*' {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=p.len() {
        for j in 1..=t.len() {
            dp[i][j] = match p[i - 1] {
                '*' => dp[i - 1][j] || dp[i][j - 1],
                '?' => dp[i - 1][j - 1],
                c => c == t[j - 1] && dp[i - 1][j - 1],
            };
        }
    }
    dp[p.len()][t.len()]
}

/// Literal fallback for exclude files the gitignore builder cannot parse:
/// last matching pattern wins, `!` negates, `/` anchors at the repo root.
fn fallback_excluded(root: &Path, exclude: &Path, target: &Path) -> bool {
    let Ok(bytes) = fs::read(exclude) else {
        return false;
    };
    let text = String::from_utf8_lossy(&bytes);
    let Ok(rel) = target.strip_prefix(root) else {
        return false;
    };
    let rel_s = rel.to_string_lossy().replace('\\', "/");
    let mut denied = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (neg, pat) = match line.strip_prefix('!') {
            Some(p) => (true, p.trim()),
            None => (false, line),
        };
        let dir_only = pat.ends_with('/');
        let pat = pat.trim_end_matches('/');
        let anchored = pat.starts_with('/');
        let pat = pat.trim_start_matches('/');
        let mut variants: Vec<String> = vec![pat.to_string()];
        if pat.contains("**/") {
            variants.push(pat.replace("**/", ""));
        }
        if pat.contains("/**/") {
            variants.push(pat.replace("/**/", "/"));
        }
        let mut hit = variants.iter().any(|v| {
            if v.contains(['*', '?', '[']) {
                glob_match(v, &rel_s) || (!anchored && rel_s.split('/').any(|c| glob_match(v, c)))
            } else if anchored || v.contains('/') {
                rel_s == *v || rel_s.starts_with(&format!("{v}/"))
            } else {
                rel_s.split('/').any(|c| c == *v) || rel_s.starts_with(&format!("{v}/"))
            }
        });
        if dir_only && hit {
            hit = target.is_dir()
                || variants.iter().any(|v| rel_s.starts_with(&format!("{v}/")))
                || (!anchored
                    && rel_s.split('/').count() > 1
                    && variants
                        .iter()
                        .any(|v| !v.contains('/') && rel_s.split('/').any(|c| c == *v)));
        }
        if hit {
            denied = !neg;
        }
    }
    denied
}

fn exclude_files(root: &Path) -> Vec<PathBuf> {
    let git = root.join(".git");
    let mut dirs = vec![git.join("info")];
    if git.is_file()
        && let Ok(text) = fs::read_to_string(&git)
        && let Some(p) = text.trim().strip_prefix("gitdir:")
    {
        let gd = Path::new(p.trim());
        let gd = if gd.is_absolute() {
            gd.to_path_buf()
        } else {
            root.join(gd)
        };
        dirs.push(gd.join("info"));
        if let Ok(common) = fs::read_to_string(gd.join("commondir")) {
            let common = Path::new(common.trim());
            let common = if common.is_absolute() {
                common.to_path_buf()
            } else {
                gd.join(common)
            };
            dirs.push(common.join("info"));
        }
    }
    dirs.into_iter().map(|d| d.join("exclude")).collect()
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
    match open_file(root, relative) {
        Ok(f) => contents(f),
        Err(e) => {
            let not_found = e
                .downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound);
            if !not_found {
                return Err(e);
            }
            let base = Path::new(relative)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(relative);
            let hints: Vec<String> = files(root)
                .into_iter()
                .filter(|f| f.rsplit('/').next() == Some(base))
                .take(3)
                .collect();
            if hints.is_empty() {
                Err(e).context(format!("Не удалось открыть файл {relative}"))
            } else {
                Err(e).context(format!(
                    "Не удалось открыть файл {relative}; похожие пути: {}",
                    hints.join(", ")
                ))
            }
        }
    }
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
    #[tokio::test]
    async fn concurrent_scans_queue_without_dropping_requests() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        fs::write(tmp.path().join("a.txt"), "hello")?;
        let root = tmp.path();
        let lists = tokio::try_join!(
            index(root),
            index(root),
            index(root),
            index(root),
            index(root)
        )?;
        for list in [lists.0, lists.1, lists.2, lists.3, lists.4] {
            assert_eq!(list, ["a.txt"]);
        }
        Ok(())
    }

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
    fn code_files_with_token_names_stay_allowed() {
        assert!(allowed("access_token.rs"));
        assert!(allowed("access_token.py"));
        assert!(allowed("access_token.tsx"));
        assert!(allowed("credentials.rs"));
        assert!(allowed("credentials.sh"));
        assert!(allowed("env"));
        assert!(!allowed("access_token.json"));
        assert!(!allowed("access_token.txt"));
        assert!(!allowed("credentials.txt"));
        assert!(!allowed("access_token"));
    }
    #[cfg(unix)]
    #[test]
    fn git_info_exclude_symlink_and_worktree() -> Result<()> {
        use std::os::unix::fs::symlink;
        // Symlinked exclude (dotfile-managed) must still deny.
        let root = tempfile::tempdir()?;
        let root = root.path().canonicalize()?;
        fs::create_dir_all(root.join(".git/info"))?;
        fs::write(root.join("target-exclude"), "private.txt\n")?;
        symlink(root.join("target-exclude"), root.join(".git/info/exclude"))?;
        fs::write(root.join("private.txt"), "secret")?;
        assert!(read(&root, "private.txt").is_err());
        // Linked worktree: .git is a file pointing at the real gitdir.
        let wt = tempfile::tempdir()?;
        let wt = wt.path().canonicalize()?;
        let gd = tempfile::tempdir()?;
        let gd = gd.path().canonicalize()?;
        fs::create_dir_all(gd.join("info"))?;
        fs::write(gd.join("info/exclude"), "hidden.txt\n")?;
        fs::write(wt.join(".git"), format!("gitdir: {}\n", gd.display()))?;
        fs::write(wt.join("hidden.txt"), "secret")?;
        assert!(read(&wt, "hidden.txt").is_err());
        Ok(())
    }
    #[test]
    fn fallback_exclude_matches_literally() -> Result<()> {
        let root = tempfile::tempdir()?;
        let root = root.path().canonicalize()?;
        let exclude = root.join("exclude.bin");
        fs::write(
            &exclude,
            b"\xff\xfe broken\nprivate.txt\n*.log\n!important.log\nfoo/bar.txt\nbuild/\n",
        )?;
        assert!(fallback_excluded(
            &root,
            &exclude,
            &root.join("private.txt")
        ));
        assert!(fallback_excluded(&root, &exclude, &root.join("a/b.log")));
        assert!(!fallback_excluded(
            &root,
            &exclude,
            &root.join("important.log")
        ));
        assert!(!fallback_excluded(&root, &exclude, &root.join("keep.txt")));
        assert!(!fallback_excluded(
            &root,
            &exclude,
            &root.join("private.txt.bak")
        ));
        Ok(())
    }
    #[test]
    fn fallback_exclude_paths_and_dirs() -> Result<()> {
        let root = tempfile::tempdir()?;
        let root = root.path().canonicalize()?;
        let exclude = root.join("exclude.txt");
        fs::write(&exclude, "foo/bar.txt\nbuild/\n")?;
        assert!(fallback_excluded(
            &root,
            &exclude,
            &root.join("foo/bar.txt")
        ));
        assert!(!fallback_excluded(&root, &exclude, &root.join("build")));
        assert!(fallback_excluded(
            &root,
            &exclude,
            &root.join("build/x.txt")
        ));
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
    fn git_info_exclude_not_readable() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::create_dir_all(root.join(".git/info"))?;
        fs::write(root.join(".git/info/exclude"), "private.txt\n")?;
        fs::write(root.join("private.txt"), "secret")?;
        assert!(read(&root, "private.txt").is_err());
        assert!(Change::prepare(&root, "private.txt", None, "replace").is_err());
        Ok(())
    }
    #[test]
    fn secret_names_stay_blocked() {
        for bad in [
            "secrets.txt",
            "secrets.yaml",
            "secrets.yml",
            "secrets.toml",
            "secrets.ini",
            "secrets.cfg",
            "secret.txt",
            "credentials.txt",
            "credentials.yaml",
            "access_token.json",
            "access_token.txt",
            "access_token",
            "secret.json",
            "credential.json",
            "access-token",
            ".envrc",
            "key.pem.txt",
            "id.key.txt",
            ".env",
            "key.pem",
        ] {
            assert!(!allowed(bad), "{bad}");
        }
        for good in [
            "notes.md",
            ".env.example",
            "env.example",
            "myenv.txt",
            ".github",
            "workflows",
        ] {
            assert!(allowed(good), "{good}");
        }
        assert!(!allowed("EARAI.app.old-75005"));
        assert!(path_visible(".github/workflows/ci.yml"));
        assert!(!path_visible(".env"));
        assert!(!path_visible("src/.hidden/file.rs"));
        assert!(path_visible("src/main.rs"));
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
