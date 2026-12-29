// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows of files that somebody else named by their paths, as the desktop
//! does for those that lie on it, and of those that lie beside one.

use dukui::DateTime;
use file_types::Class;
use file_work::{join, split};
use sysapi::dir::Dir;

use super::item::{Item, What};
use super::looking::{self, At, Eye, hidden_names};
use crate::order::{Order, Ranking};
use crate::{Language, kinds};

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

/// The rows of the files that a folder shows beside the file at `path` and
/// that are of its class, as pictures beside a picture, in the order `order`
/// as it is at `now`. The file is one of them, and the number says which. Each
/// has its whole path as its key.
///
/// None if the folder cannot be read or the file is not in it, and for a file
/// of no class, which has nothing in common with others of none. This waits
/// for the drive.
#[must_use]
pub fn beside(path: &str, order: Order, now: DateTime) -> Option<(Vec<Item>, usize)> {
    let (folder, name) = split(path)?;
    let class = |name: &str| kinds::of(name, What::File, None).class();
    let of = Some(class(name)).filter(|class| *class != Class::Other)?;
    let language = Language::of_person();
    let mut eye = Eye::new(language.clone());
    eye.look_around(folder);
    let at = At { dir: Dir::open(folder).ok()?, path: folder.to_owned() };
    let hidden = hidden_names(&at.dir);
    let mut names = at.dir.names_iter().ok()?;
    let mut rows = Vec::new();
    while let Some((its, _)) = names.read_typed().ok()? {
        let Some(its) = its.to_str().filter(|its| class(its) == of) else { continue };
        if (its.starts_with('.') || hidden.contains(its)) && its != name {
            continue;
        }
        let Ok(Some((what, facts))) = eye.facts(&at, its) else { continue };
        let item = eye.item(join(folder, its).into(), its.into(), what, false).with_facts(facts);
        if item.kind.class() == of {
            rows.push(item);
        }
    }
    let ranking = Ranking::new(order, language, now);
    rows.sort_by_cached_key(|item| ranking.rank(item));
    let at = rows.iter().position(|item| &*item.name == name)?;
    Some((rows, at))
}

#[cfg(test)]
mod tests {
    use super::{at, beside, in_full};
    use dukui::system::now;

    use crate::list::What;
    use crate::order::Order;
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

    #[test]
    fn beside_a_picture_are_the_pictures_of_its_folder_in_the_order_of_the_folder() {
        let scratch = Scratch::new();
        for name in ["b10.jpg", "b9.png", "plan.txt", ".old.jpg", "secret.jpg", "a.jpg"] {
            scratch.write(name, "x");
        }
        scratch.write(".hidden", "secret.jpg\n");
        scratch.folder("album.jpg");
        let names = |name: &str, order| {
            let (rows, at) = beside(&scratch.path(name), order, now())?;
            assert_eq!(*rows[at].key, *scratch.path(name));
            Some(rows.iter().map(|item| item.name.to_string()).collect::<Vec<_>>())
        };
        let by_name = Order::default();
        assert_eq!(names("b9.png", by_name).unwrap(), ["a.jpg", "b9.png", "b10.jpg"]);
        let down = Order { down: true, ..by_name };
        assert_eq!(names("b9.png", down).unwrap(), ["b10.jpg", "b9.png", "a.jpg"]);
        assert_eq!(names("plan.txt", by_name).unwrap(), ["plan.txt"]);
        let with_hidden = names("secret.jpg", by_name).unwrap();
        assert_eq!(with_hidden, ["a.jpg", "b9.png", "b10.jpg", "secret.jpg"]);
        assert_eq!(names("gone.jpg", by_name), None);
        assert_eq!(names("album.jpg", by_name), None, "a folder is no picture");
    }
}
