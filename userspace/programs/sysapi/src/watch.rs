// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Watching files and folders for changes, as a descriptor to poll
//! (inotify(7)). What it says is a hint to look again: a change may be
//! told twice, or for a name that has changed once more since.

use std::ffi::{CString, OsString};
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;

use crate::checked;
use crate::fd::read;

mod tree;

#[cfg(feature = "tokio")]
pub use tree::AsyncWatchTree;
pub use tree::{LONGEST, QUIET, WatchTree};

pub use crate::tree_change::TreeChange;

// SAFETY: these are the C library's functions as sys/inotify.h declares
// them, in glibc and in mlibc alike; the libc crate names them only for
// Linux.
unsafe extern "C" {
    fn inotify_init1(flags: libc::c_int) -> libc::c_int;
    fn inotify_add_watch(fd: libc::c_int, path: *const libc::c_char, mask: u32) -> libc::c_int;
    fn inotify_rm_watch(fd: libc::c_int, watch: libc::c_int) -> libc::c_int;
}

/// sys/inotify.h's changes, the ones used here.
const IN_MODIFY: u32 = 0x2;
const IN_ATTRIB: u32 = 0x4;
const IN_CLOSE_WRITE: u32 = 0x8;
const IN_MOVED_FROM: u32 = 0x40;
const IN_MOVED_TO: u32 = 0x80;
const IN_CREATE: u32 = 0x100;
const IN_DELETE: u32 = 0x200;
const IN_DELETE_SELF: u32 = 0x400;
const IN_MOVE_SELF: u32 = 0x800;
const IN_Q_OVERFLOW: u32 = 0x4000;
const IN_IGNORED: u32 = 0x8000;
/// Watch only a folder.
const IN_ONLYDIR: u32 = 0x100_0000;
/// Watch a symbolic link itself.
const IN_DONT_FOLLOW: u32 = 0x200_0000;

/// What changes of a file's: what it holds, its times and rights, and its
/// name.
const OF_FILE: u32 = IN_MODIFY | IN_ATTRIB | IN_CLOSE_WRITE | IN_DELETE_SELF | IN_MOVE_SELF;
/// What changes of a folder's: the names in it, and its own.
const OF_FOLDER: u32 =
    IN_MOVED_FROM | IN_MOVED_TO | IN_CREATE | IN_DELETE | IN_DELETE_SELF | IN_MOVE_SELF;
/// What changes of the files in a folder: what they hold, their times and
/// rights.
const OF_ITS_FILES: u32 = IN_MODIFY | IN_ATTRIB | IN_CLOSE_WRITE;

/// What becomes of a file or folder as such.
const OF_PLACE: u32 = IN_DELETE_SELF | IN_MOVE_SELF;

/// The bytes of a `struct inotify_event` before the name.
const HEADER: usize = 16;

/// The room for a read: many changes, and always one with the longest
/// name there is.
const ROOM: usize = 4096;

/// The most reads at once: as many as the 16,384 events take that the kernel
/// keeps for a watch, each with a name of up to 47 bytes.
const READS_MAX: usize = 256;

/// Files and folders that are watched.
#[derive(Debug)]
pub struct Watch {
    fd: OwnedFd,
}

/// Which of a [`Watch`]'s files or folders a change is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Watched(libc::c_int);

/// A change to what is watched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Changed {
    /// The file holds something else.
    Written(Watched),
    /// The file, or the name in the folder: made, taken away, moved, put
    /// in another's place, or given other times or rights.
    Of(Watched, Option<OsString>),
    /// What was watched is gone, and its watch with it.
    Ended(Watched),
    /// So many changes came that some were not told: any may have
    /// changed.
    Any,
}

impl Watch {
    /// A watch of nothing yet.
    ///
    /// # Errors
    ///
    /// When no descriptor is free, or the person has too many watches.
    pub fn new() -> io::Result<Watch> {
        // SAFETY: inotify_init1 takes a number. Its IN_CLOEXEC and
        // IN_NONBLOCK are the flags of open(2).
        let fd = checked(unsafe { inotify_init1(libc::O_CLOEXEC | libc::O_NONBLOCK) })?;
        // SAFETY: the descriptor is new, and nothing else holds it.
        Ok(Watch { fd: unsafe { OwnedFd::from_raw_fd(fd) } })
    }

    /// Watches the file at `path`: writes to it, its times and rights, and
    /// its being moved or taken away. A symbolic link there is followed. A
    /// file another is renamed over ends its watch; watch its folder too to
    /// hear of the one in its place.
    ///
    /// # Errors
    ///
    /// When there is no such file, it cannot be read, or the person has
    /// too many watches.
    pub fn file(&self, path: &Path) -> io::Result<Watched> {
        self.add(path, OF_FILE)
    }

