// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `shelf(title, cards)`: a titled row of cards that moves sideways, as a
//! store's front page shows the popular apps, with "See all" where there is
//! more than the row holds.
//!
//! The row is one stop for Tab: the arrows along the reading direction move
//! between its cards' focusable widgets, and the row scrolls to keep the one
//! with the focus in sight. "See all" is a stop of its own before it. The
//! buttons inside a card that takes the focus itself are stops of Tab's
//! after the card. With the pointer, the round buttons over the row's ends
//! move it by the cards that fit, and so do two fingers sideways on a
//! touchpad; a wheel turned down scrolls the page around it.

use std::any::Any;

use std::rc::Rc;

use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::layout::{Inset, Point, Size, row, scroll, spacer};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::{Commands, Uses, col, link, text};

/// Room around the cards inside the row, where their focus rings draw.
const RING: f64 = 3.0;

/// Room under the cards, where most of their shadow falls.
const UNDER: f64 = 12.0;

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
        let cards = scroll(row(self.cards)).into_shelf().around(around).into_element();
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
    use std::time::Duration;

    use crate::access::Role;
    use crate::element::{Element, IntoElement};
    use crate::layout::{Length, Vector, scroll};
    use crate::testing::{Direction, TestApp};
    use crate::{Attributes, Commands, Component, Cx, Text, button, card, col, text};

    use super::shelf;

    #[derive(Clone, Debug, PartialEq)]
    enum Store {
        Open(u8),
        Install(u8),
        SeeAll,
    }

    impl Commands for Store {
        fn id(&self) -> &'static str {
            match self {
                Store::Open(_) => "store.open",
                Store::Install(_) => "store.install",
                Store::SeeAll => "store.see-all",
            }
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }

        fn message(&self) -> Option<Text> {
            Some(match self {
                Store::Open(app) => Text::data(&format!("App {app}")),
                Store::Install(app) => Text::data(&format!("Install {app}")),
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

    /// A page that scrolls down, with a shelf of cards that are buttons and
    /// hold one.
    #[derive(Default)]
    struct Page;

    impl Component for Page {
        type Command = Store;

        fn view(&self) -> Element<Store> {
            let cards = (0..12).map(|app| {
                let words = text(Text::data(&format!("App {app}")));
                card(col![words, button(Store::Install(app))])
                    .on_activate(Store::Open(app))
                    .into_element()
                    .width(Length::Fixed(150.0))
            });
            let below = (0..40).map(|line| text(Text::data(&format!("Line {line}"))));
            let shelf = shelf(Text::verbatim("Popular"), cards).see_all(Store::SeeAll);
            scroll(col![shelf, crate::layout::col(below)]).into_element()
        }

        fn run(&mut self, command: Store, _: &mut Cx<Page>) {
            RAN.with_borrow_mut(|ran| ran.push(command));
        }
    }

    fn page() -> TestApp {
        let mut app = TestApp::showing(Page);
        app.resize(400, 300);
        app.settle();
        app
    }

    #[test]
    fn tab_goes_into_a_card_that_is_a_button_and_the_arrows_go_past() {
        let mut app = page();
        app.press("Tab");
        assert_eq!(entered(&mut app), Store::Open(0));
        app.press("Tab");
        assert_eq!(entered(&mut app), Store::Install(0));
        app.press("Right");
        assert_eq!(entered(&mut app), Store::Open(1), "the arrows go from card to card");
        app.press("Tab");
        assert_eq!(entered(&mut app), Store::Install(1));
        app.press("Shift+Tab");
        assert_eq!(entered(&mut app), Store::Open(1));
        app.check_accessibility();
        app.press("Tab Tab");
        assert_eq!(entered(&mut app), Store::SeeAll, "the row is left after the card's button");
        app.press("Shift+Tab");
        assert_eq!(entered(&mut app), Store::Install(1), "and entered where it was left");
    }

    /// Longer than a shelf takes to move on.
    const GLIDES: Duration = Duration::from_secs(1);

    /// Where the card of app `number` starts, from the window's edge.
    fn across(app: &mut TestApp, number: u8) -> Option<i32> {
        app.find(Role::Button, &format!("App {number}")).place().map(|[left, ..]| left)
    }

    #[test]
    fn a_shelf_moves_by_the_cards_that_fit_and_shows_only_buttons_that_lead_on() {
        for direction in [Direction::LeftToRight, Direction::RightToLeft] {
            let mut app = page();
            app.set_direction(direction);
            app.settle();
            let first = across(&mut app, 0).expect("the first card shows");
            app.expect_none(Role::Button, "Previous");
            app.click(Role::Button, "Next");
            app.advance(GLIDES);
            assert_eq!(across(&mut app, 2), Some(first), "the third did not show whole");
            app.click(Role::Button, "Previous");
            app.advance(GLIDES);
            assert_eq!(across(&mut app, 0), Some(first));
            app.expect_none(Role::Button, "Previous");
            app.press("Tab");
            let on = if direction == Direction::LeftToRight { "Right" } else { "Left" };
            (0..11).for_each(|_| app.press(on));
            app.advance(GLIDES);
            assert_eq!(entered(&mut app), Store::Open(11));
            app.expect_none(Role::Button, "Next");
        }
    }

    #[test]
    fn a_wheel_turned_down_over_a_shelf_scrolls_the_page() {
        let mut app = page();
        let first = across(&mut app, 0);
        let top = |app: &mut TestApp| app.find(Role::Link, "See all").place().map(|place| place[1]);
        let before = top(&mut app).expect("the title shows");
        app.scroll(Role::Button, "App 0", Vector::new(2.0, 30.0));
        assert_eq!(top(&mut app), Some(before - 30));
        assert_eq!(across(&mut app, 0), first);
        app.scroll(Role::Button, "App 0", Vector::new(50.0, 3.0));
        assert_eq!(top(&mut app), Some(before - 30));
        assert_eq!(across(&mut app, 0), first.map(|left| left - 50));
    }
}
