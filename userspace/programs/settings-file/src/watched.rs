// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a settings file holds something else, whoever wrote it: an
//! editor, the Settings program, a script.
//!
//! [`Watched`] has the kernel tell of changes (inotify(7)) to the names in
//! the files' folders, where a new file takes an old one's place, and of
//! writes to the files themselves, which a shell's `>` makes. A folder
//! that is not there yet is waited for in the nearest one above it, and a
//! folder or a file that is a symbolic link is watched at both of its
//! ends. What the kernel says is only when to look: a look compares each
//! file with what it held, so a file written as it was is no change, and
//! nor is one the program itself wrote ([`Watched::wrote`]).
//!
//! A folder whose every file counts, as that of a person's own launchers, is
//! followed as one ([`Watched::watch_folder`]): it holds something else when a
//! file in it is made, goes or is written.
//!
//! A look waits until the changes have been quiet for a moment, so that a
//! burst of them is one and a file is not read while it is half written.
//! [`Watched::due`] is when, for the program's poll: with nothing to look
//! at it wakes nobody. A kernel that has no watch left for the person is the
//! exception: then the files are looked at every few seconds, until it has
//! one again.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use sysapi::watch::{Changed, Watch, Watched as Node};

use crate::{Change, read};

/// How long the changes must be quiet before a look, and how long a look
/// waits at the most for a file that is never quiet, in nanoseconds. An
/// editor's save is over well within the first, and a person does not
/// notice it.
const QUIET_NS: u64 = 50_000_000;
const WAIT_MOST_NS: u64 = 500_000_000;

/// How long after a look the next one comes while the kernel has no watch, in
/// nanoseconds: what somebody changed elsewhere shows late and not never.
const UNWATCHED_NS: u64 = 3_000_000_000;

/// How many links from a file to the next are watched. A person who keeps
/// their settings elsewhere has one or two; the file is read through
/// more, but a change behind those is heard at the next look.
const LINKS_WATCHED: usize = 4;

/// What a file held at the last look.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    /// Its text, or where the link leads.
    This(Vec<u8>),
    /// There was no such file.
    Nothing,
    /// It could not be read.
    Unreadable(io::ErrorKind),
}

/// The most files of a folder that are looked at, twice as many as a program
/// reads of one.
const FOLDER_MOST: usize = 512;

/// What of a path is watched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// What the file there holds.
    File,
    /// Where the link there leads, and not what the file there holds.
    Link,
    /// Which files the folder there has, and when each was written.
    Folder,
}

/// What is watched.
#[derive(Debug)]
struct Followed {
    path: PathBuf,
    what: What,
    held: Held,
}

/// The files of the folder `path`, but for those a program hides, with what
/// tells that one was written: a line each, in the order of their names.
fn listed(path: &Path) -> io::Result<Vec<u8>> {
    let mut files: Vec<(OsString, String)> = Vec::new();
    for entry in fs::read_dir(path)?.flatten().take(FOLDER_MOST) {
        let name = entry.file_name();
        // One that is gone since is in no list, and one that is on its way
        // to another's place starts with a dot.
        if let Ok(file) = fs::metadata(entry.path())
            && !name.as_bytes().starts_with(b".")
        {
            let written = (file.ino(), file.len(), file.mtime(), file.mtime_nsec());
            files.push((name, format!("{written:?}")));
        }
    }
    files.sort();
    Ok(files
        .iter()
        .flat_map(|(name, written)| [name.as_bytes(), written.as_bytes()].join(&b'/'))
        .collect())
}

impl Followed {
    /// What it holds now.
    fn look(&self) -> Held {
        let found = match self.what {
            What::Link => {
                fs::read_link(&self.path).map(|to| Some(to.as_os_str().as_bytes().to_vec()))
            }
            What::File => read(&self.path).map(|text| text.map(String::into_bytes)),
            What::Folder => listed(&self.path).map(Some),
        };
        match found {
            Ok(Some(this)) => Held::This(this),
            Ok(None) => Held::Nothing,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Held::Nothing,
            Err(error) => Held::Unreadable(error.kind()),
        }
    }

