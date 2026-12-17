//! Owner update check/install against GitHub Releases. The UI probes
//! for a newer release at startup and at most every 30 minutes
//! (owner device only) to surface the update pill; installs are
//! always explicit.
//! Downloads are verified against the release SHA256SUMS before
//! anything is replaced, and the previous installation is kept
//! next to the new one.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use anyhow::bail;
use anyhow::{Context, Result, ensure};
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

fn release_visible(tag: &str, prerelease: bool, beta: bool) -> bool {
    parse_version(tag).is_some() && (beta || !(tag.contains('-') || prerelease))
}

fn beta_channel(current: &str, override_: Option<&str>) -> bool {
    match override_.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("beta") => true,
        Some("stable") => false,
        _ => current.contains('-'),
    }
}

pub fn forced_channel() -> Option<String> {
    std::env::var("EARAI_UPDATE_CHANNEL")
        .ok()
        .map(|c| c.trim().to_ascii_lowercase())
        .filter(|c| matches!(c.as_str(), "beta" | "stable"))
}

fn channel_beta(current: &str, saved: Option<&str>) -> bool {
    beta_channel(current, forced_channel().as_deref().or(saved))
}

// The anonymous GitHub API quota is shared by an entire network. The
// official releases feed remains available through the public web host.
// Never interpret release text or URLs as download destinations.
const PUBLIC_REPO: &str = "https://github.com/Belvist/earcode";

fn feed_tag(feed: &str, current: &str) -> Result<Option<String>> {
    let mut known = false;
    let mut best: Option<&str> = None;
    for line in feed.lines() {
        let Some(tag) = line
            .trim()
            .strip_prefix("<id>tag:github.com,2008:Repository/1495501271/")
            .and_then(|s| s.strip_suffix("</id>"))
        else {
            continue;
        };
        if !tag.starts_with('v')
            || tag.len() > 80
            || !tag
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.'))
            || parse_version(tag).is_none()
        {
            continue;
        }
        known = true;
        if newer(tag, current) && best.is_none_or(|prev| newer(tag, prev)) {
            best = Some(tag)
        }
    }
    ensure!(known, "Could not verify GitHub release feed");
    Ok(best.map(str::to_owned))
}

async fn bounded_text(mut response: reqwest::Response, max: usize) -> Result<String> {
    response.error_for_status_ref()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= max,
            "Release metadata too large"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8(bytes)?)
}

async fn beta_feed(current: &str) -> Result<Option<Release>> {
    let http = client(Duration::from_secs(15))?;
    let response = http
        .get(format!("{PUBLIC_REPO}/releases.atom"))
        .send()
        .await?;
    let Some(tag) = feed_tag(&bounded_text(response, 2 * 1024 * 1024).await?, current)? else {
        return Ok(None);
    };
    let prefix = format!("{PUBLIC_REPO}/releases/download/{tag}");
    let sums_url = format!("{prefix}/SHA256SUMS");
    let sums = bounded_text(http.get(&sums_url).send().await?, 64 * 1024).await?;
    let version = &tag[1..];
    let mut assets = vec![("SHA256SUMS".into(), sums_url)];
    for name in [
        "EARAI-macOS-arm64-local.zip".into(),
        format!("EARAI-{version}-linux-arm64.tar.gz"),
        format!("EARAI-{version}-linux-x86_64.tar.gz"),
    ] {
        if parse_sums(&sums, &name).is_some() {
            assets.push((name.clone(), format!("{prefix}/{name}")))
        }
    }
    let release = Release { tag, assets };
    ensure!(
        installable(&release),
        "Release checksums are missing for this platform"
    );
    Ok(Some(release))
}

