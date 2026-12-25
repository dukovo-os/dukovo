// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows of files that somebody else named by their paths, as the desktop
//! does for those that lie on it.

use file_work::split;
use sysapi::dir::Dir;

use super::item::Item;
use super::looking::{self, At, Eye};
use crate::Language;

/// The files at `paths` as rows, each with its whole path as its key. One that is
/// not there has none. This waits for the drives they are on.
#[must_use]
pub fn at(paths: &[String]) -> Vec<Item> {
    let mut eye = Eye::new(Language::of_person());
    paths.iter().filter_map(|path| row(&mut eye, path)).collect()
}

/// The file at `path` as a row that was on the screen: also when it was made,
/// if its drive says so, and what the person may do with it.
#[must_use]
pub fn in_full(path: &str) -> Option<Item> {
    let mut eye = Eye::new(Language::of_person());
    let row = row(&mut eye, path)?;
    let (folder, name) = split(path)?;
    let at = At { dir: Dir::open(folder).ok()?, path: folder.to_owned() };
    let mut facts = row.facts.as_deref()?.clone();
    facts.made = looking::made(&at, name);
    facts.access = Some(looking::access(&at, name, row.what, &facts));
    Some(row.with_facts(facts))
}

fn row(eye: &mut Eye, path: &str) -> Option<Item> {
    let (folder, name) = split(path)?;
    eye.look_around(folder);
    let at = At { dir: Dir::open(folder).ok()?, path: folder.to_owned() };
    let (what, facts) = eye.facts(&at, name).ok()??;
    Some(eye.item(path.into(), name.into(), what, false).with_facts(facts))
}

#[cfg(test)]
mod tests {
    use super::{at, in_full};
    use crate::list::What;
    use crate::scratch::Scratch;

    #[test]
    fn a_file_is_known_by_its_path_and_one_that_is_gone_has_no_row() {
        let scratch = Scratch::new();
        scratch.write("plan.txt", "Walk Duke at 7.");
        scratch.folder("letters");
        let paths = ["plan.txt", "gone.txt", "letters"].map(|name| scratch.path(name));
        let rows = at(&paths);
        let [plan, letters] = &rows[..] else { panic!("{rows:?}") };
        assert_eq!((&*plan.name, &*plan.key), ("plan.txt", paths[0].as_str()));
        assert_eq!(plan.facts.as_ref().map(|facts| facts.size), Some(15));
        assert_eq!(letters.what, What::Folder);
        assert!(plan.access().is_none());
        let plan = in_full(&paths[0]).unwrap();
        assert!(plan.access().is_some_and(|access| access.may.change));
        assert!(in_full(&paths[1]).is_none());
    }
}
