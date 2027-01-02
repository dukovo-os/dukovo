// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A drive that fails when a test wants it to, and forgets at a power cut
//! what was not written out.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, Permissions};
use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use sysapi::dir::Dir;

use crate::versions::disk::{Direct, Disk, Room};

type Hook = Arc<dyn Fn(&str) + Send + Sync>;

/// What becomes of a drive on which something did not work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cut {
    /// It works again.
    Not,
    /// The power failed. All names are there, and half of what was not
    /// written out of a file.
    Kept,
    /// The power failed. No name is there that was not written out: the
    /// folders are as they were when they were the last time.
    Undone,
    /// The power failed. Of the names that were not written out, those of the
    /// lists alone are there.
    Lists,
    /// docd started again and looked through all, and then it is as for
    /// `Undone`.
    Again,
}

#[derive(Default)]
struct State {
    /// What was done, one after the other.
    did: Vec<String>,
    /// After how many more steps nothing works any more, and what everything
    /// fails with from then on.
    left: Option<(usize, i32)>,
    /// After how many more one fails, and with what.
    fails: Option<(usize, i32)>,
    /// Whether one did, of either kind.
    failed: bool,
    /// What is on the disk whatever happens: what is in each folder by its
    /// path, with the content of the files; none for a folder.
    folders: BTreeMap<PathBuf, BTreeMap<String, Option<Vec<u8>>>>,
    /// The files that are written out, by their numbers.
    written: HashSet<u64>,
    hook: Option<Hook>,
    room: Option<Room>,
    shares: bool,
}

/// The drive.
#[derive(Default)]
pub(crate) struct Faulty(Mutex<State>);

/// Where the open folder `at` is.
fn path_of(at: impl AsFd) -> PathBuf {
    let number = at.as_fd().as_raw_fd();
    if cfg!(target_os = "linux") {
        return fs::read_link(format!("/proc/self/fd/{number}")).unwrap();
    }
    // Dukovo says it in the last field of the descriptor's line.
    let files = fs::read_to_string(format!("/processes/{}/files", std::process::id())).unwrap();
    let start = format!("fd={number} ");
    let line = files.lines().find(|line| line.starts_with(&start)).unwrap();
    line.split_once(" path=").unwrap().1.into()
}

impl Faulty {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    /// Has nothing work after `steps` more: each fails with `error`.
    pub(crate) fn stops_after(&self, steps: usize, error: i32) {
        self.state().left = Some((steps, error));
    }

    /// Has the step after `steps` more fail with `error`.
    pub(crate) fn fails_after(&self, steps: usize, error: i32) {
        self.state().fails = Some((steps, error));
    }

    /// Has all work again. Gives whether something failed.
    pub(crate) fn works(&self) -> bool {
        let mut state = self.state();
        (state.left, state.fails) = (None, None);
        std::mem::take(&mut state.failed)
    }

    /// Calls `hook` before each step.
    pub(crate) fn hook(&self, hook: impl Fn(&str) + Send + Sync + 'static) {
        self.state().hook = Some(Arc::new(hook));
    }

    pub(crate) fn no_hook(&self) {
        self.state().hook = None;
    }

    pub(crate) fn set_room(&self, free: u64, all: u64) {
        self.state().room = Some(Room { free, all });
    }

    /// Has copies share their data with what they are copies of.
    pub(crate) fn shares(&self) {
        self.state().shares = true;
    }

    /// What was done since this was asked last.
    pub(crate) fn did(&self) -> Vec<String> {
        std::mem::take(&mut self.state().did)
    }

    fn step(&self, what: String) -> io::Result<()> {
        let hook = self.state().hook.clone();
        if let Some(hook) = hook {
            hook(&what);
        }
        let mut state = self.state();
        let is_next = |(left, _): &mut (usize, i32)| {
            let next = left.checked_sub(1);
            *left = next.unwrap_or(0);
            next.is_none()
        };
        let stops = state.left.as_mut().is_some_and(is_next).then_some(state.left).flatten();
        let fails = state.fails.take_if(is_next);
        if let Some((_, error)) = stops.or(fails) {
            state.failed = true;
            return Err(io::Error::from_raw_os_error(error));
        }
        state.did.push(what);
        Ok(())
    }

    fn step_in(&self, what: &str, at: &Dir, name: &str) -> io::Result<()> {
        let id = path_of(at).file_name().unwrap().to_str().unwrap().to_owned();
        // Which document it is, and the chance in the name of a part, is
        // nothing to a test.
        let of = if super::super::is_id(&id) { "" } else { "store/" };
        let name = if name.len() > 13 { "part" } else { name };
        self.step(format!("{what} {of}{name}"))
    }

