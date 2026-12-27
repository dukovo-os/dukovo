// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The calls a job makes on files, as a trait: [`System`](crate::system::System)
//! makes them on the computer's files, and the tests on a model that can
//! fail at any of them.
//!
//! Everything is reached from a folder that is held open, by one name at a
//! time and never through a link, so a folder that is moved away or
//! replaced by a link while a job runs leads the job nowhere else.

use std::collections::BTreeSet;
use std::io;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use file_inside::unpack::Unpacking;
use file_work::archive::Unpack;
use file_work::names::Names;
use file_work::plan::{Moment, Seen};
use file_work::said::NotKept;

use crate::why::error;

/// What a name stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A regular file.
    File,
    /// A folder.
    Folder,
    /// A symbolic link.
    Link,
    /// A socket, a pipe or a device.
    Special,
}

/// What a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// Which file it is and as it was then.
    pub seen: Seen,
    /// What kind.
    pub kind: Kind,
    /// How many names it has.
    pub links: u64,
    /// How many bytes the drive holds for it: fewer than its size where it
    /// has holes.
    pub held: u64,
    /// Its permissions, all twelve bits.
    pub mode: u32,
    /// Its owner and group.
    pub owner: (u32, u32),
    /// When it was read last.
    pub accessed: Moment,
}

impl Facts {
    /// The number of the filesystem it is on and its own there.
    #[must_use]
    pub fn id(&self) -> (u64, u64) {
        (self.seen.dev, self.seen.ino)
    }
}

/// What a job has to know of the drive a folder is on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drive {
    /// What it is, so that two folders on one drive are known to be: a disk
    /// or partition, or the folder of another computer. One Btrfs has
    /// several filesystem numbers, a subvolume each.
    pub source: String,
    /// The folder it is attached at.
    pub top: String,
    /// Whether files on it can share their data until one is changed.
    pub clones: bool,
    /// Whether it can be taken out.
    pub removable: bool,
    /// Whether another computer or a program has it.
    pub remote: bool,
    /// Whether it is a disk that turns.
    pub spins: bool,
    /// Which names it takes.
    pub names: Names,
    /// The size of the largest file it holds, if it has a limit of its own.
    pub file_max: Option<u64>,
    /// Its own number, the same wherever it is plugged in, if it can be
    /// taken out and has one.
    pub number: Option<String>,
}

impl Drive {
    /// Whether what was written to it may be gone in the next moment, so
    /// that a file gets its name only once it is written out.
    #[must_use]
    pub fn is_fleeting(&self) -> bool {
        self.removable || self.remote
    }

    /// Whether a file on it has rights of its own. FAT and its like show the
    /// same ones for all, which say nothing of the file.
    #[must_use]
    pub fn keeps_rights(&self) -> bool {
        self.names != Names::Windows
    }

    /// Whether `now`, the drive of the same folder, is one that is there. A
    /// stick that was pulled out can stay attached for a moment, but its
    /// disk is no longer known.
    #[must_use]
    pub fn is_there(&self, now: &Drive) -> bool {
        (&self.top, self.removable) == (&now.top, now.removable)
    }

    /// Whether `now` is certainly this very drive, and not another one that
    /// has its name.
    #[must_use]
    pub fn is_same(&self, now: &Drive) -> bool {
        let known = !self.removable || self.number.is_some() && self.number == now.number;
        known && self.is_there(now)
    }
}

/// How a copy is to be, beside its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dress {
    /// Its permissions: the nine bits.
    pub mode: u32,
    /// Its owner and group, for a job that runs as root.
    pub owner: Option<(u32, u32)>,
    /// Where its access lists come from.
    pub lists: ListsFrom,
    /// When it was read last.
    pub accessed: Moment,
    /// When it was changed last.
    pub modified: Moment,
}

/// Where a copy has its access lists from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListsFrom {
    /// The folder it is in, which may have given it some as it was made.
    Folder,
    /// What it is a copy of.
    Source,
    /// What it is a copy of, and those that its folder gave it go.
    SourceAlone,
}

/// The marks that say where a file came from, each with its name and value
/// (ADR 1228): none for a file that was made here.
pub type Marks = Vec<(&'static str, Vec<u8>)>;

/// The access lists of a file or folder, as its attributes hold them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lists {
    /// Who may use it.
    pub access: Option<Vec<u8>>,
    /// Who may use what is made in it.
    pub inherited: Option<Vec<u8>>,
}

