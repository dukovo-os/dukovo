// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines of apps that are only in folders that hold a certain entry
//! (`folders` of *file_actions*, manifest.json(5)): which of them the menu of
//! what is chosen has. The menus look whether the entry is there, in the
//! folder and those above it up to the home or the drive, and never into it.
//! docd looks again, in the same way, before it hands anything over. What
//! takes out the lines that do not fit: [`keep_offered`].

use file_work::holding::Holding;
use launchers::openers::{Opener, holds};

/// Takes out of `lines` each that the menu of `chosen`, a path each and
/// whether it is a folder, has not, for the person whose home is at `home`.
/// A line that looks for no entry stays. One that does stays only when each
/// of `chosen` lies in a folder that holds one of them. Where no line looks
/// for any, as with most apps, `chosen` is not gone through at all. Nothing
/// on another computer or a phone is looked at, as its answer may take long.
pub fn keep_offered<I>(lines: &mut Vec<Opener>, chosen: impl Fn() -> I, home: &str)
where
    I: IntoIterator<Item = (String, bool)>,
{
    // What each set of entries came to: an app's lines often have the same.
    let mut asked: Vec<(Vec<String>, bool)> = Vec::new();
    lines.retain(|line| {
        let names: Vec<&str> = holds(line).collect();
        if names.is_empty() {
            return true;
        }
        if let Some((_, fits)) = asked.iter().find(|(before, _)| *before == names) {
            return *fits;
        }
        let mut holding = Holding::new(names.iter().copied(), home);
        let fits = chosen().into_iter().all(|(path, is_folder)| {
            let folder = if is_folder {
                Some(&*path)
            } else {
                file_work::split(&path).map(|(folder, _)| folder)
            };
            folder.is_some_and(|folder| holding.has(folder))
        });
        asked.push((names.into_iter().map(str::to_owned).collect(), fits));
        fits
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use launchers::openers::{HOLDS, Opener};

    use super::keep_offered;
    use crate::scratch::Scratch;

    fn line(entry: Option<&str>) -> Opener {
        Opener {
            launcher: "org.example.log/main@file-history".into(),
            key: None,
            name: "Its History".into(),
            change: false,
            terminal: false,
            step: None,
            related: entry.map(|name| format!("{HOLDS}{name}")).into_iter().collect(),
        }
    }

    /// Whether the menu of `chosen` has `line`.
    fn is_offered(line: Opener, chosen: &[(String, bool)], home: &str) -> bool {
        let mut lines = vec![line];
        keep_offered(&mut lines, || chosen.iter().cloned(), home);
        !lines.is_empty()
    }

    #[test]
    fn a_line_is_offered_in_a_folder_that_holds_its_entry_and_below_it() {
        let scratch = Scratch::new();
        scratch.folder("project");
        scratch.folder("project/src");
        scratch.write("project/src/a.txt", "");
        scratch.folder("other");
        // Only that it is there counts, also as a file that points elsewhere.
        scratch.write("project/.git", "gitdir: /nowhere");
        let home = scratch.path("");
        let home = home.trim_end_matches('/');
        let offered = |chosen: &[(&str, bool)]| {
            let chosen: Vec<_> =
                chosen.iter().map(|(path, folder)| (scratch.path(path), *folder)).collect();
            is_offered(line(Some(".git")), &chosen, home)
        };
        assert!(offered(&[("project", true)]));
        assert!(offered(&[("project/src", true)]));
        assert!(offered(&[("project/src/a.txt", false)]));
        assert!(!offered(&[("other", true)]));
        assert!(!offered(&[("project", true), ("other", true)]));
    }

    #[test]
    fn a_line_without_entries_is_offered_and_one_with_them_not_on_another_computer() {
        let home = "/home/robin";
        let chosen = [("/network/nas:/films".to_owned(), true)];
        assert!(is_offered(line(None), &chosen, home));
        assert!(!is_offered(line(Some(".git")), &chosen, home));
    }

    #[test]
    fn what_is_chosen_is_gone_through_once_for_lines_alike_and_not_at_all_for_none() {
        let gone_through = Cell::new(0);
        let scratch = Scratch::new();
        scratch.folder("project");
        scratch.folder("project/.git");
        let home = scratch.path("");
        let left = |mut lines: Vec<Opener>| {
            gone_through.set(0);
            let chosen = || {
                gone_through.set(gone_through.get() + 1);
                [(scratch.path("project"), true)]
            };
            keep_offered(&mut lines, chosen, home.trim_end_matches('/'));
            (lines.len(), gone_through.get())
        };
        assert_eq!(left(vec![line(None), line(None)]), (2, 0));
        assert_eq!(left(vec![line(Some(".git")), line(None), line(Some(".git"))]), (3, 1));
        assert_eq!(left(vec![line(Some(".git")), line(Some(".hg"))]), (1, 2));
    }
}
