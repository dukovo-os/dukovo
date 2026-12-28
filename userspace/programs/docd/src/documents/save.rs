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
//! disk, so that a full disk or a power cut halfway costs nobody the file.

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::path::Path;
use std::time::Duration;

use file_job::files::{Dress, Facts, Files, Held, Kind, ListsFrom, reach};
use file_job::system::System;
use file_job::why::{error, is_unsupported};
use file_types::marks::mark_saved;
use file_work::said::NotKept;
use file_work::{names, split};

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
/// place, and the one with the same number that says which file that is.
const OLD: &str = "old-";
const OVER: &str = "over-";

/// How long after docd began to write a file in place that file can still be
/// what it wrote. One that was changed later is somebody else's work.
const WRITES_FOR: Duration = Duration::from_hours(1);

impl Tree {
    /// Has what the app made at `made`, which has `facts`, be the file at
    /// `target`. An old one is replaced only if `replace` says so.
    ///
    /// # Errors
    ///
    /// Why it cannot be. Then the old file is as it was.
    pub(super) fn save(
        &self,
        made: &Place,
        facts: &Facts,
        target: &Place,
        replace: bool,
    ) -> io::Result<()> {
        let from = open_file(&made.folder, &made.name, false)?;
        let old = System.facts(&target.folder, &target.name)?;
        match &old {
            Some(old) if old.kind != Kind::File => return Err(error(libc::EISDIR)),
            Some(_) if !replace => return Err(error(libc::EEXIST)),
            Some(old) if old.owner.0 != sysapi::process::uid() => {
                self.write_in_place(&from, facts.seen.size, target)?;
                self.is_saved(target);
                return Ok(());
            }
            _ => {}
        }
        match self.put_beside(&from, facts, target, old.as_ref()) {
            // A folder where nothing new can be made, or whose files cannot
            // get the group of this one, but the file can be written.
            Err(why)
                if old.is_some()
                    && matches!(why.raw_os_error(), Some(libc::EACCES | libc::EPERM)) =>
            {
                self.write_in_place(&from, facts.seen.size, target)?;
            }
            put => put?,
        }
        self.is_saved(target);
        Ok(())
    }

    fn is_saved(&self, target: &Place) {
        let now = (self.common.now)();
        let _ = self.common.hands.use_again(&self.app, target.number, now);
        self.common.recents.used(std::slice::from_ref(&target.path), Some(&self.app.key.id), now);
    }

    /// Writes `from` over what `target` holds.
    fn write_in_place(&self, from: &File, size: u64, target: &Place) -> io::Result<()> {
        let to = open_file(&target.folder, &target.name, true)?;
        // One that an error left half written is still to be put back.
        let before = halves(&self.store).find(|(_, path)| *path == target.path);
        let number = match before {
            Some((number, _)) => Some(number),
            // What the person may write and not read cannot be kept.
            None => {
                let old = open_file(&target.folder, &target.name, false).ok();
                old.map(|old| self.keep(&old, &target.path)).transpose()?
            }
        };
        let written = write_over(from, &to, size).and_then(|()| to.sync_all());
        if written.is_err() {
            put_back(&self.store);
        } else if let Some(number) = number {
            forget(&self.store, &number);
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
            to.sync_all()?;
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
        if put.is_err() {
            let _ = System.remove(&target.folder, &part);
        }
        let _ = fs::remove_file(&known);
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
        }
        to.sync_all()?;
        drop(to);
        if old.is_some() {
            System.replace(&target.folder, part, &target.name)?;
        } else {
            let named = System.rename(&target.folder, part, &target.folder, &target.name);
            named.or_else(|why| {
                // A drive that cannot promise to replace nothing.
                if is_unsupported(&why) && why.raw_os_error() != Some(libc::EXDEV) {
                    System.replace(&target.folder, part, &target.name)
                } else {
                    Err(why)
                }
            })?;
        }
        // The new name is on the disk with the next write of the drive at
        // the latest.
        let _ = target.folder.sync();
        Ok(())
    }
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
    for kept in [OVER, OLD] {
        let _ = fs::remove_file(run.join(format!("{kept}{number}")));
    }
}

/// Has each file that is half written in place hold again what it held
/// before, which the folder of a run at `run` has. False when that has to be
/// tried again.
pub(super) fn put_back(run: &Path) -> bool {
    let mut are_back = true;
    for (number, path) in halves(run) {
        let put = || -> io::Result<()> {
            let (folder, name) = split(&path).ok_or_else(|| error(libc::EINVAL))?;
            let begun = run.join(format!("{OVER}{number}")).metadata()?.modified()?;
            let to = open_file(&reach(&System, folder)?, name, true)?;
            if to.metadata()?.modified()? > begun + WRITES_FOR {
                return Ok(());
            }
            let old = File::open(run.join(format!("{OLD}{number}")))?;
            write_over(&old, &to, old.metadata()?.len())?;
            to.sync_all()
        };
        match put() {
            Ok(()) => forget(run, &number),
            Err(why) => {
                report(&format!("a file that could not be saved is half written: {why}"));
                are_back = false;
            }
        }
    }
    are_back
}

/// Removes what runs that ended with an earlier docd left in `runs`, and the
/// parts they were copying, and puts back what they were writing.
pub fn tidy(runs: &Path) {
    for run in fs::read_dir(runs).into_iter().flatten().flatten() {
        put_back(&run.path());
        for file in fs::read_dir(run.path()).into_iter().flatten().flatten() {
            let is_part = file.file_name().to_str().is_some_and(|name| name.starts_with(PARTS));
            if is_part && let Ok(path) = fs::read_to_string(file.path()) {
                remove_part(&path);
            }
        }
        let _ = fs::remove_dir_all(run.path());
    }
}

fn remove_part(path: &str) {
    if let Some((folder, name)) = split(path)
        && names::is_part_of(name, MARK)
        && let Ok(folder) = reach(&System, folder)
    {
        let _ = folder.unlink(name);
    }
}
