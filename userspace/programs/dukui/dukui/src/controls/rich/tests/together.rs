// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of a page beside the editor of its Markdown, which scroll together.

use std::cell::Cell;
use std::fmt::Write;
use std::time::Duration;

use crate::access::Role;
use crate::layout::{Length, Vector};
use crate::rich::{BlockId, RichText, SourceMap};
use crate::testing::TestApp;
use crate::{
    Attributes, Commands, Component, Cx, Edit, EditKind, Element, IntoElement, Measure, SetsValue,
    Text, TextDocument, code_editor, rich_text, row,
};

#[derive(Clone, Debug, PartialEq)]
enum Draft {
    Edit(Edit),
    Show(Sides),
    EditorAt(usize),
    PageAt(BlockId),
}

/// What shows of a text.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sides {
    Source,
    Both,
    Page,
}

impl Commands for Draft {
    fn id(&self) -> &'static str {
        match self {
            Draft::Edit(_) => "draft.edit",
            Draft::Show(_) => "draft.show",
            Draft::EditorAt(_) => "draft.editor-at",
            Draft::PageAt(_) => "draft.page-at",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl SetsValue<Edit> for Draft {
    fn with_value(self, value: Edit) -> Draft {
        Draft::Edit(value)
    }
}

thread_local! {
    /// The first line in view of each side, as the app was told last.
    static TOPS: Cell<[usize; 2]> = const { Cell::new([0; 2]) };
}

/// An editor of Markdown with its page beside it.
struct Both {
    source: TextDocument,
    page: RichText,
    lines: SourceMap,
    sides: Sides,
    /// The first line in view.
    line: usize,
}

impl Component for Both {
    type Command = Draft;

    fn view(&self) -> Element<Draft> {
        let editor = (self.sides != Sides::Page).then(|| {
            code_editor(&self.source, Draft::Edit)
                .wrap(true)
                .on_scroll(Draft::EditorAt)
                .accessible_name(Text::verbatim("Source"))
                .id("source")
                .width(Length::Fill)
                .height(Length::Fill)
        });
        let page = (self.sides != Sides::Source).then(|| {
            rich_text(&self.page)
                .measure(Measure::Whole)
                .scrolls_with("source", &self.lines)
                .on_scroll(Draft::PageAt)
                .accessible_name(Text::verbatim("Help"))
                .id("page")
                .width(Length::Fill)
                .height(Length::Fill)
        });
        row![editor, page].into_element()
    }

    fn run(&mut self, command: Draft, cx: &mut Cx<Both>) {
        match command {
            Draft::Edit(edit) => {
                self.source.apply(edit).expect("the edit is of this text");
                (self.page, self.lines) = RichText::from_markdown_mapped(&self.source.to_string());
            }
            Draft::Show(sides) => {
                self.sides = sides;
                match sides {
                    Sides::Page => {
                        let line = u32::try_from(self.line).expect("a short text");
                        cx.reveal("page", self.lines.block_at_line(line).expect("a block"));
                    }
                    Sides::Source | Sides::Both => cx.reveal("source", self.line),
                }
            }
            Draft::EditorAt(line) => {
                self.line = line;
                TOPS.with(|tops| tops.set([line, tops.get()[1]]));
            }
            Draft::PageAt(block) => {
                let line = self.lines.lines_of(block).start as usize;
                TOPS.with(|tops| tops.set([tops.get()[0], line]));
                if self.sides == Sides::Page {
                    self.line = line;
                }
            }
        }
    }
}

fn both(markdown: &str) -> TestApp {
    TOPS.set([0; 2]);
    let (page, lines) = RichText::from_markdown_mapped(markdown);
    let source = TextDocument::from(markdown);
    let mut app = TestApp::showing(Both { source, page, lines, sides: Sides::Both, line: 0 });
    app.resize(900, 500);
    app
}

/// A text whose parts take other room in the page than in the editor: lists,
/// code, tables and paragraphs, which wrap where they are `long`.
fn trip(days: usize, long: usize) -> String {
    let mut text = String::new();
    for at in 0..days {
        let _ = write!(text, "## Day {at}\n\n");
        let _ = match at % 4 {
            0 => write!(text, "{}\n\n", "over the hills ".repeat(1 + at * 7 % 60 * long)),
            1 => write!(text, "```\n{}```\n\n", "let it = that;\n".repeat(at % 23)),
            2 => writeln!(text, "| a | b |\n|---|---|\n{}", "| 1 | 2 |\n".repeat(at % 17)),
            _ => writeln!(text, "{}", "- one\n\n  more of it\n".repeat(at % 9)),
        };
    }
    text
}

const DOWN: Vector = Vector::new(0.0, 237.0);

fn scroll(app: &mut TestApp, side: usize, by: Vector, times: usize) {
    let (role, name) = [(Role::TextField, "Source"), (Role::Document, "Help")][side];
    for _ in 0..times {
        app.scroll(role, name, by);
    }
    // The app is told of it a little later.
    app.advance(Duration::from_millis(300));
}

/// The first line that the editor shows, and the one that the first block in
/// the page comes from.
fn tops() -> [usize; 2] {
    TOPS.get()
}

#[test]
fn the_page_goes_where_the_editor_goes_and_the_editor_where_the_page_goes() {
    let text = trip(60, 0);
    let last = text.lines().count();
    // How many lines the editor shows, of which each is one row here.
    let view = 27;
    for side in 0..2 {
        let mut app = both(&text);
        let mut before = tops();
        assert_eq!(before, [0, 0]);
        let mut steps = 0;
        while before[0] + view < last {
            scroll(&mut app, side, DOWN, 1);
            let now = tops();
            assert!(now[0] >= before[0] && now[1] >= before[1], "{before:?} then {now:?}");
            assert!(now[0].abs_diff(now[1]) <= view, "{now:?}, moved by {side}");
            before = now;
            steps += 1;
            assert!(steps < 100, "it goes on at {now:?} of {last}");
        }
        scroll(&mut app, side, DOWN, 9);
        // Both are at their ends.
        let end = tops();
        scroll(&mut app, 1 - side, DOWN, 1);
        assert_eq!(tops(), end);
        scroll(&mut app, side, Vector::new(0.0, -237.0), 100);
        assert_eq!(tops(), [0, 0]);
    }
}

#[test]
fn a_page_that_comes_shows_what_the_editor_does_which_stays() {
    let mut app = both(&trip(60, 1));
    app.run(Draft::Show(Sides::Source));
    scroll(&mut app, 0, DOWN, 12);
    let [line, _] = tops();
    assert!(line > 100);
    app.run(Draft::Show(Sides::Both));
    app.advance(Duration::from_secs(1));
    let now = tops();
    assert_eq!(now[0], line);
    assert!(now[1].abs_diff(line) <= 27, "{now:?}");
    app.run(Draft::Show(Sides::Source));
    app.advance(Duration::from_secs(1));
    assert_eq!(tops()[0], line);
}

#[test]
fn the_editor_and_the_page_by_turns_show_the_same_place() {
    let mut app = both(&trip(60, 1));
    app.run(Draft::Show(Sides::Source));
    scroll(&mut app, 0, DOWN, 12);
    for _ in 0..3 {
        let [line, _] = tops();
        app.run(Draft::Show(Sides::Page));
        app.expect_none(Role::TextField, "Source");
        app.advance(Duration::from_secs(1));
        // The block that the line is in.
        let [_, page] = tops();
        assert!((line.saturating_sub(23)..=line).contains(&page), "{page} for {line}");
        // The editor begins where the person leaves the page.
        scroll(&mut app, 1, DOWN, 3);
        let [_, page] = tops();
        assert!(page > line, "{page} after {line}");
        app.run(Draft::Show(Sides::Source));
        app.advance(Duration::from_secs(1));
        assert_eq!(tops()[0], page);
    }
}

#[test]
fn a_side_that_comes_at_a_place_tells_of_no_other() {
    let mut app = both(&trip(60, 1));
    app.run(Draft::Show(Sides::Source));
    scroll(&mut app, 0, DOWN, 12);
    let [line, _] = tops();
    app.run(Draft::Show(Sides::Page));
    let [_, page] = tops();
    assert!((line - 23..=line).contains(&page), "{page} for {line}");
    app.run(Draft::Show(Sides::Source));
    assert_eq!(tops()[0], page);
}

#[test]
fn a_page_stays_while_all_of_its_source_is_in_view() {
    let mut days = String::new();
    for day in 0..18 {
        let _ = writeln!(days, "# Day {day}");
    }
    let mut app = both(&days);
    scroll(&mut app, 1, DOWN, 1);
    let [line, page] = tops();
    assert!(line == 0 && page > 2, "{page}");
    app.run(Draft::Edit(Edit::replace(days.len()..days.len(), "So long.\n")));
    app.advance(Duration::from_secs(1));
    assert_eq!(tops(), [0, page]);
}

#[test]
fn writing_leaves_the_editor_where_it_is() {
    let mut app = both(&trip(60, 1));
    scroll(&mut app, 0, DOWN, 5);
    let [line, _] = tops();
    app.run(Draft::Show(Sides::Both));
    let at = trip(60, 1).lines().take(line + 3).map(|line| line.len() + 1).sum::<usize>();
    for word in ["one ", "two ", "three "] {
        app.run(Draft::Edit(Edit::new(vec![(at..at, word.into())], EditKind::Typing, false)));
        app.advance(Duration::from_secs(1));
        let now = tops();
        assert_eq!(now[0], line);
        assert!(now[1].abs_diff(line) <= 27, "{now:?}");
    }
}
