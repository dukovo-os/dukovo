// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Taking up the text of a file, and reading the file in the way that the
//! person says (design sections 5, 6 and 9).
//!
//! DukUI reads a file as its window opens and when another program changed
//! it. What the person asks for here, such as another encoding, is read on
//! the blocking pool and given to the document ([`Doc::reread`]), and comes
//! back as [`EditorCommand::Replaced`].

use dukui::document::Encoding;
use dukui::prelude::*;
use dukui::{DocChange, Edit, EditKind};
use file_kit::asked;
use file_kit::menus::Does;
use text_checks::NotTidied;

use super::clients::Reach;
use super::{Editor, EditorCommand};
use crate::colors::Colors;
use crate::content::{Content, Holds};
use crate::file::{self, How};
use crate::kinds::Kind;
use crate::papers::PaperCommand;
use crate::secrets;
use crate::sizes::Part;

impl Editor {
    /// The window is open: takes up its document.
    pub(super) fn opened(&mut self, cx: &mut Cx<Editor>) {
        if self.is_blank() {
            self.bring_back(cx);
        }
        self.is_open = Some(self.papers.get().is_open(self.id));
        self.file = self.doc.file();
        self.place = self.file.as_ref().map(FileRef::place);
        self.tell(cx);
        self.look_anew(cx);
        // The window was there before its document was read. A page that asks
        // which part to read stands without a text.
        if self.has_text() {
            cx.focus(self.main_part());
        }
    }

    /// Opens what was open when the editor was closed, in the first window
    /// of a start without a file.
    fn bring_back(&self, cx: &mut Cx<Editor>) {
        let last = self.papers.get().open_last();
        if last.is_empty() || !self.prefs.get().brings_back {
            return;
        }
        let found =
            move || last.iter().filter_map(|token| token.open_blocking().ok()).collect::<Vec<_>>();
        cx.spawn_blocking(found, EditorCommand::BringBack);
    }

    /// Tells the others which file this window shows.
    pub(super) fn tell(&self, cx: &mut Cx<Editor>) {
        cx.send(&self.papers, PaperCommand::Shows(self.id, self.file.clone()));
    }

    /// Something else than this window changed the document.
    pub(super) fn replaced(&mut self, change: DocChange, cx: &mut Cx<Editor>) {
        match change {
            DocChange::Checked => {
                let mistakes = self.doc.mistakes();
                self.checks.program_says(&mistakes, &self.doc.get().text);
                return self.answers_client(cx);
            }
            DocChange::ToLine(line) => return self.goes_to_line(line, cx),
            DocChange::Reloaded => {
                self.unread = None;
                if let Some(encoding) = self.encoding_said {
                    self.read_again(encoding, cx);
                }
            }
            _ => {}
        }
        let was_reading = std::mem::take(&mut self.is_reading);
        let is_edited = self.doc.get().text.edits_since(self.seen).is_some();
        if is_edited && !was_reading {
            self.text_changed();
        } else {
            self.leave_log(cx);
            self.by_client = None;
            self.look_anew(cx);
        }
        if was_reading && self.has_text() {
            cx.focus(self.main_part());
            if self.part() == Part::End {
                self.follow(true, cx);
            }
        }
    }

    /// Shows the line with the number `line`, from 1.
    pub(super) fn goes_to_line(&mut self, line: u32, cx: &mut Cx<Editor>) {
        let line = usize::try_from(line).unwrap_or(usize::MAX).saturating_sub(1);
        let text = self.text();
        let start = text.line_start(line.min(text.lines().len()));
        self.reveal(start..start, cx);
    }

    /// Finds the kind, the indentation, the colors and the mistakes of a
    /// text that is another one, or that has another file.
    pub(super) fn look_anew(&mut self, cx: &mut Cx<Editor>) {
        self.is_secret = false;
        self.leads_to_secret = false;
        self.is_reached = false;
        if let Some(file) = &self.file {
            let place = file.place();
            let reached = self.papers.get().system.reached;
            let look = move || {
                // A link has a name of its own.
                let is_secret = place.canonicalize().is_ok_and(|file| secrets::is_named(&file));
                Reach { is_reached: reached(&place), is_secret }
            };
            cx.spawn_blocking(look, EditorCommand::Reached).latest("reached");
        }
        self.unchecked =
            self.file.as_ref().is_some_and(|file| self.kept.get().said(file).unchecked);
        let said = self.doc.get().said_kind();
        let made_as = self.doc.get().made_as.filter(|_| self.file.is_none());
        self.takes_kind(said.or(made_as), cx);
    }

