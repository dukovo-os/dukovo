// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Saving: what an app made beside its file takes the file's place.
//!
//! The app renames one over the other, as programs do, but the two are on
//! different drives as likely as not. So the new one is copied beside the old
//! one under a name that says that it is not whole ([`names::part`]), gets
//! the old one's rights, access lists and notes, is written out, and takes its
//! name in one step. After a power cut the person has the old file or the
//! new one, and a part that docd finds and removes when it starts next.
//!
//! Only where nothing can be made beside the old file, or where the new one
//! would belong to somebody else than the old one did, is it written in
//! place. Docd's own folder has what it held until all of the new is on the
//! disk or all of the old is back there, so that a full disk, a power cut or
//! a drive that is pulled out halfway costs nobody the file.
//!
//! All of this takes its time on a slow drive. What another program made of
//! the file meanwhile stays, and the app hears EBUSY ([`changed`]). The file
//! has the time that the app's own had, by which the app knows it again.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock, RwLockReadGuard};
use std::time::{Duration, SystemTime};

use file_job::files::{Dress, Facts, Files, Held, Kind, ListsFrom, reach};
use file_job::system::System;
use file_job::why::error;
use file_types::marks::mark_saved;
use file_work::plan::{Moment, Seen};
use file_work::said::NotKept;
use file_work::{names, split};
use sysapi::fs::{Time, set_times_of};

use super::{Place, Tree, open_file};
use crate::report::report;
use crate::who::App;

/// How much is copied at a time where the drive cannot share data.
const PIECE: usize = 1 << 20;

/// Marks the parts that docd makes, as a job's have its own mark.
const MARK: u32 = 0x646f_6364;

/// What a file in a run's folder is called that says where a part is.
const PARTS: &str = "part-";

/// What a file there is called that has what a file held that is written in
/// place, and those with the same number that say which file that is, and as
/// what a write that failed left it.
const OLD: &str = "old-";
const OVER: &str = "over-";
const LEFT: &str = "left-";

/// How long after docd began to write a file in place that file can still be
/// what it wrote, where nobody noted how it was left: after a power cut, or
/// on a drive that was taken away. One that was changed later is somebody
/// else's work.
const WRITES_FOR: Duration = Duration::from_hours(1);

/// Held by who saves a file, and alone by who puts one back, which would else
/// write over what is saved in that moment.
static TURN: RwLock<()> = RwLock::new(());

/// Keeps every file as it is but for what is saved, until this goes.
pub(crate) fn saving() -> RwLockReadGuard<'static, ()> {
    TURN.read().unwrap_or_else(PoisonError::into_inner)
}

impl Tree {
    /// Has what the app made at `made`, which has `facts`, be the file at
    /// `target`. An old one is replaced only if `replace` says so.
    ///
    /// # Errors
    ///
    /// Why it cannot be. Then the old file is as it was, unless the drive
    /// fails at last, as its name is written out: then the new one is there,
    /// and may not be on the disk.
    pub(super) fn save(
        &self,
        made: &Place,
        facts: &Facts,
        target: &Place,
        replace: bool,
    ) -> io::Result<()> {
        let from = open_file(&made.folder, &made.name, false)?;
        let _turn = saving();
        let old = System.facts(&target.folder, &target.name)?;
        match &old {
            Some(old) if old.kind != Kind::File => return Err(error(libc::EISDIR)),
            Some(_) if !replace => return Err(error(libc::EEXIST)),
            Some(old) if old.owner.0 != sysapi::process::uid() => {
                self.write_in_place(&from, facts, target, old)?;
                self.is_saved(target);
                return Ok(());
            }
            _ => {}
        }
        match self.put_beside(&from, facts, target, old.as_ref()) {
            // A folder where nothing new can be made, or whose files cannot
            // get the group of this one, but the file can be written.
            Err(why) if matches!(why.raw_os_error(), Some(libc::EACCES | libc::EPERM)) => {
                let old = old.as_ref().ok_or(why)?;
                self.write_in_place(&from, facts, target, old)?;
            }
            // Another program made one there meanwhile.
            Err(why) if replace && why.kind() == io::ErrorKind::AlreadyExists => {
                return Err(changed());
            }
            put => put?,
        }
        self.is_saved(target);
        Ok(())
    }

    fn is_saved(&self, target: &Place) {
        // It is whole, whatever an earlier run left of it.
        let runs = self.store.parent().and_then(|runs| fs::read_dir(runs).ok());
        for run in runs.into_iter().flatten().flatten() {
            let run = run.path();
            let of = halves(&run).filter(|(_, path)| *path == target.path);
            of.for_each(|(number, _)| forget(&run, &number));
        }
        let now = (self.common.now)();
        let _ = self.common.hands.use_again(&self.app, target.number, now);
        self.common.recents.used(std::slice::from_ref(&target.path), Some(&self.app.key.id), now);
    }