    /// Has the folder of a store be as it is after `cut`.
    pub(crate) fn cut(&self, store: &Path, cut: Cut) {
        let state = self.state();
        if cut == Cut::Not {
            return;
        }
        let documents = fs::read_dir(store).unwrap().map(|entry| entry.unwrap().path());
        let mut documents: Vec<PathBuf> = documents.collect();
        if cut == Cut::Kept {
            for document in documents {
                for file in fs::read_dir(document).unwrap() {
                    let file = file.unwrap();
                    let number = file.metadata().unwrap().ino();
                    if !state.written.contains(&number) {
                        // The store makes files that may be read only.
                        fs::set_permissions(file.path(), Permissions::from_mode(0o600)).unwrap();
                        let half = file.metadata().unwrap().len() / 2;
                        File::options()
                            .write(true)
                            .open(file.path())
                            .unwrap()
                            .set_len(half)
                            .unwrap();
                    }
                }
            }
            return;
        }
        let none = BTreeMap::new();
        let there = state.folders.get(store).unwrap_or(&none);
        documents.retain(|path| {
            let is_there = there.contains_key(path.file_name().unwrap().to_str().unwrap());
            if !is_there {
                fs::remove_dir_all(path).unwrap();
            }
            is_there
        });
        for name in there.keys() {
            let document = store.join(name);
            let mut names = state.folders.get(&document).unwrap_or(&none).clone();
            let list = document.join("index.json");
            if let (Cut::Lists, Ok(text)) = (cut, fs::read(&list)) {
                let is_written = state.written.contains(&fs::metadata(&list).unwrap().ino());
                let there = if is_written { text.len() } else { text.len() / 2 };
                names.insert("index.json".into(), Some(text[..there].to_vec()));
            }
            let _ = fs::remove_dir_all(&document);
            fs::create_dir(&document).unwrap();
            for (name, text) in &names {
                let mut options = File::options();
                options.write(true).create_new(true).mode(0o400);
                let mut file = options.open(document.join(name)).unwrap();
                file.write_all(text.as_ref().unwrap()).unwrap();
            }
        }
    }

    /// Takes all that is in the folder of a store for written out.
    pub(crate) fn all_written(&self, store: &Path) {
        let mut state = self.state();
        let documents = fs::read_dir(store).unwrap().map(|entry| entry.unwrap().path());
        let folders: Vec<PathBuf> = documents.chain([store.to_owned()]).collect();
        for folder in &folders {
            for file in fs::read_dir(folder).unwrap() {
                state.written.insert(file.unwrap().metadata().unwrap().ino());
            }
        }
        folders.iter().for_each(|folder| state.write_out(folder));
    }
}

impl State {
    fn write_out(&mut self, folder: &Path) {
        let mut names = BTreeMap::new();
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let facts = entry.metadata().unwrap();
            let text = facts.is_file().then(|| {
                let text = fs::read(entry.path()).unwrap();
                let is_written = self.written.contains(&facts.ino());
                let there = if is_written { text.len() } else { text.len() / 2 };
                text[..there].to_vec()
            });
            names.insert(entry.file_name().into_string().unwrap(), text);
        }
        self.folders.insert(folder.to_owned(), names);
    }
}

impl Disk for Faulty {
    fn make_folder(&self, at: &Dir, name: &str) -> io::Result<()> {
        self.step_in("make", at, "")?;
        Direct.make_folder(at, name)
    }

    fn create(&self, at: &Dir, name: &str) -> io::Result<File> {
        self.step_in("create", at, name)?;
        let file = Direct.create(at, name)?;
        self.state().written.remove(&file.metadata()?.ino());
        Ok(file)
    }

    fn share(&self, from: &File, to: &File) -> io::Result<bool> {
        self.step("share".into())?;
        let shares = self.state().shares;
        if shares {
            Direct.copy(from, to, from.metadata()?.len())?;
        }
        Ok(shares)
    }

    fn copy(&self, from: &File, to: &File, size: u64) -> io::Result<()> {
        let done = self.step("copy".into());
        Direct.copy(from, to, size)?;
        // It fails in the middle.
        done.or_else(|why| to.set_len(size / 2).and(Err(why)))
    }

    fn write(&self, to: &File, bytes: &[u8]) -> io::Result<()> {
        let done = self.step("write".into());
        let there = if done.is_ok() { bytes.len() } else { bytes.len() / 2 };
        Direct.write(to, &bytes[..there])?;
        done
    }

    fn sync(&self, file: &File) -> io::Result<()> {
        self.step("sync".into())?;
        self.state().written.insert(file.metadata()?.ino());
        Ok(())
    }

    fn rename(&self, at: &Dir, name: &str, new: &str) -> io::Result<()> {
        self.step_in("name", at, new)?;
        Direct.rename(at, name, new)
    }

    fn replace(&self, at: &Dir, new: &str, name: &str) -> io::Result<()> {
        self.step_in("replace", at, name)?;
        Direct.replace(at, new, name)
    }

    fn sync_folder(&self, at: &Dir) -> io::Result<()> {
        self.step_in("sync", at, "")?;
        self.state().write_out(&path_of(at));
        Ok(())
    }

    fn remove(&self, at: &Dir, name: &str) -> io::Result<()> {
        self.step_in("remove", at, name)?;
        Direct.remove(at, name)
    }

    fn remove_folder(&self, at: &Dir, name: &str) -> io::Result<()> {
        self.step_in("remove", at, "")?;
        Direct.remove_folder(at, name)
    }

    fn room(&self, at: &Dir) -> Option<Room> {
        self.state().room.or_else(|| Direct.room(at))
    }
}
