// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `pager(index, count, make, Self::page)`: pages side by side with one
//! shown, as a row of pictures in a store has them (section 11.6).
//!
//! A button at each side turns the page, and so do the arrow keys along the
//! reading direction, Page Up, Page Down, Home, End and two fingers that
//! swipe sideways on a touchpad: one page for each swipe, however far it
//! goes, and none past either end. The component's method is called for the
//! page shown alone. The page is a value the component keeps: the pager
//! sends `make(index)` and shows what it is told. When the wrong page shows,
//! compare the index the view passes with the one `run` was sent.
//!
//! On a page with a [`zoomable`](super::zoomable) the picture moves first,
//! and the page turns where the picture is at its edge. A press on a page of
//! a pager that `.opens(command)` sends it, to show the page large: in a
//! [`full_view`] over the window (`full`).

mod full;

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::{Key, Named};
use dukui_render::geometry::Circle;
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

pub use full::{FullView, full_view};

use super::look::{Shown, Touch};
use super::turn::{SIDE, Turn, is_press, turn_button};
use crate::access::{self, Action, Role};
use crate::command::SetsValue;
use crate::deferred::{Ask, DeferredKind, DeferredSource};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, Node};
use crate::layout::{Point, Rect, Size};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, ScrollDelta, ScrollPhase,
    UpdateCx,
};
use crate::window_tree::env::{Direction, Env};
use crate::{Commands, Component, CursorShape, Uses};

/// How wide the strip with a button is, at each side of the page.
const STRIP: f64 = SIDE + 8.0;
/// How tall the line of dots is, and how far one dot's middle is from the
/// next's.
const DOTS: f64 = 18.0;
const APART: f64 = 14.0;
/// The most pages that have a dot each: more are too many to count.
const MOST_DOTS: u32 = 24;

/// How far a swipe goes before it turns the page, in logical pixels.
const SWIPE: f64 = 48.0;
/// How long after the last move of a swipe another is one of its own, where
/// nothing says that the fingers lifted.
const REST: Duration = Duration::from_millis(250);

/// The children: the page, and the buttons that turn back and on.
const PAGE: usize = 0;
const BACK: usize = 1;
const ON: usize = 2;

/// A pager, as [`pager`] makes it.
pub struct Pager<C, T> {
    stack: Stack<C, T>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows page `index` (from 0) of `count`, which the component's method
/// `page` makes, and sends `make` with the page the person turns to. An
/// index past the last page, as when the page shown was removed, shows the
/// last and sends `make` with it.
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
    let page = Rc::new(page);
    let stack = Stack { index, count, dots: false, opens: None, make, page, _owner: PhantomData };
    Pager { stack, made: MadeAt::here() }
}

impl<C, T> Pager<C, T> {
    /// Shows a dot for each page under it, the one shown filled, where
    /// `dots` is true: a press on one shows its page. Where they are too many
    /// for that, "Page 3 of 50" is there instead.
    #[must_use]
    pub fn dots(mut self, dots: bool) -> Pager<C, T> {
        self.stack.dots = dots;
        self
    }

    /// Sends `command` when the person presses the page, or Enter, to show it
    /// large, as in a [`full_view`].
    #[must_use]
    pub fn opens<G: Commands>(mut self, command: G) -> Pager<C, T>
    where
        C: Uses<G>,
    {
        self.stack.opens = Some(Act::new(Rc::new(command), C::route()));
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
    /// The page the app asked for, which may be past the last.
    index: u32,
    count: u32,
    dots: bool,
    /// What a press on the page sends.
    opens: Option<Act>,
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
        let index = self.index.min(self.count - 1);
        let kind = PagerKind {
            asked: self.index,
            index,
            count: self.count,
            dots: self.dots,
            opens: self.opens.clone(),
            make: Rc::clone(&self.make),
        };
        // Keyed by the index, so that a page's controls keep no state of
        // the page before.
        let page = (self.page)(owner, index).key(index);
        let children = vec![page, turn_button(Turn::Back), turn_button(Turn::On)];
        Some(Element::<C>::new(Kind::Widget(Rc::new(kind)), children, false).node)
    }

