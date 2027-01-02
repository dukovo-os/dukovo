// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page of a Markdown text, which shows beside the text or alone (design
//! section 10, drawing 03).
//!
//! Beside each other the two scroll together, which DukUI does. When one
//! takes the place of the other, [`Editor::line`] says where the person was.

use dukui::prelude::*;
use dukui::rich::{BlockId, Find};
use dukui::{Measure, Pictures, RemotePictures, Sign};

use super::{Editor, EditorCommand, TEXT};
use crate::kept::KeptCommand;
use crate::kinds::Kind;
use crate::page::{self, Page, Read, Sides};

/// What the page alone and the field over it are called, for the keyboard.
const PAGE: &str = "page";
const WORDS: &str = "page-words";

/// What the page beside the text is called. It is another one than that alone,
/// which may have been told to go to a place before the window last showed.
const BESIDE: &str = "page-beside";

/// The narrowest that the text and the page go beside each other.
const NARROWEST: f64 = 240.0;

/// The least that each is high, one under the other.
const LOWEST: f64 = 80.0;

/// The narrowest window that has the two side by side. In a narrower one the
/// page is under the text.
const SIDE_BY_SIDE: f64 = 640.0;

/// How wide the field is that looks for words in the page.
const FIELD: f64 = 260.0;

/// How wide the buttons are that go from one place to the next, as those of
/// the text's own find bar.
const ARROW: f64 = 30.0;

/// What the person looks for in the page.
#[derive(Default)]
pub(super) struct Looked {
    words: String,
    found: Find,
}

impl Editor {
    /// What of the text shows.
    pub(super) fn sides(&self) -> Sides {
        let has_page = self.has_text() && self.lacks_page().is_none();
        if has_page { self.sides } else { Sides::Text }
    }

    /// Why the text has no page, if it has none.
    pub(super) fn lacks_page(&self) -> Option<Text> {
        if self.kind != Kind::Markdown {
            Some(t!("text-no-page"))
        } else if page::is_too_long(&self.doc.get().text) {
            Some(t!("text-page-too-long"))
        } else {
            None
        }
    }

