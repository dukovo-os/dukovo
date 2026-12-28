// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Trash: which one a file goes to, how it gets there, and back.

use std::collections::HashSet;
use std::io;
use std::sync::Arc;

use file_work::names::{self, NAME_MAX};
use file_work::plan::{Act, Item, Step};
use file_work::said::Why;
use file_work::trash::{ENDING, FILES, IN_HOME, INFO, Info, on_drive};
use file_work::{is_in, join, places, split};

use super::make::{give_file, give_folder};
use super::moves::{How, Went};
use super::{At, DEPTH_MAX, Done, Job, Next, Place};
use crate::bins;
use crate::files::{Dress, Facts, Files, Held, Kind, ListsFrom};
use crate::talk::Talk;
use crate::why::{because, error, is_unsupported, why};

/// How many names are tried in a Trash. Every one but the last few was used
/// by something with that name, so this many is a Trash gone wrong.
const TRIES: usize = 10_000;

/// How many letters of a moment are its day: `2026-12-23`.
const DAY: usize = 10;

/// A Trash that files can go to.
pub(super) struct Bin<F: Files> {
    /// Its `files`.
    files: At<F>,
    /// Its `info`.
    info: At<F>,
    /// The top of the drive it is for; none for the one in the home.
    top: Option<String>,
    /// Whether what goes there has to be copied: it is on the same drive,
    /// but on a filesystem of its own there, where a copy takes no room.
    carries: bool,
}