    /// Writes `from`, which has `facts`, over what `target` holds, as long as
    /// that is the file `old`.
    fn write_in_place(
        &self,
        from: &File,
        facts: &Facts,
        target: &Place,
        old: &Facts,
    ) -> io::Result<()> {
        let to = open_file(&target.folder, &target.name, true)?;
        // One that an error left half written is still to be put back, unless
        // somebody mended it since.
        let before = halves(&self.store).find(|(_, path)| *path == target.path);
        let before = before.filter(|(number, _)| {
            is_as_left(&self.store, number, &to).unwrap_or(true) || {
                forget(&self.store, number);
                false
            }
        });
        let number = match before {
            Some((number, _)) => {
                is_still(target, old)?;
                writes_again(&self.store, &number)?;
                Some(number)
            }
            // What the person may write and not read cannot be kept.
            None => {
                let held = open_file(&target.folder, &target.name, false).ok();
                let number = held.map(|held| self.keep(&held, &target.path)).transpose()?;
                is_still(target, old).inspect_err(|_| {
                    number.iter().for_each(|number| forget(&self.store, number));
                })?;
                number
            }
        };
        let written = write_over(from, &to, facts.seen.size).and_then(|()| {
            has_time(&to, facts);
            to.sync_all()
        });
        if let Some(number) = number {
            if written.is_ok() {
                forget(&self.store, &number);
            } else {
                note_left(&self.store, &number, &to);
                put_back(&self.store, true);
            }
        }
        written
    }

    /// Keeps what `old`, the file at `path`, holds until it is written, and
    /// gives the number by which it is kept.
    fn keep(&self, old: &File, path: &str) -> io::Result<String> {
        let number = System.random().to_string();
        let keep = || {
            let to = File::create_new(self.store.join(format!("{OLD}{number}")))?;
            copy(old, &to, System.facts_of(Held::File(old))?.seen.size)?;
            self.disk.sync(&to)?;
            let mut over = File::create_new(self.store.join(format!("{OVER}{number}")))?;
            over.write_all(path.as_bytes())?;
            over.sync_all()?;
            File::open(&self.store)?.sync_all()
        };
        if let Err(why) = keep() {
            forget(&self.store, &number);
            return Err(why);
        }
        Ok(number)
    }

    /// Copies `from` beside `target` and gives the copy its name.
    fn put_beside(
        &self,
        from: &File,
        facts: &Facts,
        target: &Place,
        old: Option<&Facts>,
    ) -> io::Result<()> {
        let random = System.random();
        let part = names::part(&target.name, MARK, random);
        // Known before it is there, so that it is found after a crash.
        let known = self.store.join(format!("{PARTS}{random}"));
        let (folder, _) = split(&target.path).ok_or_else(|| error(libc::EINVAL))?;
        fs::write(&known, file_work::join(folder, &part))?;
        let put = self.put(from, facts, target, old, &part);
        // One that cannot be removed, as when the drive was taken away, is
        // found by what is known of it, as after a crash.
        if put.is_ok() || is_gone(System.remove(&target.folder, &part)) {
            let _ = fs::remove_file(&known);
        }
        put
    }

    fn put(
        &self,
        from: &File,
        facts: &Facts,
        target: &Place,
        old: Option<&Facts>,
        part: &str,
    ) -> io::Result<()> {
        // Nobody else reads it until it has the old one's rights. A file that
        // is new has those of any new file there.
        let mode = if old.is_some() { 0o600 } else { facts.mode & 0o777 };
        let to = System.create(&target.folder, part, mode)?;
        copy(from, &to, facts.seen.size)?;
        if let Some(old) = old {
            let dress = Dress {
                mode: old.mode & 0o777,
                owner: (System.facts_of(Held::File(&to))?.owner != old.owner).then_some(old.owner),
                lists: ListsFrom::SourceAlone,
                accessed: facts.seen.modified,
                modified: facts.seen.modified,
            };
            // One that the person may write and not read keeps its notes to
            // itself.
            let was = open_file(&target.folder, &target.name, false).ok();
            let lost = System.dress(was.as_ref().map(Held::File), Held::File(&to), &dress)?;
            // Else those who shared the file could not write it any more, and
            // the group of the folder could.
            let is = System.facts_of(Held::File(&to))?;
            if (is.owner, is.mode & 0o777) != (old.owner, old.mode & 0o777) {
                return Err(error(libc::EPERM));
            }
            if lost.contains(&NotKept::Notes) {
                report(&format!("{}: its extended attributes are not kept", target.path));
            }
        } else {
            is_new(&self.app, &to);
            has_time(&to, facts);
        }
        self.disk.sync(&to)?;
        drop(to);
        if let Some(old) = old {
            is_still(target, old)?;
            self.disk.replace(&target.folder, part, &target.name)?;
        } else {
            self.disk.rename(&target.folder, part, &target.name)?;
        }
        self.disk.sync_folder(&target.folder)
    }
}

