// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window of the editor, which shows one document (design section 3): a
//! bar of commands, a bar for what needs saying, the text, the list of what
//! is wrong with it, and the foot.
//!
//! DukUI keeps the document ([`Content`]): it reads and saves the file, asks
//! before anything is lost, and says so in a strip of its own over what is
//! here. The window server shows several windows as tabs of one frame. Each
//! is an [`Editor`] with an undo history and marks of its own, so a tab that
//! is pulled out takes all of it along.
//!
//! `commands` lists what a person can do. `opening` takes up a text that is
//! another one and reads a file in the way the person says, `standing` goes
//! by how the document is saved, `writing` is what is done to the text,
//! `reading` the page of a Markdown text,
//! `looking` how it is checked and what it is held to, `following` adds what
//! comes to a log, `clients` does what an AI client asks for; `menus`,
//! `bars`, `foot`, `findings` and `sheets` put together what shows.

mod bars;
mod choices;
mod clients;
mod commands;
mod doing;
mod findings;
mod following;
mod foot;
mod looking;
mod menus;
mod opening;
mod reading;
mod sheets;
mod standing;
#[cfg(test)]
mod tests;
mod writing;

use std::ops::Range;

use dukui::menu::{check_item, item, radio_items, submenu};
use dukui::prelude::*;
use dukui::subscription::{changed_keys, changes, every};
use dukui::{TextDocument, command_bar, doc_states};

pub use commands::EditorCommand;

use clients::{ByClient, Saves, Told};
use reading::Looked;

use crate::checks::Checks;
use crate::clients::Desk;
use crate::colors::Colors;
use crate::content::{Content, Holds};
use crate::file::Form;
use crate::follow::Follow;
use crate::kept::Kept;
use crate::kinds::Kind;
use crate::page::{Page, Sides};
use crate::papers::{IsOpen, PaperId, Papers};
use crate::prefs::{Letters, Prefs};
use crate::schemas::Held;
use crate::sizes::Part;
use crate::words::Counted;

/// What the text's control is called, for the keyboard.
const TEXT: &str = "text";

/// The size a window opens at, and the least it takes: eighty letters of
/// code beside the line numbers, and room for ten lines.
const SIZE: (f64, f64) = (900.0, 640.0);
const LEAST: (f64, f64) = (360.0, 300.0);

/// How long the text rests before it is checked.
const CHECK_AFTER: Duration = Duration::from_millis(400);
/// How much longer it rests before a new mistake in the line that is typed
/// in shows.
const REST: Duration = Duration::from_millis(1600);

/// How often a log that is followed is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// How much larger or smaller each step of the text's size is.
const STEP: f32 = 1.1;

/// A window with one document.
pub struct Editor {
    doc: Doc<Content>,
    id: PaperId,
    papers: Shared<Papers>,
    desk: Shared<Desk>,
    kept: Shared<Kept>,
    prefs: Shared<Prefs>,
    /// That the document is open, once its window is.
    is_open: Option<IsOpen>,

    /// The file as the window took it up last.
    file: Option<FileRef>,
    /// Where that was then: a file keeps its document as it is renamed.
    place: Option<std::path::PathBuf>,
    /// The revision of the text that the colors and the checks are of.
    seen: u64,
    /// The revision of the text that is in the file.
    in_file: u64,
    /// Whether another part of the file is being read, or all of it anew.
    is_reading: bool,
    /// Why that could not be read.
    unread: Option<FileError>,
    /// The encoding that the person said the file has.
    encoding_said: Option<dukui::document::Encoding>,

    /// Whether it holds secrets, or did since it was opened.
    is_secret: bool,
    /// Whether it is a link to a file with the name of one that does.
    leads_to_secret: bool,
    /// Whether AI clients reach it as they reach files in Atlas.
    is_reached: bool,
    /// Whether the person lets them use it though they do not.
    for_clients: bool,
    /// What a client changed since the text was saved.
    by_client: Option<ByClient>,
    /// Whether a client waits for the save that is under way.
    saves_for_client: Option<Saves>,
    /// What clients were told last.
    told: Option<Told>,
    /// The log, while it is followed.
    follow: Option<Follow>,
    /// Whether the person wants it left as it is.
    only_reading: bool,

    kind: Kind,
    /// Whether the person said which kind it is.
    kind_said: bool,
    indent: Indent,
    /// Whether the indentation is the text's own.
    indent_found: bool,
    spaces: bool,
    /// How many steps the text is larger than in Preferences.
    zoom: i32,

    colors: Option<Colors>,
    checks: Checks,
    /// What the file is held to.
    schema: Held,
    /// Whether the person said that the file is not checked.
    unchecked: bool,
    /// Whether the person asked for the check that runs.
    check_asked: bool,
    /// Whether the list of findings shows.
    listing: bool,