async fn fetch_latest(current: &str, beta: bool) -> Result<Option<Release>> {
    let url = format!("{}/releases?per_page=20", api_base());
    let resp = client(Duration::from_secs(20))?
        .get(&url)
        .send()
        .await
        .context("Сервер обновлений недоступен")?;
    // The feed cannot distinguish a stable-looking tag marked prerelease.
    // Keep stable users and explicitly configured mirrors on their own channel.
    if beta
        && api_base() == DEFAULT_API
        && (resp.status().as_u16() == 429
            || (resp.status().as_u16() == 403
                && resp
                    .headers()
                    .get("x-ratelimit-remaining")
                    .is_some_and(|v| v == "0")))
    {
        return beta_feed(current).await;
    }
    ensure!(
        resp.status().is_success(),
        "Сервер обновлений вернул HTTP {}",
        resp.status()
    );
    let data: Value = resp
        .json()
        .await
        .context("Неверный ответ сервера обновлений")?;
    let items = data.as_array().context("Invalid release list")?;
    let mut best: Option<Release> = None;
    for item in items {
        if item["draft"].as_bool() == Some(true) {
            continue;
        }
        let Some(tag) = item["tag_name"].as_str() else {
            continue;
        };
        if !release_visible(tag, item["prerelease"] == true, beta) || !newer(tag, current) {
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
        if !installable(&cand) {
            continue;
        }
        if best.as_ref().is_none_or(|b| newer(&cand.tag, &b.tag)) {
            best = Some(cand);
        }
    }
    Ok(best)
}

fn installable(rel: &Release) -> bool {
    pick_asset(rel).is_some() && rel.assets.iter().any(|(name, _)| name == "SHA256SUMS")
}

pub async fn check(channel: Option<&str>) -> Value {
    let current = env!("CARGO_PKG_VERSION");
    if std::env::var_os("EARAI_DISABLE_UPDATE_CHECK").is_some() {
        return json!({"current": current, "update": false, "disabled": true});
    }
    match fetch_latest(current, channel_beta(current, channel)).await {
        Ok(Some(rel)) => {
            json!({"current": current, "update": true, "latest": rel.tag, "installable":installable(&rel)})
        }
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
    hit.filter(|(name, _)| {
        name.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    })
    .cloned()
}

fn parse_sums(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        (file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_string())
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
fn exchange(first: &Path, second: &Path) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let a = std::ffi::CString::new(first.as_os_str().as_bytes())?;
    let b = std::ffi::CString::new(second.as_os_str().as_bytes())?;
    // SAFETY: both paths are valid NUL-terminated strings for the call.
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
const LEGACY_BUNDLE: &str = "EARAI.app";
#[cfg(target_os = "macos")]
const NAMED_BUNDLE: &str = "EarCode.app";
#[cfg(target_os = "macos")]
const MACOS_BUNDLE_ID: &str = "local.earflow.earai";

#[cfg(target_os = "macos")]
fn rename_exclusive(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let source = std::ffi::CString::new(source.as_os_str().as_bytes())?;
    let destination = std::ffi::CString::new(destination.as_os_str().as_bytes())?;
    // SAFETY: both path buffers are valid NUL-terminated strings.
    if unsafe { libc::renamex_np(source.as_ptr(), destination.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn bundle_plist(bundle: &Path, key: &str) -> Option<String> {
    let info = bundle.join("Contents/Info.plist");
    if !fs::symlink_metadata(&info).ok()?.is_file() {
        return None;
    }
    let output = std::process::Command::new("/usr/libexec/PlistBuddy")
        .arg("-c")
        .arg(format!("Print :{key}"))
        .arg(info)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(std::str::from_utf8(&output.stdout).ok()?.trim().to_owned())
}

#[cfg(target_os = "macos")]
fn signed_bundle_version(bundle: &Path) -> Option<String> {
    if !fs::symlink_metadata(bundle).ok()?.is_dir()
        || !fs::symlink_metadata(bundle.join("Contents/MacOS/earai"))
            .ok()?
            .is_file()
        || bundle_plist(bundle, "CFBundleIdentifier")?.as_str() != MACOS_BUNDLE_ID
        || bundle_plist(bundle, "CFBundleExecutable")?.as_str() != "earai"
    {
        return None;
    }
    let version = bundle_plist(bundle, "CFBundleShortVersionString")?;
    let status = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(bundle)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    status.success().then_some(version)
}

#[cfg(target_os = "macos")]
fn legacy_backup_name(name: &str) -> bool {
    let Some(suffix) = name
        .strip_prefix("EARAI.app.old-")
        .and_then(|s| s.strip_suffix(".app"))
    else {
        return false;
    };
    uuid::Uuid::parse_str(suffix)
        .ok()
        .is_some_and(|id| id.get_version_num() == 4 && id.hyphenated().to_string() == suffix)
}

#[cfg(target_os = "macos")]
fn legacy_bundle_to_migrate(exe: &Path, current_version: &str) -> Option<std::path::PathBuf> {
    let legacy = exe.ancestors().nth(3)?;
    if legacy.file_name()? != LEGACY_BUNDLE
        || exe != legacy.join("Contents/MacOS/earai")
        || signed_bundle_version(legacy)?.as_str() != current_version
    {
        return None;
    }
    // Earlier installers and dev runs also use EARAI.app. The installed old
    // updater leaves a signed, older bundle at this exact sibling UUID name.
    // Without unambiguous evidence of that handoff, do not move a bundle.
    let mut backups = fs::read_dir(legacy.parent()?)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_name().to_str().is_some_and(legacy_backup_name));
    let backup = backups.next()?.path();
    if backups.next().is_some() {
        return None;
    }
    let old_version = signed_bundle_version(&backup)?;
    newer(current_version, &old_version).then(|| legacy.to_path_buf())
}

#[cfg(target_os = "macos")]
fn rename_and_relaunch(
    legacy: &Path,
    named: &Path,
    launch: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let before = match fs::symlink_metadata(legacy) {
        Ok(info) if info.is_dir() => info,
        _ => return Ok(false),
    };
    if let Err(error) = rename_exclusive(legacy, named) {
        // Existing destination, read-only volume and denied writes all leave
        // the current app able to start under its existing name.
        eprintln!("EarCode: keeping existing bundle name: {error}");
        return Ok(false);
    }
    if let Err(error) = launch(named) {
        let moved = fs::symlink_metadata(named).ok().is_some_and(|after| {
            after.is_dir() && (after.dev(), after.ino()) == (before.dev(), before.ino())
        });
        ensure!(
            moved,
            "EarCode launch failed after rename; bundle changed before rollback: {error}"
        );
        rename_exclusive(named, legacy).with_context(|| {
            format!("EarCode launch failed after rename ({error}); could not restore previous name")
        })?;
        eprintln!("EarCode: restored previous bundle name after relaunch dispatch failed: {error}");
        return Ok(false);
    }
    Ok(true)
}

/// Called before the native entry point connects to a worker. Older clients
/// install EARAI.app and relaunch under the old name; only that new launch has
/// permission to perform the naming migration. The update archive stays
/// EARAI.app, and the old application backup is never removed or altered here.
#[cfg(target_os = "macos")]
pub fn migrate_legacy_bundle_on_start(
    home: &Path,
    args: impl Iterator<Item = std::ffi::OsString>,
) -> Result<bool> {
    let Ok(exe) = std::env::current_exe() else {
        return Ok(false);
    };
    let Some(legacy) = legacy_bundle_to_migrate(&exe, env!("CARGO_PKG_VERSION")) else {
        return Ok(false);
    };
    let named = legacy.with_file_name(NAMED_BUNDLE);
    // A previously installed app already created this lock. Do not create
    // a profile for a freshly opened bundle, or move a running worker's app.
    let Ok(profile) = fs::OpenOptions::new()
        .write(true)
        .open(home.join(".session.lock"))
    else {
        return Ok(false);
    };
    if profile.try_lock().is_err() {
        return Ok(false);
    }
    rename_and_relaunch(&legacy, &named, |renamed| {
        // The new worker must be able to obtain the very same profile lock.
        drop(profile);
        let args: Vec<_> = args
            .filter(|a| !a.to_str().is_some_and(|s| s.starts_with("-psn_")))
            .collect();
        let mut open = std::process::Command::new("/usr/bin/open");
        open.arg("-n").arg(renamed);
        if !args.is_empty() {
            open.arg("--args").args(args);
        }
        if open.status()?.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(
                "LaunchServices rejected the new bundle path",
            ))
        }
    })
}

#[cfg(all(test, target_os = "macos"))]
mod bundle_migration_tests {
    use super::*;
    use std::{cell::Cell, os::unix::fs::symlink};

    fn signed_fixture_bundle(path: &Path, version: &str, id: &str) -> Result<()> {
        fs::create_dir_all(path.join("Contents/MacOS"))?;
        fs::copy(std::env::current_exe()?, path.join("Contents/MacOS/earai"))?;
        fs::write(
            path.join("Contents/Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundleExecutable</key><string>earai</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
</dict></plist>"#
            ),
        )?;
        let status = std::process::Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-"])
            .arg(path)
            .output()?;
        ensure!(status.status.success(), "{:?}", status);
        Ok(())
    }

    #[test]
    fn native_eligibility_requires_an_unambiguous_older_signed_backup() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let legacy = temp.path().join(LEGACY_BUNDLE);
        let backup = temp
            .path()
            .join("EARAI.app.old-8c3022c6-1a2c-4c5d-92d5-2023a2a558c0.app");
        let executable = legacy.join("Contents/MacOS/earai");
        signed_fixture_bundle(&legacy, "0.3.4", MACOS_BUNDLE_ID)?;
        assert!(legacy_bundle_to_migrate(&executable, "0.3.4").is_none());
        signed_fixture_bundle(&backup, "0.3.3", MACOS_BUNDLE_ID)?;
        assert_eq!(
            legacy_bundle_to_migrate(&executable, "0.3.4").as_deref(),
            Some(legacy.as_path())
        );
        assert!(legacy_bundle_to_migrate(&executable, "0.3.5").is_none());
        assert!(legacy_bundle_to_migrate(&executable, "0.3.3").is_none());
        let ambiguous = temp
            .path()
            .join("EARAI.app.old-9e4acd7a-9bea-41f9-a17d-6d05a996af26.app");
        fs::create_dir(&ambiguous)?;
        assert!(legacy_bundle_to_migrate(&executable, "0.3.4").is_none());
        fs::remove_dir(ambiguous)?;
        let plist = backup.join("Contents/Info.plist");
        let original = fs::read_to_string(&plist)?;
        fs::write(&plist, original.replace("0.3.3", "0.3.2"))?;
        assert!(legacy_bundle_to_migrate(&executable, "0.3.4").is_none());
        Ok(())
    }

    #[test]
    fn matches_only_the_existing_updaters_canonical_backup_names() {
        assert!(legacy_backup_name(
            "EARAI.app.old-8c3022c6-1a2c-4c5d-92d5-2023a2a558c0.app"
        ));
        for name in [
            "EARAI.app",
            "EarCode.app.old-8c3022c6-1a2c-4c5d-92d5-2023a2a558c0.app",
            "EARAI.app.old-8c3022c6-1a2c-1c5d-92d5-2023a2a558c0.app",
            "EARAI.app.old-8C3022C6-1a2c-4c5d-92d5-2023a2a558c0.app",
            "EARAI.app.old-8c3022c61a2c4c5d92d52023a2a558c0.app",
            "EARAI.app.old-8c3022c6-1a2c-4c5d-92d5-2023a2a558c0.app.evil",
        ] {
            assert!(!legacy_backup_name(name), "{name}");
        }
    }

    #[test]
    fn rename_never_overwrites_an_existing_bundle_file_or_symlink() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let legacy = temp.path().join(LEGACY_BUNDLE);
        let named = temp.path().join(NAMED_BUNDLE);
        fs::create_dir(&legacy)?;
        fs::write(legacy.join("new-version"), "new")?;

        fs::create_dir(&named)?;
        fs::write(named.join("unrelated"), "unchanged")?;
        assert!(!rename_and_relaunch(&legacy, &named, |_| panic!(
            "unexpected launch"
        ))?);
        assert_eq!(fs::read_to_string(named.join("unrelated"))?, "unchanged");

        fs::remove_file(named.join("unrelated"))?;
        fs::remove_dir(&named)?;
        fs::write(&named, "existing file")?;
        assert!(!rename_and_relaunch(&legacy, &named, |_| panic!(
            "unexpected launch"
        ))?);
        assert_eq!(fs::read_to_string(&named)?, "existing file");

        fs::remove_file(&named)?;
        symlink(temp.path().join("missing"), &named)?;
        assert!(!rename_and_relaunch(&legacy, &named, |_| panic!(
            "unexpected launch"
        ))?);
        assert!(fs::symlink_metadata(&named)?.is_symlink());
        assert_eq!(fs::read_to_string(legacy.join("new-version"))?, "new");
        Ok(())
    }

    #[test]
    fn successful_rename_preserves_data_and_old_backup() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let legacy = temp.path().join(LEGACY_BUNDLE);
        let named = temp.path().join(NAMED_BUNDLE);
        let backup = temp
            .path()
            .join("EARAI.app.old-8c3022c6-1a2c-4c5d-92d5-2023a2a558c0.app");
        fs::create_dir(&legacy)?;
        fs::create_dir(&backup)?;
        fs::write(legacy.join("new-version"), "new")?;
        fs::write(backup.join("previous-version"), "old")?;
        let launched = Cell::new(false);
        assert!(rename_and_relaunch(&legacy, &named, |target| {
            assert_eq!(target, named);
            assert!(!legacy.exists());
            assert_eq!(fs::read_to_string(target.join("new-version"))?, "new");
            launched.set(true);
            Ok(())
        })?);
        assert!(launched.get());
        assert_eq!(fs::read_to_string(backup.join("previous-version"))?, "old");
        Ok(())
    }

    #[test]
    fn failed_dispatch_restores_name_without_touching_backup() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let legacy = temp.path().join(LEGACY_BUNDLE);
        let named = temp.path().join(NAMED_BUNDLE);
        fs::create_dir(&legacy)?;
        fs::write(legacy.join("new-version"), "new")?;
        assert!(!rename_and_relaunch(&legacy, &named, |_| {
            Err(std::io::Error::other("fixture dispatch failure"))
        })?);
        assert_eq!(fs::read_to_string(legacy.join("new-version"))?, "new");
        assert!(!named.exists());
        Ok(())
    }

    #[test]
    fn failed_dispatch_does_not_overwrite_a_concurrent_new_legacy_path() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let legacy = temp.path().join(LEGACY_BUNDLE);
        let named = temp.path().join(NAMED_BUNDLE);
        fs::create_dir(&legacy)?;
        fs::write(legacy.join("new-version"), "new")?;
        let result = rename_and_relaunch(&legacy, &named, |_| {
            fs::write(&legacy, "other owner")?;
            Err(std::io::Error::other("fixture dispatch failure"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&legacy)?, "other owner");
        assert_eq!(fs::read_to_string(named.join("new-version"))?, "new");
        Ok(())
    }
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
    let new_app = dest.join("EARAI.app");
    ensure!(
        new_app.join("Contents/MacOS/earai").is_file() && !new_app.is_symlink(),
        "В пакете нет приложения"
    );
    ensure!(
        std::process::Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&new_app)
            .status()?
            .success(),
        "Application verification failed"
    );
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
        "{}.old-{}.app",
        bundle.file_name().unwrap_or_default().to_string_lossy(),
        uuid::Uuid::new_v4()
    ));
    // Put the candidate on the destination volume before the atomic swap.
    // The launch path always points to a complete, signed app.
    fs::rename(&new_app, &backup).context("Could not stage the update beside the application")?;
    if let Err(error) = exchange(&bundle, &backup) {
        let _ = fs::rename(&backup, &new_app);
        return Err(error).context("Cannot atomically replace the app. Original left in place.");
    }
    // Keep only the newest backup for manual rollback; prune older ones.
    if let Ok(entries) = fs::read_dir(bundle.parent().unwrap_or(&bundle)) {
        let prefix = format!(
            "{}.old-",
            bundle.file_name().unwrap_or_default().to_string_lossy()
        );
        let mut olds: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name().is_some_and(|n| {
                    let n = n.to_string_lossy();
                    n.starts_with(&prefix) && n.ends_with(".app")
                })
            })
            .collect();
        olds.sort_by_key(|p| {
            std::fs::metadata(p)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
        });
        for old in olds.iter().filter(|p| *p != &backup) {
            let _ = fs::remove_dir_all(old);
        }
    }
    // The old process owns the exclusive profile lock until it exits.
    // Pass paths as argv, never interpolate them into shell source.
    if let Err(e) = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open -n "$2""#,
            "earai-restart",
        ])
        .arg(std::process::id().to_string())
        .arg(&bundle)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        exchange(&bundle, &backup)?;
        let _ = fs::rename(&backup, &new_app);
        return Err(e.into());
    }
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
        if p.is_dir()
            && let Some(found) = find_binary(&p, depth - 1)
        {
            return Some(found);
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
    let tmp = exe.with_extension(format!("new-{}", uuid::Uuid::new_v4()));
    fs::copy(&new_bin, &tmp)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))?;
    }
    let backup = exe.with_extension(format!("previous-{}", uuid::Uuid::new_v4()));
    fs::hard_link(&exe, &backup)?;
    fs::rename(&tmp, &exe).context("Замена исполняемого файла не удалась")?;
    schedule_exit();
    Ok(format!(
        "Обновлено до {tag}. Перезапустите EarCode. Backup: {}",
        backup.display()
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn apply(_file: &Path, _tag: &str) -> Result<String> {
    bail!("Автообновление недоступно на этой платформе")
}

pub async fn install(expected: &str, channel: Option<&str>) -> Result<Value> {
    let current = env!("CARGO_PKG_VERSION");
    let rel = fetch_latest(current, channel_beta(current, channel))
        .await?
        .context("Нет доступной версии для установки")?;
    ensure!(
        rel.tag == expected,
        "Release changed. Check for updates again."
    );
    let (name, url) = pick_asset(&rel).context("Для этой платформы нет пакета обновления")?;
    let (_, sums_url) = rel
        .assets
        .iter()
        .find(|(n, _)| n == "SHA256SUMS")
        .context("В релизе нет SHA256SUMS")?
        .clone();
    let dir = tempfile::Builder::new().prefix("earai-update-").tempdir()?;
    let file = dir.path().join(&name);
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
    let sums = bounded_text(sums, 64 * 1024).await?;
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
    #[test]
    fn release_visibility_matrix() {
        assert!(!release_visible("v0.3.0-rc.2", true, false));
        assert!(release_visible("v0.3.0-rc.2", true, true));
        assert!(release_visible("v0.3.0", false, false));
        assert!(!release_visible("v0.3.0", true, false));
        assert!(!release_visible("junk", false, true));
    }
    #[test]
    fn stable_release_advances_rc22_and_rc23_without_reentering_beta() {
        for old in ["0.3.0-rc.22", "0.3.0-rc.23"] {
            assert!(beta_channel(old, None));
            assert!(newer("v0.3.1", old));
            assert!(!newer(old, "0.3.1"));
        }
        assert!(release_visible("v0.3.1", false, true));
        assert!(release_visible("v0.3.1", false, false));
        assert!(!beta_channel("0.3.1", None));
        assert!(beta_channel("0.3.1", Some("beta")));
        assert!(!beta_channel("0.3.1", Some("stable")));
    }

    #[test]
    fn beta_channel_matrix() {
        assert!(beta_channel("0.3.0-rc.11", None));
        assert!(!beta_channel("0.3.0", None));
        assert!(beta_channel("0.3.0", Some("beta")));
        assert!(!beta_channel("0.3.0-rc.11", Some("stable")));
        assert!(beta_channel("0.3.0-x", Some("bogus")));
    }
    use super::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn atomic_app_exchange_preserves_launch_path() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let current = dir.path().join("EarCode.app");
        let backup = dir.path().join("previous.app");
        fs::create_dir(&current)?;
        fs::write(current.join("old"), "old")?;
        assert!(exchange(&current, &backup).is_err());
        assert!(current.join("old").exists());
        fs::create_dir(&backup)?;
        fs::write(backup.join("new"), "new")?;
        exchange(&current, &backup)?;
        assert!(current.join("new").exists() && backup.join("old").exists());
        exchange(&current, &backup)?;
        assert!(current.join("old").exists());
        Ok(())
    }
    #[test]
    fn public_feed_accepts_only_project_tag_ids() -> Result<()> {
        let ids = "<id>tag:github.com,2008:Repository/1495501271/v0.3.0-rc.23</id>\n<id>tag:github.com,2008:Repository/1495501271/v0.3.0-rc.9</id>\n<id>tag:github.com,2008:Repository/42/v99.0.0</id>\n<id>tag:github.com,2008:Repository/1495501271/v99.0.0-rc/abc</id>";
        assert_eq!(
            feed_tag(ids, "0.3.0-rc.22")?.as_deref(),
            Some("v0.3.0-rc.23")
        );
        assert!(feed_tag(ids, "0.3.0-rc.23")?.is_none());
        assert!(feed_tag("<title>v9.0.0</title>", "0.1.0").is_err());
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires public GitHub and a supported release platform"]
    async fn public_beta_feed_contains_installable_build() -> Result<()> {
        let release = beta_feed("0.1.0").await?.context("missing release")?;
        assert!(installable(&release));
        Ok(())
    }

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
