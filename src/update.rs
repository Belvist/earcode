//! Owner-initiated update check/install against GitHub Releases.
//! Runs only on an explicit click: no background network activity.
//! Downloads are verified against the release SHA256SUMS before
//! anything is replaced, and the previous installation is kept
//! next to the new one.
use anyhow::{Context, Result, ensure};
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use anyhow::bail;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::{fs, io::Write, path::Path, time::Duration};

const DEFAULT_API: &str = "https://api.github.com/repos/Belvist/earcode";

fn api_base() -> String {
    std::env::var("EARAI_UPDATE_API")
        .unwrap_or_else(|_| DEFAULT_API.to_string())
        .trim_end_matches('/')
        .to_string()
}

fn client(timeout: Duration) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent(concat!("EARAI-updater/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("Не удалось создать клиент обновлений")
}

fn parse_version(tag: &str) -> Option<(Vec<u64>, Option<String>)> {
    let s = tag.strip_prefix('v').unwrap_or(tag);
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, Some(p.to_string())),
        None => (s, None),
    };
    let mut nums = Vec::new();
    for part in core.split('.') {
        nums.push(part.parse::<u64>().ok()?);
    }
    if nums.is_empty() {
        return None;
    }
    Some((nums, pre))
}

fn cmp_prerelease(a: &str, b: &str) -> std::cmp::Ordering {
    let pa: Vec<&str> = a.split('.').collect();
    let pb: Vec<&str> = b.split('.').collect();
    for i in 0..pa.len().max(pb.len()) {
        let ord = match (pa.get(i), pb.get(i)) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(x), Some(y)) => {
                let (xn, yn) = (x.parse::<u64>(), y.parse::<u64>());
                match (xn, yn) {
                    (Ok(xn), Ok(yn)) => xn.cmp(&yn),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => x.cmp(y),
                }
            }
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    Ordering::Equal
}

fn newer(remote: &str, local: &str) -> bool {
    let (Some((r, rp)), Some((l, lp))) = (parse_version(remote), parse_version(local)) else {
        return false;
    };
    for i in 0..r.len().max(l.len()) {
        let ord = r.get(i).unwrap_or(&0).cmp(l.get(i).unwrap_or(&0));
        if ord != Ordering::Equal {
            return ord == std::cmp::Ordering::Greater;
        }
    }
    match (&rp, &lp) {
        (None, None) => false,
        (Some(_), None) => false,
        (None, Some(_)) => true,
        (Some(a), Some(b)) => cmp_prerelease(a, b) == std::cmp::Ordering::Greater,
    }
}

struct Release {
    tag: String,
    assets: Vec<(String, String)>,
}

async fn fetch_latest(current: &str) -> Result<Option<Release>> {
    let url = format!("{}/releases?per_page=20", api_base());
    let resp = client(Duration::from_secs(20))?
        .get(&url)
        .send()
        .await
        .context("Сервер обновлений недоступен")?;
    ensure!(
        resp.status().is_success(),
        "Сервер обновлений вернул HTTP {}",
        resp.status()
    );
    let data: Value = resp
        .json()
        .await
        .context("Неверный ответ сервера обновлений")?;
    let Some(items) = data.as_array() else {
        return Ok(None);
    };
    let mut best: Option<Release> = None;
    for item in items {
        if item["draft"].as_bool() == Some(true) {
            continue;
        }
        let Some(tag) = item["tag_name"].as_str() else {
            continue;
        };
        if parse_version(tag).is_none() || !newer(tag, current) {
            continue;
        }
        let assets = item["assets"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| {
                        Some((
                            x["name"].as_str()?.to_string(),
                            x["browser_download_url"].as_str()?.to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cand = Release {
            tag: tag.to_string(),
            assets,
        };
        if best.as_ref().is_none_or(|b| newer(&cand.tag, &b.tag)) {
            best = Some(cand);
        }
    }
    Ok(best)
}

pub async fn check() -> Value {
    let current = env!("CARGO_PKG_VERSION");
    match fetch_latest(current).await {
        Ok(Some(rel)) => json!({"current": current, "update": true, "latest": rel.tag}),
        Ok(None) => json!({"current": current, "update": false}),
        Err(e) => json!({"current": current, "update": false, "error": e.to_string()}),
    }
}

fn pick_asset(rel: &Release) -> Option<(String, String)> {
    let hit = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => rel
            .assets
            .iter()
            .find(|(n, _)| n.contains("macOS-arm64") && n.ends_with(".zip")),
        ("linux", "aarch64") => rel
            .assets
            .iter()
            .find(|(n, _)| n.contains("linux-arm64") && n.ends_with(".tar.gz")),
        ("linux", "x86_64") => rel
            .assets
            .iter()
            .find(|(n, _)| n.contains("linux-x86_64") && n.ends_with(".tar.gz")),
        _ => None,
    };
    hit.cloned()
}

fn parse_sums(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        (file == name && hash.len() == 64).then(|| hash.to_string())
    })
}

async fn download(url: &str, dest: &Path) -> Result<()> {
    let mut resp = client(Duration::from_secs(900))?
        .get(url)
        .send()
        .await
        .context("Скачивание обновления не удалось")?;
    ensure!(
        resp.status().is_success(),
        "Сервер обновлений вернул HTTP {}",
        resp.status()
    );
    let mut file = fs::File::create(dest)?;
    let mut total: u64 = 0;
    while let Some(chunk) = resp.chunk().await? {
        total += chunk.len() as u64;
        ensure!(
            total <= 2 * 1024 * 1024 * 1024,
            "Пакет обновления слишком большой"
        );
        file.write_all(&chunk)?;
    }
    file.sync_all()?;
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut file = fs::File::open(path)?;
    let mut buf = [0u8; 262_144];
    loop {
        use std::io::Read;
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn schedule_exit() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(800));
        std::process::exit(0);
    });
}

