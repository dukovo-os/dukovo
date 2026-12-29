// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Settings draws itself, as the drawings have it: the round Back and
//! Forward, the line of words that is a link, the little screens and colors
//! that a setting is chosen by, and the light on the row that a search
//! found. What is pressed on its own is one widget, which differs in its
//! [`Face`]; a screen or a color to choose is a [`Sample`], which `DukUI`'s
//! choice presses.

use dukui::access::{Action, Node, Role, State};
use dukui::icon::decorative;
use dukui::layout::{Circle, Path, Point, Rect, RoundedRect, Size, Vector};
use dukui::render::{Painter, Shadow, StrokeStyle};
use dukui::style::{Color, Gradient, Outline, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, KeyCode, KeyPhase,
    LayoutCx, LookState, PaintCx, PointerButton, PointerEvent, PointerPhase, TextLayout, UpdateCx,
    Widget,
};
use dukui::{Commands, Element, IntoElement, Text, TextStyle};
use settings_file::desktop::Edge;

/// Back and Forward, across.
const ORB: f64 = 27.0;

/// The sign for a drive to take out, across.
const SIGN: f64 = 20.0;

/// A little screen, and the bar at its edge: as high as this at the top and
/// the bottom, and as wide at a side.
const SCREEN: Size = Size { width: 84.0, height: 52.0 };
const BAR: (f64, f64) = (7.0, 9.0);

/// The room between a screen and its name under it.
const NAMED: f64 = 4.0;

/// A color to choose, across.
const SWATCH: f64 = 28.0;

/// The round mark and the square of a color with its name, the room between
/// them, what is before the name in all and the room after it.
const DOT: f64 = 14.0;
const CHIP: f64 = 16.0;
const GAP: f64 = 8.0;
const BEFORE_NAME: f64 = DOT + GAP + CHIP + 6.0;
const AFTER_NAME: f64 = 14.0;

/// How high a pill is at least, and the room around its words.
const PILL: f64 = 26.0;
const IN_PILL: Size = Size { width: 26.0, height: 8.0 };

/// A pill's icon across, and the room that it and its gap take.
const PILL_ICON: f64 = 16.0;
const BEFORE_PILL: f64 = PILL_ICON + 6.0;

/// What something to press looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Face {
    /// The round button of a way through the pages: back, or forward.
    Orb {
        /// Whether it goes forward.
        forward: bool,
    },
    /// Small words in the color of a link.
    Link,
    /// Words in the color of a link, as large as those of a sentence.
    Word,
    /// The sign for a drive that can be taken out, a bar under a triangle.
    Eject,
    /// Small words in a round frame, one of several ways on from a page.
    Pill,
}

/// What one of several to choose from looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Sample {
    /// A screen with the taskbar at an edge, over its name.
    Screen(Edge),
    /// A color.
    Swatch(Color),
    /// A color after a round mark and before its name.
    Named(Color),
}

impl Sample {
    /// This as the item of a choice draws it, called `name`, marked if it is
    /// the `chosen` one.
    pub(crate) fn drawn<C: Commands>(self, name: Text, chosen: bool) -> Element<C> {
        <Sampled as Widget<C>>::element(Drawn { sample: self, name, chosen })
    }
}

/// The element of a [`Sample`].
#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    sample: Sample,
    name: Text,
    chosen: bool,
}

/// The widget half.
struct Sampled {
    drawn: Drawn,
    words: Option<Words>,
}

impl<C: Commands> Widget<C> for Sampled {
    type Element = Drawn;

    fn build(element: &Drawn, _cx: &mut BuildCx<'_>) -> Self {
        Sampled { drawn: element.clone(), words: None }
    }

