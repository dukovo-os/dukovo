// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where people's apps keep their data, and how each run gets its own
//! (ADR 1099).
//!
//! The data of the app whose folder name is APP (ADR 0930), of the account
//! numbered NUMBER, is `/users/.app-data/NUMBER/APP`. That folder is the
//! person's, and the two above it are root's alone, so no program of
//! theirs finds the way to it: the modes of the folders say so, whatever
//! view the program is in or makes. Beside the apps' folders are the
//! copies each version left (`.snapshots`, ADR 0384) and what was set
//! aside (`.set-aside`, ADR 0592).
//!
//! An app gets its folder from bundled. Its runner asks for it on the
//! run's own connection, which authd opened, and is given the folder open:
//! no path leads to it, and what the descriptor may is what the person
//! may. bundled is root, and what it opens acts for root, which no view of
//! a person's takes. So authd, which alone gives a capability another
//! name, sends the tree as the person's with each run, and the folder is
//! opened through that ([`Tree`]).
//!
//! One command of the person's gets a folder too, once they allowed it on a
//! card (`bundle data`, [`Store::lend`]), and in the same way: its runner is
//! authd's and holds a connection of its own. A folder to read alone is a
//! descriptor without the right to write, which nobody who has it adds.
//!
//! Data was in each home before, at `~/app-data/APP`, where the app still
//! sees it. bundled moves what it finds there ([`Store::bring_all`]): as
//! it starts, as a person signs in, whose home may be there only then, and
//! as an app runs that has none yet. While the machine can still start a
//! release that finds data in homes alone, which [`MARK`] says, it moves
//! none, and gives each run the folder in the home. Which of the two it is
//! stays as it is until the machine starts again ([`out_of_homes`]): apps go
//! on as bundled starts again, and one that was given the folder in the home
//! writes to that one until it ends.
//!
//! An app of root's or a system account's is not given its folder, but finds it
//! in its home, and nothing moves it from there.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use accounts::User;

use super::{
    APP_DATA, SET_ASIDE, SET_ASIDE_NAMES, aside_name, new_aside, now, numbered, open_app_data,
    private_folder,
};
use crate::bundles::app_data::not_ready;
use crate::bundles::data_ask::Reach;
use crate::bundles::folder::{DEPTH_MAX, Dir, same};
use crate::bundles::names;
use crate::bundles::registry::{Registry, base_id};
use crate::bundles::run::started_by_authd;
use crate::bundles::snapshots::{self, Copying, SNAPSHOTS};
use crate::bundles::stops;
use crate::{proc, util};

/// The mark, in a slot's system, that its release finds apps' data out of
/// the homes ([`names::in_force`]).
pub(super) const MARK: &str = "resources/bundled/app-data";
/// The file that keeps the answer of [`out_of_homes`], beside bundled's
/// socket in `/system/live`, which each start of the machine empties.
const ANSWER: &str = "app-data";
/// What it says when apps' data is out of the homes, and when it is not.
const ANSWERS: [(&str, bool); 2] = [("out\n", true), ("homes\n", false)];
/// What a folder that was renamed out of a home is called, before its name,
/// until no program of the person's can have a way to it.
const ARRIVING: &str = ".arriving-";
/// What the copy of a folder is called until it is whole, before the
/// folder's name.
const COMING: &str = ".coming-";
/// Where the snapshots of `/users` show (snap(1)), each by its name.
const SNAPSHOTS_OF_USERS: &str = "/snapshots/users";

/// Whether apps' data is out of the homes, for as long as the machine runs:
/// what the first bundled since it started made of it by `decide`, as is
/// noted beside bundled's `socket`.
///
/// An update may change what `decide` says, and an app that runs then has
/// its folder in the home still, whatever bundled is started again
/// meanwhile. So an answer that is lost is taken for the homes, where
/// nothing moves: one that cannot be read, or that could not be written, as
/// the socket of a bundled before this one tells. An account whose data is
/// out stays out by its folder ([`Store::is_out`]).
pub(super) fn out_of_homes(socket: &Path, decide: impl FnOnce() -> bool) -> bool {
    let path = socket.with_file_name(ANSWER);
    let lost = |why: &str| {
        eprintln!(
            "bundled: apps' data that is in a home stays there until the machine starts again: \
             {}: {why}",
            path.display()
        );
    };
    match fs::read_to_string(&path) {
        Ok(text) => {
            let answer = ANSWERS.iter().find(|(said, _)| *said == text);
            if answer.is_none() {
                lost("it does not say where apps' data is");
            }
            return answer.is_some_and(|(_, out)| *out);
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => {
            lost(&util::strip_os_error(&e));
            return false;
        }
    }
    if fs::symlink_metadata(socket).is_ok() {
        lost("the bundled before this one could not write it");
        return false;
    }
    let out = decide();
    let said = ANSWERS[usize::from(!out)].0;
    if let Err(e) = util::replace_whole(&path, said, 0o644) {
        eprintln!(
            "bundled: cannot note where apps' data is: {}: {}",
            path.display(),
            util::strip_os_error(&e)
        );
    }
    out
}

/// Whether a program of the account `uid` may run. One that ended while the
/// processes were gone through may have started another, which was not among
/// them, and what cannot be read is taken for a program that runs.
fn may_run(uid: u32) -> bool {
    let of_theirs = |number| proc::process(number).map_or(true, |p| p.user == uid && !p.zombie());
    proc::numbers().map_or(true, |numbers| numbers.into_iter().any(of_theirs))
}

/// The apps' folder names, to tell which folders in a home are theirs.
#[derive(Clone, Debug, Default)]
pub(super) struct Names(Vec<(String, String)>);

impl Names {
    /// Those `registry` gave.
    pub(super) fn of(registry: &Registry) -> Names {
        Names(registry.names.iter().map(|n| (n.id.clone(), n.name.clone())).collect())
    }

    /// The folder name of the app whose data `entry` is, which may be by its
    /// full ID, from before names (ADR 0930); `None` for what is no app's,
    /// as `linux`, which `linux run` keeps its programs' data in.
    fn folder(&self, entry: &str) -> Option<String> {
        if manifest::bundle::check_full_id(entry).is_ok() {
            let named = self.0.iter().find(|(id, _)| id == base_id(entry));
            return named.map(|(_, name)| names::folder(name, entry));
        }
        names::check_folder(entry).ok()?;
        let name = entry.split_once('@').map_or(entry, |(name, _)| name);
        self.0.iter().any(|(_, named)| named == name).then(|| entry.into())
    }
}

/// The tree as a person sees it, as authd gives it for a run: what is
/// opened or made through it is theirs, but it passes every folder, as
/// root does.
pub(super) struct Tree(Dir);

impl From<OwnedFd> for Tree {
    fn from(fd: OwnedFd) -> Tree {
        Tree(Dir::from(fd))
    }
}

impl Tree {
    /// The folder at `path`, looked up one part at a time and never through
    /// a link, as the person may use it and no more. The folders above it
    /// are passed as root passes them with `passing`, and as the person
    /// does without.
    fn folder(&self, path: &str, passing: bool) -> io::Result<Dir> {
        let whole = |folder: &Dir| folder.as_fd().try_clone_to_owned().map(Dir::from);
        let mut at = if passing { whole(&self.0)? } else { as_theirs(&self.0)? };
        for part in path.split('/').filter(|part| !part.is_empty()) {
            at = at.dir_at(part)?;
        }
        as_theirs(&at)
    }
}

/// `folder` without the right to pass a folder's or a file's mode, nor any
/// but to read and change what is in it, and to be passed on.
#[cfg(target_os = "radix")]
fn as_theirs(folder: &Dir) -> io::Result<Dir> {
    use radix_abi::capability::Rights;
    let given = Rights::READ.union(Rights::WRITE).union(Rights::COPY).union(Rights::TRANSFER);
    sysapi::kernel::narrowed(folder, given).map(Dir::from).map_err(sysapi::kernel::io_error)
}

/// `folder`, opened to read what is in it alone.
#[cfg(target_os = "radix")]
fn to_read(folder: &Dir) -> io::Result<OwnedFd> {
    use radix_abi::capability::Rights;
    let given = Rights::READ.union(Rights::COPY).union(Rights::TRANSFER);
    sysapi::kernel::narrowed(folder, given).map_err(sysapi::kernel::io_error)
}

/// On the system the tests run on a descriptor is no capability.
#[cfg(not(target_os = "radix"))]
fn as_theirs(folder: &Dir) -> io::Result<Dir> {
    folder.as_fd().try_clone_to_owned().map(Dir::from)
}

#[cfg(not(target_os = "radix"))]
fn to_read(folder: &Dir) -> io::Result<OwnedFd> {
    folder.as_fd().try_clone_to_owned()
}

/// The folder an account's apps' data is in, open for bundled's own work.
pub(super) struct Place {
    pub(super) dir: Dir,
    pub(super) path: String,
    /// Whose it is, and the folders of copies and of what is set aside in
    /// it: root's, or the person's in their home.
    pub(super) owner: u32,
}

/// What a run is given.
pub(super) struct Given {
    /// What the person is told of the data.
    pub(super) notes: Vec<String>,
    /// The folders, each with its app's ID and its name: the app's own, to
    /// change, then those of the others, to read.
    pub(super) folders: Vec<(String, String, OwnedFd)>,
}

/// An app that runs, by its full ID, its folder name and its version.
#[derive(Clone, Copy, Debug)]
pub(super) struct Runs<'a> {
    pub(super) id: &'a str,
    pub(super) folder: &'a str,
    pub(super) version: &'a str,
}

