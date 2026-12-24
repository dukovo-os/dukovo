// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is pressed on the desktop's panels: the Super button, an app's
//! button, a tile of the Super menu. They differ in their [`Face`] and are
//! pressed in one way: the primary button or Enter, the middle button or
//! Shift for a window more, Ctrl and Shift for the administrator.

use dukui::access::{Action, Node, Role, State};
use dukui::layout::{Circle, Point, Rect, RoundedRect, Size, Vector};
use dukui::render::{Painter, Shadow, StrokeStyle, Transform};
use dukui::style::{Color, Gradient, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, KeyCode, KeyEvent, KeyPhase, LayoutCx,
    LookState, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement, Text};
use settings_file::desktop::Edge;
use window_protocols::shell::Progress;

use super::held::SWIPE;
use super::on_button::{badge, progress, starting};
use super::{black, shine, white};

/// The corners of a button on the taskbar, and of a place in the Super menu.
const CORNER: f64 = 4.0;

/// How far behind a button the edge of the next window of its app stands.
const STACK: f64 = 3.0;

/// How far a button is dragged away from the edge of the screen for its
/// menu.
const LIFT: f64 = 24.0;

/// How far under the top of its plate the badge of a sign is: over the
/// sign's corner.
const BADGE_DOWN: f64 = 2.0;

/// How the button of an app looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppFace {
    /// How many windows' edges it shows, itself among them: none for an
    /// app that has no window.
    pub edges: u8,
    /// One of its windows has the keyboard.
    pub active: bool,
    /// One of its windows wants the person.
    pub attention: bool,
    /// How much of it is filled while the app starts, up to 1.
    pub filled: Option<f32>,
    /// The color it glows in under the pointer, which is its icon's own.
    pub glow: Color,
    /// How far something of its windows is, of
    /// [`WHOLE`](window_protocols::shell::WHOLE).
    pub progress: Option<(Progress, u32)>,
    /// Where the moving part of a busy button is, up to 1.
    pub phase: f32,
}

impl AppFace {
    /// The white of its plate, from the top to the middle and from there to
    /// the bottom, for the words on it: none for an app that has no window.
    #[must_use]
    pub fn white(&self) -> [f32; 4] {
        match self {
            // As light as its amber is.
            AppFace { attention: true, .. } => [0.75, 0.57, 0.57, 0.4],
            AppFace { edges: 0, .. } => [0.0; 4],
            AppFace { active: true, .. } => [0.45, 0.18, 0.10, 0.28],
            _ => [0.28, 0.08, 0.02, 0.12],
        }
    }
}

/// What a plate looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Face {
    /// The Super button. It is lit while the pointer or the keyboard is on
    /// it, and while its menu is open.
    Orb {
        /// How large its ball is, across.
        across: f64,
    },
    /// An app's button on the taskbar.
    App(AppFace),
    /// An icon of the notification area, or the clock.
    Tray,
    /// One with a badge, which is its second child, as the bell.
    Counted,
    /// The strip at the taskbar's end that clears the desk.
    Clear,
    /// A tile or a row on a sheet, as an item of a list.
    Item,
    /// A tile of the quick settings, which is on or not.
    Tile(bool),
    /// A place or the person's name, in the Super menu.
    Place,
    /// A small button on a panel's frame, such as Lock.
    Button,
    /// What closes a dialog, on its frame.
    Close,
    /// The number of what waits in an app, on its button.
    Badge,
}

/// Something to press, built with [`plate`].
#[derive(Clone, Debug, PartialEq)]
pub struct Plate<C> {
    face: Face,
    name: Text,
    /// None for a mark, which is only looked at.
    press: Option<C>,
    another: Option<C>,
    administrator: Option<C>,
    swiped: Option<C>,
    role: Role,
    expanded: Option<bool>,
    checked: Option<bool>,
    chosen: bool,
    focusable: bool,
    at_once: bool,
    /// Whether the right button presses it too, as it has no menu.
    either: bool,
    position: Option<(usize, usize)>,
    /// How long a point of the screen is in the lengths of the panel.
    point: f64,
    /// What the pointer's coming and going send.
    rests: Option<(C, C)>,
    /// The edge of the screen that its panel lies at.
    edge: Edge,
    /// What the arrows to that edge and away from it send.
    arrows: Option<C>,
    /// What a drag away from that edge sends.
    lifts: Option<C>,
    /// What the button that opens its menu sends as it goes down.
    menus: Option<C>,
}