/// Whether `target` is still the file `old`, as nobody changed it since.
fn is_still(target: &Place, old: &Facts) -> io::Result<()> {
    let is = System.facts(&target.folder, &target.name)?;
    is.filter(|is| is.seen == old.seen).map(|_| ()).ok_or_else(changed)
}

/// What the app hears where another program changed the file meanwhile. The
/// kernel has a name for this number, so it reaches the app as it is, and a
/// save fails with it for no other reason.
fn changed() -> io::Error {
    error(libc::EBUSY)
}

/// Has `file` say that it was changed when that with `facts` was.
fn has_time(file: &File, facts: &Facts) {
    let Moment(seconds, nanoseconds) = facts.seen.modified;
    let at = Time::At { seconds, nanoseconds };
    // Only its owner can say that of a file, and some drives keep no times:
    // what is in it counts.
    let _ = set_times_of(file, at, at);
}

/// Has `to`, which is empty, hold the `size` bytes of `from`.
pub(crate) fn copy(from: &File, to: &File, size: u64) -> io::Result<()> {
    if System.share_data(from, to).is_ok() {
        return Ok(());
    }
    to.set_len(0)?;
    write_over(from, to, size)
}

/// Writes the `size` bytes of `from` over what is in `to`.
pub(crate) fn write_over(from: &File, to: &File, size: u64) -> io::Result<()> {
    let mut piece = vec![0; PIECE];
    let mut at = 0;
    while at < size {
        let read = System.read(from, at, &mut piece)?;
        if read == 0 {
            break;
        }
        System.write(to, at, &piece[..read])?;
        at += read as u64;
    }
    to.set_len(at)
}

/// Takes that `app` made a file where there was none: one from an app that
/// has the network says so from then on (ADR 1228).
pub(crate) fn is_new(app: &App, file: impl AsFd) {
    if app.network
        && let Err(why) = mark_saved(file, &app.key.id)
    {
        report(&format!("a file of {} does not say where it came from: {why}", app.key.id));
    }
}

/// Removes a copy that docd made for an app, with the folder it is alone in.
pub fn remove_copy(place: &str) {
    let removed = split(place).and_then(|(folder, _)| Some((split(folder)?, folder)));
    if let Some(((_, name), folder)) = removed
        && name.starts_with(super::COPY)
    {
        let _ = fs::remove_dir_all(folder);
    }
}

/// Removes what is in the folder `copies` of the copies that docd makes, but
/// for the ones at `kept`, which apps have.
pub fn remove_copies(copies: &Path, kept: &[String]) {
    let kept: BTreeSet<&str> =
        kept.iter().filter_map(|place| Some(split(split(place)?.0)?.1)).collect();
    for folder in fs::read_dir(copies).into_iter().flatten().flatten() {
        if folder.file_name().to_str().is_none_or(|name| !kept.contains(name)) {
            // The next docd tries again.
            let _ = fs::remove_dir_all(folder.path());
        }
    }
}

/// The files that are written in place, by what the folder of a run at `run`
/// says: the number of each, and its path.
fn halves(run: &Path) -> impl Iterator<Item = (String, String)> {
    let files = fs::read_dir(run).into_iter().flatten().flatten();
    files.filter_map(|file| {
        let number = file.file_name().to_str()?.strip_prefix(OVER)?.to_owned();
        Some((number, fs::read_to_string(file.path()).ok()?))
    })
}

/// Lets go of what a file held that is written now.
fn forget(run: &Path, number: &str) {
    // First what says that there is something to put back.
    for kept in [OVER, OLD, LEFT] {
        let _ = fs::remove_file(run.join(format!("{kept}{number}")));
    }
}

/// Has the file that is kept by `number` count as docd's from now on, as when
/// it was first written: how the last write left it says nothing of one that
/// is cut off in the next.
pub(super) fn writes_again(run: &Path, number: &str) -> io::Result<()> {
    // Its path stays as it is, since no moment may be without one.
    let over = File::options().write(true).open(run.join(format!("{OVER}{number}")))?;
    over.set_modified(SystemTime::now())?;
    over.sync_all()?;
    match fs::remove_file(run.join(format!("{LEFT}{number}"))) {
        Err(why) if why.kind() != io::ErrorKind::NotFound => return Err(why),
        _ => {}
    }
    File::open(run)?.sync_all()
}

