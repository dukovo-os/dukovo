// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `shelf(title, cards)`: a titled row of cards that moves sideways, as a
//! store's front page shows the popular apps, with "See all" where there is
//! more than the row holds.
//!
//! The row is one stop for Tab: the arrows along the reading direction move
//! between its cards' focusable widgets, and the row scrolls to keep the one
//! with the focus in sight. "See all" is a stop of its own before it. When
//! the arrows skip a button, see whether it lies inside a card that takes
//! the focus itself: a group's item holds no other.

use std::any::Any;

use std::rc::Rc;

use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::layout::{Inset, Point, Size, TRACK, row, scroll, spacer};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::{Commands, Uses, col, link, text};

/// Room around the cards inside the row, where their focus rings draw.
const RING: f64 = 3.0;

/// Room under the cards for the scroll bar's track as well: a scroll on a
/// page that scrolls down has no height to take the track's from.
const UNDER: f64 = TRACK + RING;

/// A shelf being described, as [`shelf`] makes it.
pub struct Shelf<C> {
    title: Text,
    cards: Vec<Element<C>>,
    see_all: Option<Element<C>>,
}

/// A row of `cards` under `title` that moves sideways. Give each card one
/// width, and a `.key` where the cards can change their order.
pub fn shelf<C, E: IntoElement<C>>(
    title: impl Into<Text>,
    cards: impl IntoIterator<Item = E>,
) -> Shelf<C> {
    let cards = cards.into_iter().map(IntoElement::into_element).collect();
    Shelf { title: title.into(), cards, see_all: None }
}

impl<C> Shelf<C> {
    /// Puts a link at the end of the title's line that sends `command`,
    /// whose label is its words, such as "See all".
    #[must_use]
    pub fn see_all<G: Commands>(mut self, command: G) -> Shelf<C>
    where
        C: Uses<G>,
    {
        self.see_all = Some(link(command).into_element());
        self
    }
}

impl<C> IntoElement<C> for Shelf<C> {
    #[track_caller]
    fn into_element(self) -> Element<C> {
        let heading = text(self.title.clone()).heading().into_element();
        let head = match self.see_all {
            Some(see_all) => row([heading, spacer(), see_all]),
            None => row([heading]),
        };
        let around = Inset::default().top(RING).start(RING).end(RING).bottom(UNDER);
        let cards = scroll(row(self.cards)).horizontal().around(around).into_element();
        let kind = RowKind { name: self.title };
        let group = Element::new(Kind::Widget(Rc::new(kind)), vec![cards], false);
        col![head, group]
    }
}

/// The row of cards, which makes them one stop of Tab's.
struct RowKind {
    name: Text,
}

impl ElementKind for RowKind {
    fn name(&self) -> &'static str {
        "shelf"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RowWidget { name: self.name.clone() })
    }
}

struct RowWidget {
    name: Text,
}

impl AnyWidget for RowWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<RowKind>() else { return };
        if kind.name != self.name {
            self.name = kind.name.clone();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.measure(0, room);
        cx.place(0, Point::new(0.0, 0.0), size);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn focus(&self) -> Focus {
        Focus::Group
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        node.set_name(self.name.clone());
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use crate::access::Role;
    use crate::element::{Element, IntoElement};
    use crate::layout::Length;
    use crate::testing::TestApp;
    use crate::{Attributes, Commands, Component, Cx, Text, button};

    use super::shelf;

    #[derive(Clone, Debug, PartialEq)]
    enum Store {
        Open(u8),
        SeeAll,
    }

    impl Commands for Store {
        fn id(&self) -> &'static str {
            match self {
                Store::Open(_) => "store.open",
                Store::SeeAll => "store.see-all",
            }
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }

        fn message(&self) -> Option<Text> {
            Some(match self {
                Store::Open(app) => Text::data(&format!("App {app}")),
                Store::SeeAll => Text::verbatim("See all"),
            })
        }
    }

    thread_local! {
        static RAN: RefCell<Vec<Store>> = const { RefCell::new(Vec::new()) };
    }

    #[derive(Default)]
    struct Front;

    impl Component for Front {
        type Command = Store;

        fn view(&self) -> Element<Store> {
            let cards = (0..12).map(|app| button(Store::Open(app)).width(Length::Fixed(150.0)));
            shelf(Text::verbatim("Popular"), cards).see_all(Store::SeeAll).into_element()
        }

        fn run(&mut self, command: Store, _: &mut Cx<Front>) {
            RAN.with_borrow_mut(|ran| ran.push(command));
        }
    }

    /// What Enter on the focused element sends.
    fn entered(app: &mut TestApp) -> Store {
        app.press("Enter");
        RAN.with_borrow_mut(Vec::pop).expect("Enter sends the focused element's command")
    }

    #[test]
    fn a_shelf_is_one_stop_of_tab_and_the_arrows_move_within_it() {
        let mut app = TestApp::showing(Front);
        app.expect(Role::Group, "Popular");
        // The window begins with the focus on its first stop.
        assert_eq!(entered(&mut app), Store::SeeAll);
        app.press("Tab");
        assert_eq!(entered(&mut app), Store::Open(0));
        app.press("Right");
        app.press("Right");
        assert_eq!(entered(&mut app), Store::Open(2));
        app.press("Left");
        assert_eq!(entered(&mut app), Store::Open(1));
        app.press("Tab");
        assert_eq!(entered(&mut app), Store::SeeAll);
        app.press("Shift+Tab");
        assert_eq!(entered(&mut app), Store::Open(1));
    }
}