    /// What of a Markdown text the window shows.
    sides: Sides,
    /// What of the text showed last.
    showed: Sides,
    /// Its page, while that shows.
    page: Option<Page>,
    /// Whether the page of a long text is being read.
    is_paging: bool,
    /// The first line in view, of the text or of what shows of the page.
    line: usize,
    /// What the person looks for in a page that shows alone.
    looked: Option<Looked>,
    /// How many words a text of prose has, or had before the last edits.
    counted: Option<Counted>,

    selected: Range<usize>,
    /// The range that the editor was last told to select.
    chosen: Option<Range<usize>>,
    /// Whether the person asked why a file of secrets is treated as it is.
    asks_why: bool,
}

impl Editor {
    /// The window of `doc`.
    #[must_use]
    pub fn new(doc: Doc<Content>) -> Editor {
        let papers = Shared::<Papers>::of_app();
        let id = doc.get().number.unwrap_or_else(|| papers.get().number());
        let kind = doc.get().made_as.unwrap_or_default();
        let revision = doc.get().text.revision();
        let kept = Shared::<Kept>::of_app();
        // There is nothing to read in a new document.
        let sides = match kept.get().sides {
            Sides::Page if doc.is_untitled() => Sides::Text,
            sides => sides,
        };
        Editor {
            doc,
            id,
            papers,
            desk: Shared::of_app(),
            kept,
            prefs: Shared::of_app(),
            is_open: None,
            file: None,
            place: None,
            seen: revision,
            in_file: revision,
            is_reading: false,
            unread: None,
            encoding_said: None,
            is_secret: false,
            leads_to_secret: false,
            is_reached: false,
            for_clients: false,
            by_client: None,
            saves_for_client: None,
            told: None,
            follow: None,
            only_reading: false,
            kind,
            kind_said: false,
            indent: kind.indent(),
            indent_found: false,
            spaces: false,
            zoom: 0,
            colors: None,
            checks: Checks::default(),
            schema: Held::None,
            unchecked: false,
            check_asked: false,
            listing: false,
            sides,
            showed: Sides::Text,
            page: None,
            is_paging: false,
            line: 0,
            looked: None,
            counted: None,
            selected: 0..0,
            chosen: None,
            asks_why: false,
        }
    }

    /// The window with its size and its tab.
    #[must_use]
    pub fn window(self) -> Window<Editor> {
        let tabbing = crate::papers::tabbing(&self.prefs.get());
        Window::new(self).tabbing(tabbing).tab_bar().size(SIZE.0, SIZE.1).min_size(LEAST.0, LEAST.1)
    }

    /// The text, as it is now. A copy shares its memory.
    fn text(&self) -> TextDocument {
        self.doc.get().text.clone()
    }

    /// How the file spells the text.
    fn form(&self) -> Form {
        self.doc.get().form
    }

    /// How much of the file is in the text.
    fn part(&self) -> Part {
        // A part is only read, until it is saved as a file of its own.
        match self.doc.get().how.part {
            Part::End | Part::Beginning if !self.doc.is_only_read() => Part::Whole,
            part => part,
        }
    }

    /// Whether there is a text to show.
    fn has_text(&self) -> bool {
        !self.is_reading && self.doc.get().holds == Holds::Text
    }

    /// Whether the text has no file and nothing in it.
    fn is_blank(&self) -> bool {
        self.doc.is_untitled() && self.doc.get().text.is_empty()
    }

    /// Whether all of the text is in the file.
    fn is_saved(&self) -> bool {
        self.doc.state() == DocState::Saved
    }

    /// Whether the text can be edited.
    fn is_editable(&self) -> bool {
        let is_free = !self.only_reading && self.follow.is_none();
        self.has_text() && !self.doc.is_only_read() && is_free
    }

    /// How high the letters are, in logical pixels.
    fn letter_size(&self) -> f32 {
        f32::from(self.prefs.get().size) * STEP.powi(self.zoom)
    }

    /// The text, or what stands in its place.
    fn body(&self) -> Element<EditorCommand> {
        if self.has_text() {
            self.with_unseen(self.sides_shown())
        } else if self.is_reading {
            progress::busy().into_element().center().height(Length::Fill)
        } else {
            spacer().into_element().height(Length::Fill)
        }
    }

    /// Whether the lines have numbers. A settings file of the system's has
    /// them though it is plain text.
    fn has_numbers(&self) -> bool {
        let is_settings = self.doc.get().known.is_some();
        self.kept.get().numbers(self.kind, is_settings)
    }

