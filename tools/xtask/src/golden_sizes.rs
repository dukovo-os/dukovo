// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Holding the tests' golden pictures to a size.
//!
//! The pictures that DukUI and the apps are compared with are files of the
//! repository, and every version of each stays in its history for good. So
//! a picture is no larger than [`LARGEST`], but for the few in [`ALLOWED`],
//! and all of them together are no larger than [`BUDGET`]. A test of this
//! module holds the tree to that.
//!
//! A picture that is too large shows a whole window where the part that the
//! test is about would do. One that says nothing new to a person, as at
//! another scale or in another direction, is kept as a checksum of its
//! pixels, which catches as much (`dukui_render::golden::sums`).

use std::fs;
use std::path::Path;

use crate::{Context, Result};

/// The most bytes a picture has.
const LARGEST: u64 = 500_000;

/// The pictures allowed to be larger, below `userspace/programs`, and why.
const ALLOWED: &[(&str, &str)] = &[
    ("dukui/dukui/tests/golden/date_fields@1x.png", "fields and an open calendar in 12 looks"),
    ("dukui/dukui/tests/golden/figures@1x.png", "figures, their tiles and a table in 12 looks"),
    ("games/meander/tests/golden/full-screen-light-100-ltr.png", "a scene with textures"),
    ("games/meander/tests/golden/full-screen.png", "a scene with textures"),
    ("games/suits/tests/golden/home-light-100-ltr.png", "a scene with textures"),
];

/// The most bytes all pictures have together. Raise it with the pull request
/// that needs it, once what it adds cannot be cut or kept as checksums.
const BUDGET: u64 = 100_000_000;

/// Every picture in a folder `golden` or `pictures` of tests below `folder`,
/// by its path below `root`, with its size.
fn pictures(root: &Path, folder: &Path, found: &mut Vec<(String, u64)>) -> Result<()> {
    let reading = || format!("reading {}", folder.display());
    for entry in fs::read_dir(folder).context(reading)? {
        let entry = entry.context(reading)?;
        let path = entry.path();
        let kind = entry.file_type().context(reading)?;
        if kind.is_dir() {
            // Not what a build leaves, nor other people's crates.
            let name = entry.file_name();
            if name != "target" && name != "patched" {
                pictures(root, &path, found)?;
            }
        } else if kind.is_file()
            && path.extension().is_some_and(|ending| ending == "png")
            && is_golden(&path)
        {
            let below = path.strip_prefix(root).unwrap_or(&path);
            found.push((below.display().to_string(), entry.metadata().context(reading)?.len()));
        }
    }
    Ok(())
}

/// Whether the file `path` lies right in the golden pictures of tests.
fn is_golden(path: &Path) -> bool {
    path.parent().is_some_and(|folder| {
        folder.ends_with("tests/golden") || folder.ends_with("tests/pictures")
    })
}

/// What is wrong with the sizes of `pictures`, a line for each.
fn problems(
    pictures: &[(String, u64)],
    allowed: &[(&str, &str)],
    largest: u64,
    budget: u64,
) -> Vec<String> {
    let is_allowed = |name: &str| allowed.iter().any(|&(one, _)| one == name);
    let mut problems: Vec<String> = pictures
        .iter()
        .filter(|(name, size)| *size > largest && !is_allowed(name))
        .map(|(name, size)| format!("{name} has {size} bytes, and a picture has at most {largest}"))
        .collect();
    // A picture that is small again needs no leave to be large.
    problems.extend(
        allowed
            .iter()
            .filter(|(one, _)| !pictures.iter().any(|(name, size)| name == one && *size > largest))
            .map(|(one, _)| format!("{one} is allowed to be large and is not")),
    );
    let all: u64 = pictures.iter().map(|&(_, size)| size).sum();
    if all > budget {
        problems.push(format!("all pictures together have {all} bytes, of a budget of {budget}"));
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_golden_pictures_of_the_tree_keep_to_their_size() {
        let programs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../userspace/programs");
        let mut found = Vec::new();
        pictures(&programs, &programs, &mut found).unwrap();
        assert!(found.len() > 500, "only {} pictures were found", found.len());
        found.sort();
        let problems = problems(&found, ALLOWED, LARGEST, BUDGET);
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn a_large_picture_a_leave_nobody_needs_and_a_full_budget_are_told() {
        let of = |sizes: &[(&str, u64)]| -> Vec<(String, u64)> {
            sizes.iter().map(|&(name, size)| (name.to_owned(), size)).collect()
        };
        let tree = of(&[("a.png", 10), ("b.png", 11)]);
        assert_eq!(problems(&tree, &[("b.png", "a reason")], 10, 21), Vec::<String>::new());
        assert_eq!(
            problems(&tree, &[("a.png", "a reason")], 10, 20),
            [
                "b.png has 11 bytes, and a picture has at most 10",
                "a.png is allowed to be large and is not",
                "all pictures together have 21 bytes, of a budget of 20",
            ]
        );
    }

    #[test]
    fn only_what_tests_are_compared_with_is_golden() {
        assert!(is_golden(Path::new("atlas/tests/golden/home.png")));
        assert!(is_golden(Path::new("sdk/samples/comet/tests/pictures/flight.png")));
        assert!(!is_golden(Path::new("atlas/icons/golden.png")));
        assert!(!is_golden(Path::new("dukui/testdata/pictures/a.png")));
    }
}
