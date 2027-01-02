// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `code_editor(&document, make)`: a `text_editor` with what source code
//! needs (section 14.9 of the design): decorations, diagnostics and what
//! the app says of a word. It is the same widget, with [`Code`] beside what
//! every editor has.

use std::ops::Range;
use std::rc::Rc;

use super::about::{self, AboutSource};
use super::diagnostics::Problems;
use super::folds::Folds;
use super::gutter::{GutterMarks, Signs};
use super::typing::{Comments, Indent, Typing};
use super::{Decorations, Diagnostics, Editor, Look, Merged, text_editor};
use crate::Text;
use crate::command::{Commands, Route, SetsValue, Uses};
use crate::component::Component;
use crate::document::{Edit, TextDocument};
use crate::element::{Act, Element, IntoElement, MadeAt};
use crate::merging::MergeEdit;

/// An editor of source code, as [`code_editor`] makes it.
pub struct CodeEditor<C, G> {
    editor: Editor<C, G>,
    code: Code,
}

/// What a code editor has besides what every editor has.
#[derive(Clone, Default)]
pub(super) struct Code {
    pub(super) problems: Option<Rc<dyn Problems>>,
    pub(super) about: Option<Rc<dyn AboutSource>>,
    pub(super) signs: Option<Rc<dyn Signs>>,
    pub(super) line_numbers: bool,
    pub(super) wrap: bool,
    pub(super) folds: Option<Folds>,
    pub(super) on_scroll: Option<Rc<dyn Fn(usize) -> Act>>,
    pub(super) on_select: Option<Rc<dyn Fn(Range<usize>) -> Act>>,
    pub(super) follow: Option<Follow>,
    pub(super) typing: Typing,
    pub(super) show_spaces: bool,
    /// The merge that the document is the result of.
    pub(super) merged: Option<Merged>,
}

/// Whether the text follows its end, and what tells the app that the person
/// changed it.
#[derive(Clone)]
pub(super) struct Follow {
    pub(super) on: bool,
    pub(super) make: Rc<dyn Fn(bool) -> Act>,
}

/// An editor of source code showing `document`, in the font whose letters
/// are all as wide. Each change sends the command `make` gives for an
/// [`Edit`], as [`text_editor`]'s does.
///
/// # Panics
///
/// As [`text_editor`].
#[track_caller]
pub fn code_editor<C, G>(document: &TextDocument, make: impl Fn(Edit) -> G) -> CodeEditor<C, G>
where
    G: Commands + SetsValue<Edit>,
{
    CodeEditor { editor: text_editor(document, make).mono(), code: Code::default() }
}

impl<C, G: Commands> CodeEditor<C, G> {
    /// Names the editor for the screen reader and a form's label, as
    /// [`Editor::accessible_name`].
    #[must_use]
    pub fn accessible_name(mut self, name: impl Into<Text>) -> CodeEditor<C, G> {
        self.editor = self.editor.accessible_name(name);
        self
    }

    /// Shows the document for reading, as [`Editor::read_only`].
    #[must_use]
    pub fn read_only(mut self, read_only: bool) -> CodeEditor<C, G> {
        self.editor = self.editor.read_only(read_only);
        self
    }

    /// Selects these bytes and brings them into sight each time they are
    /// others than before, as [`Editor::chosen`].
    #[must_use]
    pub fn chosen(mut self, range: Option<Range<usize>>) -> CodeEditor<C, G> {
        self.editor = self.editor.chosen(range);
        self
    }

    /// Shows the text with no box around it, as [`Editor::flat`].
    #[must_use]
    pub fn flat(mut self) -> CodeEditor<C, G> {
        self.editor = self.editor.flat();
        self
    }

    /// Shows the text in letters `px` logical pixels high, before the
    /// person's own text size, with the lines and the numbers beside them to
    /// match.
    #[must_use]
    pub fn letter_size(mut self, px: f32) -> CodeEditor<C, G> {
        self.editor.look.size = Some(px);
        self
    }

    /// Shows the text with its lines `times` as high as the font has them,
    /// from 0.8 to 2, for the space between lines that the person reads best
    /// with.
    #[must_use]
    pub fn taller_lines(mut self, times: f32) -> CodeEditor<C, G> {
        self.editor.look.lines = Some(times);
        self
    }