/// A plate with `face`, which the screen reader calls `name`, and which
/// sends `press`.
pub fn plate<C: Commands>(face: Face, name: Text, press: C) -> Plate<C> {
    Plate { press: Some(press), role: Role::Button, ..mark(face, name) }
}

/// A plate that is not pressed: what is on it is a mark of how something
/// is, which the keyboard reaches for its tip.
pub fn mark<C: Commands>(face: Face, name: Text) -> Plate<C> {
    Plate {
        face,
        name,
        press: None,
        another: None,
        administrator: None,
        swiped: None,
        role: Role::Image,
        expanded: None,
        checked: None,
        chosen: false,
        focusable: true,
        at_once: false,
        either: false,
        position: None,
        point: 1.0,
        rests: None,
        edge: Edge::Bottom,
        arrows: None,
        lifts: None,
        menus: None,
    }
}

impl<C: Commands> Plate<C> {
    /// Sends `command` for the middle button and for a press with Shift.
    #[must_use]
    pub fn another(self, command: C) -> Plate<C> {
        Plate { another: Some(command), ..self }
    }

    /// Sends `command` for a press with Ctrl and Shift.
    #[must_use]
    pub fn administrator(self, command: C) -> Plate<C> {
        Plate { administrator: Some(command), ..self }
    }

    /// Sends `command` for a drag to a side, which is no press then.
    #[must_use]
    pub fn swiped(self, command: C) -> Plate<C> {
        Plate { swiped: Some(command), ..self }
    }

    /// It opens something, which is open or not.
    #[must_use]
    pub fn opens(self, open: bool) -> Plate<C> {
        Plate { expanded: Some(open), role: Role::PopupButton, ..self }
    }

    /// It turns something on and off, which is `on` or not.
    #[must_use]
    pub fn turns(self, on: bool) -> Plate<C> {
        Plate { checked: Some(on), role: Role::ToggleButton, ..self }
    }

    /// A part of the plate under it that is pressed like it, which the
    /// screen reader and the keyboard pass over.
    #[must_use]
    pub fn unsaid(self) -> Plate<C> {
        Plate { role: Role::Group, focusable: false, ..self }
    }

    /// The right button presses it too: what it opens is its menu.
    #[must_use]
    pub fn either(self) -> Plate<C> {
        Plate { either: true, ..self }
    }

    /// Acts as the button goes down, not up, as what opens a menu does.
    #[must_use]
    pub fn at_once(self) -> Plate<C> {
        Plate { at_once: true, ..self }
    }

    /// One of a menu's items, number `at` from 1 of `of`. The keyboard
    /// stays in the menu's field, and the item it is on is `chosen`.
    #[must_use]
    pub fn item(self, chosen: bool, (at, of): (usize, usize)) -> Plate<C> {
        let role = Role::ListItem;
        Plate { chosen, role, focusable: false, position: Some((at, of)), ..self }
    }

    /// Out of the keyboard's order, for what the menu around it reaches in
    /// its own way, or a key does. `chosen` says that it is reached.
    #[must_use]
    pub fn reached(self, chosen: bool) -> Plate<C> {
        Plate { chosen, focusable: false, ..self }
    }

    /// Its face is drawn in the points of the screen, each `point` long
    /// here, on a panel that the person's text size does not make larger.
    #[must_use]
    pub fn in_points(self, point: f64) -> Plate<C> {
        Plate { point, ..self }
    }

    /// Sends `come` when the pointer comes onto it and `go` when it leaves.
    #[must_use]
    pub fn rests(self, come: C, go: C) -> Plate<C> {
        Plate { rests: Some((come, go)), ..self }
    }

    /// It is on a panel at `edge` of the screen, which is the bottom one
    /// where this is not said.
    #[must_use]
    pub fn at_edge(self, edge: Edge) -> Plate<C> {
        Plate { edge, ..self }
    }

