// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What DukUI's file calls ask of the system (section 39.7 of the design):
//! a whole file written so that it is never left half written
//! ([`write_whole`]), the one table that says what an error of the
//! system's means to a person ([`FileErrorKind::of`]), and the content
//! type a file's name gives ([`content_type`]).

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions, Permissions};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Why a file call failed, as far as an app or a person can act on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FileErrorKind {
    /// No file has the name.
    NotFound,
    /// The grant does not cover it, or the system refused.
    Denied,
    /// The name is already taken.
    Exists,
    /// The disk, or the person's quota, is full.
    Full,
    /// Its drive was removed, or its network folder went away.
    Gone,
    /// It is larger than a call takes.
    TooLarge,
    /// The disk could not read it.
    Damaged,
    /// Anything else.
    Other,
}

impl FileErrorKind {
    /// What `error` means: by the kernel's code where it has one, else by
    /// its `io::ErrorKind`.
    #[must_use]
    pub fn of(error: &io::Error) -> FileErrorKind {
        match error.raw_os_error() {
            Some(libc::ENOENT | libc::ENOTDIR) => FileErrorKind::NotFound,
            Some(libc::EACCES | libc::EPERM | libc::EROFS) => FileErrorKind::Denied,
            Some(libc::EEXIST | libc::ENOTEMPTY) => FileErrorKind::Exists,
            Some(libc::ENOSPC | libc::EDQUOT) => FileErrorKind::Full,
            Some(libc::ENODEV | libc::ENXIO | libc::ESTALE | libc::ENOTCONN) => FileErrorKind::Gone,
            Some(libc::EFBIG) => FileErrorKind::TooLarge,
            Some(libc::EIO) => FileErrorKind::Damaged,
            Some(_) => FileErrorKind::Other,
            None => match error.kind() {
                io::ErrorKind::NotFound => FileErrorKind::NotFound,
                io::ErrorKind::PermissionDenied => FileErrorKind::Denied,
                io::ErrorKind::AlreadyExists => FileErrorKind::Exists,
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => FileErrorKind::Full,
                io::ErrorKind::FileTooLarge => FileErrorKind::TooLarge,
                _ => FileErrorKind::Other,
            },
        }
    }
}

/// The content types the shared kinds of file are told by, with the
/// extensions that name each.
const TYPES: &[(&str, &[&str])] = &[
    ("text/plain", &["txt", "text", "log", "ini", "conf"]),
    ("text/markdown", &["md", "markdown"]),
    ("text/html", &["html", "htm", "xhtml"]),
    ("text/csv", &["csv"]),
    ("text/vtt", &["vtt", "srt"]),
    ("application/json", &["json"]),
    ("application/pdf", &["pdf"]),
    ("image/png", &["png"]),
    ("image/jpeg", &["jpg", "jpeg", "jpe"]),
    ("image/gif", &["gif"]),
    ("image/webp", &["webp"]),
    ("image/svg+xml", &["svg"]),
    ("image/avif", &["avif"]),
    ("image/heic", &["heic", "heif"]),
    ("image/bmp", &["bmp"]),
    ("image/tiff", &["tif", "tiff"]),
    ("video/mp4", &["mp4", "m4v"]),
    ("video/webm", &["webm"]),
    ("video/x-matroska", &["mkv"]),
    ("video/quicktime", &["mov"]),
    ("video/x-msvideo", &["avi"]),
    ("audio/mpeg", &["mp3"]),
    ("audio/flac", &["flac"]),
    ("audio/ogg", &["ogg", "oga", "opus"]),
    ("audio/mp4", &["m4a", "aac"]),
    ("audio/wav", &["wav"]),
];

/// Whether some extension names the content type `content`.
#[must_use]
pub fn names_content_type(content: &str) -> bool {
    TYPES.iter().any(|(known, _)| *known == content)
}

/// The content type the extension of `name` gives, whatever its case; only
/// the last extension counts.
#[must_use]
pub fn content_type(name: &OsStr) -> Option<&'static str> {
    let extension = Path::new(name).extension()?.to_str()?;
    TYPES
        .iter()
        .find(|(_, extensions)| {
            extensions.iter().any(|known| known.eq_ignore_ascii_case(extension))
        })
        .map(|(content, _)| *content)
}

/// The extensions of the content types that `asked` says it takes, by which
/// a program that knows files by their names shows those kinds.
pub fn extensions_of(asked: impl Fn(&'static str) -> bool) -> Vec<&'static str> {
    TYPES
        .iter()
        .filter(|(content, _)| asked(content))
        .flat_map(|(_, extensions)| extensions.iter().copied())
        .collect()
}

/// The longest name a filesystem takes, in bytes (`NAME_MAX`).
const NAME_MOST: usize = 255;

/// How many symbolic links a path is followed through, as Linux follows.
const LINKS_MOST: usize = 40;

/// Writes `bytes` as the whole of the file at `path`, so that a reader,
/// and the disk after a power cut, has either the old file or the new one.
///
/// The bytes go to a new, hidden copy in the file's folder, which is
/// synced, renamed into the file's place and made to last by syncing the
/// folder. The file's permission bits are kept, without set-user-ID and
/// set-group-ID, since the copy belongs to whoever writes it. A symbolic
/// link is followed to the file it names, so the link stays a link.
///
/// # Errors
///
/// The system's error of the step that failed. The old file is whole and
/// no copy is left behind, unless only the folder's sync failed, after
/// which the new file is in place.
pub fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, |copy, _| copy.write_all(bytes))
}

