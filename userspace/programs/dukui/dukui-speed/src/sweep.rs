// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sizes DukUI's code has chosen, each tried at several values: the
//! apps of the measuring build are told one (`DUKUI_TUNE`,
//! `dukui_render::tuning`) and play the rows that it bears on, first as they
//! choose for themselves. A line then names the value beside the row:
//!
//! ```text
//! SPEED resize@threads=chosen response_median 5900000 ns
//! SPEED resize@threads=2 response_median 6100000 ns
//! ```

use crate::rows::{self, Row, Way};
use crate::stage::Stage;

/// A size, the values it is tried at, and the rows that show what it does.
#[derive(Debug)]
pub struct Size {
    name: &'static str,
    values: &'static [u64],
    rows: &'static [&'static str],
}

/// Every size there is to sweep. Two are chosen by the machine, so theirs
/// may not be among the values.
const SIZES: [Size; 5] = [
    // Threads that draw a frame, the window's own among them. Chosen: the
    // CPUs less two.
    Size {
        name: "threads",
        values: &[1, 2, 3, 4, 6, 8, 12],
        rows: &["redraw", "resize", "scroll"],
    },
    // Tiles of 256 by 256 pixels that one thread draws alone. Chosen: 4.
    Size {
        name: "alone",
        values: &[1, 2, 4, 8, 16],
        rows: &["redraw", "resize", "typing", "scroll"],
    },
    // How much of a view's height is drawn beyond it on each side of a list,
    // in percent. Chosen: 100.
    Size { name: "ahead", values: &[25, 50, 100], rows: &["scroll", "scroll_busy"] },
    // MiB of letters' pictures that are kept, at scale 1. Chosen: 8.
    Size { name: "glyphs", values: &[1, 2, 4, 8, 16], rows: &["scroll", "theme", "typing"] },
    // From how many KiB on a copy of a frame is written past the cache.
    // Chosen: half the last cache.
    Size { name: "past", values: &[0, 1024, 4096, 8192, 32768], rows: &["resize", "scroll"] },
];

/// The sizes that `names` name, or every one for none.
///
/// # Errors
///
/// When there is no size of a name.
pub fn asked(names: &[&str]) -> Result<Vec<&'static Size>, String> {
    if names.is_empty() {
        return Ok(SIZES.iter().collect());
    }
    let named = |name: &&str| {
        let size = SIZES.iter().find(|size| size.name == *name);
        size.ok_or_else(|| {
            let all: Vec<_> = SIZES.iter().map(|size| size.name).collect();
            format!("no size is called {name}; there are {}", all.join(", "))
        })
    };
    names.iter().map(named).collect()
}

/// Plays the rows of each of `sizes` as chosen and at each of its values, and
/// prints their lines. Returns whether every row could be measured.
pub fn run(stage: &mut Stage, sizes: &[&Size]) -> bool {
    let mut passed = true;
    let mut played = 0;
    for Size { name, values, rows } in sizes {
        for value in std::iter::once(None).chain(values.iter().map(Some)) {
            let tune = value.map(|value| format!("{name}={value}"));
            let at = tune.clone().unwrap_or_else(|| format!("{name}=chosen"));
            stage.tune = tune;
            for row in rows.iter().filter_map(|name| find(name)) {
                played += 1;
                match row.play(stage, Way::Timed) {
                    Ok(report) => {
                        report.lines().iter().for_each(|line| println!("{}", with(line, &at)));
                    }
                    Err(why) => {
                        println!("SPEED-FAILED {}@{at} {}", row.name, why.replace('\n', " "));
                        passed = false;
                    }
                }
            }
        }
    }
    println!("SPEED-DONE {played} rows");
    passed
}

fn find(name: &str) -> Option<&'static Row> {
    rows::all().find(|row| row.name == name)
}

/// `line` of a report with `at` after its row's name, the second word.
fn with(line: &str, at: &str) -> String {
    let mut words = line.splitn(3, ' ');
    let (kind, row, rest) = (words.next(), words.next(), words.next());
    match (kind, row, rest) {
        (Some(kind), Some(row), Some(rest)) => format!("{kind} {row}@{at} {rest}"),
        _ => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_names_rows_that_are_timed() {
        for size in &SIZES {
            for name in size.rows {
                let row = find(name).unwrap_or_else(|| panic!("no row is called {name}"));
                assert!(row.is_for(Way::Timed), "{name}");
            }
        }
    }

    #[test]
    fn sizes_are_found_by_name() {
        let names = |asked: &[&str]| -> Result<Vec<_>, String> {
            super::asked(asked).map(|sizes| sizes.iter().map(|size| size.name).collect())
        };
        assert_eq!(names(&["past", "ahead"]), Ok(vec!["past", "ahead"]));
        assert_eq!(names(&[]).unwrap().len(), SIZES.len());
        assert!(names(&["depth"]).unwrap_err().ends_with("threads, alone, ahead, glyphs, past"));
    }

    #[test]
    fn a_line_says_the_value_beside_its_row() {
        assert_eq!(
            with("SPEED resize response_median 6100000 ns", "threads=2"),
            "SPEED resize@threads=2 response_median 6100000 ns"
        );
        assert_eq!(with("SPEED-DONE", "threads=2"), "SPEED-DONE");
    }
}
