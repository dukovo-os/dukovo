// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Merging by the rules that read lines and words, one example for each, and
//! the answers a person can give.

#![forbid(unsafe_code)]

use text_compare::{Answer, Kind, Merge, Open, Rule, Rules, Side, State, Warning, carry};

/// A merge of three texts, one of whose rules may be on.
fn merged(base: &str, one: &str, other: &str, rules: Rules) -> Merge {
    Merge::new(base.as_bytes(), one.as_bytes(), other.as_bytes(), &rules)
}

fn text(merge: &Merge) -> String {
    String::from_utf8(merge.result().expect("no place is open")).expect("a text")
}

fn filled(by: Rule, look_over: bool) -> State {
    State::Filled { by, look_over }
}

const SAME_CHANGE: Rules = Rules { same_change: true, ..Rules::NONE };
const ONLY_SPACES: Rules = Rules { only_spaces: true, ..Rules::NONE };
const NEIGHBORS: Rules = Rules { neighbors: true, ..Rules::NONE };
const WORDS: Rules = Rules { words: true, ..Rules::NONE };

#[test]
fn what_one_side_changed_is_taken() {
    let merge = merged("a\nb\nc\nd\ne\n", "a\nB\nc\nd\ne\n", "a\nb\nc\nd\nE\n", Rules::NONE);
    assert_eq!(text(&merge), "a\nB\nc\nd\nE\n");
    let kinds: Vec<Kind> = merge.regions().iter().map(|region| region.kind).collect();
    assert_eq!(kinds, [Kind::Same, Kind::One, Kind::Same, Kind::Other]);
}

#[test]
fn the_same_change_on_both_sides_is_taken_once() {
    let merge = merged("a\nb\nc\n", "a\nmoon\nc\n", "a\nmoon\nc\n", Rules::NONE);
    assert_eq!(text(&merge), "a\nmoon\nc\n");
    assert_eq!(merge.regions()[1].kind, Kind::Alike);
}

#[test]
fn the_same_change_is_taken_once_in_a_larger_place_too() {
    let shared = "use harbor;\nuse moon;\nuse ship;\nuse tide;\n";
    let (one, other) = (format!("{shared}let a = 1;\n"), format!("{shared}let a = 2;\n"));
    let merge = merged("let a = 0;\n", &one, &other, SAME_CHANGE);
    assert_eq!(merge.places(), 2);
    assert_eq!(merge.state(0), &filled(Rule::SameChange, false));
    assert_eq!(merge.state(1), &State::Open);
    let region = &merge.regions()[merge.region_of(1)];
    assert_eq!(merge.lines(Side::One, region.lines.one.clone()), b"let a = 1;\n");
    assert_eq!(merge.lines(Side::Base, region.lines.base.clone()), b"let a = 0;\n");

    assert_eq!(merged("let a = 0;\n", &one, &other, Rules::NONE).places(), 1);
}

#[test]
fn the_same_change_is_not_taken_by_another_rule() {
    let (one, other) = ("a 2\nb 2\nc 1\n", "a 2\nb 1\nc 2\n");
    assert_eq!(merged("a 1\nb 1\nc 1\n", one, other, NEIGHBORS).open(), 1);
}

#[test]
fn the_shared_end_of_two_functions_stays_with_each() {
    let one = "a\nfn near() {\n    find(1);\n    done();\n}\n";
    let other = "a\nfn far() {\n    find(2);\n    done();\n}\n";
    let mut merge = merged("a\n", one, other, Rules::ALL);
    assert_eq!(merge.places(), 1, "the shared lines are no part of their own");
    merge.answer(0, Answer::Both { one_first: true });
    let expected =
        "a\nfn near() {\n    find(1);\n    done();\n}\nfn far() {\n    find(2);\n    done();\n}\n";
    assert_eq!(text(&merge), expected);

    let python = ["def near():\n    a()\n    done()\n", "def far():\n    b()\n    done()\n"];
    let mut merge = merged("", python[0], python[1], Rules::ALL);
    merge.answer(0, Answer::Both { one_first: false });
    assert_eq!(text(&merge), format!("{}{}", python[1], python[0]));
}