    fn rebuild(&self, _used: &Ask, _now: crate::layout::Size) -> bool {
        false
    }
}

#[derive(Clone)]
struct PagerKind {
    /// The page the app asked for, which may be past the last, and the one
    /// that shows.
    asked: u32,
    index: u32,
    count: u32,
    dots: bool,
    /// What a press on the page sends.
    opens: Option<Act>,
    make: Rc<dyn Fn(u32) -> Act>,
}

impl ElementKind for PagerKind {
    fn name(&self) -> &'static str {
        "pager"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PagerWidget {
            can_open: self.can_open(cx.env),
            touch: Touch::default(),
            page: Rect::default(),
            kind: self.clone(),
            size: Size::default(),
            words: None,
            swipe: Swipe::default(),
            corrected: None,
        })
    }
}

impl PagerKind {
    /// Whether a press on the page sends something that can run.
    fn can_open(&self, env: &Env) -> bool {
        self.opens.as_ref().is_some_and(|act| Shown::of(env, act).available)
    }
}

struct PagerWidget {
    kind: PagerKind,
    can_open: bool,
    /// The press on the page that opens it.
    touch: Touch,
    /// Where the page is.
    page: Rect,
    /// The size it was laid out in, which says where the dots are.
    size: Size,
    /// Which page shows, in words, where they stand for the dots.
    words: Option<Arc<Laid>>,
    swipe: Swipe,
    /// The page past the last and the count that the app was told of.
    corrected: Option<(u32, u32)>,
}

/// Two fingers that swipe over the pager.
#[derive(Clone, Copy, Debug, Default)]
struct Swipe {
    /// How far they went on.
    along: f64,
    /// Whether they turned a page, which each swipe does once.
    has_turned: bool,
    /// When they last moved.
    last: Duration,
}

impl Swipe {
    /// Moves the fingers by `along`, on where it is above zero. Returns how
    /// many pages to turn: one on or back, or none.
    fn moved(&mut self, along: f64, scroll: &ScrollDelta) -> i32 {
        let rested = scroll.time().saturating_sub(self.last) > REST;
        if scroll.phase() == ScrollPhase::Begin || rested {
            *self = Swipe::default();
        }
        self.last = scroll.time();
        self.along += along;
        if self.has_turned || self.along.abs() < SWIPE {
            return 0;
        }
        self.has_turned = true;
        if self.along > 0.0 { 1 } else { -1 }
    }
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

    /// Turns `pages` on, or back below zero. Returns whether there is one.
    fn turn_by(&self, cx: &mut EventCx<'_>, pages: i32) -> bool {
        let to = self.kind.index.checked_add_signed(pages).filter(|to| *to < self.kind.count);
        to.inspect(|to| self.turn(cx, *to)).is_some()
    }

    /// Whether each page has a dot under it.
    fn has_dots(&self) -> bool {
        self.kind.dots && self.words.is_none()
    }

    /// The page whose dot a press at `at` is on.
    fn dot_at(&self, at: Point, direction: Direction) -> Option<u32> {
        let count = self.kind.count;
        if !self.has_dots() || at.y < self.size.height - DOTS {
            return None;
        }
        let first = (self.size.width - APART * f64::from(count)) / 2.0;
        let place = ((at.x - first) / APART).floor();
        let place = (place >= 0.0 && place < f64::from(count)).then_some(place as u32)?;
        Some(match direction {
            Direction::LeftToRight => place,
            Direction::RightToLeft => count - 1 - place,
        })
    }

    /// Sends what opens the page for a press on it, for Enter and for the
    /// screen reader's press.
    fn open(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(opens) = self.kind.opens.as_ref().filter(|_| self.can_open) else {
            return Handled::No;
        };
        let corner = self.page.origin - Point::default();
        let on_page = event.position().map(|at| event.at(at - corner));
        let Some(touched) = self.touch.event(on_page.as_ref().unwrap_or(event), self.page.size)
        else {
            return Handled::No;
        };
        if touched.activated {
            cx.send(opens.clone());
        }
        if on_page.is_some() {
            let over = self.touch.hovered;
            cx.set_cursor(if over { CursorShape::Pointer } else { CursorShape::Default });
        }
        // A press that began beside the page is for what is around it.
        if touched.activated || self.touch.pressed { Handled::Yes } else { Handled::No }
    }