/// Where people's apps' data is.
pub(super) struct Store {
    /// The folder of the accounts' folders.
    place: String,
    /// Whether it is in use ([`out_of_homes`]), rather than each home.
    in_force: bool,
    /// Held while the folder of an account's app is moved or readied, by
    /// the folder: another run of the app waits, and nothing else does,
    /// however long a copy takes. One lock for each that is held or waited
    /// for, so as many as there are threads at that.
    busy: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
    /// Whether a program of the account's may run ([`may_run`]).
    runs: fn(u32) -> bool,
    /// Whether the account's apps are given their folders: a person's are,
    /// and root's and the system's accounts' find them in their homes.
    given: fn(u32) -> bool,
    /// The folder of the snapshots of the accounts' folders.
    snapshots: String,
}

impl Store {
    /// The machine's: in use when `in_force`.
    pub(super) fn new(in_force: bool) -> Store {
        let (place, snapshots) = (accounts::APP_DATA.into(), SNAPSHOTS_OF_USERS.into());
        let busy = Mutex::default();
        Store { place, in_force, busy, runs: may_run, given: started_by_authd, snapshots }
    }

    /// Whether the data of the account `uid` is out of its home: where this
    /// is in use, and once it was, for a machine that got an older release
    /// beside this one since.
    pub(super) fn is_out(&self, uid: u32) -> bool {
        let is_there = || fs::symlink_metadata(self.own_path(uid)).is_ok_and(|st| st.is_dir());
        (self.given)(uid) && (self.in_force || is_there())
    }

    /// The path of the folder of the account `uid`.
    fn own_path(&self, uid: u32) -> String {
        format!("{}/{uid}", self.place)
    }

    /// Where each person's data of the app of the folder name `name` is, in
    /// words.
    pub(super) fn of_each(&self, name: &str) -> String {
        if self.in_force {
            format!("each person's, in {}/NUMBER/{name}", self.place)
        } else {
            format!("each person's {APP_DATA}/{name}")
        }
    }

    /// The path of the folder `user`'s apps' data is in.
    pub(super) fn path(&self, user: &User) -> String {
        if self.is_out(user.uid) {
            self.own_path(user.uid)
        } else {
            format!("{}/{APP_DATA}", user.home.trim_end_matches('/'))
        }
    }

    /// The folder `user`'s apps' data is in, if it is there.
    ///
    /// # Errors
    ///
    /// Why it cannot be opened, in words.
    pub(super) fn open(&self, user: &User) -> Result<Option<Place>, String> {
        if !self.is_out(user.uid) {
            let opened = open_app_data(user)?;
            return Ok(opened.map(|(dir, path)| Place { dir, path, owner: user.uid }));
        }
        let path = self.own_path(user.uid);
        match self.own(user.uid, false) {
            Ok(dir) => Ok(Some(Place { dir, path, owner: root() })),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{path}: {}", util::strip_os_error(&e))),
        }
    }

    /// Does `work` in the folder `user`'s apps' data is in, if it is there,
    /// while no run of the app `id`, whose folder name is `folder`, is
    /// readied. What of the app is in the home still is moved out of it
    /// first, so that no later run finds it there.
    ///
    /// # Errors
    ///
    /// Why the folder cannot be opened or what is in the home not moved, in
    /// words, and what `work` fails with.
    pub(super) fn with<T>(
        &self,
        user: &User,
        (id, folder): (&str, &str),
        work: impl FnOnce(&Place) -> Result<T, String>,
    ) -> Result<Option<T>, String> {
        let lock = self.busy(user.uid, folder);
        let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_out(user.uid) {
            self.arrived(user.uid, folder)?;
            if let Some(home) = open_app_data(user)? {
                self.bring_both(user, &home, (id, folder))?;
            }
        }
        self.open(user)?.map(|place| work(&place)).transpose()
    }

    /// Removes the data of the app `id`, whose folder name is `folder`, and
    /// the copies its versions left, out of the home of `user` and in it.
    /// The paths of the data that was there.
    ///
    /// # Errors
    ///
    /// Why some of it stays, in words.
    pub(super) fn purge(&self, user: &User, app: (&str, &str)) -> Result<Vec<String>, String> {
        self.purge_after(user, app, || Ok(()))
    }

    /// As [`Store::purge`], once `closes` ended what runs of the app. No run of
    /// it is given its data from before that until all is removed, so that one
    /// which starts meanwhile finds a folder of nothing.
    ///
    /// # Errors
    ///
    /// As [`Store::purge`], and what `closes` fails with: then all stays.
    pub(super) fn purge_after(
        &self,
        user: &User,
        (id, folder): (&str, &str),
        closes: impl FnOnce() -> Result<(), String>,
    ) -> Result<Vec<String>, String> {
        let lock = self.busy(user.uid, folder);
        let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
        closes()?;
        let home = open_app_data(user)?.map(|(dir, path)| Place { dir, path, owner: user.uid });
        let out = if self.is_out(user.uid) { self.open(user)? } else { None };
        let mut gone = Vec::new();
        for Place { dir, path, owner } in out.into_iter().chain(home) {
            // What a stop left of its way here goes too.
            let on_the_way = [ARRIVING, COMING].map(|before| format!("{before}{folder}"));
            let at = names::entry(&dir, id, folder).map_err(|e| format!("{path}: {e}"))?;
            let there = dir.stat_at(&at).is_ok_and(|st| st.is_some());
            for at in on_the_way.iter().chain([&at]) {
                dir.remove_tree(at, 0).map_err(|e| format!("{path}/{at}: {e}"))?;
            }
            if there {
                gone.push(format!("{path}/{at}"));
            }
            // And the copies of its data each version left.
            if let Some(copies) = copies_of(&dir, owner)
                && let Ok(at) = names::entry(&copies, id, folder)
            {
                for at in on_the_way.iter().chain([&at]) {
                    copies
                        .remove_tree(at, 0)
                        .map_err(|e| format!("{path}/{SNAPSHOTS}/{at}: {e}"))?;
                }
            }
        }
        Ok(gone)
    }

    /// Opens the folder of the account `uid`, made with `make` when it is
    /// missing: root's alone, as the one it is in, whoever they were left
    /// to, as a backup that was put back may.
    fn own(&self, uid: u32, make: bool) -> io::Result<Dir> {
        let parent = self.place.rsplit_once('/').map_or("/", |(parent, _)| parent);
        let name = self.place.rsplit('/').next().unwrap_or_default();
        let place = roots(&Dir::open(parent)?, name, make)?;
        roots(&place, &uid.to_string(), make)
    }

    /// The lock of the folder `folder` of the account `uid`.
    fn busy(&self, uid: u32, folder: &str) -> Arc<Mutex<()>> {
        let mut busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        busy.retain(|_, lock| Arc::strong_count(lock) > 1);
        Arc::clone(busy.entry(format!("{uid}/{folder}")).or_default())
    }

