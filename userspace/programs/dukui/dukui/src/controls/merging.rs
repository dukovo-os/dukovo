// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `merge_editor(&draft, make)`: what two sides made of a text, and the result
//! that the person makes of them.
//!
//! It is put together from four parts, which all show one
//! [`MergeDraft`] and change it in one way, by the [`MergeEdit`]s that `make`
//! makes commands of:
//!
//! - `sides`, a widget of its own, draws the lines of both sides and scrolls
//!   them as one;
//! - `answers` is a row of buttons for the place that the person is at;
//! - `result` is the words above the result, and the result is a code editor
//!   ([`CodeEditor`]) that `field/editor/merged.rs` taught to show bars between
//!   the lines and who a line is from;
//! - `frame` is around all of them: the keys that answer and go on, and what the
//!   reader is told of a change.
//!
//! No part keeps anything of the merge. Where the person is, which lines are
//! ticked and whether the text from before is open is in the draft, so a part
//! never has to tell another. Only how far the text is scrolled is the widgets'
//! own, and `link` carries that between the two.
//!
//! `words` has the sentences that several parts say, and `sign` the signs and
//! the colors of the sides.
//!
//! When the sides and the result show other lines, look at `link`; when an
//! answer does something else than it says, at the draft
//! ([`crate::merging`]), which the view only shows.

mod answers;
mod frame;
pub(in crate::controls) mod link;
mod result;
mod sides;
pub(in crate::controls) mod sign;
#[cfg(all(test, feature = "testing"))]
mod tests;
pub(in crate::controls) mod words;

use std::rc::Rc;

pub(in crate::controls) use self::answers::offers_change;
use self::answers::{Make, answers};
use self::frame::{FrameKind, GoesOn, stop};
use self::link::Link;
use self::result::{Ends, over_result, was_before};
use self::sides::SidesKind;
use self::words::Names;
use super::field::{CodeEditor, Decorations, Merged};
use super::{PastEnd, divider};
use crate::command::{Commands, Uses};
use crate::element::{Act, Element, IntoElement, Kind, MadeAt};
use crate::layout::Length;
use crate::merging::{MergeDraft, MergeEdit, Side};
use crate::{Text, col, pane, split, text};

/// What makes the act of an edit, with the commands of the app hidden.
pub(in crate::controls) type Sends = Rc<dyn Fn(MergeEdit) -> Act>;

/// What an app does to the editor of the result.
type Dress<C, G> = Box<dyn FnOnce(CodeEditor<C, G>) -> CodeEditor<C, G>>;

/// The least that the sides are high with what stands between them and the
/// result, and the least for the result.
const LEAST_SIDES: f64 = 340.0;
const LEAST_RESULT: f64 = 110.0;

/// An editor of a merge. Made by [`merge_editor`].
#[must_use = "a merge shows only when it is in a view"]
pub struct MergeEditor<C, G> {
    draft: MergeDraft,
    make: Make<G>,
    names: Names,
    name: Option<Text>,
    heads: [Option<Element<C>>; 2],
    colors: [Option<Decorations>; 2],
    dress: Option<Dress<C, G>>,
    past_end: Option<(GoesOn, Ends<C>)>,
    made: MadeAt,
}

/// Shows a merge: the two sides, the answers for the place that the person is
/// at, and the result, in which they can type. Everything they do sends the
/// command that `make` gives for a [`MergeEdit`], which the app applies to its
/// draft and records with the edit that it gets back.
///
/// ```
/// use dukui::merging::{MergeDraft, MergeEdit, Side};
/// use dukui::prelude::*;
///
/// #[derive(Commands)]
/// enum Files {
///     /// Changes the merge.
///     #[command(internal)]
///     Merge(MergeEdit),
/// }
///
/// fn page(draft: &MergeDraft) -> Element<Files> {
///     merge_editor(draft, Files::Merge)
///         .accessible_name(Text::verbatim("find.rs"))
///         .side(Side::One, Text::data("moon-phases"), text(Text::data("moon-phases")))
///         .side(Side::Other, Text::data("harbor-search"), text(Text::data("harbor-search")))
///         .into_element()
/// }
///
/// fn merge<A>(draft: &mut MergeDraft, edit: MergeEdit, cx: &mut Cx<A>)
/// where
///     A: Component<Command = Files>,
/// {
///     if let Some(back) = draft.apply(edit) {
///         cx.undo(Files::Merge(back));
///     }
/// }
/// # fn main() {}
/// ```
#[track_caller]
pub fn merge_editor<C, G>(
    draft: &MergeDraft,
    make: impl Fn(MergeEdit) -> G + 'static,
) -> MergeEditor<C, G>
where
    C: Uses<G>,
    G: Commands,
{
    MergeEditor {
        draft: draft.clone(),
        make: Rc::new(make),
        names: Names {
            one: Text::message("dukui-merge-the-one"),
            other: Text::message("dukui-merge-the-other"),
            settled_by: None,
        },
        name: None,
        heads: [None, None],
        colors: [None, None],
        dress: None,
        past_end: None,
        made: MadeAt::here(),
    }
}

