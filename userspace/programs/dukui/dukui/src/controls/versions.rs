// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `diff_editor(&versions)`: two versions of a text, in one column or side by
//! side, with the lines that came and went marked.
//!
//! It is one widget that draws its lines itself, as a code editor does, and
//! takes its value, a [`Versions`], from the app. What is where is found in
//! steps, each in a file of its own:
//!
//! - `rows` says which lines stand in each row, and knows no window;
//! - `lanes` says what stands where across the view;
//! - `texts` lays out the lines of both sides, and `words` finds the words
//!   that changed in them;
//! - `line` draws one line, for the sides of a merge as well;
//! - `page` puts the rows in view together of all that, once a layout, into
//!   `shown`, which everything after it reads: `paint` and `paint_bars` draw
//!   it, `reader` tells of it, and `pointer` finds what is under a point;
//! - `cursor` and `keys` move through the rows, in view or not;
//! - `anew` makes the rows again and keeps what the person looks at in place;
//! - `find` searches both sides for the find bar, which the code editor has
//!   too (`field/find_bar.rs`), and goes from match to match;
//! - `does` is what a box, a button or a line's number does. The pointer, the
//!   keys and the reader all come to it, so what cannot run is refused once.
//!
//! The heading of a part is words and a command, which the app gives for the
//! parts in view alone, and is drawn here. It is no child element: a text has
//! thousands of parts, and every view would make all of them. Notes between
//! the lines are children, as there are few.
//!
//! The widget keeps where the person is, what they selected and which folds
//! they opened. Which lines are ticked is the app's to keep.
//!
//! When a line is in the wrong row, look at `rows`; when a row is in the wrong
//! place, at `VersionsWidget::fill`; when the view jumps, at `anew`; when a
//! press does nothing, at `VersionsWidget::does`; when a match is counted twice
//! or not at all, at `find`.

mod anew;
mod cursor;
mod does;
mod find;
mod keys;
pub(in crate::controls) mod lanes;
pub(in crate::controls) mod line;
mod page;
mod paint;
mod paint_bars;
mod pointer;
mod reader;
mod rows;
#[cfg(test)]
mod rows_tests;
#[cfg(all(test, feature = "testing"))]
mod tests;
pub(in crate::controls) mod texts;
mod widget;
pub(in crate::controls) mod words;

use std::marker::PhantomData;
use std::ops::Range;
use std::rc::Rc;

use crate::Text;
use crate::command::{Commands, Uses};
use crate::controls::field::Decorations;
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::versions::{Side, VersionLines, VersionPart, Versions};
use crate::widget::{AnyWidget, BuildCx};

use self::widget::VersionsWidget;

/// A view of two versions. Made by [`diff_editor`].
#[must_use = "two versions show only when they are in a view"]
pub struct DiffEditor<C> {
    kind: VersionsKind,
    /// The notes, and the lines that they stand under.
    notes: Vec<Element<C>>,
    under: Vec<(Side, usize)>,
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// The heading of a part: words, and a command beside them when it has one.
#[derive(Clone)]
pub struct PartHeading<C> {
    heading: Heading,
    _commands: PhantomData<fn() -> C>,
}

/// Where the person goes on from the last change or the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PastEnd {
    /// Past the last change: to what comes after this text.
    Next,
    /// Before the first change: to what comes before this text.
    Previous,
}

crate::recording::kept::own_variants!(PastEnd { Next, Previous });

/// Shows two versions of a text side by side, or in one column where there is
/// no room for two.
///
/// Ctrl+F opens a find bar over the lines, as in a
/// [`code_editor`](crate::code_editor), and F3 and Shift+F3 go from match to
/// match in both versions: what is the same in both counts once, and of a
/// change the old lines come before the new ones. "In changes only" leaves out
/// what is the same. A match in lines that are folded away unfolds them, and a
/// large text is searched on a thread of the pool. The app does nothing for it.
///
/// ```
/// use dukui::prelude::*;
/// use dukui::versions::{VersionLines, Versions};
///
/// #[derive(Commands)]
/// enum Review {
///     /// Takes lines in, or leaves them out.
///     #[command(internal)]
///     Take(VersionLines, bool),
/// }
///
/// fn page(versions: &Versions, taken: &VersionLines) -> Element<Review> {
///     diff_editor(versions)
///         .accessible_name(Text::verbatim("What changed"))
///         .ticks(taken, Text::verbatim("taken in"), Review::Take)
///         .into_element()
/// }
/// # fn main() {}
/// ```
#[track_caller]
pub fn diff_editor<C>(versions: &Versions) -> DiffEditor<C> {
    let kind = VersionsKind {
        versions: versions.clone(),
        name: None,
        inline: false,
        wrapped: false,
        whole: false,
        colors: [None, None],
        headings: None,
        ticks: None,
        notes: Rc::new([]),
        on_choose: None,
        past_end: None,
    };
    let made = MadeAt::here();
    DiffEditor { kind, notes: Vec::new(), under: Vec::new(), made, _commands: PhantomData }
}