#[test]
fn a_function_that_both_added_beside_their_own_is_there_once() {
    let function = |name: &str| format!("fn {name}() {{\n    find();\n    done();\n}}\n");
    let method = |name: &str| format!("def {name}():\n    find()\n\n    done()\n");
    let functions: [&dyn Fn(&str) -> String; 2] = [&function, &method];
    for of in functions {
        let [near, moon, tide] = ["near", "moon", "tide"].map(of);
        for shared_first in [true, false] {
            let with = |own: &str| {
                let (first, second) = if shared_first { (&*near, own) } else { (own, &*near) };
                format!("a\n\n{first}\n{second}")
            };
            let mut merge = merged("a\n", &with(&moon), &with(&tide), Rules::ALL);
            assert_eq!(merge.open(), 1);
            let is_open = |place: &usize| *merge.state(*place) == State::Open;
            let open = (0..merge.places()).find(is_open).expect("one is open");
            merge.answer(open, Answer::Both { one_first: true });
            assert_eq!(text(&merge), with(&format!("{moon}\n{tide}")));
        }
    }
}

#[test]
fn a_side_that_changed_only_spaces_gives_the_other_its_style() {
    let base = "if near {\nfind(a);\nlog(a);\n}\n";
    let one = "if near {\n    find(a);\n    log(a);\n}\n";
    let other = "if near {\nfind(a, 20);\nsort(a);\nlog(a);\n}\n";
    let merge = merged(base, one, other, ONLY_SPACES);
    assert_eq!(merge.state(0), &filled(Rule::OnlySpaces, true));
    assert_eq!(text(&merge), "if near {\n    find(a, 20);\n    sort(a);\n    log(a);\n}\n");

    let no_matter = Rules { leading_space_matters: false, ..ONLY_SPACES };
    let merge = merged(base, one, other, no_matter);
    assert_eq!(merge.state(0), &filled(Rule::OnlySpaces, false));
    assert_eq!(merged(base, one, other, Rules::NONE).open(), 1);
}

#[test]
fn spaces_inside_a_line_need_no_look() {
    let merge = merged("let a=b;\n", "let a = b;\n", "let a=c;\n", ONLY_SPACES);
    assert_eq!(merge.state(0), &filled(Rule::OnlySpaces, false));
    assert_eq!(text(&merge), "let a = c;\n");
}

#[test]
fn a_space_that_parts_a_word_is_no_mere_space() {
    let merge = merged("elseif\n", "else if\n", "elsewhere\n", ONLY_SPACES);
    assert_eq!(merge.state(0), &State::Open);
}

#[test]
fn a_side_that_changed_nothing_there_has_no_style_to_give() {
    // Both changed the first line alike, and one of them the second too.
    let merge = merged("a 1\nb 1\n", "a 2\nb 1\n", "a 2\nb 3\n", Rules::ALL);
    assert_eq!(merge.state(0), &filled(Rule::SameChange, false));
    assert_eq!(merge.state(1), &filled(Rule::Neighbors, true));
    assert_eq!(text(&merge), "a 2\nb 3\n");

    let without = Rules { neighbors: false, ..Rules::ALL };
    assert_eq!(merged("a 1\nb 1\n", "a 2\nb 1\n", "a 2\nb 3\n", without).open(), 1);
}

#[test]
fn letters_that_are_no_utf_8_are_not_taken_for_spaces() {
    let (base, one, other) = (b"caf\xe9 a\n", b"caf\xe8 a\n", b"caf\xe9 b\n");
    for (one, other) in [(one, other), (other, one)] {
        assert_eq!(Merge::new(base, one, other, &Rules::ALL).open(), 1);
    }
    // Beside such a line, one that has other spaces.
    let (base, one, other) = (b"caf\xe9 a\nb=1\n", b"caf\xe9 a\nb = 1\n", b"caf\xe9 c\nb=1\n");
    let merge = Merge::new(base, one, other, &Rules::ALL);
    assert_eq!(merge.state(0), &filled(Rule::OnlySpaces, false));
    assert_eq!(merge.result().as_deref(), Ok(&b"caf\xe9 c\nb = 1\n"[..]));
}

