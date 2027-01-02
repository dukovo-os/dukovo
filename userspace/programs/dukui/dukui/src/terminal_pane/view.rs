// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `terminal_pane(&pane)`: the place in a view that the window server shows
//! the person's Terminal in.
//!
//! The element keeps the place and nothing else. With each frame the host
//! tells the window server where it is ([`WindowTree::panes`],
//! `host/terminal_pane.rs`), and the window server draws the Terminal over the
//! window there. Where there is no Terminal, words stand in the place, the
//! app's or DukUI's own.
//!
//! In a test and in a preview a picture of the system's title bar stands where
//! the Terminal would be (`stand_in.rs`), so that both show where that is.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

use dukui_render::geometry::{Rect, Size};
use dukui_text::TextAlign;

use super::{Kept, TerminalPane, TerminalState};
use crate::access::{self, Role};
use crate::controls::text;
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::layout::{Align, Length, Space, col, stack};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::WindowTree;
use crate::{Commands, Text, Uses};

#[cfg(any(test, feature = "testing"))]
mod stand_in;

/// The element that [`terminal_pane`] makes.
pub struct TerminalPaneView<C> {
    pane: Rc<Kept>,
    /// What stands in the place, where the app said so and no Terminal does.
    words: Option<Element<C>>,
    ended: Option<Act>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// The place of the Terminal of `pane`, which takes all the room it is given:
/// at least 320 by 120 points, or it is [`TerminalState::TooSmall`].
///
/// The window server draws the Terminal over the window, under its dialogs and
/// menus. So nothing that the app draws shows over one: give it a place of its
/// own and lay nothing over it. It is put away while its element is scrolled
/// out of sight, is in a tab that is not in front, or is behind a dialog of the
/// app's, and it shows in no dialog. It goes on meanwhile.
///
/// The keys that the person types in it are not the app's. Ctrl+` takes them
/// there, and out again. A screen reader finds one node "Terminal" in the app,
/// which says so, and reads what is in it as the program it is.
///
/// Of two elements for one pane the first in the view has the Terminal.
#[track_caller]
#[must_use]
pub fn terminal_pane<C>(pane: &TerminalPane) -> TerminalPaneView<C> {
    TerminalPaneView {
        pane: Rc::clone(pane.kept()),
        words: None,
        ended: None,
        made: MadeAt::here(),
    }
}

impl<C> TerminalPaneView<C> {
    /// Has what `words` gives for the pane's state stand in the place while no
    /// Terminal does: in every state but [`TerminalState::Open`]. Without it
    /// that is [`TerminalState::reason`].
    ///
    /// For [`TerminalState::OwnWindow`] the app gives its button "Bring it
    /// back" here.
    #[must_use]
    pub fn otherwise<E: IntoElement<C>>(
        mut self,
        words: impl FnOnce(TerminalState) -> E,
    ) -> TerminalPaneView<C> {
        let state = self.pane.state();
        self.words = (state != TerminalState::Open).then(|| words(state).into_element());
        self
    }

    /// Sends `command` when a command that the person ran there has ended, so
    /// that the app looks again at what it shows: once a second at the most.
    /// It is a hint. The app is not told which command, nor how it ended.
    #[must_use]
    pub fn on_command_ended<G: Commands>(mut self, command: G) -> TerminalPaneView<C>
    where
        C: Uses<G>,
    {
        self.ended = Some(Act::new(Rc::new(command), C::route()));
        self
    }
}

impl<C: 'static> IntoElement<C> for TerminalPaneView<C> {
    fn into_element(self) -> Element<C> {
        let TerminalPaneView { pane, words, ended, made } = self;
        let state = pane.state();
        let words = words.or_else(|| state.reason().map(said));
        let words = words.map(|words| {
            let middle = col([words]).align(Align::Center).center().padding(Space::Margin);
            middle.width(Length::Fill).height(Length::Fill).key("words")
        });
        let shows = state == TerminalState::Open;
        let place = Place { pane: pane.number, shows, ended };
        let place: Element<C> = Element::new(Kind::Widget(Rc::new(place)), Vec::new(), false);
        let parts = std::iter::once(place.key("place")).chain(words);
        stack(parts).width(Length::Fill).height(Length::Fill).made(made)
    }
}