    /// Moves the apps' data in the home of `user` out of it: each folder
    /// that `names` says is an app's, and the copies its versions left. What
    /// else is in `~/app-data` stays. Each move, and why one was not made,
    /// is in the log.
    ///
    /// One folder at a time is held, so that an app whose data is out, or
    /// is not there, runs meanwhile.
    pub(super) fn bring_all(&self, user: &User, names: &Names) {
        if !self.is_out(user.uid) {
            return;
        }
        let failed = |why: String| {
            eprintln!("bundled: the apps' data in the home of {} stays there: {why}", user.name);
        };
        let home = match open_app_data(user) {
            Ok(Some(home)) => home,
            Ok(None) => return,
            Err(why) => return failed(why),
        };
        let mut entries = home.0.names().unwrap_or_default();
        // Copies whose data was moved before the machine stopped.
        entries.extend(
            copies_of(&home.0, user.uid).and_then(|c| c.names().ok()).into_iter().flatten(),
        );
        // What was set aside there (ADR 0592) goes along.
        if let Err(why) = self.bring_aside(user, &home) {
            failed(why);
        }
        entries.sort();
        entries.dedup();
        // An app's data by its ID is what it ran with: it goes first.
        entries.sort_by_key(|entry| manifest::bundle::check_full_id(entry).is_err());
        for entry in entries {
            let Some(folder) = names.folder(&entry) else { continue };
            let lock = self.busy(user.uid, &folder);
            let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
            let arrived = self.arrived(user.uid, &folder);
            match arrived.and_then(|()| self.bring(user, &home, &entry, &folder)) {
                Err(why) => failed(format!("{entry}: {why}")),
                // A link or a file is no data an app had.
                Ok(()) if home.0.stat_at(&entry).is_ok_and(|st| st.is_some()) => {
                    failed(format!("{entry}: it is not a folder of theirs"));
                }
                Ok(()) => {}
            }
        }
        // Empty folders of nothing: each fails for one that holds what
        // stays.
        let _ = home.0.remove_dir(SNAPSHOTS);
        let _ = fs::remove_dir(&home.1);
    }

    /// Moves the folders set aside in the home, `home`, out of it.
    fn bring_aside(&self, user: &User, home: &(Dir, String)) -> Result<(), String> {
        let from = home.0.dir_at(SET_ASIDE).ok();
        let from = from.filter(|aside| aside.stat().is_ok_and(|st| st.st_uid == user.uid));
        let Some(from) = from else { return Ok(()) };
        let lock = self.busy(user.uid, SET_ASIDE);
        let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let failed = |e: io::Error| format!("{SET_ASIDE}: {}", util::strip_os_error(&e));
        let own = self.own(user.uid, true).map_err(failed)?;
        let aside = private_folder(&own, SET_ASIDE).map_err(failed)?;
        // One whose move the machine stopped in.
        for name in aside.names().map_err(failed)? {
            if let Some(name) = name.strip_prefix(ARRIVING) {
                self.arrive(user.uid, &aside, name).map_err(failed)?;
            }
        }
        for name in from.names().map_err(failed)? {
            if !theirs(&from, &name, user.uid).map_err(failed)? {
                continue;
            }
            let to = free_name(&aside, &name).map_err(failed)?;
            self.move_folder(user.uid, (&from, &name), (&aside, &to)).map_err(failed)?;
            audit!(
                "moved {}/{SET_ASIDE}/{name} to {}/{SET_ASIDE}/{to}",
                home.1,
                self.own_path(user.uid)
            );
        }
        // Empty now, or it holds what is not the person's, and stays.
        let _ = home.0.remove_dir(SET_ASIDE);
        Ok(())
    }

    /// Moves the data in the home, `home`, of the app `id`, whose folder name
    /// is `folder`, out of it: what it has by its ID, which it ran with, and
    /// then what it has by its name.
    fn bring_both(
        &self,
        user: &User,
        home: &(Dir, String),
        (id, folder): (&str, &str),
    ) -> Result<(), String> {
        for entry in [id, folder] {
            self.bring(user, home, entry, folder)
                .map_err(|why| format!("{}/{entry}: {why}", home.1))?;
        }
        Ok(())
    }

    /// Moves the app's data `entry` in the home, `home`, and the copies of
    /// it, to the folder `folder` out of it. What is there already is the
    /// app's, and is kept: what the home has is then set aside.
    ///
    /// The copies go first, so that the machine stopping between the two
    /// leaves the data in the home, which the next try finds and moves.
    fn bring(
        &self,
        user: &User,
        (home, path): &(Dir, String),
        entry: &str,
        folder: &str,
    ) -> Result<(), String> {
        let failed = |e: io::Error| util::strip_os_error(&e);
        let copies = match copies_of(home, user.uid) {
            Some(copies) if theirs(&copies, entry, user.uid).map_err(failed)? => Some(copies),
            _ => None,
        };
        let data = theirs(home, entry, user.uid).map_err(failed)?;
        if !data && copies.is_none() {
            return Ok(());
        }
        let own = self.own(user.uid, true).map_err(failed)?;
        let kept = private_folder(&own, SNAPSHOTS).map_err(failed)?;
        let taken = own.stat_at(folder).map_err(failed)?.is_some();
        let copies_taken = taken || kept.stat_at(folder).map_err(failed)?.is_some();
        let aside = private_folder(&own, SET_ASIDE).map_err(failed)?;
        let parts = if (data && taken) || (copies.is_some() && copies_taken) {
            Some(new_aside(&aside, &aside_name(folder, now())).map_err(failed)?)
        } else {
            None
        };
        let mut moves = Vec::new();
        if let Some(copies) = &copies {
            let parted = parts.as_ref().filter(|_| copies_taken);
            let to = parted.map_or((&kept, folder), |(_, parted)| (parted, "snapshots"));
            moves.push(((copies, entry), to));
        }
        if data {
            let parted = parts.as_ref().filter(|_| taken);
            let to = parted.map_or((&own, folder), |(_, parted)| (parted, "data"));
            moves.push(((home, entry), to));
        }
        for (from, to) in moves {
            if let Err(e) = self.move_folder(user.uid, from, to) {
                // Nothing came into it, or what did stays.
                if let Some((name, _)) = &parts {
                    let _ = aside.remove_dir(name);
                }
                return Err(failed(e));
            }
        }
        let own_path = self.own_path(user.uid);
        if !taken {
            audit!("moved {path}/{entry} to {own_path}/{folder}");
        }
        if let Some((name, _)) = parts {
            audit!(
                "set {path}/{entry} aside, in {own_path}/{SET_ASIDE}/{name}: {own_path} has a \
                 folder of the app's"
            );
        }
        Ok(())
    }

    /// Moves the folder `name` of `from`, in a home of the account `uid`,
    /// to `new` in `to`, where nothing is.
    ///
    /// Within one disk it is renamed, first to a name of its own
    /// ([`ARRIVING`]) in `to`, which is root's alone, and has the name `new`
    /// once no program of the person's has a way to it ([`Store::arrive`]).
    /// A home on a disk of its own has the folder copied instead, and
    /// emptied once the whole copy is on the disk.
    ///
    /// The machine may stop at any point and nothing is lost: the data is
    /// whole in the home, or by one of the two names in `to`, and what is
    /// found at `new` is always whole. Stopped before a copy has its name,
    /// the next try begins again; stopped after, what is left of the folder
    /// in the home is found beside data that is there, and is set aside.
    fn move_folder(
        &self,
        uid: u32,
        (from, name): (&Dir, &str),
        (to, new): (&Dir, &str),
    ) -> io::Result<()> {
        let arriving = format!("{ARRIVING}{new}");
        stops::change()?;
        match from.move_to(name, to, &arriving) {
            Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {}
            Err(e) => return Err(e),
            Ok(()) => {
                return self.arrive(uid, to, new).inspect_err(|_| {
                    // Back to where its person can see to what is wrong with
                    // it. If that fails, the next try finds it here.
                    let _ = stops::change().and_then(|()| to.move_to(&arriving, from, name));
                });
            }
        }
        let folder = from.dir_at(name)?;
        copy_in(&folder, to, new)?;
        // Through what was copied: a program of the person's may have given
        // its name to another folder since.
        let removed = stops::change().and_then(|()| folder.clear(0));
        if let Err(e) = removed.and_then(|()| from.remove_dir(name)) {
            eprintln!(
                "bundled: part of what an app kept, {name}, is in the home of user {uid} still: \
                 {}",
                util::strip_os_error(&e)
            );
        }
        Ok(())
    }

