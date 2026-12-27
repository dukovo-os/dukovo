// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The parts of the views over everything: a [`surface`] that takes the
//! keys before the field does, a [`spot`] that the pointer and the screen
//! reader act on, a [`backed`] ground for a label or a picture, a [`list`]
//! that the reader reads, and the layout [`at`] that puts each element at
//! a place worked out beforehand.

use dukui::access::{Action, Node, Role, State};
use dukui::layout::{Children, Layout, Point, Rect, RoundedRect, Size, layout};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Gradient, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, KeyCode, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, ScrollDelta, UpdateCx,
    Widget,
};
use dukui::{Commands, Element, IntoElement, Text};

use crate::panels::FILES;

/// How far a touchpad moves for one step, in logical pixels.
const NOTCH: f64 = 40.0;

/// How much of the field's own box its pill cuts off at each edge: its line
/// and its focus.
const CUT: f64 = 3.0;

/// How far the ember's glow reaches past what it is around.
pub(in super::super) const GLOW: f64 = 9.0;

/// Black that lets all but `share` of what is under it through.
fn black(share: f32) -> Color {
    Color::rgb8(0, 0, 0).with_alpha(share)
}

/// White that lets all but `share` of what is under it through.
fn white(share: f32) -> Color {
    Color::rgb8(255, 255, 255).with_alpha(share)
}

/// How an element lies in its box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) enum Lie {
    /// It fills the box.
    Fill,
    /// It is in the middle of it.
    Middle,
    /// It is at the start of it, in the middle of its height.
    Start,
}

/// The boxes of the elements of [`at`].
struct Boxes {
    size: Size,
    boxes: Vec<(Rect, Lie)>,
    mirrors: bool,
}

impl Layout for Boxes {
    fn size(&self, room: Constraints, _children: &mut Children<'_>) -> Size {
        room.fit(self.size)
    }

    fn place(&self, _bounds: Rect, children: &mut Children<'_>) {
        for (at, &(place, lie)) in self.boxes.iter().enumerate().take(children.len()) {
            let room = match lie {
                Lie::Fill => Constraints::tight(place.size),
                Lie::Middle | Lie::Start => Constraints::loose(place.size),
            };
            let size = children.measure(at, room);
            let left = match lie {
                Lie::Middle => (place.width() - size.width) / 2.0,
                Lie::Fill | Lie::Start => 0.0,
            };
            let top = (place.height() - size.height) / 2.0;
            let corner = Point::new(place.left() + left.floor(), place.top() + top.floor());
            children.place(at, corner, size);
        }
    }

    fn mirrors(&self) -> bool {
        self.mirrors
    }
}

/// The elements of `placed`, each in its box of a ground of `size`. The boxes
/// are mirrored in a language read from right to left only if `mirrors`,
/// which the places of windows on a screen are not.
pub(in super::super) fn at<C: Commands>(
    size: Size,
    mirrors: bool,
    placed: Vec<(Rect, Lie, Element<C>)>,
) -> Element<C> {
    let (boxes, children): (Vec<_>, Vec<_>) =
        placed.into_iter().map(|(place, lie, element)| ((place, lie), element)).unzip();
    layout(Boxes { size, boxes, mirrors }, children)
}

/// The inside of a label's pill: an icon and the words after it, which get
/// what the icon and the edges leave of the room, so that a long title ends
/// in an ellipsis and a short one makes a short pill.
struct Label {
    icon: f64,
    height: f64,
}

/// The pill's edges and the gap between its icon and its words.
const PILL_EDGE: f64 = 8.0;
const PILL_GAP: f64 = 6.0;