    /// Watches the names in the folder at `path`: made, taken away and
    /// moved, a symbolic link among them, but not writes to its files.
    ///
    /// # Errors
    ///
    /// As [`Watch::file`], and when `path` is no folder.
    pub fn folder(&self, path: &Path) -> io::Result<Watched> {
        self.add(path, OF_FOLDER | IN_ONLYDIR)
    }

    /// Watches the names in the folder at `path` as [`Watch::folder`] does,
    /// and what is written to the files in it, their times and rights, but
    /// not what is in the folders in it. A file that is written is told with
    /// its name, as [`Changed::Of`]. One that a program writes to all the
    /// time tells of itself all the time, so whoever watches takes the
    /// changes in turns.
    ///
    /// # Errors
    ///
    /// As [`Watch::folder`].
    pub fn folder_and_files(&self, path: &Path) -> io::Result<Watched> {
        self.add(path, OF_FOLDER | OF_ITS_FILES | IN_ONLYDIR)
    }

    /// Watches the names in the folder at `path` as [`Watch::folder`] does,
    /// and tells of a file in it once a program that wrote to it is done,
    /// and of new times and rights: for one who reads the files again. A
    /// file that a program keeps open, as a log, tells nothing of what is
    /// written to it. A link to a folder is no folder here.
    ///
    /// # Errors
    ///
    /// As [`Watch::folder`].
    pub fn folder_and_written_files(&self, path: &Path) -> io::Result<Watched> {
        self.add(path, OF_FOLDER | IN_CLOSE_WRITE | IN_ATTRIB | IN_ONLYDIR | IN_DONT_FOLLOW)
    }

    /// Watches what is at `path` itself, a symbolic link and not what it
    /// names.
    ///
    /// # Errors
    ///
    /// As [`Watch::file`].
    pub fn link(&self, path: &Path) -> io::Result<Watched> {
        self.add(path, OF_FILE | IN_DONT_FOLLOW)
    }

    /// Watches the file or folder at `path` for being moved or taken away
    /// itself, and for nothing that it holds: a folder on the way to a file
    /// that matters.
    ///
    /// # Errors
    ///
    /// As [`Watch::file`].
    pub fn place(&self, path: &Path) -> io::Result<Watched> {
        self.add(path, OF_PLACE)
    }

    fn add(&self, path: &Path, mask: u32) -> io::Result<Watched> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: `path` ends in a NUL and lives through the call, which
        // reads it.
        let watch = unsafe { inotify_add_watch(self.fd.as_raw_fd(), path.as_ptr(), mask) };
        checked(watch).map(Watched)
    }

    /// Stops watching `watched`. One that ended by itself is no error.
    pub fn stop(&self, watched: Watched) {
        // SAFETY: inotify_rm_watch takes numbers; one that names no watch
        // fails, and changes nothing.
        let _ = unsafe { inotify_rm_watch(self.fd.as_raw_fd(), watched.0) };
    }

    /// The changes since it was last asked, in their order, none where
    /// nothing changed. Never waits. While programs change files faster than
    /// this reads, it gives what there is so far, and its descriptor still has
    /// some to read.
    ///
    /// # Errors
    ///
    /// What read(2) fails with.
    pub fn changes(&self) -> io::Result<Vec<Changed>> {
        let mut found = Vec::new();
        let mut room = [0; ROOM];
        for _ in 0..READS_MAX {
            match read(self.fd.as_fd(), &mut room) {
                Ok(count) => parse(&room[..count], &mut found),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => return Err(error),
            }
        }
        Ok(found)
    }
}

impl AsFd for Watch {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

impl AsRawFd for Watch {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

/// A [`Watch`] a task of tokio's runtime waits on.
#[cfg(feature = "tokio")]
#[derive(Debug)]
pub struct AsyncWatch {
    watch: Watch,
    /// A copy of its descriptor, as one of tokio's pipes: tokio's AsyncFd
    /// waits on Radix for one event only. mio's poll(2) takes the interest
    /// away once it is told, and only mio's own sources ask for it again.
    ready: tokio::net::unix::pipe::Receiver,
}

#[cfg(feature = "tokio")]
impl AsyncWatch {
    /// `watch`, for the runtime this runs in.
    ///
    /// # Errors
    ///
    /// When no descriptor is free, or the runtime cannot wait for it.
    ///
    /// # Panics
    ///
    /// Outside a runtime.
    pub fn new(watch: Watch) -> io::Result<AsyncWatch> {
        let copy = watch.fd.try_clone()?;
        let ready = tokio::net::unix::pipe::Receiver::from_owned_fd_unchecked(copy)?;
        Ok(AsyncWatch { watch, ready })
    }

    /// The watch, to change what it watches.
    pub fn watch(&self) -> &Watch {
        &self.watch
    }