    /// Gives the folder that is on its way to `new` in `to`, if there is
    /// one, that name: from the home of the account `uid`, just now or
    /// before the machine stopped.
    ///
    /// Whoever had the folder or a file of it open in the home has it open
    /// still, and a file with another name is reached by that. Nobody opens
    /// it or gives a file of it a name here. So a program that has a way to
    /// it runs, or left one, and it is looked for now, not before the
    /// rename: then `new` is a copy, and the folder goes.
    fn arrive(&self, uid: u32, to: &Dir, new: &str) -> io::Result<()> {
        let arriving = format!("{ARRIVING}{new}");
        if to.stat_at(&arriving)?.is_none() {
            return Ok(());
        }
        // With a copy there, it was only not removed yet.
        if to.stat_at(new)?.is_none() {
            let folder = to.dir_at(&arriving)?;
            if !(self.runs)(uid) && !has_names_elsewhere(&folder, 0)? {
                stops::change()?;
                to.rename(&arriving, new)?;
                return to.sync();
            }
            copy_in(&folder, to, new)?;
        }
        if let Err(e) = stops::change().and_then(|()| to.remove_tree(&arriving, 0)) {
            eprintln!(
                "bundled: what {new} of user {uid} was copied from is there still: {}",
                util::strip_os_error(&e)
            );
        }
        Ok(())
    }

    /// Has the data of the app of the folder name `folder`, and the copies
    /// of it, be there under their names if they are on their way out of the
    /// home of the account `uid` still.
    ///
    /// # Errors
    ///
    /// Why they cannot be, in words.
    fn arrived(&self, uid: u32, folder: &str) -> Result<(), String> {
        let arrived = match self.own(uid, false) {
            Ok(own) => self.arrive(uid, &own, folder).and_then(|()| match own.dir_at(SNAPSHOTS) {
                Ok(copies) => self.arrive(uid, &copies, folder),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
        arrived.map_err(|e| {
            format!(
                "its data from the home is in {}/{ARRIVING}{folder}, and does not get its place: \
                 {}",
                self.own_path(uid),
                util::strip_os_error(&e)
            )
        })
    }

    /// Gives a run of the app `app` of `user`'s its folders, opened through
    /// `tree`: its own, made when it is missing, with its data as the
    /// version that runs is to find it (ADR 0384), and those of `others`,
    /// each an ID and a folder name, that are there.
    ///
    /// # Errors
    ///
    /// Why the app has no folder of its own, in words.
    pub(super) fn give(
        &self,
        tree: &Tree,
        user: &User,
        app: Runs<'_>,
        others: &[(String, String)],
    ) -> Result<Given, String> {
        let out = self.is_out(user.uid);
        let mut notes = Vec::new();
        if out {
            // The app does not start without data it had. Another's that
            // stays in the home is left out, and said so.
            self.bring_for(user, (app.id, app.folder))?;
            for (id, folder) in others {
                if let Err(why) = self.bring_for(user, (id, folder)) {
                    notes.push(format!("{}: the data of {id} is left out: {why}", app.id));
                }
            }
        }
        let own = if out { self.out_folders(tree, user) } else { home_folders(tree, user) };
        let own = own.map_err(|e| format!("{}: {}", self.path(user), util::strip_os_error(&e)))?;
        let mut folders = Vec::new();
        {
            let lock = self.busy(user.uid, app.folder);
            let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
            let (name, folder) = own.ready(user, app, &mut notes)?;
            folders.push((app.id.to_string(), name, folder.into()));
        }
        for (id, folder) in others.iter().filter(|(id, _)| id != app.id) {
            match own.read(user, id, folder) {
                Ok(Some((name, fd))) => folders.push((id.clone(), name, fd)),
                Ok(None) => {}
                Err(e) => {
                    let why = util::strip_os_error(&e);
                    notes.push(format!("{}: the data of {id} is left out: {why}", app.id));
                }
            }
        }
        Ok(Given { notes, folders })
    }

    /// The data of the app `id` of `user`'s, whose folder name is `folder`,
    /// for a command that the person allowed what `reach` says: its name,
    /// and the folder opened through `tree`, to change only when they
    /// allowed that. It is as the app left it: no version's copy is made or
    /// brought back.
    ///
    /// # Errors
    ///
    /// Why there is nothing to give, in words.
    pub(super) fn lend(
        &self,
        tree: &Tree,
        user: &User,
        (id, folder): (&str, &str),
        reach: &Reach,
    ) -> Result<(String, OwnedFd), String> {
        let none = |of: &str| format!("{of} has no data of {id}");
        let failed = |path: &str, e: &io::Error| format!("{path}: {}", util::strip_os_error(e));
        if let Reach::Snapshot(name) = reach {
            let path = format!("{}/{name}{}", self.snapshots, self.in_users(user.uid));
            let kept = Folders { work: snapshot(&path, name)?, tree, path, passing: true };
            let read = kept.read(user, id, folder).map_err(|e| failed(&kept.path, &e))?;
            return read.ok_or_else(|| none(&format!("the snapshot {name}")));
        }
        let out = self.is_out(user.uid);
        if out {
            self.bring_for(user, (id, folder))?;
        }
        let own = if out { self.out_folders(tree, user) } else { home_folders(tree, user) };
        let own = own.map_err(|e| failed(&self.path(user), &e))?;
        let lock = self.busy(user.uid, folder);
        let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let opened = match reach {
            Reach::Change => own.change(user, id, folder),
            _ => own.read(user, id, folder),
        };
        opened.map_err(|e| failed(&own.path, &e))?.ok_or_else(|| none("this computer"))
    }

    /// The path of the folder of the account `uid` in the folder of the
    /// homes, which a snapshot of that has too.
    fn in_users(&self, uid: u32) -> String {
        let place = self.place.rsplit('/').next().unwrap_or_default();
        format!("/{place}/{uid}")
    }

    /// Moves the data of the app `id`, which a run is to have, out of the
    /// home of `user` when it has none out of it: that of a system that was
    /// installed again over the homes it found, which gives the app its
    /// name as it is installed. For an app that has data, what is in the
    /// home is not looked at.
    fn bring_for(&self, user: &User, (id, folder): (&str, &str)) -> Result<(), String> {
        let lock = self.busy(user.uid, folder);
        let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
        self.arrived(user.uid, folder)?;
        let has = self.own(user.uid, false).and_then(|own| own.stat_at(folder));
        if has.is_ok_and(|st| st.is_some()) {
            return Ok(());
        }
        let Some(home) = open_app_data(user)? else { return Ok(()) };
        self.bring_both(user, &home, (id, folder)).map_err(|why| {
            format!("its data from before is not moved to where apps keep it: {why}")
        })
    }

    /// The folders of `user`'s apps out of their home, for a run.
    fn out_folders<'a>(&self, tree: &'a Tree, user: &User) -> io::Result<Folders<'a>> {
        let work = self.own(user.uid, true)?;
        Ok(Folders { work, tree, path: self.own_path(user.uid), passing: true })
    }
}

/// The folders of `user`'s apps in their home, `app-data`, for a run: each
/// step is the person's own, as their programs reach them.
fn home_folders<'a>(tree: &'a Tree, user: &User) -> io::Result<Folders<'a>> {
    let home = tree.folder(&user.home, false)?;
    match home.make(APP_DATA, 0o700) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let path = format!("{}/{APP_DATA}", user.home.trim_end_matches('/'));
    Ok(Folders { work: home.dir_at(APP_DATA)?, tree, path, passing: false })
}

/// The folders of a person's apps, as a run is readied.
struct Folders<'a> {
    /// The folder they are in, to make and rename in: root's, or the
    /// person's own in their home.
    work: Dir,
    tree: &'a Tree,
    /// Its path.
    path: String,
    /// The folders above are root's alone, so that they are passed as root
    /// passes them.
    passing: bool,
}