/// [`write_whole`], with the extended attribute `name` of the new file set
/// to `value` before the file is in place, so that the two are never seen
/// apart. A filesystem that keeps no attributes is written without it.
///
/// # Errors
///
/// As [`write_whole`].
pub fn write_whole_with(path: &Path, bytes: &[u8], name: &str, value: &[u8]) -> io::Result<()> {
    replace(path, |copy, made| {
        copy.write_all(bytes)?;
        match sysapi::fs::set_xattr(made, name, value) {
            Err(error) if !keeps_no_attributes(&error) => Err(error),
            _ => Ok(()),
        }
    })
}

/// The extended attribute `name` of the file at `path`: `Ok(None)` when it
/// has none, and an error of the kind `Unsupported` when its filesystem
/// keeps none.
///
/// # Errors
///
/// The system's.
pub fn attribute(path: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
    match sysapi::fs::xattr(path, name, sysapi::fs::Link::Follow) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.raw_os_error() == Some(libc::ENODATA) => Ok(None),
        Err(error) if keeps_no_attributes(&error) => Err(io::ErrorKind::Unsupported.into()),
        Err(error) => Err(error),
    }
}

fn keeps_no_attributes(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EOPNOTSUPP | libc::ENOSYS))
}

/// [`write_whole`], with the copy's content put in by `fill`, which gets
/// the copy and its path.
fn replace(path: &Path, fill: impl FnOnce(&mut File, &Path) -> io::Result<()>) -> io::Result<()> {
    let path = link_end(path)?;
    let name = path.file_name().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    let mode = match fs::metadata(&path) {
        Ok(old) if old.is_dir() => return Err(io::Error::from(io::ErrorKind::IsADirectory)),
        Ok(old) => Some(old.permissions().mode() & 0o1777),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let (copy, made) = create_beside(folder, name, mode.map_or(0o666, |_| 0o600))?;
    let written = fill_and_rename(copy, &made, &path, mode, fill);
    if written.is_err() {
        // The write's own error is the one to report; a copy that cannot
        // be removed is a hidden file and no more.
        let _ = fs::remove_file(&made);
    }
    written?;
    File::open(folder)?.sync_all()
}

fn fill_and_rename(
    mut copy: File,
    made: &Path,
    path: &Path,
    mode: Option<u32>,
    fill: impl FnOnce(&mut File, &Path) -> io::Result<()>,
) -> io::Result<()> {
    fill(&mut copy, made)?;
    if let Some(mode) = mode {
        // Set on the open file, so the umask takes no bit away.
        copy.set_permissions(Permissions::from_mode(mode))?;
    }
    copy.sync_all()?;
    fs::rename(made, path)
}

/// The file `path` names once every symbolic link at its end is followed.
/// The last link's target need not exist.
fn link_end(path: &Path) -> io::Result<PathBuf> {
    let mut path = path.to_path_buf();
    for _ in 0..LINKS_MOST {
        match fs::read_link(&path) {
            Ok(target) => {
                // A relative target is taken from the link's own folder.
                path = match path.parent() {
                    Some(folder) => folder.join(target),
                    None => target,
                };
            }
            // Not a link, or nothing is there.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::InvalidInput | io::ErrorKind::NotFound
                ) =>
            {
                return Ok(path);
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::from_raw_os_error(libc::ELOOP))
}

/// Makes a new hidden file `.NAME.XXXXXX` in `folder`, which no other
/// writer has: `create_new` refuses a name that is taken.
fn create_beside(folder: &Path, name: &OsStr, mode: u32) -> io::Result<(File, PathBuf)> {
    // A long name is cut, so that the dots and the suffix still fit.
    let name = name.as_bytes();
    let name = &name[..name.len().min(NAME_MOST - 8)];
    let random = RandomState::new();
    let mut taken = io::Error::from(io::ErrorKind::AlreadyExists);
    for attempt in 0..100_u32 {
        let suffix = format!(".{:06x}", random.hash_one(attempt) & 0x00ff_ffff);
        let hidden = [b".", name, suffix.as_bytes()].concat();
        let path = folder.join(OsString::from_vec(hidden));
        match OpenOptions::new().write(true).create_new(true).mode(mode).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => taken = error,
            Err(error) => return Err(error),
        }
    }
    Err(taken)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A folder of one test's own, removed when it ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            static MADE: AtomicU32 = AtomicU32::new(0);
            let number = MADE.fetch_add(1, Ordering::Relaxed);
            let name = format!("dukui-platform-files-{}-{number}", std::process::id());
            let path = std::env::temp_dir().join(name);
            fs::create_dir(&path).expect("a new folder");
            Folder(path)
        }

        fn names(&self) -> Vec<OsString> {
            let mut names: Vec<OsString> = fs::read_dir(&self.0)
                .expect("the folder reads")
                .map(|entry| entry.expect("an entry").file_name())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            // A test's leftovers in the temporary folder harm nothing.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_systems_codes_mean_what_a_person_can_act_on() {
        for (code, kind) in [
            (libc::ENOENT, FileErrorKind::NotFound),
            (libc::EACCES, FileErrorKind::Denied),
            (libc::EEXIST, FileErrorKind::Exists),
            (libc::ENOSPC, FileErrorKind::Full),
            (libc::EDQUOT, FileErrorKind::Full),
            (libc::ESTALE, FileErrorKind::Gone),
            (libc::EFBIG, FileErrorKind::TooLarge),
            (libc::EIO, FileErrorKind::Damaged),
            (libc::EINTR, FileErrorKind::Other),
        ] {
            assert_eq!(FileErrorKind::of(&io::Error::from_raw_os_error(code)), kind, "{code}");
        }
        let made = io::Error::from(io::ErrorKind::PermissionDenied);
        assert_eq!(FileErrorKind::of(&made), FileErrorKind::Denied);
    }

    #[test]
    fn a_names_last_extension_gives_its_content_type_in_any_case() {
        assert_eq!(content_type(OsStr::new("Trip.JPEG")), Some("image/jpeg"));
        assert_eq!(content_type(OsStr::new("notes.tar.md")), Some("text/markdown"));
        assert_eq!(content_type(OsStr::new("README")), None);
        assert_eq!(content_type(OsStr::new(".md")), None);
    }

    #[test]
    fn a_new_file_and_a_replaced_one_hold_the_bytes_and_leave_no_copy() {
        let folder = Folder::new();
        let file = folder.0.join("note.txt");
        write_whole(&file, b"one").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"one");
        write_whole(&file, b"two").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"two");
        assert_eq!(folder.names(), ["note.txt"]);
    }

    #[test]
    fn a_failed_write_leaves_the_old_file_whole_and_no_copy_behind() {
        let folder = Folder::new();
        let file = folder.0.join("note.txt");
        fs::write(&file, b"old").unwrap();
        let failed = replace(&file, |copy, _| {
            copy.write_all(b"half of the ne")?;
            Err(io::ErrorKind::StorageFull.into())
        });
        assert_eq!(failed.unwrap_err().kind(), io::ErrorKind::StorageFull);
        assert_eq!(fs::read(&file).unwrap(), b"old");
        assert_eq!(folder.names(), ["note.txt"]);
    }

    #[test]
    fn a_folder_in_the_files_place_is_refused_and_left_alone() {
        let folder = Folder::new();
        fs::create_dir(folder.0.join("taken")).unwrap();
        let failed = write_whole(&folder.0.join("taken"), b"bytes");
        assert_eq!(failed.unwrap_err().kind(), io::ErrorKind::IsADirectory);
        assert_eq!(folder.names(), ["taken"]);
    }

    #[test]
    fn a_link_stays_a_link_and_the_file_it_names_is_written() {
        let folder = Folder::new();
        fs::create_dir(folder.0.join("kept")).unwrap();
        let file = folder.0.join("kept/note.txt");
        fs::write(&file, b"old").unwrap();
        symlink("kept/note.txt", folder.0.join("link")).unwrap();
        symlink("link", folder.0.join("link-to-link")).unwrap();
        write_whole(&folder.0.join("link-to-link"), b"new").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert!(folder.0.join("link").is_symlink());
        assert!(folder.0.join("link-to-link").is_symlink());
    }

    #[test]
    fn a_link_to_no_file_makes_the_file_it_names() {
        let folder = Folder::new();
        symlink("later.txt", folder.0.join("link")).unwrap();
        write_whole(&folder.0.join("link"), b"made").unwrap();
        assert_eq!(fs::read(folder.0.join("later.txt")).unwrap(), b"made");
        assert!(folder.0.join("link").is_symlink());
    }

    #[test]
    fn links_that_lead_back_to_each_other_are_an_error() {
        let folder = Folder::new();
        symlink("b", folder.0.join("a")).unwrap();
        symlink("a", folder.0.join("b")).unwrap();
        let failed = write_whole(&folder.0.join("a"), b"bytes");
        assert_eq!(failed.unwrap_err().raw_os_error(), Some(libc::ELOOP));
    }

    #[test]
    fn the_files_permission_bits_are_kept() {
        let folder = Folder::new();
        let file = folder.0.join("script");
        fs::write(&file, b"old").unwrap();
        for mode in [0o751, 0o600, 0o666] {
            fs::set_permissions(&file, Permissions::from_mode(mode)).unwrap();
            write_whole(&file, b"new").unwrap();
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o7777, mode);
        }
    }

    #[test]
    fn a_name_as_long_as_a_name_may_be_is_written() {
        let folder = Folder::new();
        let file = folder.0.join("n".repeat(NAME_MOST));
        write_whole(&file, b"long").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"long");
    }
}
