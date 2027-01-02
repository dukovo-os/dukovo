// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules that need a grammar, and the proof that a result still reads.
//! The grammars here know as much as the examples need.

#![forbid(unsafe_code)]

use std::ops::Range;

use text_compare::{Answer, Kind, List, Merge, Rule, Rules, Side, State, Structure, Structures};

/// Lines that start with `use`, each an item of a list without an order.
fn use_lines(text: &str) -> Structure {
    lines_as_list(text, |line| line.starts_with("use "), "", false)
}

/// The lines between two braces, each an item that a comma separates.
fn table(text: &str) -> Structure {
    lines_as_list(text, |line| line.trim_start().starts_with('"'), ",", false)
}

/// The steps of a list whose order matters.
fn steps(text: &str) -> Structure {
    lines_as_list(text, |line| line.starts_with("- "), "", true)
}

fn lines_as_list(
    text: &str,
    is_item: fn(&str) -> bool,
    separator: &str,
    ordered: bool,
) -> Structure {
    let mut items: Vec<Range<usize>> = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if is_item(line) {
            let start = at + line.len() - line.trim_start().len();
            let item = line.trim();
            let item = item.strip_suffix(',').filter(|_| separator == ",").unwrap_or(item);
            items.push(start..start + item.len());
        }
        at += line.len();
    }
    let range =
        items.first().map_or(0, |first| first.start)..items.last().map_or(0, |last| last.end);
    let list = List { range, items, ordered, separator: separator.into(), ..List::default() };
    Structure { lists: vec![list], errors: errors_in(text.as_bytes()) }
}

/// Brackets that do not close, and a comma before a closing one.
fn errors_in(text: &[u8]) -> usize {
    let text = String::from_utf8_lossy(text);
    let count = |sign: char| text.matches(sign).count();
    let squeezed: String = text.split_whitespace().collect();
    count('{').abs_diff(count('}'))
        + count('(').abs_diff(count(')'))
        + squeezed.matches(",}").count()
}

fn merged(read: fn(&str) -> Structure, base: &str, one: &str, other: &str) -> Merge {
    let mut merge = Merge::new(base.as_bytes(), one.as_bytes(), other.as_bytes(), &Rules::ALL);
    let structures = Structures { base: read(base), one: read(one), other: read(other) };
    merge.use_structure(&structures, &Rules::ALL, errors_in);
    merge
}

fn text(merge: &Merge) -> String {
    String::from_utf8(merge.result().expect("no place is open")).expect("a text")
}

const BY_LIST: State = State::Filled { by: Rule::List, look_over: true };
const BY_MOVED: State = State::Filled { by: Rule::Moved, look_over: true };

#[test]
fn use_lines_that_both_added_are_both_taken() {
    let base = "use b::ship;\nuse a::near;\n\nfn main() {}\n";
    let one = base.replace("near;\n", "near;\nuse c::tide;\n");
    let other = base.replace("near;\n", "near;\nuse a::far;\n");
    let merge = merged(use_lines, base, &one, &other);
    assert_eq!(merge.state(0), &BY_LIST);
    assert_eq!(
        text(&merge),
        "use b::ship;\nuse a::near;\nuse c::tide;\nuse a::far;\n\nfn main() {}\n"
    );
}

#[test]
fn a_list_in_order_stays_in_order() {
    let base = "use a;\nuse c;\nuse h;\n\nfn main() {}\n";
    let one = base.replace("use h;", "use g;\nuse h;");
    let other = base.replace("use h;", "use d;\nuse h;");
    let merge = merged(use_lines, base, &one, &other);
    assert_eq!(text(&merge), "use a;\nuse c;\nuse d;\nuse g;\nuse h;\n\nfn main() {}\n");
}

