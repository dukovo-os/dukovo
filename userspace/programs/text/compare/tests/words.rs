// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words that changed inside a line, which line became which, and blocks
//! that moved.

#![forbid(unsafe_code)]

use text_compare::{
    Change, ChangedWords, Lines, Moved, Options, changed_words, compare, moved, pairs,
};

/// Both texts with brackets around what changed, or `all`.
fn marked(old: &str, new: &str) -> String {
    let show = |text: &str, ranges: &[std::ops::Range<usize>]| {
        let mut shown = text.to_string();
        for range in ranges.iter().rev() {
            shown.insert(range.end, ']');
            shown.insert(range.start, '[');
        }
        shown
    };
    match changed_words(old, new) {
        ChangedWords::Some { old: from, new: to } => {
            format!("{} -> {}", show(old, &from), show(new, &to))
        }
        ChangedWords::All => "all".into(),
    }
}

#[test]
fn a_word_that_changed_is_marked_whole() {
    assert_eq!(
        marked("let moon = tides(now);", "let moon = tides(then);"),
        "let moon = tides([now]); -> let moon = tides([then]);"
    );
    assert_eq!(marked("the same line", "the same line"), "the same line -> the same line");
    assert_eq!(
        marked("das ist schön so", "das ist schon so"),
        "das ist [schön] so -> das ist [schon] so"
    );
    assert_eq!(marked("it can't be so", "it can be so"), "it [can't] be so -> it [can] be so");
}

#[test]
fn a_sign_stands_for_itself_and_a_number_is_one_word() {
    assert_eq!(
        marked("list.len() + 1", "list.size() + 1"),
        "list.[len]() + 1 -> list.[size]() + 1"
    );
    assert_eq!(
        marked("scale = 3.14 * r", "scale = 3.15 * r"),
        "scale = [3.14] * r -> scale = [3.15] * r"
    );
    assert_eq!(
        marked("if near && far {", "if near || far {"),
        "if near [&&] far { -> if near [||] far {"
    );
}

#[test]
fn spaces_go_with_the_word_that_came_or_went() {
    assert_eq!(
        marked("one two four", "one two three four"),
        "one two four -> one two [three ]four"
    );
    assert_eq!(marked("one two", "one two three"), "one two -> one two[ three]");
    assert_eq!(marked("call(near)", "call(near, far)"), "call(near) -> call(near[, far])");
    assert_eq!(
        marked("one two three four", "one two four"),
        "one two [three ]four -> one two four"
    );
}

#[test]
fn spaces_alone_are_marked_where_they_differ() {
    assert_eq!(marked("one two", "one  two"), "one[ ]two -> one[  ]two");
    assert_eq!(marked("    return", "return"), "[    ]return -> return");
    assert_eq!(marked("return  ", "return"), "return[  ] -> return");
    assert_eq!(marked("a+b", "a + b"), "a+b -> a[ ]+[ ]b");
}

#[test]
fn a_part_of_a_name_is_marked_when_the_rest_is_the_same() {
    assert_eq!(
        marked("x = find_near(a)", "x = find_far(a)"),
        "x = find_[near](a) -> x = find_[far](a)"
    );
    assert_eq!(marked("x = userName;", "x = userPlace;"), "x = user[Name]; -> x = user[Place];");
    assert_eq!(marked("open(find)", "open(find_near)"), "open(find) -> open(find[_near])");
    assert_eq!(
        marked("use HTTPServer;", "use HTTPClient;"),
        "use HTTP[Server]; -> use HTTP[Client];"
    );
    assert_eq!(marked("a harbor row12", "a harbor col12"), "a harbor [row12] -> a harbor [col12]");
}

#[test]
fn a_line_that_is_mostly_new_is_marked_as_a_whole() {
    assert_eq!(marked("return near;", "let harbors = list(all);"), "all");
    assert_eq!(marked("", "something"), "all");
    assert_eq!(marked("", ""), " -> ");
}

#[test]
fn a_line_is_marked_as_a_whole_if_more_than_sixty_percent_of_it_changed() {
    let old = "aaa bbb ccc d";
    assert!(matches!(changed_words(old, "xxx yyy ccc d"), ChangedWords::Some { .. }));
    assert_eq!(changed_words(old, "xxx yyy ccc z"), ChangedWords::All);
}

