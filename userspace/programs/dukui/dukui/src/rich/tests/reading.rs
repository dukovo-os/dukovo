// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Markdown gives.

use super::super::{BlockKind, Heading, Link, ListMark, RichText, Span, TextColor};
use super::told;
use crate::document::TextDocument;

fn read(source: &str) -> Vec<String> {
    told(&RichText::from_markdown(source))
}

#[test]
fn an_item_holds_its_first_words_and_the_rest_stands_in_it() {
    let source = "1. Open\n\n   the folder\n2. Look\n   - here\n   - there\n\nThen stop.";
    let blocks = ["1. Open", "  p the folder", "2. Look", "  • here", "  • there", "p Then stop."];
    assert_eq!(read(source), blocks);
}

#[test]
fn a_note_has_its_kind_and_a_quote_has_none() {
    let source = "> [!TIP]\n> Press Tab.\n>\n> - or not\n\n> Said once.\n\n> [!NOTE] no";
    let blocks = ["Tip Press Tab.", "  • or not", "> Said once.", "> [!NOTE] no"];
    assert_eq!(read(source), blocks);
}

#[test]
fn tables_tasks_code_and_breaks_are_read() {
    let source = "- [x] done\n- [ ] open\n\n```rust,ignore\nfn a() {\n\n}\n```\n\n---\n\n\
                  | a | b |\n|---|--:|\n| 1 | `x` |\n| 2 |\n";
    let blocks =
        ["☑ done", "☐ open", "code \"rust\" \"fn a() {\\n\\n}\"", "break", "table a|b / 1|x / 2|"];
    assert_eq!(read(source), blocks);
}