#[test]
fn the_items_around_a_place_say_whether_its_list_is_in_order() {
    // Further down it is not, and a blank line begins a group of its own.
    let base = "use c;\nuse h;\n\nuse a;\nuse b;\nuse a2;\n\nfn main() {}\n";
    for (one, other, now) in [
        (
            ("use h;", "use g;\nuse h;"),
            ("use h;", "use d;\nuse h;"),
            "use c;\nuse d;\nuse g;\nuse h;",
        ),
        (
            ("use h;", "use h;\nuse t;"),
            ("use h;", "use h;\nuse k;"),
            "use h;\nuse k;\nuse t;\n\nuse a;",
        ),
        (("use c;", "use b2;\nuse c;"), ("use c;", "use a0;\nuse c;"), "use a0;\nuse b2;\nuse c;"),
        (("use a2;", "use a2;\nuse y;"), ("use a2;", "use a2;\nuse x;"), "use a2;\nuse x;\nuse y;"),
        // One side did not care.
        (("use h;", "use z;\nuse h;"), ("use h;", "use d;\nuse h;"), "use z;\nuse d;\nuse h;"),
    ] {
        let side = |(from, to): (&str, &str)| base.replacen(from, to, 1);
        let merge = merged(use_lines, base, &side(one), &side(other));
        assert!(text(&merge).contains(now), "{now:?} is not in:\n{}", text(&merge));
    }
}

#[test]
fn a_side_that_added_at_the_top_alone_changes_no_order() {
    let base = "use b;\nuse a;\n";
    let (one, other) = ("use z;\nuse y;\nuse b;\nuse c;\nuse a;\n", "use b;\nuse m;\nuse a;\n");
    let merge = merged(use_lines, base, one, other);
    assert!(text(&merge).starts_with("use z;\nuse y;\nuse b;\n"), "{}", text(&merge));
}

#[test]
fn a_list_that_one_side_left_out_of_order_is_not_put_in_order() {
    let (one, other) = ("use a;\nuse c;\nuse m;\n", "use a;\nuse c;\nuse b;\n");
    let merge = merged(use_lines, "use a;\nuse c;\n", one, other);
    assert_eq!(text(&merge), "use a;\nuse c;\nuse m;\nuse b;\n");
}

#[test]
fn an_item_that_both_added_is_there_once() {
    let base = "use b;\nuse a;\n";
    let (one, other) = ("use b;\nuse a;\nuse x;\nuse y;\n", "use b;\nuse a;\nuse z;\nuse x;\n");
    assert_eq!(
        text(&merged(use_lines, base, one, other)),
        "use b;\nuse a;\nuse x;\nuse y;\nuse z;\n"
    );
}

#[test]
fn keys_of_a_table_keep_their_separators_right() {
    let base = "{\n  \"b\": 1,\n  \"a\": 2\n}\n";
    let one = "{\n  \"b\": 1,\n  \"a\": 2,\n  \"moon\": 3\n}\n";
    let other = "{\n  \"b\": 1,\n  \"a\": 2,\n  \"tide\": 4\n}\n";
    let merge = merged(table, base, one, other);
    // Both put the same comma behind the last item from before.
    assert_eq!(merge.state(0), &State::Filled { by: Rule::SameChange, look_over: false });
    assert_eq!(merge.state(1), &BY_LIST);
    assert_eq!(text(&merge), "{\n  \"b\": 1,\n  \"a\": 2,\n  \"moon\": 3,\n  \"tide\": 4\n}\n");
}

#[test]
fn a_last_item_has_a_separator_only_if_both_gave_it_one() {
    let base = "{\n  \"a\": 2,\n}\n";
    let one = "{\n  \"a\": 2,\n  \"moon\": 3,\n}\n";
    let other = "{\n  \"a\": 2,\n  \"tide\": 4\n}\n";
    let expected = "{\n  \"a\": 2,\n  \"moon\": 3,\n  \"tide\": 4\n}\n";
    assert_eq!(text(&merged(table, base, one, other)), expected);
}

