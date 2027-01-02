// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The text as JSON, as words alone and as HTML.

use crate::encoding::Value as _;

use super::super::{ListMark, RichText, StyledText};
use super::told;

fn page() -> RichText {
    RichText::from_markdown(
        "# Trash\n\nKept for **30 days**.\n\n- [x] one\n  1. two\n- three\n\n\
         | a | b |\n|---|---|\n| 1 | 2 |\n\n```sh\nls <x>\n```",
    )
}

#[test]
fn a_text_as_words_keeps_the_marks_of_a_list_and_the_tabs_of_a_table() {
    let words = "Trash\n\nKept for 30 days.\n\n☑ one\n  1. two\n• three\n\na\tb\n1\t2\n\nls <x>";
    assert_eq!(page().to_plain(), words);
}

#[test]
fn a_text_as_html_nests_its_lists_and_quotes_its_signs() {
    let html = page().to_html();
    let list = "<ul>\n<li><input type=\"checkbox\" disabled checked> one<ol>\n\
                <li value=\"1\">two</li>\n</ol>\n</li>\n<li>three</li>\n</ul>\n<table>";
    assert!(html.contains(list), "{html}");
    assert!(html.contains("<pre><code class=\"language-sh\">ls &lt;x&gt;</code></pre>"), "{html}");
}

#[test]
fn html_has_no_address_that_runs_something() {
    let page =
        RichText::from_markdown("[a](javascript:alert(1)) [b](c.md?d:e) [f](DATA:text/html,g)");
    assert_eq!(page.to_html(), "<p>a <a href=\"c.md?d:e\">b</a> f</p>\n");
}

#[test]
fn json_has_a_kind_for_each_block_and_span() {
    let page = RichText::from_markdown("2. A [b](c.md)\n\n   > [!TIP]\n   > d");
    let json = serde_json::json!([
        {"kind": "number", "number": 2, "words": [
            {"text": "A "},
            {"text": "b", "spans": [{"kind": "link", "address": "c.md"}]},
        ]},
        {"kind": "note", "depth": 1, "note": "tip", "words": [{"text": "d"}]},
    ]);
    assert_eq!(serde_json::to_value(&page).unwrap(), json);
    assert_eq!(serde_json::from_value::<RichText>(json).unwrap(), page);
}

#[test]
fn markdown_in_a_string_is_a_text_as_well() {
    let page: RichText = serde_json::from_str(r##""# A\n\nb""##).unwrap();
    assert_eq!(told(&page), ["h1 A", "p b"]);
}

#[test]
fn a_block_of_a_later_version_shows_its_words_and_is_written_back() {
    let json = serde_json::json!([
        {"kind": "footnote", "mark": "1", "of": {"page": [3, null]}, "words": [{"text": "See."}]},
        {"kind": "paragraph", "words": [{"text": "a", "spans": [{"kind": "ruby"}]}]},
    ]);
    let page: RichText = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(told(&page), ["footnote See.", "p a"]);
    assert_eq!(serde_json::to_value(&page).unwrap()[0], json[0]);
}

#[test]
fn a_text_goes_through_the_encoding_of_a_command() {
    let page = page();
    let bytes = crate::encoding::write_with(|to| page.write(to)).unwrap();
    assert_eq!(crate::encoding::read_with(&bytes, |from| RichText::read(from)).unwrap(), page);
}

#[test]
fn a_block_made_in_code_stands_no_deeper_than_there_is_room() {
    let page = RichText::builder()
        .paragraph("  ")
        .within(|deep| deep.within(|deeper| deeper.paragraph(" a\r\nb ")))
        .item(ListMark::Number(u32::MAX), "")
        .within(|item| item.paragraph(StyledText::new().plain(" ").strong("c")).quote("d"))
        .heading(9, "e\u{7}")
        .build();
    assert_eq!(told(&page), ["p a/b", "999999999. c", "  > d", "h6 e"]);
}
