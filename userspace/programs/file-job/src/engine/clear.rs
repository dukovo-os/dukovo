// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a run that was cut off, by a crash or with the power, left half
//! copied: files with the names that [`part`](file_work::names::part) gives,
//! beside the places of files that this job copies.

use std::collections::BTreeMap;
use std::sync::Arc;

use file_work::names::{is_part, is_part_of};
use file_work::plan::{Act, Item};
use file_work::split;

use super::{At, DEPTH_MAX, Done, Job, Place};
use crate::bins;
use crate::files::{Files, Held, Kind};
use crate::talk::Talk;

impl<F: Files, T: Talk> Job<'_, F, T> {
    /// Takes that away. What does not go stays, as it did before.
    pub(super) fn clear(&mut self, items: &[Item]) -> Done<()> {
        // What is copied to the Trash is still where it was until its copy
        // there has a name.
        for bin in bins::all(self.files, &self.plan.person) {
            let Ok(at) = self.place(&bin.path) else { continue };
            for name in self.files.names(&at.folder).unwrap_or_default() {
                if is_part(&name) {
                    self.will_change(&at);
                    self.drop_copy(&at, &name);
                }
            }
        }
        let mut into: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for item in items {
            let goal = match self.plan.act {
                Act::Copy | Act::Move | Act::PutBack | Act::MakeFile => item.to.as_deref(),
                _ => None,
            };
            if let Some((folder, name)) = goal.and_then(split) {
                into.entry(folder.to_owned()).or_default().push(name.to_owned());
            }
        }
        for (folder, names) in into {
            if let Ok(at) = self.place(&folder) {
                self.clear_in(&at, &names)?;
            }
        }
        for item in items {
            let Some((goal, new)) = item.to.as_deref().and_then(split) else { continue };
            let Some((folder, name)) = split(&item.path) else { continue };
            let (Ok(from), Ok(into)) = (self.place(folder), self.place(goal)) else { continue };
            self.clear_beneath((&from, name), (&into, new), 0)?;
        }
        Ok(())
    }

    /// Clears the folder `new` in `into` of the parts of what is in the
    /// folder `name` in `from`, and those in it likewise.
    fn clear_beneath(
        &mut self,
        (from, name): (&At<F>, &str),
        (into, new): (&At<F>, &str),
        depth: usize,
    ) -> Done<()> {
        self.listen()?;
        let new = self.name_there(into, new);
        let (Some(from), Some(into)) = (self.inside(from, name), self.inside(into, &new)) else {
            return Ok(());
        };
        let Ok(names) = self.files.kinds(&from.folder) else { return Ok(()) };
        let folders: Vec<String> = names
            .iter()
            .filter(|(_, kind)| kind.is_none_or(|kind| kind == Kind::Folder))
            .map(|(name, _)| name.clone())
            .collect();
        self.clear_in(&into, &names.into_iter().map(|(name, _)| name).collect::<Vec<_>>())?;
        if depth < DEPTH_MAX {
            for name in folders {
                self.clear_beneath((&from, &name), (&into, &name), depth + 1)?;
            }
        }
        Ok(())
    }

    /// Clears the folder `at` of the parts of files with the `names`.
    fn clear_in(&mut self, at: &At<F>, names: &[String]) -> Done<()> {
        self.listen()?;
        let Ok(there) = self.files.names(&at.folder) else { return Ok(()) };
        let parts: Vec<String> = there.into_iter().filter(|name| is_part(name)).collect();
        if parts.is_empty() {
            return Ok(());
        }
        let taken = self.drive(at).names;
        let instead = |name: &String| taken.instead(name).unwrap_or_else(|| name.clone());
        // To FAT a name with a capital is the one without.
        let mut names: Vec<String> = names.iter().map(instead).collect();
        names.extend(names.clone().iter().map(|name| self.known_name(at, name)));
        for part in parts {
            if names.iter().any(|name| is_part_of(&part, name)) {
                self.will_change(at);
                self.drop_copy(at, &part);
            }
        }
        Ok(())
    }

    /// What a file that goes to `name` in `at` is called there.
    fn name_there(&mut self, at: &At<F>, name: &str) -> String {
        let instead = self.drive(at).names.instead(name);
        self.known_name(at, instead.as_deref().unwrap_or(name))
    }

    /// The folder `name` in `at`; none when there is no such folder that the
    /// person may look into.
    fn inside(&self, at: &At<F>, name: &str) -> Option<At<F>> {
        let folder = self.files.enter(&at.folder, name).ok()?;
        let facts = self.files.facts_of(Held::Folder(&folder)).ok()?;
        let (path, id) = (at.path_of(name), facts.id());
        Some(Arc::new(Place { folder, path, id, owner: facts.owner, fresh: false }))
    }
}