    /// Has the text be of the kind that the person said, or of the one that
    /// is found, and brings what goes with it.
    fn takes_kind(&mut self, said: Option<Kind>, cx: &mut Cx<Editor>) {
        self.kind_said = said.is_some();
        self.kind = said.unwrap_or_else(|| self.doc.get().found_kind());
        self.find_indent();
        self.color(cx);
        self.checks.clear();
        self.find_schema(cx);
    }

    /// Has the text colored as its kind is.
    pub(super) fn color(&mut self, cx: &mut Cx<Editor>) {
        let text = self.text();
        self.seen = text.revision();
        self.colors = Some(Colors::new(self.kind, &text, &cx.sender()));
    }

    /// Has the file be of `kind`, or of the one that is found, and
    /// remembers it.
    pub(super) fn say_kind(&mut self, kind: Option<Kind>, cx: &mut Cx<Editor>) {
        if let Some(file) = &self.file {
            let said = crate::kept::Said { kind, ..self.kept.get().said(file) };
            cx.send(&self.kept, crate::kept::KeptCommand::Said(said));
        }
        self.takes_kind(kind, cx);
    }

    /// Reads the file as `encoding` says its letters are.
    pub(super) fn read_again(&mut self, encoding: Encoding, cx: &mut Cx<Editor>) {
        self.encoding_said = Some(encoding);
        let how = self.doc.get().how;
        self.read(How { encoding: Some(encoding), ..how }, cx);
    }

    /// Shows a file that is no text, for reading.
    pub(super) fn open_anyway(&mut self, cx: &mut Cx<Editor>) {
        let how = self.doc.get().how;
        self.read(How { anyway: true, ..how }, cx);
    }

    /// Reads `part` of a file that is huge.
    pub(super) fn open_part(&mut self, part: Part, cx: &mut Cx<Editor>) {
        let how = self.doc.get().how;
        self.read(How { part, ..how }, cx);
    }

    /// Reads the file. A later read of the window's ends an earlier one.
    fn read(&mut self, how: How, cx: &mut Cx<Editor>) {
        if let Some(file) = self.doc.file() {
            self.is_reading = true;
            self.unread = None;
            cx.spawn_blocking(move || file::read(&file, how), EditorCommand::Came).latest("read");
        }
    }

    /// Has the document be what was read.
    pub(super) fn came(&mut self, read: Result<Content, FileError>, cx: &mut Cx<Editor>) {
        match read {
            Ok(content) => {
                let is_whole = content.how.part == Part::Whole;
                // An answer to a question is no step to undo.
                let was_asked = self.doc.get().holds != Holds::Text;
                if was_asked {
                    self.doc.reads_again(false, cx);
                }
                // It is the same document.
                let number = self.doc.get().number;
                self.doc.reread(content.numbered(number).loaded(), cx);
                if !is_whole {
                    // DukUI would ask again which part is to be read.
                    self.doc.reads_again(false, cx);
                } else if was_asked {
                    self.doc.reads_again(true, cx);
                }
            }
            Err(error) => {
                self.is_reading = false;
                self.unread = Some(error);
            }
        }
    }

    /// Opens the text, tidied up, as an untitled one.
    pub(super) fn tidy_in_new_tab(&self, cx: &mut Cx<Editor>) {
        let tidied = || {
            let mut text = self.text();
            let edits = self.tidying(0..0)?;
            text.apply(Edit::new(edits, EditKind::Replace, true))
                .map_err(|_| NotTidied::TooDeep)?;
            Ok::<_, NotTidied>(text)
        };
        match tidied() {
            Ok(text) => cx.new_document_with(Content::made(text, self.kind)),
            Err(why) => Editor::not_tidied(&why, cx),
        }
    }

    /// Has Atlas do `does` with the file, in a window of its own.
    pub(super) fn ask_atlas(&self, does: &Does, cx: &mut Cx<Editor>) {
        let path = self.file.as_ref().map(|file| file.place().to_string_lossy().into_owned());
        let link = path.and_then(|path| asked::link(does, &[path]));
        if let Some(link) = link.and_then(|link| link.parse::<Url>().ok()) {
            cx.open_url(&link);
        }
    }

    /// Whether the text is the file's, so that reading it again loses
    /// nothing.
    pub(super) fn may_read_again(&self) -> CommandState {
        if self.file.is_none() {
            CommandState::unavailable(t!("text-no-file"))
        } else if !self.is_saved() {
            CommandState::unavailable(t!("text-save-first"))
        } else if self.is_unicode() {
            CommandState::unavailable(t!("text-is-unicode"))
        } else {
            CommandState::available()
        }
    }
}