#[test]
fn the_end_of_a_line_stays_changed_where_the_other_side_wrote_another_line() {
    for (base, one, other, expected) in [
        ("a\nb\nc\n", "a\r\nb\nc\n", "near\nb\nc\n", "near\r\nb\nc\n"),
        ("a\nb", "a\nb\n", "a\nnear", "a\nnear\n"),
        ("a\nb\n", "a\nb", "a\nnear\n", "a\nnear"),
        ("a\nb\n", "a\nb", "a\nb\nnear\n", "a\nb\nnear"),
    ] {
        for (one, other) in [(one, other), (other, one)] {
            let merge = merged(base, one, other, ONLY_SPACES);
            assert_eq!(merge.state(0), &filled(Rule::OnlySpaces, false));
            assert_eq!(text(&merge), expected);
        }
    }
}

#[test]
fn a_line_too_long_to_tell_its_words_stays_open() {
    let line = |word: &str, space: &str| format!("{word}{}\n", format!("{space}+").repeat(5000));
    let merge = merged(&line("a", ""), &line("a", " "), &line("b", ""), Rules::ALL);
    assert_eq!(merge.open(), 1, "the other side's spaces would be lost");
}

#[test]
fn the_mark_of_utf_8_stays_at_the_start() {
    let marked = |text: &str| format!("\u{feff}{text}");
    let (base, added) = ("a\nb\n", "moon\na\nb\n");
    for (one, other) in [(marked(base), added.to_string()), (added.to_string(), marked(base))] {
        let merge = merged(base, &one, &other, Rules::ALL);
        assert!(merge.mark_settled());
        assert_eq!((merge.places(), text(&merge)), (0, marked(added)));
    }
    let merge = merged(&marked(base), base, &marked(added), Rules::ALL);
    assert_eq!((merge.places(), text(&merge)), (0, added.to_string()));
    assert!(!merged(&marked(base), "", &marked(added), Rules::ALL).mark_settled());

    let mut merge = merged(&marked(base), &marked("moon\nb\n"), &marked("tide\nb\n"), Rules::ALL);
    assert!(!merge.mark_settled());
    merge.answer(0, Answer::Both { one_first: true });
    assert_eq!(text(&merge), marked("moon\ntide\nb\n"));
    merge.answer(0, Answer::Lines(vec![(Side::Other, 0), (Side::One, 0), (Side::Base, 0)]));
    assert_eq!(text(&merge), marked("tide\nmoon\na\nb\n"));
}

#[test]
fn the_indent_of_python_is_looked_over() {
    let base = "for h in all:\n    near(h)\nlog(h)\n";
    let one = "for h in all:\n    near(h)\n    log(h)\n";
    let other = "for h in all:\n    near(h)\nlog(h, 1)\n";
    let merge = merged(base, one, other, Rules::ALL);
    assert_eq!(merge.state(0), &filled(Rule::OnlySpaces, true));
    assert_eq!(text(&merge), "for h in all:\n    near(h)\n    log(h, 1)\n");
    assert_eq!(merge.to_look_over(), 1);
}

#[test]
fn a_side_that_changed_how_lines_end_has_its_way() {
    let (base, one, other) = ("a\nb\nc\n", "a\r\nb\r\nc\r\n", "a\nmoon\nc\n");
    let merge = merged(base, one, other, ONLY_SPACES);
    assert!(merge.line_ends_settled());
    assert_eq!((merge.places(), text(&merge)), (0, "a\r\nmoon\r\nc\r\n".into()));
    let merge = merged(base, other, one, ONLY_SPACES);
    assert_eq!(text(&merge), "a\r\nmoon\r\nc\r\n");
    assert_eq!(merged(base, one, other, Rules::NONE).open(), 1);
}

