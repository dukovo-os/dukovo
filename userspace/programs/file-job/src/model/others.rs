// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Another program of the person's, or another person, who changes files
//! while a job is at work on them.

use std::collections::BTreeSet;

use super::{Computer, Rng, Trouble, What};

/// Where a link leads that takes a folder's place: nothing there is the
/// job's.
pub const ELSEWHERE: &str = "/shared/elsewhere";

/// What somebody else did.
#[derive(Clone, Debug, Default)]
pub struct Others {
    /// The folders they change things in.
    pub in_: Vec<String>,
    /// What the files they wrote hold.
    pub wrote: BTreeSet<Vec<u8>>,
    /// What the files held that they wrote over or took away.
    pub took: BTreeSet<Vec<u8>>,
    /// Whether they also change what is half done.
    pub parts: bool,
    /// What they did, for whoever looks into a failure.
    pub did: Vec<String>,
}

impl Computer {
    /// Has somebody else change one thing in [`Others::in_`], by chance.
    pub(super) fn changed_by_others(&mut self, seed: u64) {
        let mut rng = Rng::new(seed);
        let in_ = self.others.in_.clone();
        let inside = |path: &str| in_.iter().any(|top| file_work::is_in(path, top) && path != top);
        let parts = self.others.parts;
        let is_part = |path: &str| !parts && path.split('/').any(file_work::names::is_part);
        let tree = self.everything().into_iter();
        let there: Vec<_> = tree.filter(|(path, _)| inside(path) && !is_part(path)).collect();
        if there.is_empty() {
            return;
        }
        let (path, what) = rng.of(&there).clone();
        let own = format!("somebody else's {seed}").into_bytes();
        let above = file_work::split(&path).expect("it is in a folder").0;
        let is_folder = matches!(what, What::Folder(_));
        let did = match (rng.below(6), &what) {
            (0, What::File(old)) => {
                self.others.took.insert(old.clone());
                self.write_new(&path, own.clone());
                self.others.wrote.insert(own);
                "wrote to"
            }
            // As an editor saves a file: another one gets its name.
            (1, What::File(old)) => {
                self.others.took.insert(old.clone());
                self.take(&path);
                self.put(&path, What::File(own.clone()));
                self.others.wrote.insert(own);
                "replaced"
            }
            (2, _) => {
                let gone = there.iter().filter(|(gone, _)| file_work::is_in(gone, &path));
                for (_, what) in gone {
                    if let What::File(old) = what {
                        self.others.took.insert(old.clone());
                    }
                }
                self.empty(&path);
                self.take(&path);
                "took away"
            }
            (3, _) => {
                // To FAT it may have the name already, in other letters.
                let to = file_work::join(rng.of(&in_), &format!("else{seed}"));
                self.rename_to(&path, &to);
                "renamed"
            }
            (4, _) if is_folder && self.takes_links(above) => {
                let to = file_work::join(above, &format!("else{seed}"));
                self.rename_to(&path, &to);
                self.put(&path, What::Link(ELSEWHERE.to_owned()));
                "put a link in the place of"
            }
            _ => {
                let folder = if is_folder { &path } else { above };
                let new = ["a", "b.txt", "c", "else"].map(|name| file_work::join(folder, name));
                let Some(new) = new.iter().find(|new| self.look(new).is_none()) else { return };
                self.put(new, What::File(own.clone()));
                self.others.wrote.insert(own);
                self.others.did.push(format!("made {new}, beside"));
                "saw"
            }
        };
        self.others.did.push(format!("{did} {path}"));
    }

    /// Has the change of somebody else that would come with the next call,
    /// which takes a file's name away, come with the one after. No call of
    /// the system's does that only if the file is still the one that was
    /// looked at just before.
    pub(super) fn others_wait(&mut self) {
        if let Some((at, Trouble::Others(_))) = &mut self.trouble
            && *at == self.calls + 1
        {
            *at += 1;
        }
    }

    /// Takes away all that is in a folder, as is done before the folder is.
    fn empty(&mut self, path: &str) {
        let at = self.look(path).expect("it is there");
        let names: Vec<String> = match self.folder(at) {
            Ok(names) => names.keys().cloned().collect(),
            Err(_) => return,
        };
        for name in names {
            let path = file_work::join(path, &name);
            self.empty(&path);
            self.take(&path);
        }
        self.change(at, |node| node.links = 0).expect("it is there");
    }

    fn takes_links(&self, path: &str) -> bool {
        let at = self.look(path).expect("it is there");
        self.disk(at.dev).is_ok_and(|disk| !disk.kind.fat)
    }

    /// Gives what is at `path` the free name `to`, if that is on the same
    /// drive.
    fn rename_to(&mut self, path: &str, to: &str) {
        let split = |path| file_work::split(path).expect("it is in a folder");
        let ((above, name), (into, new)) = (split(path), split(to));
        let (Some(at), Some(above), Some(into)) =
            (self.look(path), self.look(above), self.look(into))
        else {
            return;
        };
        if at.dev != into.dev || file_work::is_in(to, path) {
            return;
        }
        self.change_names(above, |names| {
            names.remove(name);
        })
        .expect("a folder");
        self.change_names(into, |names| {
            names.insert(new.to_owned(), at.ino);
        })
        .expect("a folder");
        self.change(at, |_| ()).expect("it is there");
        self.save(at.dev).expect("the drive is there");
    }
}
