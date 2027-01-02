// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Folders that an app works in at their own paths (ADR 1471).
//!
//! The person chooses one in the chooser of files, and the app has it where
//! every other program has it: links, locks, watches and whole paths in files
//! work. An app needs the permission `files.in-place` for that.
//!
//! docd(8) opens the folder and hands it to the app's runner
//! ([`super::handed`]), and [`Places`] is what the runner does with it. The
//! runner looks itself whether the folder is one that an app may have, and not
//! docd: who attaches is who must check. What it attaches is the folder that
//! docd opened, not a name, and the name has to lead to that same folder
//! before and after all else was looked at. So whoever moves folders about
//! meanwhile wins nothing by it.
//!
//! **What an app never has in place:** the home folder and what holds it,
//! another person's, the system's and other apps' folders; a folder with keys
//! in it or with files that programs start from ([`Guarded::of_box`]), also
//! where a link leads into it from such a place, or where it has another name
//! of such a file ([`other_names`]); a drive that can be unplugged and a
//! folder on another computer. A box takes the same folders but for the last
//! two, and goes by the same lists.
//!
//! **A folder that the app has already** is not attached again: inside one
//! that it may change the path is enough. One around a folder in place takes
//! that one's place, and so does one whose path led to another folder before.
//!
//! **Taken back,** a folder is out of reach only once nothing of the app runs,
//! since what is open stays open. So the run ends, by the way that a
//! permission taken away ends it, also where the folder was in the view
//! earlier in the run.
//!
//! When an app's folder is refused and it is not clear why, the runner says the
//! file's name on its standard error.

use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use actions::boxes::{Folder, Kept, is_within, usable_or_why};
use file_work::apps::{IN_PLACE_MAX, IN_PLACE_PATH_MAX, InPlace, NotInPlace, Step};
use launchers::trusted::APP_DATA;
use manifest::unseen::hides_characters;
use sysapi::dir::{self, Dir};

use super::boxed::other_names::{self, Most, NAMES_MOST, Not};
use super::guarded::{Guarded, leave_one_name};

/// What [`Places`] has done to the app's run, which the runner alone can.
pub(crate) trait Run: Send {
    /// Puts `folder` into the app's view at `path`, to be changed, and without
    /// a way to the sockets in it.
    ///
    /// # Errors
    ///
    /// When the kernel refuses, in words.
    fn attach(&self, path: &str, folder: &OwnedFd) -> Result<(), String>;

    /// Takes what is at `path` out of the view. What is open stays open.
    ///
    /// # Errors
    ///
    /// When the kernel refuses, in words.
    fn detach(&self, path: &str) -> Result<(), String>;

    /// Has all that runs of the app end, and waits for that. `line` is why, for
    /// the person. False if some of it runs on.
    fn end(&self, line: String) -> bool;
}

/// What tells a folder from every other one.
type Identity = (u64, u64);

/// A folder in the app's view.
struct Placed {
    path: String,
    is: Identity,
    /// The folder, to put it back where the one around it could not be
    /// attached.
    folder: OwnedFd,
}

impl Placed {
    /// Whether the folder at `path` is in it, going by the paths.
    fn is_around(&self, path: &str) -> bool {
        self.path != path && is_within(path, &self.path)
    }

    /// Whether its path still leads to it, and not to another folder since.
    fn is_there(&self) -> bool {
        is_still(&self.path, self.is).is_ok()
    }
}

/// The folders of a run that it has in place.
pub(crate) struct Places {
    run: Box<dyn Run>,
    /// The app, for what the person is told.
    app: String,
    home: String,
    /// The person's folders that the app has had since its start, by their
    /// real paths, with whether it may change them.
    given: Vec<(String, bool)>,
    /// The filesystems that are always there: the one of the home and that of
    /// the folders people share.
    fixed: Vec<u64>,
    placed: Vec<Placed>,
    /// The paths of folders that were in the view and gave way to another at
    /// the same path: the app may have them open.
    were: BTreeSet<String>,
    /// The folders that were looked through and are to be attached, by their
    /// paths: an app asks for several at once as it starts.
    searched: BTreeMap<String, Identity>,
    /// Called between each two steps, for the tests that swap folders there.
    #[cfg(test)]
    between: Box<dyn FnMut(usize) + Send>,
}

fn identity(folder: impl AsFd) -> Option<Identity> {
    dir::stat(folder).ok().map(|is| (is.st_dev, is.st_ino))
}