    /// The names whose change may have it hold something else, each with
    /// the folder it is in.
    fn names(&self) -> Vec<(PathBuf, OsString)> {
        let mut names = Vec::new();
        let mut at = self.path.clone();
        for _ in 0..=LINKS_WATCHED {
            let (Some(folder), Some(name)) = (at.parent(), at.file_name()) else { break };
            let name_of = |path: &Path| Some((path.parent()?.to_owned(), path.file_name()?.into()));
            if folder.is_dir() {
                names.push((folder.to_owned(), name.to_owned()));
                if folder.is_symlink() {
                    names.extend(name_of(folder));
                }
            } else {
                // Its folder is made in the nearest there is.
                let missing = folder.ancestors().take_while(|above| !above.is_dir());
                names.extend(missing.last().and_then(name_of));
            }
            if self.what == What::Link {
                break;
            }
            let Ok(target) = fs::read_link(&at) else { break };
            at = folder.join(target);
        }
        names
    }
}

/// The kernel's watch, and what of it matters.
#[derive(Debug)]
struct Heard {
    watch: Watch,
    /// The names that matter in each folder that is watched.
    folders: Vec<(Node, Vec<OsString>)>,
    /// The folders in which every name matters.
    whole: Vec<Node>,
}

impl Heard {
    /// Watches for every change to `followed`, and adds each folder that
    /// cannot be watched to `refused`.
    fn of(followed: &[Followed], refused: &mut Vec<String>) -> io::Result<Heard> {
        let mut heard = Heard { watch: Watch::new()?, folders: Vec::new(), whole: Vec::new() };
        for followed in followed {
            if followed.what == What::Folder && followed.path.is_dir() {
                match heard.watch.folder(&followed.path) {
                    Ok(node) => heard.whole.push(node),
                    Err(error) => refused.push(format!("{}: {error}", followed.path.display())),
                }
            }
            for (folder, name) in followed.names() {
                let node = match heard.watch.folder(&folder) {
                    Ok(node) => node,
                    Err(error) => {
                        refused.push(format!("{}: {error}", folder.display()));
                        continue;
                    }
                };
                match heard.folders.iter_mut().find(|(known, _)| *known == node) {
                    Some((_, names)) => names.push(name),
                    None => heard.folders.push((node, vec![name])),
                }
            }
        }
        heard.hear_writes(followed);
        Ok(heard)
    }

    /// Watches for writes to the files of `followed` that are there. One
    /// that is not, or that may not be read, is heard of in its folder.
    fn hear_writes(&self, followed: &[Followed]) {
        for followed in followed {
            match followed.what {
                What::Link => {}
                What::File => drop(self.watch.file(&followed.path)),
                What::Folder => {
                    let files = fs::read_dir(&followed.path).into_iter().flatten().flatten();
                    files.take(FOLDER_MOST).for_each(|file| drop(self.watch.file(&file.path())));
                }
            }
        }
    }

    /// Whether anything that matters to `followed` changed since it was
    /// last asked.
    fn anything(&self, followed: &[Followed]) -> io::Result<bool> {
        let matters = |change: &Changed| match change {
            Changed::Of(node, Some(_)) if self.whole.contains(node) => true,
            Changed::Of(node, Some(name)) => {
                let names = self.folders.iter().find(|(folder, _)| folder == node);
                names.is_none_or(|(_, names)| names.contains(name))
            }
            // A file was written, or what is watched went or was moved.
            Changed::Written(_) | Changed::Of(_, None) | Changed::Ended(_) | Changed::Any => true,
        };
        // All are read, so that the descriptor is quiet again.
        let anything = self.watch.changes()?.iter().any(matters);
        if anything {
            // A file that was made is written to after that, and is not
            // quiet until it is whole.
            self.hear_writes(followed);
        }
        Ok(anything)
    }
}

/// Settings files that are watched, for a program that waits in poll(2).
///
/// It waits for [`Watched::waited_on`] to be readable and for
/// [`Watched::due`] to pass, and asks [`Watched::changed`] at either.
#[derive(Debug)]
pub struct Watched {
    followed: Vec<Followed>,
    heard: Option<Heard>,
    /// When the changes that wait for a look began, and when the last
    /// came, on the program's clock.
    since: Option<(u64, u64)>,
    /// When the next look comes though nothing is heard, on the same clock,
    /// while the kernel has no watch. The first call of [`Watched::changed`]
    /// after a look sets it, since only that tells the time.
    unheard: Option<u64>,
    trouble: Option<String>,
}

