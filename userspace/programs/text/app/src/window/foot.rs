// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The foot of the window (design section 3): how the checks stand and
//! whether the text is saved, then where the cursor is and how the file is
//! written, each a button with a menu. Where there is little room, those at
//! the end go into a menu of their own.

use dukui::Choices;
use dukui::document::LineEnding;
use dukui::menu::submenu;
use dukui::prelude::*;
use dukui::{command_bar, status_bar};

use super::{Editor, EditorCommand};
use crate::checks::State;
use crate::file::encoding_name;
use crate::kinds::Kind;
use crate::page::Sides;
use crate::schemas::Held;

impl Editor {
    /// The foot.
    pub(super) fn foot(&self) -> Element<EditorCommand> {
        if !self.has_text() {
            return Element::empty();
        }
        status_bar![
            // Where there is little room, the menus at the end go first.
            self.stand().map(|stand| stand.shrink_priority(1)),
            self.saved_words()
                .map(|words| { text(words).color(Token::Muted).single_line().shrink_priority(1) }),
            self.words().map(|words| {
                let words = t!("text-words", count = words);
                text(words).color(Token::Muted).single_line().shrink_priority(1)
            }),
            self.client_words().map(|words| words.shrink_priority(1)),
            spacer(),
            // The page alone has no cursor.
            (self.sides() != Sides::Page).then(|| {
                let position = text(self.position()).single_line();
                button(EditorCommand::GoToLine).flat().content(position).shrink_priority(1)
            }),
            command_bar![
                submenu(self.kind_words(), Editor::kind_menu),
                submenu(encoding_name(self.form().encoding), Editor::encoding_menu),
                submenu(self.ending_words(), Editor::ending_menu),
                submenu(self.indent_words(), Editor::indent_menu),
            ]
            .inline(),
        ]
    }

    /// How the checks stand, for a kind that has any, or that the file is
    /// followed.
    fn stand(&self) -> Option<Element<EditorCommand>> {
        if self.follow.is_some() {
            let words = row![
                dukui::icon::decorative("dialog-success"),
                text(t!("text-following")).single_line()
            ];
            let words = words.spacing(Space::Tight).align(Align::Center);
            return Some(button(EditorCommand::Follow(false)).flat().content(words).into_element());
        }
        let (mistakes, others) = self.checks.counts();
        let is_checked = self.checks.state() == State::Done && self.kind.has_checks();
        if !is_checked && mistakes + others == 0 {
            return None;
        }
        let (sign, words) = match (mistakes, others) {
            (0, 0) => ("dialog-success", t!("text-stands-well")),
            (0, others) => ("dialog-warning", t!("text-stands-advice", count = others)),
            (mistakes, 0) => ("dialog-error", t!("text-stands-mistakes", count = mistakes)),
            (mistakes, others) => {
                ("dialog-error", t!("text-stands-both", mistakes = mistakes, others = others))
            }
        };
        let words = row![dukui::icon::decorative(sign), text(words).single_line()];
        let words = words.spacing(Space::Tight).align(Align::Center);
        Some(
            button(EditorCommand::Listing(!self.listing))
                .flat()
                .expanded(self.listing)
                .content(words)
                .into_element(),
        )
    }

    /// How many words a text of prose has, where there are any.
    fn words(&self) -> Option<usize> {
        self.counted.map(|counted| counted.words).filter(|words| *words > 0)
    }

    fn saved_words(&self) -> Option<Text> {
        Some(match self.doc.state() {
            DocState::Saving => t!("text-saving"),
            _ if !self.is_editable() => t!("text-only-reading"),
            DocState::Saved if self.doc.begins_file() => t!("text-new-file"),
            DocState::Saved if self.doc.is_untitled() => return None,
            DocState::Saved => t!("text-saved"),
            DocState::Edited if self.doc.saves_itself() && !self.doc.is_untitled() => {
                t!("text-saves-itself")
            }
            _ => t!("text-not-saved"),
        })
    }

    /// The line and the letter the cursor is at, or how much is selected.
    fn position(&self) -> Text {
        let text = self.text();
        let end = self.selected.end.min(text.len());
        let start = self.selected.start.min(end);
        if start < end {
            // What is long is not counted letter by letter with each key.
            let lines = text.line_of(end) - text.line_of(start) + 1;
            return if lines == 1 {
                t!("text-selected", count = text.slice(start..end).chars().count())
            } else {
                t!("text-selected-lines", count = lines)
            };
        }
        let line = text.line_of(end);
        let before = text.slice(text.line_start(line)..end).chars().count();
        t!("text-position", line = line + 1, column = before + 1)
    }

    /// The kind, as the foot and its menu say it.
    pub(super) fn kind_words(&self) -> Text {
        let (kind, kind_is_plain) = (self.kind.label(), self.kind == Kind::Text);
        let content = self.doc.get();
        match (&self.schema, &content.known) {
            (Held::To(_, name), None) => t!("text-kind-of", kind = kind, name = name.clone()),
            (_, Some(known)) if known.kind == self.kind => match &known.name {
                // Its colors are those of plain text, which says nothing.
                Some(name) if kind_is_plain => name.clone(),
                Some(name) => t!("text-kind-of", kind = kind, name = name.clone()),
                None => kind,
            },
            _ => kind,
        }
    }

    fn ending_words(&self) -> Text {
        match self.form().ending {
            LineEnding::CrLf => t!("text-ending-crlf"),
            LineEnding::Cr => t!("text-ending-cr"),
            LineEnding::Mixed => t!("text-ending-mixed"),
            _ => t!("text-ending-lf"),
        }
    }

    fn indent_words(&self) -> Text {
        match self.indent {
            Indent::Spaces(count) => t!("text-indent-spaces", count = count),
            Indent::Tabs => t!("text-indent-tabs"),
        }
    }
}