/// The filesystem that the folder at `path` is on, as the kernel says.
#[cfg(any(test, target_os = "radix"))]
fn filesystem(path: &str) -> Option<u64> {
    Dir::open(path).ok().and_then(identity).map(|(device, _)| device)
}

/// `why` in the words that docd passes on.
fn told(why: Kept) -> NotInPlace {
    match why {
        Kept::Missing => NotInPlace::Moved,
        Kept::Link => NotInPlace::Link,
        Kept::Name => NotInPlace::Hidden,
        Kept::Home => NotInPlace::Home,
        Kept::Keys => NotInPlace::Keys,
        Kept::System => NotInPlace::System,
    }
}

/// Whether `path` leads, through no link, to the folder that is `is`.
fn is_still(path: &str, is: Identity) -> Result<(), NotInPlace> {
    let there = Dir::open_through_none(path).map_err(|_| NotInPlace::Moved)?;
    if identity(&there) == Some(is) { Ok(()) } else { Err(NotInPlace::Moved) }
}

impl Places {
    /// Those of a run of `app`, for the person whose home is `home`. `given`
    /// are the folders of theirs that the app has from its start.
    #[cfg(any(test, target_os = "radix"))]
    pub(crate) fn new(
        run: Box<dyn Run>,
        app: String,
        home: &str,
        given: impl IntoIterator<Item = (String, bool)>,
    ) -> Places {
        let real = |path: &str| {
            let real = std::fs::canonicalize(path)
                .ok()
                .and_then(|real| real.into_os_string().into_string().ok());
            real.unwrap_or_else(|| path.to_owned())
        };
        let home = real(home);
        Places {
            run,
            app,
            given: given.into_iter().map(|(path, write)| (real(&path), write)).collect(),
            fixed: [&*home, super::run::SHARED].into_iter().filter_map(filesystem).collect(),
            home,
            placed: Vec::new(),
            were: BTreeSet::new(),
            searched: BTreeMap::new(),
            #[cfg(test)]
            between: Box::new(|_| {}),
        }
    }

    #[cfg(test)]
    fn step(&mut self, number: usize) {
        (self.between)(number);
    }

    #[cfg(not(test))]
    #[expect(clippy::unused_self, reason = "the tests swap folders between the steps")]
    fn step(&mut self, _number: usize) {}

    /// Does what docd asks with `folder`, which it opened. What takes long goes
    /// on for as long as `goes_on` says.
    ///
    /// # Errors
    ///
    /// Why the app cannot have the folder.
    pub(crate) fn does(
        &mut self,
        asked: &InPlace,
        folder: OwnedFd,
        goes_on: &dyn Fn() -> bool,
    ) -> Result<(), NotInPlace> {
        let InPlace { path, step, .. } = asked;
        // One that was looked through is attached once, or looked through again.
        let searched = if *step == Step::Look { None } else { self.searched.remove(path) };
        let is = identity(&folder).ok_or(NotInPlace::Failed)?;
        self.may_be(path, is)?;
        let has = self.has(path)?;
        match step {
            Step::Look => {}
            Step::Search => {
                self.search(path, goes_on)?;
                self.step(5);
                is_still(path, is)?;
                // Who chose those and closed the window waits for none of them.
                if self.searched.len() >= IN_PLACE_MAX {
                    self.searched.clear();
                }
                self.searched.insert(path.clone(), is);
            }
            Step::Attach => {
                if searched != Some(is) {
                    return Err(NotInPlace::Moved);
                }
                let is_same = self.placed.iter().any(|one| one.path == *path && one.is == is);
                if !has && !is_same {
                    self.attach(path, is, folder)?;
                }
            }
        }
        Ok(())
    }