#[test]
fn lines_about_the_text_stand_above_it_and_a_break_is_no_start_of_them() {
    let source = "---\ntitle: Trip\n---\n\nGo\n\n---\nby bus\n\n---\n";
    let blocks = [r#"source "---\ntitle: Trip\n---""#, "p Go", "break", "p by bus", "break"];
    assert_eq!(read(source), blocks);
}

#[test]
fn a_picture_stands_alone_and_a_cell_and_a_heading_say_what_it_shows() {
    let source = "Before ![a *lake*](lake.png \"By me\") after\n\n# Its ![logo](l.svg)\n\n\
                  | ![x](x.png) |\n|---|\n\n[![badge](b.svg)](https://a.example/)";
    let blocks = [
        "p Before",
        "picture lake.png \"a lake\"",
        "p after",
        "h1 Its logo",
        "table x",
        "picture b.svg \"badge\"",
    ];
    assert_eq!(read(source), blocks);
}

#[test]
fn html_is_text_but_for_the_tags_that_name_a_style() {
    let page = RichText::from_markdown(
        "<script>alert(1)</script>\n\nPress <kbd>Tab</kbd>, <b onclick=\"x\">no</b> <u>open\n\n\
         <span class=\"bad\">Full</span>",
    );
    let blocks = [
        "source \"<script>alert(1)</script>\"",
        "p Press Tab, <b onclick=\"x\">no</b> <u>open",
        "p Full",
    ];
    assert_eq!(told(&page), blocks);
    let words = page.blocks()[1].words().unwrap();
    assert_eq!(words.spans()[0].range(), 6..9);
    assert!(words.spans()[0].style().key);
    let full = &page.blocks()[2].words().unwrap().spans()[0];
    assert_eq!(full.style().color, Some(TextColor::Bad));
}

#[test]
fn a_link_keeps_its_address_as_it_was_written() {
    let page = RichText::from_markdown("[a](b.md#c) <https://d.example/> [e](#f) <g@h.example>");
    let links: Vec<_> = page.blocks()[0].words().unwrap().spans().iter().map(Span::style).collect();
    let links: Vec<_> = links.iter().map(|style| style.link.clone().unwrap()).collect();
    let addresses: Vec<&str> = links.iter().map(Link::as_str).collect();
    assert_eq!(addresses, ["b.md#c", "https://d.example/", "#f", "mailto:g@h.example"]);
    assert_eq!(links[0].url(), None);
    assert_eq!(links[1].url().unwrap().host(), "d.example");
    assert_eq!(links[2].anchor(), Some("f"));
}

#[test]
fn a_link_leads_to_a_file_beside_the_text_and_to_no_other_place() {
    let file = |address: &str| {
        let page = RichText::from_markdown(&format!("[a](<{address}>)"));
        let link = page.blocks()[0].words().unwrap().spans()[0].style().link.clone().unwrap();
        link.file()
    };
    for (address, path) in
        [("b.md", "b.md"), ("./a%20b.md?x#c", "./a b.md"), ("../d/e.md", "../d/e.md")]
    {
        assert_eq!(file(address).as_deref(), Some(path));
    }
    for address in [
        "#top",
        "?x",
        "/etc/fstab",
        "%2Fetc/fstab",
        "https://a.example/",
        "C:/a.md",
        "a%3Ab.md",
        "\\\\host\\a.md",
        "a%5Cb.md",
        "a%00.md",
    ] {
        assert_eq!(file(address), None, "{address:?}");
    }
}

#[test]
fn signs_that_turn_the_letters_around_are_left_out() {
    let text = RichText::from_markdown(
        "pic\u{202E}gpj.exe \u{2067}א\u{2069}\n\n```\na\u{202E}\u{2066}b\u{2069}\u{202C}\n```",
    );
    assert_eq!(text.to_plain(), "picgpj.exe \u{2067}א\u{2069}\n\nab");
}

#[test]
fn headings_have_the_names_that_github_gives_them() {
    let page = RichText::from_markdown(
        "# What's new?\n## C++ & `Rust`\n## Notes\n### Notes\n## Notes 1\n# Über_uns\n# Notes",
    );
    let anchors: Vec<&str> = page.outline().iter().map(Heading::anchor).collect();
    let names = ["whats-new", "c--rust", "notes", "notes-1", "notes-1-1", "über_uns", "notes-2"];
    assert_eq!(anchors, names);
    assert_eq!(page.outline()[1].level(), 2);
    assert_eq!(page.outline()[3].block().place(), 3);
}

#[test]
fn every_block_knows_the_lines_it_came_from() {
    let source = "# A\r\n\r\nb\r\nc\r\n\r\n- d\r\n\r\n  e\r\n\r\n```\r\nf\r\n```\r\n";
    let (page, lines) = RichText::from_markdown_mapped(source);
    let of: Vec<_> =
        (0..page.blocks().len()).map(|at| lines.lines_of(page.id(at).unwrap())).collect();
    assert_eq!(of, [0..1, 2..4, 5..6, 7..8, 9..12]);
    let at = |line| lines.block_at_line(line).unwrap().place();
    assert_eq!(
        [at(0), at(1), at(3), at(4), at(5), at(7), at(11), at(99)],
        [0, 0, 1, 1, 2, 3, 4, 4]
    );
    assert_eq!(RichText::from_markdown_mapped("").1.block_at_line(0), None);
}

#[test]
fn a_box_is_ticked_where_it_is_in_the_source_whatever_stands_around_it() {
    let markdown = "1. [ ] é\n\n> - [X] b\n>   1. [ ] c\n\n- d\n- [ ] \n\n  e\n";
    let (page, lines) = RichText::from_markdown_mapped(markdown);
    let mut source = TextDocument::from(markdown);
    let tasks = page.blocks().iter().enumerate();
    let tasks = tasks.filter(|(_, block)| matches!(block.kind(), BlockKind::Item(..)));
    for (at, block) in tasks {
        let task = page.id(at).unwrap();
        let BlockKind::Item(mark, _) = block.kind() else { unreachable!() };
        let edit = match mark {
            ListMark::Task(done) => lines.tick(task, !done, &source),
            _ => lines.tick(task, true, &source),
        };
        assert_eq!(edit.is_some(), matches!(mark, ListMark::Task(_)), "{block:?}");
        if let Some(edit) = edit {
            source.apply(edit).unwrap();
        }
    }
    let ticked = "1. [x] é\n\n> - [ ] b\n>   1. [x] c\n\n- d\n- [x] \n\n  e\n";
    assert_eq!(source.to_string(), ticked);
}

#[test]
fn a_box_is_ticked_in_its_line_whatever_ends_the_lines_before() {
    for end in ["\n", "\r\n", "\r", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}"] {
        let markdown = format!("# é{end}{end}\n- [ ] a{end}b\n- [ ] c\n");
        let (page, lines) = RichText::from_markdown_mapped(&markdown);
        let mut source = TextDocument::from(markdown.as_str());
        let last = page.id(page.blocks().len() - 1).unwrap();
        let line = lines.lines_of(last).start as usize;
        assert_eq!(source.line(line).as_deref(), Some("- [ ] c"), "{end:?}");
        source.apply(lines.tick(last, true, &source).expect("its box")).unwrap();
        assert_eq!(source.to_string(), markdown.replace("[ ] c", "[x] c"), "{end:?}");
    }
}

#[test]
fn a_box_that_is_no_longer_there_is_not_ticked() {
    let (page, lines) = RichText::from_markdown_mapped("- [ ] a\n");
    let task = page.id(0).unwrap();
    for other in ["", "\n- [ ] a\n", "- é[ ] a\n", "- ( ) a\n", "- ["] {
        assert_eq!(lines.tick(task, true, &TextDocument::from(other)), None, "{other:?}");
    }
}