    fn update(&mut self, element: &Drawn, cx: &mut UpdateCx<'_>) {
        if self.drawn == *element {
            return;
        }
        if self.drawn.name != element.name {
            cx.relayout();
        }
        self.drawn = element.clone();
        cx.repaint();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(match self.drawn.sample {
            Sample::Swatch(_) => Size::new(SWATCH, SWATCH),
            Sample::Named(_) => {
                let words = cx.words(&self.drawn.name);
                let laid = Words::laid(cx, &words, &TextStyle::body(), f64::INFINITY);
                let wide = BEFORE_NAME + self.words.insert(laid).size().width + AFTER_NAME;
                Size::new(wide, SWATCH)
            }
            Sample::Screen(_) => {
                let words = cx.words(&self.drawn.name);
                let laid = Words::laid(cx, &words, &TextStyle::caption(), SCREEN.width);
                let height = self.words.insert(laid).size().height;
                Size::new(SCREEN.width, SCREEN.height + NAMED + height)
            }
        })
    }

    fn baseline(&self) -> Option<f64> {
        self.words.as_ref().map(Words::baseline)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let look = Look { lit: false, down: false, chosen: self.drawn.chosen };
        match self.drawn.sample {
            Sample::Screen(at) => {
                screen(cx, painter, Rect::new(bounds.origin, SCREEN), look, at);
                if let Some(words) = &self.words {
                    let left = bounds.left() + (bounds.width() - words.size().width) / 2.0;
                    let at = Point::new(left, bounds.top() + SCREEN.height + NAMED);
                    let color = if look.chosen { Token::Text } else { Token::Muted };
                    words.draw(cx, painter, at, cx.color(color));
                }
            }
            Sample::Swatch(color) => {
                painter.fill(&RoundedRect::new(bounds.inset(2.0), 3.0), color);
                edge(cx, painter, bounds, look);
            }
            Sample::Named(color) => {
                if let Some(words) = &self.words {
                    named(cx, painter, look, color, words);
                }
            }
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

/// Words as a widget here lays them out: no wider than the room they were
/// given, in which they stand at the side that reading starts from.
struct Words {
    laid: TextLayout,
    room: f64,
}

impl Words {
    fn laid(cx: &LayoutCx<'_>, words: &str, style: &TextStyle, room: f64) -> Words {
        Words { laid: cx.layout_text(words, style, room.is_finite().then_some(room)), room }
    }

    fn size(&self) -> Size {
        Size::new(self.laid.width(), self.laid.height())
    }

    fn baseline(&self) -> f64 {
        self.laid.baseline()
    }

    /// Draws them with the top left corner of what shows at `at`.
    fn draw(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, at: Point, color: Color) {
        let before = match cx.direction() {
            Direction::RightToLeft if self.room.is_finite() => self.room - self.laid.width(),
            _ => 0.0,
        };
        cx.draw_text(painter, &self.laid, Point::new(at.x - before, at.y), color);
    }
}

/// Something to press, which sends a command.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Press<C> {
    face: Face,
    name: Text,
    command: C,
    /// Why it cannot be pressed, if it cannot.
    dimmed: Option<Text>,
    /// The icon before a pill's words.
    icon: Option<&'static str>,
}

/// Something named `name` that sends `command`.
pub(crate) fn press<C: Commands>(face: Face, name: Text, command: C) -> Press<C> {
    Press { face, name, command, dimmed: None, icon: None }
}

impl<C: Commands> Press<C> {
    /// It cannot be pressed, for the reason `why`, if there is one.
    pub(crate) fn dimmed(self, why: Option<Text>) -> Press<C> {
        Press { dimmed: why, ..self }
    }

    /// A pill has `icon` before its words.
    pub(crate) fn icon(self, icon: &'static str) -> Press<C> {
        Press { icon: Some(icon), ..self }
    }
}

impl<C: Commands> IntoElement<C> for Press<C> {
    fn into_element(self) -> Element<C> {
        let why = self.dimmed.clone();
        let orb = matches!(self.face, Face::Orb { .. });
        // A sign has no words of its own to be read by.
        let tip = (self.face == Face::Eject).then(|| self.name.clone());
        let icon = self.icon.map(decorative);
        let pressed = <Pressed<C> as Widget<C>>::element_with(self, icon);
        // The window's focus ring follows the outline.
        let pressed = if orb { pressed.clip(Outline::Circle) } else { pressed };
        match (tip, why) {
            (Some(name), why) => pressed.tooltip(why.unwrap_or(name)),
            (None, Some(why)) => pressed.description(why),
            (None, None) => pressed,
        }
    }
}

/// The widget half.
struct Pressed<C> {
    press: Press<C>,
    size: Size,
    words: Option<Words>,
    hovered: bool,
    held: bool,
}

impl<C: Commands> Pressed<C> {
    fn acts(&self) -> bool {
        self.press.dimmed.is_none()
    }

    fn send(&self, cx: &mut EventCx<'_, C>) -> Handled {
        if self.acts() {
            cx.send(self.press.command.clone());
        }
        Handled::Yes
    }

    fn pointer(&mut self, cx: &mut EventCx<'_, C>, pointer: &PointerEvent) -> Handled {
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let at = pointer.position();
        let inside =
            (0.0..self.size.width).contains(&at.x) && (0.0..self.size.height).contains(&at.y);
        let before = (self.hovered, self.held);
        match pointer.phase() {
            PointerPhase::Enter | PointerPhase::Move => self.hovered = inside,
            PointerPhase::Leave | PointerPhase::Cancel => {
                (self.hovered, self.held) = (false, false);
            }
            PointerPhase::Down if inside => (self.hovered, self.held) = (true, true),
            PointerPhase::Up => {
                let pressed = std::mem::take(&mut self.held);
                self.hovered = inside;
                if pressed && inside {
                    self.send(cx);
                }
            }
            _ => {}
        }
        if before != (self.hovered, self.held) {
            cx.repaint();
        }
        Handled::Yes
    }
}

impl<C: Commands> Widget<C> for Pressed<C> {
    type Element = Press<C>;

    fn build(element: &Press<C>, _cx: &mut BuildCx<'_>) -> Self {
        let size = Size::new(0.0, 0.0);
        Pressed { press: element.clone(), size, words: None, hovered: false, held: false }
    }

    fn update(&mut self, element: &Press<C>, cx: &mut UpdateCx<'_>) {
        if self.press == *element {
            return;
        }
        self.press = element.clone();
        if matches!(self.press.face, Face::Link | Face::Word) {
            cx.relayout();
        }
        cx.repaint();
        cx.accessibility_changed();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let mut lay = |width: f64| {
            let words = cx.words(&self.press.name);
            let style = match self.press.face {
                Face::Word => TextStyle::body(),
                _ => TextStyle::caption(),
            };
            let laid = Words::laid(cx, &words, &style, width);
            self.words.insert(laid).size()
        };
        self.size = room.fit(match self.press.face {
            Face::Orb { .. } => Size::new(ORB, ORB),
            Face::Link | Face::Word => lay(room.max_width()),
            Face::Eject => Size::new(SIGN, SIGN),
            Face::Pill => {
                let before = if self.press.icon.is_some() { BEFORE_PILL } else { 0.0 };
                let words = lay((room.max_width() - IN_PILL.width - before).max(0.0));
                let high = (words.height + IN_PILL.height).max(PILL);
                Size::new(words.width + IN_PILL.width + before, high)
            }
        });
        if self.press.icon.is_some() {
            let size = Size::new(PILL_ICON, PILL_ICON);
            cx.layout_child(0, Constraints::tight(size));
            let top = (self.size.height - PILL_ICON) / 2.0;
            cx.place_child(0, Point::new(IN_PILL.width / 2.0, top));
        }
        self.size
    }

    fn baseline(&self) -> Option<f64> {
        let words = self.words.as_ref()?;
        let above = match self.press.face {
            Face::Pill => (self.size.height - words.size().height) / 2.0,
            _ => 0.0,
        };
        Some(above + words.baseline())
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dim = if self.acts() { 1.0 } else { 0.45 };
        let look = Look { lit: self.hovered && self.acts(), down: self.held, chosen: false };
        painter.opacity(dim, |painter| match self.press.face {
            Face::Orb { forward } => orb(cx, painter, bounds, look, forward, self.acts()),
            Face::Link | Face::Word => {
                if let Some(words) = &self.words {
                    let color = if look.lit { Token::LinkHover } else { Token::Link };
                    words.draw(cx, painter, bounds.origin, cx.color(color));
                }
            }
            Face::Eject => eject(cx, painter, bounds, look),
            Face::Pill => {
                if let Some(words) = &self.words {
                    let before = self.press.icon.map_or(0.0, |_| BEFORE_PILL);
                    pill(cx, painter, bounds, look, words, before);
                    if before > 0.0 {
                        cx.paint_child(0, painter);
                    }
                }
            }
        });
    }

    fn focusable(&self) -> bool {
        self.acts()
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key)
                if key.phase() == KeyPhase::Down
                    && matches!(
                        key.code(),
                        KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                    ) =>
            {
                self.send(cx)
            }
            Event::Action(Action::Default) => self.send(cx),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_name(self.press.name.clone());
        node.set_role(match self.press.face {
            Face::Orb { .. } | Face::Eject | Face::Pill => Role::Button,
            Face::Link | Face::Word => Role::Link,
        });
        if self.acts() {
            node.add_action(Action::Default);
        } else {
            node.set_state(State::Disabled);
        }
    }
}

/// What the pointer does to something to press, and whether it is chosen.
#[derive(Clone, Copy)]
struct Look {
    lit: bool,
    down: bool,
    chosen: bool,
}

/// `stops` from the top of `bounds` to its bottom.
fn down(bounds: Rect, stops: [(f64, Color); 2]) -> Gradient {
    Gradient::linear(bounds.origin, Point::new(bounds.left(), bounds.bottom()), stops)
}

/// A round button with an arrow, blue while it goes anywhere.
fn orb(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
    look: Look,
    forward: bool,
    acts: bool,
) {
    let ball = Circle::new(bounds.center(), ORB / 2.0 - 1.0);
    let mut ink = Color::rgb8(255, 255, 255);
    if cx.scheme() == Scheme::HighContrast {
        ink = cx.color(Token::Text);
        painter.stroke(&ball, ink, &StrokeStyle::new(if look.lit { 3.0 } else { 1.5 }));
    } else {
        let light = Point::new(bounds.center().x, bounds.top() + bounds.height() * 0.3);
        let (from, to) = match (acts, look.lit) {
            (false, _) => (Color::rgb8(150, 158, 170), Color::rgb8(70, 78, 92)),
            (true, false) => (Color::rgb8(110, 178, 245), Color::rgb8(24, 78, 160)),
            (true, true) => (Color::rgb8(150, 206, 255), Color::rgb8(38, 104, 196)),
        };
        painter.fill(&ball, Gradient::radial(light, ORB * 0.75, [(0.0, from), (1.0, to)]));
        if look.down {
            painter.fill(&ball, Color::rgb8(0, 0, 0).with_alpha(0.2));
        }
        painter.stroke(&ball, Color::rgb8(214, 232, 255).with_alpha(0.7), &StrokeStyle::new(1.2));
    }
    // Forward is the way that reading goes.
    let right = forward == (cx.direction() == Direction::LeftToRight);
    let way = if right { 1.0 } else { -1.0 };
    let (tip, reach) = (Point::new(bounds.center().x + 5.5 * way, bounds.center().y), 4.5);
    let line = StrokeStyle::new(2.2);
    let mut arrow = Path::new();
    arrow.move_to(Point::new(tip.x - 11.0 * way, tip.y));
    arrow.line_to(tip);
    arrow.move_to(Point::new(tip.x - reach * way, tip.y - reach));
    arrow.line_to(tip);
    arrow.line_to(Point::new(tip.x - reach * way, tip.y + reach));
    painter.stroke(&arrow, ink, &line);
}

/// The sign of a drive to take out, on a light while the pointer is there.
fn eject(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, look: Look) {
    if look.lit {
        let color = cx.color(if look.down { Token::Sunken } else { Token::Pane });
        painter.fill(&RoundedRect::new(bounds, 4.0), color);
        edge(cx, painter, bounds, Look { chosen: false, ..look });
    }
    let middle = bounds.center();
    let at = |across: f64, down: f64| Point::new(middle.x + across, middle.y + down);
    let mut sign = Path::new();
    sign.move_to(at(0.0, -5.0));
    sign.line_to(at(5.5, 1.0));
    sign.line_to(at(-5.5, 1.0));
    sign.close();
    painter.fill(&sign, cx.color(Token::Text));
    painter.fill(&Rect::new(at(-5.5, 2.5), Size::new(11.0, 2.0)), cx.color(Token::Text));
}

/// Words in the middle of a round frame.
fn pill(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
    look: Look,
    words: &Words,
    before: f64,
) {
    let round = |inset: f64| RoundedRect::new(bounds.inset(inset), bounds.height() / 2.0 - inset);
    let ground = if look.down { Token::Sunken } else { Token::Pane };
    painter.fill(&round(0.0), cx.color(ground));
    let line = if look.lit { Token::Focus } else { Token::Border };
    painter.stroke(&round(0.5), cx.color(line), &StrokeStyle::new(1.0));
    let size = words.size();
    let (left, top) = ((bounds.width() - size.width) / 2.0, (bounds.height() - size.height) / 2.0);
    // The icon stands where reading starts.
    let shift = match cx.direction() {
        Direction::LeftToRight => before / 2.0,
        Direction::RightToLeft => -before / 2.0,
    };
    let at = Point::new(bounds.left() + left + shift, bounds.top() + top);
    words.draw(cx, painter, at, cx.color(Token::Text));
}

/// The line around one of several, which is thick around the one chosen.
fn edge(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, look: Look) {
    let (color, wide) = match look {
        Look { chosen: true, .. } => (cx.color(Token::Focus), 2.0),
        Look { lit: true, .. } => (cx.color(Token::Focus), 1.0),
        _ => (cx.color(Token::Border), 1.0),
    };
    let around = RoundedRect::new(bounds.inset(wide / 2.0), 4.0);
    painter.stroke(&around, color, &StrokeStyle::new(wide));
}

/// A round mark, filled where it is chosen, a little square of `color` and
/// its name, from the side that reading starts from.
fn named(cx: &PaintCx<'_>, painter: &mut Painter<'_>, look: Look, color: Color, words: &Words) {
    let bounds = cx.bounds();
    let mirrored = cx.direction() == Direction::RightToLeft;
    // Where something `wide` points wide begins that is `after` points on.
    let left = |after: f64, wide: f64| {
        if mirrored { bounds.right() - after - wide } else { bounds.left() + after }
    };
    let middle = bounds.top() + bounds.height() / 2.0;
    let round = Point::new(left(0.0, DOT) + DOT / 2.0, middle);
    let ring = if look.chosen { Token::Focus } else { Token::Muted };
    let around = Circle::new(round, DOT / 2.0 - 0.5);
    painter.stroke(&around, cx.color(ring), &StrokeStyle::new(1.0));
    if look.chosen {
        painter.fill(&Circle::new(round, DOT / 2.0 - 3.5), cx.color(Token::Focus));
    }
    let at = Point::new(left(DOT + GAP, CHIP), middle - CHIP / 2.0);
    let chip = RoundedRect::new(Rect::new(at, Size::new(CHIP, CHIP)), 3.0);
    painter.fill(&chip, color);
    // The edge tells black from a dark page and white from a light one.
    painter.stroke(&chip, cx.color(Token::Muted), &StrokeStyle::new(1.0));
    let size = words.size();
    let at = Point::new(left(BEFORE_NAME, size.width), middle - size.height / 2.0);
    words.draw(cx, painter, at, cx.color(Token::Text));
}

/// A screen with the bar along its edge `at`.
fn screen(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, look: Look, at: Edge) {
    let contrast = cx.scheme() == Scheme::HighContrast;
    let shape = RoundedRect::new(bounds, 4.0);
    let (high, wide) = BAR;
    let (across, along) = (Size::new(bounds.width(), high), Size::new(wide, bounds.height()));
    let corner = bounds.origin;
    let bar = match at {
        Edge::Bottom => Rect::new(Point::new(corner.x, bounds.bottom() - high), across),
        Edge::Top => Rect::new(corner, across),
        Edge::Left => Rect::new(corner, along),
        Edge::Right => Rect::new(Point::new(bounds.right() - wide, corner.y), along),
    };
    painter.clip(&shape, |painter| {
        if !contrast {
            let sky = [(0.0, Color::hex("#12305a")), (1.0, Color::hex("#0a1626"))];
            painter.fill(&bounds, down(bounds, sky));
        }
        let color = if contrast { cx.color(Token::Text) } else { Color::hex("#6fa9e6") };
        painter.fill(&bar, color);
    });
    edge(cx, painter, bounds, look);
}

/// Words in the blue of a heading, or in the amber of a warning.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Title {
    words: Text,
    style: TextStyle,
    color: Token,
    /// The heading's level for the screen reader; none for a warning.
    level: Option<u8>,
}