    /// Shows the text in the font of the windows when `proportional`, for
    /// what is read as a letter is and not as code.
    #[must_use]
    pub fn proportional(mut self, proportional: bool) -> CodeEditor<C, G> {
        self.editor.look.mono = !proportional;
        self
    }

    /// Shows ranges of the document as `decorations` say: the colors of
    /// code, what a search found. The component keeps them and makes new
    /// ones when it knows better; until then the editor moves them with
    /// their text through every edit.
    #[must_use]
    pub fn decorations(mut self, decorations: &Decorations) -> CodeEditor<C, G> {
        self.editor.look.decorations = Some(decorations.clone());
        self
    }

    /// Shows what a checker found: a line under each, a card with its words
    /// and its fixes when the person rests on it, and Next Problem (F8) and
    /// Previous Problem (Shift+F8), which go from one to another. The editor
    /// moves them with their text, as [`decorations`](Self::decorations).
    #[must_use]
    pub fn diagnostics(mut self, diagnostics: &Diagnostics<C>) -> CodeEditor<C, G>
    where
        C: Commands,
    {
        self.code.problems = Some(Rc::new(diagnostics.clone()));
        self
    }

    /// Shows what the app says of a word on a card, when the person rests
    /// the pointer on the word, and at the cursor with Show Details.
    ///
    /// `method` is a method of the component whose view holds the editor.
    /// It is given a byte of the document as the editor has it, and answers
    /// from what the component knows, without loading anything.
    #[must_use]
    pub fn about<T, M>(mut self, method: M) -> CodeEditor<C, G>
    where
        T: Component<Command = C>,
        M: Fn(&T, usize) -> Option<Element<C>> + 'static,
        C: 'static,
    {
        self.code.about = Some(about::source(method));
        self
    }
}

impl<C, G> CodeEditor<C, G> {
    /// Says what a level of indentation is, which Tab puts in, Shift+Tab
    /// takes out and Enter goes in by after an opening bracket: four spaces
    /// until told. [`Indent::of`] finds what a document has.
    #[must_use]
    pub fn indent(mut self, indent: Indent) -> CodeEditor<C, G> {
        self.code.typing.indent = indent;
        self
    }

    /// Has Enter also go in a level after a line that `says`, given its text
    /// up to the cursor, as one of Python that ends with a colon.
    #[must_use]
    pub fn indents_after(mut self, says: impl Fn(&str) -> bool + 'static) -> CodeEditor<C, G> {
        self.code.typing.indents_after = Some(Rc::new(says));
        self
    }

    /// Brings the second of a pair as the person types the first, or puts
    /// both around what is selected: brackets, and the quotes of the
    /// document's language, whose two are the same.
    #[must_use]
    pub fn pairs(mut self, pairs: impl IntoIterator<Item = (char, char)>) -> CodeEditor<C, G> {
        self.code.typing.pairs = pairs.into_iter().collect();
        self
    }

    /// Says how the document's language writes a comment, for Toggle
    /// Comment: what starts one to the end of its `line`, and what is around
    /// a `block`, which is used where there is none for a line.
    #[must_use]
    pub fn comments(mut self, line: Option<&str>, block: Option<(&str, &str)>) -> CodeEditor<C, G> {
        self.code.typing.comments = Comments {
            line: line.map(str::to_owned),
            block: block.map(|(open, close)| (open.to_owned(), close.to_owned())),
        };
        self
    }

    /// Has Enter in an item of a Markdown list begin the next, and end the
    /// list in one with nothing in it.
    #[must_use]
    pub fn lists(mut self, lists: bool) -> CodeEditor<C, G> {
        self.code.typing.lists = lists;
        self
    }
}

