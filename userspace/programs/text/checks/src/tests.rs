// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules of the checks as a whole.

use std::cell::Cell;

use super::*;

/// The findings of `text` as (what, the words it marks).
fn found(kind: Kind, text: &str) -> Vec<(What, &str)> {
    let findings = check(text, kind, None, &|| false);
    findings.listed.into_iter().map(|f| (f.what, &text[f.range])).collect()
}

/// `text` with the fixes of all its findings made.
fn mended(kind: Kind, text: &str) -> String {
    let findings = check(text, kind, None, &|| false);
    let mut edits: Vec<_> =
        findings.listed.into_iter().filter_map(|f| f.fix).flat_map(|fix| fix.edits).collect();
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut out = text.to_string();
    for (range, with) in edits.into_iter().rev() {
        out.replace_range(range, &with);
    }
    out
}

#[test]
fn a_right_file_has_no_findings() {
    let text = "{\"a\": [1, -2.5e+3, true, false, null, \"\\u00e9\\n\", {}, []]}\n";
    assert_eq!(found(Kind::Json, text), []);
    assert_eq!(found(Kind::JsonLines, "{\"a\": 1}\n[2]\n"), []);
    assert_eq!(found(Kind::JsonComments, "// a\n{\"a\": [1,], /* b */}\n"), []);
}

#[test]
fn several_mistakes_are_found_and_one_for_each_cause() {
    let text = "{\n  \"a\": 1\n  \"b\" 2,\n  c: tru,\n  \"d\": [1, 2,,],\n}\n";
    let whats: Vec<&str> = found(Kind::Json, text).iter().map(|(what, _)| what.id()).collect();
    let expected = [
        "comma-missing",
        "colon-missing",
        "key-not-quoted",
        "not-a-value",
        "comma-extra",
        "comma-trailing",
    ];
    assert_eq!(whats, expected);
}

#[test]
fn a_string_left_open_is_the_only_complaint_of_it() {
    for text in ["{\"a\": \"x}\n", "{\"a\": \"x,\n \"b\": 1}", "[\"x]", "/* [1]"] {
        assert_eq!(found(Kind::Json, text).len(), 1, "{text:?}");
    }
}

#[test]
fn the_fixes_mend_what_they_are_offered_for() {
    let text = "// top\n{'a': True \"b\" [1,], c: \"x\ty\", /* z */}";
    let text = mended(Kind::Json, text);
    let right = mended(Kind::Json, &text);
    assert_eq!(found(Kind::Json, &right), [], "{right:?}");
}

#[test]
fn a_bracket_left_open_is_marked_where_it_opens_too() {
    let findings = check("[{\"a\": 1\n]\n", Kind::Json, None, &|| false);
    let [finding] = &findings.listed[..] else { panic!("{findings:?}") };
    assert_eq!(finding.what, What::NotClosed { closer: '}', line: 1 });
    assert_eq!(finding.also, Some(1..2));
    let findings = check("{\"a\": [1, 2", Kind::Json, None, &|| false);
    let [finding] = &findings.listed[..] else { panic!("{findings:?}") };
    assert_eq!(finding.what, What::NotClosed { closer: ']', line: 1 });
    assert_eq!(finding.range, 10..11);
}

#[test]
fn the_same_key_twice_is_advice() {
    let findings = check("{\"a\": 1, \"a\": {\"a\": 2}}", Kind::Json, None, &|| false);
    let [finding] = &findings.listed[..] else { panic!("{findings:?}") };
    assert_eq!(finding.severity, Severity::Advice);
    assert_eq!(finding.what, What::KeyTwice { name: "a".into(), line: 1 });
    assert_eq!(finding.also, Some(1..4));
}

#[test]
fn each_line_of_json_lines_is_read_by_itself() {
    let found = found(Kind::JsonLines, "{\"a\": 1\n[2]\n\n3 4\n");
    let ids: Vec<&str> = found.iter().map(|(what, _)| what.id()).collect();
    assert_eq!(ids, ["not-closed", "empty-line", "extra-after-value"]);
}

