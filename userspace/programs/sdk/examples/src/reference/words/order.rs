// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Names in the order of the person's language, by a list of contacts.

use std::cmp::Ordering;

use dukui::collate::{self, SortKey};

#[test]
fn an_accent_sorts_beside_its_letter() {
    let mut names = vec!["Zoe", "Ólafur", "Oskar"];
    // ANCHOR: compare
    names.sort_by(|first, second| collate::compare(first, second));
    // ANCHOR_END: compare
    assert_eq!(names, ["Ólafur", "Oskar", "Zoe"]);
    assert_eq!(collate::compare("Oskar", "Oskar"), Ordering::Equal);
}

#[test]
fn a_key_sorts_as_compare_does() {
    let mut names = vec!["Zoe", "Ólafur", "Oskar"];
    // ANCHOR: SortKey
    // Each name's key is made once, however long the list is.
    names.sort_by_cached_key(|name| SortKey::of(name));
    // ANCHOR_END: SortKey
    assert_eq!(names, ["Ólafur", "Oskar", "Zoe"]);
}