impl Layout for Label {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let fixed = 2.0 * PILL_EDGE + self.icon + PILL_GAP;
        let most = Size::new((room.max_width() - fixed).max(0.0), self.height);
        let words = children.measure(1, Constraints::loose(most));
        room.fit(Size::new(fixed + words.width, self.height))
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let square = Size::new(self.icon, self.icon);
        let icon = children.measure(0, Constraints::tight(square));
        // The pill lies on whole pixels of the screen, which may leave a part
        // of one less than its words asked for.
        let fixed = 2.0 * PILL_EDGE + self.icon + PILL_GAP - 1.0;
        let most = Size::new((bounds.width() - fixed).max(0.0), self.height);
        let words = children.measure(1, Constraints::loose(most));
        let middle = |height: f64| bounds.top() + ((bounds.height() - height) / 2.0).floor();
        let start = bounds.left() + PILL_EDGE;
        children.place(0, Point::new(start, middle(icon.height)), icon);
        let after = start + self.icon + PILL_GAP;
        children.place(1, Point::new(after, middle(words.height)), words);
    }
}

/// A label's `icon`, `side` to a side, with `words` after it, `height` high.
pub(in super::super) fn pill<C: Commands>(
    side: f64,
    height: f64,
    icon: Element<C>,
    words: Element<C>,
) -> Element<C> {
    layout(Label { icon: side, height }, [icon, words])
}

/// What a [`spot`] looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) enum Face {
    /// A card of Alt+Tab's panel.
    Card,
    /// A card of a button's previews.
    Preview,
    /// A line of its list.
    Line,
    /// A window of Spread, which the window server draws.
    Window,
    /// The round button that closes a window of Spread.
    Dot,
}

/// What a window's number and a point of its spot make.
type OnPoint<C> = fn(u64, (i32, i32)) -> C;

/// What they make with whether the spot is read from right to left.
type OnCorner<C> = fn(u64, (i32, i32), bool) -> C;

/// What the pointer does on a [`spot`]. Each is told the window's number, and
/// some the point of the spot.
#[derive(Debug)]
pub(in super::super) struct Acts<C> {
    /// The pointer moved over it.
    pub hover: Option<OnPoint<C>>,
    /// It was pressed.
    pub press: fn(u64) -> C,
    /// The middle button was pressed on it.
    pub middle: Option<fn(u64) -> C>,
    /// Its menu is asked for, and whether the spot's region is read from
    /// right to left, where its corner is mirrored.
    pub menu: Option<OnCorner<C>>,
}

impl<C> Clone for Acts<C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C> Copy for Acts<C> {}

/// Something that shows a window, built with [`spot`].
#[derive(Debug)]
pub(in super::super) struct Spot<C> {
    pub window: u64,
    pub face: Face,
    /// What the screen reader calls it.
    pub name: Text,
    pub chosen: bool,
    /// Its place among the items of the list, from 1, and how many there
    /// are; none for a button.
    pub position: Option<(usize, usize)>,
    pub acts: Acts<C>,
}

impl<C> Clone for Spot<C> {
    fn clone(&self) -> Self {
        Spot { name: self.name.clone(), ..*self }
    }
}

/// `spot` with `content` on it. Something held over it presses it, so that
/// its window comes to the front for a drop.
pub(in super::super) fn spot<C: Commands>(spot: Spot<C>, content: Element<C>) -> Element<C> {
    let (press, window, closes) = (spot.acts.press, spot.window, spot.face == Face::Dot);
    let element = Spotted::element_with(spot, [content]).read_as_one();
    if closes {
        return element;
    }
    element.spring_loaded(move || press(window)).springs_for(&FILES)
}

/// The widget half.
struct Spotted<C> {
    spot: Spot<C>,
    size: Size,
    hovered: bool,
    held: Option<PointerButton>,
}

fn point(at: Point) -> (i32, i32) {
    (at.x.floor() as i32, at.y.floor() as i32)
}

