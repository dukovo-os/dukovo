// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of the text in view and what can be folded in it (design
//! section 5), as `dukui-code` finds them outside this program.
//!
//! The window tells [`Colors::changed`] of each edit and
//! [`Colors::show`] of each scroll. A parser answers late and on a thread of
//! its own, which then sends the window
//! [`Colored`](crate::window::EditorCommand::Colored). Text that stays plain
//! has its reason in [`Colors::is_large`] or in the log of coded(8).

use dukui::prelude::*;
use dukui::{Sender, TextDocument};
use dukui_code::{Highlighter, Language, Plain, State, Token as Code};

use crate::kinds::Kind;
use crate::window::EditorCommand;

/// How many lines are colored before the first that shows and after it: more
/// than a tall screen has, so that a small scroll shows no plain line.
const BEFORE: usize = 100;
const AFTER: usize = 300;

/// The most bytes that are colored at a time, for a text of very long lines.
const MOST: usize = 256 * 1024;

/// The colors of one window's text.
pub struct Colors {
    reader: Option<Highlighter>,
    /// The first line that shows.
    line: usize,
    shown: Decorations,
    folds: Folds,
    has_folds: bool,
}

impl Colors {
    /// The colors of `text`, a file of `kind`. Answers wake `window`.
    #[must_use]
    pub fn new(kind: Kind, text: &TextDocument, window: &Sender<EditorCommand>) -> Colors {
        let window = window.clone();
        let reader = kind.language().map(|language| {
            highlighter(language, text)
                // A window that is closed has no colors to show.
                .on_answer(move || {
                    window.send(EditorCommand::Colored);
                })
        });
        let mut colors = Colors {
            reader,
            line: 0,
            shown: Decorations::new(text, []),
            folds: Folds::new(text, []),
            has_folds: false,
        };
        colors.look(text);
        colors
    }

    /// What the editor draws.
    #[must_use]
    pub fn shown(&self) -> &Decorations {
        &self.shown
    }

    /// What folds.
    #[must_use]
    pub fn folds(&self) -> &Folds {
        &self.folds
    }

    /// Whether anything folds.
    #[must_use]
    pub fn has_folds(&self) -> bool {
        self.has_folds
    }

    /// The text was edited.
    pub fn changed(&mut self, text: &TextDocument) {
        if let Some(reader) = &self.reader {
            reader.changed(text);
        }
    }

    /// `line` is the first that shows.
    pub fn show(&mut self, line: usize, text: &TextDocument) {
        self.line = line;
        self.look(text);
    }

    /// Asks for what is known.
    pub fn look(&mut self, text: &TextDocument) {
        let Some(reader) = &self.reader else { return };
        let start = text.line_start(self.line.saturating_sub(BEFORE));
        let mut end = text.line_start(self.line + AFTER).min(start + MOST);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let spans = reader.spans(start..end).into_iter();
        let spans =
            spans.filter_map(|span| Some(Decoration::new(span.range).color(token(span.token)?)));
        self.shown = Decorations::new(text, spans);
        let folds = reader.folds();
        self.has_folds = !folds.is_empty();
        self.folds = Folds::new(text, folds);
    }

    /// Whether the text is plain because it is large.
    #[must_use]
    pub fn is_large(&self) -> bool {
        self.reader.as_ref().is_some_and(|reader| reader.state() == State::Plain(Plain::Large))
    }

    /// Colors the text though it is large.
    pub fn color_large(&mut self, text: &TextDocument) {
        if let Some(reader) = &self.reader {
            reader.color_large();
        }
        self.look(text);
    }
}

/// The colors of `text`, from a parser of coded(8).
#[cfg(not(test))]
fn highlighter(language: Language, text: &TextDocument) -> Highlighter {
    Highlighter::new(language, text)
}

/// The same without a coded: the computer's own would color the tests'
/// pictures on Dukovo, and nowhere else.
#[cfg(test)]
fn highlighter(language: Language, text: &TextDocument) -> Highlighter {
    use std::path::Path;
    use std::sync::LazyLock;

    use dukui_code::Service;

    static NONE: LazyLock<Service> = LazyLock::new(|| Service::at(Path::new("/nowhere/coded")));
    NONE.highlighter(language, text)
}

/// The theme's color for a part of code. What holds others together, such as
/// commas, is as the text is.
fn token(code: Code) -> Option<Token> {
    Some(match code {
        Code::Comment | Code::Struck | Code::Time | Code::Debug => Token::Muted,
        Code::String | Code::Code | Code::Added | Code::Info => Token::Ok,
        Code::Escape | Code::Number | Code::Constant | Code::Directive | Code::Warning => {
            Token::Warn
        }
        Code::Removed | Code::Error => Token::Bad,
        Code::Key | Code::Keyword | Code::Type | Code::Function => Token::Link,
        Code::Link | Code::Address => Token::Link,
        Code::Heading | Code::Strong | Code::Emphasis => Token::Category,
        _ => return None,
    })
}