#[test]
fn a_million_brackets_do_not_overflow_the_stack() {
    let text = "[".repeat(1_000_000);
    let ids: Vec<What> = found(Kind::Json, &text).into_iter().map(|(what, _)| what).collect();
    assert_eq!(ids, [What::NotClosed { closer: ']', line: 1 }]);
}

#[test]
fn no_more_than_the_first_hundred_are_listed() {
    let text = format!("[{}]", "x,".repeat(5000));
    let findings = check(&text, Kind::Json, None, &|| false);
    assert_eq!(findings.listed.len(), LISTED_MAX);
    // 5000 words that are no value and one comma too many.
    assert_eq!(findings.more, 5001 - LISTED_MAX);
    assert_eq!(findings.listed[0].range, 1..2);
    assert!(findings.listed.is_sorted_by_key(|finding| finding.range.start));
}

#[test]
fn a_check_told_to_stop_reads_no_further() {
    let asked = Cell::new(0);
    let text = "[x]".repeat(100_000);
    let findings = check(&text, Kind::Json, None, &|| {
        asked.set(asked.get() + 1);
        true
    });
    assert!(findings.stopped);
    assert!(findings.listed.is_empty());
    assert_eq!(asked.get(), 1);
}

#[test]
fn the_app_is_asked_at_least_every_64_kilobytes() {
    let asked = Cell::new(0);
    let text = format!("[{}1]", "1,".repeat(1 << 19));
    check(&text, Kind::Json, None, &|| {
        asked.set(asked.get() + 1);
        false
    });
    assert!(asked.get() >= text.len() / (64 * 1024), "{}", asked.get());
}

#[test]
fn a_finding_marks_whole_characters_and_never_nothing_at_the_end() {
    for text in ["", "é", "{\"é", "[1,", "{", "\u{a0}"] {
        for finding in check(text, Kind::Json, None, &|| false).listed {
            let range = finding.range;
            assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
            assert_eq!(range.is_empty(), text.is_empty(), "{text:?} {range:?}");
        }
    }
}

fn ids(kind: Kind, text: &str) -> Vec<&'static str> {
    found(kind, text).iter().map(|(what, _)| what.id()).collect()
}

#[test]
fn a_toml_key_or_table_defined_twice_is_a_mistake() {
    assert_eq!(ids(Kind::Toml, "a = 1\nb.c = 2\n[t]\na = 1\n[[l]]\n[[l]]\n[t.u]\n"), [""; 0]);
    assert_eq!(ids(Kind::Toml, "a = 1\na = 2\n"), ["key-twice"]);
    assert_eq!(ids(Kind::Toml, "[t]\n[t]\n"), ["table-twice"]);
    assert_eq!(ids(Kind::Toml, "t = {}\n[t]\n"), ["table-twice"]);
    assert_eq!(ids(Kind::Toml, "t = {}\nt.a = 1\n"), ["table-twice"]);
    assert_eq!(ids(Kind::Toml, "[a.b]\n[a]\nb.c = 1\n"), ["table-twice"]);
    assert_eq!(ids(Kind::Toml, "a = [1]\n[[a]]\n"), ["table-twice"]);
}

#[test]
fn common_toml_mistakes_are_said_once_and_can_be_mended() {
    for (text, id) in [
        ("port 80\n", "equals-missing"),
        ("name = web\n", "not-quoted"),
        ("name = \"web\n", "string-not-closed"),
        ("[service\nx = 1\n", "not-closed"),
        ("a = [1, 2\n", "not-closed"),
        ("a = [1 2]\n", "comma-missing"),
    ] {
        assert_eq!(ids(Kind::Toml, text), [id], "{text:?}");
        let right = mended(Kind::Toml, text);
        assert_eq!(ids(Kind::Toml, &right), [""; 0], "{text:?} {right:?}");
    }
    assert_eq!(ids(Kind::Toml, "a =\n"), ["value-missing"]);
    assert_eq!(ids(Kind::Toml, "d = 2026-02-30\n"), ["bad-date"]);
    assert_eq!(ids(Kind::Toml, "n = 9223372036854775808\n"), ["number-too-large"]);
    assert_eq!(ids(Kind::Toml, "a =\u{a0}1\n"), ["odd-space"]);
}

