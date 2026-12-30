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
use file_work::names::{Names, is_same};
use file_work::plan::{Moment, Seen};
use file_work::said::NotKept;
use file_work::versions::{is_store, is_versions};
use file_work::{join, split};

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

    /// Whether a file on it has the same number wherever it is on the drive.
    /// FAT and exFAT number one by where its name is, so another name gives
    /// it another number.
    #[must_use]
    pub fn keeps_numbers(&self) -> bool {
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
    /// The names of the folders of versions ([`is_versions`]) that the folder at
    /// the top of a drive lists.
    fn stores(&self, top: &Self::Folder) -> io::Result<Vec<String>> {
        stores_in(self, top)
    }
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

    /// The moment it is, by the clock that this computer's drives give their
    /// files' times by.
    fn now(&self) -> Moment;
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

/// What [`Files::stores`] gives, from the list itself.
///
/// # Errors
///
/// What reading it fails with.
pub fn stores_in<F: Files + ?Sized>(files: &F, top: &F::Folder) -> io::Result<Vec<String>> {
    match files.names(top) {
        // Whoever may not list it learns no other name there either.
        Err(why) if why.raw_os_error() == Some(libc::EACCES) => Ok(Vec::new()),
        names => Ok(names?.into_iter().filter(|name| is_versions(name)).collect()),
    }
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

/// Why there is no way for an app to a file.
#[derive(Debug)]
pub enum NoWay {
    /// It is a folder of versions ([`is_store`]), or in one.
    Versions,
    /// What opening a folder on the way fails with.
    Failed(io::Error),
}

impl From<io::Error> for NoWay {
    fn from(why: io::Error) -> NoWay {
        NoWay::Failed(why)
    }
}

impl From<NoWay> for io::Error {
    /// An app is told of a folder of versions what it is told of none.
    fn from(why: NoWay) -> io::Error {
        match why {
            NoWay::Versions => error(libc::ENOENT),
            NoWay::Failed(why) => why,
        }
    }
}

/// The folder in which an app finds what it names by `path`, opened as
/// [`reach`] does, and the name there. `home` is the person's.
///
/// No app is shown the folder of versions at the top of a drive, by whatever
/// name the drive finds it ([`also_called`]).
///
/// # Errors
///
/// [`NoWay::Versions`], and what [`reach`] fails with.
pub fn way_of_app<'a, F: Files + ?Sized>(
    files: &F,
    path: &'a str,
    home: &str,
) -> Result<(F::Folder, &'a str), NoWay> {
    let (folder, name) = split(path).ok_or_else(|| error(libc::EINVAL))?;
    if is_store(path, home) {
        return Err(NoWay::Versions);
    }
    let mut at = files.top()?;
    let mut drive = None;
    let mut way = folder.split('/').filter(|part| !part.is_empty());
    loop {
        let next = way.next();
        let above = drive.replace(files.facts_of(Held::Folder(&at))?.id().0);
        if above != drive {
            let stores = files.stores(&at)?;
            let stores = stores.iter().map(String::as_str);
            if !also_called(files, &at, next.unwrap_or(name), stores)?.is_empty() {
                return Err(NoWay::Versions);
            }
        }
        let Some(next) = next else { return Ok((at, name)) };
        at = files.enter(&at, next)?;
    }
}

/// Those of `names` by which `folder` finds what it finds by `name`. A drive
/// with FAT or exFAT has more names for a file than the one that it lists: in
/// other capitals, of which exFAT has a list of its own, and with FAT a short
/// one. So the file's number counts.
///
/// # Errors
///
/// What looking fails with.
pub fn also_called<'n, F: Files + ?Sized>(
    files: &F,
    folder: &F::Folder,
    name: &str,
    names: impl IntoIterator<Item = &'n str>,
) -> io::Result<BTreeSet<&'n str>> {
    let mut same = BTreeSet::new();
    let mut names = names.into_iter().peekable();
    if names.peek().is_none() {
        return Ok(same);
    }
    let Some(is) = files.facts(folder, name)? else { return Ok(same) };
    for other in names {
        if files.facts(folder, other)?.is_some_and(|there| there.id() == is.id()) {
            same.insert(other);
        }
    }
    Ok(same)
}