    fn editor(&self) -> Element<EditorCommand> {
        let prefs = self.prefs.get();
        let kept = self.kept.get();
        let (line, block) = self.kind.comments();
        let has_numbers = self.has_numbers() && self.part() != Part::End;
        let mut editor = code_editor(&self.doc.get().text, EditorCommand::Edit)
            .accessible_name(t!("text-name", name = self.doc.name()))
            .flat()
            .read_only(!self.is_editable())
            .letter_size(self.letter_size())
            .taller_lines(prefs.lines.times())
            .proportional(self.kind.is_prose() && prefs.prose == Letters::Window)
            .line_numbers(has_numbers)
            .wrap(kept.wrap(self.kind))
            .show_spaces(self.spaces)
            .indent(self.indent)
            .comments(line, block)
            .lists(self.kind == Kind::Markdown)
            .chosen(self.chosen.clone())
            .about(Editor::about)
            .on_select(EditorCommand::Selected)
            .on_scroll(EditorCommand::Scrolled);
        if prefs.pairs {
            editor = editor.pairs(self.kind.pairs().iter().copied());
        }
        if self.kind == Kind::Python {
            editor = editor.indents_after(|line| line.trim_end().ends_with(':'));
        }
        if let Some(colors) = &self.colors {
            editor = editor.decorations(colors.shown());
            // Text without numbers has no strip beside it for nothing.
            if has_numbers || colors.has_folds() {
                editor = editor.folds(colors.folds());
            }
        }
        if let Some(marks) = self.client_marks() {
            editor = editor.gutter(marks);
        }
        if let Some(follow) = &self.follow {
            editor = editor.follow_end(follow.at_end, EditorCommand::AtEnd);
        }
        let has_marks = has_numbers || self.checks.counts() != (0, 0);
        if let Some(marks) = self.checks.marks().filter(|_| has_marks) {
            editor = editor.diagnostics(marks);
        }
        // At the window's edge the ring would be cut off, and the cursor shows.
        editor.id(TEXT).own_focus_ring().initial_focus().height(Length::Fill)
    }

    fn command_bar(&self) -> Element<EditorCommand> {
        command_bar![
            submenu(t!("text-menu-file"), Editor::file_menu).keep_visible(),
            submenu(t!("text-menu-edit"), Editor::edit_menu).keep_visible(),
            submenu(t!("text-menu-view"), Editor::view_menu).keep_visible(),
            dukui::menu::separator(),
            item(Standard::Undo).icon_only(),
            item(Standard::Redo).icon_only(),
            item(EditorCommand::Find).icon_only(),
        ]
        .end([
            self.kind.tidies().then(|| item(EditorCommand::Tidy)),
            (self.kind == Kind::Log)
                .then(|| check_item(self.follow.is_some(), EditorCommand::Follow)),
            (self.kind == Kind::Markdown)
                .then(|| radio_items(self.sides(), EditorCommand::ShowSides)),
        ])
        .into_element()
    }
}

impl Component for Editor {
    type Command = EditorCommand;

    fn view(&self) -> Element<EditorCommand> {
        let shown = col![
            self.command_bar(),
            self.bar(),
            self.body(),
            self.listing.then(|| self.findings()),
            self.foot(),
        ]
        .spacing(0.0)
        .dialog(self.sheet());
        // The View menu is made when it opens, so the keys of what it turns
        // on and off are the window's.
        let shown = shown.offer(EditorCommand::Wrap(!self.kept.get().wrap(self.kind)));
        if self.kind == Kind::Markdown {
            shown.offer(EditorCommand::ShowPage(self.sides() == Sides::Text))
        } else {
            shown
        }
    }

    fn start(&self, cx: &mut Cx<Editor>) {
        cx.run_apart(EditorCommand::Opened);
    }

    fn run(&mut self, command: EditorCommand, cx: &mut Cx<Editor>) {
        self.does(command, cx);
        self.keep_place(cx);
        self.keep_page(cx);
        self.keep_words();
        self.look_at_marks();
        self.tell_clients(cx);
    }

    fn command_state(&self, command: &EditorCommand) -> CommandState {
        self.state_of(command)
    }

    fn subscriptions(&self) -> Subscriptions<EditorCommand> {
        let revision = self.doc.get().text.revision();
        subscriptions![
            doc_changes(&self.doc, EditorCommand::Replaced),
            doc_states(&self.doc, EditorCommand::Stands),
            changed_keys(&self.papers, EditorCommand::Papers),
            changes(&self.prefs, EditorCommand::PrefsChanged),
            changes(&self.kept, EditorCommand::PrefsChanged),
            self.follow.as_ref().map(|_| every(LOOK_EVERY, |_| EditorCommand::LookForMore)),
            self.wants_check()
                .then(|| after(CHECK_AFTER, |_| EditorCommand::Check).key(("check", revision))),
            self.wants_words()
                .then(|| after(CHECK_AFTER, |_| EditorCommand::CountWords).key(("words", revision))),
            self.wants_page()
                .then(|| after(CHECK_AFTER, |_| EditorCommand::ReadPage).key(("page", revision))),
            self.checks
                .is_held()
                .then(|| after(REST, |_| EditorCommand::ShowHeld).key(("held", revision))),
        ]
    }

    fn ready(&self) -> bool {
        !self.is_reading
    }
}