/// `words` in `style`, as a heading of `level` for the screen reader.
pub(crate) fn title(words: Text, style: TextStyle, level: u8) -> Title {
    Title { words, style, color: Token::Instruction, level: Some(level) }
}

/// A line in small print that warns.
pub(crate) fn warning(words: Text) -> Title {
    Title { words, style: TextStyle::caption(), color: Token::Warn, level: None }
}

impl<V: Commands> IntoElement<V> for Title {
    fn into_element(self) -> Element<V> {
        <Titled as Widget<V>>::element(self)
    }
}

/// The widget half.
struct Titled {
    title: Title,
    laid: Option<Words>,
}

impl<C: Commands> Widget<C> for Titled {
    type Element = Title;

    fn build(element: &Title, _cx: &mut BuildCx<'_>) -> Self {
        Titled { title: element.clone(), laid: None }
    }

    fn update(&mut self, element: &Title, cx: &mut UpdateCx<'_>) {
        if self.title != *element {
            self.title = element.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let words = cx.words(&self.title.words);
        let laid = Words::laid(cx, &words, &self.title.style, room.max_width());
        room.fit(self.laid.insert(laid).size())
    }

    fn baseline(&self) -> Option<f64> {
        self.laid.as_ref().map(Words::baseline)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let bounds = cx.bounds();
        let left = match cx.direction() {
            Direction::LeftToRight => bounds.left(),
            Direction::RightToLeft => bounds.right() - laid.size().width,
        };
        laid.draw(cx, painter, Point::new(left, bounds.top()), cx.color(self.title.color));
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        match self.title.level {
            Some(level) => node.set_heading_level(level),
            None => node.set_role(Role::Label),
        }
        node.set_name(self.title.words.clone());
    }
}

/// The mark between two steps of the path, which points the way it is read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Step;

impl<V: Commands> IntoElement<V> for Step {
    fn into_element(self) -> Element<V> {
        <Step as Widget<V>>::element(self)
    }
}

impl<C: Commands> Widget<C> for Step {
    type Element = Step;