/// Why no Terminal shows, in the middle of its place.
fn said<C: 'static>(why: Text) -> Element<C> {
    text(why).text_align(TextAlign::Center).muted().into_element()
}

/// The place as the tree has it.
#[derive(Clone)]
struct Place {
    pane: u32,
    /// Whether the app has a Terminal that shows here.
    shows: bool,
    ended: Option<Act>,
}

impl ElementKind for Place {
    fn name(&self) -> &'static str {
        "terminal_pane"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let held = Rc::clone(&cx.env.pane_widgets);
        held.set(held.get() + 1);
        Box::new(PlaceWidget { place: self.clone(), has: Cell::new(false), held })
    }
}

/// The widget half.
struct PlaceWidget {
    place: Place,
    /// Whether the pane is here, and not at another element for it.
    has: Cell<bool>,
    /// How many places there are in the tree, this one among them.
    held: Rc<Cell<usize>>,
}

impl PlaceWidget {
    fn shows(&self) -> bool {
        self.place.shows && self.has.get()
    }
}

impl Drop for PlaceWidget {
    fn drop(&mut self) {
        self.held.set(self.held.get().saturating_sub(1));
    }
}

impl AnyWidget for PlaceWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(place) = element.downcast_ref::<Place>() else { return };
        if (place.pane, place.shows) != (self.place.pane, self.place.shows) {
            cx.repaint();
            cx.accessibility_changed();
        }
        self.place = place.clone();
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        // An axis that nothing bounds has no length to fill.
        let all = |most: f64| if most.is_finite() { most } else { 0.0 };
        room.fit(Size::new(all(room.max.width), all(room.max.height)))
    }

    #[cfg(any(test, feature = "testing"))]
    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if self.shows() {
            stand_in::draw(cx, painter);
        }
    }

    #[cfg(not(any(test, feature = "testing")))]
    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {}

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if self.shows() {
            node.set_role(Role::Group);
            node.set_name(Text::message("dukui-terminal"));
            node.set_description(Text::message("dukui-terminal-reach"));
        }
    }
}

/// An element that keeps a place for a pane.
#[derive(Clone, Debug)]
pub(crate) struct Shown {
    /// The pane's number.
    pub(crate) pane: u32,
    /// Where the element is in the tree and in the window, in logical pixels.
    pub(crate) path: Vec<usize>,
    pub(crate) place: Rect,
    /// What to send when a command ended there.
    pub(crate) ended: Option<Act>,
    /// Whether the pane was here in the last frame.
    had: bool,
}

impl WindowTree {
    /// The elements that keep a place for a pane, in view order.
    pub(crate) fn panes(&self) -> Vec<Shown> {
        let mut shown = Vec::new();
        // Asked for each frame: most apps have none, and their trees are not
        // walked.
        if self.env().pane_widgets.get() == 0 {
            return shown;
        }
        self.each_widget(&mut |widget, path| {
            let widget: &dyn Any = widget;
            if let Some(PlaceWidget { place, has, .. }) = widget.downcast_ref()
                && let Some(at) = self.window_place(path)
            {
                shown.push(Shown {
                    pane: place.pane,
                    path: path.to_vec(),
                    place: at,
                    ended: place.ended.clone(),
                    had: has.get(),
                });
            }
        });
        shown
    }

    /// The pane is at the element `shown`, or is not.
    pub(crate) fn pane_is_at(&mut self, shown: &Shown, is: bool) {
        if shown.had == is {
            return;
        }
        if let Some(widget) = self.widget_at::<PlaceWidget>(&shown.path) {
            widget.has.set(is);
        }
        self.renew_path(&shown.path);
    }
}
