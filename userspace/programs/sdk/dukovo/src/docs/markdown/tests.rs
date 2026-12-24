// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each part of a page's Markdown is read as, and that no text is lost
//! on the way, over every page of a real build where one is there.

use super::inline::Style;
use super::*;

fn plain(text: &str) -> Vec<Span> {
    spans(text)
}

fn paragraph(text: &str) -> Block {
    Block::Paragraph(plain(text))
}

fn code(title: Option<&str>, lines: &[&str]) -> Block {
    Block::Code {
        title: title.map(str::to_string),
        lines: lines.iter().map(ToString::to_string).collect(),
    }
}

#[test]
fn headings_paragraphs_and_rules_are_told_apart() {
    assert_eq!(
        read("# Lists\n\nRows, and\nwhat is chosen.\n## A `Row` {#row}\nText.\n\n---\n"),
        [
            Block::Heading(1, plain("Lists")),
            paragraph("Rows, and what is chosen."),
            Block::Heading(2, plain("A `Row`")),
            paragraph("Text."),
            Block::Rule,
        ]
    );
    assert_eq!(read("#hash\n"), [paragraph("#hash")]);
    assert_eq!(read("<!-- not\nshown -->\nshown"), [paragraph("shown")]);
}

#[test]
fn code_stays_as_it_is_with_the_name_of_its_file() {
    let text = "```rust title=\"src/main.rs\"\nfn a() {\n\t**b**;\n\n    `c`\n}\n```\nafter\n";
    assert_eq!(
        read(text),
        [
            code(Some("src/main.rs"), &["fn a() {", "\t**b**;", "", "    `c`", "}"]),
            paragraph("after"),
        ]
    );
    let inside = "````\n```\nx\n```\n````\n";
    assert_eq!(read(inside), [code(None, &["```", "x", "```"])]);
    assert_eq!(read("```\nno end"), [code(None, &["no end"])]);
}

#[test]
fn lists_hold_parts_and_lists() {
    let item = |text: &str| vec![paragraph(text)];
    assert_eq!(
        read("- one,\n  and more\n- two\nof it\n\n9. nine\n10. ten\n"),
        [
            Block::List { first: None, items: vec![item("one, and more"), item("two of it")] },
            Block::List { first: Some(9), items: vec![item("nine"), item("ten")] },
        ]
    );
    let Block::List { items, .. } = &read("- a\n  - b\n\n  c\n\n  ```\n  x\n  ```\n- d\n")[0]
    else {
        panic!("no list");
    };
    let below = Block::List { first: None, items: vec![item("b")] };
    assert_eq!(items[0], [paragraph("a"), below, paragraph("c"), code(None, &["x"])]);
    assert_eq!(items[1], item("d"));
    assert_eq!(read("-1 is a number\n"), [paragraph("-1 is a number")]);
    assert_eq!(read("20261224001. x\n"), [paragraph("20261224001. x")]);
}

#[test]
fn a_term_has_what_it_means_below_it() {
    let text = "`fn a()`\n: Does it.\n\n  **Panics:** when\n  it cannot.\n\n  ```\n  a();\n  ```\n\n\
                `b`\n: Is it.\n\nMore.\n";
    let [Block::Terms(terms), rest] = &read(text)[..] else { panic!("no terms") };
    assert_eq!(terms.len(), 2);
    assert_eq!(terms[0].0, plain("`fn a()`"));
    assert_eq!(
        terms[0].1,
        [paragraph("Does it."), paragraph("**Panics:** when it cannot."), code(None, &["a();"]),]
    );
    assert_eq!(terms[1], (plain("`b`"), vec![paragraph("Is it.")]));
    assert_eq!(*rest, paragraph("More."));
}