#[test]
fn a_list_that_goes_on_below_the_place_on_one_side_alone_stays_open() {
    let base = "{\n  \"a\": 2,\nrest\nmore\n}\n";
    let one = base.replace("rest", "  \"moon\": 3\nrest");
    let other =
        base.replace("rest", "  \"tide\": 4,\nrest").replace("more\n", "more\n  \"b\": 1\n");
    let merge = merged(table, base, &one, &other);
    assert_eq!(merge.open(), 1, "nobody can tell whether a separator follows");
}

#[test]
fn a_key_with_another_value_stays_open() {
    let base = "{\n  \"b\": 1,\n  \"a\": 2\n}\n";
    let one = "{\n  \"b\": 1,\n  \"a\": 2,\n  \"moon\": 3\n}\n";
    let other = "{\n  \"b\": 1,\n  \"a\": 2,\n  \"moon\": 4\n}\n";
    assert_eq!(merged(table, base, one, other).open(), 1);

    let base = "use b;\nuse a;\n";
    let (one, other) = ("use b;\nuse a;\nuse c::{x};\n", "use b;\nuse a;\nuse c::{x, y};\n");
    assert_eq!(merged(use_lines, base, one, other).open(), 1);
}

#[test]
fn a_key_that_goes_on_where_the_other_side_s_ends_stays_open() {
    let base = "use b;\nuse a;\n";
    let group = "use b;\nuse a;\nuse c::{x, y};\n";
    assert_eq!(merged(use_lines, base, "use b;\nuse a;\nuse c::x;\n", group).open(), 1);
    assert_eq!(merged(use_lines, base, group, "use b;\nuse a;\nuse c::x;\n").open(), 1);
    let longer = "use b;\nuse a;\nuse cd::z;\n";
    assert_eq!(merged(use_lines, base, group, longer).open(), 0, "another module");
}

#[test]
fn a_name_that_both_import_from_two_places_stays_open() {
    let base = "use b;\nuse a;\n";
    let open = |one: &str, other: &str| {
        let [one, other] = [one, other].map(|line| format!("{base}{line}\n"));
        merged(use_lines, base, &one, &other).open() == 1
    };
    assert!(open("use c::x;", "use d::x;"));
    assert!(open("use c::{y, x};", "use d::x"));
    assert!(open("use c::{y as x};", "use d::{ x, z };"));
    assert!(!open("use c::x;", "use d::x as y;"));
    assert!(!open("use c::x;", "use d::x::y;"));
    assert!(!open("use c = x;", "use d = x;"), "a value is no name");
}

#[test]
fn a_key_that_the_other_side_has_further_up_stays_open() {
    let base = "{\n  \"b\": 1,\n  \"c\": 1,\n  \"d\": 1,\n  \"a\": 2\n}\n";
    let one = base.replace("\"a\": 2", "\"a\": 2,\n  \"moon\": 3");
    let other = base
        .replace("\"b\": 1", "\"moon\": 9,\n  \"b\": 1")
        .replace("\"a\": 2", "\"a\": 2,\n  \"tide\": 3");
    assert_eq!(merged(table, base, &one, &other).open(), 1);
}

#[test]
fn a_list_whose_order_matters_stays_open() {
    let (one, other) = ("- cast off\n- hoist\n", "- cast off\n- steer\n");
    assert_eq!(merged(steps, "- cast off\n", one, other).open(), 1);
}

#[test]
fn a_comment_between_items_stays_open() {
    let base = "use b;\nuse a;\n";
    let one = "use b;\nuse a;\n// For the moon.\nuse m;\n";
    let other = "use b;\nuse a;\nuse t;\n";
    assert_eq!(merged(use_lines, base, one, other).open(), 1);
}