    /// Sends `command` for the arrows to the edge of the screen and away
    /// from it: up and down, but for a panel at a side.
    #[must_use]
    pub fn arrows(self, command: C) -> Plate<C> {
        Plate { arrows: Some(command), ..self }
    }

    /// Sends `command` for a drag by [`LIFT`] points away from the edge of
    /// the screen, in place of the press.
    #[must_use]
    pub fn lifts(self, command: C) -> Plate<C> {
        Plate { lifts: Some(command), ..self }
    }

    /// Sends `command` as the button that opens the menu around it goes
    /// down, for what else shows over it and is to make room.
    #[must_use]
    pub fn menus(self, command: C) -> Plate<C> {
        Plate { menus: Some(command), ..self }
    }

    /// With `content` on it, of which the second part shows only while it
    /// is lit.
    pub fn holds<const N: usize>(self, content: [Element<C>; N]) -> Element<C> {
        // The reader says the plate's name, not the parts of its content,
        // and the taskbar's have no room for a ring around them.
        Pressed::element_with(self, content).read_as_one().own_focus_ring()
    }
}

/// The widget half.
struct Pressed<C> {
    plate: Plate<C>,
    size: Size,
    hovered: bool,
    /// The button that went down on it and has not come up.
    held: Option<PointerButton>,
    /// Where that was.
    from: Point,
}

/// How a plate was pressed.
#[derive(Clone, Copy)]
struct How {
    middle: bool,
    control: bool,
    shift: bool,
}

impl<C: Commands> Pressed<C> {
    /// How far `at` is from where the button went down, away from the edge
    /// of the screen.
    fn lifted_to(&self, at: Point) -> f64 {
        let (across, down) = (at.x - self.from.x, at.y - self.from.y);
        match self.plate.edge {
            Edge::Bottom => -down,
            Edge::Top => down,
            Edge::Left => across,
            Edge::Right => -across,
        }
    }

    /// Whether `code` is an arrow to the edge of the screen or away from it.
    fn is_arrow(&self, code: KeyCode) -> bool {
        match code {
            KeyCode::ArrowUp | KeyCode::ArrowDown => !self.plate.edge.is_side(),
            KeyCode::ArrowLeft | KeyCode::ArrowRight => self.plate.edge.is_side(),
            _ => false,
        }
    }

    fn command(&self, how: How) -> Option<C> {
        let plate = &self.plate;
        match how {
            How { control: true, shift: true, .. } if plate.administrator.is_some() => {
                plate.administrator.clone()
            }
            How { middle: true, .. } => plate.another.clone(),
            How { shift: true, .. } if plate.another.is_some() => plate.another.clone(),
            _ => plate.press.clone(),
        }
    }

    fn press(&self, cx: &mut EventCx<'_, C>, how: How) {
        if let Some(command) = self.command(how) {
            cx.send(command);
        }
    }

    fn pointer(&mut self, cx: &mut EventCx<'_, C>, pointer: &PointerEvent) -> Handled {
        let button = pointer.button();
        let middle = button == Some(PointerButton::Middle);
        let pressed = match button {
            Some(PointerButton::Primary) => self.plate.press.is_some(),
            Some(PointerButton::Middle) => self.plate.another.is_some(),
            Some(PointerButton::Secondary) => self.plate.either,
            Some(_) => false,
            None => true,
        };
        if !pressed {
            // Its menu, or nothing.
            if button == Some(PointerButton::Secondary)
                && pointer.phase() == PointerPhase::Down
                && let Some(command) = self.plate.menus.clone()
            {
                cx.send(command);
            }
            return Handled::No;
        }
        let at = pointer.position();
        let inside =
            (0.0..self.size.width).contains(&at.x) && (0.0..self.size.height).contains(&at.y);
        let before = (self.hovered, self.held);
        let held = pointer.modifiers();
        let how = How { middle, control: held.control, shift: held.shift };
        let lifted = self.held == Some(PointerButton::Primary)
            && pointer.phase() == PointerPhase::Move
            && self.lifted_to(at) >= LIFT;
        if let Some(command) = self.plate.lifts.clone().filter(|_| lifted) {
            self.held = None;
            cx.send(command);
        }
        match pointer.phase() {
            PointerPhase::Enter | PointerPhase::Move => self.hovered = inside,
            PointerPhase::Leave | PointerPhase::Cancel => {
                (self.hovered, self.held) = (false, None);
            }
            PointerPhase::Down if inside => {
                self.hovered = true;
                self.held = Some(button.unwrap_or(PointerButton::Primary));
                self.from = at;
                if self.plate.at_once {
                    self.press(cx, how);
                }
            }
            PointerPhase::Up => {
                let pressed = self.held.take().is_some();
                self.hovered = inside;
                let swiped = (at.x - self.from.x).abs() > SWIPE;
                if let Some(command) = self.plate.swiped.clone().filter(|_| pressed && swiped) {
                    cx.send(command);
                } else if pressed && inside && !self.plate.at_once {
                    self.press(cx, how);
                }
            }
            _ => {}
        }
        if before.0 != self.hovered
            && let Some((come, go)) = &self.plate.rests
        {
            cx.send(if self.hovered { come.clone() } else { go.clone() });
        }
        if before != (self.hovered, self.held) {
            cx.repaint();
        }
        Handled::Yes
    }
}