impl<C: 'static, G: Commands> CodeEditor<C, G> {
    /// Shows each line's number beside it.
    #[must_use]
    pub fn line_numbers(mut self, shown: bool) -> CodeEditor<C, G> {
        self.code.line_numbers = shown;
        self
    }

    /// Shows a sign beside each line that `marks` has one for, with what it
    /// means on a card. A line with a diagnostic shows that one's sign. The
    /// editor moves them with their lines, as
    /// [`decorations`](Self::decorations).
    #[must_use]
    pub fn gutter(mut self, marks: &GutterMarks<C>) -> CodeEditor<C, G>
    where
        C: Commands,
    {
        self.code.signs = Some(Rc::new(marks.clone()));
        self
    }

    /// Wraps the lines at the editor's width, each part of one as far in as
    /// the line is. Without it a long line scrolls across.
    #[must_use]
    pub fn wrap(mut self, wrap: bool) -> CodeEditor<C, G> {
        self.code.wrap = wrap;
        self
    }

    /// Shows a dot in each space and an arrow through each tab. The
    /// characters that do not show at all, as a space of no width or a sign
    /// that turns the order of the letters around, always have a mark, with
    /// their name on a card.
    #[must_use]
    pub fn show_spaces(mut self, show: bool) -> CodeEditor<C, G> {
        self.code.show_spaces = show;
        self
    }

    /// Lets the person fold the parts of the document that `folds` names,
    /// with a marker beside each and with Fold, Unfold, Fold All and Unfold
    /// All. What is folded is the editor's own: it is no edit, and the app
    /// is not told.
    #[must_use]
    pub fn folds(mut self, folds: &Folds) -> CodeEditor<C, G> {
        self.code.folds = Some(folds.clone());
        self
    }

    /// Tells the app which line is the first in view, counted from 0, with
    /// the command `make` gives: as the person scrolls, at most four times
    /// a second, and where they stop.
    #[must_use]
    pub fn on_scroll(mut self, make: impl Fn(usize) -> C + 'static) -> CodeEditor<C, G>
    where
        C: Commands,
    {
        self.code.on_scroll = Some(Rc::new(move |line| Act::new(Rc::new(make(line)), Route::Own)));
        self
    }

    /// Tells the app what is selected with the command `make` gives, for the
    /// line and the column that it shows: the bytes of the document, which
    /// are none, at the cursor, while nothing is. It is told as the editor
    /// opens and after each change, once the edits before it were sent.
    #[must_use]
    pub fn on_select(mut self, make: impl Fn(Range<usize>) -> C + 'static) -> CodeEditor<C, G>
    where
        C: Commands,
    {
        let act = move |range| Act::new(Rc::new(make(range)), Route::Own);
        self.code.on_select = Some(Rc::new(act));
        self
    }

    /// Keeps the document's end in view while it grows, as a log does,
    /// when `follow`. The text holds still once the person scrolls away
    /// from the end, and follows again when they come back to it; the
    /// command `make` gives tells the app of each, which gives `follow`
    /// back.
    #[must_use]
    pub fn follow_end<F>(mut self, follow: bool, make: impl Fn(bool) -> F) -> CodeEditor<C, G>
    where
        C: Uses<F>,
        F: Commands + SetsValue<bool>,
    {
        let command = make(follow);
        let make = move |follow| Act::new(Rc::new(command.clone().with_value(follow)), C::route());
        self.code.follow = Some(Follow { on: follow, make: Rc::new(make) });
        self
    }
}

impl<C, G: Commands> CodeEditor<C, G> {
    /// An editor of the result of a merge, whose command is `command` for each
    /// edit of the draft.
    pub(in crate::controls) fn of_merge(merged: Merged, command: G, made: MadeAt) -> Self {
        let editor = Editor {
            document: merged.draft.text_so_far().clone(),
            command,
            name: None,
            read_only: false,
            chosen: None,
            look: Look { mono: true, ..Look::default() },
            made,
            _commands: std::marker::PhantomData,
        };
        CodeEditor { editor, code: Code { merged: Some(merged), ..Code::default() } }
    }

    /// The element of that editor: what the person types is an edit of the
    /// draft.
    pub(in crate::controls) fn into_merge_element(self) -> Element<C>
    where
        C: Uses<G>,
    {
        let sends = self.code.merged.as_ref().map(|merged| Rc::clone(&merged.sends));
        let Some(sends) = sends else { return Element::empty() };
        self.editor.sending(Some(self.code), Rc::new(move |edit| sends(MergeEdit::typed(edit))))
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<Edit>> IntoElement<C> for CodeEditor<C, G> {
    fn into_element(self) -> Element<C> {
        self.editor.element(Some(self.code))
    }
}