    /// The paths of the folders in the app's view.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &str> {
        self.placed.iter().map(|one| one.path.as_str())
    }

    /// Whether the folder at `path`, which is `is`, is one that an app may have
    /// as far as a glance shows.
    fn may_be(&mut self, path: &str, is: Identity) -> Result<(), NotInPlace> {
        if path.len() > IN_PLACE_PATH_MAX {
            return Err(NotInPlace::Failed);
        }
        let real = usable_or_why(Path::new(path), &self.home).map_err(|not| told(not.why))?;
        if real != path {
            return Err(NotInPlace::Link);
        }
        self.step(0);
        if hides_characters(path) {
            return Err(NotInPlace::Hidden);
        }
        is_still(path, is)?;
        self.step(1);
        // By what the kernel says of the very folder, as a drive may be at any
        // path.
        if !self.fixed.contains(&is.0) || is_within(path, super::run::VOLUMES) {
            return Err(NotInPlace::Drive);
        }
        if is_within(path, &format!("{}/{APP_DATA}", self.home)) {
            return Err(NotInPlace::System);
        }
        self.step(2);
        if Guarded::of_box(&self.home).meets(path, is) {
            return Err(NotInPlace::Keys);
        }
        self.step(3);
        is_still(path, is)
    }

    /// Whether the app can change the folder at `path` already, since it has
    /// one around it.
    fn has(&self, path: &str) -> Result<bool, NotInPlace> {
        let holding = self.given.iter().filter(|(given, _)| is_within(path, given));
        // The innermost of two is what the app sees.
        if let Some((_, write)) = holding.max_by_key(|(given, _)| given.len()) {
            return if *write { Ok(true) } else { Err(NotInPlace::ToRead) };
        }
        if self.given.iter().any(|(given, _)| is_within(given, path)) {
            return Err(NotInPlace::Around);
        }
        Ok(self.placed.iter().any(|one| one.is_around(path) && one.is_there()))
    }

    /// Looks through the folder at `path` for another name of a file that no
    /// app may have.
    fn search(&mut self, path: &str, goes_on: &dyn Fn() -> bool) -> Result<(), NotInPlace> {
        // What the desktop goes by gets files of its own first.
        for why in leave_one_name(&self.home) {
            eprintln!("bundle: {}: it may change this file by its other name: {why}", self.app);
        }
        let folder = Folder { path: path.to_owned(), write: true };
        let most = Most { names: NAMES_MOST, goes_on };
        self.step(4);
        other_names::check(&[folder], &self.home, most, |_| {}).map_err(|not| {
            let why = match not {
                Not::OtherName(_) => NotInPlace::OtherName,
                Not::TooMany(_) => NotInPlace::TooLarge,
            };
            eprintln!("bundle: {}: {}", self.app, not.words());
            why
        })
    }

    /// Attaches `folder`, which is `is`, at `path`, in the place of those that
    /// are in it, and of one around it whose path leads elsewhere by now.
    fn attach(&mut self, path: &str, is: Identity, folder: OwnedFd) -> Result<(), NotInPlace> {
        let gives_way = |one: &mut Placed| is_within(&one.path, path) || one.is_around(path);
        let inner: Vec<Placed> = self.placed.extract_if(.., gives_way).collect();
        if self.placed.len() >= IN_PLACE_MAX {
            self.placed.extend(inner);
            return Err(NotInPlace::TooMany);
        }
        let failed = |why: String| {
            eprintln!("bundle: {}: no folder in place: {why}", self.app);
            NotInPlace::Failed
        };
        // A view has nothing beneath a folder of somebody else's.
        let mut gone = Vec::new();
        let mut done = Ok(());
        for one in inner {
            match self.run.detach(&one.path) {
                Ok(()) => gone.push(one),
                Err(why) => {
                    done = Err(why);
                    self.placed.push(one);
                }
            }
        }
        done = done.and_then(|()| self.run.attach(path, &folder));
        if let Err(why) = done {
            for one in gone {
                if let Err(why) = self.run.attach(&one.path, &one.folder) {
                    eprintln!("bundle: {}: it has lost {}: {why}", self.app, one.path);
                } else {
                    self.placed.push(one);
                }
            }
            return Err(failed(why));
        }
        // What is in the new one is the app's by that. Another folder is not,
        // and may be open.
        let others = gone.into_iter().filter(|one| one.path == path || !one.is_there());
        self.were.extend(others.map(|one| one.path));
        self.placed.push(Placed { path: path.to_owned(), is, folder });
        Ok(())
    }

    /// Takes that the person took the folder at `path` back: ends the app if it
    /// has it in its view, or had it there. Inside another that the app still
    /// has, it is as that one is.
    ///
    /// # Errors
    ///
    /// When some of the app runs on.
    pub(crate) fn taken_back(&mut self, path: &str) -> Result<(), NotInPlace> {
        // What was asked for before this is not to be attached after it.
        self.searched.clear();
        if !self.were.contains(path) && !self.paths().any(|placed| placed == path) {
            return Ok(());
        }
        let line = format!("{}: stopped, as you took {path} away from it\n", self.app);
        if self.run.end(line) { Ok(()) } else { Err(NotInPlace::Failed) }
    }
}

#[cfg(test)]
mod tests;
