// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Translations read in a test, by a greeting in German.

use std::path::Path;

use dukui::i18n::{self, Catalog, Translations};
use dukui::prelude::*;
use dukui::widget::Direction;

#[test]
fn a_message_reads_in_german_and_falls_back_to_english() {
    // ANCHOR: Translations
    // ANCHOR: Catalog
    let mut catalog = Catalog::new();
    catalog.add("de", "words-shelf = Regal");
    // ANCHOR_END: Catalog
    let german = Translations::new(&["de-CH", "de"], &catalog);
    assert_eq!(german.format(&t!("words-shelf")), "Regal");
    assert_eq!(german.format(&t!("words-loan-reserved")), "Someone else reserved this book.");
    // ANCHOR_END: Translations
}

// ANCHOR: check
#[test]
fn the_translations_match_the_english() {
    assert_eq!(i18n::check(), Ok(()));
}
// ANCHOR_END: check

#[test]
fn a_crate_in_another_folder_is_checked_too() {
    // ANCHOR: check_folder
    // The folder holds the crate's Cargo.toml and its i18n folder.
    let problems = i18n::check_folder(Path::new(env!("CARGO_MANIFEST_DIR")));
    // ANCHOR_END: check_folder
    assert_eq!(problems, Ok(()));
}

#[test]
fn the_name_of_a_language_reads_its_own_way() {
    // ANCHOR: direction_of
    // For a name in its own language, in a list of languages.
    let way = i18n::direction_of("ar-EG");
    assert_eq!(way, Direction::RightToLeft);
    // ANCHOR_END: direction_of
}
