// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is on the disk of the SDKs: whether a package is there and whole,
//! how much room things take and leave, and the lock that keeps two
//! `dukovo` from fetching at once.
//!
//! A package's folder is made beside its place and renamed into it. The file
//! [`WHOLE`] is written into it last and goes first when it is taken away: a
//! folder without that file is one that a fetch or a removal did not finish,
//! or one that was put there by hand, and counts as missing.

use std::fs::{self, File, TryLockError};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use app_build::kit::WHOLE;
use app_build::{Context, Error, Result};

/// The hash of the package in `folder`, if it is there and whole.
pub(crate) fn whole(folder: &Path) -> Option<String> {
    let text = fs::read_to_string(folder.join(WHOLE)).ok()?;
    let hash = text.trim();
    (hash.len() == 64).then(|| hash.to_string())
}

/// Marks the package in `folder`, which has all its files, as whole; `hash`
/// is its own. The files are on the disk before the mark is: a computer that
/// loses its power would else have the mark, and files without their bytes.
///
/// One call has the system write all it holds, since a package has thousands
/// of files and a call for each takes longer than fetching them. Windows has
/// such a call for administrators alone, so there only the mark is waited
/// for.
pub(crate) fn mark_whole(folder: &Path, hash: &str) -> Result<()> {
    let mark = folder.join(WHOLE);
    let write = || {
        #[cfg(target_os = "linux")]
        rustix::fs::syncfs(File::open(folder)?)?;
        #[cfg(all(unix, not(target_os = "linux")))]
        rustix::fs::sync();
        let mut file = File::create(&mark)?;
        file.write_all(hash.as_bytes())?;
        file.sync_all()
    };
    write().context(|| format!("writing {}", mark.display()))
}

/// Takes away the folder `path`, if it is there.
pub(crate) fn remove(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => {
            Err(Error::new(format!("removing {}: {why}", path.display())))
        }
        _ => Ok(()),
    }
}

/// Takes away the package in `folder`, if there is one. It loses its mark
/// before its files, so that one that is stopped half-way counts as missing.
pub(crate) fn remove_package(folder: &Path) -> Result<()> {
    let mark = folder.join(WHOLE);
    match fs::remove_file(&mark) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => {
            Err(Error::new(format!("removing {}: {why}", mark.display())))
        }
        _ => remove(folder),
    }
}

/// The bytes of every file below `path`, none for one that is not there.
/// Links are not followed, so that nothing outside counts.
pub(crate) fn size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
    if !meta.is_dir() {
        return meta.len();
    }
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    entries.map(|entry| size(&entry.path())).sum()
}

/// The folders in `folder`, by name, sorted: none when it is not there.
pub(crate) fn folders(folder: &Path) -> Vec<String> {
    names(folder, Path::is_dir)
}

/// The files in `folder`, by name, sorted.
pub(crate) fn files(folder: &Path) -> Vec<String> {
    names(folder, Path::is_file)
}

fn names(folder: &Path, takes: fn(&Path) -> bool) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<String> = entries
        .filter(|entry| takes(&entry.path()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// The lock on the data folder, held until it is dropped. When another
/// `dukovo` holds it, `waiting` is called once and this one waits.
///
/// # Errors
///
/// If the lock's file cannot be made or locked.
pub(crate) fn lock(data: &Path, waiting: impl FnOnce()) -> Result<File> {
    let path = data.join("lock");
    let locking = || format!("locking {}", path.display());
    fs::create_dir_all(data).context(|| format!("making {}", data.display()))?;
    let file =
        File::options().write(true).create(true).truncate(false).open(&path).context(locking)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            waiting();
            file.lock().context(locking)?;
        }
        Err(TryLockError::Error(why)) => return Err(why).context(locking),
    }
    Ok(file)
}

/// The nearest folder of `path` that is there.
fn existing(path: &Path) -> Option<PathBuf> {
    path.ancestors().find(|folder| folder.is_dir()).map(Path::to_path_buf)
}

/// Makes `file` a program that everybody may run, where a file says so.
pub(crate) fn let_run(file: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))?;
    }
    let _ = file;
    Ok(())
}

/// The bytes a person may still write below `path`, if the system says.
pub(crate) fn room(path: &Path) -> Option<u64> {
    room_at(&existing(path)?)
}

#[cfg(unix)]
fn room_at(folder: &Path) -> Option<u64> {
    let found = rustix::fs::statvfs(folder).ok()?;
    Some(found.f_bavail.saturating_mul(found.f_frsize))
}

/// Windows says it to a program that asks its own shell: the call that
/// gives it is not one Rust's standard library makes.
#[cfg(windows)]
fn room_at(folder: &Path) -> Option<u64> {
    let folder = folder.to_str()?.replace('\'', "''");
    let script = format!(
        "[System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot('{folder}')).AvailableFreeSpace"
    );
    let said = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .ok()?;
    String::from_utf8(said.stdout).ok()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_room_of_a_folder_that_is_not_there_yet_is_its_disks() {
        assert!(room(&std::env::temp_dir().join("not/there/yet")).is_some_and(|room| room > 0));
    }

    #[test]
    fn a_package_that_cannot_be_removed_whole_counts_as_missing() {
        let dir = std::env::temp_dir().join(format!("dukovo-half-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let held = dir.join("held");
        fs::create_dir_all(&held).unwrap();
        fs::write(held.join("file"), "").unwrap();
        assert_eq!(whole(&dir), None);
        mark_whole(&dir, &"a".repeat(64)).unwrap();
        assert!(whole(&dir).is_some());
        let may_write = |yes: bool| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = if yes { 0o755 } else { 0o555 };
                fs::set_permissions(&held, fs::Permissions::from_mode(mode)).unwrap();
            }
            let _ = yes;
        };
        may_write(false);
        // The computer's administrator removes it all the same.
        let removed = remove_package(&dir);
        assert_eq!(removed.is_ok(), !dir.exists());
        assert_eq!(whole(&dir), None);
        if dir.exists() {
            may_write(true);
            remove_package(&dir).unwrap();
        }
    }

    #[test]
    fn a_second_lock_waits_for_the_first() {
        let dir = std::env::temp_dir().join(format!("dukovo-lock-{}", std::process::id()));
        let first = lock(&dir, || panic!("nobody else holds it")).unwrap();
        let (sender, waited) = std::sync::mpsc::channel();
        let folder = dir.clone();
        let second = std::thread::spawn(move || {
            drop(lock(&folder, || sender.send(()).unwrap()).unwrap());
        });
        waited.recv().unwrap();
        drop(first);
        second.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