impl<C: Commands> Spotted<C> {
    fn pointer(&mut self, cx: &mut EventCx<'_, C>, pointer: &PointerEvent) -> Handled {
        let (spot, at) = (&self.spot, pointer.position());
        let inside =
            (0.0..self.size.width).contains(&at.x) && (0.0..self.size.height).contains(&at.y);
        let before = self.hovered;
        match pointer.phase() {
            PointerPhase::Enter | PointerPhase::Move => {
                self.hovered = inside;
                if let Some(hover) = spot.acts.hover.filter(|_| inside) {
                    cx.send(hover(spot.window, point(at)));
                }
            }
            PointerPhase::Leave | PointerPhase::Cancel => {
                (self.hovered, self.held) = (false, None);
            }
            PointerPhase::Down if pointer.button() == Some(PointerButton::Secondary) => {
                let right_to_left = cx.direction() == Direction::RightToLeft;
                match spot.acts.menu {
                    Some(menu) => cx.send(menu(spot.window, point(at), right_to_left)),
                    None => return Handled::No,
                }
            }
            PointerPhase::Down => self.held = pointer.button().or(Some(PointerButton::Primary)),
            PointerPhase::Up => match (self.held.take(), inside) {
                (Some(PointerButton::Primary), true) => cx.send((spot.acts.press)(spot.window)),
                (Some(PointerButton::Middle), true) => {
                    if let Some(middle) = spot.acts.middle {
                        cx.send(middle(spot.window));
                    }
                }
                _ => {}
            },
            _ => return Handled::No,
        }
        if before != self.hovered {
            cx.repaint();
        }
        Handled::Yes
    }
}

impl<C: Commands> Widget<C> for Spotted<C> {
    type Element = Spot<C>;

    fn build(element: &Spot<C>, _cx: &mut BuildCx<'_>) -> Self {
        Spotted { spot: element.clone(), size: Size::new(0.0, 0.0), hovered: false, held: None }
    }

    fn update(&mut self, element: &Spot<C>, cx: &mut UpdateCx<'_>) {
        if (self.spot.face, self.spot.chosen) != (element.face, element.chosen) {
            cx.repaint();
        }
        cx.accessibility_changed();
        self.spot = element.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.size = room.fit(cx.layout_child(0, room));
        cx.place_child(0, Point::new(0.0, 0.0));
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        match self.spot.face {
            Face::Card if self.spot.chosen => chosen_card(cx, painter, bounds),
            Face::Line if self.spot.chosen => chosen_line(cx, painter, bounds),
            Face::Dot => dot(cx, painter, bounds, self.hovered),
            Face::Preview if self.spot.chosen => hot_card(cx, painter, bounds),
            Face::Card | Face::Line | Face::Window | Face::Preview => {}
        }
        cx.paint_child(0, painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Action(Action::Default) => {
                cx.send((self.spot.acts.press)(self.spot.window));
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_name(self.spot.name.clone());
        node.add_action(Action::Default);
        match self.spot.position {
            Some((at, of)) => {
                node.set_role(Role::ListItem);
                node.set_position(at, of);
                if self.spot.chosen {
                    node.set_state(State::Selected);
                }
            }
            None => node.set_role(Role::Button),
        }
    }
}

/// The ember's edge along `rect`, `wide` thick, and its glow outside it. The
/// edge lies `outside` of the rectangle by so much of its width.
pub(in super::super) fn ember(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    rect: Rect,
    corner: f64,
    (wide, outside): (f64, f64),
) {
    let line = rect.inset(wide / 2.0 - outside);
    if cx.scheme() == Scheme::HighContrast {
        let edge = RoundedRect::new(line, corner);
        painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(wide + 1.0));
        return;
    }
    // Rings that fade stand for a shadow, which would also lie under what is
    // inside, and the inside is a window or a card that shows through.
    for ring in 1..GLOW as u32 {
        let out = f64::from(ring) + outside;
        let fade = 1.0 - ring as f32 / GLOW as f32;
        let color = Color::rgb8(255, 170, 80).with_alpha(0.6 * fade * fade);
        let shape = RoundedRect::new(rect.inset(-out + 0.5), corner + out);
        painter.stroke(&shape, color, &StrokeStyle::new(1.0));
    }
    let edge = RoundedRect::new(line, corner);
    painter.stroke(&edge, Color::hex("#ffb866"), &StrokeStyle::new(wide));
}

fn chosen_card(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    if cx.scheme() != Scheme::HighContrast {
        lit(painter, rect, 4.0);
    }
    ember(cx, painter, rect, 4.0, (1.0, 0.0));
}

/// The light on a card that is chosen.
fn lit(painter: &mut Painter<'_>, rect: Rect, corner: f64) {
    let top = Point::new(0.0, rect.top());
    let bottom = Point::new(0.0, rect.bottom());
    let fill = Gradient::linear(top, bottom, [(0.0, white(0.22)), (1.0, white(0.08))]);
    painter.fill(&RoundedRect::new(rect, corner), fill);
    let light = Rect::new(
        Point::new(rect.left() + 2.0, rect.top() + 1.0),
        Size::new(rect.width() - 4.0, 1.0),
    );
    painter.fill(&light, white(0.35));
}

/// The card of a preview that the pointer or the keyboard is on.
fn hot_card(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let edge = RoundedRect::new(rect.inset(0.5), 3.0);
    if cx.scheme() == Scheme::HighContrast {
        painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(2.0));
        return;
    }
    lit(painter, rect, 3.0);
    let line = Color::rgb8(190, 225, 255).with_alpha(0.55);
    painter.stroke(&edge, line, &StrokeStyle::new(1.0));
}