impl<C: Commands> Widget<C> for Pressed<C> {
    type Element = Plate<C>;

    fn build(element: &Plate<C>, _cx: &mut BuildCx<'_>) -> Self {
        Pressed {
            plate: element.clone(),
            size: Size::new(0.0, 0.0),
            hovered: false,
            held: None,
            from: Point::new(0.0, 0.0),
        }
    }

    fn update(&mut self, element: &Plate<C>, cx: &mut UpdateCx<'_>) {
        if self.plate == *element {
            return;
        }
        let drawn = |plate: &Plate<C>| (plate.face, plate.chosen, plate.expanded);
        if drawn(&self.plate) != drawn(element) {
            cx.repaint();
        }
        cx.accessibility_changed();
        self.plate = element.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        // What is on it lies in its middle, or fills it where it is told to.
        let children: Vec<Size> =
            (0..cx.child_count()).map(|child| cx.layout_child(child, room.loosen())).collect();
        let most = children.iter().fold(Size::new(0.0, 0.0), |most, size| {
            Size::new(most.width.max(size.width), most.height.max(size.height))
        });
        self.size = room.fit(most);
        for (child, size) in children.iter().enumerate() {
            let mut at = Point::new(
                (self.size.width - size.width) / 2.0,
                (self.size.height - size.height) / 2.0,
            );
            // A badge is in the top corner at the end, of the icon where a
            // title is beside it, which the layout mirrors with the rest.
            let badge = match self.plate.face {
                Face::App(_) => Some((self.size.width.min(self.size.height), 0.0)),
                Face::Counted => Some((self.size.width, BADGE_DOWN * self.plate.point)),
                _ => None,
            };
            if let Some((end, down)) = badge.filter(|_| child == 1) {
                at = Point::new(end - size.width, down);
            }
            cx.place_child(child, at);
        }
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        // What is under it shows all of it.
        if self.plate.role == Role::Group {
            return;
        }
        let bounds = cx.bounds();
        let state = Look {
            lit: self.hovered || self.plate.chosen || self.plate.expanded == Some(true),
            down: self.hovered && self.held.is_some(),
        };
        let (face, point) = (self.plate.face, self.plate.point);
        let corner = Point::new(bounds.left() / point, bounds.top() / point);
        let size = Size::new(bounds.width() / point, bounds.height() / point);
        let bounds = Rect::new(corner, size);
        painter.transform(Transform::scale(point), |painter| match face {
            Face::Orb { across } => orb(cx, painter, (bounds, across), state),
            Face::App(face) => app(cx, painter, bounds, &face, self.hovered),
            Face::Tray | Face::Counted => tray(cx, painter, bounds, state),
            Face::Clear => clear(cx, painter, bounds, state),
            Face::Item => {
                let selected = self.plate.chosen;
                let look = LookState { hovered: state.lit, selected, ..LookState::default() };
                cx.item(painter, look, bounds);
            }
            Face::Tile(on) => tile(cx, painter, bounds, state, on),
            Face::Place => place(cx, painter, bounds, state),
            Face::Button => button(cx, painter, bounds, state),
            Face::Close => close(cx, painter, bounds, state),
            Face::Badge => badge(cx, painter, bounds),
        });
        let shown = match face {
            // Nothing is on it.
            Face::Clear => 0,
            Face::Orb { .. } if state.lit || cx.ringed() => 2,
            Face::App(_) | Face::Counted => 2,
            _ => 1,
        };
        for child in 0..shown {
            let selected = face == Face::Item && self.plate.chosen || face == Face::Tile(true);
            cx.paint_child_of_item(child, selected, painter);
        }
        painter.transform(Transform::scale(point), |painter| {
            let mut edge = RoundedRect::new(bounds.inset(1.0), CORNER - 1.0);
            match face {
                Face::App(AppFace { active: true, .. }) => ember(cx, painter, bounds),
                Face::Orb { across } => {
                    edge = RoundedRect::new(ball(bounds, across, 0.0), across / 2.0);
                    if state.down {
                        painter.fill(&edge, black(0.18));
                    }
                }
                _ => {}
            }
            if cx.ringed() {
                cx.focus_ring(painter, &edge);
            }
        });
    }

