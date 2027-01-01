// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What DukUI's file calls ask of the system (section 39.7 of the design):
//! a whole file written so that it is never left half written
//! ([`write_whole`]), the one table that says what an error of the
//! system's means to a person ([`FileErrorKind::of`]), and the content
//! type a file's name gives ([`content_type`]).

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata};
use std::hash::{BuildHasher, DefaultHasher, Hasher, RandomState};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

// What a developer's macOS or Windows does its own way, where an app is
// previewed, has a file for each.
#[cfg_attr(not(any(target_os = "linux", target_os = "radix")), path = "files/elsewhere.rs")]
#[cfg_attr(any(target_os = "linux", target_os = "radix"), path = "files/here.rs")]
mod system;

/// Says why a file call failed, as far as an app or a person can act on it.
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
    /// A newer version of the app wrote it, and this one leaves it as it is.
    Newer,
    /// Anything else.
    Other,
}

impl FileErrorKind {
    /// What `error` means: by the kernel's code where it has one of
    /// Dukovo's or Linux's, else by its `io::ErrorKind`.
    #[must_use]
    pub fn of(error: &io::Error) -> FileErrorKind {
        if let Some(kind) = error.raw_os_error().and_then(system::kind_of) {
            return kind;
        }
        match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => FileErrorKind::NotFound,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                FileErrorKind::Denied
            }
            io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty => {
                FileErrorKind::Exists
            }
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => FileErrorKind::Full,
            io::ErrorKind::StaleNetworkFileHandle => FileErrorKind::Gone,
            io::ErrorKind::FileTooLarge => FileErrorKind::TooLarge,
            _ => FileErrorKind::Other,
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
/// set-group-ID, since the copy belongs to whoever writes it, and so is its
/// access list. A symbolic link is followed to the file it names, so the link
/// stays a link.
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
        match system::set_attribute(made, name, value) {
            Err(error) if error.kind() != io::ErrorKind::Unsupported => Err(error),
            _ => Ok(()),
        }
    })
}

/// What [`write_whole_unless`] did.
#[derive(Debug)]
pub enum Written {
    /// The new file is in place: what the system says of it there.
    Whole(Metadata),
    /// The new file is in place, but the disk did not say that it is there
    /// after a power cut.
    Unsure(Metadata, io::Error),
    /// The file was left as it is.
    Not,
}

