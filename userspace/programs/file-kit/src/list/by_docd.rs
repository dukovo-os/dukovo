// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lists that a service gives: what is in the Trash of each drive, the
//! files that were opened lately and what is in a folder that only an
//! administrator may look into, by docd(8), and the folders that others
//! share with the person, by authd(8).
//!
//! All but the third gather files of many folders, and are watched like
//! one: a watch on each folder that holds something of them. A folder of an
//! administrator is asked for once, and again when the window asks again:
//! each time the trusted prompt opens.

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::fs;
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use dukui::time::{Date, Time};
use file_work::apps::Recent;
use file_work::ask::{Refusal, Trashed};
use file_work::plan::Moment;
use file_work::said::{Entry, Why};
use file_work::shared::List;
use futures_core::Stream;
use sysapi::watch::Watch;

use super::Phase;
use super::counting::Counter;
use super::item::{Facts, InTrash, Item, What};
use super::line::{Errand, Line, Over};
use super::looking::{Eye, Folders, what};
use super::news::{Change, Told};
use crate::names::{Name, moment};
use crate::places::drive_of;
use crate::work::{Docd, Failure, NoLook};

/// How long changes to the Trash are gathered before it is asked for again.
const GATHER: Duration = Duration::from_millis(200);

/// Waits for `future`, and gives up on it when the errand is over.
fn wait_for<T>(errand: &Arc<Errand>, future: impl Future<Output = T>) -> Result<T, Over> {
    let waker = Waker::from(Arc::clone(errand));
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
            return Ok(value);
        }
        errand.sleep(None, None)?;
    }
}

/// The rows as the window has them.
struct Rows<'a> {
    errand: &'a Errand,
    rows: HashMap<Name, Arc<Item>>,
    /// Whether the window has rows of a thread before this one.
    others: bool,
}

impl Rows<'_> {
    /// Tells the window how the rows `items`, which were asked for in the
    /// turn `turn`, differ from what it has. It hears of those in `asked` in
    /// any case.
    fn show(&mut self, turn: u64, items: Vec<Item>, asked: &HashSet<Name>) -> Result<(), Over> {
        let mut old = std::mem::take(&mut self.rows);
        let mut changes = Vec::new();
        for item in items {
            let item = match old.remove(&item.key) {
                Some(before) if *before == item && !asked.contains(&item.key) => before,
                _ => {
                    let item = Arc::new(item);
                    changes.push(Change::Here(Arc::clone(&item)));
                    item
                }
            };
            self.rows.insert(Arc::clone(&item.key), item);
        }
        changes.extend(old.into_keys().map(Change::Gone));
        if !changes.is_empty() {
            self.errand.tell(Told::Rows { turn, changes })?;
        }
        if std::mem::take(&mut self.others) {
            self.errand.tell(Told::Only(self.rows.keys().cloned().collect()))?;
        }
        Ok(())
    }
}

/// Lists the folder `path` as an administrator sees it.
pub(super) fn folder(
    line: &Line,
    errand: &Arc<Errand>,
    path: &str,
    docd: &Docd,
    first: bool,
) -> Result<Infallible, Over> {
    let mut eye = Eye::new(line.language.clone());
    let mut rows = Rows { errand, rows: HashMap::new(), others: !first };
    loop {
        let turn = line.turn();
        // A person is asked, who may take their time: nothing is said of
        // waiting.
        let phase = match wait_for(errand, docd.look(path.to_owned()))? {
            Ok(entries) => {
                let items = entries.into_iter().map(|entry| looked_at(&mut eye, entry));
                rows.show(turn, items.collect(), &HashSet::new())?;
                Phase::Ready
            }
            Err(NoLook::Refused(Failure::Refused(Refusal::NotAllowed(_)))) => {
                let owner = std::fs::metadata(path).map(|status| eye.owner(status.uid()));
                Phase::Closed { owner: owner.map_or_else(|_| String::new(), |it| it.to_string()) }
            }
            Err(NoLook::Refused(refusal)) => Phase::Refused(refusal),
            Err(NoLook::Why(Why::Missing | Why::DriveGone)) => Phase::Gone,
            Err(NoLook::Why(why)) => Phase::Trouble(why),
        };
        errand.tell(Told::Phase(phase))?;
        while !line.wanted().again {
            errand.sleep(None, None)?;
        }
    }
}

