// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::{Opened, Rank, Typed, Why};
use crate::names::Names;
use crate::question::Question;

fn names(all: &[&str]) -> Names {
    let mut names = Names::default();
    for name in all {
        names.add(name);
    }
    names
}

/// Why the question finds the name, if it does.
fn why(typed: &str, name: &str) -> Option<Why> {
    let (names, typed) = (names(&[name]), Typed::new(&Question::read(typed)));
    typed.why(&names, &typed.held(&names), 0)
}

#[test]
fn a_name_is_found_for_the_best_reason() {
    for (typed, name, expected) in [
        ("tax", "tax", Why::Same),
        ("tax", "Tax.ods", Why::Same),
        ("tax.ods", "Tax.ods", Why::Same),
        ("Tax  2026", "tax 2026.ods", Why::Same),
        ("tax", "tax 2026.ods", Why::Begins),
        ("tax", "tax.tar.gz", Why::Begins),
        ("tax 20", "tax 2026.ods", Why::Begins),
        ("tax ods", "tax.ods", Why::Same),
        ("R & D", "R&D plan", Why::Begins),
        ("2026 tax", "tax 2026.ods", Why::Word),
        ("tax", "my tax.ods", Why::Word),
        ("tax", "MyTaxes", Why::Word),
        ("ods tax", "my tax.ods", Why::Word),
        ("tax", "syntax.md", Why::Holds),
        ("my tax", "my syntax.md", Why::Holds),
        ("tax-2026", "2026 (tax)", Why::Word),
        ("\"tax 2026\"", "my tax 2026", Why::Word),
        ("kind:picture", "anything", Why::Begins),
    ] {
        assert_eq!(why(typed, name), Some(expected), "{typed} for {name}");
    }
    for (typed, name) in [("tax", "budget"), ("tax may", "tax"), ("\"2026 tax\"", "tax 2026")] {
        assert_eq!(why(typed, name), None, "{typed} for {name}");
    }
}

#[test]
fn the_words_a_name_lacks_are_told_by_their_place() {
    let names = names(&["tax may", "may", "old"]);
    let typed = Typed::new(&Question::read("tax -old may"));
    let held = typed.held(&names);
    assert_eq!([held.missing(0), held.missing(1), held.missing(2)], [0, 0b01, 0b11]);
    assert_eq!(typed.left_out(&names), Some(vec![false, false, true]));
    assert_eq!(Typed::new(&Question::read("tax")).left_out(&names), None);
}

#[test]
fn a_name_is_near_when_each_word_nearly_fits() {
    let names = names(&["Invoice April.pdf", "invoice.pdf", "april", "invoke april"]);
    let near = |typed: &str| Typed::new(&Question::read(typed)).near(&names);
    assert_eq!(near("invioce april"), [0]);
    assert_eq!(near("invioce"), [0, 1]);
    assert_eq!(near("\"invioce\""), [0; 0]);
}

#[test]
fn what_is_opened_lately_and_often_is_worth_more() {
    const DAY: i64 = 86_400;
    let now = 1_000 * DAY;
    let worth = |times, days: i64| Opened { times, last: now - days * DAY }.worth(now);
    assert!(worth(1, 0) > worth(1, 1) && worth(1, 6) > worth(1, 7));
    assert!(worth(3, 40) > worth(1, 3));
    assert_eq!(worth(0, 0), 0);
    assert_eq!(worth(u32::MAX, 0), worth(50, 0));
    assert_eq!(worth(1, -3), worth(1, 0), "a clock that was set back");
}

#[test]
fn files_stand_in_this_order() {
    let mut ranks = [
        Rank::new(true, Why::Same, 0, 5),
        Rank::new(true, Why::Word, 90, 1),
        Rank::new(true, Why::Word, 10, 9),
        Rank::new(true, Why::Word, 10, 8),
        Rank::new(true, Why::Inside, 100, 9),
        Rank::new(false, Why::Same, 100, 9),
    ];
    let expected = ranks;
    ranks.reverse();
    ranks.sort();
    assert_eq!(ranks, expected);
}

#[test]
fn the_largest_file_stands_first_where_only_a_size_is_asked_for() {
    let old_and_large = |typed: &str| {
        let question = Question::read(typed);
        let small = Rank::new(true, Why::Begins, 100, 9).for_size(&question, 2_000);
        let large = Rank::new(false, Why::Begins, 0, 1).for_size(&question, 3_000);
        large < small
    };
    assert!(old_and_large("size:>1kb") && old_and_large("kind:video size:>1kb -draft"));
    assert!(!old_and_large("tax size:>1kb") && !old_and_large("size:<1mb"));
}