    /// Waits for changes, and gives them. Dropped while it waits, it loses
    /// none.
    ///
    /// # Errors
    ///
    /// As [`Watch::changes`].
    pub async fn changes(&self) -> io::Result<Vec<Changed>> {
        // With nothing to give, the pipe is told so, and waits again.
        let taken = || match self.watch.changes()? {
            changes if changes.is_empty() => Err(io::ErrorKind::WouldBlock.into()),
            changes => Ok(changes),
        };
        loop {
            self.ready.readable().await?;
            match self.ready.try_io(taken) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                changes => return changes,
            }
        }
    }
}

/// Adds the changes in `bytes`, whole `struct inotify_event`s, to `found`,
/// one that says again what the last said left out.
fn parse(mut bytes: &[u8], found: &mut Vec<Changed>) {
    while let Some((header, rest)) = bytes.split_at_checked(HEADER) {
        let field = |at: usize| {
            let four = [header[at], header[at + 1], header[at + 2], header[at + 3]];
            u32::from_ne_bytes(four)
        };
        let (watch, mask, length) = (Watched(field(0).cast_signed()), field(4), field(12));
        let Some((name, rest)) =
            usize::try_from(length).ok().and_then(|at| rest.split_at_checked(at))
        else {
            return;
        };
        bytes = rest;
        let changed = if mask & IN_Q_OVERFLOW != 0 {
            Changed::Any
        } else if mask & IN_IGNORED != 0 {
            Changed::Ended(watch)
        } else {
            // Padded with NULs to a whole number of events.
            let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
            let name = (!name.is_empty()).then(|| OsString::from_vec(name.to_vec()));
            if name.is_none() && mask & IN_MODIFY != 0 {
                Changed::Written(watch)
            } else {
                Changed::Of(watch, name)
            }
        };
        if found.last() != Some(&changed) {
            found.push(changed);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;
    #[cfg(feature = "tokio")]
    use std::time::Duration;

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("watch-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn of(watched: Watched, name: &str) -> Changed {
        Changed::Of(watched, Some(name.into()))
    }

    #[test]
    fn a_folder_tells_of_each_name_made_moved_and_taken_away() {
        let folder = Folder::new("names");
        let watch = Watch::new().unwrap();
        let watched = watch.folder(&folder.0).unwrap();
        assert_eq!(watch.changes().unwrap(), []);
        fs::write(folder.0.join("plans"), "one").unwrap();
        assert_eq!(watch.changes().unwrap(), [of(watched, "plans")]);
        fs::rename(folder.0.join("plans"), folder.0.join("notes")).unwrap();
        assert_eq!(watch.changes().unwrap(), [of(watched, "plans"), of(watched, "notes")]);
        fs::remove_file(folder.0.join("notes")).unwrap();
        assert_eq!(watch.changes().unwrap(), [of(watched, "notes")]);
    }

    #[test]
    fn a_file_that_is_written_to_is_told_of_once_it_is_closed() {
        let folder = Folder::new("written");
        let path = folder.0.join("log");
        let mut log = fs::File::create(&path).unwrap();
        let watch = Watch::new().unwrap();
        let watched = watch.folder_and_written_files(&folder.0).unwrap();
        log.write_all(b"one").unwrap();
        assert_eq!(watch.changes().unwrap(), []);
        drop(log);
        assert_eq!(watch.changes().unwrap(), [of(watched, "log")]);
    }

    #[test]
    fn a_folder_with_its_files_tells_of_writes_and_new_rights() {
        let folder = Folder::new("files");
        let path = folder.0.join("plans");
        fs::write(&path, "one").unwrap();
        let (names, both) = (Watch::new().unwrap(), Watch::new().unwrap());
        names.folder(&folder.0).unwrap();
        let watched = both.folder_and_files(&folder.0).unwrap();
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b", two").unwrap();
        assert_eq!(both.changes().unwrap(), [of(watched, "plans")]);
        drop(file);
        assert_eq!(both.changes().unwrap(), [of(watched, "plans")]);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
        assert_eq!(both.changes().unwrap(), [of(watched, "plans")]);
        assert_eq!(names.changes().unwrap(), []);
        fs::remove_file(&path).unwrap();
        assert_eq!(both.changes().unwrap(), [of(watched, "plans")]);
        assert_eq!(names.changes().unwrap().len(), 1);
    }

    #[test]
    fn a_folder_with_its_files_tells_nothing_of_the_folders_in_it() {
        let folder = Folder::new("below");
        fs::write(folder.0.join("plans"), "one").unwrap();
        fs::create_dir(folder.0.join("below")).unwrap();
        let watch = Watch::new().unwrap();
        let watched = watch.folder_and_files(&folder.0).unwrap();
        fs::write(folder.0.join("plans"), "two").unwrap();
        assert_eq!(watch.changes().unwrap(), [of(watched, "plans")]);
        fs::write(folder.0.join("below/notes"), "one").unwrap();
        assert_eq!(watch.changes().unwrap(), []);
        fs::write(folder.0.join("notes"), "one").unwrap();
        assert_eq!(watch.changes().unwrap(), [of(watched, "notes")]);
    }

    #[test]
    fn a_folder_tells_of_a_link_replaced_by_a_rename() {
        let folder = Folder::new("link");
        symlink("Europe/Paris", folder.0.join("localtime")).unwrap();
        let watch = Watch::new().unwrap();
        let watched = watch.folder(&folder.0).unwrap();
        symlink("Asia/Tokyo", folder.0.join("next")).unwrap();
        fs::rename(folder.0.join("next"), folder.0.join("localtime")).unwrap();
        assert!(watch.changes().unwrap().contains(&of(watched, "localtime")));
    }

    #[test]
    fn a_file_tells_of_writes_and_of_its_end() {
        let folder = Folder::new("file");
        let path = folder.0.join("plans");
        fs::write(&path, "one").unwrap();
        let watch = Watch::new().unwrap();
        let watched = watch.file(&path).unwrap();
        fs::write(&path, "two").unwrap();
        let changes = watch.changes().unwrap();
        assert!(changes.contains(&Changed::Written(watched)), "{changes:?}");
        fs::remove_file(&path).unwrap();
        let changes = watch.changes().unwrap();
        assert_eq!(changes.last(), Some(&Changed::Ended(watched)), "{changes:?}");
    }

    #[test]
    fn a_place_tells_of_its_own_moves_and_not_of_what_is_in_it() {
        let folder = Folder::new("place");
        let (path, moved) = (folder.0.join("Trip"), folder.0.join("Trips"));
        fs::create_dir(&path).unwrap();
        let watch = Watch::new().unwrap();
        let watched = watch.place(&path).unwrap();
        fs::write(path.join("plans"), "one").unwrap();
        fs::remove_file(path.join("plans")).unwrap();
        assert_eq!(watch.changes().unwrap(), []);
        fs::rename(&path, &moved).unwrap();
        assert_eq!(watch.changes().unwrap(), [Changed::Of(watched, None)]);
        fs::remove_dir(&moved).unwrap();
        assert_eq!(watch.changes().unwrap().last(), Some(&Changed::Ended(watched)));
    }

    /// mio's poll(2), as on Radix, forgets a descriptor each time it tells
    /// of it: run this with `RUSTFLAGS="--cfg
    /// mio_unsupported_force_poll_poll"` to have it here too.
    #[cfg(feature = "tokio")]
    #[test]
    fn a_task_hears_one_change_after_another() {
        let folder = Folder::new("task");
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let watch = AsyncWatch::new(Watch::new().unwrap()).unwrap();
            let watched = watch.watch().folder(&folder.0).unwrap();
            for name in ["one", "two", "three"] {
                fs::write(folder.0.join(name), name).unwrap();
                let heard = tokio::time::timeout(Duration::from_secs(20), watch.changes()).await;
                assert_eq!(heard.expect("it is heard").unwrap(), [of(watched, name)]);
            }
        });
    }