fn chosen_line(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let shape = RoundedRect::new(rect, 3.0);
    let line = StrokeStyle::new(1.0);
    let edge = RoundedRect::new(rect.inset(0.5), 3.0);
    if cx.scheme() == Scheme::HighContrast {
        painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(2.0));
        return;
    }
    painter.fill(&shape, white(0.16));
    painter.stroke(&edge, Color::rgb8(190, 225, 255).with_alpha(0.55), &line);
}

pub(in super::super) fn dot(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, lit: bool) {
    let round = RoundedRect::new(rect, rect.width() / 2.0);
    let edge = RoundedRect::new(rect.inset(0.5), rect.width() / 2.0 - 0.5);
    if cx.scheme() == Scheme::HighContrast {
        painter.fill(&round, cx.color(Token::Background));
        painter.stroke(
            &edge,
            cx.color(Token::Text),
            &StrokeStyle::new(if lit { 2.0 } else { 1.0 }),
        );
        return;
    }
    let (top, bottom) = if lit { ("#ff9d88", "#d8432e") } else { ("#e8826f", "#c0392b") };
    let red = [(0.0, Color::hex(top)), (1.0, Color::hex(bottom))];
    let from = Point::new(0.0, rect.top());
    let to = Point::new(0.0, rect.bottom());
    painter.fill(&round, Gradient::linear(from, to, red));
    painter.stroke(&edge, black(0.6), &StrokeStyle::new(1.0));
}

/// A ground that nothing is done on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) enum Backing {
    /// The dark box of a card's picture.
    Picture,
    /// The dark pill of a label.
    Pill,
    /// The pill of Spread's field.
    Field,
    /// Nothing: it cuts off the edge of what is on it, the box of the field
    /// in its pill.
    Cut,
    /// The ember around the chosen window of Spread, whose own box lies
    /// [`GLOW`] within.
    Ember,
}

/// `child` on `backing`.
pub(in super::super) fn backed<C: Commands>(backing: Backing, child: Element<C>) -> Element<C> {
    <Behind as Widget<C>>::element_with(backing, [child])
}

struct Behind(Backing);

impl<C: Commands> Widget<C> for Behind {
    type Element = Backing;

    fn build(element: &Backing, _cx: &mut BuildCx<'_>) -> Self {
        Behind(*element)
    }