/// The row of what an administrator let the person see.
fn looked_at(eye: &mut Eye, entry: Entry) -> Item {
    let what = what(entry.mode);
    let name = Name::from(entry.name);
    let facts = Facts {
        size: if what == What::File { entry.size } else { 0 },
        on_drive: 0,
        modified: entry.modified,
        mode: entry.mode,
        owner: entry.owner,
        owner_name: eye.owner(entry.owner.0),
        leads: None,
        seen: None,
        made: None,
        access: None,
    };
    eye.item(Arc::clone(&name), name, what, false).with_facts(facts)
}

/// Lists what is in the Trash of each drive, and keeps the list current.
pub(super) fn trash(
    line: &Line,
    errand: &Arc<Errand>,
    docd: &Docd,
    first: bool,
) -> Result<Infallible, Over> {
    let mut eye = Eye::new(line.language.clone());
    let (mut acts, mut act) = (pin!(docd.back()), None);
    let changed = |context: &mut Context<'_>| {
        let mut changed = false;
        while let Poll::Ready(Some(back)) = acts.as_mut().poll_next(context) {
            // What is told first is how it was all along.
            changed |= act.replace(back.clone()).is_some_and(|before| before != back);
        }
        changed
    };
    // The home's Trash is there before anything is in it.
    let home = std::env::home_dir().map(|home| home.join(file_work::trash::IN_HOME).join("files"));
    let home = home.and_then(|trash| trash.into_os_string().into_string().ok());
    let list = || Ok(wait_for(errand, docd.trashed())?.map(|there| in_trash(&mut eye, there)));
    gathered(line, errand, first, home.as_deref(), changed, list)
}

/// Lists the files that were opened or saved lately, and keeps the list
/// current.
pub(super) fn recent(
    line: &Line,
    errand: &Arc<Errand>,
    docd: &Docd,
    first: bool,
) -> Result<Infallible, Over> {
    let mut eye = Eye::new(line.language.clone());
    let (mut said, mut is_told) = (pin!(docd.recents()), false);
    let changed = |context: &mut Context<'_>| {
        let mut changed = false;
        while let Poll::Ready(Some(())) = said.as_mut().poll_next(context) {
            // The first time says only that there is a list.
            changed |= std::mem::replace(&mut is_told, true);
        }
        changed
    };
    let list = || Ok(wait_for(errand, docd.recent())?.map(|files| used(&mut eye, files)));
    gathered(line, errand, first, None, changed, list)
}

/// Shows the folders that the file `shares` says are shared with the
/// person.
pub(super) fn shared(
    line: &Line,
    errand: &Arc<Errand>,
    shares: &Path,
    first: bool,
) -> Result<Infallible, Over> {
    let mut eye = Eye::new(line.language.clone());
    let list = || {
        // Before the first sign-in after an update there is no such file.
        let shares = fs::read(shares).ok().and_then(|bytes| List::parse(&bytes).ok());
        Ok(Ok(shared_with(&mut eye, &shares.unwrap_or_default())))
    };
    let folder = shares.parent().and_then(Path::to_str);
    gathered(line, errand, first, folder, |_| false, list)
}

/// Shows the rows that `list` gives, and again each time that docd says that
/// they `changed`, that something changed in one of their folders or in the
/// folder `also`, or that the window asks.
fn gathered(
    line: &Line,
    errand: &Arc<Errand>,
    first: bool,
    also: Option<&str>,
    mut changed: impl FnMut(&mut Context<'_>) -> bool,
    mut list: impl FnMut() -> Result<Result<Vec<Item>, Failure>, Over>,
) -> Result<Infallible, Over> {
    let mut rows = Rows { errand, rows: HashMap::new(), others: !first };
    // The keys of the rows are whole paths.
    let mut counter = Counter::new(errand, "/");
    counter.allow(true);
    let mut asked = HashSet::new();
    loop {
        // The watch begins before docd is asked, so that nothing can change
        // unseen in between.
        let watch = watch(rows.rows.keys(), also);
        let turn = line.turn();
        errand.busy()?;
        let phase = match list()? {
            Ok(items) => {
                rows.show(turn, items, &std::mem::take(&mut asked))?;
                Phase::Ready
            }
            Err(refusal) => Phase::Refused(refusal),
        };
        errand.tell(Told::Phase(phase))?;
        errand.rest()?;
        count(&counter, &rows);
        let look_from = Instant::now() + GATHER;
        let waker = Waker::from(Arc::clone(errand));
        loop {
            let mut again = changed(&mut Context::from_waker(&waker));
            again |= watch
                .as_ref()
                .is_some_and(|watch| watch.changes().map_or(true, |changes| !changes.is_empty()));
            let wanted = line.wanted();
            counter.see(&wanted.seen);
            if counter.turn(wanted.sizes) {
                count(&counter, &rows);
            }
            again |= wanted.again || !wanted.look_at.is_empty();
            asked.extend(wanted.look_at);
            if again {
                break;
            }
            errand.sleep(watch.as_ref().map(AsFd::as_fd), None)?;
        }
        errand.pause(look_from.saturating_duration_since(Instant::now()))?;
    }
}

/// Has the folders among `rows` counted that were not yet.
fn count(counter: &Counter, rows: &Rows<'_>) {
    let folders = rows.rows.values().filter(|item| item.what == What::Folder);
    counter.count(folders.map(|item| Arc::clone(&item.key)).collect());
}

/// Watches the folders that hold what is at `paths`, and the folder `also`.
/// What docd does shows by what it says too; this is for what other programs
/// do.
fn watch<'a>(paths: impl Iterator<Item = &'a Name>, also: Option<&str>) -> Option<Watch> {
    let watch = Watch::new().ok()?;
    let folders = paths.filter_map(|path| Some(file_work::split(path)?.0));
    for folder in folders.chain(also).collect::<HashSet<_>>() {
        // One that is not there yet shows with the next word of docd.
        let _ = watch.folder(Path::new(folder));
    }
    Some(watch)
}