    fn pointer(&self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if pointer.phase() != PointerPhase::Up || pointer.button() != Some(PointerButton::Primary) {
            return Handled::No;
        }
        let Some(to) = self.dot_at(pointer.position(), cx.direction()) else { return Handled::No };
        self.turn(cx, to);
        Handled::Yes
    }

    /// Turns the page for a swipe sideways, or for a notch of a wheel that
    /// turns so; what goes up or down is for the page around.
    fn scroll(&mut self, cx: &mut EventCx<'_>, scroll: &ScrollDelta) -> Handled {
        let delta = scroll.delta();
        if delta.x.abs() <= delta.y.abs() {
            return Handled::No;
        }
        let mirrored = cx.direction() == Direction::RightToLeft;
        let along = if mirrored { -delta.x } else { delta.x };
        if !scroll.precise() {
            let turned = self.turn_by(cx, if along > 0.0 { 1 } else { -1 });
            return if turned { Handled::Yes } else { Handled::No };
        }
        let pages = self.swipe.moved(along, scroll);
        self.turn_by(cx, pages);
        Handled::Yes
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
        self.can_open = kind.can_open(cx.env);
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
        let PagerKind { index, count, dots, .. } = self.kind;
        let fits = f64::from(count) * APART <= room.max.width;
        self.words = (dots && (count > MOST_DOTS || !fits)).then(|| {
            let words = cx.words(&place(index, count));
            cx.line(&words, &TextStyle::caption(), Some(room.max.width))
        });
        let under = match &self.words {
            Some(words) => words.size().height.max(DOTS),
            None if dots => DOTS,
            None => 0.0,
        };
        let less = |size: Size| {
            Size::new((size.width - 2.0 * STRIP).max(0.0), (size.height - under).max(0.0))
        };
        let page = cx.measure(PAGE, Constraints { min: less(room.min), max: less(room.max) });
        // As wide as its room, so the buttons stay put from page to page.
        let width =
            if room.max.width.is_finite() { room.max.width } else { page.width + 2.0 * STRIP };
        let tall = page.height.max(SIDE);
        self.size = room.fit(Size::new(width, tall + under));
        let over = (self.size.height - under).max(0.0);
        let spare = (over - page.height).max(0.0);
        self.page = Rect::new(Point::new((self.size.width - page.width) / 2.0, spare / 2.0), page);
        cx.place(PAGE, self.page.origin, page);
        // The button that leads nowhere is not shown.
        let button = Size::new(SIDE, SIDE);
        let from_edge = (STRIP - SIDE) / 2.0;
        for (child, start, leads) in [
            (BACK, from_edge, index > 0),
            (ON, self.size.width - from_edge - SIDE, index + 1 < count),
        ] {
            if leads {
                cx.measure(child, Constraints::tight(button));
                cx.place(child, Point::new(start, (over - SIDE) / 2.0), button);
            }
        }
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
        let bounds = cx.bounds();
        if let Some(words) = &self.words {
            let x = bounds.left() + (bounds.width() - words.size().width) / 2.0;
            let at = Point::new(x, bounds.bottom() - words.size().height);
            words.paint(painter, at, cx.color(Token::Muted), Antialias::Gray);
        }
        if !self.has_dots() {
            return;
        }
        let PagerKind { index, count, .. } = self.kind;
        let first = bounds.left() + (bounds.width() - APART * f64::from(count)) / 2.0;
        for page in 0..count {
            let place = match cx.direction() {
                Direction::LeftToRight => page,
                Direction::RightToLeft => count - 1 - page,
            };
            let center =
                Point::new(first + APART * (f64::from(place) + 0.5), bounds.bottom() - DOTS / 2.0);
            if page == index {
                painter.fill(&Circle::new(center, 4.0), cx.color(Token::Text));
            } else {
                painter.fill(&Circle::new(center, 2.5), cx.color(Token::Muted));
            }
        }
    }