#[test]
fn a_line_of_thousands_of_signs_is_marked_between_its_first_and_last_difference() {
    let line = |words: [&str; 2]| format!("near {}{} {}far", words[0], "+".repeat(5000), words[1]);
    let marks = changed_words(&line(["a", "b "]), &line(["c", "b "]));
    let word = || std::iter::once(5..6).collect();
    assert_eq!(marks, ChangedWords::Some { old: word(), new: word() });
}

#[test]
fn a_line_of_megabytes_is_marked_between_its_first_and_last_difference() {
    let (left, right) = ("é b ".repeat(1_000_000), "c ü ".repeat(1_000_000));
    let (old, new) = (format!("{left}é{right}"), format!("{left}è{right}"));
    let place = left.len()..left.len() + 2;
    assert_eq!(
        changed_words(&old, &new),
        ChangedWords::Some { old: vec![place.clone()], new: vec![place] }
    );
}

#[test]
fn each_line_of_a_change_finds_the_one_it_became() {
    let old = "let near = find(a);\nlet far = reach(b);\n";
    let new = "// The harbors.\nlet near = find(a, 20);\nlog(near);\nlet far = reach(c);\n";
    let change = Change { old: 0..2, new: 0..4 };
    let (old, new) = (Lines::new(old.as_bytes()), Lines::new(new.as_bytes()));
    assert_eq!(pairs(&change, &old, &new), [(0, 1), (1, 3)]);
}

#[test]
fn lines_that_are_alike_in_signs_alone_are_no_pair() {
    let (old, new) = (Lines::new(b"near(a);\n"), Lines::new(b"harbor(b);\n"));
    assert_eq!(pairs(&Change { old: 0..1, new: 0..1 }, &old, &new), []);
}

#[test]
fn a_change_of_thousands_of_lines_still_pairs_them() {
    let text = |end: &str| {
        let lines: Vec<String> =
            (0..5000).map(|n| format!("let harbor_{n} = place({n})")).collect();
        lines.join(end)
    };
    let (old, new) = (text(";\n"), text(",\n"));
    let (old, new) = (Lines::new(old.as_bytes()), Lines::new(new.as_bytes()));
    let found = pairs(&Change { old: 0..5000, new: 0..5000 }, &old, &new);
    assert!(found.len() > 4000, "{}", found.len());
    assert!(found.is_sorted_by(|a, b| a.0 < b.0 && a.1 < b.1));
}

const TIDES: &str = "fn tides() {\n    let moon = phase();\n    moon.pull()\n}\n";
const SHIPS: &str = "fn ships() {\n    harbor().count()\n}\n";
const HEAD: &str = "// The harbor.\nuse moon;\n\n";

fn moved_between(old: &str, new: &str) -> Vec<Moved> {
    let changes = compare(old.as_bytes(), new.as_bytes(), &Options::default());
    moved(&changes, &Lines::new(old.as_bytes()), &Lines::new(new.as_bytes()))
}

#[test]
fn a_function_at_another_place_has_moved() {
    let old = format!("{HEAD}{SHIPS}{TIDES}");
    let new = format!("{HEAD}{TIDES}{SHIPS}");
    let found = moved_between(&old, &new);
    assert_eq!(found, [Moved { old: 3..6, new: 7..10, reindented: false }]);
}

#[test]
fn a_block_that_moved_into_another_one_has_another_indent() {
    let old = "a = 1\nmoon = phase(a)\ntide = moon.pull()\nlog(tide, moon)\nb = 2\nc = 3\nif b:\n    pass\n";
    let new = "a = 1\nb = 2\nc = 3\nif b:\n    moon = phase(a)\n    tide = moon.pull()\n    log(tide, moon)\n    pass\n";
    assert_eq!(moved_between(old, new), [Moved { old: 1..4, new: 4..7, reindented: true }]);
}

#[test]
fn lines_set_further_in_where_they_stand_have_not_moved() {
    let old = "a = 1\nmoon = phase(a)\ntide = moon.pull()\nlog(tide, moon)\nb = 2\n";
    let new = "a = 1\nif a:\n  moon = phase(a)\n  tide = moon.pull()\n  log(tide, moon)\nb = 2\n";
    assert_eq!(moved_between(old, new), []);
}

#[test]
fn a_few_signs_at_another_place_have_not_moved() {
    let old = "}\n}\n}\nfirst line\nsecond line\nthird line\n";
    let new = "first line\nsecond line\nthird line\n}\n}\n}\n";
    assert_eq!(moved_between(old, new), []);
}