/// Notes how a write that failed left `file`, which is kept by `number`.
fn note_left(run: &Path, number: &str, file: &File) {
    // Without a note the file counts as docd's for as long as after a crash.
    let _ = System
        .facts_of(Held::File(file))
        .and_then(|facts| Ok(serde_json::to_vec(&facts.seen)?))
        .and_then(|seen| fs::write(run.join(format!("{LEFT}{number}")), seen));
}

/// Whether nobody changed `file`, which is kept by `number`, since docd wrote
/// to it.
fn is_as_left(run: &Path, number: &str, file: &File) -> io::Result<bool> {
    let now = System.facts_of(Held::File(file))?.seen;
    let left = fs::read(run.join(format!("{LEFT}{number}")));
    let left: Option<Seen> = left.ok().and_then(|left| serde_json::from_slice(&left).ok());
    let Some(left) = left else {
        let begun = run.join(format!("{OVER}{number}")).metadata()?.modified()?;
        return Ok(file.metadata()?.modified()? <= begun + WRITES_FOR);
    };
    let is_same = now.size == left.size && now.modified == left.modified;
    // A drive that was taken away may have less of what was written than the
    // system had. Its times are then those of an earlier moment.
    Ok(is_same || now.modified.max(now.changed) <= left.modified.max(left.changed))
}

/// Has each file that is half written in place hold again what it held
/// before, which the folder of a run at `run` has. False when that has to be
/// tried again. `saves` says whether who asks is [`saving`].
pub(super) fn put_back(run: &Path, saves: bool) -> bool {
    let mut are_back = true;
    for (number, path) in halves(run) {
        match put_one_back(run, &number, &path, saves) {
            Ok(()) => forget(run, &number),
            Err(why) => {
                let old = run.join(format!("{OLD}{number}"));
                report(&format!(
                    "{path} is half written, and what it held is in {}: {why}",
                    old.display()
                ));
                are_back = false;
            }
        }
    }
    are_back
}

fn put_one_back(run: &Path, number: &str, path: &str, saves: bool) -> io::Result<()> {
    // Without a path docd ended before it had noted one, and so before it
    // wrote.
    let Some((folder, name)) = split(path) else { return Ok(()) };
    // The drive may keep whoever waits for it waiting, so no turn is held.
    let to = open_file(&reach(&System, folder)?, name, true)?;
    let _turn = (!saves).then(|| TURN.write().unwrap_or_else(PoisonError::into_inner));
    let is_saved = !run.join(format!("{OVER}{number}")).exists();
    if is_saved || !is_as_left(run, number, &to)? {
        return Ok(());
    }
    let old = File::open(run.join(format!("{OLD}{number}")))?;
    writes_again(run, number)?;
    let written = write_over(&old, &to, old.metadata()?.len()).and_then(|()| to.sync_all());
    written.inspect_err(|_| note_left(run, number, &to))
}

/// Ends what is in the folder of a run at `run`: puts back what was half
/// written, and removes the parts that were copied, and the folder. What
/// cannot be done, as for a drive that is not there, stays with what says so,
/// for the next docd to try again.
pub(super) fn end(run: &Path) {
    let mut is_over = put_back(run, false);
    for file in fs::read_dir(run).into_iter().flatten().flatten() {
        let name = file.file_name();
        let name = name.to_str().unwrap_or_default();
        let stays = if name.starts_with(PARTS) {
            let part = fs::read_to_string(file.path());
            !part.is_ok_and(|path| is_part_gone(&path))
        } else {
            let of = [OVER, OLD, LEFT].iter().find_map(|kept| name.strip_prefix(kept));
            of.is_some_and(|number| run.join(format!("{OVER}{number}")).exists())
        };
        if stays {
            is_over = false;
        } else {
            let _ = fs::remove_file(file.path());
        }
    }
    if is_over {
        let _ = fs::remove_dir_all(run);
    }
}

/// Gives what ends all that is left in `runs` now, of runs that ended with an
/// earlier docd. That may wait for a drive or another computer that does not
/// answer, so nothing else waits for it.
pub fn tidy(runs: &Path) -> impl FnOnce() + use<> {
    let runs = fs::read_dir(runs).into_iter().flatten().flatten();
    let runs: Vec<PathBuf> = runs.map(|run| run.path()).collect();
    move || runs.iter().for_each(|run| end(run))
}

/// Removes the part at `path`. False when that has to be tried again.
fn is_part_gone(path: &str) -> bool {
    let Some((folder, name)) = split(path).filter(|(_, name)| names::is_part_of(name, MARK)) else {
        return true;
    };
    reach(&System, folder).is_ok_and(|folder| is_gone(folder.unlink(name)))
}

/// Whether a file is not there any more, as `removed` says.
fn is_gone(removed: io::Result<()>) -> bool {
    removed.map_or_else(|why| why.kind() == io::ErrorKind::NotFound, |()| true)
}
