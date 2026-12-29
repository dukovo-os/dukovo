// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A page of a folder, read once, for whoever shows no list that follows it:
//! an AI client is told what is there and asks again when it wants to know
//! more.

use std::collections::HashSet;
use std::io;

use sysapi::dir::Dir;

use super::item::{Item, What};
use super::looking::{self, At, Eye};
use crate::Language;
use crate::names::Name;

/// Some of the rows of a folder, in the order of their names with folders
/// first.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// The rows, each with its facts.
    pub rows: Vec<Item>,
    /// How many the folder has in all.
    pub of: usize,
}

/// The rows of the folder at `path` from the one with the number `from` on,
/// no more than `most`. What is hidden is not among them, nor what another
/// computer has. This waits for the drive.
///
/// # Errors
///
/// When the folder cannot be read.
pub fn page(path: &str, from: usize, most: usize) -> io::Result<Page> {
    let mut eye = Eye::new(Language::of_person());
    eye.look_around(path);
    let at = At { dir: Dir::open(path)?, path: path.to_owned() };
    let hides = looking::hidden_names(&at.dir);
    let mut names = at.dir.names_iter()?;
    let mut rows = Vec::new();
    while let Some((name, mode)) = names.read_typed()? {
        // A name that is no text cannot be told to docd.
        let Some(name) = name.to_str() else { continue };
        if is_hidden(name, &hides) || eye.is_far(name) {
            continue;
        }
        let mode = mode.or_else(|| at.dir.stat_at(name).ok()?.map(|status| status.st_mode));
        let name = Name::from(name);
        rows.push(eye.item(name.clone(), name, mode.map_or(What::File, looking::what), false));
    }
    rows.sort_by_cached_key(|row| {
        (row.what != What::Folder, row.sort_key.clone(), Name::clone(&row.name))
    });
    let of = rows.len();
    let rows = rows.into_iter().skip(from).take(most);
    let known = rows.filter_map(|row| {
        let (_, mut facts) = eye.facts(&at, &row.name).ok()??;
        // It tells the file from the next one that gets its number.
        facts.made = looking::made(&at, &row.name);
        Some(row.with_facts(facts))
    });
    Ok(Page { rows: known.collect(), of })
}

/// The names that the folder at `path` hides beside those that begin with a
/// dot.
#[must_use]
pub fn hidden_in(path: &str) -> HashSet<String> {
    Dir::open(path).map_or_default(|dir| looking::hidden_names(&dir))
}

/// Whether a folder that hides `hides` hides `name`.
#[must_use]
pub fn is_hidden(name: &str, hides: &HashSet<String>) -> bool {
    name.starts_with('.') || hides.contains(name)
}

#[cfg(test)]
mod tests {
    use super::page;
    use crate::scratch::Scratch;

    #[test]
    fn a_page_has_folders_first_and_nothing_hidden() {
        let scratch = Scratch::new();
        for name in ["b.txt", "a.txt", ".key", "kept.txt", "c.txt"] {
            scratch.write(name, "12");
        }
        scratch.folder("letters");
        scratch.write(".hidden", "kept.txt\n");
        let path = scratch.path("");
        let path = path.trim_end_matches('/');
        let names = |from, most| {
            let page = page(path, from, most).unwrap();
            let names: Vec<String> = page.rows.iter().map(|row| row.name.to_string()).collect();
            (names.join(" "), page.of)
        };
        assert_eq!(names(0, 200), ("letters a.txt b.txt c.txt".into(), 4));
        assert_eq!(names(1, 2), ("a.txt b.txt".into(), 4));
        assert_eq!(names(4, 2), (String::new(), 4));
        let first = &page(path, 1, 1).unwrap().rows[0];
        assert_eq!(first.facts.as_ref().map(|facts| facts.size), Some(2));
        assert!(page(&scratch.path("gone"), 0, 1).is_err());
    }
}
