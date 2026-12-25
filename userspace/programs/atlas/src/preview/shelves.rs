// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is in an archive as rows, each beneath the folder it is in.
//!
//! An archive says its names in the order in which they were packed, and
//! may leave its folders out. A name may also lead out of the archive, with
//! `..` in it: that shows as it is, since nothing here follows a name.

use std::collections::HashMap;

use file_kit::Language;
use file_kit::kinds::{self, Kind};
use file_kit::list::What;
use file_work::inside::{self, Name};

/// In how many folders something shows, and how many rows there are at the
/// most: names of any length can be all folders.
const DEPTH_MOST: usize = 64;
const ROWS_MOST: usize = 4 * inside::NAMES_MAX;

/// A row of what an archive holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Shelf {
    /// In how many folders it is.
    pub depth: usize,
    /// Its name in the folder it is in.
    pub name: String,
    /// What it is.
    pub kind: Kind,
    /// How many bytes it is unpacked, and of a folder all that is in it;
    /// none where the archive does not say it.
    pub size: Option<u64>,
    /// When it was changed, in seconds since 1970 began.
    pub changed: Option<i64>,
}

/// The rows of an archive that holds `names`: in each folder the folders
/// first, then by the name as the person's language has it.
#[must_use]
pub fn shelves(names: &[Name]) -> Vec<Shelf> {
    let mut top = Place::default();
    let mut left = ROWS_MOST;
    for name in names {
        top.put(name, &mut left);
    }
    let mut rows = Vec::with_capacity(names.len());
    top.lay(0, &Language::of_person(), &mut rows);
    rows
}

/// Something in the archive while the rows are made.
#[derive(Default)]
struct Place {
    /// What is in it, by its name; empty for a file.
    holds: HashMap<String, Place>,
    is_folder: bool,
    size: Option<u64>,
    changed: Option<i64>,
}

impl Place {
    /// Puts `name` where its path says, and makes the folders on the way,
    /// as many places as are `left` and as deep as shows.
    fn put(&mut self, name: &Name, left: &mut usize) {
        let mut at = self;
        let parts = name.path.split('/').filter(|part| !matches!(*part, "" | "."));
        for (depth, part) in parts.enumerate() {
            at.is_folder = true;
            if !at.holds.contains_key(part) {
                if depth == DEPTH_MOST || *left == 0 {
                    return;
                }
                *left -= 1;
            }
            at = at.holds.entry(part.to_owned()).or_default();
        }
        at.is_folder |= name.kind == inside::Kind::Folder;
        at.size = name.size;
        at.changed = name.changed;
    }

    /// How large it is with all that is in it.
    fn bytes(&self) -> Option<u64> {
        if !self.is_folder {
            return self.size;
        }
        self.holds.values().filter_map(Place::bytes).reduce(u64::saturating_add)
    }

    /// Adds the rows of what is in it.
    fn lay(self, depth: usize, language: &Language, rows: &mut Vec<Shelf>) {
        let holds = self.holds.into_iter();
        let mut holds: Vec<_> = holds
            .map(|(name, place)| ((!place.is_folder, language.sort_key(&name)), name, place))
            .collect();
        holds.sort_by(|(one, name, _), (other, next, _)| one.cmp(other).then(name.cmp(next)));
        for (_, name, place) in holds {
            let what = if place.is_folder { What::Folder } else { What::File };
            rows.push(Shelf {
                depth,
                kind: kinds::of(&name, what, None),
                size: place.bytes(),
                changed: place.changed.filter(|_| !place.is_folder),
                name,
            });
            place.lay(depth + 1, language, rows);
        }
    }
}

#[cfg(test)]
mod tests {
    use file_work::inside::{Kind, Name};

    use super::shelves;

    fn name(path: &str, size: Option<u64>) -> Name {
        let kind = if path.ends_with('/') { Kind::Folder } else { Kind::File };
        Name { path: path.into(), kind, size, changed: Some(1) }
    }

    fn rows(names: &[Name]) -> Vec<String> {
        let line = |its: super::Shelf| {
            let size = its.size.map_or("?".to_owned(), |size| size.to_string());
            format!("{}{} {size}", "  ".repeat(its.depth), its.name)
        };
        shelves(names).into_iter().map(line).collect()
    }

    #[test]
    fn each_file_is_beneath_its_folder_which_has_the_size_of_all_in_it() {
        let names = [
            name("read me.txt", Some(1)),
            name("2026/house/roof.pdf", Some(2)),
            name("2026/", None),
            name("2026/Duke/vet april.pdf", Some(3)),
            name("2026/house/boiler.pdf", Some(4)),
            name("empty/", None),
        ];
        let expected = [
            "2026 9",
            "  Duke 3",
            "    vet april.pdf 3",
            "  house 6",
            "    boiler.pdf 4",
            "    roof.pdf 2",
            "empty ?",
            "read me.txt 1",
        ];
        assert_eq!(rows(&names), expected);
    }

    #[test]
    fn names_that_are_all_folders_are_cut_off() {
        let deep = |top: usize| name(&format!("{top}{}", "/f".repeat(30_000)), Some(1));
        let rows = shelves(&[deep(0)]);
        assert_eq!((rows.len(), rows[63].depth), (64, 63));
        let names: Vec<Name> = (0..1000).map(deep).collect();
        assert_eq!(shelves(&names).len(), super::ROWS_MOST);
    }

    #[test]
    fn a_name_that_leads_out_is_shown_as_it_is() {
        let names = [name("../../.profile", Some(1)), name("/etc//passwd", None)];
        let expected = [".. 1", "  .. 1", "    .profile 1", "etc ?", "  passwd ?"];
        assert_eq!(rows(&names), expected);
    }
}
