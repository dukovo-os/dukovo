// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `pager(index, count, make, Self::page)`: pages side by side with one
//! shown, as a row of pictures in a store has them (section 11.6).
//!
//! An arrow at each side turns the page, and so do the arrow keys along the
//! reading direction, Page Up, Page Down, Home and End. The component's
//! method is called for the page shown alone. The page is a value the
//! component keeps: the pager sends `make(index)` and shows what it is told.
//! When the wrong page shows, compare the index the view passes with the one
//! `run` was sent.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Circle, Rect};
use dukui_tokens::Token;

use super::breadcrumb::paint_separator;
use crate::access::{self, Action, Role};
use crate::command::SetsValue;
use crate::deferred::{Ask, DeferredKind, DeferredSource};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, Node};
use crate::layout::{Point, Size};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerPhase, UpdateCx,
};
use crate::window_tree::env::Direction;
use crate::{Commands, Component, Uses};

/// How wide the strip with an arrow is, at each side of the page.
const SIDE: f64 = 28.0;
/// How tall the line of dots is, and how far one dot's middle is from the
/// next's.
const DOTS: f64 = 18.0;
const APART: f64 = 14.0;
/// The most pages a line of dots shows: more are too small to tell apart.
const MOST_DOTS: u32 = 24;

/// A pager, as [`pager`] makes it.
pub struct Pager<C, T> {
    stack: Stack<C, T>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows page `index` (from 0) of `count`, which the component's method
/// `page` makes, and sends `make` with the page the person turns to. An
/// index past the last page shows the last.
#[track_caller]
pub fn pager<C, G, T>(
    index: u32,
    count: u32,
    make: impl Fn(u32) -> G + 'static,
    page: impl Fn(&T, u32) -> Element<C> + 'static,
) -> Pager<C, T>
where
    C: Uses<G> + 'static,
    G: Commands + SetsValue<u32>,
    T: Component<Command = C>,
{
    let make: Rc<dyn Fn(u32) -> Act> =
        Rc::new(move |index| Act::new(Rc::new(make(index)), C::route()));
    let index = index.min(count.saturating_sub(1));
    let stack = Stack { index, count, dots: false, make, page: Rc::new(page), _owner: PhantomData };
    Pager { stack, made: MadeAt::here() }
}

impl<C, T> Pager<C, T> {
    /// Shows a dot for each page under it, the one shown filled, where
    /// `dots` is true and there are few enough to tell apart.
    #[must_use]
    pub fn dots(mut self, dots: bool) -> Pager<C, T> {
        self.stack.dots = dots;
        self
    }
}

impl<C: 'static, T: Component<Command = C>> IntoElement<C> for Pager<C, T> {
    fn into_element(self) -> Element<C> {
        let kind = DeferredKind::new(Rc::new(self.stack));
        let mut element = Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false);
        Rc::make_mut(&mut element.node).made = self.made;
        element
    }
}

/// A component's method that makes the page of an index.
type PageMethod<C, T> = Rc<dyn Fn(&T, u32) -> Element<C>>;

/// The pager as a deferred node's source.
struct Stack<C, T> {
    index: u32,
    count: u32,
    dots: bool,
    make: Rc<dyn Fn(u32) -> Act>,
    page: PageMethod<C, T>,
    _owner: PhantomData<fn(&T)>,
}

impl<C: 'static, T: Component<Command = C>> DeferredSource for Stack<C, T> {
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn build(&self, owner: &dyn Any, _ask: &Ask) -> Option<Rc<Node>> {
        let owner = owner.downcast_ref::<T>()?;
        if self.count == 0 {
            let none: [Element<C>; 0] = [];
            return Some(crate::layout::row(none).node);
        }
        let kind = PagerKind {
            index: self.index,
            count: self.count,
            dots: self.dots && self.count <= MOST_DOTS,
            make: Rc::clone(&self.make),
        };
        // Keyed by the index, so that a page's controls keep no state of
        // the page before.
        let page = (self.page)(owner, self.index).key(self.index);
        Some(Element::<C>::new(Kind::Widget(Rc::new(kind)), vec![page], false).node)
    }

    fn rebuild(&self, _used: &Ask, _now: crate::layout::Size) -> bool {
        false
    }
}

#[derive(Clone)]
struct PagerKind {
    index: u32,
    count: u32,
    dots: bool,
    make: Rc<dyn Fn(u32) -> Act>,
}

impl ElementKind for PagerKind {
    fn name(&self) -> &'static str {
        "pager"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PagerWidget { kind: self.clone(), size: Size::default() })
    }
}