#[test]
fn a_list_that_one_side_put_in_another_order_stays_open() {
    let (one, other) = ("use a;\nuse b;\nuse m;\n", "use b;\nuse x;\nuse a;\nuse t;\n");
    let merge = merged(use_lines, "use b;\nuse a;\n", one, other);
    assert_eq!(merge.open(), merge.places());
}

#[test]
fn items_that_one_side_set_further_in_stay_open() {
    let base = "{\n\"b\": 1,\n\"a\": 2\n}\n";
    let one = "{\n  \"b\": 1,\n  \"a\": 2,\n  \"moon\": 3\n}\n";
    let other = "{\n\"b\": 1,\n\"a\": 2,\n\"tide\": 4\n}\n";
    let merge = merged(table, base, one, other);
    assert_eq!(merge.open(), 1, "the items from before would lose their indent");
}

#[test]
fn a_rule_that_is_off_does_nothing() {
    let (base, one, other) = ("use b;\n", "use b;\nuse m;\n", "use b;\nuse t;\n");
    let mut merge = Merge::new(base.as_bytes(), one.as_bytes(), other.as_bytes(), &Rules::ALL);
    let structures =
        Structures { base: use_lines(base), one: use_lines(one), other: use_lines(other) };
    merge.use_structure(&structures, &Rules { lists: false, ..Rules::ALL }, errors_in);
    assert_eq!(merge.open(), 1);
}

const NEAR: &str =
    "fn near(a: Place) {\n    let all = list(a);\n    sort(all);\n    first(all)\n}\n";
const REST: &str = "\nfn main() {\n    run();\n}\n\nfn ship() {\n    sail();\n}\n";

#[test]
fn a_change_follows_lines_that_moved() {
    let base = format!("{NEAR}{REST}");
    let one = format!("{}\n{NEAR}", &REST[1..]);
    let other = format!("{}{REST}", NEAR.replace("sort(all)", "sort(all, a)"));
    let merge = merged(use_lines, &base, &one, &other);
    assert_eq!(merge.state(0), &BY_MOVED);
    assert_eq!(text(&merge), one.replace("sort(all)", "sort(all, a)"));
    let region = merge.moved_to(0).expect("the change went somewhere");
    assert_eq!(merge.regions()[region].kind, Kind::One);

    let swapped = merged(use_lines, &base, &other, &one);
    assert_eq!(text(&swapped), text(&merge));

    let mut answered = merge.clone();
    answered.answer(0, Answer::Other);
    assert_eq!(answered.moved_to(0), None);
    assert!(text(&answered).ends_with(NEAR), "the moved lines are as they were moved");
}

#[test]
fn a_line_added_at_the_end_of_lines_follows_them() {
    let steps = "near one;\nnear two;\nnear three;\nnear four;\n";
    let base = format!("{steps}{REST}");
    let one = format!("{}\n{steps}", &REST[1..]);
    let other = format!("{steps}near five;\n{REST}");
    let merge = merged(use_lines, &base, &one, &other);
    assert_eq!(merge.state(0), &BY_MOVED);
    assert_eq!(text(&merge), format!("{one}near five;\n"));
}

#[test]
fn a_change_follows_lines_into_another_indent() {
    let inner = format!("    {}\n", NEAR.trim_end().replace('\n', "\n    "));
    let base = format!("{NEAR}{REST}");
    let one = format!("{}\nimpl List {{\n{inner}}}\n", &REST[1..]);
    let other = format!("{}{REST}", NEAR.replace("sort(all)", "sort(all, a)"));
    let merge = merged(use_lines, &base, &one, &other);
    assert_eq!(merge.state(0), &BY_MOVED);
    assert_eq!(text(&merge), one.replace("sort(all)", "sort(all, a)"));
}

#[test]
fn lines_that_are_simply_gone_stay_open() {
    let base = format!("{NEAR}{REST}");
    let other = format!("{}{REST}", NEAR.replace("sort(all)", "sort(all, a)"));
    assert_eq!(merged(use_lines, &base, REST, &other).open(), 1);
}

