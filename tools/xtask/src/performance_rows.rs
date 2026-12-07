// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the catalog of rows dukovo.org's performance page shows
//! (`docs/performance/rows.toml`, ADR 1001).
//!
//! The page shows the rows the catalog lists, in its order, under its
//! categories and with its plain titles, and says why each row it leaves
//! out is not there. A row is on the page only when the same program runs
//! on both sides. The site's build reads the catalog itself; these tests
//! fail when a row `ob bench` measures on both Radix and Linux in the
//! virtual machine ([`bench::vm_pairs`]) is in neither list, or a list
//! names a row that does not exist: add a row to the catalog when you add
//! it to `ob bench`.

use std::path::Path;

use serde::Deserialize;

use crate::{Context, Error, Result};

/// The catalog's file, from the repository root.
const CATALOG: &str = "docs/performance/rows.toml";

/// The page's categories, in the order it shows them.
const CATEGORIES: [&str; 7] = [
    "Starting programs",
    "Talking between programs",
    "Network on the same machine",
    "Disks",
    "Files on Btrfs",
    "Running Linux programs",
    "Using every core",
];

/// What a row's time is for.
const PER: [&str; 2] = ["operation", "MiB"];

/// The scaling rows `ob bench --scaling` measures, as the catalog names
/// them: the `*` stands for the worker count.
const SCALING_PATTERNS: [&str; 2] = ["posix_open_close_threads_*", "posix_open_close_processes_*"];

/// The catalog file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Catalog {
    /// The rows the page shows, in order.
    #[serde(rename = "row")]
    pub(crate) rows: Vec<CatalogRow>,
    /// The rows it leaves out, each with its reason.
    pub(crate) left_out: Vec<LeftOut>,
}

/// A row the page shows.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CatalogRow {
    /// The row's name on Dukovo's side, or a scaling pattern ending in `*`.
    pub(crate) name: String,
    /// One of [`CATEGORIES`].
    pub(crate) category: String,
    /// The row's plain title.
    pub(crate) title: String,
    /// The calls, short, shown in small type.
    pub(crate) how: String,
    /// What the time is for: one of [`PER`].
    pub(crate) per: String,
}

/// A row the page leaves out.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LeftOut {
    /// The row's name on Dukovo's side.
    pub(crate) name: String,
    /// Why the page does not show it, for a reader of the page.
    pub(crate) reason: String,
}

/// Reads the catalog of the repository at `root`.
///
/// # Errors
///
/// Fails when the file cannot be read or does not parse.
pub(crate) fn catalog(root: &Path) -> Result<Catalog> {
    let path = root.join(CATALOG);
    let text = std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).map_err(|err| Error::new(format!("{}: {err}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench;

    fn read() -> Catalog {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        catalog(&root).unwrap_or_else(|err| panic!("{err}"))
    }

    #[test]
    fn every_row_ob_bench_measures_in_the_virtual_machine_is_shown_or_left_out() {
        let catalog = read();
        for (radix, _) in bench::vm_pairs() {
            let shown = catalog.rows.iter().filter(|row| row.name == radix).count();
            let left_out = catalog.left_out.iter().filter(|row| row.name == radix).count();
            assert_eq!(
                shown + left_out,
                1,
                "{radix} must be in exactly one of `row` and `left_out` of {CATALOG}"
            );
        }
    }

    #[test]
    fn every_name_in_the_catalog_is_a_row_ob_bench_measures() {
        let catalog = read();
        let measured: Vec<&str> = bench::vm_pairs().map(|(radix, _)| radix).collect();
        for row in &catalog.rows {
            assert!(
                measured.contains(&row.name.as_str())
                    || SCALING_PATTERNS.contains(&row.name.as_str()),
                "{} in `row` is not a row `ob bench` measures on both systems",
                row.name
            );
        }
        for row in &catalog.left_out {
            assert!(
                measured.contains(&row.name.as_str()),
                "{} in `left_out` is not a row `ob bench` measures on both systems",
                row.name
            );
        }
    }

    #[test]
    fn every_row_has_a_known_category_a_known_unit_and_plain_text() {
        let catalog = read();
        for row in &catalog.rows {
            let name = &row.name;
            assert!(CATEGORIES.contains(&row.category.as_str()), "{name}: unknown category");
            assert!(PER.contains(&row.per.as_str()), "{name}: `per` must be one of {PER:?}");
            assert!(!row.title.is_empty(), "{name}: the title is empty");
            assert!(!row.how.is_empty(), "{name}: `how` is empty");
            assert!(!row.title.contains('`'), "{name}: the title has a backtick");
            assert!(!row.title.ends_with('.'), "{name}: the title ends with a period");
        }
        for row in &catalog.left_out {
            assert!(!row.reason.trim().is_empty(), "{}: the reason is empty", row.name);
        }
    }

    #[test]
    fn the_rows_follow_the_order_of_the_categories() {
        let catalog = read();
        let places: Vec<_> = catalog
            .rows
            .iter()
            .map(|row| CATEGORIES.iter().position(|name| *name == row.category))
            .collect();
        assert!(places.is_sorted(), "rows must follow the order of the categories");
        for category in CATEGORIES {
            assert!(
                catalog.rows.iter().any(|row| row.category == category),
                "no row is under {category}"
            );
        }
    }

    #[test]
    fn no_name_is_in_the_catalog_twice() {
        let catalog = read();
        let mut names: Vec<&str> = catalog.rows.iter().map(|row| row.name.as_str()).collect();
        names.extend(catalog.left_out.iter().map(|row| row.name.as_str()));
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total, "a name is listed twice in {CATALOG}");
    }
}
