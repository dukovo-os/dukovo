// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Following a log in the window (design section 9): the button in the
//! command bar, the count of the lines that came while the person looked
//! elsewhere, and putting what comes at the end of the text.

use dukui::prelude::*;
use dukui::{Edit, EditKind, stack};

use super::{Editor, EditorCommand};
use crate::follow::{self, Follow, Found, Spot};
use crate::sizes::Part;

impl Editor {
    /// Begins to follow the file, or stops.
    pub(super) fn follow(&mut self, follows: bool, cx: &mut Cx<Editor>) {
        let (form, read) = (self.form(), self.doc.get().bytes_read());
        self.follow = match self.doc.file() {
            Some(file) if follows => Follow::new(&file, read, form),
            _ => None,
        };
        match self.part() {
            // What DukUI reads is all of the file.
            Part::Whole => self.doc.reads_again(self.follow.is_none(), cx),
            // DukUI would ask which part, and the text has what the log held
            // before it began anew.
            Part::All if self.follow.is_none() => self.open_part(Part::All, cx),
            _ => {}
        }
    }

    /// Ends following a file that the document is no longer of, or whose
    /// text was replaced. DukUI reads the document's file again from then on,
    /// but for a part.
    pub(super) fn leave_log(&mut self, cx: &mut Cx<Editor>) {
        if self.follow.take().is_some() && self.part() == Part::Whole {
            self.doc.reads_again(true, cx);
        }
    }

    /// Whether the file can be followed.
    pub(super) fn may_follow(&self) -> CommandState {
        if !self.has_text() || self.doc.is_untitled() {
            CommandState::unavailable(t!("text-no-file"))
        } else if self.part() == Part::Beginning {
            CommandState::unavailable(t!("text-follow-beginning"))
        } else if !self.is_saved() {
            CommandState::unavailable(t!("text-save-first"))
        } else if !follow::can_follow(self.form()) {
            CommandState::unavailable(t!("text-cannot-follow"))
        } else {
            CommandState::available()
        }
    }

    /// Looks whether something was added to the file.
    pub(super) fn look_for_more(&self, cx: &mut Cx<Editor>) {
        if let Some(follow) = &self.follow {
            let from = follow.spot().clone();
            let look = move || {
                let found = follow::look(&from);
                (from, found)
            };
            cx.spawn_blocking(look, EditorCommand::Added).latest("follow");
        }
    }

    /// Puts what was added `from` there on at the end of the text. It is the
    /// file's, so there is nothing to undo or to save.
    pub(super) fn added(
        &mut self,
        from: &Spot,
        found: Result<Found, FileError>,
        cx: &mut Cx<Editor>,
    ) {
        // On a slow disk a look is asked for while the one before still
        // reads, and both find the same.
        let Some(follow) = self.follow.as_mut().filter(|follow| follow.spot() == from) else {
            return;
        };
        let found = match found {
            Ok(found) => found,
            Err(error) => {
                self.leave_log(cx);
                self.unread = Some(error);
                return;
            }
        };
        let added = follow.add(found, &cx.words(&t!("text-log-anew")));
        let read = follow.read();
        if added.is_empty() {
            return;
        }
        let mut text = self.text();
        let end = text.len();
        let mut ranges = Vec::new();
        ranges.extend(follow::oldest(&text).map(|oldest| (oldest, String::new())));
        ranges.push((end..end, added));
        if text.apply(Edit::new(ranges, EditKind::Replace, true)).is_ok() {
            let grown = self.doc.get().clone().grown(text, read);
            self.doc.reread(grown.loaded(), cx);
        }
    }

    /// The person looks at the end of the log, or no more.
    pub(super) fn at_end(&mut self, is_at_end: bool) {
        if let Some(follow) = &mut self.follow {
            follow.at_end = is_at_end;
            if is_at_end {
                follow.unseen = 0;
            }
        }
    }

    /// The text with a button over its end that says how many lines came.
    pub(super) fn with_unseen(&self, editor: Element<EditorCommand>) -> Element<EditorCommand> {
        let Some(unseen) = self.follow.as_ref().map(|follow| follow.unseen) else { return editor };
        let button = (unseen > 0).then(|| {
            button(EditorCommand::ToEnd)
                .primary()
                .content(text(t!("text-new-lines", count = unseen)).single_line())
                .accessible_name(t!("text-new-lines", count = unseen))
        });
        let over = col![spacer(), button].align(Align::Center).padding(8.0);
        stack![editor, over].height(Length::Fill)
    }
}
