// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a run that was cut off, by a crash or with the power, left half
//! copied: files with the names that [`part`](file_work::names::part) gives,
//! beside the places of files that this job copies. Those of other jobs,
//! which may be at work, have other marks.

use std::collections::BTreeSet;
use std::sync::Arc;

use file_work::names::{self, is_part_of};
use file_work::plan::{Act, Item, Step};
use file_work::split;

use super::{At, DEPTH_MAX, Done, Job, Place};
use crate::bins;
use crate::files::{Files, Held, Kind};
use crate::talk::Talk;

impl<F: Files, T: Talk> Job<'_, F, T> {
    /// Takes that away. What does not go stays, as it did before.
    pub(super) fn clear(&mut self, items: &[Item], steps: &[Step]) -> Done<()> {
        // What is copied to the Trash is still where it was until its copy
        // there has a name.
        let bins = bins::all(self.files, &self.plan.person);
        let mut into: BTreeSet<&str> = bins.iter().map(|bin| &*bin.path).collect();
        let copies = matches!(
            self.plan.act,
            Act::Copy | Act::Move | Act::PutBack | Act::MakeFile | Act::Pack(_) | Act::Unpack(_)
        );
        let there = items.iter().filter(|_| copies).filter_map(|item| {
            let to = item.to.as_deref()?;
            Some((&*item.path, to))
        });
        let back = steps.iter().filter_map(|step| match step {
            Step::Moved { from, to, .. } | Step::Found { from, to, .. } => Some((&**to, &**from)),
            _ => None,
        });
        let ways: Vec<(&str, &str)> = there.chain(back).collect();
        into.extend(ways.iter().filter_map(|(_, to)| Some(split(to)?.0)));
        for folder in into {
            if let Ok(at) = self.place(folder) {
                self.clear_in(&at)?;
            }
        }
        for (path, to) in ways {
            let (Some((folder, name)), Some((goal, new))) = (split(path), split(to)) else {
                continue;
            };
            let (Ok(from), Ok(into)) = (self.place(folder), self.place(goal)) else { continue };
            self.clear_beneath((&from, name), (&into, new), 0)?;
        }
        Ok(())
    }

    /// Clears the folder `new` in `into`, to which the folder `name` in
    /// `from` goes, and those in it likewise: with the ones that have its
    /// name with a number, since it may have got such a one.
    fn clear_beneath(
        &mut self,
        (from, name): (&At<F>, &str),
        (into, new): (&At<F>, &str),
        depth: usize,
    ) -> Done<()> {
        self.listen()?;
        // What the drive calls it.
        let instead = self.drive(into).names.instead(new);
        let mut new = self.known_name(into, instead.as_deref().unwrap_or(new));
        let Some(from) = self.inside(from, name) else { return Ok(()) };
        let mut inner = self.files.kinds(&from.folder).unwrap_or_default();
        inner.retain(|(_, kind)| kind.is_none_or(|kind| kind == Kind::Folder));
        while let Ok(Some(_)) = self.files.facts(&into.folder, &new) {
            // It has a number since a file, or another folder, has the name.
            if let Some(into) = self.inside(into, &new) {
                self.clear_in(&into)?;
                for (name, _) in inner.iter().filter(|_| depth < DEPTH_MAX) {
                    self.clear_beneath((&from, name), (&into, name), depth + 1)?;
                }
            }
            new = names::next(&new, true);
        }
        Ok(())
    }

    pub(super) fn clear_in(&mut self, at: &At<F>) -> Done<()> {
        self.listen()?;
        for name in self.files.names(&at.folder).unwrap_or_default() {
            if is_part_of(&name, self.plan.mark) {
                self.will_change(at);
                self.drop_copy(at, &name);
            }
        }
        Ok(())
    }

    /// The folder `name` in `at`; none when there is no such folder that the
    /// person may look into.
    fn inside(&self, at: &At<F>, name: &str) -> Option<At<F>> {
        let folder = self.files.enter(&at.folder, name).ok()?;
        let facts = self.files.facts_of(Held::Folder(&folder)).ok()?;
        Some(Arc::new(Place::new(folder, at.path_of(name), &facts)))
    }
}
