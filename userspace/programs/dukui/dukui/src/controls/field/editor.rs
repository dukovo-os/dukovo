// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `text_editor(&document, make)`: the control for text that may grow
//! past what a string should carry (section 14.6 of the design). It shows
//! a [`TextDocument`] and sends each change as an [`Edit`], which the app
//! applies to its document.
//!
//! The editor keeps a copy of the document, which shares its text, and
//! makes its own edits to it as they are sent, so what the person typed
//! shows before the app has run the command. When the app gives it a
//! document it did not make, the document says how it got there:
//!
//! * the edits since the revision the editor showed are its own, which
//!   the cursors already stand after;
//! * an undo's or a redo's, which are the inverses the editor knows of
//!   its own edits, one after another, and put the cursor on the text they
//!   bring back;
//! * any other, which each cursor is moved through, as the text moves;
//! * or none at all, for a document made afresh, which keeps each cursor
//!   on its line and column.
//!
//! A document at the revision the editor showed while edits it sent are
//! still to come back refused them: the editor shows the document as it
//! is, and its cursors keep their lines and columns.
//!
//! The text is laid out in one piece for each paragraph that holds a
//! cursor or shows, and a screen above and below; the rest are taken to be
//! a line each until they come into view (`Stacked`), so a key costs the
//! same in a document of millions of lines as in a short one.

mod about;
mod bars;
mod code;
mod commands;
mod decorations;
mod diagnostics;
mod drawing;
mod find;
mod folds;
mod follow;
mod gutter;
mod hidden;
mod marks;
mod merged;
mod tips;
mod tracked;
mod typing;
mod widget;

use std::ops::Range;
use std::rc::Rc;

use dukui_text::TextStyle;

use crate::Text;
use crate::command::{Commands, SetsValue, Uses};
use crate::document::{Edit, TextDocument};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::style::Token;
use crate::widget::{AnyWidget, BuildCx};

pub(crate) use about::AboutAsk;
pub use code::{CodeEditor, code_editor};
pub use decorations::{Decoration, Decorations, Severity};
pub use diagnostics::{Diagnostic, Diagnostics};
pub use folds::Folds;
pub use gutter::{GutterMark, GutterMarks};
pub(in crate::controls) use hidden::{hidden_in, paint_mark, stand_ins};
#[cfg(all(test, feature = "testing"))]
pub(super) use marks::LOOKED_AT;
pub(in crate::controls) use merged::Merged;
pub use typing::Indent;

use code::Code;
use widget::EditorWidget;

/// An editor of the document the view gives it, whose changes send the
/// command `make` gives for each [`Edit`].
pub struct Editor<C, G> {
    document: TextDocument,
    command: G,
    name: Option<Text>,
    read_only: bool,
    chosen: Option<Range<usize>>,
    look: Look,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: std::marker::PhantomData<fn() -> C>,
}

/// How an editor shows its text.
#[derive(Clone, Debug, Default, PartialEq)]
struct Look {
    /// In the font whose letters are all as wide.
    mono: bool,
    /// The height of the letters in logical pixels, where it is not the
    /// font's own.
    size: Option<f32>,
    /// How many times the font's own the lines are high, where it is not once.
    lines: Option<f32>,
    /// With no box around it.
    flat: bool,
    /// What parts of the text look like.
    decorations: Option<Decorations>,
}

impl Look {
    /// What the size of the text depends on.
    fn letters(&self) -> (bool, Option<f32>, Option<f32>) {
        (self.mono, self.size, self.lines)
    }

    fn style(&self) -> TextStyle {
        let style = if self.mono { TextStyle::mono() } else { TextStyle::body() };
        let style = match self.size {
            Some(px) => style.size(px),
            None => style,
        };
        match self.lines {
            Some(times) => style.taller_lines(times),
            None => style,
        }
    }
}

/// Shows an editor of `document`. Each change sends the command `make` gives for each [`Edit`]. The
/// app applies it with [`TextDocument::apply`] and records the edit it gives back with `cx.undo`.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, and when the view shows the editor without
/// [`accessible_name`](Editor::accessible_name), naming the command.
#[track_caller]
pub fn text_editor<C, G>(document: &TextDocument, make: impl Fn(Edit) -> G) -> Editor<C, G>
where
    G: Commands + SetsValue<Edit>,
{
    let probe = Edit::replace(0..0, "");
    let command = make(probe.clone());
    debug_assert!(
        command.clone().with_value(Edit::replace(0..0, "x")) == make(Edit::replace(0..0, "x")),
        "the `make` of the editor for {command:?} does more than place its argument in the \
         command's value field: it must make the same command for either edit"
    );
    Editor {
        document: document.clone(),
        command,
        name: None,
        read_only: false,
        chosen: None,
        look: Look::default(),
        made: MadeAt::here(),
        _commands: std::marker::PhantomData,
    }
}