struct PagerWidget {
    kind: PagerKind,
    /// The size it was laid out in, which says where the arrows are.
    size: Size,
}

/// "Page 3 of 12", as the screen reader says it.
fn place(index: u32, count: u32) -> Text {
    Text::message("dukui-pager-place").arg("page", index + 1).arg("count", count)
}

impl PagerWidget {
    fn turn(&self, cx: &mut EventCx<'_>, to: u32) {
        let to = to.min(self.kind.count - 1);
        if to != self.kind.index {
            cx.send((self.kind.make)(to));
        }
    }

    /// The page a press at `at` turns to: an arrow's, or a dot's.
    fn pressed(&self, at: Point, direction: Direction) -> Option<u32> {
        let PagerKind { index, count, dots, .. } = self.kind;
        if dots && at.y >= self.size.height - DOTS {
            let first = (self.size.width - APART * f64::from(count)) / 2.0;
            let place = ((at.x - first) / APART).floor();
            let place = (place >= 0.0 && place < f64::from(count)).then_some(place as u32)?;
            return Some(match direction {
                Direction::LeftToRight => place,
                Direction::RightToLeft => count - 1 - place,
            });
        }
        let at_start = match direction {
            Direction::LeftToRight => at.x < SIDE,
            Direction::RightToLeft => at.x >= self.size.width - SIDE,
        };
        let at_end = match direction {
            Direction::LeftToRight => at.x >= self.size.width - SIDE,
            Direction::RightToLeft => at.x < SIDE,
        };
        if at_start {
            index.checked_sub(1)
        } else {
            at_end.then_some(index + 1).filter(|&next| next < count)
        }
    }

    fn key(&self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        if !pressed || held.control || held.alt || held.logo {
            return Handled::No;
        }
        let Key::Named(named) = key.key() else { return Handled::No };
        let (index, last) = (self.kind.index, self.kind.count - 1);
        let forward = cx.direction() == Direction::LeftToRight;
        let to = match named {
            Named::Right if forward => index + 1,
            Named::Left if !forward => index + 1,
            Named::Left | Named::Right => index.saturating_sub(1),
            Named::PageDown => index + 1,
            Named::PageUp => index.saturating_sub(1),
            Named::Home => 0,
            Named::End => last,
            _ => return Handled::No,
        };
        self.turn(cx, to);
        Handled::Yes
    }
}