    fn focusable(&self) -> bool {
        self.plate.focusable
    }

    fn wants_first(&self, key: &KeyEvent) -> bool {
        // Before the row moves the focus by them.
        self.plate.arrows.is_some() && self.is_arrow(key.code())
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key)
                if key.phase() == KeyPhase::Down
                    && self.plate.press.is_some()
                    && matches!(
                        key.code(),
                        KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                    ) =>
            {
                let held = key.modifiers();
                self.press(cx, How { middle: false, control: held.control, shift: held.shift });
                Handled::Yes
            }
            Event::Key(key)
                if key.phase() == KeyPhase::Down
                    && self.plate.arrows.is_some()
                    && self.is_arrow(key.code()) =>
            {
                if let Some(command) = self.plate.arrows.clone() {
                    cx.send(command);
                }
                Handled::Yes
            }
            Event::Action(Action::Default) => {
                self.press(cx, How { middle: false, control: false, shift: false });
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(self.plate.role);
        node.set_name(self.plate.name.clone());
        if self.plate.press.is_some() {
            node.add_action(Action::Default);
        }
        if let Some(open) = self.plate.expanded {
            node.set_state(if open { State::Expanded } else { State::Collapsed });
        }
        if self.plate.checked == Some(true) {
            node.set_state(State::Checked);
        }
        // The reader hears which app has the keyboard, as the ember shows it.
        let active = matches!(self.plate.face, Face::App(AppFace { active: true, .. }));
        if self.plate.chosen || active {
            node.set_state(State::Selected);
        }
        if let Some((at, of)) = self.plate.position {
            node.set_position(at, of);
        }
    }
}

/// What the pointer and the menu around it do to a plate.
#[derive(Clone, Copy)]
struct Look {
    lit: bool,
    down: bool,
}

/// The square around the Super button's ball, `across` it and `more` larger
/// to each side.
fn ball(bounds: Rect, across: f64, more: f64) -> Rect {
    let half = across / 2.0 + more;
    let corner = Point::new(bounds.center().x - half, bounds.center().y - half);
    Rect::new(corner, Size::new(2.0 * half, 2.0 * half))
}

/// What lies around the Super button's ball, which is a picture.
fn orb(cx: &PaintCx<'_>, painter: &mut Painter<'_>, (bounds, across): (Rect, f64), state: Look) {
    let lit = state.lit || cx.ringed();
    let ball = Circle::new(bounds.center(), across / 2.0);
    if cx.scheme() == Scheme::HighContrast {
        if lit {
            let edge = Circle::new(bounds.center(), across / 2.0 + 2.0);
            painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(2.0));
        }
    } else {
        let light = Vector::new(0.0, 0.0);
        let shadow = if lit {
            let around = Circle::new(bounds.center(), across / 2.0 + 1.0);
            let glow = Color::rgb8(140, 210, 255).with_alpha(0.9);
            painter.shadow(&around, &Shadow::new(light, 12.0, glow));
            Shadow::new(light, 4.0, glow)
        } else {
            Shadow::new(light, 6.0, black(0.6))
        };
        painter.shadow(&ball, &shadow);
    }
}