#[cfg(target_os = "macos")]
fn apply(file: &Path, tag: &str) -> Result<String> {
    let dir = file.parent().context("Нет временной папки")?;
    let dest = dir.join("extracted");
    fs::create_dir_all(&dest)?;
    let status = std::process::Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(file)
        .arg(&dest)
        .status()
        .context("Распаковка обновления не удалась")?;
    ensure!(status.success(), "Распаковка обновления не удалась");
    let new_app = ["EARAI.app"]
        .iter()
        .map(|n| dest.join(n))
        .find(|p| p.is_dir())
        .or_else(|| {
            fs::read_dir(&dest)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .find(|p| p.is_dir() && p.extension().is_some_and(|x| x == "app"))
        })
        .context("В пакете нет приложения")?;
    let exe = std::env::current_exe()?;
    let bundle = exe
        .ancestors()
        .nth(3)
        .context("Неожиданный путь исполняемого файла")?
        .to_path_buf();
    ensure!(
        bundle.extension().is_some_and(|x| x == "app"),
        "Обновление работает только из приложения в бандле .app"
    );
    let backup = bundle.with_file_name(format!(
        "{}.old-{}",
        bundle.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    fs::rename(&bundle, &backup).context("Не удалось сохранить текущую версию")?;
    if let Err(e) = fs::rename(&new_app, &bundle) {
        let _ = fs::rename(&backup, &bundle);
        return Err(e).context("Установка обновления не удалась, старая версия возвращена");
    }
    let _ = std::process::Command::new("/usr/bin/open")
        .arg("-n")
        .arg(&bundle)
        .spawn();
    schedule_exit();
    Ok(format!(
        "Обновлено до {tag}. Старая версия сохранена рядом: {}",
        backup.display()
    ))
}

#[cfg(target_os = "linux")]
fn find_binary(dir: &Path, depth: usize) -> Option<std::path::PathBuf> {
    if depth == 0 {
        return None;
    }
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_file() && p.file_name().is_some_and(|n| n == "earai") {
            return Some(p);
        }
        if p.is_dir() {
            if let Some(found) = find_binary(&p, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn apply(file: &Path, tag: &str) -> Result<String> {
    let dir = file.parent().context("Нет временной папки")?;
    let dest = dir.join("extracted");
    fs::create_dir_all(&dest)?;
    let status = std::process::Command::new("/bin/tar")
        .args(["-xzf"])
        .arg(file)
        .arg("-C")
        .arg(&dest)
        .status()
        .context("Распаковка обновления не удалась")?;
    ensure!(status.success(), "Распаковка обновления не удалась");
    let new_bin = find_binary(&dest, 3).context("В пакете нет исполняемого файла earai")?;
    let exe = std::env::current_exe()?;
    let tmp = exe.with_extension("earai-new");
    fs::copy(&new_bin, &tmp)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))?;
    }
    fs::rename(&tmp, &exe).context("Замена исполняемого файла не удалась")?;
    schedule_exit();
    Ok(format!("Обновлено до {tag}. Перезапустите EARAI."))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn apply(_file: &Path, _tag: &str) -> Result<String> {
    bail!("Автообновление недоступно на этой платформе")
}

pub async fn install() -> Result<Value> {
    let current = env!("CARGO_PKG_VERSION");
    let rel = fetch_latest(current)
        .await?
        .context("Нет доступной версии для установки")?;
    let (name, url) = pick_asset(&rel).context("Для этой платформы нет пакета обновления")?;
    let (_, sums_url) = rel
        .assets
        .iter()
        .find(|(n, _)| n == "SHA256SUMS")
        .context("В релизе нет SHA256SUMS")?
        .clone();
    let dir = std::env::temp_dir().join(format!("earai-update-{}", std::process::id()));
    fs::create_dir_all(&dir)?;
    let file = dir.join(&name);
    download(&url, &file).await?;
    let sums = client(Duration::from_secs(60))?
        .get(&sums_url)
        .send()
        .await
        .context("Не удалось скачать SHA256SUMS")?;
    ensure!(
        sums.status().is_success(),
        "Сервер обновлений вернул HTTP {}",
        sums.status()
    );
    let sums = sums.text().await.unwrap_or_default();
    let want =
        parse_sums(&sums, &name).context("SHA256SUMS не содержит контрольную сумму пакета")?;
    let got = sha256_file(&file)?;
    ensure!(
        got.eq_ignore_ascii_case(&want),
        "Контрольная сумма не совпала — обновление прервано, ничего не заменено"
    );
    let message = apply(&file, &rel.tag)?;
    Ok(json!({"installed": true, "latest": rel.tag, "message": message}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_ordering() {
        assert!(newer("v0.3.0-rc.3", "0.3.0-rc.2"));
        assert!(!newer("v0.3.0-rc.2", "0.3.0-rc.3"));
        assert!(newer("v0.3.0", "0.3.0-rc.3"));
        assert!(!newer("v0.3.0-rc.3", "0.3.0"));
        assert!(!newer("v0.3.0", "0.3.0"));
        assert!(newer("v0.10.0", "0.9.9"));
        assert!(newer("v1.0.0", "0.9.9"));
        assert!(!newer("latest", "0.3.0"));
        assert!(!newer("v0.3.0", "not-a-version"));
    }

    #[test]
    fn sums_parsing() {
        let s = "abc123def456  EARAI-macOS-arm64-local.zip\nfedcba987654 *EARAI-0.3.0-linux-arm64.tar.gz\n";
        // hash must be 64 hex chars to be accepted
        assert_eq!(parse_sums(s, "EARAI-macOS-arm64-local.zip"), None);
        let s2 = format!("{}  pkg.zip\n", "a".repeat(64));
        assert_eq!(parse_sums(&s2, "pkg.zip"), Some("a".repeat(64)));
        assert_eq!(parse_sums(&s2, "missing.zip"), None);
        let s3 = format!("{} *pkg.zip", "b".repeat(64));
        assert_eq!(parse_sums(&s3, "pkg.zip"), Some("b".repeat(64)));
    }

    #[test]
    fn asset_pick_matches_platform() {
        let rel = Release {
            tag: "v9.9.9".into(),
            assets: vec![
                ("EARAI-macOS-arm64-local.zip".into(), "u1".into()),
                ("EARAI-9.9.9-linux-arm64.tar.gz".into(), "u2".into()),
                ("EARAI-9.9.9-linux-x86_64.tar.gz".into(), "u3".into()),
                ("EARAI-9.9.9-macOS-arm64-local.dmg".into(), "u4".into()),
            ],
        };
        let got = pick_asset(&rel).map(|(n, _)| n);
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            assert_eq!(got.as_deref(), Some("EARAI-macOS-arm64-local.zip"));
        } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
            assert_eq!(got.as_deref(), Some("EARAI-9.9.9-linux-arm64.tar.gz"));
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            assert_eq!(got.as_deref(), Some("EARAI-9.9.9-linux-x86_64.tar.gz"));
        }
    }
}