impl Folders<'_> {
    /// The folder at `path` beneath, as the person.
    fn as_person(&self, path: &str) -> io::Result<Dir> {
        self.tree.folder(&format!("{}/{path}", self.path), self.passing)
    }

    /// The data folder of `app`, ready for its run, and its name: made when
    /// it is missing, and brought to the version that runs, of which
    /// `notes` takes what is to be said.
    fn ready(
        &self,
        user: &User,
        app: Runs<'_>,
        notes: &mut Vec<String>,
    ) -> Result<(String, Dir), String> {
        let failed =
            |e: io::Error| format!("{}/{}: {}", self.path, app.folder, util::strip_os_error(&e));
        let name = names::entry(&self.work, app.id, app.folder).map_err(failed)?;
        match self.work.make(&name, 0o700) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(failed(e)),
            _ => {}
        }
        // One that was just made is root's still, and so is one whose
        // making the machine stopped in.
        if self.passing && theirs(&self.work, &name, root()).map_err(failed)? {
            self.work.set_owner_at(&name, user.uid, user.gid).map_err(failed)?;
        }
        if !theirs(&self.work, &name, user.uid).map_err(failed)? {
            return Err(format!("{}/{name} is not a folder of yours", self.path));
        }
        // As the person, so that only what they may read is copied, and
        // what is made is theirs.
        let copy = |copies: &Dir, ran: &str| {
            copies.make(ran, 0o700)?;
            if self.passing {
                copies.set_owner_at(ran, user.uid, user.gid)?;
            }
            let to = self.as_person(&format!("{SNAPSHOTS}/{name}/{ran}"))?;
            snapshots::copy_into(&self.as_person(&name)?, &to, Copying::default())
        };
        match snapshots::carry(&self.work, &name, app.version, SystemTime::now(), &copy) {
            Ok(said) => notes.extend(said),
            Err(why) => return Err(not_ready(app.id, app.version, &why)),
        }
        let folder = self.open(&name).map_err(failed)?;
        Ok((name, folder))
    }

    /// The data folder `name`, open as the person's: the very one that was
    /// looked at.
    fn open(&self, name: &str) -> io::Result<Dir> {
        let folder = self.as_person(name)?;
        match self.work.stat_at(name)? {
            Some(st) if same(&st, &folder.stat()?) => Ok(folder),
            _ => Err(io::Error::other("changed as it was opened")),
        }
    }

    /// The data folder of the app `id`, by its name `folder`, to read, and
    /// its name: none for an app with no data.
    fn read(&self, user: &User, id: &str, folder: &str) -> io::Result<Option<(String, OwnedFd)>> {
        let there = self.there(user, id, folder)?;
        there.map(|(name, dir)| Ok((name, to_read(&dir)?))).transpose()
    }

    /// The same, to read and change.
    fn change(&self, user: &User, id: &str, folder: &str) -> io::Result<Option<(String, OwnedFd)>> {
        Ok(self.there(user, id, folder)?.map(|(name, dir)| (name, dir.into())))
    }

    /// The data folder of the app `id`, if it has one that is `user`'s, as
    /// the person may use it, and its name.
    fn there(&self, user: &User, id: &str, folder: &str) -> io::Result<Option<(String, Dir)>> {
        let name = names::entry(&self.work, id, folder)?;
        if !theirs(&self.work, &name, user.uid)? {
            return Ok(None);
        }
        let dir = self.open(&name)?;
        Ok(Some((name, dir)))
    }
}

/// Opens the folder at `path`, which the snapshot `name` has of an
/// account's apps, never through a link.
fn snapshot(path: &str, name: &str) -> Result<Dir, String> {
    Dir::open(path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => {
            format!("no snapshot {name} has data of your apps: `snap list /users` lists them")
        }
        _ => format!("{path}: {}", util::strip_os_error(&e)),
    })
}

/// The user bundled runs as: root, but in the tests.
pub(super) fn root() -> u32 {
    sysapi::process::euid()
}

/// Opens the folder `name` in `parent`, never through a link, made with
/// `make` when it is missing: root's alone.
fn roots(parent: &Dir, name: &str, make: bool) -> io::Result<Dir> {
    if make {
        match parent.make(name, 0o700) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
    }
    let dir = parent.dir_at(name)?;
    let st = dir.stat()?;
    if st.st_uid != root() {
        std::os::unix::fs::fchown(&dir, Some(root()), Some(0))?;
    }
    if st.st_mode & 0o7777 != 0o700 {
        sysapi::fs::set_mode(&dir, 0o700)?;
    }
    Ok(dir)
}

/// Whether `name` in `dir` is a folder of `uid`'s, and no link to one.
fn theirs(dir: &Dir, name: &str, uid: u32) -> io::Result<bool> {
    let st = dir.stat_at(name)?;
    Ok(st.is_some_and(|st| st.st_mode & libc::S_IFMT == libc::S_IFDIR && st.st_uid == uid))
}

/// The folder of copies in the home folder `home`, if it is `uid`'s.
fn copies_of(home: &Dir, uid: u32) -> Option<Dir> {
    let copies = home.dir_at(SNAPSHOTS).ok()?;
    copies.stat().is_ok_and(|st| st.st_uid == uid).then_some(copies)
}

/// `name`, or the first of `name-2`, `name-3`, … that nothing in `dir` has.
fn free_name(dir: &Dir, name: &str) -> io::Result<String> {
    for number in 1..=SET_ASIDE_NAMES {
        let free = numbered(name, number);
        if dir.stat_at(&free)?.is_none() {
            return Ok(free);
        }
    }
    Err(io::Error::other(format!("{name}: {SET_ASIDE_NAMES} names are taken")))
}