fn app(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, face: &AppFace, hovered: bool) {
    let line = StrokeStyle::new(1.0);
    if cx.scheme() == Scheme::HighContrast {
        let color = cx.color(if face.attention { Token::Accent } else { Token::Text });
        if face.edges > 0 || hovered || face.attention {
            let wide = if face.active || face.attention { 3.0 } else { 1.0 };
            let edge = RoundedRect::new(bounds.inset(wide / 2.0), CORNER);
            painter.stroke(&edge, color, &StrokeStyle::new(wide));
        }
        for behind in 1..face.edges {
            stacked(painter, bounds, behind, color);
        }
        fills(cx, painter, bounds, face);
        return;
    }
    let shape = RoundedRect::new(bounds, CORNER);
    if face.edges > 0 || face.attention {
        for behind in 1..face.edges {
            stacked(painter, bounds, behind, white(0.45));
        }
        let fill = if face.attention {
            let from = Color::rgb8(255, 190, 110).with_alpha(0.75);
            let to = Color::rgb8(255, 140, 40).with_alpha(0.4);
            super::down(&bounds, [(0.0, from), (1.0, to)])
        } else {
            shine(&bounds, face.white())
        };
        painter.fill(&shape, fill);
        painter.stroke(&RoundedRect::new(bounds.inset(1.5), CORNER - 1.5), white(0.35), &line);
        let edge =
            if face.attention { Color::rgb8(80, 40, 0).with_alpha(0.7) } else { black(0.55) };
        painter.stroke(&RoundedRect::new(bounds.inset(0.5), CORNER - 0.5), edge, &line);
    }
    painter.clip(&shape, |painter| {
        fills(cx, painter, bounds, face);
        if hovered {
            let under = Point::new(bounds.center().x, bounds.bottom());
            let glow = [(0.0, face.glow.with_alpha(0.8)), (0.75, face.glow.with_alpha(0.0))];
            painter.fill(&bounds, Gradient::radial(under, bounds.width() * 0.7, glow));
        }
    });
}

/// How far the app of the button at `bounds` has started, and how far
/// something of its windows is.
fn fills(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, face: &AppFace) {
    if let Some(share) = face.filled {
        starting(cx, painter, bounds, share);
    }
    if let Some(of) = face.progress {
        progress(cx, painter, bounds, of, face.phase);
    }
}

/// The edge of the window number `behind` behind the button at `bounds`, at
/// its right.
fn stacked(painter: &mut Painter<'_>, bounds: Rect, behind: u8, color: Color) {
    let off = f64::from(behind) * STACK;
    let place = Rect::new(
        Point::new(bounds.right() + off - STACK, bounds.top() + off),
        Size::new(STACK, bounds.height() - 2.0 * off),
    );
    let line =
        Rect::new(Point::new(place.right() - 1.0, place.top()), Size::new(1.0, place.height()));
    painter.fill(&line, color);
}

/// The warm line under the button of the window that has the keyboard.
fn ember(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
    if cx.scheme() == Scheme::HighContrast {
        return;
    }
    let line = Rect::new(
        Point::new(bounds.left() + 9.0, bounds.bottom() - 4.0),
        Size::new((bounds.width() - 18.0).max(0.0), 3.0),
    );
    let line = RoundedRect::new(line, 1.5);
    let glow = Color::rgb8(255, 170, 80).with_alpha(0.9);
    painter.shadow(&line, &Shadow::new(Vector::new(0.0, 0.0), 7.0, glow));
    painter.fill(&line, Color::hex("#ffc67e"));
}

fn tray(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, state: Look) {
    if !state.lit {
        return;
    }
    let edge = RoundedRect::new(bounds.inset(0.5), 3.0);
    if cx.scheme() == Scheme::HighContrast {
        painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(1.0));
        return;
    }
    painter.fill(&RoundedRect::new(bounds, 3.0), white(if state.down { 0.25 } else { 0.15 }));
    painter.stroke(&edge, white(0.3), &StrokeStyle::new(1.0));
}