impl<C> DiffEditor<C> {
    /// Names the view for the screen reader.
    pub fn accessible_name(mut self, name: impl Into<Text>) -> DiffEditor<C> {
        self.kind.name = Some(name.into());
        self
    }

    /// Shows both versions in one column, what went above what came, however
    /// wide the view is.
    pub fn inline(mut self, inline: bool) -> DiffEditor<C> {
        self.kind.inline = inline;
        self
    }

    /// Wraps long lines. Without it, both sides scroll sideways together.
    pub fn wrapped(mut self, wrapped: bool) -> DiffEditor<C> {
        self.kind.wrapped = wrapped;
        self
    }

    /// Shows every line, and folds none that are the same.
    pub fn whole(mut self, whole: bool) -> DiffEditor<C> {
        self.kind.whole = whole;
        self
    }

    /// Colors the code of a side. Decorations of another document than the
    /// one that was compared, or of it before an edit, color nothing.
    pub fn colors(mut self, side: Side, colors: &Decorations) -> DiffEditor<C> {
        self.kind.colors[side as usize] = Some(colors.clone());
        self
    }

    /// Gives each part the heading that `make` makes of it, which also says
    /// how many lines are left out above the part and shows them at a press.
    /// It is asked for the parts in view each time they are laid out, so it
    /// only answers.
    ///
    /// Where a heading's command cannot run, its button is dim and says why.
    /// A text with more than 500 parts has all of these buttons lit, as each
    /// view would ask about every one. The app is asked about such a command
    /// when it is pressed: it does not run, and the person is told why.
    pub fn headings(
        mut self,
        make: impl Fn(&VersionPart) -> PartHeading<C> + 'static,
    ) -> DiffEditor<C> {
        self.kind.headings = Some(Rc::new(move |part| make(part).heading));
        self
    }

    /// Gives each changed line a box, and each part with a heading one for all
    /// of its lines. Those in `lines` are ticked, and the reader says `words`
    /// of them, such as "in the commit".
    ///
    /// A press on a box, a drag over several or Space on the lines that are
    /// selected sends the command that `make` gives for these lines and
    /// whether to tick them, once. The app does it with
    /// [`VersionLines::set`], and the view that follows shows it.
    ///
    /// `make` is also asked with no lines, for a command whose state says
    /// whether the boxes can be pressed.
    pub fn ticks<G>(
        mut self,
        lines: &VersionLines,
        words: impl Into<Text>,
        make: impl Fn(VersionLines, bool) -> G + 'static,
    ) -> DiffEditor<C>
    where
        C: Uses<G>,
        G: Commands,
    {
        let make = move |lines, on| Act::new(Rc::new(make(lines, on)), C::route());
        self.kind.ticks =
            Some(Ticks { lines: lines.clone(), words: words.into(), make: Rc::new(make) });
        self
    }

    /// Shows `note` under line `line` of a side, counted from 0, as wide as
    /// the lines are. Several under one line stand in the order they were
    /// given in. One whose line is folded stands under the fold.
    pub fn note(mut self, side: Side, line: usize, note: impl IntoElement<C>) -> DiffEditor<C> {
        self.under.push((side, line));
        self.notes.push(note.into_element());
        self
    }

