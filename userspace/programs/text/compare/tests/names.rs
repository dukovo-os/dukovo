// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Names that the two sides of a merge do not agree on.

#![forbid(unsafe_code)]

use text_compare::{Defined, Finding, Names, Side, names_after};

/// A file as words: `def NAME` defines a name, `in TYPE NAME` one of a type,
/// `let NAME` one that holds in a part of the file, and every other word uses
/// one.
fn file(text: &str) -> Names {
    let mut names = Names::default();
    let mut within: Option<Option<String>> = None;
    let mut is_type = false;
    let mut at = 0;
    for word in text.split(' ') {
        let place = at..at + word.len();
        at += word.len() + 1;
        match word {
            "" => {}
            "def" => within = Some(Some(String::new())),
            "let" => within = Some(None),
            "in" => is_type = true,
            _ if std::mem::take(&mut is_type) => within = Some(Some(word.into())),
            _ => match within.take() {
                Some(within) => {
                    names.defined.push(Defined { name: word.into(), within, at: place });
                }
                None => names.used.push((word.into(), place)),
            },
        }
    }
    names
}

fn files<const N: usize>(texts: [&str; N]) -> [Names; N] {
    texts.map(file)
}

#[test]
fn a_renamed_name_that_the_other_side_uses_in_a_new_place_is_found() {
    let findings = names_after(
        &files(["def far def near def ship", "near"]),
        &files(["def far def nearest def ship", "nearest"]),
        &files(["def far def near def ship", "near list near"]),
        &files(["def far def nearest def ship", "nearest list near"]),
    );
    let gone = Finding::Gone {
        name: "near".into(),
        renamed: Some("nearest".into()),
        by: Side::One,
        file: 1,
        uses: std::iter::once(13..17).collect(),
    };
    assert_eq!(findings, [gone]);
}

#[test]
fn a_removed_name_has_no_new_one() {
    let findings = names_after(
        &files(["def near def ship", ""]),
        &files(["def near def ship", "near"]),
        &files(["def ship", ""]),
        &files(["def ship", "near"]),
    );
    let [Finding::Gone { renamed: None, by: Side::Other, file: 1, .. }] = &findings[..] else {
        panic!("{findings:?}");
    };
}

#[test]
fn a_name_with_several_new_ones_beside_it_is_not_called_renamed() {
    let findings = names_after(
        &files(["def near"]),
        &files(["def moon def tide"]),
        &files(["def near near"]),
        &files(["def moon def tide near"]),
    );
    assert!(matches!(&findings[..], [Finding::Gone { renamed: None, .. }]), "{findings:?}");
}

#[test]
fn a_name_put_in_the_place_of_a_removed_one_is_not_its_new_name() {
    let findings = names_after(
        &files(["def far def near def ship", "near"]),
        &files(["def far def sort def ship", ""]),
        &files(["def far def near def ship", "near near"]),
        &files(["def far def sort def ship", "near"]),
    );
    assert!(matches!(&findings[..], [Finding::Gone { renamed: None, .. }]), "{findings:?}");
    // What belongs to another type is no new name either.
    let findings = names_after(
        &files(["def far in ship near def boat"]),
        &files(["def far in crew sort def boat"]),
        &files(["def far in ship near def boat near"]),
        &files(["def far in crew sort def boat near"]),
    );
    assert!(matches!(&findings[..], [Finding::Gone { renamed: None, .. }]), "{findings:?}");
}

#[test]
fn a_name_that_both_renamed_alike_or_that_is_another_one_is_no_finding() {
    let none: [Finding; 0] = [];
    let (before, after) = (files(["def near", "near"]), files(["def nearest", "nearest"]));
    assert_eq!(names_after(&before, &after, &after, &after), none);
    // The other side took it away too, and has its uses from a library.
    let findings = names_after(
        &files(["def near", "near"]),
        &files(["", ""]),
        &files(["", "library near near"]),
        &files(["", "library near near"]),
    );
    assert_eq!(findings, none);
    // It held in a part of the file, and what is used is a field of that name.
    let findings = names_after(
        &files(["let near near"]),
        &files(["ship"]),
        &files(["let near near ship near"]),
        &files(["ship near"]),
    );
    assert_eq!(findings, none);
    // An argument of the same name hides it.
    let findings = names_after(
        &files(["def near", ""]),
        &files(["", ""]),
        &files(["def near", "def near near"]),
        &files(["", "def near near"]),
    );
    assert_eq!(findings, none);
}

#[test]
fn a_name_that_still_exists_somewhere_is_no_finding() {
    let none: [Finding; 0] = [];
    // The side that took one away still uses one of the same spelling.
    let findings = names_after(
        &files(["def near", "near"]),
        &files(["", "near"]),
        &files(["def near", "near near"]),
        &files(["", "near near"]),
    );
    assert_eq!(findings, none);
    // It moved to another file.
    let findings = names_after(
        &files(["def near", ""]),
        &files(["", "def near"]),
        &files(["def near near", ""]),
        &files(["near", "def near"]),
    );
    assert_eq!(findings, none);
    // It was never defined in these files.
    let findings =
        names_after(&files(["near"]), &files([""]), &files(["near near"]), &files(["near"]));
    assert_eq!(findings, none);
}

#[test]
fn a_name_that_both_added_is_defined_twice() {
    let findings = names_after(
        &files(["def near"]),
        &files(["def near def tide"]),
        &files(["def tide def near"]),
        &files(["def tide def near def tide"]),
    );
    assert_eq!(
        findings,
        [Finding::DefinedTwice { name: "tide".into(), file: 0, at: [4..8, 22..26] }]
    );
}

#[test]
fn a_name_that_one_side_defines_twice_itself_is_its_own_affair() {
    let findings = names_after(
        &files([""]),
        &files(["def tide def tide"]),
        &files([""]),
        &files(["def tide def tide"]),
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn a_name_may_be_there_twice_in_two_types_and_as_an_argument() {
    let twice = |one: &str, other: &str| {
        let both = format!("{one} {other}");
        names_after(&files([""]), &files([one]), &files([other]), &files([&both]))
    };
    assert_eq!(twice("in Ship len", "in Harbor len"), []);
    assert_eq!(twice("let count", "let count"), []);
    assert_eq!(twice("def count", "let count"), []);
    let found = twice("in Ship len", "in Ship len");
    assert!(matches!(&found[..], [Finding::DefinedTwice { at: [_, _], .. }]), "{found:?}");
}

#[test]
fn a_method_that_was_renamed_among_others_has_its_new_name() {
    let findings = names_after(
        &files(["in Ship far let at in Ship near let at in Ship list"]),
        &files(["in Ship far let at in Ship nearest let at in Ship list"]),
        &files(["in Ship far let at in Ship near let at in Ship list near"]),
        &files(["in Ship far let at in Ship nearest let at in Ship list near"]),
    );
    let [Finding::Gone { name, renamed: Some(now), .. }] = &findings[..] else {
        panic!("{findings:?}");
    };
    assert_eq!((&**name, &**now), ("near", "nearest"));
}