fn clear(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, state: Look) {
    // It begins with a line, at its left or, at the foot of a column, its top.
    let lies = bounds.width() > bounds.height();
    let (line, after) = if lies {
        (Size::new(bounds.width(), 1.0), Vector::new(0.0, 1.0))
    } else {
        (Size::new(1.0, bounds.height()), Vector::new(1.0, 0.0))
    };
    let edge = Rect::new(bounds.origin, line);
    if cx.scheme() == Scheme::HighContrast {
        painter.fill(&edge, cx.color(Token::Text));
        if state.lit {
            painter.fill(&bounds, cx.color(Token::Text));
        }
        return;
    }
    let [top, bottom] = if state.lit { [0.45, 0.15] } else { [0.2, 0.04] };
    painter.fill(&bounds, super::down(&bounds, [(0.0, white(top)), (1.0, white(bottom))]));
    painter.fill(&edge, white(0.3));
    let shade = Rect::new(edge.origin + after, edge.size);
    painter.fill(&shade, black(0.35));
}

fn place(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, state: Look) {
    if !state.lit {
        return;
    }
    let edge = RoundedRect::new(bounds.inset(0.5), 3.0);
    if cx.scheme() == Scheme::HighContrast {
        painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(1.0));
        return;
    }
    let shape = RoundedRect::new(bounds, 3.0);
    painter.fill(&shape, super::down(&bounds, [(0.0, white(0.35)), (1.0, white(0.1))]));
    painter.stroke(&edge, white(0.45), &StrokeStyle::new(1.0));
}

fn tile(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, state: Look, on: bool) {
    let shape = RoundedRect::new(bounds, CORNER);
    if !on {
        painter.fill(&shape, cx.color(Token::Pane));
    }
    let look = LookState { hovered: state.lit, selected: on, ..LookState::default() };
    cx.item(painter, look, bounds);
    if !on {
        let edge = RoundedRect::new(bounds.inset(0.5), CORNER);
        painter.stroke(&edge, cx.color(Token::Border), &StrokeStyle::new(1.0));
    }
}

fn close(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, state: Look) {
    if cx.scheme() == Scheme::HighContrast {
        return button(cx, painter, bounds, state);
    }
    // It hangs from the frame's edge, which cuts its upper corners off.
    let above = Point::new(bounds.left(), bounds.top() - 4.0);
    let whole = Rect::new(above, Size::new(bounds.width(), bounds.height() + 4.0));
    let shape = RoundedRect::new(whole, 3.0);
    let line = StrokeStyle::new(1.0);
    let (top, bottom) = if state.lit { ("#ff9d88", "#d8432e") } else { ("#e8826f", "#c0392b") };
    let red = [(0.0, Color::hex(top)), (1.0, Color::hex(bottom))];
    painter.clip(&bounds, |painter| {
        painter.fill(&shape, super::down(&bounds, red));
        if state.down {
            painter.fill(&shape, black(0.25));
        }
        painter.stroke(&RoundedRect::new(whole.inset(1.5), 2.0), white(0.35), &line);
        painter.stroke(&RoundedRect::new(whole.inset(0.5), 3.0), black(0.6), &line);
    });
}

fn button(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, state: Look) {
    let edge = RoundedRect::new(bounds.inset(0.5), 3.0);
    let line = StrokeStyle::new(1.0);
    if cx.scheme() == Scheme::HighContrast {
        let wide = if state.lit { 2.0 } else { 1.0 };
        let edge = RoundedRect::new(bounds.inset(wide / 2.0), 3.0);
        painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(wide));
        return;
    }
    let shape = RoundedRect::new(bounds, 3.0);
    let stops = if state.lit { [0.55, 0.25, 0.12, 0.3] } else { [0.35, 0.10, 0.02, 0.12] };
    painter.fill(&shape, shine(&bounds, stops));
    if state.down {
        painter.fill(&shape, black(0.25));
    }
    painter.stroke(&RoundedRect::new(bounds.inset(1.5), 2.0), white(0.35), &line);
    painter.stroke(&edge, Color::rgb8(5, 15, 30).with_alpha(0.8), &line);
}