impl<C, G> MergeEditor<C, G> {
    /// Names the editor for the screen reader, as after the file that is merged.
    pub fn accessible_name(mut self, name: impl Into<Text>) -> MergeEditor<C, G> {
        self.name = Some(name.into());
        self
    }

    /// Says what a side is called wherever the editor speaks of it, as by the
    /// name of its branch, and shows `head` over its lines: whose they are and
    /// why they were changed. The text before has neither.
    pub fn side(
        mut self,
        side: Side,
        name: impl Into<Text>,
        head: impl IntoElement<C>,
    ) -> MergeEditor<C, G> {
        let at = match side {
            Side::One => 0,
            Side::Other => 1,
            Side::Base => return self,
        };
        *(if at == 0 { &mut self.names.one } else { &mut self.names.other }) = name.into();
        self.heads[at] = Some(head.into_element());
        self
    }

    /// Colors the code of a side. The colors are of
    /// [`MergeDraft::document`]; those of another document color nothing.
    pub fn colors(mut self, side: Side, colors: &Decorations) -> MergeEditor<C, G> {
        if side != Side::Base {
            self.colors[usize::from(side == Side::Other)] = Some(colors.clone());
        }
        self
    }

    /// Says who settled what needed no person, before the words that say how:
    /// with "Settled by the server" the editor says "Settled by the server: only
    /// harbor-search changed it".
    pub fn settled_by(mut self, who: impl Into<Text>) -> MergeEditor<C, G> {
        self.names.settled_by = Some(who.into());
        self
    }

    /// Gives the editor of the result what the app knows of its code: its
    /// colors, what a checker found, what there is to say of a word, and how
    /// its language is typed. What is marked in it is of
    /// [`MergeDraft::text_so_far`].
    pub fn result(
        mut self,
        dress: impl FnOnce(CodeEditor<C, G>) -> CodeEditor<C, G> + 'static,
    ) -> MergeEditor<C, G> {
        self.dress = Some(Box::new(dress));
        self
    }

    /// Sends the command that `make` gives when the person goes on past the last
    /// place, or back from the first. Without it they are told that there is no
    /// other.
    pub fn past_end<P>(mut self, make: impl Fn(PastEnd) -> P + 'static) -> MergeEditor<C, G>
    where
        C: Uses<P> + 'static,
        P: Commands,
    {
        let make = Rc::new(make);
        let goes_on = Rc::clone(&make);
        let goes_on: GoesOn = Rc::new(move |end| Act::new(Rc::new(goes_on(end)), C::route()));
        let ends: Ends<C> =
            Rc::new(move |end, words| crate::link(make(end)).words(words).into_element());
        self.past_end = Some((goes_on, ends));
        self
    }
}

impl<C, G> IntoElement<C> for MergeEditor<C, G>
where
    C: Uses<G> + 'static,
    G: Commands,
{
    fn into_element(self) -> Element<C> {
        let MergeEditor { draft, make, names, name, heads, colors, dress, past_end, made } = self;
        let sends: Sends = {
            let make = Rc::clone(&make);
            Rc::new(move |edit| Act::new(Rc::new(make(edit)), C::route()))
        };
        let link = Link::default();
        let [one, other] = heads;
        let head = |head: Option<Element<C>>, name: &Text| {
            head.unwrap_or_else(|| text(name.clone()).single_line().into_element())
        };
        let heads = vec![head(one, &names.one), head(other, &names.other)];
        let sides = SidesKind {
            draft: draft.clone(),
            names: [names.one.clone(), names.other.clone()],
            colors,
            sends: Rc::clone(&sends),
            link: link.clone(),
        };
        let sides = Element::new(Kind::Widget(Rc::new(sides)), heads, false)
            .width(Length::Fill)
            .height(Length::Fill);
        let (goes_on, ends) = past_end.unzip();
        let over = over_result(&draft, &names, &make, ends.as_ref());
        let take = stop(Text::message("dukui-merge-answers"), answers(&draft, &names, &make));
        let merged =
            Merged { draft: draft.clone(), names: names.clone(), sends: Rc::clone(&sends), link };
        let editor = CodeEditor::of_merge(merged, make(MergeEdit::show_before(false)), made)
            .accessible_name(Text::message("dukui-merge-result"))
            .line_numbers(true)
            .flat();
        let editor = match dress {
            Some(dress) => dress(editor),
            None => editor,
        };
        let editor = editor.into_merge_element().width(Length::Fill).height(Length::Fill);
        // F6 stops at a pane's first control, which is to be the result itself,
        // so what stands over it is in the pane above.
        let between = col![divider(), take, over, was_before(&draft)].spacing(0.0);
        let above = pane(col![sides, between].spacing(0.0)).min_height(LEAST_SIDES);
        let below = pane(editor).min_height(LEAST_RESULT);
        let parts = split![above, below].down().into_element();
        let frame = FrameKind { draft, names, name, sends, past_end: goes_on };
        Element::new(Kind::Widget(Rc::new(frame)), vec![parts], false).made(made)
    }
}