#[test]
fn a_table_has_as_many_cells_in_each_row_as_in_its_head() {
    let text = "| What | Since |\n|:-----|------:|\n| `a \\| b` | 1.0 |\n| c |\n\nAfter.\n";
    let [Block::Table { head, rows }, after] = &read(text)[..] else { panic!("no table") };
    assert_eq!(*head, [plain("What"), plain("Since")]);
    assert_eq!(*rows, [[plain("`a | b`"), plain("1.0")], [plain("c"), Vec::new()]]);
    assert_eq!(*after, paragraph("After."));
    assert_eq!(read("a | b\nc | d\n"), [paragraph("a | b c | d")]);
}

#[test]
fn notes_and_pictures_stand_alone() {
    let picture = |shows: &str, caption: Option<&str>| Block::Picture {
        shows: shows.into(),
        caption: caption.map(str::to_string),
    };
    assert_eq!(
        read(
            "> **Note:** once.\n> - a\n\n![A window](a.webp)\n\n![Right: x](a \"One.\")\n![y](b)\n"
        ),
        [
            Block::Note(vec![
                paragraph("**Note:** once."),
                Block::List { first: None, items: vec![vec![paragraph("a")]] },
            ]),
            picture("A window", None),
            picture("Right: x", Some("One.")),
            picture("y", None),
        ]
    );
}

#[test]
fn words_stand_out_and_lead_where_their_marks_say() {
    let style = |is_strong, is_emphasis, is_code| Style { is_strong, is_emphasis, is_code };
    let told = |text: &str| -> Vec<(String, Style, Option<String>)> {
        plain(text).into_iter().map(|span| (span.text, span.style, span.leads_to)).collect()
    };
    let none = Style::default();
    assert_eq!(
        told("a **b `c`** *d* [e `f`](g.md#h) <https://i.org>"),
        [
            ("a ".into(), none, None),
            ("b ".into(), style(true, false, false), None),
            ("c".into(), style(true, false, true), None),
            (" ".into(), none, None),
            ("d".into(), style(false, true, false), None),
            (" ".into(), none, None),
            ("e ".into(), none, Some("g.md#h".into())),
            ("f".into(), style(false, false, true), Some("g.md#h".into())),
            (" ".into(), none, None),
            ("https://i.org".into(), none, Some("https://i.org".into())),
        ]
    );
}

#[test]
fn marks_that_mark_nothing_stay_text() {
    for text in [
        "snake_case_name and __init",
        "2 * 3 * 4",
        "a [b] (c)",
        "Vec<T> & more",
        "a `b",
        "x ** y",
        "[a](b",
        "*",
        "back\\slash",
    ] {
        let spans = plain(text);
        assert_eq!(spans.len(), 1, "{text}");
        assert_eq!((spans[0].text.as_str(), spans[0].style), (text, Style::default()));
    }
    assert_eq!(plain("\\*a\\* &lt;b&gt;")[0].text, "*a* <b>");
    assert_eq!(plain("`` a`b ``")[0].text, "a`b");
}

#[test]
fn nothing_in_a_page_steers_the_terminal() {
    let [Block::Paragraph(words), Block::Code { lines, .. }] =
        &read("a\x1b[31mb\x07\r\n\r\n```\r\n\x1b]0;x\tc\r\n```\r\n")[..]
    else {
        panic!("a paragraph and code");
    };
    assert_eq!(words[0].text, "a [31mb ");
    assert_eq!(lines, &[" ]0;x\tc"]);
}

#[test]
fn parts_that_lie_too_deep_are_text_and_long_text_is_read_in_time() {
    let deep = format!("{}x", "> ".repeat(10_000));
    let mut inside = &read(&deep);
    let mut depth = 0;
    while let [Block::Note(next)] = &inside[..] {
        inside = next;
        depth += 1;
    }
    assert_eq!(depth, DEPTH_MOST);
    assert!(matches!(&inside[..], [Block::Paragraph(_)]));
    let began = std::time::Instant::now();
    for begin in ["[", "*", "`a", "![", "**a", "- ", "> ", "|", "\n", ": ", "(["] {
        assert!(!read(&begin.repeat(100_000)).is_empty() || begin == "\n");
    }
    assert!(began.elapsed() < std::time::Duration::from_secs(20), "{:?}", began.elapsed());
}