/// Whether some file beneath `folder` has more than one name, `depth`
/// folders down: another may be anywhere on its disk.
fn has_names_elsewhere(folder: &Dir, depth: usize) -> io::Result<bool> {
    if depth > DEPTH_MAX {
        return Err(io::Error::other("its folders go too deep"));
    }
    for name in folder.entries()? {
        let Some(st) = folder.stat_at(&name)? else { continue };
        let is_folder = st.st_mode & libc::S_IFMT == libc::S_IFDIR;
        if is_folder && has_names_elsewhere(&folder.dir_at(&name)?, depth + 1)?
            || !is_folder && st.st_nlink > 1
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Copies `folder` to `new` in `to`, which has it whole or not at all. As
/// root, so each file keeps its owner: no one reads more in the copy than in
/// what it is of.
fn copy_in(folder: &Dir, to: &Dir, new: &str) -> io::Result<()> {
    let coming = format!("{COMING}{new}");
    // A part of a copy is of no use, and takes room.
    let remove = || stops::change().and_then(|()| to.remove_tree(&coming, 0));
    remove()?;
    let copied = stops::write()
        .and_then(|()| to.make(&coming, 0o700))
        .and_then(|()| snapshots::copy_into(folder, &to.dir_at(&coming)?, Copying { owners: true }))
        .and_then(|()| to.sync())
        .and_then(|()| stops::change())
        .and_then(|()| to.rename(&coming, new))
        .and_then(|()| to.sync());
    if copied.is_err() {
        let _ = remove();
    }
    copied
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::path::{Path, PathBuf};

    use super::*;

    const NOTES: (&str, &str) = ("org.example.notes", "notes");
    const MAIL: (&str, &str) = ("org.example.mail", "mail");

    /// The machine of a test, with one person, whose home has no
    /// `app-data`: a folder that goes with it.
    struct Machine {
        top: PathBuf,
        user: User,
        store: Store,
    }

    impl Drop for Machine {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.top);
        }
    }

    impl Machine {
        fn new(name: &str) -> Machine {
            let top = std::env::temp_dir().join(format!("app-data-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&top);
            fs::create_dir_all(top.join("alice")).unwrap();
            let user = User {
                name: "alice".into(),
                uid: root(),
                gid: fs::metadata(&top).unwrap().gid(),
                full_name: String::new(),
                home: top.join("alice").display().to_string(),
                shell: String::new(),
            };
            let place = top.join(".app-data").display().to_string();
            let snapshots = top.join("snapshots").display().to_string();
            let busy = Mutex::default();
            let (runs, given) = (|_| false, |_| true);
            let store = Store { place, in_force: true, busy, runs, given, snapshots };
            Machine { top, user, store }
        }

        /// The path of `path` in her home's `app-data`.
        fn home(&self, path: &str) -> PathBuf {
            self.top.join("alice").join(APP_DATA).join(path)
        }

        /// The path of `path` in the folder of her apps.
        fn out(&self, path: &str) -> PathBuf {
            PathBuf::from(self.store.own_path(self.user.uid)).join(path)
        }

        fn bring(&self) {
            let names = [NOTES, MAIL].map(|(id, name)| (id.to_string(), name.to_string()));
            self.store.bring_all(&self.user, &Names(names.into()));
        }

        /// What a run of `app` at `version` is given, with the data of
        /// `others`.
        fn run(
            &self,
            (id, folder): (&str, &str),
            version: &str,
            others: &[(&str, &str)],
        ) -> Result<Given, String> {
            let tree = Tree(Dir::open("/").unwrap());
            let others: Vec<(String, String)> =
                others.iter().map(|(id, folder)| (id.to_string(), folder.to_string())).collect();
            self.store.give(&tree, &self.user, Runs { id, folder, version }, &others)
        }
    }

    /// Writes `text` to `path`, whose folders are made.
    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn text(path: &Path) -> Option<String> {
        fs::read_to_string(path).ok()
    }

    fn inode(path: &Path) -> u64 {
        fs::symlink_metadata(path).unwrap().ino()
    }

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
    }

    /// The names in `path`, sorted.
    fn names_in(path: &Path) -> Vec<String> {
        let entries = fs::read_dir(path).unwrap().flatten();
        let mut names: Vec<String> =
            entries.map(|entry| entry.file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_run_is_given_its_folder_where_nobody_else_passes() {
        let machine = Machine::new("given");
        let given = machine.run(NOTES, "1.0", &[]).unwrap();
        assert_eq!(given.notes, [""; 0]);
        let [(id, name, fd)] = &given.folders[..] else { panic!("one folder") };
        assert_eq!((id.as_str(), name.as_str()), NOTES);
        let handed = fs::File::from(fd.try_clone().unwrap()).metadata().unwrap();
        assert_eq!(handed.ino(), inode(&machine.out("notes")));
        for folder in [machine.top.join(".app-data"), machine.out(""), machine.out("notes")] {
            assert_eq!(mode(&folder), 0o700, "{}", folder.display());
        }
        assert!(!machine.home("").exists(), "nothing is made in the home");
        // Opened to others since, as a backup put back may leave them.
        fs::set_permissions(machine.out(""), fs::Permissions::from_mode(0o755)).unwrap();
        machine.run(NOTES, "1.0", &[]).unwrap();
        assert_eq!(mode(&machine.out("")), 0o700);
    }

    #[test]
    fn what_apps_kept_in_the_home_moves_with_its_copies_to_the_apps_names() {
        let machine = Machine::new("moves");
        put(&machine.home("org.example.notes/notes.db"), "by its ID");
        put(&machine.home(".snapshots/org.example.notes/1.0/notes.db"), "as 1.0 left it");
        put(&machine.home("mail/inbox"), "by its name");
        put(&machine.home(".set-aside/mail-2026-11-20/data/inbox"), "of another publisher");
        // What is no app's stays, as what is in it is any program's.
        put(&machine.home("linux/hello/state"), "of linux run");
        put(&machine.home("org.example.gone/x"), "of no app with a name");
        let kept = inode(&machine.home("org.example.notes"));
        machine.bring();
        assert_eq!(text(&machine.out("notes/notes.db")).as_deref(), Some("by its ID"));
        assert_eq!(inode(&machine.out("notes")), kept, "a rename");
        let copy = machine.out(".snapshots/notes/1.0/notes.db");
        assert_eq!(text(&copy).as_deref(), Some("as 1.0 left it"));
        assert_eq!(text(&machine.out("mail/inbox")).as_deref(), Some("by its name"));
        assert!(machine.out(".set-aside/mail-2026-11-20/data/inbox").exists());
        assert_eq!(names_in(&machine.home("")), ["linux", "org.example.gone"]);
        // Again, with nothing left to move.
        machine.bring();
        assert_eq!(names_in(&machine.out(".set-aside")), ["mail-2026-11-20"]);
    }

    #[test]
    fn what_an_app_has_out_of_the_home_is_kept_and_the_homes_is_set_aside() {
        let machine = Machine::new("taken");
        machine.run(NOTES, "1.0", &[]).unwrap();
        put(&machine.out("notes/notes.db"), "what the app keeps");
        put(&machine.home("notes/notes.db"), "from a backup");
        put(&machine.home(".snapshots/notes/0.9/notes.db"), "and its copy");
        machine.bring();
        let kept = text(&machine.out("notes/notes.db"));
        assert_eq!(kept.as_deref(), Some("what the app keeps"));
        let aside = machine.out(".set-aside").join(aside_name("notes", now()));
        assert_eq!(text(&aside.join("data/notes.db")).as_deref(), Some("from a backup"));
        assert!(aside.join("snapshots/0.9/notes.db").exists());
        assert!(!machine.home("notes").exists());
        assert!(!machine.out(".snapshots/notes/0.9").exists());
    }

    #[test]
    fn nothing_that_held_the_folder_in_the_home_holds_the_one_out_of_it() {
        // A program of the person's runs, and may have a file of it open.
        let mut machine = Machine::new("held");
        machine.store.runs = |_| true;
        put(&machine.home("notes/notes.db"), "hers");
        let held = inode(&machine.home("notes/notes.db"));
        machine.bring();
        assert_eq!(text(&machine.out("notes/notes.db")).as_deref(), Some("hers"));
        assert_ne!(inode(&machine.out("notes/notes.db")), held);
        assert!(!machine.home("notes").exists());
        // A file of it has another name, in a folder of hers.
        machine.store.runs = |_| false;
        put(&machine.home("mail/old/inbox"), "hers");
        fs::hard_link(machine.home("mail/old/inbox"), machine.top.join("alice/name")).unwrap();
        machine.bring();
        assert_ne!(inode(&machine.out("mail/old/inbox")), inode(&machine.top.join("alice/name")));
        assert_eq!(names_in(&machine.out("")), [".set-aside", ".snapshots", "mail", "notes"]);
    }

    thread_local! {
        /// The folder that [`began_meanwhile`] looks for.
        static HELD: std::cell::RefCell<PathBuf> = const { std::cell::RefCell::new(PathBuf::new()) };
    }

    /// Whether a program of the person's runs that began when `HELD` was
    /// there for the last time, and opened it.
    fn began_meanwhile(_uid: u32) -> bool {
        HELD.with_borrow(|held| !held.exists())
    }

    #[test]
    fn a_program_that_starts_as_the_folder_moves_does_not_hold_it_after() {
        let mut machine = Machine::new("meanwhile");
        machine.store.runs = began_meanwhile;
        for path in ["notes/notes.db", ".snapshots/notes/1.0/notes.db"] {
            put(&machine.home(path), "hers");
        }
        let held = ["notes/notes.db", ".snapshots/notes/1.0/notes.db"]
            .map(|path| (path, fs::File::open(machine.home(path)).unwrap()));
        HELD.set(machine.home("notes"));
        machine.bring();
        let (path, file) = &held[0];
        assert_eq!(text(&machine.out(path)).as_deref(), Some("hers"));
        assert_ne!(inode(&machine.out(path)), file.metadata().unwrap().ino());
        assert_eq!(names_in(&machine.out("")), [".set-aside", ".snapshots", "notes"]);
        // So with the copies, one of which may be its data again.
        let mut machine = Machine::new("meanwhile-copies");
        machine.store.runs = began_meanwhile;
        let copies = machine.home(".snapshots/notes");
        put(&copies.join("1.0/notes.db"), "hers");
        let held = inode(&copies.join("1.0/notes.db"));
        HELD.set(copies);
        machine.bring();
        let copy = machine.out(".snapshots/notes/1.0/notes.db");
        assert_eq!(text(&copy).as_deref(), Some("hers"));
        assert_ne!(inode(&copy), held);
        assert_eq!(names_in(&machine.out(".snapshots")), ["notes"]);
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "a name on Dukovo is text")]
    fn a_file_with_a_name_that_is_no_text_is_looked_at_like_any() {
        use std::os::unix::ffi::OsStrExt;
        let machine = Machine::new("bytes");
        let odd = machine.home("mail").join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
        put(&odd, "hers");
        fs::hard_link(&odd, machine.top.join("alice/name")).unwrap();
        machine.bring();
        let out = machine.out("mail").join(odd.file_name().unwrap());
        assert_eq!(text(&out).as_deref(), Some("hers"));
        assert_ne!(inode(&out), inode(&machine.top.join("alice/name")));
    }

    #[test]
    fn a_machine_that_stops_at_any_point_of_a_move_loses_nothing() {
        for runs in [|_| false, |_| true] {
            let mut changes = 0;
            loop {
                let mut machine = Machine::new("stops");
                machine.store.runs = runs;
                put(&machine.home("notes/a/notes.db"), "hers");
                put(&machine.home(".snapshots/notes/0.9/notes.db"), "as 0.9 left it");
                put(&machine.home(".snapshots/notes/.ran"), "1.0\n");
                let stopped = stops::tests::stopped_after(changes, || machine.bring());
                // Whatever it was called, one that is whole is there.
                let tops = [machine.home(""), machine.out("")];
                let anywhere = |path: &str, whole: &str| {
                    let on_the_way = path.replacen("notes", &format!("{ARRIVING}notes"), 1);
                    let places =
                        tops.iter().flat_map(|top| [top.join(path), top.join(&on_the_way)]);
                    places.into_iter().any(|place| text(&place).as_deref() == Some(whole))
                };
                assert!(anywhere("notes/a/notes.db", "hers"), "{changes}");
                assert!(anywhere(".snapshots/notes/0.9/notes.db", "as 0.9 left it"), "{changes}");
                // And the app finds it as it runs next.
                machine.run(NOTES, "1.0", &[]).unwrap();
                let data = text(&machine.out("notes/a/notes.db"));
                assert_eq!(data.as_deref(), Some("hers"), "{changes}");
                let copy = text(&machine.out(".snapshots/notes/0.9/notes.db"));
                assert_eq!(copy.as_deref(), Some("as 0.9 left it"), "{changes}");
                machine.bring();
                assert!(!machine.home("notes").exists(), "{changes}");
                let names = names_in(&machine.out(""));
                assert_eq!(names, [".set-aside", ".snapshots", "notes"], "{changes}");
                if !stopped {
                    break;
                }
                changes += 1;
            }
            assert!(changes >= 4, "each rename was stopped before: {changes}");
        }
    }

    #[test]
    fn a_home_on_a_disk_of_its_own_is_copied_and_then_emptied() {
        // A tmpfs, as a rule, and so another disk than the tests' folder.
        let other = Path::new("/dev/shm").join(format!("app-data-{}", std::process::id()));
        let mut machine = Machine::new("disks");
        if fs::create_dir_all(&other).is_err()
            || fs::metadata(&other).unwrap().dev() == fs::metadata(&machine.top).unwrap().dev()
        {
            return;
        }
        machine.user.home = other.display().to_string();
        for changes in 0.. {
            let data = other.join(APP_DATA).join("notes/notes.db");
            put(&data, "hers");
            let stopped = stops::tests::stopped_after(changes, || machine.bring());
            let out = machine.out("notes/notes.db");
            assert!(text(&data).or(text(&out)).as_deref() == Some("hers"), "{changes}");
            machine.run(NOTES, "1.0", &[]).unwrap();
            assert_eq!(text(&out).as_deref(), Some("hers"), "{changes}");
            machine.bring();
            assert!(!other.join(APP_DATA).exists(), "{changes}");
            fs::remove_dir_all(machine.out("")).unwrap();
            if !stopped {
                break;
            }
        }
        fs::remove_dir_all(&other).unwrap();
    }

    #[test]
    fn where_data_is_stays_the_same_until_the_machine_starts_again() {
        let live = Machine::new("answer").top.join("live");
        let socket = live.join("socket");
        for first in [true, false] {
            fs::create_dir_all(&live).unwrap();
            assert_eq!(out_of_homes(&socket, || first), first);
            fs::write(&socket, "").unwrap();
            // An update wrote the other slot meanwhile.
            assert_eq!(out_of_homes(&socket, || !first), first);
            // One that says nothing moves nothing.
            fs::write(live.join(ANSWER), "ou").unwrap();
            assert!(!out_of_homes(&socket, || true));
            fs::remove_file(live.join(ANSWER)).unwrap();
            fs::create_dir(live.join(ANSWER)).unwrap();
            assert!(!out_of_homes(&socket, || true), "it cannot be read");
            fs::remove_dir_all(&live).unwrap();
        }
        // It could not be written, and an app has its folder in the home.
        fs::create_dir_all(live.join("app-data.partial")).unwrap();
        assert!(!out_of_homes(&socket, || false));
        fs::write(&socket, "").unwrap();
        assert!(!out_of_homes(&socket, || true));
        fs::remove_dir_all(live.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_account_whose_apps_are_not_handed_their_data_keeps_it_in_its_home() {
        let mut machine = Machine::new("root");
        machine.store.given = |_| false;
        put(&machine.home("notes/notes.db"), "root's");
        machine.bring();
        let named = machine.store.with(&machine.user, NOTES, |place| Ok(place.path.clone()));
        assert_eq!(
            named,
            Ok(Some(machine.home("").display().to_string().trim_end_matches('/').into()))
        );
        assert_eq!(text(&machine.home("notes/notes.db")).as_deref(), Some("root's"));
        assert!(!machine.out("").exists());
    }

    #[test]
    fn a_copy_that_fails_or_was_cut_leaves_the_home_as_it_was() {
        let mut machine = Machine::new("cut");
        machine.store.runs = |_| true;
        put(&machine.home("notes/a/notes.db"), "hers");
        // Folders deeper than any are copied, so nothing is removed.
        let odd = machine.home("notes/deep");
        fs::create_dir_all(odd.join("d/".repeat(DEPTH_MAX + 1))).unwrap();
        machine.bring();
        assert_eq!(text(&machine.home("notes/a/notes.db")).as_deref(), Some("hers"));
        assert!(!machine.out("notes").exists());
        // The app does not start without what it kept, and says where it is.
        let why = machine.run(NOTES, "1.0", &[]).err().unwrap();
        assert!(why.contains(&machine.home("notes").display().to_string()), "{why}");
        assert!(!machine.out("notes").exists());
        // The next try takes away what the machine stopped in.
        fs::remove_dir_all(&odd).unwrap();
        put(&machine.out(".coming-notes/half"), "a part");
        machine.bring();
        assert_eq!(names_in(&machine.out("notes")), ["a"]);
        assert_eq!(names_in(&machine.out("")), [".set-aside", ".snapshots", "notes"]);
    }

    #[test]
    fn a_link_or_a_file_in_the_home_is_no_data() {
        let machine = Machine::new("link");
        put(&machine.top.join("elsewhere/secret"), "root's");
        fs::create_dir_all(machine.home("")).unwrap();
        symlink(machine.top.join("elsewhere"), machine.home("notes")).unwrap();
        put(&machine.home("mail"), "a file");
        machine.bring();
        machine.run(NOTES, "1.0", &[]).unwrap();
        assert_eq!(names_in(&machine.out("notes")), [""; 0]);
        assert!(machine.top.join("elsewhere/secret").exists());
        assert_eq!(names_in(&machine.home("")), ["mail", "notes"]);
        // Nor is a home's app-data that is a link.
        fs::remove_dir_all(machine.home("")).unwrap();
        put(&machine.top.join("elsewhere/mail/inbox"), "root's");
        symlink(machine.top.join("elsewhere"), machine.top.join("alice").join(APP_DATA)).unwrap();
        machine.bring();
        assert!(!machine.out("mail").exists());
    }

    #[test]
    fn a_run_moves_what_the_app_kept_before_its_name_was_known() {
        let machine = Machine::new("again");
        put(&machine.home("org.example.notes/notes.db"), "from before");
        put(&machine.home("mail/inbox"), "from before");
        let given = machine.run(NOTES, "1.0", &[MAIL]).unwrap();
        assert_eq!(text(&machine.out("notes/notes.db")).as_deref(), Some("from before"));
        assert_eq!(given.folders.len(), 2);
        assert!(machine.out("mail/inbox").exists() && !machine.home("mail").exists());
        // What a program puts there after is not looked at.
        put(&machine.home("notes/notes.db"), "planted");
        machine.run(NOTES, "1.0", &[]).unwrap();
        assert_eq!(text(&machine.out("notes/notes.db")).as_deref(), Some("from before"));
        assert!(machine.home("notes/notes.db").exists());
    }

    #[test]
    fn the_folders_of_others_come_after_its_own_and_only_those_with_data() {
        let machine = Machine::new("others");
        machine.run(MAIL, "1.0", &[]).unwrap();
        let none = ("org.example.none", "none");
        let given = machine.run(NOTES, "1.0", &[none, NOTES, MAIL]).unwrap();
        let folders: Vec<&str> = given.folders.iter().map(|(_, name, _)| name.as_str()).collect();
        assert_eq!(folders, ["notes", "mail"]);
        assert!(!machine.out("none").exists());
    }

    /// What a command is given of `app`, which it `reach`es.
    fn lent(machine: &Machine, app: (&str, &str), reach: &Reach) -> Result<u64, String> {
        let tree = Tree(Dir::open("/").unwrap());
        let (name, fd) = machine.store.lend(&tree, &machine.user, app, reach)?;
        assert_eq!(name, app.1);
        Ok(fs::File::from(fd).metadata().unwrap().ino())
    }

    #[test]
    fn a_command_is_lent_the_folder_the_app_has_and_makes_none() {
        let machine = Machine::new("lent");
        for reach in [Reach::Read, Reach::Change] {
            let why = lent(&machine, NOTES, &reach).unwrap_err();
            assert_eq!(why, "this computer has no data of org.example.notes");
        }
        assert!(!machine.out("notes").exists());
        machine.run(NOTES, "1", &[]).unwrap();
        for reach in [Reach::Read, Reach::Change] {
            assert_eq!(lent(&machine, NOTES, &reach), Ok(inode(&machine.out("notes"))));
        }
        assert!(lent(&machine, MAIL, &Reach::Read).is_err(), "another app's");
    }

    #[test]
    fn a_command_is_lent_a_snapshot_s_folder_by_that_snapshot_s_name() {
        let machine = Machine::new("lent-snapshot");
        machine.run(NOTES, "1", &[]).unwrap();
        let daily = Reach::Snapshot("daily".into());
        assert!(lent(&machine, NOTES, &daily).unwrap_err().contains("no snapshot daily"));
        let kept = machine.top.join(format!("snapshots/daily/.app-data/{}", machine.user.uid));
        put(&kept.join("notes/a"), "before");
        assert_eq!(lent(&machine, NOTES, &daily), Ok(inode(&kept.join("notes"))));
        let why = lent(&machine, MAIL, &daily).unwrap_err();
        assert_eq!(why, "the snapshot daily has no data of org.example.mail");
        // A link there leads nowhere.
        symlink(kept.join("notes"), kept.join("mail")).unwrap();
        assert!(lent(&machine, MAIL, &daily).is_err());
    }

    #[test]
    fn another_version_finds_its_data_with_a_copy_kept_beside_it() {
        let machine = Machine::new("carried");
        machine.run(NOTES, "1.0", &[]).unwrap();
        put(&machine.out("notes/notes.db"), "as 1.0 left it");
        let notes = machine.run(NOTES, "1.1", &[]).unwrap().notes;
        assert!(notes.len() == 1 && notes[0].contains("the data 1.0 left"), "{notes:?}");
        put(&machine.out("notes/notes.db"), "as 1.1 left it");
        let copy = machine.out(".snapshots/notes/1.0/notes.db");
        assert_eq!(text(&copy).as_deref(), Some("as 1.0 left it"));
        // Back to the version before, which finds what it left.
        let given = machine.run(NOTES, "1.0", &[]).unwrap();
        assert_eq!(given.notes.len(), 1, "{:?}", given.notes);
        assert_eq!(text(&machine.out("notes/notes.db")).as_deref(), Some("as 1.0 left it"));
    }

    #[test]
    fn an_app_whose_data_cannot_come_back_does_not_start() {
        let machine = Machine::new("full");
        for (version, left) in [("1.0", "as 1.0 left it"), ("1.1", "as 1.1 left it")] {
            machine.run(NOTES, version, &[]).unwrap();
            put(&machine.out("notes/notes.db"), left);
        }
        stops::tests::on_a_full_disk(|| {
            let why = machine.run(NOTES, "1.0", &[]).err().unwrap();
            let not = "org.example.notes 1.0 does not start, as its data may be another version's";
            assert!(why.starts_with(not), "{why}");
        });
        assert_eq!(text(&machine.out("notes/notes.db")).as_deref(), Some("as 1.1 left it"));
        machine.run(NOTES, "1.0", &[]).unwrap();
        assert_eq!(text(&machine.out("notes/notes.db")).as_deref(), Some("as 1.0 left it"));
        let kept = text(&machine.out(".snapshots/notes/1.1/notes.db"));
        assert_eq!(kept.as_deref(), Some("as 1.1 left it"));
    }

    #[test]
    fn data_stays_in_the_home_until_every_release_here_finds_it_out_of_it() {
        let mut machine = Machine::new("older");
        machine.store.in_force = false;
        put(&machine.home("notes/notes.db"), "hers");
        machine.bring();
        let given = machine.run(NOTES, "1.0", &[]).unwrap();
        let handed = fs::File::from(given.folders[0].2.try_clone().unwrap());
        assert_eq!(handed.metadata().unwrap().ino(), inode(&machine.home("notes")));
        machine.run(MAIL, "1.0", &[]).unwrap();
        assert!(machine.home("mail").exists() && !machine.out("").exists());
        // Once it is out it stays out, whatever is installed beside.
        machine.store.in_force = true;
        machine.bring();
        machine.store.in_force = false;
        machine.run(NOTES, "1.0", &[]).unwrap();
        assert!(!machine.home("").exists(), "nothing of it is in the home");
        assert_eq!(text(&machine.out("notes/notes.db")).as_deref(), Some("hers"));
    }

    #[test]
    fn an_app_that_goes_with_its_data_leaves_none_in_either_place() {
        let machine = Machine::new("purge");
        machine.run(NOTES, "1.0", &[]).unwrap();
        machine.run(NOTES, "1.1", &[]).unwrap();
        machine.run(MAIL, "1.0", &[]).unwrap();
        put(&machine.home("org.example.notes/notes.db"), "left there");
        for path in [".arriving-notes/x", ".coming-notes/x", ".snapshots/.arriving-notes/x"] {
            put(&machine.out(path), "on its way as the machine stopped");
        }
        let gone = machine.store.purge(&machine.user, NOTES).unwrap();
        let there = [machine.out("notes"), machine.home("org.example.notes")];
        assert_eq!(gone, there.map(|path| path.display().to_string()));
        assert_eq!(names_in(&machine.out(".snapshots")), ["mail"]);
        assert_eq!(names_in(&machine.out("")), [".snapshots", "mail"]);
        assert_eq!(machine.store.purge(&machine.user, NOTES), Ok(Vec::new()));
    }

    #[test]
    fn work_in_an_apps_data_finds_none_of_it_left_in_the_home() {
        let machine = Machine::new("work");
        assert_eq!(machine.store.with(&machine.user, NOTES, |_| Ok(())), Ok(None));
        put(&machine.home("notes/notes.db"), "hers");
        let seen = machine.store.with(&machine.user, NOTES, |place| {
            assert_eq!(place.owner, root());
            place.dir.names().map_err(|e| e.to_string())
        });
        assert!(seen.unwrap().unwrap().contains(&"notes".to_string()));
        assert!(!machine.home("notes").exists());
    }
}