/// [`write_whole`], with the content put in by `fill` and, once it is on the
/// disk, `stands` asked whether the file at `path` is still one to write
/// over: it is given what the system says of the file, or none where there is
/// no file. Little time is left after that for another program to change the
/// file unseen. `rename` then gives the copy, its first path, the name of the
/// file, its second.
///
/// What is said of the new file is what a look at `path` finds from then on.
/// If another program changed the file since it was put there, it is what the
/// new file was before, so that the next look finds the change.
///
/// # Errors
///
/// As [`write_whole`].
pub fn write_whole_unless(
    path: &Path,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
    stands: impl FnOnce(Option<&Metadata>) -> bool,
    rename: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<Written> {
    let (mut refused, mut put) = (false, None);
    let filled = |copy: &mut File, _: &Path| {
        fill(copy)?;
        copy.sync_all()?;
        put = Some(Content::of(copy)?);
        let there = match fs::metadata(path) {
            Ok(there) => Some(there),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        refused = !stands(there.as_ref());
        if refused {
            // An error takes the copy away and leaves the file.
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        Ok(())
    };
    let done = put_in_place(path, filled, rename);
    let found = || put.and_then(|put| put.found_at(path));
    match done {
        Ok((new, unsure)) => {
            let is_there = fs::metadata(path).ok().filter(|there| is_as(there, &new));
            // A drive may number the file anew with its name, or keep its
            // time in coarser steps, and a file service may have copied it.
            let new = is_there.or_else(found).unwrap_or(new);
            Ok(match unsure {
                None => Written::Whole(new),
                Some(error) => Written::Unsure(new, error),
            })
        }
        Err(_) if refused => Ok(Written::Not),
        // A file service puts the file in its place, and says then that the
        // disk did not take the last of it.
        Err(error) => match found() {
            Some(new) => Ok(Written::Unsure(new, error)),
            None => Err(error),
        },
    }
}

/// Whether the system says the same of two files.
fn is_as(one: &Metadata, other: &Metadata) -> bool {
    let content = |of: &Metadata| (of.len(), of.modified().ok());
    content(one) == content(other) && system::has_same_number(one, other)
}

/// What a file holds, as far as it takes to know it again.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Content {
    size: u64,
    digest: u64,
}

impl Content {
    /// How much of a file is read at a time.
    const PIECE: usize = 1 << 17;

    /// All that `file` holds, wherever it was read or written last.
    fn of(mut file: &File) -> io::Result<Content> {
        file.rewind()?;
        let (mut size, mut hasher) = (0, DefaultHasher::new());
        let mut piece = Vec::with_capacity(Content::PIECE);
        loop {
            piece.clear();
            // Whole pieces, however little of one the system gives at a time.
            file.take(Content::PIECE as u64).read_to_end(&mut piece)?;
            if piece.is_empty() {
                return Ok(Content { size, digest: hasher.finish() });
            }
            size += piece.len() as u64;
            hasher.write(&piece);
        }
    }

    /// What the system says of the file at `path`, if this is what it holds.
    fn found_at(self, path: &Path) -> Option<Metadata> {
        let there = fs::metadata(path).ok()?;
        // Opening something else than a file may wait for another program.
        if !there.is_file() || there.len() != self.size {
            return None;
        }
        let holds = Content::of(&File::open(path).ok()?).ok()?;
        // Another program may have written it as it was read.
        let is_still = fs::metadata(path).is_ok_and(|now| is_as(&now, &there));
        (holds == self && is_still).then_some(there)
    }
}

/// Writes `bytes` as the whole file at `path`, which its owner alone may read,
/// for another program that runs now: whoever opens it meanwhile has the old
/// file or the new one, but neither is made to last through a power cut. A
/// symbolic link at `path` is replaced.
///
/// # Errors
///
/// The system's error of the step that failed. The old file is whole then, and
/// no copy is left behind.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (folder, name) = place_of(path)?;
    let (mut copy, made) = create_beside(folder, name, true)?;
    let written = copy.write_all(bytes).and_then(|()| fs::rename(&made, path));
    if written.is_err() {
        // As in `replace`.
        let _ = fs::remove_file(&made);
    }
    written
}

/// How old a copy is that no writer still fills: a write takes seconds.
const LEFT_BEHIND: Duration = Duration::from_hours(1);

/// Removes the copies that programs which crashed while they wrote the file
/// at `path` left beside it. One of the last hour stays, since another program
/// may be writing it.
pub fn clear_left_behind(path: &Path) {
    let Ok((folder, name)) = place_of(path) else { return };
    let name = system::cut(name, NAME_MOST - 8);
    let begin = [b".", name.as_encoded_bytes(), b"."].concat();
    let is_copy = |name: &OsStr| {
        let end = name.as_encoded_bytes().strip_prefix(&begin[..]);
        end.is_some_and(|end| end.len() == 6 && end.iter().all(u8::is_ascii_hexdigit))
    };
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let written = entry.metadata().and_then(|copy| copy.modified());
        let age = written.ok().and_then(|written| written.elapsed().ok());
        if is_copy(&entry.file_name()) && age.is_some_and(|age| age > LEFT_BEHIND) {
            // One that stays takes some room and does no harm.
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// The extended attribute `name` of the file at `path`: `Ok(None)` when it
/// has none, and an error of the kind `Unsupported` when its filesystem
/// keeps none.
///
/// # Errors
///
/// The system's.
pub fn attribute(path: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
    system::attribute(path, name)
}

/// Has the names in `folder` last through a power cut.
///
/// # Errors
///
/// What the system says when it could not, but not of a disk that has no
/// way to, such as a network drive.
pub fn sync_folder(folder: &Path) -> io::Result<()> {
    system::sync_folder(folder)
}

/// The folder of the file at `path`, and its name there.
fn place_of(path: &Path) -> io::Result<(&Path, &OsStr)> {
    let name = path.file_name().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
    Ok((folder.unwrap_or(Path::new(".")), name))
}

/// [`write_whole`], with the copy's content put in by `fill`, which gets
/// the copy and its path.
fn replace(path: &Path, fill: impl FnOnce(&mut File, &Path) -> io::Result<()>) -> io::Result<()> {
    put_in_place(path, fill, |made, path| fs::rename(made, path))?.1.map_or(Ok(()), Err)
}

/// [`replace`], with the copy put in its place by `rename`. It gives what the
/// system said of the new file before that, and the error of the last step
/// alone apart: the new file is in place, and may be gone after a power cut.
fn put_in_place(
    path: &Path,
    fill: impl FnOnce(&mut File, &Path) -> io::Result<()>,
    rename: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<(Metadata, Option<io::Error>)> {
    let path = link_end(path)?;
    let (folder, name) = place_of(&path)?;
    let mode = match fs::metadata(&path) {
        Ok(old) if old.is_dir() => return Err(io::Error::from(io::ErrorKind::IsADirectory)),
        Ok(old) => Some(system::mode_of(&path, &old)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let (copy, made) = create_beside(folder, name, mode.is_some())?;
    let filled = fill_and_close(copy, &made, mode, fill);
    let written = filled.and_then(|new| rename(&made, &path).map(|()| new));
    if written.is_err() {
        // The write's own error is the one to report; a copy that cannot
        // be removed is a hidden file and no more.
        let _ = fs::remove_file(&made);
    }
    Ok((written?, sync_folder(folder).err()))
}

fn fill_and_close(
    mut copy: File,
    made: &Path,
    mode: Option<system::Mode>,
    fill: impl FnOnce(&mut File, &Path) -> io::Result<()>,
) -> io::Result<Metadata> {
    fill(&mut copy, made)?;
    if let Some(mode) = mode {
        // Set on the open file, so the umask takes no bit away.
        system::set_mode(&copy, &mode)?;
    }
    system::keep_time(&copy);
    copy.sync_all()?;
    copy.metadata()
}

/// The file `path` names once every symbolic link at its end is followed.
/// The last link's target need not exist.
fn link_end(path: &Path) -> io::Result<PathBuf> {
    let mut path = path.to_path_buf();
    for _ in 0..LINKS_MOST {
        // Windows' error for reading a link that is none has no kind of its
        // own, so what is there is asked first.
        match fs::symlink_metadata(&path) {
            Ok(there) if there.is_symlink() => {
                let target = fs::read_link(&path)?;
                // A relative target is taken from the link's own folder.
                path = match path.parent() {
                    Some(folder) => folder.join(target),
                    None => target,
                };
            }
            Ok(_) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(path),
            Err(error) => return Err(error),
        }
    }
    Err(system::too_many_links())
}

/// Makes a new hidden file `.NAME.XXXXXX` in `folder`, which no other
/// writer has: a name that is taken is refused. One that `replaces` a file
/// is its writer's alone until it has that file's permissions.
fn create_beside(folder: &Path, name: &OsStr, replaces: bool) -> io::Result<(File, PathBuf)> {
    // A long name is cut, so that the dots and the suffix still fit.
    let name = system::cut(name, NAME_MOST - 8);
    let random = RandomState::new();
    let mut taken = io::Error::from(io::ErrorKind::AlreadyExists);
    for attempt in 0..100_u32 {
        let suffix = format!(".{:06x}", random.hash_one(attempt) & 0x00ff_ffff);
        let hidden: OsString = [OsStr::new("."), &name, OsStr::new(&suffix)].into_iter().collect();
        let path = folder.join(hidden);
        match system::create_new(&path, replaces) {
            Ok(file) => return Ok((file, path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => taken = error,
            Err(error) => return Err(error),
        }
    }
    Err(taken)
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, chown, symlink};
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
        // Where the system's codes are not Linux's, their kinds say the same.
        for (code, by_code) in [(libc::ENOENT, "ENOENT"), (libc::EROFS, "EROFS")] {
            let error = io::Error::from_raw_os_error(code);
            let made = io::Error::from(error.kind());
            assert_eq!(FileErrorKind::of(&made), FileErrorKind::of(&error), "{by_code}");
        }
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
    fn a_file_that_does_not_stand_is_left_and_one_that_does_is_told_of() {
        let folder = Folder::new();
        let file = folder.0.join("note.txt");
        fs::write(&file, b"theirs").unwrap();
        let fill = |copy: &mut File| copy.write_all(b"mine");
        let rename = |made: &Path, path: &Path| fs::rename(made, path);
        let left = write_whole_unless(&file, fill, |there| there.is_none(), rename).unwrap();
        assert!(matches!(left, Written::Not));
        assert_eq!(fs::read(&file).unwrap(), b"theirs");
        assert_eq!(folder.names(), ["note.txt"]);
        let size = |there: Option<&Metadata>| there.map(Metadata::len);
        let done = write_whole_unless(&file, fill, |there| size(there) == Some(6), rename);
        let Written::Whole(new) = done.unwrap() else { panic!("it stands") };
        let there = fs::metadata(&file).unwrap();
        assert_eq!((new.len(), new.modified().unwrap()), (4, there.modified().unwrap()));
        let full = |_: &mut File| Err(io::Error::from(io::ErrorKind::StorageFull));
        let failed = write_whole_unless(&file, full, |_| true, rename).unwrap_err();
        assert_eq!(failed.kind(), io::ErrorKind::StorageFull);
        assert_eq!(fs::read(&file).unwrap(), b"mine");
    }

    /// Writes "mine" to `file`, where `rename` gives it its name.
    fn put(
        file: &Path,
        rename: impl FnOnce(&Path, &Path) -> io::Result<()>,
    ) -> io::Result<Written> {
        write_whole_unless(file, |copy| copy.write_all(b"mine"), |_| true, rename)
    }

    /// Whether `said` is what a look at `file` finds.
    fn is_there(said: &Metadata, file: &Path) -> bool {
        is_as(said, &fs::metadata(file).unwrap())
    }

    /// Copies as a file service does that keeps the time in long steps.
    fn copied(made: &Path, file: &Path) -> io::Result<()> {
        fs::copy(made, file)?;
        File::options().write(true).open(file)?.set_modified(std::time::UNIX_EPOCH)?;
        fs::remove_file(made)
    }

    #[test]
    fn a_new_file_keeps_the_group_of_the_old_one() {
        let folder = Folder::new();
        let path = folder.0.join("shared");
        fs::write(&path, "old").expect("the file is written");
        fs::set_permissions(&path, Permissions::from_mode(0o660)).expect("its owner may");
        // Only the administrator may choose any group.
        if chown(&path, None, Some(4321)).is_err() {
            return;
        }
        write_whole(&path, b"new").expect("the file is written");
        let new = fs::metadata(&path).expect("the file is there");
        assert_eq!((new.gid(), new.permissions().mode() & 0o777), (4321, 0o660));
    }

    #[test]
    fn a_new_file_has_the_access_list_of_the_old_one_and_gives_its_group_no_more() {
        /// An access list as the kernel says it: its version, and of each
        /// entry whom it is for, what they may do and their number.
        fn list(entries: &[(u16, u16, u32)]) -> Vec<u8> {
            let entry = |(tag, may, id): &(u16, u16, u32)| {
                [&tag.to_le_bytes()[..], &may.to_le_bytes(), &id.to_le_bytes()].concat()
            };
            [2_u32.to_le_bytes().to_vec(), entries.iter().flat_map(entry).collect()].concat()
        }
        const LIST: &str = "system.posix_acl_access";
        const NOBODY: u32 = u32::MAX;
        let folder = Folder::new();
        let path = folder.0.join("shared");
        fs::write(&path, "old").unwrap();
        // The owner and the person 1001 read and write it, the group and
        // everyone else do nothing with it.
        let theirs =
            list(&[(1, 6, NOBODY), (2, 6, 1001), (4, 0, NOBODY), (16, 6, NOBODY), (32, 0, NOBODY)]);
        match system::set_attribute(&path, LIST, &theirs) {
            Err(error) if error.kind() == io::ErrorKind::Unsupported => return,
            set => set.unwrap(),
        }
        let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(), 0o660, "what anyone in the list may do at the most");
        write_whole(&path, b"new").unwrap();
        assert_eq!((attribute(&path, LIST).unwrap(), mode()), (Some(theirs), 0o660));

        // Where the list cannot be kept, the group does what everyone may.
        let mut kept = system::mode_of(&path, &fs::metadata(&path).unwrap()).unwrap();
        kept.garble_list();
        let bare = folder.0.join("bare");
        system::set_mode(&File::create(&bare).unwrap(), &kept).unwrap();
        assert_eq!(fs::metadata(&bare).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_file_that_is_another_in_its_place_is_told_as_it_is_there() {
        let folder = Folder::new();
        let file = folder.0.join("note.txt");
        let Written::Whole(new) = put(&file, copied).unwrap() else { panic!("it is there") };
        assert!(is_there(&new, &file));
        assert_eq!(folder.names(), ["note.txt"]);

        // It is there, though the last step went wrong.
        let refused = |made: &Path, file: &Path| {
            copied(made, file)?;
            Err(io::Error::from_raw_os_error(libc::EIO))
        };
        let Written::Unsure(new, why) = put(&file, refused).unwrap() else { panic!("it is there") };
        assert!(is_there(&new, &file) && why.raw_os_error() == Some(libc::EIO));

        // It is not, and the file is as it was.
        fs::write(&file, b"theirs").unwrap();
        let failed = put(&file, |_, _| Err(io::Error::from_raw_os_error(libc::EIO)));
        assert_eq!(failed.unwrap_err().raw_os_error(), Some(libc::EIO));
        assert_eq!(fs::read(&file).unwrap(), b"theirs");
        assert_eq!(folder.names(), ["note.txt"]);
    }

    /// What another program does to a file.
    type Theirs = fn(&Path) -> io::Result<()>;

    #[test]
    fn what_another_program_does_to_the_new_file_at_once_is_found_by_the_next_look() {
        let folder = Folder::new();
        let file = folder.0.join("note.txt");
        let written = |file: &Path| fs::write(file, b"ours");
        let replaced = |file: &Path| {
            fs::write(file.with_extension("new"), b"ours")?;
            fs::rename(file.with_extension("new"), file)
        };
        let ways: [(&str, Theirs); 2] = [("written", written), ("replaced", replaced)];
        for (way, theirs) in ways {
            let rename = |made: &Path, file: &Path| {
                fs::rename(made, file)?;
                // Later than the finest step of a disk's times.
                std::thread::sleep(std::time::Duration::from_millis(20));
                theirs(file)
            };
            let Written::Whole(new) = put(&file, rename).unwrap() else { panic!("it was there") };
            assert!(!is_there(&new, &file), "{way}");
        }
    }

    #[test]
    fn what_a_crash_left_beside_a_file_goes_and_nothing_else_does() {
        let folder = Folder::new();
        let names = [".note.txt.00ab3f", ".note.txt.00ab40", ".note.txt.backup", ".other.00ab3f"];
        for name in names {
            let made = File::create(folder.0.join(name)).unwrap();
            let long_ago = std::time::SystemTime::now() - 2 * LEFT_BEHIND;
            // The second one is as another program writes it at this moment.
            made.set_modified(if name == names[1] { long_ago + 2 * LEFT_BEHIND } else { long_ago })
                .unwrap();
        }
        clear_left_behind(&folder.0.join("note.txt"));
        assert_eq!(folder.names(), &names[1..]);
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
    fn a_private_file_is_its_owners_alone_and_whole() {
        let folder = Folder::new();
        let file = folder.0.join("recording.jsonl");
        fs::write(&file, b"old").unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
        // Whoever reads the old one still has the whole of it.
        let mut old = File::open(&file).unwrap();
        write_private(&file, b"new").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(io::read_to_string(&mut old).unwrap(), "old");

        fs::create_dir(folder.0.join("taken")).unwrap();
        write_private(&folder.0.join("taken"), b"bytes").unwrap_err();
        assert_eq!(folder.names(), ["recording.jsonl", "taken"], "no copy is left");
    }

    #[test]
    fn a_name_as_long_as_a_name_may_be_is_written() {
        let folder = Folder::new();
        let file = folder.0.join("n".repeat(NAME_MOST));
        write_whole(&file, b"long").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"long");
    }
}