    #[test]
    fn a_stopped_watch_says_that_it_ended_and_no_more() {
        let folder = Folder::new("stop");
        let watch = Watch::new().unwrap();
        let watched = watch.folder(&folder.0).unwrap();
        watch.stop(watched);
        assert_eq!(watch.changes().unwrap(), [Changed::Ended(watched)]);
        fs::write(folder.0.join("plans"), "one").unwrap();
        assert_eq!(watch.changes().unwrap(), []);
    }

    #[test]
    fn a_file_is_no_folder_and_a_missing_one_no_file() {
        let folder = Folder::new("wrong");
        let path = folder.0.join("plans");
        let watch = Watch::new().unwrap();
        assert_eq!(watch.file(&path).unwrap_err().kind(), io::ErrorKind::NotFound);
        fs::write(&path, "one").unwrap();
        assert_eq!(watch.folder(&path).unwrap_err().kind(), io::ErrorKind::NotADirectory);
    }

    #[test]
    fn an_overflow_says_that_anything_may_have_changed() {
        let mut event = (-1_i32).to_ne_bytes().to_vec();
        event.extend(IN_Q_OVERFLOW.to_ne_bytes());
        event.extend([0; 8]);
        let mut found = Vec::new();
        parse(&event, &mut found);
        assert_eq!(found, [Changed::Any]);
        // Half an event is none.
        parse(&event[..10], &mut found);
        assert_eq!(found, [Changed::Any]);
    }
}