#[test]
fn common_yaml_mistakes_are_said() {
    for (text, id) in [
        ("a:\n\tb: 1\n", "tab-indent"),
        ("a: 1\na: 2\n", "key-twice"),
        ("a: b: c\n", "colon-in-value"),
        ("a: \"x\n", "string-not-closed"),
        ("a: [1, 2\n", "flow-broken"),
        ("a: *b\n", "unknown-alias"),
        ("a:\n  b: 1\n c: 2\n", "bad-indent"),
    ] {
        assert_eq!(ids(Kind::Yaml, text), [id], "{text:?}");
    }
}

#[test]
fn a_word_that_older_programs_read_otherwise_is_advice_where_it_is_a_value() {
    let text = "on: push\ncountry: no\nmode: 012\nlist: [yes]\nq: \"no\"\nt: !!str off\n";
    let found = found(Kind::Yaml, text);
    let words: Vec<&str> = found.iter().map(|(_, words)| *words).collect();
    assert_eq!(words, ["no", "012", "yes"]);
    let right = mended(Kind::Yaml, text);
    assert_eq!(ids(Kind::Yaml, &right), [""; 0], "{right:?}");
}

#[test]
fn aliases_are_counted_and_never_written_out() {
    let mut text = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
    for level in 1..60 {
        let items = format!("*a{}, ", level - 1).repeat(10);
        text.push_str(&format!("a{level}: &a{level} [{items}]\n"));
    }
    text.push_str("self: &s [*s]\n");
    assert_eq!(ids(Kind::Yaml, &text), [""; 0]);
}

#[test]
fn places_in_yaml_are_in_bytes() {
    let found = found(Kind::Yaml, "\u{feff}é: ü\nö: 1\né: 2\n");
    assert_eq!(found, [(What::KeyTwice { name: "é".into(), line: 1 }, "é")]);
}

#[test]
fn ini_says_a_section_left_open_and_a_key_twice_in_one_section() {
    let text = "# c\u{a0}\n[a]\nk = 1\nk: 2\n[b]\nk = \"x\u{a0}y\"\nloose line\n";
    assert_eq!(ids(Kind::Ini, text), ["key-twice"]);
    assert_eq!(ids(Kind::Ini, "[a\nk=1\n"), ["not-closed"]);
    assert_eq!(mended(Kind::Ini, "  [a\r\n"), "  [a]\r\n");
}

#[test]
fn a_mistake_is_listed_however_much_advice_comes_before_it() {
    let text = format!("{{{}\"z\": 1 2}}", "\"a\": 1, ".repeat(5 * LISTED_MAX));
    let findings = check(&text, Kind::Json, None, &|| false);
    assert_eq!(findings.listed.len(), LISTED_MAX);
    let last = findings.listed.last().expect("the mistake");
    assert_eq!(last.severity, Severity::Mistake);
    assert_eq!(findings.more, 5 * LISTED_MAX - 1 + 1 - LISTED_MAX);
    // A file with a mistake is not tidied, however far down it is.
    assert!(matches!(tidy(&text, Kind::Json, Indent::Tab), Err(NotTidied::Mistake(_))));
}

#[test]
fn a_fix_that_would_take_too_many_changes_is_not_offered() {
    let many = finding::EDITS_MAX + 1;
    for (kind, text) in [
        (Kind::Text, "\r\n\n".repeat(many)),
        (Kind::Text, "\n".to_string() + &"\r\n\n\n".repeat(many)),
        (Kind::Json, format!("{}1", "/**/".repeat(many))),
        (Kind::Toml, "\r".repeat(many)),
    ] {
        let findings = check(&text, kind, None, &|| false);
        let [finding] = &findings.listed[..] else { panic!("{:?}", findings.listed.len()) };
        assert_eq!(finding.fix, None, "{:?}", finding.what);
    }
}

#[test]
fn a_file_too_large_to_be_kept_in_memory_says_so() {
    let text = "a: 1\n".repeat(PARSED_MAX / 5 + 1);
    assert_eq!(ids(Kind::Yaml, &text), ["too-large"]);
    assert_eq!(ids(Kind::Toml, &"#\n".repeat(PARSED_MAX / 2 + 1)), ["too-large"]);
}