/// The rows of the files that docd says were used lately. One that is not
/// there, by now or while its drive is away, has none.
fn used(eye: &mut Eye, files: Vec<Recent>) -> Vec<Item> {
    let mut folders = Folders::default();
    let mut items = Vec::with_capacity(files.len());
    for file in files {
        let Some((folder, name)) = file_work::split(&file.path) else { continue };
        let found = folders.at(folder).and_then(|at| eye.facts(at, name).ok()?);
        // An app can have a whole folder too, which is no file.
        let Some((what, facts)) = found.filter(|(what, _)| *what != What::Folder) else { continue };
        let item = eye.item(Name::from(file.path.as_str()), Name::from(name), what, false);
        items.push(Item { opened: Some(Box::new(file.at)), ..item.with_facts(facts) });
    }
    items
}

/// The rows of the folders that `shares` says are shared with the person. A
/// folder that is gone, or on a drive that is, has none.
fn shared_with(eye: &mut Eye, shares: &List) -> Vec<Item> {
    let mut folders = Folders::default();
    // The folders above may be closed to the person but for passing
    // through, so they are named on the way and not opened.
    let Some(top) = folders.at("/") else { return Vec::new() };
    let rows = shares.with_me.iter().filter_map(|theirs| {
        let (_, name) = file_work::split(&theirs.path)?;
        let (key, name) = (Name::from(theirs.path.as_str()), Name::from(name));
        match eye.facts(top, theirs.path.trim_start_matches('/')) {
            Ok(Some((What::Folder, facts))) => {
                Some(eye.item(key, name, What::Folder, false).with_facts(facts))
            }
            Ok(_) => None,
            // It is there, and the person hears why it does not open.
            Err(_) => Some(eye.item(key, name, What::Folder, false)),
        }
    });
    rows.collect()
}

/// The rows of what docd says is in the Trash.
fn in_trash(eye: &mut Eye, trashed: Vec<Trashed>) -> Vec<Item> {
    let mut folders = Folders::default();
    let mut items = Vec::with_capacity(trashed.len());
    for thing in trashed {
        let Some((folder, there)) = file_work::split(&thing.at) else { continue };
        let found = folders.at(folder).and_then(|at| eye.facts(at, there).ok()?);
        // In the Trash a name may have a number behind it; the row has the
        // one it had before.
        let from = thing.from.as_deref().and_then(file_work::split).map(|(_, name)| name);
        let name = Name::from(from.unwrap_or(there));
        let what = found.as_ref().map(|(what, _)| *what);
        let what = what.unwrap_or(if thing.folder { What::Folder } else { What::File });
        let key = Name::from(thing.at.as_str());
        let mut item = Item { hidden: false, ..eye.item(key, name, what, false) };
        if let Some((_, facts)) = found {
            item = item.with_facts(facts);
        }
        item.trashed = Some(Arc::new(InTrash {
            deleted: thing.when.as_deref().and_then(local_time),
            goes: thing.until.map(|seconds| Moment(seconds, 0)),
            drive: drive_of(&thing.at).map(str::to_owned),
            from: thing.from,
            size: thing.size,
        }));
        items.push(item);
    }
    items
}

/// The moment that `text`, `2026-12-23T17:04:09`, is by the clocks here.
#[must_use]
pub fn local_time(text: &str) -> Option<Moment> {
    let (date, time) = text.split_once('T')?;
    let (date, time) = (date.parse::<Date>().ok()?, time.parse::<Time>().ok()?);
    Some(moment(date.at(time)))
}