    fn build(element: &Step, _cx: &mut BuildCx<'_>) -> Self {
        *element
    }

    fn update(&mut self, _element: &Step, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(7.0, 9.0))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let (from, to) = match cx.direction() {
            Direction::LeftToRight => (bounds.left(), bounds.right()),
            Direction::RightToLeft => (bounds.right(), bounds.left()),
        };
        let mut mark = Path::new();
        mark.move_to(Point::new(from, bounds.top()));
        mark.line_to(Point::new(to, bounds.center().y));
        mark.line_to(Point::new(from, bounds.bottom()));
        mark.close();
        painter.fill(&mark, cx.color(Token::Muted));
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

/// The six dots at which a row is taken to be dragged. All of the row can be
/// dragged, so they are nothing to press.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grip;

/// The dots of a row that can be dragged.
pub(crate) fn grip() -> Grip {
    Grip
}

impl<V: Commands> IntoElement<V> for Grip {
    fn into_element(self) -> Element<V> {
        <Grip as Widget<V>>::element(self)
    }
}

impl<C: Commands> Widget<C> for Grip {
    type Element = Grip;

    fn build(element: &Grip, _cx: &mut BuildCx<'_>) -> Self {
        *element
    }

    fn update(&mut self, _element: &Grip, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(8.0, 12.0))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let corner = cx.bounds().origin;
        for (across, down) in [(0, 0), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)] {
            let at = Point::new(
                corner.x + 2.0 + 4.0 * f64::from(across),
                corner.y + 2.0 + 4.0 * f64::from(down),
            );
            painter.fill(&Circle::new(at, 1.0), cx.color(Token::Muted));
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

/// What lies under an element, which is its own size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ground {
    /// A light under a row, for a moment after a search found it.
    Lit(bool),
    /// The dark of a box on the window's glass, for the path.
    Sunken,
    /// A card that lies flat on the page, as DukUI's own stands over it.
    Card,
    /// A line around a list.
    Edge,
    /// A line under a row of a list.
    Line,
    /// The amber of a row that warns, with a stripe where it starts.
    Care,
    /// The box around one of several pictures of one's own, thick around
    /// the chosen one.
    Picked(bool),
}

impl Ground {
    /// This under `row`.
    pub(crate) fn under<C: Commands>(self, row: impl IntoElement<C>) -> Element<C> {
        <Ground as Widget<C>>::element_with(self, [row.into_element()])
    }
}

/// How far the light reaches past the row.
const AROUND: f64 = 5.0;

/// How wide the stripe of a row that warns is.
const STRIPE: f64 = 3.0;

impl<C: Commands> Widget<C> for Ground {
    type Element = Ground;