/// Those of `others` that what is at `path` is or is in, and those that are in
/// it. All are whole paths without a link on the way; each other one comes with
/// whether its drive has one name alone for a file. Where it has not, one that
/// has any name of theirs is that one ([`also_called`]).
///
/// # Errors
///
/// What looking fails with.
pub fn met<'o, F: Files + ?Sized>(
    files: &F,
    path: &str,
    others: impl IntoIterator<Item = (&'o str, bool)>,
) -> io::Result<[BTreeSet<&'o str>; 2]> {
    let mut on: Vec<_> = others
        .into_iter()
        .map(|(other, is_exact)| {
            let rest = other.split('/').filter(|part| !part.is_empty());
            (other, is_exact, rest.peekable())
        })
        .collect();
    let mut within = BTreeSet::new();
    let mut folder = String::from("/");
    for part in path.split('/').filter(|part| !part.is_empty()) {
        let mut unlike = BTreeSet::new();
        for (_, is_exact, rest) in &mut on {
            unlike.extend(rest.peek().filter(|next| !*is_exact && !is_same(next, part)));
        }
        let mut same = BTreeSet::new();
        if !unlike.is_empty() {
            // Nothing in a folder that is not there has another name.
            if let Ok(folder) = reach(files, &folder) {
                same = also_called(files, &folder, part, unlike)?;
            }
        }
        on.retain_mut(|(other, _, rest)| match rest.next() {
            Some(next) => is_same(next, part) || same.contains(next),
            None => {
                within.insert(*other);
                false
            }
        });
        if on.is_empty() {
            break;
        }
        folder = join(&folder, part);
    }
    let mut around = BTreeSet::new();
    for (other, _, mut rest) in on {
        if rest.next().is_none() { &mut within } else { &mut around }.insert(other);
    }
    Ok([within, around])
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{NoWay, met, way_of_app};
    use crate::model::{Computer, DiskKind, Model, What};

    #[test]
    fn no_app_finds_the_versions_of_a_drive_by_any_name() {
        let mut computer = Computer::new(1);
        computer.attach("/", "system", DiskKind::default());
        let stick = DiskKind { removable: true, fat: true, ..DiskKind::default() };
        computer.attach("/volumes/STICK", "sdb1", stick);
        computer.put("/users/dana/a", What::File(Vec::new()));
        for folder in [".Versions-1000/0a", "Photos/0a", ".versions"] {
            computer.put(&format!("/volumes/STICK/{folder}"), What::Folder(BTreeMap::new()));
        }
        let model = Model::new(computer);
        let way =
            |path: &str| way_of_app(&model, path, "/users/dana").map(|(_, name)| name.to_owned());
        for name in
            [".Versions-1000", ".VERSIONS-1000", ".versions-1000/0a", "VERSIO~1", "versio~1/0a"]
        {
            let way = way(&format!("/volumes/STICK/{name}"));
            assert!(matches!(way, Err(NoWay::Versions)), "{name}: {way:?}");
        }
        for (path, name) in [
            ("/users/dana/a", "a"),
            ("/volumes/STICK", "STICK"),
            ("/volumes/STICK/PHOTOS/0A", "0A"),
            ("/volumes/STICK/PHOTOS~1/0A", "0A"),
            ("/volumes/STICK/.Versions", ".Versions"),
            ("/volumes/STICK/none", "none"),
        ] {
            assert_eq!(way(path).unwrap(), name);
        }
        assert!(matches!(way("/volumes/STICK/none/a"), Err(NoWay::Failed(_))));
    }

    #[test]
    fn the_versions_at_the_top_of_a_drive_are_known_by_their_number_whatever_its_names_are() {
        let mut computer = Computer::new(1);
        computer.attach("/", "system", DiskKind::default());
        let also = Some(("HOLIDAYS", ".Versions-1001"));
        let stick = DiskKind { removable: true, fat: true, also, ..DiskKind::default() };
        computer.attach("/volumes/STICK", "sdb1", stick);
        for folder in [".Versions-1001/0a", "Photos/.Versions-1001"] {
            computer.put(&format!("/volumes/STICK/{folder}"), What::Folder(BTreeMap::new()));
        }
        let model = Model::new(computer);
        for name in ["HOLIDAYS", "HOLIDAYS/0a"] {
            let path = format!("/volumes/STICK/{name}");
            let way = way_of_app(&model, &path, "/users/dana");
            assert!(matches!(way, Err(NoWay::Versions)), "{name}: {way:?}");
        }
    }

    #[test]
    fn a_folder_is_met_by_whatever_name_its_drive_finds_it() {
        let mut computer = Computer::new(1);
        computer.attach("/", "system", DiskKind::default());
        let also = Some(("HOLIDAYS", "settings"));
        let stick = DiskKind { removable: true, fat: true, also, ..DiskKind::default() };
        computer.attach("/volumes/STICK", "sdb1", stick);
        computer.put("/volumes/STICK/dotfiles/settings/desktop.json", What::File(Vec::new()));
        computer.put("/volumes/STICK/dotfiles/run.json", What::File(Vec::new()));
        computer.put("/users/dana/dotfiles", What::Folder(BTreeMap::new()));
        let model = Model::new(computer);
        let desktop = "/volumes/STICK/dotfiles/settings/desktop.json";
        // As a link of the person's may call it.
        let run = "/volumes/STICK/DOTFIL~1/run.json";
        let others = [(desktop, false), (run, false), ("/users/dana/.config", true)];
        let both = |path: &str| met(&model, path, others).unwrap().map(Vec::from_iter);
        let none = Vec::<&str>::new;
        for name in ["dotfiles", "DOTFILES", "DOTFIL~1"] {
            let at = |rest: &str| format!("/volumes/STICK/{name}{rest}");
            assert_eq!(both(&at("")), [none(), vec![run, desktop]], "{name}");
            assert_eq!(both(&at("/HOLIDAYS")), [none(), vec![desktop]], "{name}");
            for file in ["desktop.json", "DESKTO~1", "de\u{17f}ktop.json", "desktop.json/a"] {
                assert_eq!(both(&at(&format!("/HOLIDAYS/{file}"))), [vec![desktop], none()]);
            }
            assert_eq!(both(&at("/RUNJSO~1")), [vec![run], none()], "{name}");
            assert_eq!(both(&at("/other.json")), [none(), none()], "{name}");
        }
        assert_eq!(both("/users/dana/DOTFIL~1"), [none(), none()]);
        assert_eq!(both("/users/dana/.CONFIG/a"), [vec!["/users/dana/.config"], none()]);
    }
}
