// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders that the arrow behind a step of the address lists.

use dukui::Text;
use file_kit::places::Where;
use file_work::join;

use super::field::{Ground, folders};

/// The most folders in one menu. One with more is gone through in the
/// window.
const LISTED: usize = 500;

/// A folder that an arrow lists.
#[derive(Clone, Debug, PartialEq)]
pub struct Beneath {
    /// Where it leads.
    pub to: Where,
    /// Its name.
    pub words: Text,
    /// Its icon.
    pub icon: &'static str,
}

/// The folders in the one at `above`, in the order of the person's
/// language. It reads the disk.
#[must_use]
pub fn beneath(above: &str, ground: &Ground) -> Vec<Beneath> {
    let mut names = folders(above);
    names.retain(|name| ground.hidden || !name.starts_with('.'));
    let mut named: Vec<(Text, String)> = names
        .into_iter()
        .map(|name| {
            let path = join(above, &name);
            (ground.places.words(&path), path)
        })
        .collect();
    named.sort_by_cached_key(|(_, path)| {
        ground.language.sort_key(path.rsplit('/').next().unwrap_or_default())
    });
    named.truncate(LISTED);
    let one = |(words, path): (Text, String)| Beneath {
        icon: ground.places.icon(&path),
        to: Where::Folder(path),
        words,
    };
    named.into_iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use file_kit::places::Where;

    use super::beneath;
    use crate::address::field::Ground;
    use crate::scratch::{Scratch, said};

    #[test]
    fn an_arrow_lists_folders_alone_and_in_order() {
        let scratch = Scratch::new();
        for name in ["Zoo", "éclairs", "documents", ".hidden", "page 10", "page 9"] {
            scratch.folder(name);
        }
        scratch.write("a file", "");
        let ground = Ground::of(&scratch.common(), &scratch.path(""), false, said);
        let names = |ground: &Ground| -> Vec<String> {
            let folders = beneath(&scratch.path(""), ground).into_iter();
            folders
                .map(|one| match one.to {
                    Where::Folder(path) => path.rsplit('/').next().unwrap().to_owned(),
                    other => panic!("{other:?} is no folder"),
                })
                .collect()
        };
        assert_eq!(names(&ground), ["documents", "éclairs", "page 9", "page 10", "Zoo"]);
        let all = Ground { hidden: true, ..ground };
        assert_eq!(names(&all).len(), 6);
    }
}