    fn build(element: &Ground, _cx: &mut BuildCx<'_>) -> Self {
        *element
    }

    fn update(&mut self, element: &Ground, cx: &mut UpdateCx<'_>) {
        if self != element {
            *self = *element;
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.layout_child(0, room);
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let contrast = cx.scheme() == Scheme::HighContrast;
        match self {
            Ground::Lit(false) => {}
            Ground::Lit(true) => {
                let around = RoundedRect::new(bounds.inset(-AROUND), 4.0);
                let color = cx.color(Token::Focus);
                if contrast {
                    painter.stroke(&around, color, &StrokeStyle::new(2.0));
                } else {
                    let glow = Shadow::new(Vector::new(0.0, 0.0), 8.0, color.with_alpha(0.5));
                    painter.shadow(&around, &glow);
                    painter.fill(&around, cx.color(Token::Pane));
                }
            }
            // They are drawn over what is in the list.
            Ground::Edge | Ground::Line => {}
            Ground::Care => {
                painter.fill(&bounds, cx.color(Token::WarnSoft));
                let start = match cx.direction() {
                    Direction::RightToLeft => bounds.right() - STRIPE,
                    _ => bounds.left(),
                };
                let stripe =
                    Rect::new(Point::new(start, bounds.top()), Size::new(STRIPE, bounds.height()));
                painter.fill(&stripe, cx.color(Token::Warn));
            }
            Ground::Picked(chosen) => {
                painter.fill(&RoundedRect::new(bounds, 4.0), cx.color(Token::Pane));
                if *chosen {
                    cx.item(painter, LookState::default().selected(), bounds);
                }
                let look = Look { lit: false, down: false, chosen: *chosen };
                edge(cx, painter, bounds, look);
            }
            Ground::Card => {
                let ground = if contrast { Token::Background } else { Token::Pane };
                painter.fill(&RoundedRect::new(bounds, 4.0), cx.color(ground));
                let edge = RoundedRect::new(bounds.inset(0.5), 4.0);
                let line = StrokeStyle::new(if contrast { 2.0 } else { 1.0 });
                painter.stroke(&edge, cx.color(Token::Border), &line);
            }
            Ground::Sunken => {
                painter.fill(&RoundedRect::new(bounds, 2.0), cx.color(Token::Sunken));
                let edge = RoundedRect::new(bounds.inset(0.5), 2.0);
                painter.stroke(&edge, cx.color(Token::Border), &StrokeStyle::new(1.0));
            }
        }
        cx.paint_child(0, painter);
        let color = cx.color(Token::Border);
        match self {
            Ground::Edge => {
                let edge = RoundedRect::new(bounds.inset(0.5), 2.0);
                painter.stroke(&edge, color, &StrokeStyle::new(1.0));
            }
            Ground::Line => {
                let from = Point::new(bounds.left(), bounds.bottom() - 1.0);
                painter.fill(&Rect::new(from, Size::new(bounds.width(), 1.0)), color);
            }
            _ => {}
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