#[test]
fn a_file_with_returns_keeps_them() {
    let (base, one, other) = ("a\r\nb\r\n", "a\r\nmoon\r\n", "a\r\ntide\r\n");
    let mut merge = merged(base, one, other, Rules::ALL);
    merge.answer(0, Answer::Both { one_first: true });
    assert_eq!(text(&merge), "a\r\nmoon\r\ntide\r\n");
}

#[test]
fn neighboring_lines_are_both_taken_and_looked_over() {
    let merge =
        merged("near(1);\nfar(1);\n", "near(2);\nfar(1);\n", "near(1);\nfar(3);\n", NEIGHBORS);
    assert_eq!(merge.state(0), &filled(Rule::Neighbors, true));
    assert_eq!(text(&merge), "near(2);\nfar(3);\n");
}

#[test]
fn lines_put_in_at_one_point_have_no_order_and_stay_open() {
    let merge = merged("a\nb\n", "a\nmoon\nb\n", "a\ntide\nb\n", Rules::ALL);
    assert_eq!(merge.state(0), &State::Open);
}

#[test]
fn different_words_of_one_line_are_both_taken_and_looked_over() {
    let merge = merged(
        "fn near(list: &List) -> Row {\n",
        "pub fn near(list: &List) -> Row {\n",
        "fn near(list: &List, most: usize) -> Row {\n",
        WORDS,
    );
    assert_eq!(merge.state(0), &filled(Rule::Words, true));
    assert_eq!(text(&merge), "pub fn near(list: &List, most: usize) -> Row {\n");
}

#[test]
fn a_line_that_one_side_wrote_anew_has_no_words_to_join() {
    let base = "near far ship tide sail;\n";
    let merge =
        merged(base, "moon sun star rock sail;\n", "near far ship tide mast;\n", Rules::ALL);
    assert_eq!(merge.state(0), &State::Open);
}

#[test]
fn the_same_word_changed_by_both_stays_open() {
    let merge =
        merged("speed = 10 knots\n", "speed = 20 knots\n", "speed = 30 knots\n", Rules::ALL);
    assert_eq!(merge.state(0), &State::Open);
    assert_eq!(merge.warning(0), None);
}

#[test]
fn operators_of_different_rank_are_never_joined_by_a_rule() {
    let base = "  .filter(|h| h.tide)\n";
    let (one, other) =
        ("  .filter(|h| h.moon || h.tide)\n", "  .filter(|h| h.tide && !h.closed)\n");
    let mut merge = merged(base, one, other, Rules::ALL);
    assert_eq!(merge.state(0), &State::Open);
    assert_eq!(merge.warning(0), Some(Warning::MixedOperators { looser: "||", tighter: "&&" }));

    merge.answer(0, Answer::Both { one_first: true });
    assert_eq!(text(&merge), "  .filter(|h| h.moon || h.tide && !h.closed)\n");
    assert_eq!(
        merge.warning(0),
        Some(Warning::MixedOperators { looser: "||", tighter: "&&" }),
        "the person is told beside it"
    );

    merge.answer(0, Answer::One);
    assert_eq!(merge.warning(0), None);
}

#[test]
fn every_answer_gives_its_lines() {
    let merge = merged("a\nb\nc\n", "a\nmoon\nsun\nc\n", "a\ntide\nc\n", Rules::ALL);
    let with = |answer: Answer| {
        let mut merge = merge.clone();
        merge.answer(0, answer);
        text(&merge)
    };
    assert_eq!(merge.result(), Err(Open { places: 1 }));
    assert_eq!(with(Answer::One), "a\nmoon\nsun\nc\n");
    assert_eq!(with(Answer::Other), "a\ntide\nc\n");
    assert_eq!(with(Answer::Both { one_first: true }), "a\nmoon\nsun\ntide\nc\n");
    assert_eq!(with(Answer::Both { one_first: false }), "a\ntide\nmoon\nsun\nc\n");
    assert_eq!(with(Answer::Neither), "a\nc\n");
    let lines = vec![(Side::One, 1), (Side::Other, 0), (Side::Base, 0), (Side::One, 9)];
    assert_eq!(with(Answer::Lines(lines)), "a\nsun\ntide\nb\nc\n");
    assert_eq!(with(Answer::Typed(b"star".to_vec())), "a\nstar\nc\n");
    assert_eq!(merge.open(), 1, "a clone is another merge");
}