    fn focus(&self) -> Focus {
        if self.kind.count > 1 || self.can_open { Focus::Stop } else { Focus::None }
    }

    fn yields_focus(&self) -> bool {
        true
    }

    fn wants_window(&self) -> bool {
        true
    }

    /// A page past the last one is told to the app, whose own index would
    /// come true later, when there are more pages again.
    fn take_sends(&mut self, _now: Duration) -> Vec<Act> {
        let PagerKind { asked, index, count, .. } = self.kind;
        let wrong = (asked != index).then_some((asked, count));
        if wrong == self.corrected {
            return Vec::new();
        }
        self.corrected = wrong;
        wrong.map(|_| (self.kind.make)(index)).into_iter().collect()
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if let Some(button @ (BACK | ON)) = cx.via_child()
            && is_press(event)
        {
            self.turn_by(cx, if button == ON { 1 } else { -1 });
            return Handled::Yes;
        }
        if self.open(cx, event) == Handled::Yes {
            return Handled::Yes;
        }
        match event {
            Event::Key(key) => self.key(cx, key),
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Scroll(scroll) => self.scroll(cx, scroll),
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
        if self.can_open {
            node.add_action(Action::Default);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use crate::access::{Action, Role};
    use crate::command::SetsValue;
    use crate::element::{Element, IntoElement};
    use crate::layout::Vector;
    use crate::style::Scheme;
    use crate::testing::{Direction, TestApp, Variants};
    use crate::{Attributes, Commands, Component, Cx, Text, button, col, text};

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
    fn the_buttons_at_the_sides_turn_the_page_and_go_where_they_lead_nowhere() {
        let mut app = TestApp::showing(Shots::default());
        app.expect_none(Role::Button, "Previous");
        app.click(Role::Button, "Next");
        app.expect(Role::Label, "Picture 2");
        app.click(Role::Button, "Next");
        app.expect(Role::Label, "Picture 3");
        app.expect_none(Role::Button, "Next");
        app.click(Role::Button, "Previous");
        app.expect(Role::Label, "Picture 2");
    }

    #[test]
    fn a_press_on_a_dot_shows_its_page() {
        let mut app = TestApp::showing(Shots::default());
        app.resize(400, 300);
        let [x, y, width, height] = app.find(Role::Group, "Page 1 of 3").place().expect("it shows");
        let (middle, foot) = (f64::from(x + width / 2), f64::from(y + height) - 9.0);
        app.tap_at((middle + 14.0, foot));
        app.expect(Role::Label, "Picture 3");
    }

    #[test]
    fn a_swipe_turns_one_page_however_far_it_goes() {
        let mut app = TestApp::showing(Shots::default());
        app.scroll(Role::Label, "Picture 1", Vector::new(400.0, 10.0));
        app.expect(Role::Label, "Picture 2");
        app.scroll(Role::Label, "Picture 2", Vector::new(400.0, 0.0));
        app.expect(Role::Label, "Picture 2");
        app.advance(Duration::from_secs(1));
        app.scroll(Role::Label, "Picture 2", Vector::new(-20.0, 0.0));
        app.expect(Role::Label, "Picture 2");
        app.scroll(Role::Label, "Picture 2", Vector::new(-40.0, 0.0));
        app.expect(Role::Label, "Picture 1");
        app.advance(Duration::from_secs(1));
        app.scroll(Role::Label, "Picture 1", Vector::new(10.0, 400.0));
        app.expect(Role::Label, "Picture 1");
    }

    #[test]
    fn right_to_left_a_swipe_and_the_keys_go_the_other_way() {
        let mut app = TestApp::showing(Shots::default());
        app.set_direction(Direction::RightToLeft);
        app.scroll(Role::Label, "Picture 1", Vector::new(-100.0, 0.0));
        app.expect(Role::Label, "Picture 2");
        app.check_accessibility();
        app.press("Left");
        app.expect(Role::Label, "Picture 3");
        app.press("Right");
        app.expect(Role::Label, "Picture 2");
    }

    /// Pictures that the person can take away, each with a button.
    struct Kept {
        shown: u32,
        count: u32,
    }

    thread_local! {
        static SHOWN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    /// What the pictures are told: a page, or how many there are.
    #[derive(Clone, Debug, PartialEq)]
    enum Told {
        Show(u32),
        Count(u32),
    }

    impl Commands for Told {
        fn id(&self) -> &'static str {
            match self {
                Told::Show(_) => "kept.show",
                Told::Count(_) => "kept.count",
            }
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }

        fn message(&self) -> Option<Text> {
            Some(Text::verbatim(match self {
                Told::Show(_) => "Show",
                Told::Count(_) => "Keep fewer",
            }))
        }
    }

    impl SetsValue<u32> for Told {
        fn with_value(self, value: u32) -> Told {
            match self {
                Told::Show(_) => Told::Show(value),
                Told::Count(_) => Told::Count(value),
            }
        }
    }

    impl Kept {
        fn page(&self, index: u32) -> Element<Told> {
            let words = text(Text::data(&format!("Picture {}", index + 1)));
            col![words, button(Told::Count(self.count - 1))]
        }
    }

    impl Component for Kept {
        type Command = Told;

        fn view(&self) -> Element<Told> {
            pager(self.shown, self.count, Told::Show, Self::page).dots(true).into_element()
        }

        fn run(&mut self, command: Told, _: &mut Cx<Kept>) {
            match command {
                Told::Show(page) => {
                    self.shown = page;
                    SHOWN.with_borrow_mut(|shown| shown.push(page));
                }
                Told::Count(count) => self.count = count,
            }
        }
    }

    fn shown() -> Vec<u32> {
        SHOWN.with_borrow_mut(std::mem::take)
    }

    #[test]
    fn when_the_last_page_goes_the_app_is_told_of_the_one_that_shows() {
        let mut app = TestApp::showing(Kept { shown: 4, count: 5 });
        shown();
        app.click(Role::Button, "Keep fewer");
        app.settle();
        app.expect(Role::Label, "Picture 4");
        assert_eq!(shown(), [3], "once");
        app.run(Told::Count(9));
        app.settle();
        app.expect(Role::Label, "Picture 4");
        assert!(shown().is_empty());
        app.run(Told::Count(1));
        app.settle();
        assert_eq!(shown(), [0]);
        app.expect_none(Role::Button, "Next");
    }

    #[test]
    fn the_keys_go_on_turning_from_a_button_on_the_page() {
        let mut app = TestApp::showing(Kept { shown: 0, count: 5 });
        app.find(Role::Button, "Keep fewer").perform(Action::Focus);
        app.press("Right");
        app.settle();
        app.press("Right");
        app.settle();
        app.expect(Role::Label, "Picture 3");
        assert!(app.find(Role::Button, "Keep fewer").has_focus(), "at the same place");
    }

    #[test]
    fn the_reader_hears_the_page_and_turns_it() {
        let mut app = TestApp::showing(Shots::default());
        app.announcements();
        app.find(Role::Group, "Page 1 of 3").perform(Action::Increment);
        let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
        assert_eq!(said, ["Page 2 of 3"]);
        app.expect(Role::Group, "Page 2 of 3");
    }

    #[test]
    fn many_pages_are_told_in_words_and_not_in_dots() {
        let mut app = TestApp::showing(Kept { shown: 2, count: 50 });
        app.resize(400, 120);
        app.settle();
        app.snapshot_in("pager-many", Variants::one(Scheme::Dark, 100, Direction::LeftToRight));
    }

    #[test]
    fn a_pager_in_its_variants() {
        let mut app = TestApp::showing(Shots(1));
        app.resize(260, 90);
        app.settle();
        app.snapshot_in("pager", Variants::ALL);
    }
}