impl Watched {
    /// Watches the settings files `files`, which need not be there, and
    /// the symbolic links `links` for where they lead, as the time zone's
    /// is. What they hold now is what a change is told from.
    pub fn new<'a>(
        files: impl IntoIterator<Item = &'a Path>,
        links: impl IntoIterator<Item = &'a Path>,
    ) -> Watched {
        let follow = |what: What| {
            move |path: &Path| Followed { path: path.to_owned(), what, held: Held::Nothing }
        };
        let files = files.into_iter().map(follow(What::File));
        let followed = files.chain(links.into_iter().map(follow(What::Link))).collect();
        let mut watched =
            Watched { followed, heard: None, since: None, unheard: None, trouble: None };
        watched.look();
        watched
    }

    /// Watches the folder `folder` as well, which need not be there, for the
    /// files in it. [`Watched::changed`] tells it by its own path.
    pub fn watch_folder(&mut self, folder: &Path) {
        let (path, what) = (folder.to_owned(), What::Folder);
        self.followed.push(Followed { path, what, held: Held::Nothing });
        self.look();
    }

    /// The descriptor to wait on until it can be read, if the files are
    /// watched. It is another after each look, so it is asked for at each
    /// wait.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.heard.as_ref().map(|heard| heard.watch.as_fd())
    }

    /// When [`changed`] is to be asked, on the clock it was last given: once
    /// a change has been quiet for a moment, and now and then while the files
    /// are not watched.
    ///
    /// [`changed`]: Watched::changed
    pub fn due(&self) -> Option<u64> {
        if self.heard.is_none() {
            return Some(self.unheard.unwrap_or(0));
        }
        self.since.map(|(first, last)| (last + QUIET_NS).min(first + WAIT_MOST_NS))
    }

    /// Whether a look is due at `now_ns`.
    pub fn is_due(&self, now_ns: u64) -> bool {
        self.due().is_some_and(|due| due <= now_ns)
    }

    /// The files that hold something else than at the last look, and the
    /// links that lead elsewhere, once their changes have been quiet for a
    /// moment at `now_ns`, nanoseconds on any clock that only goes on.
    pub fn changed(&mut self, now_ns: u64) -> Vec<PathBuf> {
        match self.heard.as_ref().map(|heard| heard.anything(&self.followed)) {
            Some(Ok(true)) => {
                let first = self.since.map_or(now_ns, |(first, _)| first);
                self.since = Some((first, now_ns));
            }
            Some(Err(error)) => {
                self.trouble = Some(error.to_string());
                self.heard = None;
            }
            Some(Ok(false)) => {}
            None => {
                self.unheard.get_or_insert(now_ns.saturating_add(UNWATCHED_NS));
            }
        }
        if self.is_due(now_ns) { self.look() } else { Vec::new() }
    }

    /// Looks at the files at once, for a program that was asked to read
    /// them again, and gives what [`changed`] gives. Files that are not
    /// watched, because the kernel refused, are watched again from here on if
    /// it lets them be.
    ///
    /// [`changed`]: Watched::changed
    pub fn look(&mut self) -> Vec<PathBuf> {
        (self.since, self.unheard) = (None, None);
        // Watched before they are read, so that what changes in between is
        // told; and anew, as a file or a folder in the place of another is
        // not the one that was watched.
        let mut refused = Vec::new();
        let heard = Heard::of(&self.followed, &mut refused);
        refused.extend(heard.as_ref().err().map(ToString::to_string));
        self.heard = heard.ok();
        self.trouble = (!refused.is_empty()).then(|| refused.join(", "));
        let mut changed = Vec::new();
        for followed in &mut self.followed {
            let now = followed.look();
            if now != followed.held {
                followed.held = now;
                changed.push(followed.path.clone());
            }
        }
        changed
    }

    /// What `file` held at the last look, which the next change is told from;
    /// none if it was not there or could not be read. A program that reads
    /// the file by itself may read something newer, and hears nothing if the
    /// file then goes back to what it held.
    #[must_use]
    pub fn text(&self, file: &Path) -> Option<&str> {
        let followed = self.followed.iter().find(|followed| followed.path == file)?;
        let Held::This(text) = &followed.held else { return None };
        std::str::from_utf8(text).ok()
    }

    /// The program itself made `change` of the file `file`, and has no
    /// need to hear of it. Where another had changed the file since the
    /// last look, that change is still told.
    pub fn wrote(&mut self, file: &Path, change: &Change) {
        let Some(followed) = self.followed.iter_mut().find(|followed| followed.path == file) else {
            return;
        };
        let before = change
            .before
            .as_ref()
            .map_or(Held::Nothing, |text| Held::This(text.as_bytes().to_vec()));
        if followed.held == before {
            followed.held = Held::This(change.after.as_bytes().to_vec());
        }
    }

    /// Why some of the files are not watched, if the kernel refused since
    /// this was last asked. The program goes on, and hears of their changes
    /// later.
    pub fn trouble(&mut self) -> Option<String> {
        self.trouble.take()
    }
}

#[cfg(test)]
mod tests;
