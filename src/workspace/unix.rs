//! Pin the parent directory of each project file. Never follow symbolic links
//! in a project component, including between the preflight and the actual IO.
use super::*;
use rustix::fs::{AtFlags, CWD, Mode, OFlags, linkat, mkdirat, openat, renameat, unlinkat};
use rustix::io::Errno;
use std::{ffi::OsStr, os::unix::fs::MetadataExt};
use uuid::Uuid;

const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

struct Entry<'a> {
    parent: fs::File,
    name: &'a OsStr,
}

impl<'a> Entry<'a> {
    fn locate(root: &Path, path: &'a Path, create: bool) -> Result<Self> {
        let relative = path.strip_prefix(root)?;
        let name = relative.file_name().context("Неверный путь")?;
        let mut dir = openat(CWD, root, DIRECTORY, Mode::empty())?;
        for component in relative.parent().context("Нет папки")?.components() {
            let Component::Normal(n) = component else {
                bail!("Неверный путь")
            };
            dir = match openat(&dir, n, DIRECTORY, Mode::empty()) {
                Err(Errno::NOENT) if create => {
                    match mkdirat(&dir, n, Mode::from_raw_mode(0o755)) {
                        Ok(()) | Err(Errno::EXIST) => (),
                        Err(e) => return Err(e.into()),
                    }
                    openat(&dir, n, DIRECTORY, Mode::empty())?
                }
                value => value?,
            };
        }
        Ok(Self {
            parent: dir.into(),
            name,
        })
    }
    fn file(&self) -> Result<Option<fs::File>> {
        match openat(
            &self.parent,
            self.name,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Err(Errno::NOENT) => Ok(None),
            Err(e) => Err(e.into()),
            Ok(fd) => {
                let file: fs::File = fd.into();
                let meta = file.metadata()?;
                ensure!(
                    meta.is_file() && meta.nlink() == 1,
                    "Ссылки и специальные файлы недоступны"
                );
                Ok(Some(file))
            }
        }
    }
}
pub(super) fn open(root: &Path, path: &Path) -> Result<fs::File> {
    Entry::locate(root, path, false)?
        .file()?
        .context("Не удалось открыть файл")
}
pub(super) fn commit(
    root: &Path,
    path: &Path,
    expected: Option<&String>,
    new: Option<&String>,
) -> Result<()> {
    let entry = Entry::locate(root, path, new.is_some() && expected.is_none())?;
    let dir = &entry.parent;
    let check = || -> Result<Option<fs::Metadata>> {
        let file = entry.file()?;
        let metadata = file.as_ref().map(|f| f.metadata()).transpose()?;
        let current = file.map(super::contents).transpose()?;
        ensure!(
            current.as_ref() == expected,
            "Файл изменился. Откройте его заново, чтобы не потерять правки."
        );
        Ok(metadata)
    };
    let Some(data) = new else {
        ensure!(check()?.is_some(), "Файл уже удалён");
        unlinkat(dir, entry.name, AtFlags::empty())?;
        return Ok(());
    };
    let tmp = format!(".earai-{}", Uuid::new_v4());
    let mut file: fs::File = openat(
        dir,
        tmp.as_str(),
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )?
    .into();
    let result = (|| -> Result<()> {
        file.write_all(data.as_bytes())?;
        file.sync_all()?;
        if let Some(meta) = check()? {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(meta.mode() & 0o777))?;
            renameat(dir, tmp.as_str(), dir, entry.name)?;
        } else {
            // A new file must never overwrite a competing create.
            linkat(dir, tmp.as_str(), dir, entry.name, AtFlags::empty())?;
            unlinkat(dir, tmp.as_str(), AtFlags::empty())?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = unlinkat(dir, tmp.as_str(), AtFlags::empty());
    }
    result
}