    /// What the keyboard goes to: the text, or the page where that is alone.
    pub(super) fn main_part(&self) -> &'static str {
        if self.sides() == Sides::Page { PAGE } else { TEXT }
    }

    /// Shows `sides`, now and when the next file is opened.
    pub(super) fn show(&mut self, sides: Sides, cx: &mut Cx<Editor>) {
        cx.send(&self.kept, KeptCommand::Sides(sides));
        self.sides = sides;
        self.keep_place(cx);
    }

    /// Has what shows now begin where the person was in what showed before.
    /// The page of a text comes and goes by itself too, as with its kind.
    pub(super) fn keep_place(&mut self, cx: &mut Cx<Editor>) {
        let (before, sides) = (self.showed, self.sides());
        if before == sides || !self.has_text() {
            return;
        }
        self.showed = sides;
        self.keep_page(cx);
        // The two that stood side by side show the same already.
        if sides == Sides::Page {
            self.page_goes_to_line(cx);
        } else {
            self.looked = None;
            if before == Sides::Page {
                self.chosen = Some(self.selected.clone());
                cx.reveal(TEXT, self.line);
                // A short text has all of it in view, and its page has not.
                self.page_goes_to_line(cx);
            }
        }
        cx.focus(self.main_part());
    }

    /// Has the text show where it was left, for what the person does in it.
    pub(super) fn needs_text(&mut self, cx: &mut Cx<Editor>) {
        if self.sides() == Sides::Page {
            self.sides = Sides::Both;
            self.keep_place(cx);
        }
    }

    /// Has the text show for a place in it that is to come in view, wherever
    /// the person was in the page.
    pub(super) fn needs_text_elsewhere(&mut self) {
        if self.sides() == Sides::Page {
            (self.sides, self.showed) = (Sides::Both, Sides::Both);
            self.looked = None;
        }
    }

    /// What the page is called where it shows now.
    fn page_called(&self) -> &'static str {
        if self.sides() == Sides::Page { PAGE } else { BESIDE }
    }

    /// Has the page begin where the text did, or as near as its parts go.
    fn page_goes_to_line(&self, cx: &mut Cx<Editor>) {
        if let Some(part) = self.page.as_ref().and_then(|page| page.part_at(self.line)) {
            cx.reveal(self.page_called(), part);
        }
    }

    /// Whether the page shows and is still to be read again.
    pub(super) fn wants_page(&self) -> bool {
        let is_read = |page: &Page| page.is_of(&self.doc.get().text);
        self.sides() != Sides::Text && !self.is_paging && !self.page.as_ref().is_some_and(is_read)
    }

    /// Reads the page again when it shows and is not of the text as it is. A
    /// long text is read beside the window, one reading after the other, and
    /// a very long one again only once the person rests.
    pub(super) fn keep_page(&mut self, cx: &mut Cx<Editor>) {
        if self.sides() == Sides::Text {
            self.page = None;
        } else if self.wants_page() {
            let text = self.text();
            if page::is_short(&text) {
                self.take_page(Read::of(&text), cx);
            } else if self.page.is_none() || page::is_read_while_typed(&text) {
                self.read_page(cx);
            }
        }
    }

    /// Reads the page beside the window.
    pub(super) fn read_page(&mut self, cx: &mut Cx<Editor>) {
        self.is_paging = true;
        let text = self.text();
        cx.spawn_compute(move || Read::of(&text), EditorCommand::PageRead);
    }

    /// The page of a long text was read.
    pub(super) fn page_read(&mut self, read: Read, cx: &mut Cx<Editor>) {
        self.is_paging = false;
        self.take_page(read, cx);
    }

    fn take_page(&mut self, read: Read, cx: &mut Cx<Editor>) {
        let is_first = self.page.is_none();
        let page = Page::new(read, self.page.as_ref(), &cx.sender());
        if let Some(looked) = &mut self.looked {
            let mut found = Find::new(page.text(), &looked.words);
            found.stay_at(&looked.found);
            looked.found = found;
        }
        self.page = Some(page);
        if is_first && self.sides() == Sides::Page {
            self.page_goes_to_line(cx);
        }
    }

    /// The person ticked the box of a task, or took the tick away.
    pub(super) fn tick(&mut self, task: BlockId, ticked: bool, cx: &mut Cx<Editor>) {
        let edit = self.page.as_ref().and_then(|page| page.tick(task, ticked, &self.text()));
        if let Some(edit) = edit {
            self.edit(edit, cx);
        }
    }

    /// `part` is the first of the page that shows.
    pub(super) fn page_scrolled(&mut self, part: BlockId) {
        // Beside the text, that says where the person is, to the line.
        if let Some(page) = self.page.as_ref().filter(|_| self.sides() == Sides::Page) {
            self.line = page.line_of(part);
        }
    }

    /// Opens the file that a link of the page leads to, or says that there is
    /// none.
    pub(super) fn open_beside(file: FileRef, cx: &mut Cx<Editor>) {
        let look = move || match page::found(&file) {
            Some(found) => EditorCommand::Beside(found, true),
            None => EditorCommand::Beside(file, false),
        };
        cx.spawn_blocking(look, |found| found);
    }

    /// Opens what finds words: the field over a page that shows alone, or the
    /// find bar of the text.
    pub(super) fn look(&mut self, cx: &mut Cx<Editor>) {
        if self.sides() == Sides::Page {
            self.looked.get_or_insert_default();
            cx.focus(WORDS);
        } else {
            cx.focus(TEXT);
            cx.run_standard(Standard::Find);
        }
    }

    /// Closes the field over the page.
    pub(super) fn end_looking(&mut self, cx: &mut Cx<Editor>) {
        self.looked = None;
        cx.focus(PAGE);
    }

    /// The person looks for `words` in the page.
    pub(super) fn look_for(&mut self, words: String) {
        // They are looked for in a page that is still to come once it is there.
        let found = self.page.as_ref().map(|page| Find::new(page.text(), &words));
        self.looked = Some(Looked { found: found.unwrap_or_default(), words });
    }

    /// Goes to the next place that has the words, or to the one before.
    pub(super) fn go_on(&mut self, is_back: bool) {
        if let Some(looked) = &mut self.looked {
            if is_back {
                looked.found.go_back();
            } else {
                looked.found.go_on();
            }
        }
    }

    /// Whether the person looks for something in the page.
    pub(super) fn finds_in_page(&self) -> bool {
        self.looked.as_ref().is_some_and(|looked| looked.found.count() > 0)
    }

    /// The text, its page, or both, side by side where there is room.
    pub(super) fn sides_shown(&self) -> Element<EditorCommand> {
        match self.sides() {
            Sides::Page => col![self.page_bar(), self.page()].spacing(0.0).height(Length::Fill),
            // One form for both, so that the editor stays as it is when the
            // page comes and goes.
            Sides::Text | Sides::Both => responsive(|window: &Editor, room| {
                let page = (window.sides() == Sides::Both).then(|| window.page());
                let sides = [Some(window.editor()), page].into_iter().flatten();
                let sides = sides.map(|side| pane(side).min_width(NARROWEST).min_height(LOWEST));
                let both = split(sides).id("sides");
                if room.width() < SIDE_BY_SIDE { both.down() } else { both }.into_element()
            })
            .height(Length::Fill),
        }
    }

    fn page(&self) -> Element<EditorCommand> {
        let Some(page) = &self.page else {
            return progress::busy().into_element().center().height(Length::Fill);
        };
        let folder = self.file.as_ref().map(|file| {
            let place = file.place();
            place.parent().map_or_default(std::path::Path::to_path_buf)
        });
        let colors = page.colors().clone();
        let mut view = rich_text(page.text())
            .measure(if self.sides() == Sides::Page { Measure::Center } else { Measure::Whole })
            .remote_pictures(RemotePictures::Explain)
            .code_colors(move |part, range| colors.of(part, range))
            .on_scroll(EditorCommand::PageScrolled)
            .accessible_name(t!("text-page-name", name = self.doc.name()));
        if let Some(folder) = folder {
            view = view
                .pictures(Pictures::in_folder(&folder))
                .on_link(move |link| page::beside(&folder, link).map(EditorCommand::OpenBeside));
        }
        if self.is_editable() {
            view = view.on_tick(EditorCommand::Tick);
        }
        if let Some(looked) = &self.looked {
            view = view.find(&looked.found);
        }
        if self.sides() == Sides::Both {
            view = view.scrolls_with(TEXT, page.lines());
        }
        view.around(Inset::page()).id(self.page_called()).height(Length::Fill)
    }

    /// The field that looks for words, over a page that shows alone. Beside
    /// the text, the text's own finds them.
    fn page_bar(&self) -> Option<Element<EditorCommand>> {
        let looked = self.looked.as_ref()?;
        let count = match looked.found.chosen() {
            _ if looked.words.is_empty() || self.page.is_none() => None,
            Some(at) => Some(t!("text-page-found", at = at + 1, count = looked.found.count())),
            None => Some(t!("text-page-not-found")),
        };
        let bar = row![
            search_field(&looked.words, EditorCommand::LookFor)
                .on_submit(EditorCommand::NextInPage)
                .accessible_name(t!("text-page-find"))
                .id(WORDS)
                .width(Length::Fixed(FIELD)),
            spacer(),
            count.map(|words| text(words).color(Token::Muted).live(Politeness::Polite)),
            button(EditorCommand::BackInPage).sign(Sign::Up).width(Length::Fixed(ARROW)),
            button(EditorCommand::NextInPage).sign(Sign::Down).width(Length::Fixed(ARROW)),
            button(EditorCommand::EndLooking).sign(Sign::Cross).flat(),
        ];
        let bar = bar.spacing(Space::Related).align(Align::Center).padding(10.0);
        Some(col![bar, divider()].spacing(0.0).on_escape(EditorCommand::EndLooking))
    }
}