    /// Sends the command that `make` gives for a side and the lines of it that
    /// the person chose: with a press on a line's number, a drag over several,
    /// or Enter on the lines that are selected.
    ///
    /// `make` is also asked with the empty range `0..0`, for a command whose
    /// state says whether lines can be chosen.
    pub fn on_choose<G>(mut self, make: impl Fn(Side, Range<usize>) -> G + 'static) -> DiffEditor<C>
    where
        C: Uses<G>,
        G: Commands,
    {
        let make = move |side, lines| Act::new(Rc::new(make(side, lines)), C::route());
        self.kind.on_choose = Some(Rc::new(make));
        self
    }

    /// Sends the command that `make` gives when the person goes on past the
    /// last change, or back from the first. Without it they are told that
    /// there is no other.
    pub fn past_end<G>(mut self, make: impl Fn(PastEnd) -> G + 'static) -> DiffEditor<C>
    where
        C: Uses<G>,
        G: Commands,
    {
        self.kind.past_end = Some(Rc::new(move |end| Act::new(Rc::new(make(end)), C::route())));
        self
    }
}

impl<C> PartHeading<C> {
    /// A heading of the words `words`: what the part is in, such as the
    /// function around it.
    #[must_use]
    pub fn new(words: impl Into<Text>) -> PartHeading<C> {
        let heading = Heading { words: words.into(), act: None };
        PartHeading { heading, _commands: PhantomData }
    }

    /// Shows a button for `command` at the heading's end, with its label.
    #[must_use]
    pub fn command<G>(mut self, command: G) -> PartHeading<C>
    where
        C: Uses<G>,
        G: Commands,
    {
        self.heading.act = Some(Act::new(Rc::new(command), C::route()));
        self
    }
}

impl<C> IntoElement<C> for DiffEditor<C> {
    fn into_element(mut self) -> Element<C> {
        self.kind.notes = self.under.into();
        Element::new(Kind::Widget(Rc::new(self.kind)), self.notes, false).made(self.made)
    }
}

/// The heading of a part, with the commands of the app hidden.
#[derive(Clone)]
struct Heading {
    words: Text,
    act: Option<Act>,
}

/// The lines that are ticked and what ticks them.
#[derive(Clone)]
struct Ticks {
    lines: VersionLines,
    words: Text,
    make: Rc<dyn Fn(VersionLines, bool) -> Act>,
}

/// What makes the headings of the parts in view.
type Headings = Rc<dyn Fn(&VersionPart) -> Heading>;

/// What the lines that a person chose send.
type OnChoose = Rc<dyn Fn(Side, Range<usize>) -> Act>;

#[derive(Clone)]
struct VersionsKind {
    versions: Versions,
    name: Option<Text>,
    inline: bool,
    wrapped: bool,
    whole: bool,
    /// Of the old side and of the new one.
    colors: [Option<Decorations>; 2],
    headings: Option<Headings>,
    ticks: Option<Ticks>,
    /// The lines that the element's children stand under, in their order.
    notes: Rc<[(Side, usize)]>,
    on_choose: Option<OnChoose>,
    past_end: Option<Rc<dyn Fn(PastEnd) -> Act>>,
}

/// The most parts whose headings the app is asked about ahead, as each view
/// asks about all of them. [`DiffEditor::headings`] says what that means for a
/// text with more.
const ASKED_AHEAD: usize = 500;

impl VersionsKind {
    /// What a tick would send: whether lines can be ticked at all is asked
    /// with none.
    fn tick_act(&self) -> Option<Act> {
        self.ticks.as_ref().map(|ticks| (ticks.make)(VersionLines::new(), true))
    }

    /// What chosen lines would send.
    fn choose_act(&self) -> Option<Act> {
        self.on_choose.as_ref().map(|make| make(Side::New, 0..0))
    }

    /// What going on past `end` would send.
    fn past_end_act(&self, end: PastEnd) -> Option<Act> {
        self.past_end.as_ref().map(|make| make(end))
    }
}

impl ElementKind for VersionsKind {
    fn name(&self) -> &'static str {
        "diff_editor"
    }

    fn sends(&self) -> Vec<Act> {
        let past = [PastEnd::Previous, PastEnd::Next].map(|end| self.past_end_act(end));
        let own = [self.tick_act(), self.choose_act()].into_iter().chain(past).flatten();
        let parts = self.versions.parts();
        let few = if parts.len() <= ASKED_AHEAD { parts } else { &[] };
        let headings = self.headings.iter().flat_map(|make| few.iter().map(|part| make(part).act));
        own.chain(headings.flatten()).collect()
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(VersionsWidget::new(self.clone(), cx.env))
    }
}