impl<C, G: Commands> Editor<C, G> {
    /// Names the editor for the screen reader and a form's label: an
    /// editor's command is internal and has no label of its own.
    #[must_use]
    pub fn accessible_name(mut self, name: impl Into<Text>) -> Editor<C, G> {
        self.name = Some(name.into());
        self
    }

    /// Shows the document for reading: the person can move the cursor,
    /// select, copy and find, and nothing they type changes it. An editor
    /// that is not read-only and whose command cannot run is dimmed instead,
    /// and takes no focus.
    #[must_use]
    pub fn read_only(mut self, read_only: bool) -> Editor<C, G> {
        self.read_only = read_only;
        self
    }

    /// Selects these bytes of the document and brings them into sight each
    /// time they are others than before, as the next place that a search in
    /// the text found. The person's own selection stands until then.
    #[must_use]
    pub fn chosen(mut self, range: Option<Range<usize>>) -> Editor<C, G> {
        self.chosen = range;
        self
    }

    /// Shows the text in the font whose letters are all as wide, as code is
    /// read.
    #[must_use]
    pub fn mono(mut self) -> Editor<C, G> {
        self.look.mono = true;
        self
    }

    /// Shows the text with no box around it, where it is all that a window
    /// has.
    #[must_use]
    pub fn flat(mut self) -> Editor<C, G> {
        self.look.flat = true;
        self
    }

    /// Shows each of `parts`, byte ranges of the document, in the color
    /// beside it: what a part of code is, say.
    #[must_use]
    pub fn colored(
        mut self,
        parts: impl IntoIterator<Item = (Range<usize>, Token)>,
    ) -> Editor<C, G> {
        let colored = |(range, token)| Decoration::new(range).color(token);
        let parts = parts.into_iter().map(colored);
        self.look.decorations = Some(Decorations::new(&self.document, parts));
        self
    }

    /// The element, a code editor when it has `code`.
    fn element(self, code: Option<Code>) -> Element<C>
    where
        C: Uses<G>,
        G: SetsValue<Edit>,
    {
        let (route, command) = (C::route(), self.command.clone());
        let send = move |edit: Edit| Act::new(Rc::new(command.clone().with_value(edit)), route);
        self.sending(code, Rc::new(send))
    }

    /// The element of an editor whose edits `send` makes the commands of.
    fn sending(self, code: Option<Code>, send: Rc<dyn Fn(Edit) -> Act>) -> Element<C>
    where
        C: Uses<G>,
    {
        let made = self.made;
        debug_assert!(
            self.name.is_some(),
            "the editor for {:?} has no accessible name: its command is internal and has no \
             label, so give it `.accessible_name(..)`",
            self.command
        );
        let shown = Act::new(Rc::new(self.command), C::route());
        let kind = EditorKind {
            document: self.document,
            shown,
            send,
            name: self.name,
            read_only: self.read_only,
            chosen: self.chosen,
            look: self.look,
            code,
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(made)
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<Edit>> IntoElement<C> for Editor<C, G> {
    fn into_element(self) -> Element<C> {
        self.element(None)
    }
}

#[derive(Clone)]
struct EditorKind {
    document: TextDocument,
    /// The command made for an empty edit: it is the editor's command.
    shown: Act,
    /// The command for an edit.
    send: Rc<dyn Fn(Edit) -> Act>,
    name: Option<Text>,
    read_only: bool,
    chosen: Option<Range<usize>>,
    look: Look,
    /// What a code editor has besides.
    code: Option<Code>,
}

impl ElementKind for EditorKind {
    fn name(&self) -> &'static str {
        if self.code.is_some() { "code_editor" } else { "text_editor" }
    }

    fn form_label(&self) -> Option<Text> {
        self.name.clone()
    }

    /// The command made for what shows, which the window asks whether it can
    /// run. A text that is only read sends none, and is not locked where its
    /// edits are: the person still selects, copies and finds in it.
    fn command(&self) -> Option<&Act> {
        (!self.read_only).then_some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(EditorWidget::new(self.clone(), cx.env))
    }
}