impl<F: Files, T: Talk> Job<'_, F, T> {
    pub(super) fn trash_item(&mut self, item: &Item) -> Done<()> {
        let Some((from, name, facts)) = self.source(item)? else { return Ok(()) };
        self.pace.at(&item.path);
        match self.throw_away(&from, &name, &facts)? {
            Ok(_) => self.count(),
            Err(why) => self.leave(&item.path, None, why),
        }
        Ok(())
    }

    /// The Trash for what is in the folder `at`; none where there is none.
    pub(super) fn bin_for(&mut self, at: &At<F>) -> Done<Option<Arc<Bin<F>>>> {
        if let Some(bin) = self.bins.get(&at.id.0) {
            return Ok(bin.clone());
        }
        self.listen()?;
        let bin = match self.find_bin(at) {
            Ok(bin) => bin.map(Arc::new),
            Err(e) if has_none(&e) => None,
            // It could be there the next time.
            Err(_) => return Ok(None),
        };
        self.bins.insert(at.id.0, bin.clone());
        Ok(bin)
    }

    fn find_bin(&mut self, at: &At<F>) -> io::Result<Option<Bin<F>>> {
        let drive = self.drive(at);
        if drive.remote {
            return Ok(None);
        }
        // The person's own is the one for all that is on its filesystem.
        let plan = self.plan;
        let home = self.place(&plan.person.home)?;
        if home.id.0 == at.id.0 {
            return self.home_bin(&home, false).map(Some);
        }
        let theirs = self.drive(&home);
        let shares = drive.clones && theirs.clones && theirs.source == drive.source;
        // An administrator could make a Trash anywhere on the system's own
        // drive, where nobody would look for it.
        if !(self.as_root() && shares) {
            match self.drive_bin(at) {
                Err(e) if has_none(&e) => {}
                Ok(None) => {}
                bin => return bin,
            }
        }
        if shares { self.home_bin(&home, true).map(Some) } else { Ok(None) }
    }

    /// The Trash in the person's home, made if there is none.
    fn home_bin(&mut self, home: &At<F>, carries: bool) -> io::Result<Bin<F>> {
        let mut at = Arc::clone(home);
        for part in IN_HOME.split('/') {
            at = self.enter_or_make(&at, part, 0o700)?;
        }
        self.bin_in(&at, None, carries)
    }

    /// The person's Trash at the top of the drive that `at` is on.
    fn drive_bin(&mut self, at: &At<F>) -> io::Result<Option<Bin<F>>> {
        let mut top = Arc::clone(at);
        while let Some((above, _)) = split(&top.path) {
            let above = above.to_owned();
            let above = match self.place(&above) {
                // Past a folder that is closed to the person is no top that
                // they could have a Trash in.
                Err(e) if has_none(&e) => return Ok(None),
                above => above?,
            };
            if above.id.0 != at.id.0 {
                break;
            }
            top = above;
        }
        let trash = self.enter_or_make(&top, &on_drive(self.plan.person.uid), 0o700)?;
        let owner = trash.owner.0;
        // Somebody else could have made one of that name for the person's
        // files to go into. On a drive without owners all is one's.
        if owner != self.plan.person.uid && owner != top.owner.0 {
            return Ok(None);
        }
        let path = top.path.clone();
        self.bin_in(&trash, Some(path), false).map(Some)
    }

    fn bin_in(&mut self, trash: &At<F>, top: Option<String>, carries: bool) -> io::Result<Bin<F>> {
        let files = self.enter_or_make(trash, FILES, 0o700)?;
        let info = self.enter_or_make(trash, INFO, 0o700)?;
        // A drive attached inside of it would not be this Trash.
        if files.id.0 != trash.id.0 || info.id.0 != trash.id.0 {
            return Err(error(libc::ENOTDIR));
        }
        Ok(Bin { files, info, top, carries })
    }

    /// The folder `name` in `at`, made with the permissions `mode` if there
    /// is none.
    fn enter_or_make(&mut self, at: &At<F>, name: &str, mode: u32) -> io::Result<At<F>> {
        let files = self.files;
        let enter = || files.enter(&at.folder, name);
        let folder = match enter() {
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {
                self.will_change(at);
                files.make_folder(&at.folder, name, mode)?;
                let owner = self.as_root().then_some(at.owner);
                give_folder(files, &at.folder, name, None, owner)?;
                enter()?
            }
            entered => entered?,
        };
        let facts = files.facts_of(Held::Folder(&folder))?;
        Ok(Arc::new(Place::new(folder, at.path_of(name), &facts)))
    }

    /// Puts `name` in `from` in the Trash, and gives its path there, or why
    /// it is where it was.
    pub(super) fn throw_away(
        &mut self,
        from: &At<F>,
        name: &str,
        facts: &Facts,
    ) -> Done<Result<String, Why>> {
        let path = from.path_of(name);
        let Some(bin) = self.bin_for(from)? else { return Ok(Err(Why::NoTrash)) };
        if facts.id().0 != from.id.0 {
            return Ok(Err(Why::OtherDrive));
        }
        // What is in the Trash is there already, and it cannot go into
        // itself.
        let trash = split(&bin.files.path).map_or("/", |(trash, _)| trash);
        if is_in(&path, trash) || is_in(trash, &path) {
            return Ok(Err(Why::IntoItself));
        }
        let was = match &bin.top {
            None => path.clone(),
            Some(top) if is_in(&path, top) => {
                path[top.trim_end_matches('/').len()..].trim_start_matches('/').to_owned()
            }
            Some(_) => return Ok(Err(Why::NoTrash)),
        };
        let info = Info { path: was, when: self.files.wall_clock() };
        let thrown = if bin.carries {
            // What it notes as copied is nothing to the move it may be in.
            let carried = std::mem::take(&mut self.carried);
            let thrown = self.throw_by_copy((from, name, facts), &bin, &info);
            self.carried = carried;
            thrown?
        } else {
            self.name_in_bin((from, name, facts), &bin, None, &info)?.map(|name| (name, true))
        };
        let (at, whole) = match thrown {
            Ok((thrown, whole)) => (bin.files.path_of(&thrown), whole),
            Err(why) => return Ok(Err(why)),
        };
        if !whole {
            return Ok(Ok(at));
        }
        self.gone.insert(self.hash(&path));
        let seen = if bin.carries {
            self.seen_at(&at)
        } else if self.known_drive(from).keeps_numbers() {
            Some(facts.seen)
        } else {
            self.seen_at(&at).or(Some(facts.seen))
        };
        if let Some(seen) = seen {
            self.touched.insert((seen.dev, seen.ino));
            self.note(Step::Trashed { from: path, at: at.clone(), seen });
        }
        Ok(Ok(at))
    }

    /// Copies something into the Trash, where that takes no room, and takes
    /// the old one away once the copy is whole. Gives its name there, and
    /// whether all of it went: if not, the steps of what did are noted.
    fn throw_by_copy(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        bin: &Bin<F>,
        info: &Info,
    ) -> Done<Result<(String, bool), Why>> {
        let copy = match self.copy_to_bin((from, name, facts), bin)? {
            Ok(copy) => copy,
            Err(why) => return Ok(Err(why)),
        };
        let named = self.name_in_bin((from, name, facts), bin, Some(&copy), info);
        let thrown = match named {
            Ok(Ok(thrown)) => thrown,
            failed => {
                self.drop_copy(&bin.files, &copy);
                return failed.map(|failed| failed.map(|name| (name, true)));
            }
        };
        let path = from.path_of(name);
        let old = self.hash(&path);
        if let Some(carried) = self.carried.get_mut(&old) {
            carried.name = (&*thrown).into();
        }
        let (first, left) = (self.steps.steps.len(), self.open.left.len());
        self.throwing = true;
        let taken = self.take(from, name, &bin.files.path, true, true);
        self.throwing = false;
        let mut steps = if self.again {
            self.steps.take_those_of(&path, &bin.files.path_of(&thrown))
        } else {
            self.steps.split_off(first)
        };
        if taken? != Went::Not || self.facts_at(&path).is_none() {
            return Ok(Ok((thrown, true)));
        }
        // Some of it could not go, or was changed since it was copied: that
        // stays, and is in the Trash no more.
        steps.retain(|step| match step {
            Step::Made { path, .. } => {
                if let Some((folder, name)) = split(path)
                    && let Ok(at) = self.place(folder)
                {
                    self.drop_copy(&at, name);
                }
                false
            }
            _ => true,
        });
        if steps.iter().any(|step| matches!(step, Step::Moved { .. })) {
            steps.into_iter().for_each(|step| self.note(step));
            return Ok(Ok((thrown, false)));
        }
        self.drop_copy(&bin.files, &thrown);
        let _ = self.files.remove(&bin.info.folder, &format!("{thrown}{ENDING}"));
        Ok(Err(self.unsaid(left)))
    }

    /// Gives what is to go to the Trash, or its `copy` there, a name that
    /// nothing in it has. The file that says where it was claims the name.
    fn name_in_bin(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        bin: &Bin<F>,
        copy: Option<&str>,
        info: &Info,
    ) -> Done<Result<String, Why>> {
        let path = from.path_of(name);
        let folder = facts.kind == Kind::Folder;
        self.will_change(from);
        self.will_change(&bin.files);
        let mut thrown = short_enough(name).to_owned();
        for _ in 0..TRIES {
            let note = format!("{thrown}{ENDING}");
            let named = self.write_info(bin, &note, info).and_then(|()| {
                let named = match copy {
                    Some(copy) => {
                        self.files.rename(&bin.files.folder, copy, &bin.files.folder, &thrown)
                    }
                    None => self.files.rename(&from.folder, name, &bin.files.folder, &thrown),
                };
                if named.is_err() {
                    // It says something of a file that is not there.
                    let _ = self.files.remove(&bin.info.folder, &note);
                }
                named
            });
            match named {
                Ok(()) => return Ok(Ok(thrown)),
                Err(e) => match e.raw_os_error() {
                    Some(libc::EEXIST) => thrown = names::next_within(&thrown, folder, ROOM),
                    Some(libc::EXDEV) => return Ok(Err(Why::NoTrash)),
                    _ if self.has_no_room(&e) => return Ok(Err(Why::NoTrash)),
                    _ => {
                        let left = self.open.left.len();
                        if self.failed(&path, None, &e)? == Next::LeftOut {
                            return Ok(Err(self.unsaid(left)));
                        }
                    }
                },
            }
        }
        Ok(Err(Why::Taken))
    }

    /// Whether `error` says that a Trash has no room even for the few bytes
    /// that note where a file was. Whoever deletes something then may do that
    /// to make room, so it is as if there was no Trash: it can go for good.
    fn has_no_room(&self, error: &io::Error) -> bool {
        self.plan.act == Act::Trash && why(error) == Why::Full
    }

    /// Takes the row back that [`Job::failed`] made after the first `len`,
    /// and gives its reason to whoever says it.
    pub(super) fn unsaid(&mut self, len: usize) -> Why {
        if self.open.left.len() > len {
            return self.open.left.pop().map_or(Why::NoTrash, |left| left.why);
        }
        self.open.left_more = self.open.left_more.saturating_sub(1);
        Why::NoTrash
    }

    fn write_info(&self, bin: &Bin<F>, name: &str, info: &Info) -> io::Result<()> {
        let folder = &bin.info.folder;
        let file = self.files.create(folder, name, 0o600)?;
        let owner = self.as_root().then_some(bin.info.owner);
        let written = self.files.write(&file, 0, info.to_text().as_bytes());
        let written = written.and_then(|()| give_file(self.files, &file, None, owner));
        if written.is_err() {
            let _ = self.files.remove(folder, name);
        }
        written
    }

    /// Copies `name` with all in it into the Trash, under a name that says
    /// it is not whole, and gives that. All of it shares its data with the
    /// old one, so it takes no time worth showing.
    fn copy_to_bin(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        bin: &Bin<F>,
    ) -> Done<Result<String, Why>> {
        loop {
            let copy = names::part(name, self.plan.mark, self.files.random());
            let cloned = match bin.files.look(self.files) {
                Ok(()) => self.clone_all((from, name, facts), &bin.files, &copy, 0),
                Err(e) => Ok(Err(e)),
            };
            let e = match cloned {
                Ok(Ok(())) => return Ok(Ok(copy)),
                Ok(Err(e)) if e.raw_os_error() == Some(libc::EEXIST) => continue,
                Ok(Err(e)) => e,
                Err(halt) => {
                    self.drop_copy(&bin.files, &copy);
                    return Err(halt);
                }
            };
            self.drop_copy(&bin.files, &copy);
            if self.has_no_room(&e) {
                return Ok(Err(Why::NoTrash));
            }
            let left = self.open.left.len();
            if self.failed(&from.path_of(name), None, &e)? == Next::LeftOut {
                return Ok(Err(self.unsaid(left)));
            }
        }
    }

    /// Clones `name` in `from` to `new` in `into`, each file with its owner
    /// as it is, and notes them as copied. One error ends it: a thing is in
    /// the Trash whole or not at all.
    fn clone_all(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        into: &At<F>,
        new: &str,
        depth: usize,
    ) -> Done<io::Result<()>> {
        self.listen()?;
        let cloned = if facts.id().0 != from.id.0 {
            Err(because(Why::OtherDrive))
        } else if !self.is_trusted(facts) {
            Err(because(Why::Changed))
        } else {
            match facts.kind {
                Kind::Folder => self.clone_folder((from, name, facts), into, new, depth)?,
                Kind::Link => self.clone_link((from, name, facts), into, new),
                Kind::File => self.clone_file((from, name, facts), into, new),
                Kind::Special => Err(because(Why::Special)),
            }
        };
        if cloned.is_ok() {
            self.note_carried(&from.path_of(name), facts.seen, new, How::Made, false);
        }
        Ok(cloned)
    }

    fn clone_folder(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        into: &At<F>,
        new: &str,
        depth: usize,
    ) -> Done<io::Result<()>> {
        if depth >= DEPTH_MAX {
            return Ok(Err(because(Why::TooDeep)));
        }
        let files = self.files;
        let opened = (|| {
            let folder = files.enter(&from.folder, name)?;
            let there = files.facts_of(Held::Folder(&folder))?;
            if there.id() != facts.id() {
                return Err(because(Why::Changed));
            }
            let names = files.names(&folder)?;
            files.make_folder(&into.folder, new, 0o700)?;
            let made = files.enter(&into.folder, new)?;
            let new_facts = files.facts_of(Held::Folder(&made))?;
            let source = Place::new(folder, from.path_of(name), &there);
            let made = Place::new(made, into.path_of(new), &new_facts);
            let down = into.down.clone();
            let made = Place { owner: facts.owner, fresh: true, down, ..made };
            Ok((Arc::new(source), names, Arc::new(made)))
        })();
        let (source, names, made) = match opened {
            Ok(opened) => opened,
            Err(e) => return Ok(Err(e)),
        };
        for name in names {
            let facts = match files.facts(&source.folder, &name) {
                Ok(Some(facts)) => facts,
                Ok(None) if names::is_unread(&name) => return Ok(Err(because(Why::Unnamed))),
                Ok(None) => continue,
                Err(e) => return Ok(Err(e)),
            };
            let cloned = self.clone_all((&source, &name, &facts), &made, &name, depth + 1)?;
            if cloned.is_err() {
                return Ok(cloned);
            }
        }
        let from = Some(Held::Folder(&source.folder));
        let dressed = files.dress(from, Held::Folder(&made.folder), &self.as_it_was(facts, into));
        Ok(dressed.map(|_| ()))
    }

    fn clone_link(
        &self,
        (from, name, facts): (&At<F>, &str, &Facts),
        into: &At<F>,
        new: &str,
    ) -> io::Result<()> {
        let target = self.files.target(&from.folder, name)?;
        self.files.make_link(&into.folder, new, &target)?;
        self.files.dress_link(&into.folder, new, &self.as_it_was(facts, into)).map(|_| ())
    }

    fn clone_file(
        &self,
        (from, name, facts): (&At<F>, &str, &Facts),
        into: &At<F>,
        new: &str,
    ) -> io::Result<()> {
        let old = self.files.open(&from.folder, name)?;
        let copy = self.files.create(&into.folder, new, 0o600)?;
        self.files
            .share_data(&old, &copy)
            .map_err(|e| if is_unsupported(&e) { because(Why::NoTrash) } else { e })?;
        if self.files.facts_of(Held::File(&old))?.seen != facts.seen {
            return Err(because(Why::Changed));
        }
        let dress = self.as_it_was(facts, into);
        self.files.dress(Some(Held::File(&old)), Held::File(&copy), &dress).map(|_| ())
    }

    /// How what `facts` are of is to be in the Trash. A job as root leaves
    /// it its owner: what only an administrator could throw away is not the
    /// person's to read for that.
    fn as_it_was(&self, facts: &Facts, into: &Place<F>) -> Dress {
        Dress {
            mode: facts.mode & if facts.kind == Kind::Folder { 0o3777 } else { 0o1777 },
            owner: self.as_root().then_some(facts.owner),
            lists: if into.handed().is_some() { ListsFrom::SourceAlone } else { ListsFrom::Source },
            accessed: facts.accessed,
            modified: facts.seen.modified,
        }
    }

    /// Takes a copy away again that did not come to be whole.
    pub(super) fn drop_copy(&mut self, at: &At<F>, name: &str) {
        fn drop_all<F: Files>(files: &F, folder: &F::Folder, name: &str) -> io::Result<()> {
            let Some(facts) = files.facts(folder, name)? else { return Ok(()) };
            if facts.kind != Kind::Folder {
                return files.remove(folder, name);
            }
            let inner = files.enter(folder, name)?;
            for name in files.names(&inner)? {
                drop_all(files, &inner, &name)?;
            }
            files.remove_folder(folder, name)
        }
        // What stays has a name that says it is not whole, and is found by
        // the record of the job.
        if drop_all(self.files, &at.folder, name).is_err() {
            // A drive or a server can fail once.
            let _ = drop_all(self.files, &at.folder, name);
        }
    }

    // Emptying it.

    /// Deletes what is in the Trash of the drives attached at the `tops`, or
    /// of every drive.
    pub(super) fn empty(&mut self, tops: &[Item]) -> Done<()> {
        let mut bins = bins::all(self.files, &self.plan.person);
        bins.retain(|bin| tops.is_empty() || tops.iter().any(|top| top.path == bin.drive));
        let mut items = Vec::new();
        let mut alone = Vec::new();
        for bin in &bins {
            let mut names = self.files.names(&bin.files).unwrap_or_default();
            let info = self.files.names(&bin.info).unwrap_or_default();
            let mut noted: HashSet<&str> =
                info.iter().filter_map(|note| note.strip_suffix(ENDING)).collect();
            // One that is not whole is on its way in, or is found by the
            // record of its job. Nothing says where it was.
            names.retain(|name| !names::is_part(name) || noted.contains(&**name));
            for name in &names {
                noted.remove(&**name);
            }
            alone.push(noted.into_iter().map(str::to_owned).collect::<Vec<_>>());
            items.extend(names.iter().map(|name| Item::new(join(&bin.path, name))));
        }
        self.act(&items)?;
        // What says something of a file that is not there. One of today may
        // be of a file that is right on its way in.
        let now = self.files.wall_clock();
        let day = |when: &str| when.get(..DAY).map(str::to_owned);
        for (bin, alone) in bins.iter().zip(alone) {
            for name in alone {
                if bin.info_of(self.files, &name).is_none_or(|info| day(&info.when) < day(&now)) {
                    let _ = self.files.remove(&bin.info, &format!("{name}{ENDING}"));
                }
            }
        }
        Ok(())
    }

    // Back.

    /// Takes `item` out of the Trash to its `to`, or to where it was.
    pub(super) fn put_back(&mut self, item: &Item) -> Done<()> {
        let Some((from, name, facts)) = self.source(item)? else { return Ok(()) };
        let to = match &item.to {
            Some(to) => Some(to.clone()),
            None => match self.where_it_was(&from, &name) {
                Ok(was) => was,
                Err(e) => {
                    self.failed(&item.path, None, &e)?;
                    return Ok(());
                }
            },
        };
        let Some(to) = to else {
            self.leave(&item.path, None, Why::Missing);
            return Ok(());
        };
        let going = Item::going(&*item.path, &*to);
        let keeper = places::in_the_way(&self.plan.act, &going, &self.plan.person.home);
        if item.to.is_none()
            && !self.as_root()
            && let Some(keeper) = keeper
        {
            self.leave(&item.path, None, Why::Kept(keeper));
            return Ok(());
        }
        let Some((folder, _)) = split(&to) else {
            self.leave(&item.path, Some(&to), Why::Name);
            return Ok(());
        };
        let folder = folder.to_owned();
        if !self.make_way(&folder, &item.path, &to)? {
            return Ok(());
        }
        let item = Item { to: Some(to), ..item.clone() };
        let Some((into, to)) = self.target(&item)? else { return Ok(()) };
        self.thrown.insert(item.path.clone());
        self.move_to(&from, &name, facts, &into, to)
    }

    /// Where `name` in the `files` of a Trash was; none when nothing says
    /// so.
    fn where_it_was(&mut self, files: &At<F>, name: &str) -> io::Result<Option<String>> {
        let Some((trash, FILES)) = split(&files.path) else { return Ok(None) };
        let trash = trash.to_owned();
        let info = self.place(&join(&trash, INFO))?;
        let info = bins::read_info(self.files, &info.folder, name)?;
        let (top, _) = split(&trash).unwrap_or(("/", ""));
        let in_home = is_in(&trash, &self.plan.person.home);
        let top = if in_home { None } else { Some(top) };
        Ok(info.and_then(|info| info.whole_path(top)))
    }

    /// Makes the folder at `path` and those above it that are missing. False
    /// when the item at `of` is left out for it.
    fn make_way(&mut self, path: &str, of: &str, to: &str) -> Done<bool> {
        let mut missing = Vec::new();
        let mut at = path;
        let mut there = loop {
            match self.place(at) {
                Ok(there) => break there,
                Err(e) if e.raw_os_error() == Some(libc::ENOENT) => match split(at) {
                    Some((above, name)) => {
                        missing.push(name);
                        at = above;
                    }
                    None => return Ok(false),
                },
                Err(e) => {
                    if self.failed(of, Some(to), &e)? == Next::LeftOut {
                        return Ok(false);
                    }
                }
            }
        };
        while let Some(name) = missing.pop() {
            match self.enter_or_make(&there, name, 0o755) {
                Ok(made) => {
                    if let Some(seen) = self.seen_at(&made.path) {
                        self.note(Step::New { path: made.path.clone(), seen });
                    }
                    there = made;
                }
                Err(e) => {
                    if self.failed(of, Some(to), &e)? == Next::LeftOut {
                        return Ok(false);
                    }
                    missing.push(name);
                }
            }
        }
        Ok(true)
    }

    /// Takes that `path` is empty now. If that is what the person took out
    /// of the Trash, nothing has to say any more where it was.
    pub(super) fn out_of_trash(&mut self, path: &str) {
        if self.thrown.remove(path) {
            self.forget_thrown(path);
        }
    }

    /// Takes away what says where the file was that had the path `path` in a
    /// Trash and is out of it now.
    pub(super) fn forget_thrown(&mut self, path: &str) {
        let Some((files, name)) = split(path) else { return };
        let Some((trash, FILES)) = split(files) else { return };
        let is_trash = |name: &str| name == "Trash" || name.starts_with(".Trash-");
        if !split(trash).is_some_and(|(_, name)| is_trash(name)) {
            return;
        }
        let Ok(info) = self.place(&join(trash, INFO)) else { return };
        self.will_change(&info);
        // One that stays is taken for what it is, a file about nothing, when
        // the Trash is emptied.
        let _ = self.files.remove(&info.folder, &format!("{name}{ENDING}"));
    }
}

/// How long a name in a Trash can be: [`ENDING`] goes behind it.
const ROOM: usize = NAME_MAX - ENDING.len();

/// As much of `name` as a Trash has room for.
fn short_enough(name: &str) -> &str {
    &name[..name.floor_char_boundary(ROOM)]
}

/// Whether `error`, met on the way to a Trash, says that there is none and
/// none can be made.
fn has_none(error: &io::Error) -> bool {
    use Why::{Changed, Denied, Missing, Name, ReadOnly};
    matches!(why(error), Denied | ReadOnly | Changed | Missing | Name) || is_unsupported(error)
}