#[test]
fn taking_a_comment_out_does_not_make_one_number_of_two() {
    assert_eq!(mended(Kind::Json, "[1, 2/**/, 3]"), "[1, 2, 3]");
    let findings = check("[1/**/2]", Kind::Json, None, &|| false);
    let fix = findings.listed.iter().find(|f| f.what == What::CommentInJson);
    let edits = &fix.and_then(|f| f.fix.as_ref()).expect("a fix").edits;
    assert_eq!(edits[..], [(2..6, " ".to_string())]);
}

#[test]
fn half_a_surrogate_pair_is_a_character_of_its_own() {
    assert_eq!(ids(Kind::Json, "{\"\\ud800\": 1, \"\\ud801\": 2}"), [""; 0]);
    assert_eq!(ids(Kind::Json, "{\"\\ud83d\\ude00\": 1, \"\u{1f600}\": 2}"), ["key-twice"]);
}

#[test]
fn a_character_that_fits_nowhere_is_the_only_complaint_of_it() {
    for text in ["{\"a\": 1; \"b\": 2}", "{\"a\" = 1}", "{\"a\" @ 1}", "[1 @ 2]", "[1;]"] {
        assert_eq!(ids(Kind::Json, text), ["unexpected"], "{text}");
    }
    assert_eq!(mended(Kind::Json, "{\"a\" = 1; \"b\" = 2}"), "{\"a\" : 1, \"b\" : 2}");
    assert_eq!(ids(Kind::Json, "[1,\u{a0}\u{a0}2]"), ["odd-space"]);
    assert_eq!(mended(Kind::Json, "[1,\u{a0}\u{a0}2]"), "[1, 2]");
}

#[test]
fn a_word_from_another_format_gets_no_fix_that_is_a_guess() {
    // Norway or false: only the person knows.
    let findings = check("{\"country\": no}", Kind::Json, None, &|| false);
    assert_eq!(findings.listed[0].fix, None);
    for text in ["a = null\n", "a = \"x # why\n", "a = [\"x, 1]\n", "a = 1 b = 2\n"] {
        let findings = check(text, Kind::Toml, None, &|| false);
        let [finding] = &findings.listed[..] else { panic!("{text:?} {findings:?}") };
        assert_eq!(finding.fix, None, "{text:?}");
    }
    assert_eq!(mended(Kind::Toml, "a = \"\"\"x\n"), "a = \"\"\"x\n\"\"\"");
    assert_eq!(mended(Kind::Toml, "a = True\n"), "a = true\n");
}

#[test]
fn a_file_with_carriage_returns_alone_says_so_once() {
    assert_eq!(ids(Kind::Toml, "a = 1\rb = 2\r"), ["return-alone"]);
    assert_eq!(mended(Kind::Toml, "a = 1\rb = 2\r"), "a = 1\nb = 2\n");
    for (kind, text) in [
        (Kind::Json, "{\r\"a\": 1\r}\r"),
        (Kind::JsonComments, "// x\r[1]\r"),
        (Kind::Yaml, "a: 1\rb:\r  - 2\r"),
        (Kind::Ini, "[a]\rk = 1\r"),
    ] {
        assert_eq!(ids(kind, text), [""; 0], "{kind:?}");
    }
}

#[test]
fn a_tab_in_yaml_is_blamed_only_where_it_is_the_cause() {
    assert_eq!(ids(Kind::Yaml, "a: |\n  x\n  \ty\nb: c: d\n"), ["colon-in-value"]);
    let text = "a:\n  b: 1\n\tc: 2\n";
    assert_eq!(found(Kind::Yaml, text), [(What::TabIndent, "\t")]);
    assert_eq!(mended(Kind::Yaml, text), "a:\n  b: 1\n  c: 2\n");
}

#[test]
fn a_fix_in_yaml_leaves_the_anchor_and_the_tag() {
    assert_eq!(mended(Kind::Yaml, "a: &x no\nb: *x\n"), "a: &x \"no\"\nb: *x\n");
}
