// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of a view, walked without a window.

use std::collections::BTreeMap;

use super::rows::{Form, Opened, Row, RowKind, Rows};
use crate::document::TextDocument;
use crate::versions::{Side, VersionOptions, Versions};

const INLINE: Form = Form { beside: false, whole: false, headed: false };
const BESIDE: Form = Form { beside: true, whole: false, headed: false };

fn compared(old: &str, new: &str) -> Versions {
    Versions::new(&TextDocument::from(old), &TextDocument::from(new), &VersionOptions::new())
}

/// Thirty lines, of which line 10 became two and lines 20 and 21 one.
fn versions() -> Versions {
    let old: Vec<String> = (0..30).map(|n| format!("{n}\n")).collect();
    let mut new = old.clone();
    new[10] = "ten\nten and a half\n".to_owned();
    new[20] = "twenty\n".to_owned();
    new[21] = String::new();
    compared(&old.concat(), &new.concat())
}

/// Each row as a letter and its lines, counted from 0.
fn written(rows: &Rows) -> Vec<String> {
    let line = |line: Option<usize>| line.map_or("-".to_owned(), |line| line.to_string());
    let write = |row: Row| match row.kind {
        RowKind::Heading(part) => format!("heading {part}"),
        RowKind::Fold(gap) => format!("fold {gap}"),
        RowKind::Same => format!("same {} {}", line(row.old), line(row.new)),
        RowKind::Changed(change) => format!("{change} {} {}", line(row.old), line(row.new)),
    };
    let written: Vec<String> = rows.iter().map(write).collect();
    assert_eq!(written.len(), rows.len());
    assert!((0..rows.len()).all(|at| write(rows.row(at)) == written[at]));
    written
}

fn rows(form: Form, opened: &[(usize, Opened)]) -> Rows {
    Rows::new(&versions(), form, &opened.iter().copied().collect())
}

#[test]
fn one_column_has_what_went_above_what_came() {
    assert_eq!(
        written(&rows(INLINE, &[])),
        [
            "fold 0",
            "same 7 7",
            "same 8 8",
            "same 9 9",
            "0 10 -",
            "0 - 10",
            "0 - 11",
            "same 11 12",
            "same 12 13",
            "same 13 14",
            "fold 1",
            "same 17 18",
            "same 18 19",
            "same 19 20",
            "1 20 -",
            "1 21 -",
            "1 - 21",
            "same 22 22",
            "same 23 23",
            "same 24 24",
            "fold 2",
        ]
    );
}

#[test]
fn two_columns_have_a_changes_lines_beside_each_other_and_a_gap_after() {
    let written = written(&rows(BESIDE, &[]));
    assert_eq!(written[4..6], ["0 10 10", "0 - 11"]);
    assert_eq!(written[13..15], ["1 20 21", "1 21 -"]);
}

#[test]
fn a_heading_hides_the_lines_above_its_part_and_has_no_fold_over_it() {
    let form = Form { headed: true, ..INLINE };
    let rows = rows(form, &[(1, Opened { top: 1, bottom: 0 })]);
    let written = written(&rows);
    assert_eq!(written[..3], ["heading 0", "same 7 7", "same 8 8"]);
    assert_eq!(written[10..13], ["same 14 15", "heading 1", "same 17 18"]);
    assert_eq!((rows.hidden(0), rows.hidden(11)), (7, 2));
    assert_eq!((rows.of_gap(1), rows.of_line(Side::Old, 16)), (Some(11), Some(11)));
    // No part is below the last lines.
    assert_eq!(written.last().map(String::as_str), Some("fold 2"));
    assert_eq!(written.iter().filter(|row| row.starts_with("fold")).count(), 1);
}

#[test]
fn a_heading_stays_over_its_part_when_nothing_is_hidden() {
    let form = Form { headed: true, ..INLINE };
    let rows = rows(form, &[(0, Opened { top: usize::MAX, bottom: 0 })]);
    assert_eq!(written(&rows)[6..9], ["same 6 6", "heading 0", "same 7 7"]);
    assert_eq!(rows.hidden(7), 0);
}

