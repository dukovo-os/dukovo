// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text to read on paper: it goes on from page to page between its lines.

use dukui_pdf::read::Pdf;

use super::RichText;
use crate::print::{self, Paper};
use crate::{IntoElement, pdf};

fn printed(markdown: &str) -> Pdf {
    let text = RichText::from_markdown(markdown);
    let job = print::View::new(move |_: &Paper| super::rich_text(&text).padding(12.0));
    Pdf::read(&pdf::write(&job, &Paper::LETTER).expect("the text is written"))
}

#[test]
fn each_line_of_a_long_text_is_on_one_page_and_whole() {
    let mut markdown = String::from("# Lines\n\n");
    for line in 1..=120 {
        markdown.push_str(&match line {
            50 => "```\nLine 50\n```\n\n".to_owned(),
            60 => "| Line 60 |\n|---|\n\n".to_owned(),
            70 => "- Line 70\n\n".to_owned(),
            _ => format!("Line {line}\n\n"),
        });
    }
    let file = printed(&markdown);
    assert!(file.pages() > 2, "{} pages", file.pages());
    let lines: Vec<String> = (0..file.pages()).flat_map(|page| file.lines(page)).collect();
    let numbers: Vec<u32> =
        lines.iter().filter_map(|line| line.split_once("Line ")?.1.trim().parse().ok()).collect();
    assert_eq!(numbers, (1..=120).collect::<Vec<_>>());
}

#[test]
fn a_printed_text_says_what_its_blocks_are() {
    let file = printed("# Trip\n\nWords.\n\n- One\n- Two\n\n| Day |\n|---|\n| Friday |\n");
    let tree = file.tree();
    for (tag, count) in [("H1", 1), ("P", 1), ("L", 1), ("LI", 2), ("Table", 1), ("TD", 1)] {
        let found = tree.split(|c: char| !c.is_alphanumeric()).filter(|it| *it == tag).count();
        assert_eq!(found, count, "{tag} in {tree}");
    }
}