#[test]
fn lines_that_both_added_are_in_both_only_once() {
    let one = "use a::near;\nuse b::ship;\n";
    let other = "use a::near;\nuse c::tide;\n";
    let mut merge = merged("", one, other, Rules::NONE);
    merge.answer(0, Answer::Both { one_first: true });
    assert_eq!(text(&merge), "use a::near;\nuse b::ship;\nuse c::tide;\n");
}

#[test]
fn entries_that_differ_in_one_line_are_each_whole_in_both() {
    let package = |name: &str| format!("\n[[package]]\nname = \"{name}\"\nversion = \"1.0\"\n");
    let message = |word: &str| format!("\nmsgid \"{word}\"\nmsgstr \"\"\n");
    let section = |name: &str| format!("[{name}]\nkind = 1\n");
    let paragraph = |word: &str| format!("\nThe {word} is up.\n");
    let row = |word: &str| format!("<tr>\n<td>{word}</td>\n</tr>\n");
    let block = |word: &str| format!("{word}\n}}\n");
    let entries: [&dyn Fn(&str) -> String; 6] =
        [&package, &message, &section, &paragraph, &row, &block];
    for entry in entries {
        let (one, other) = (entry("moon"), entry("tide"));
        let with = |more: &str| format!("first\n{more}");
        for rules in [Rules::NONE, Rules::ALL] {
            let mut merge = merged("first\n", &with(&one), &with(&other), rules);
            assert_eq!((merge.places(), merge.open()), (1, 1), "{one}");
            merge.answer(0, Answer::Both { one_first: true });
            assert_eq!(text(&merge), with(&(one.clone() + &other)));
        }
    }
}

#[test]
fn lines_of_one_kind_are_taken_once_where_both_added_them() {
    for [shared, one, other] in [
        ["use a::near;\n", "use b::ship;\n", "use c::tide;\n"],
        ["- near\n", "- ship\n", "- tide\n"],
        ["near = 1\n", "ship = 2\n", "tide = 3\n"],
        ["near: 1\n", "ship: 2\n", "tide: 3\n"],
        ["## 1.1\n\n", "- ship\n", "- tide\n"],
    ] {
        let merge =
            merged("", &(shared.to_string() + one), &(shared.to_string() + other), Rules::ALL);
        assert_eq!((merge.places(), merge.open()), (2, 1), "{shared}");
        assert_eq!(merge.state(0), &filled(Rule::SameChange, false));
    }
}

#[test]
fn a_last_line_without_an_end_follows_the_side_that_changed_it() {
    let both = Answer::Both { one_first: true };
    for (base, one, other, expected) in [
        ("a", "a\nmoon", "a\ntide", "a\nmoon\ntide"),
        ("a\n", "a\nmoon\n", "a\ntide", "a\nmoon\ntide"),
        ("a\n", "a\nmoon", "a\ntide\n", "a\nmoon\ntide"),
        ("a", "a\nmoon\n", "a\ntide", "a\nmoon\ntide\n"),
    ] {
        let mut merge = merged(base, one, other, Rules::NONE);
        merge.answer(0, both.clone());
        assert_eq!(text(&merge), expected, "{base:?} {one:?} {other:?}");
    }
}

#[test]
fn a_rule_is_taken_back_accepted_and_overruled() {
    let mut merge = merged("a 1\nb 1\n", "a 2\nb 1\n", "a 1\nb 2\n", Rules::ALL);
    assert_eq!((merge.open(), merge.to_look_over()), (0, 1));
    merge.accept(0);
    assert_eq!(merge.state(0), &filled(Rule::Neighbors, false));
    assert_eq!(merge.to_look_over(), 0);
    merge.answer(0, Answer::Other);
    assert_eq!(text(&merge), "a 1\nb 2\n");
    merge.clear(0);
    assert_eq!(merge.open(), 1);
}