#[test]
fn the_changed_lines_of_some_rows_are_those_in_them() {
    for form in [INLINE, BESIDE, Form { headed: true, ..INLINE }] {
        let rows = rows(form, &[]);
        for from in 0..rows.len() {
            for to in from..=rows.len() {
                for side in [Side::Old, Side::New] {
                    let changed = |row: &Row| matches!(row.kind, RowKind::Changed(_));
                    let one_by_one: Vec<usize> = (from..to)
                        .map(|at| rows.row(at))
                        .filter(changed)
                        .filter_map(|row| row.line(side))
                        .collect();
                    let found: Vec<usize> = rows.changed(from..to, side).flatten().collect();
                    assert_eq!(found, one_by_one, "{form:?} {from}..{to} {side:?}");
                }
            }
        }
    }
    let nothing = Rows::new(&compared("", ""), INLINE, &BTreeMap::new());
    assert_eq!(nothing.changed(0..1, Side::Old).count(), 0);
}

#[test]
fn a_fold_opens_from_either_end_until_nothing_is_hidden() {
    let gap = |top, bottom| rows(INLINE, &[(1, Opened { top, bottom })]);
    let between = |rows: &Rows| written(rows)[10..].to_vec();
    assert_eq!(between(&gap(1, 0))[..3], ["same 14 15", "fold 1", "same 17 18"]);
    assert_eq!(between(&gap(0, 1))[..3], ["fold 1", "same 16 17", "same 17 18"]);
    // One line alone is shown: the fold for it would be as tall.
    assert_eq!(between(&gap(1, 1))[..3], ["same 14 15", "same 15 16", "same 16 17"]);
    assert_eq!(between(&gap(20, 20))[..3], ["same 14 15", "same 15 16", "same 16 17"]);
}

#[test]
fn a_whole_file_has_no_fold() {
    let whole = rows(Form { whole: true, headed: true, ..INLINE }, &[]);
    let written = written(&whole);
    assert_eq!(written.len(), 30 + 3 + 2, "30 lines, three that came, two headings");
    assert_eq!(written[6..9], ["same 6 6", "heading 0", "same 7 7"]);
}

#[test]
fn a_line_finds_its_row_or_the_fold_that_hides_it() {
    for form in [INLINE, BESIDE, Form { headed: true, ..INLINE }] {
        let rows = rows(form, &[]);
        for (at, row) in rows.iter().enumerate().filter(|(_, row)| row.has_text()) {
            for side in [Side::Old, Side::New] {
                if let Some(line) = row.line(side) {
                    assert_eq!(rows.of_line(side, line), Some(at), "{form:?} {side:?} {line}");
                }
            }
        }
        let fold = rows.of_line(Side::New, 16).map(|at| rows.row(at).kind);
        let hides = if form.headed { RowKind::Heading(1) } else { RowKind::Fold(1) };
        assert_eq!(fold, Some(hides));
        assert_eq!(rows.of_line(Side::Old, 30), None);
    }
}

#[test]
fn a_change_is_found_below_and_above_a_row() {
    let rows = rows(INLINE, &[]);
    assert_eq!(rows.change_at_end(false), Some(4..7));
    assert_eq!(rows.change_at_end(true), Some(14..17));
    assert_eq!(rows.change_from(0, true), Some(4..7));
    assert_eq!(rows.change_from(5, true), Some(14..17));
    assert_eq!(rows.change_from(14, true), None);
    assert_eq!(rows.change_from(14, false), Some(4..7));
    assert_eq!(rows.change_from(6, false), None);
}

#[test]
fn a_fold_says_how_many_lines_it_hides() {
    let rows = rows(BESIDE, &[]);
    assert_eq!((rows.hidden(0), rows.hidden(1)), (7, 0));
}

#[test]
fn a_text_from_nothing_has_only_lines_that_came() {
    let rows = Rows::new(&compared("", "a\nb\n"), INLINE, &BTreeMap::new());
    assert_eq!(written(&rows), ["0 - 0", "0 - 1"]);
    assert_eq!(Rows::new(&compared("", ""), BESIDE, &BTreeMap::new()).len(), 0);
}