impl AnyWidget for PagerWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<PagerKind>() else { return };
        let turned = kind.index != self.kind.index;
        let changed = turned || kind.count != self.kind.count || kind.dots != self.kind.dots;
        self.kind = kind.clone();
        if changed {
            cx.relayout();
            cx.accessibility_changed();
        }
        if turned {
            cx.announce(place(self.kind.index, self.kind.count));
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let under = if self.kind.dots { DOTS } else { 0.0 };
        let less = |size: Size| {
            Size::new((size.width - 2.0 * SIDE).max(0.0), (size.height - under).max(0.0))
        };
        let page = cx.measure(0, Constraints { min: less(room.min), max: less(room.max) });
        // As wide as its room, so the arrows stay put from page to page.
        let width =
            if room.max.width.is_finite() { room.max.width } else { page.width + 2.0 * SIDE };
        self.size = room.fit(Size::new(width, page.height + under));
        let spare = (self.size.height - under - page.height).max(0.0);
        cx.place(0, Point::new((self.size.width - page.width) / 2.0, spare / 2.0), page);
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
        let PagerKind { index, count, dots, .. } = self.kind;
        let bounds = cx.bounds();
        let direction = cx.direction();
        let back = match direction {
            Direction::LeftToRight => Direction::RightToLeft,
            Direction::RightToLeft => Direction::LeftToRight,
        };
        let middle = bounds.top() + (bounds.height() - if dots { DOTS } else { 0.0 }) / 2.0;
        // The arrow at the start points back, the one at the end on. One
        // with nowhere to go is not drawn.
        for (there, start, points) in
            [(index > 0, true, back), (index + 1 < count, false, direction)]
        {
            if !there {
                continue;
            }
            let left = if start == (direction == Direction::LeftToRight) {
                bounds.left()
            } else {
                bounds.right() - SIDE
            };
            let strip = Rect::new(
                Point::new(left, middle - SIDE / 2.0),
                dukui_render::geometry::Size::new(SIDE, SIDE),
            );
            // The mark is drawn from the start side of its room, in the
            // middle of the strip.
            paint_separator(painter, strip, points, SIDE / 2.0 - 4.0, cx.color(Token::Text));
        }
        if dots {
            let first = bounds.left() + (bounds.width() - APART * f64::from(count)) / 2.0;
            for page in 0..count {
                let place = match direction {
                    Direction::LeftToRight => page,
                    Direction::RightToLeft => count - 1 - page,
                };
                let center = Point::new(
                    first + APART * (f64::from(place) + 0.5),
                    bounds.bottom() - DOTS / 2.0,
                );
                if page == index {
                    painter.fill(&Circle::new(center, 4.0), cx.color(Token::Text));
                } else {
                    painter.fill(&Circle::new(center, 2.5), cx.color(Token::Muted));
                }
            }
        }
    }

    fn focus(&self) -> Focus {
        if self.kind.count > 1 { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Key(key) => self.key(cx, key),
            Event::Pointer(pointer) if pointer.phase() == PointerPhase::Up => {
                let Some(to) = self.pressed(pointer.position(), cx.direction()) else {
                    return Handled::No;
                };
                self.turn(cx, to);
                Handled::Yes
            }
            Event::Action(Action::Increment) => {
                self.turn(cx, self.kind.index + 1);
                Handled::Yes
            }
            Event::Action(Action::Decrement) => {
                self.turn(cx, self.kind.index.saturating_sub(1));
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        node.set_name(place(self.kind.index, self.kind.count));
        if self.kind.index > 0 {
            node.add_action(Action::Decrement);
        }
        if self.kind.index + 1 < self.kind.count {
            node.add_action(Action::Increment);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::access::Role;
    use crate::command::SetsValue;
    use crate::element::{Element, IntoElement};
    use crate::testing::{TestApp, Variants};
    use crate::{Attributes, Commands, Component, Cx, Text, text};

    use super::pager;

    #[derive(Clone, Debug, PartialEq)]
    struct Show(u32);

    impl Commands for Show {
        fn id(&self) -> &'static str {
            "shots.show"
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }

        fn message(&self) -> Option<Text> {
            Some(Text::verbatim("Show"))
        }
    }

    impl SetsValue<u32> for Show {
        fn with_value(self, index: u32) -> Show {
            Show(index)
        }
    }

    #[derive(Default)]
    struct Shots(u32);

    impl Shots {
        #[allow(clippy::unused_self)]
        fn page(&self, index: u32) -> Element<Show> {
            text(Text::data(&format!("Picture {}", index + 1))).into_element()
        }
    }

    impl Component for Shots {
        type Command = Show;

        fn view(&self) -> Element<Show> {
            pager(self.0, 3, Show, Self::page).dots(true).into_element()
        }

        fn run(&mut self, command: Show, _: &mut Cx<Shots>) {
            self.0 = command.0;
        }
    }

    #[test]
    fn keys_turn_a_page_and_stop_at_the_ends() {
        let mut app = TestApp::showing(Shots::default());
        app.expect(Role::Label, "Picture 1");
        app.press("Left");
        app.expect(Role::Label, "Picture 1");
        app.press("Right");
        app.expect(Role::Label, "Picture 2");
        app.expect_none(Role::Label, "Picture 1");
        app.press("End");
        app.expect(Role::Label, "Picture 3");
        app.press("Right");
        app.expect(Role::Label, "Picture 3");
        app.press("PageUp");
        app.expect(Role::Label, "Picture 2");
        app.press("Home");
        app.expect(Role::Label, "Picture 1");
    }

    #[test]
    fn a_press_on_the_arrow_at_the_end_turns_on_and_the_one_at_the_start_back() {
        let mut app = TestApp::showing(Shots::default());
        app.resize(400, 300);
        let press = |app: &mut TestApp, name: &str, end: bool| {
            let place = app.find(Role::Group, name).place().expect("the pager shows");
            let [x, y, width, height] = place.map(f64::from);
            let across = if end { width - 14.0 } else { 14.0 };
            app.tap_at((x + across, y + (height - 18.0) / 2.0));
        };
        press(&mut app, "Page 1 of 3", true);
        app.expect(Role::Label, "Picture 2");
        press(&mut app, "Page 2 of 3", false);
        app.expect(Role::Label, "Picture 1");
    }

    #[test]
    fn a_pager_in_its_variants() {
        let mut app = TestApp::showing(Shots(1));
        app.resize(260, 90);
        app.settle();
        app.snapshot_in("pager", Variants::ALL);
    }
}