/// Whom a file belongs to and who may use it from now on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewRights {
    /// Its owner, if another one.
    pub owner: Option<u32>,
    /// Its group, if another one.
    pub group: Option<u32>,
    /// Its permissions, all twelve bits.
    pub mode: u32,
    /// Its access lists: a list that is none is taken away.
    pub lists: Lists,
}

/// A file or folder that is held open.
pub enum Held<'a, F: Files + ?Sized> {
    /// A file: to change it, one that was opened to be written.
    File(&'a F::File),
    /// A folder.
    Folder(&'a F::Folder),
}

impl<F: Files + ?Sized> Clone for Held<'_, F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: Files + ?Sized> Copy for Held<'_, F> {}

/// A file that is read soon, from the byte `at` on.
pub struct Ahead<'a, F: Files + ?Sized> {
    /// The folder it is in.
    pub folder: &'a F::Folder,
    /// Its name there.
    pub name: &'a str,
    /// The first byte of it that is read.
    pub at: u64,
}

/// The calls.
///
/// Each fails with what the system says, by its error's number.
#[allow(clippy::missing_errors_doc)]
pub trait Files: Sync {
    /// A folder that is held open.
    type Folder: Send + Sync;
    /// A file that is held open.
    type File: Send;

    /// The folder at the top, `/`.
    fn top(&self) -> io::Result<Self::Folder>;
    /// The folder `name` in `folder`.
    fn enter(&self, folder: &Self::Folder, name: &str) -> io::Result<Self::Folder>;
    /// What is in `folder`. Names that are no text are left out, as in
    /// every list of the system.
    fn names(&self, folder: &Self::Folder) -> io::Result<Vec<String>>;
    /// What [`Files::names`] gives, each with its kind where the drive's own
    /// list says it, which saves a call for each.
    fn kinds(&self, folder: &Self::Folder) -> io::Result<Vec<(String, Option<Kind>)>>;
    /// What `name` in `folder` is; none when there is no such name.
    fn facts(&self, folder: &Self::Folder, name: &str) -> io::Result<Option<Facts>>;
    /// What is held open.
    fn facts_of(&self, held: Held<'_, Self>) -> io::Result<Facts>;
    /// The path of the folder at `path` with no link on the way.
    fn real(&self, path: &str) -> io::Result<String>;
    /// The permissions that the person has new files never allow.
    fn umask(&self) -> u32;
    /// The drive that the folder at `path` is on.
    fn drive(&self, path: &str) -> Drive;
    /// The disks that the `folders` are on, each by one name for all its
    /// partitions, and another computer's folder by its own.
    fn disks(&self, folders: &[String]) -> BTreeSet<String>;
    /// The folders at which the disks of this computer are attached.
    fn tops(&self) -> Vec<String>;
    /// How many bytes the drive of `folder` has free; none when it does not
    /// say.
    fn room(&self, folder: &Self::Folder) -> Option<u64>;
    /// Has everything the drive of `folder` was given written out.
    /// Asks nothing of a drive that is [`Drive::remote`]: there each file
    /// takes a [`Files::save`] of its own.
    fn write_out(&self, folder: &Self::Folder) -> io::Result<()>;
    /// Has what was written to one file last where it is.
    fn save(&self, file: &Self::File) -> io::Result<()>;

    /// Makes a folder with the permissions `mode`, less what the person has
    /// new files never allow (the umask) or as the access list for new files
    /// in `folder` says.
    fn make_folder(&self, folder: &Self::Folder, name: &str, mode: u32) -> io::Result<()>;
    /// Makes a link that leads to `target`.
    fn make_link(&self, folder: &Self::Folder, name: &str, target: &str) -> io::Result<()>;
    /// Where the link `name` leads.
    fn target(&self, folder: &Self::Folder, name: &str) -> io::Result<String>;
    /// Gives a file a second name.
    fn add_name(
        &self,
        folder: &Self::Folder,
        name: &str,
        to: &Self::Folder,
        new: &str,
    ) -> io::Result<()>;
    /// Renames a file or folder, never over another one.
    fn rename(
        &self,
        folder: &Self::Folder,
        name: &str,
        to: &Self::Folder,
        new: &str,
    ) -> io::Result<()>;
    /// Gives the file `new` the name `name` in the place of the file that
    /// has it, in one step.
    fn replace(&self, folder: &Self::Folder, new: &str, name: &str) -> io::Result<()>;
    /// Removes a file or link.
    fn remove(&self, folder: &Self::Folder, name: &str) -> io::Result<()>;
    /// Removes an empty folder.
    fn remove_folder(&self, folder: &Self::Folder, name: &str) -> io::Result<()>;

    /// Opens a file to read it.
    fn open(&self, folder: &Self::Folder, name: &str) -> io::Result<Self::File>;
    /// Makes a file, its permissions as in [`Files::make_folder`], and opens
    /// it to write.
    fn create(&self, folder: &Self::Folder, name: &str, mode: u32) -> io::Result<Self::File>;
    /// Adds `lines` at the end of the file `name` and has them on the drive.
    /// It is made, for nobody else to read, if it is not there. They begin
    /// on a line of their own, though what is there may have been cut short.
    fn append(&self, folder: &Self::Folder, name: &str, lines: &[u8]) -> io::Result<()>;
    /// Reads at `at`; 0 at the file's end.
    fn read(&self, file: &Self::File, at: u64, to: &mut [u8]) -> io::Result<usize>;
    /// Writes all of `bytes` at `at`.
    fn write(&self, file: &Self::File, at: u64, bytes: &[u8]) -> io::Result<()>;
    /// Makes the file this long.
    fn set_size(&self, file: &Self::File, size: u64) -> io::Result<()>;
    /// Has the system take what is `next` into its memory, where the reads
    /// of it then find it: `most` bytes at the most, and until it is
    /// `enough`. What cannot be read is passed over.
    fn read_ahead(&self, next: &[Ahead<'_, Self>], most: u64, enough: &AtomicBool);
    /// Has the next read of the file come from the drive, not from memory.
    fn forget(&self, file: &Self::File) -> io::Result<()>;
    /// Gives `to` the data of `from` without copying it.
    fn share_data(&self, from: &Self::File, to: &Self::File) -> io::Result<()>;

    /// Has `to` be as `dress` says, with the notes and access lists of
    /// `from`, and says what of it the drive could not keep.
    fn dress(
        &self,
        from: Option<Held<'_, Self>>,
        to: Held<'_, Self>,
        dress: &Dress,
    ) -> io::Result<Vec<NotKept>>;
    /// Has the file `to` have the owner, all twelve bits of the permissions,
    /// the access list and every other attribute of `from`, and no more.
    /// Fails where the drive or the system keeps any of that from it.
    fn become_like(&self, from: &Self::File, to: &Self::File) -> io::Result<()>;
    /// Has what is held open on the drive: of a folder, its names.
    fn sync(&self, held: Held<'_, Self>) -> io::Result<()>;
    /// Has the link `name` be as `dress` says, but for its permissions,
    /// which a link has none of.
    fn dress_link(
        &self,
        folder: &Self::Folder,
        name: &str,
        dress: &Dress,
    ) -> io::Result<Vec<NotKept>>;
    /// The access list that `folder` has for what is made in it.
    fn inherited(&self, folder: &Self::Folder) -> io::Result<Option<Vec<u8>>>;
    /// The marks of a file.
    fn marks(&self, file: &Self::File) -> io::Result<Marks>;
    /// Gives a file `marks`, if its drive keeps any.
    fn mark(&self, file: &Self::File, marks: &Marks) -> io::Result<()>;
    /// The access lists of `name`.
    fn lists(&self, folder: &Self::Folder, name: &str) -> io::Result<Lists>;
    /// Has the file or folder `name`, if it still is the one with the
    /// numbers `id`, belong to whom `rights` says and be used by whom it
    /// says.
    fn set_rights(
        &self,
        folder: &Self::Folder,
        name: &str,
        id: (u64, u64),
        rights: &NewRights,
    ) -> io::Result<()>;

    /// Has a worker unpack the archive `file`, whose name is `name`.
    fn unpack(&self, file: &Self::File, name: &str, how: Unpack) -> io::Result<Unpacking>;

    /// The day and time on the wall, as a Trash writes it:
    /// `2026-12-23T17:04:09`.
    fn wall_clock(&self) -> String;
    /// How long the calling thread has worked, without the time that it
    /// waited, as for a drive.
    fn worked(&self) -> Duration;
    /// A number nobody can guess, for the name of a file that is not yet
    /// whole.
    fn random(&self) -> u32;
}

/// The folder at `path`, opened one part at a time from the top.
///
/// # Errors
///
/// What opening one of them fails with; EINVAL for a path that is not
/// [plain](file_work::is_plain).
pub fn reach<F: Files + ?Sized>(files: &F, path: &str) -> io::Result<F::Folder> {
    if !file_work::is_plain(path) {
        return Err(error(libc::EINVAL));
    }
    let mut folder = files.top()?;
    for part in path.split('/').filter(|part| !part.is_empty()) {
        folder = files.enter(&folder, part)?;
    }
    Ok(folder)
}
