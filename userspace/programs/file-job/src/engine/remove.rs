// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Deleting for good. It begins at once, with nothing counted before, and
//! takes one call for each file. A folder goes last, once all in it is gone,
//! so whoever sees it knows that the job is not done.

use std::sync::Arc;

use file_work::names::is_unread;
use file_work::plan::Item;
use file_work::said::Why;

use super::{At, DEPTH_MAX, Done, Job};
use crate::files::{Facts, Files, Kind, NewRights};
use crate::talk::Talk;

impl<F: Files, T: Talk> Job<'_, F, T> {
    pub(super) fn delete_item(&mut self, item: &Item) -> Done<()> {
        let Some((from, name, facts)) = self.source(item)? else { return Ok(()) };
        self.thrown.insert(item.path.clone());
        if self.delete(&from, &name, &facts, 0)? {
            self.gone.insert(self.hash(&item.path));
            self.out_of_trash(&item.path);
        }
        Ok(())
    }

    /// Deletes `name` in `from` with all that is in it. What cannot be
    /// deleted stays, with the folders it is in. Whether nothing did.
    pub(super) fn delete(
        &mut self,
        from: &At<F>,
        name: &str,
        facts: &Facts,
        depth: usize,
    ) -> Done<bool> {
        let path = from.path_of(name);
        let why = if facts.id().0 != from.id.0 {
            Some(Why::OtherDrive)
        } else if !self.is_trusted(facts) {
            Some(Why::Changed)
        } else if depth > DEPTH_MAX {
            Some(Why::TooDeep)
        } else {
            None
        };
        if let Some(why) = why {
            self.leave(&path, None, why);
            return Ok(false);
        }
        if facts.kind != Kind::Folder {
            let gone = self.delete_one(from, name, &path, false)?;
            if gone && facts.links > 1 {
                self.touched.insert(facts.id());
            }
            return Ok(gone);
        }
        self.unlock(from, name, facts);
        let Some((inner, _)) = self.enter(from, name, Some(facts.id()))? else {
            return Ok(false);
        };
        let inner = Arc::new(inner);
        let names = self.tried(&path, None, |files| files.kinds(&inner.folder))?;
        let Some(names) = names else { return Ok(false) };
        let mut empty = true;
        for (name, kind) in names {
            // Before it is looked at: a pause may last for days.
            self.listen()?;
            let path = inner.path_of(&name);
            // A person's own go by their names alone, with one call each.
            let is_file = kind.is_some_and(|kind| kind != Kind::Folder);
            if !self.as_root() && is_file && !is_unread(&name) {
                empty &= self.delete_one(&inner, &name, &path, false)?;
                continue;
            }
            match self.tried(&path, None, |files| files.facts(&inner.folder, &name))? {
                Some(Some(facts)) => {
                    empty &= self.delete(&inner, &name, &facts, depth + 1)?;
                }
                Some(None) if is_unread(&name) => {
                    self.leave(&path, None, Why::Unnamed);
                    empty = false;
                }
                Some(None) => {}
                None => empty = false,
            }
        }
        // Its files that stay have rows of their own.
        Ok(empty && self.delete_one(from, name, &path, true)?)
    }

    /// Deletes a file, a link or an empty folder. Whether it is gone.
    fn delete_one(&mut self, at: &At<F>, name: &str, path: &str, folder: bool) -> Done<bool> {
        self.pace.at(path);
        self.will_change(at);
        let gone = self.tried(path, None, |files| {
            let gone = if folder {
                files.remove_folder(&at.folder, name)
            } else {
                files.remove(&at.folder, name)
            };
            // Somebody else was faster.
            gone.or_else(|e| if e.raw_os_error() == Some(libc::ENOENT) { Ok(()) } else { Err(e) })
        })?;
        if gone.is_some() {
            self.count();
        }
        Ok(gone.is_some())
    }

    /// Lets the person into a folder of their own that is closed to them, as
    /// the ones a program unpacked may be: they asked for all of it to go.
    fn unlock(&mut self, from: &At<F>, name: &str, facts: &Facts) {
        if self.as_root() || facts.mode & 0o700 == 0o700 {
            return;
        }
        let Ok(lists) = self.files.lists(&from.folder, name) else { return };
        let rights = NewRights { mode: facts.mode | 0o700, lists, ..NewRights::default() };
        // Where it is not theirs to open, reading it says so.
        let _ = self.files.set_rights(&from.folder, name, facts.id(), &rights);
    }
}