#[test]
fn the_text_so_far_says_where_each_region_lies() {
    let merge = merged("a\nb\nc\n", "a\nmoon\nc\n", "a\ntide\nc\n", Rules::ALL);
    let so_far = merge.text_so_far();
    assert_eq!(so_far.text, b"a\nb\nc\n", "an open place holds what was before");
    assert_eq!(so_far.regions, [0..2, 2..4, 4..6]);
}

#[test]
fn an_answer_goes_along_to_the_same_place_in_another_merge() {
    let (base, one, other) = ("a\nb\nc\n", "a\nmoon\nc\n", "a\ntide\nc\n");
    let mut merge = merged(base, one, other, Rules::ALL);
    merge.answer(0, Answer::Lines(vec![(Side::Other, 0), (Side::One, 0)]));

    let further_down = |text: &str| format!("new\nlines\n{}", text.replace("moon\n", "moon  \n"));
    let mut next =
        merged(&further_down(base), &further_down(one), &further_down(other), Rules::ALL);
    assert_eq!(merge.key(0), next.key(0));
    assert_eq!(carry(&merge, &mut next), 0);
    assert_eq!(text(&next), "new\nlines\na\ntide\nmoon  \nc\n");

    let mut another = merged(base, "a\nstar\nc\n", other, Rules::ALL);
    assert_ne!(merge.key(0), another.key(0));
    assert_eq!(carry(&merge, &mut another), 1);
    assert_eq!(another.open(), 1);
}

#[test]
fn of_places_that_say_the_same_each_keeps_its_own_answer() {
    let twice = |word: &str| format!("a\n{word}b\nc\na\n{word}b\n");
    let [base, one, other] = ["", "moon\n", "tide\n"].map(twice);
    let mut merge = merged(&base, &one, &other, Rules::NONE);
    assert_eq!((merge.places(), merge.key(0)), (2, merge.key(1)));
    merge.answer(1, Answer::Other);

    let mut same = merged(&base, &one, &other, Rules::NONE);
    assert_eq!(carry(&merge, &mut same), 0);
    assert_eq!([0, 1].map(|place| same.state(place)), [&State::Open, merge.state(1)]);

    let mut single = merged("a\nb\n", "a\nmoon\nb\n", "a\ntide\nb\n", Rules::NONE);
    assert_eq!(carry(&merge, &mut single), 0);
    assert_eq!(text(&single), "a\ntide\nb\n", "the answer goes to the one place left");
}

#[test]
fn of_different_answers_to_the_same_lines_none_goes_to_fewer_places() {
    let twice = |word: &str| format!("a\n{word}b\nc\na\n{word}b\n");
    let [base, one, other] = ["", "moon\n", "tide\n"].map(twice);
    let mut merge = merged(&base, &one, &other, Rules::NONE);
    merge.answer(0, Answer::One);
    merge.answer(1, Answer::Other);
    let single = || merged("a\nb\n", "a\nmoon\nb\n", "a\ntide\nb\n", Rules::NONE);
    let mut next = single();
    assert_eq!((carry(&merge, &mut next), next.open()), (2, 1));

    merge.answer(1, Answer::One);
    let mut next = single();
    assert_eq!((carry(&merge, &mut next), next.open()), (1, 0));
    assert_eq!(text(&next), "a\nmoon\nb\n");
}

#[test]
fn a_line_put_in_beside_lines_that_are_gone_stays_open() {
    let base = "a\nnear();\nfar();\nb\n";
    let longer = base.replace("far();\n", "far();\nlast();\n");
    let earlier = base.replace("near();\n", "first();\nnear();\n");
    for added in [&longer, &earlier] {
        assert_eq!(merged(base, added, "a\nb\n", Rules::ALL).open(), 1);
        assert_eq!(merged(base, "a\nb\n", added, Rules::ALL).open(), 1);
    }
}