    fn update(&mut self, element: &Backing, cx: &mut UpdateCx<'_>) {
        if self.0 != *element {
            self.0 = *element;
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(cx.layout_child(0, room));
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let contrast = cx.scheme() == Scheme::HighContrast;
        match self.0 {
            Backing::Field => field(cx, painter, bounds),
            Backing::Cut => {
                painter.clip(&bounds.inset(CUT), |painter| cx.paint_child(0, painter));
                return;
            }
            Backing::Picture => {
                let edge = if contrast { cx.color(Token::Text) } else { black(0.55) };
                if !contrast {
                    painter.fill(&RoundedRect::new(bounds, 2.0), Color::hex("#0f1622"));
                }
                let line = RoundedRect::new(bounds.inset(0.5), 1.5);
                painter.stroke(&line, edge, &StrokeStyle::new(1.0));
            }
            Backing::Pill => {
                let round = bounds.height() / 2.0;
                let shape = RoundedRect::new(bounds, round);
                if contrast {
                    painter.fill(&shape, cx.color(Token::Background));
                    let edge = RoundedRect::new(bounds.inset(0.5), round - 0.5);
                    painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(1.0));
                } else {
                    painter.fill(&shape, Color::rgb8(2, 6, 14).with_alpha(0.72));
                }
            }
            Backing::Ember => ember(cx, painter, bounds.inset(GLOW), 6.0, (2.0, 2.0)),
        }
        cx.paint_child(0, painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

/// The pill around the field and what is beside it.
fn field(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
    let round = bounds.height() / 2.0;
    let contrast = cx.scheme() == Scheme::HighContrast;
    let (fill, edge) = if contrast {
        (cx.color(Token::Background), cx.color(Token::Text))
    } else {
        // The dark theme's field, so that the field and the pill are one.
        (Color::hex("#0c1421"), Color::rgb8(160, 205, 255).with_alpha(0.45))
    };
    painter.fill(&RoundedRect::new(bounds, round), fill);
    let line = RoundedRect::new(bounds.inset(0.5), round - 0.5);
    painter.stroke(&line, edge, &StrokeStyle::new(1.0));
}

/// `child` as a list that the screen reader calls `name`.
pub(in super::super) fn list<C: Commands>(name: Text, child: Element<C>) -> Element<C> {
    <Listed as Widget<C>>::element_with(name, [child])
}

struct Listed(Text);

impl<C: Commands> Widget<C> for Listed {
    type Element = Text;

    fn build(element: &Text, _cx: &mut BuildCx<'_>) -> Self {
        Listed(element.clone())
    }

    fn update(&mut self, element: &Text, cx: &mut UpdateCx<'_>) {
        if self.0 != *element {
            self.0 = element.clone();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(cx.layout_child(0, room));
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_child(0, painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::List);
        node.set_name(self.0.clone());
    }
}

/// What a [`surface`] does with keys, the wheel and a press on nothing.
#[derive(Clone, Debug)]
pub(in super::super) struct Takes<C> {
    /// Each key, with whether Shift is held, and what it sends.
    pub keys: Vec<(KeyCode, bool, C)>,
    /// What any other key sends, if keys that are no other do something.
    pub any: Option<C>,
    /// Whether the arrows to the sides swap in a language read from right to
    /// left, as what they go through does.
    pub mirrors: bool,
    /// What a press on nothing sends.
    pub ground: Option<C>,
    /// What a step of the wheel sends, down or on for 1 and back for -1.
    pub wheel: Option<fn(i32) -> C>,
    /// Whether it takes the focus itself, where no field in it does.
    pub focus: bool,
    /// What the pointer's coming and going send.
    pub over: Option<(C, C)>,
}

/// Whether a held `key` asks again and again. Only keys that move the choice
/// do: a held Delete would close one window after another, as the choice goes
/// on to the next each time.
fn repeats(key: KeyCode) -> bool {
    matches!(
        key,
        KeyCode::ArrowLeft
            | KeyCode::ArrowRight
            | KeyCode::ArrowUp
            | KeyCode::ArrowDown
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Tab
            | KeyCode::Backquote
    )
}

/// `child`, whose keys and wheel `takes` has, whatever in it has the focus.
pub(in super::super) fn surface<C: Commands>(takes: Takes<C>, child: Element<C>) -> Element<C> {
    Surfaced::element_with(takes, [child])
}

struct Surfaced<C> {
    takes: Takes<C>,
    /// How far a touchpad moved that made no step yet.
    scrolled: f64,
}

impl<C: Commands> Surfaced<C> {
    /// What `key` sends. Alt may be held, as for the keys of Alt+Tab.
    fn command(&self, key: &KeyEvent, direction: Direction) -> Option<&C> {
        let held = key.modifiers();
        if held.control || held.logo {
            return None;
        }
        let right_to_left = self.takes.mirrors && direction == Direction::RightToLeft;
        let code = match key.code() {
            KeyCode::NumpadEnter => KeyCode::Enter,
            KeyCode::ArrowLeft if right_to_left => KeyCode::ArrowRight,
            KeyCode::ArrowRight if right_to_left => KeyCode::ArrowLeft,
            code => code,
        };
        let found =
            self.takes.keys.iter().find(|(of, shift, _)| (*of, *shift) == (code, held.shift));
        found.map(|(_, _, command)| command).or(self.takes.any.as_ref())
    }

    fn scroll(&mut self, cx: &mut EventCx<'_, C>, scroll: &ScrollDelta) -> Handled {
        let Some(wheel) = self.takes.wheel else { return Handled::No };
        let moved = scroll.delta().y;
        if scroll.precise() {
            self.scrolled += moved;
        } else {
            self.scrolled = moved.signum() * NOTCH;
        }
        // All the steps of one event go together: the window server grants one
        // request for what the person did, so a second step would be lost.
        let steps = (self.scrolled / NOTCH).trunc();
        if steps != 0.0 {
            cx.send(wheel(steps as i32));
            self.scrolled -= steps * NOTCH;
        }
        Handled::Yes
    }
}

impl<C: Commands> Widget<C> for Surfaced<C> {
    type Element = Takes<C>;

    fn build(element: &Takes<C>, _cx: &mut BuildCx<'_>) -> Self {
        Surfaced { takes: element.clone(), scrolled: 0.0 }
    }

    fn update(&mut self, element: &Takes<C>, _cx: &mut UpdateCx<'_>) {
        self.takes = element.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(cx.layout_child(0, room));
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_child(0, painter);
    }

    fn focusable(&self) -> bool {
        self.takes.focus
    }

    fn wants_first(&self, key: &KeyEvent) -> bool {
        // The direction is not known here; a table with one arrow to a side
        // has both.
        self.command(key, Direction::LeftToRight).is_some()
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Key(key) => {
                let Some(command) = self.command(key, cx.direction()).cloned() else {
                    return Handled::No;
                };
                // Its release is the panel's too, or the field would hear of
                // a key that it never saw go down.
                let held = key.phase() == KeyPhase::Repeat && repeats(key.code());
                if held || key.phase() == KeyPhase::Down {
                    cx.send(command);
                }
                Handled::Yes
            }
            Event::Scroll(scroll) => self.scroll(cx, scroll),
            Event::Pointer(pointer) if pointer.phase() == PointerPhase::Leave => {
                if let Some((_, go)) = self.takes.over.clone() {
                    cx.send(go);
                }
                Handled::No
            }
            Event::Pointer(pointer)
                if matches!(pointer.phase(), PointerPhase::Enter | PointerPhase::Move) =>
            {
                if let Some((come, _)) = self.takes.over.clone() {
                    cx.send(come);
                }
                Handled::No
            }
            Event::Pointer(pointer)
                if pointer.phase() == PointerPhase::Down
                    && pointer.button() == Some(PointerButton::Primary) =>
            {
                match self.takes.ground.clone() {
                    Some(ground) => {
                        cx.send(ground);
                        Handled::Yes
                    }
                    None => Handled::No,
                }
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_key_asks_again_only_where_it_moves_the_choice() {
        for key in [KeyCode::Tab, KeyCode::Backquote, KeyCode::ArrowLeft, KeyCode::PageDown] {
            assert!(repeats(key), "{key:?}");
        }
        let once = [KeyCode::Delete, KeyCode::Enter, KeyCode::F2, KeyCode::Escape, KeyCode::F10];
        for key in once {
            assert!(!repeats(key), "{key:?}");
        }
    }
}
