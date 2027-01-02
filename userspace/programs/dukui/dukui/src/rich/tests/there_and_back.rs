// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Texts made at random, which Markdown, JSON and the encoding of commands
//! give back as they were.

use dukui_text::TextAlign;

use crate::encoding::Value as _;

use super::super::{
    BlockKind, Builder, Code, ListMark, NoteKind, Picture, RichText, SpanStyle, StyledText, Table,
    TextColor, words::Link,
};

/// Numbers that look random and are the same in every run (xorshift).
struct Dice(u64);

impl Dice {
    fn of(seed: u64) -> Dice {
        Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn below(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    fn one<'a, T: ?Sized>(&mut self, of: &[&'a T]) -> &'a T {
        of[self.below(of.len())]
    }

    fn once_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }

    /// Words with the signs that Markdown reads, at each place they matter.
    fn text(&mut self) -> String {
        let parts = [
            "a",
            "word",
            "Ü",
            "漢字",
            "1",
            "12",
            ".",
            ")",
            "(",
            " ",
            "  ",
            "\n",
            "\t",
            "*",
            "**",
            "_",
            "__",
            "`",
            "``",
            "~",
            "~~",
            "[",
            "]",
            "[x]",
            "[ ] ",
            "](b)",
            "!",
            "![",
            "<",
            ">",
            "<b>",
            "</b>",
            "<br>",
            "<!--",
            "&",
            "&amp;",
            "&#9;",
            "\\",
            "\\\\",
            "#",
            "# ",
            "##",
            "- ",
            "-",
            "+ ",
            "* ",
            "1. ",
            "3) ",
            "---",
            "===",
            "|",
            "| -",
            ":-",
            "\"",
            "'",
            ",",
            "https://a.example/b_c",
            "[!NOTE]",
            "$x$",
            "\u{a0}",
            "\u{2014}",
            "e\u{301}",
            "$",
            "^",
            "```",
            "{",
            "}",
            "😀",
        ];
        (0..=self.below(5)).map(|_| self.one(&parts)).collect()
    }

    fn style(&mut self) -> SpanStyle {
        let mut style = SpanStyle::default();
        if self.once_in(2) {
            return style;
        }
        style.strong = self.once_in(3);
        style.emphasis = self.once_in(3);
        style.struck = self.once_in(6);
        style.underlined = self.once_in(8);
        style.code = self.once_in(5);
        style.key = self.once_in(8);
        style.color = self.once_in(8).then(|| TextColor::ALL[self.below(5)]);
        if self.once_in(5) {
            let addresses =
                ["b.md", "", "#c d", "https://a.example/?q=1&amp=(", "<x>", "a\\b", "(()"];
            let title = self.once_in(3).then(|| self.text());
            style.link = Some(Link::to(self.one(&addresses)).titled(title));
        }
        style
    }

    fn words(&mut self) -> StyledText {
        (0..self.below(5)).fold(StyledText::new(), |words, _| {
            let text = self.text();
            words.styled(text, self.style())
        })
    }

    fn code(&mut self) -> Code {
        let lines = ["", "a", "```", "~~~~", "    b", "\tc", "&amp;", "> d", " "];
        let text: Vec<&str> = (0..self.below(4)).map(|_| self.one(&lines)).collect();
        Code::new(self.one(&["", "rust", "a b", "c`d", "e&f\\"]), text.join("\n"))
    }

    fn table(&mut self) -> Table {
        let sides = [TextAlign::Start, TextAlign::Center, TextAlign::End];
        let width = 1 + self.below(3);
        let columns: Vec<_> = (0..width).map(|_| (self.words(), sides[self.below(3)])).collect();
        let rows: Vec<Vec<_>> = (0..self.below(3))
            .map(|_| (0..self.below(4)).map(|_| self.words()).collect())
            .collect();
        Table::new(columns, rows)
    }

    fn blocks(&mut self, mut to: Builder, deep: usize) -> Builder {
        for _ in 0..=self.below(4) {
            let words = self.words();
            to = match self.below(14) {
                0..=2 => to.paragraph(words),
                3 => to.heading(1 + self.below(6) as u8, words),
                4..=6 => {
                    let mark = match self.below(4) {
                        0 | 1 => ListMark::Bullet,
                        2 => ListMark::Number(self.below(4) as u32 * 7 % 9),
                        _ => ListMark::Task(self.once_in(2)),
                    };
                    to.item(mark, words)
                }
                7 => to.quote(words),
                8 => {
                    to.note(if self.once_in(2) { NoteKind::Tip } else { NoteKind::Warning }, words)
                }
                9 => to.block(BlockKind::Code(self.code())),
                10 => to.table(self.table()),
                11 => {
                    let picture = Picture::new("a b.png", self.text()).titled(Some(self.text()));
                    let linked = self.once_in(2);
                    to.picture(if linked { picture.linked("https://a.example") } else { picture })
                }
                12 => to.block(BlockKind::Break),
                _ => to.block(BlockKind::Source("<div>\n  <p>a</p>\n</div>".into())),
            };
            if deep < 4 && self.once_in(3) {
                to = to.within(|inner| self.blocks(inner, deep + 1));
            }
        }
        to
    }
}

/// Every text comes back from Markdown, JSON and a command as it was.
#[test]
fn a_text_goes_out_and_comes_back_unchanged() {
    for seed in 1..=6000 {
        let mut dice = Dice::of(seed);
        // Few blocks first, so that what fails is short.
        let page = if seed <= 3000 {
            RichText::builder().paragraph(dice.words()).build()
        } else {
            dice.blocks(RichText::builder(), 0).build()
        };
        let source = page.to_markdown();
        let back = RichText::from_markdown(&source);
        let json = |page: &RichText| serde_json::to_string(page).unwrap();
        assert!(
            back == page,
            "seed {seed}\n--- as Markdown\n{source}\n--- was\n{}\n--- is\n{}",
            json(&page),
            json(&back)
        );
        assert_eq!(serde_json::from_str::<RichText>(&json(&page)).unwrap(), page, "seed {seed}");
        let bytes = crate::encoding::write_with(|to| page.write(to)).unwrap();
        assert_eq!(
            crate::encoding::read_with(&bytes, |from| RichText::read(from)).unwrap(),
            page,
            "seed {seed}"
        );
    }
}

/// What was read from Markdown stays as it is when it is written and read
/// again, whatever the source was.
#[test]
fn what_was_read_is_written_so_that_it_reads_the_same() {
    for seed in 1..=6000 {
        let mut dice = Dice::of(!seed);
        let lines: Vec<String> = (0..=dice.below(6)).map(|_| dice.text()).collect();
        let source = lines.join("\n");
        let page = RichText::from_markdown(&source);
        let again = page.to_markdown();
        let json = |page: &RichText| serde_json::to_string(page).unwrap();
        let back = RichText::from_markdown(&again);
        assert!(
            back == page,
            "seed {seed}\n--- source\n{source}\n--- again\n{again}\n--- was\n{}\n--- is\n{}",
            json(&page),
            json(&back)
        );
    }
}