#[test]
fn a_line_that_both_put_in_at_different_points_stays_open() {
    let other = "use a;\nuse b;\nuse f::{g, h};\n";
    assert_eq!(merged("use f;\n", "use b;\nuse f;\n", other, Rules::ALL).open(), 1);
    assert_eq!(merged("use f;\n", "use c;\nuse f;\n", other, Rules::ALL).open(), 0);
    // A brace is in many places.
    let (one, other) = ("if c() {\n}\nuse f;\n", "use a;\nuse f::{\n    g,\n}\n");
    assert_eq!(merged("use f;\n", one, other, Rules::ALL).open(), 0);
}

#[test]
fn what_both_did_at_different_points_is_not_done_twice() {
    let joined = |base: &str, one: &str, other: &str| {
        let [there, back] = [(one, other), (other, one)]
            .map(|(one, other)| merged(base, one, other, Rules::ALL).open() == 0);
        assert_eq!(there, back, "the sides are equals");
        there
    };
    // The same call, in a line of its own and in a condition.
    let base = "if self.bar(now)\n";
    assert!(!joined(
        base,
        "self.title(now);\nif self.bar(now)\n",
        "if self.title(now)\n    || self.bar(now)\n"
    ));
    // The same argument, in one line.
    let base = "service: new(person, cut_off, marks),\n";
    let other = "service: new(person, before, common, marks),\n";
    assert!(!joined(base, "service: new(person, cut_off, common, marks),\n", other));
    assert!(joined(
        base,
        "service: new(person, cut_off, clock, marks),\n",
        "service: new(person, before, marks),\n"
    ));
    // An argument that other lines have is as new in this one.
    let base = "near();\nstart(first, second, third);\n";
    let one = base.replace("(first", "(near, first");
    assert!(!joined(base, &one, &base.replace("third", "near, third")));
    assert!(joined(base, &one, &base.replace("third", "far, third")));
    // The same name in a list of names that is laid out anew.
    let base = "    heading, menu, command, specs,\n    radio, separator,\n";
    let one = "    heading, menu, specs,\n    radio, separator, slider,\n";
    let other = "    heading, menu, command, specs,\n    radio, separator,\n    slider, tip,\n";
    assert!(!joined(base, one, other));
    assert!(joined(base, one, &other.replace("slider", "switch")));
    // A name that was there before is no sign of it.
    assert!(joined(
        "near(a);\nfar(b);\nlet cx = 1;\n",
        "near(a, cx);\nfar(b);\nlet cx = 1;\n",
        "near(a);\nfar(b, cx);\nlet cx = 1;\n"
    ));
    // Nor is one word of many that two people wrote.
    let base = "The ship left the harbor at noon.\nIt was late.\n";
    let one = "The ship left the harbor at noon, because of wind and rain.\nIt was late.\n";
    let other =
        "The ship left the harbor at noon.\nIt was late because nobody had seen them sail.\n";
    assert!(joined(base, one, other));
}

#[test]
fn lines_put_in_at_one_point_beside_a_changed_line_stay_open() {
    let base = "begin();\nlet made = make(site);\n\nend();\n";
    let longer = base.replace("make(site);\n", "make(site);\ncommit(made);\n");
    let changed = base.replace("make(site)", "make(site, profile)");
    let open = |one: &str, other: &str| {
        let [there, back] = [(one, other), (other, one)]
            .map(|(one, other)| merged(base, one, other, Rules::ALL).open());
        assert_eq!(there, back, "the sides are equals");
        there > 0
    };
    assert!(!open(&longer, &changed));
    assert!(open(&longer, &changed.replace("profile);\n", "profile);\ncheck(git);\n")));
    // What belongs to the changed line is beside nothing.
    for its in ["profile)\n    .or(none);\n", "profile, {\n    git\n});\n"] {
        assert!(!open(&longer, &changed.replace("profile);\n", its)), "{its}");
    }
    let above = base.replace("let made", "look();\nlet made");
    assert!(!open(&above, &changed));
    assert!(open(&above, &changed.replace("let made", "check(git);\nlet made")));
    assert!(!open(&above, &changed.replace("profile);\n", "profile);\ncheck(git);\n")));
}