#[test]
fn a_result_with_one_more_error_opens_the_place_that_brought_it() {
    // Joined, the two lines of the first place open a bracket twice, and each
    // side opens it once. The second place reads well.
    let base = "begin\nend\n\n\n\n\na 1\nb 1\n";
    let one = "begin {\nend\n}\n\n\n\na 2\nb 1\n";
    let other = "begin\nend {\n}\n\n\n\na 1\nb 2\n";
    let merge = merged(use_lines, base, one, other);
    let open: Vec<usize> =
        (0..merge.places()).filter(|place| *merge.state(*place) == State::Open).collect();
    assert_eq!(open, [0]);
    assert!(matches!(merge.state(1), State::Filled { by: Rule::Neighbors, .. }));
    assert!(merge.text(Side::One).starts_with(b"begin {"));
}

#[test]
fn a_result_has_no_more_errors_than_the_better_side() {
    // The one side has two mistakes in the first place and the other none.
    // Joined, one is left.
    let base = "begin (\nend\n\n\n\n\na 1\nb 1\n";
    let one = "begin ((\nend\n\n\n\n\na 2\nb 1\n";
    let other = "begin (\nend )\n\n\n\n\na 1\nb 2\n";
    let merge = merged(use_lines, base, one, other);
    assert_eq!(merge.state(0), &State::Open);
    assert!(matches!(merge.state(1), State::Filled { by: Rule::Neighbors, .. }));
}

#[test]
fn what_nobody_could_read_keeps_what_needs_no_grammar() {
    let base = "use a;\n\n\n\n\na 1\nb 1\n";
    let one = "use a;\nuse b;\n\n\n\n\na 2\nb 1\n";
    let other = "use a;\nuse c;\n\n\n\n\na 1\nb 2\n";
    let merge = Merge::new(base.as_bytes(), one.as_bytes(), other.as_bytes(), &Rules::ALL);
    let structures =
        Structures { base: use_lines(base), one: use_lines(one), other: use_lines(other) };
    let proof = merge.into_proof(&structures, &Rules::ALL);
    let by = |errors: &[Option<usize>]| {
        let mut proof = proof.clone();
        for errors in errors {
            assert!(proof.text().is_some());
            proof.tell(*errors);
        }
        assert!(proof.text().is_none());
        let merge = proof.finish();
        [0, 1].map(|place| match merge.state(place) {
            State::Filled { by, .. } => Some(*by),
            _ => None,
        })
    };
    assert_eq!(by(&[Some(0), Some(0)]), [Some(Rule::List), Some(Rule::Neighbors)]);
    assert_eq!(by(&[None]), [None, Some(Rule::Neighbors)]);
    assert_eq!(by(&[Some(0), None]), [None, Some(Rule::Neighbors)]);
    // One of the two brought an error, and nobody knows which.
    assert_eq!(by(&[Some(0), Some(1), None]), [None, None]);
}

#[test]
fn a_key_that_the_grammar_names_is_found_below_a_comment() {
    let keyed = |text: &str| {
        let line = text.find("near").unwrap();
        let end = line + text[line..].find('\n').unwrap();
        let start = text.find('#').unwrap_or(line);
        let list = List {
            range: start..end,
            items: std::iter::once(start..end).collect(),
            keys: std::iter::once(line..line + 4).collect(),
            ..List::default()
        };
        Structure { lists: vec![list], errors: 0 }
    };
    let (base, one, other) = ("[a]\n", "[a]\n# Why\nnear = 1\n", "[a]\nnear = 2\n");
    let mut merge = Merge::new(base.as_bytes(), one.as_bytes(), other.as_bytes(), &Rules::ALL);
    let base = Structure::default();
    let structures = Structures { base, one: keyed(one), other: keyed(other) };
    merge.use_structure(&structures, &Rules::ALL, |_| 0);
    assert_eq!(merge.open(), 1);
}
