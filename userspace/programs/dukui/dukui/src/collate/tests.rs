// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Order and folding in the person's language.

use std::cmp::Ordering;

use super::{SortKey, compare, fold, is_mark, sort_key, sort_key_in};
use crate::i18n::set_person;

fn read_in(tag: &str) {
    set_person(&[tag.parse().expect("a language tag")]);
}

fn sorted_by_compare(mut words: Vec<&'static str>) -> Vec<&'static str> {
    words.sort_by(|first, second| compare(first, second));
    words
}

#[test]
fn text_sorts_by_letter_before_case() {
    read_in("en-US");
    assert_eq!(
        sorted_by_compare(vec!["banana", "Apple", "apple", "Banana", "cherry"]),
        ["apple", "Apple", "banana", "Banana", "cherry"]
    );
}

#[test]
fn a_name_sorts_by_the_value_of_its_numbers() {
    read_in("en-US");
    let mut names = vec!["page 10", "Page 2", "page 9b", "letter", "page 2"];
    names.sort_by_cached_key(|name| sort_key(name));
    assert_eq!(names, ["letter", "page 2", "Page 2", "page 9b", "page 10"]);
    // Words as such have their digits read as letters.
    assert_eq!(compare("page 10", "page 2"), Ordering::Less);
}

#[test]
fn a_name_sorts_in_the_language_it_is_told() {
    read_in("en-US");
    let is_before = |language: &str| sort_key_in("ä", language) < sort_key_in("z", language);
    assert!(is_before("de"));
    assert!(!is_before("sv"));
    assert!(is_before("no language at all"));
    assert_eq!(sort_key_in("ä 2", "en-US"), sort_key("ä 2"));
}

#[test]
fn identical_text_is_equal_and_text_that_differs_only_in_case_or_accent_is_not() {
    read_in("en-US");
    assert_eq!(compare("cafe", "cafe"), Ordering::Equal);
    assert_ne!(compare("cafe", "Cafe"), Ordering::Equal);
    assert_eq!(compare("cafe", "café"), Ordering::Less);
}

#[test]
fn digits_sort_before_letters_and_a_shorter_word_before_its_extension() {
    read_in("en-US");
    assert_eq!(compare("9", "a"), Ordering::Less);
    assert_eq!(compare("note", "notes"), Ordering::Less);
    assert_eq!(compare("", "a"), Ordering::Less);
}

#[test]
fn a_letter_with_a_mark_sorts_where_its_language_puts_it() {
    read_in("de-DE");
    assert_eq!(compare("ä", "b"), Ordering::Less);
    read_in("sv-SE");
    assert_eq!(compare("ä", "z"), Ordering::Greater);
    assert_eq!(compare("z", "ö"), Ordering::Less);
}

#[test]
fn a_language_without_tailoring_sorts_by_the_root_order() {
    read_in("ar-XB");
    assert_eq!(compare("a", "b"), Ordering::Less);
}

#[test]
fn sort_keys_order_text_as_compare_does() {
    let words = ["zebra", "Äpfel", "apple", "Apple", "", "10", "9", "écrit", "ecrit", "Zoo", "ö"];
    for tag in ["en-US", "de-DE", "sv-SE", "fr-FR", "ja-JP"] {
        read_in(tag);
        for first in words {
            for second in words {
                assert_eq!(
                    SortKey::of(first).cmp(&SortKey::of(second)),
                    compare(first, second),
                    "{first:?} and {second:?} in {tag}"
                );
            }
        }
    }
}

#[test]
fn equal_text_has_equal_keys() {
    read_in("en-US");
    assert_eq!(SortKey::of("note"), SortKey::of("note"));
    assert_ne!(SortKey::of("note"), SortKey::of("Note"));
}

#[test]
fn folding_drops_case_and_accents() {
    let english = "en-US".parse().expect("a language tag");
    assert_eq!(fold("Café Crème", &english), "cafe creme");
    assert_eq!(fold("Straße", &english), "strasse");
    assert_eq!(fold("cafe\u{301}", &english), "cafe");
    assert_eq!(fold("", &english), "");
}

#[test]
fn folding_keeps_the_letters_a_language_counts_as_its_own() {
    let swedish = "sv-SE".parse().expect("a language tag");
    assert_eq!(fold("Åke Ödmann Ärlig Éva", &swedish), "åke ödmann ärlig eva");
    let german = "de-DE".parse().expect("a language tag");
    assert_eq!(fold("Ärger", &german), "arger");
}

#[test]
fn turkish_folds_the_dotted_and_dotless_i_apart() {
    let turkish = "tr-TR".parse().expect("a language tag");
    assert_eq!(fold("I", &turkish), "ı");
    assert_eq!(fold("İ", &turkish), "i");
    let english = "en-US".parse().expect("a language tag");
    assert_eq!(fold("I", &english), "i");
}

#[test]
fn a_mark_is_a_letter_that_goes_on_the_one_before() {
    assert!(is_mark('\u{301}'));
    assert!(is_mark('\u{93e}'));
    assert!(!is_mark('e'));
    assert!(!is_mark('1'));
}

fn language(tag: &str) -> unic_langid::LanguageIdentifier {
    tag.parse().expect("a language tag")
}

#[test]
fn folding_keeps_the_marks_that_belong_to_a_word_in_other_scripts() {
    let hindi = language("hi-IN");
    assert_eq!(fold("किताब", &hindi), "किताब");
    assert_ne!(fold("किताब", &hindi), fold("कतब", &hindi));
    // Hebrew points and Thai tone marks are part of their words too.
    let hebrew = language("he-IL");
    assert_eq!(fold("שָׁלוֹם", &hebrew), "שָׁלוֹם");
    let thai = language("th-TH");
    assert_eq!(fold("ไม้", &thai), "ไม้");
}

#[test]
fn text_folds_the_same_however_it_is_encoded() {
    let swedish = language("sv-SE");
    assert_eq!(fold("o\u{308}", &swedish), "ö");
    assert_eq!(fold("o\u{308}", &swedish), fold("ö", &swedish));
    let english = language("en-US");
    assert_eq!(fold("e\u{301}", &english), fold("é", &english));
    assert_eq!(fold("Åke", &swedish), fold("A\u{30a}ke", &swedish));
}

#[test]
fn a_vietnamese_letter_with_a_tone_keeps_its_own_base() {
    let vietnamese = language("vi-VN");
    assert_eq!(fold("ấ", &vietnamese), "â");
    assert_eq!(fold("a\u{302}\u{301}", &vietnamese), "â");
    assert_eq!(fold("ệ", &vietnamese), "ê");
    assert_eq!(fold("ạ", &vietnamese), "a");
    assert_eq!(fold("â", &vietnamese), fold("ấ", &vietnamese));
    assert_ne!(fold("a", &vietnamese), fold("ấ", &vietnamese));
}
