// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The live picture: what a program shows, drawn as an element of the
//! window, which hands all that the person does in it on to the program.
//!
//! It is one stop of Tab's. While it has the focus every key that comes to
//! it is the program's, Tab and the window's own shortcuts with them, but
//! for F6 and a second Escape right after a first, which give the focus
//! back to the window. A press and a wheel over it are the program's as
//! well, but for the wheel where the window asks for it: a picture larger
//! than its place is moved by it until the person goes into the app.
//!
//! While a bar over a game shows, its keys are the window's as well.
//!
//! A right press with Ctrl and Shift held is not the program's: it asks the
//! window for the menu of what is under it.
//!
//! Each of the picture's tiles is a widget of its own, so the window draws
//! only those that changed.

use std::mem;
use std::time::Duration;

use dukui::access::{Action, Node, Role};
use dukui::command::{Commands, Uses};
use dukui::image::Image;
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::Color;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, KeyCode, KeyEvent, KeyPhase, LayoutCx,
    PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx, Widget,
};
use dukui::{Element, IntoElement, Text, t};
use dukui_host::{Cursor, Input, Side};
use dukui_platform::{Button, CursorShape, Modifiers, PointerKind, Rect as Pixels};

use crate::session::picture::{Picture, Tile};

/// How soon after a first Escape a second one leaves the picture.
const ESCAPES_WITHIN: Duration = Duration::from_millis(500);
/// The keys of the bar over a game, which a game that is previewed goes
/// without: the person who plays has no hand free for the bar itself.
const BAR_KEYS: [KeyCode; 2] = [KeyCode::F7, KeyCode::F8];
/// The color of what was drawn again, which no app and no part of this
/// window has much of, and how much of it lies over the picture.
const DRAWN_AGAIN: Color = Color::rgb8(0xff, 0x5c, 0xc8);
const DRAWN_AGAIN_OVER: f32 = 0.13;
/// How far the focus ring is from the picture's edge, which cuts off what
/// is outside of it, and how round it is there.
const RING: (f64, f64) = (1.0, 6.0);

/// What the picture sends: the commands of the component it is in.
pub struct Sends<C> {
    /// The person did this in the picture.
    pub input: fn(Input) -> C,
    /// The person leaves the picture by the keyboard. Without it there is
    /// nothing beside the picture, and every key is the program's.
    pub leave: Option<fn() -> C>,
    /// The person asks what there is to do with what is at this place of the
    /// picture, in its pixels, whose menu then opens. Without it there is no
    /// such menu, and the press is the program's.
    pub point: Option<fn(f64, f64) -> C>,
}

impl<C> Clone for Sends<C> {
    fn clone(&self) -> Sends<C> {
        *self
    }
}

impl<C> Copy for Sends<C> {}

/// The element of the picture.
pub struct Live<C> {
    /// How large it is drawn.
    size: Size,
    /// How large it is in pixels.
    pixels: (u32, u32),
    /// Where its tiles are drawn, from its corner.
    places: Vec<Rect>,
    cursor: Option<Cursor>,
    name: Text,
    /// Whether the wheel is for what is around it.
    leaves_wheel: bool,
    game: Playing,
    sends: Sends<C>,
}

/// What of a game's bar the picture has a part in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playing {
    /// There is a bar, whose keys ([`BAR_KEYS`]) are not the program's.
    pub has_bar: bool,
    /// What of the picture was drawn again for the frame, in its pixels, if
    /// that is to show.
    pub parts: Vec<Pixels>,
}

/// Shows `picture`, `size` large, as the app of the window titled `name`,
/// over which the pointer looks like `cursor`. The wheel is for what is
/// around it if `leaves_wheel`, and `game` says what is so of a game in it.
pub fn live<V: Uses<C>, C: Commands>(
    picture: &Picture,
    size: Size,
    cursor: Option<Cursor>,
    name: Text,
    leaves_wheel: bool,
    game: Playing,
    sends: Sends<C>,
) -> Element<V> {
    let pixels = (picture.width, picture.height);
    let across = size.width / f64::from(picture.width.max(1));
    let down = size.height / f64::from(picture.height.max(1));
    let place = |tile: &Tile| {
        let [x, y, width, height] =
            [tile.place.x, tile.place.y, tile.place.width, tile.place.height].map(f64::from);
        let origin = Point::new(x * across, y * down);
        Rect::new(origin, Size::new(width * across, height * down))
    };
    let places = picture.tiles().iter().map(place).collect();
    let tiles = picture.tiles().iter().enumerate().map(|(number, tile)| {
        let element: Element<V> = TileWidget::element::<V>(tile.image.clone());
        element.key(number)
    });
    let element = Live { size, pixels, places, cursor, name, leaves_wheel, game, sends };
    // Time and place in it are the app's own, whichever way the window's
    // lines run.
    LiveWidget::<C>::element_with(element, tiles).keep_direction()
}

/// The picture between two views.
struct LiveWidget<C> {
    size: Size,
    pixels: (u32, u32),
    places: Vec<Rect>,
    cursor: Option<Cursor>,
    name: Text,
    leaves_wheel: bool,
    game: Playing,
    sends: Sends<C>,
    /// The modifiers held when the person last did something that says so,
    /// which a turn of the wheel does not.
    modifiers: Modifiers,
    held: Held,
    /// The right button is down for the menu of an element.
    asks: bool,
    /// When Escape was last pressed, if nothing else was since.
    escaped: Option<Duration>,
    /// The key that left the picture, whose release is not the program's.
    left_by: Option<KeyCode>,
}

impl<C: Commands> LiveWidget<C> {
    /// The place in the picture, in its pixels, of the point `at` of the
    /// element.
    fn pixel(&self, at: Point) -> (f64, f64) {
        let along = |at: f64, drawn: f64, pixels: u32| {
            if drawn > 0.0 { at / drawn * f64::from(pixels) } else { 0.0 }
        };
        (along(at.x, self.size.width, self.pixels.0), along(at.y, self.size.height, self.pixels.1))
    }

    fn point(&self, cx: &mut EventCx<'_, C>, kind: PointerKind, at: Point) {
        let (x, y) = self.pixel(at);
        cx.send((self.sends.input)(Input::Pointer { kind, x, y, modifiers: self.modifiers }));
        if let Some(cursor) = self.cursor {
            cx.set_cursor(shape_of(cursor));
        }
    }

    fn pointer(&mut self, cx: &mut EventCx<'_, C>, pointer: &PointerEvent, kind: PointerKind) {
        self.modifiers = pointer.modifiers();
        if pointer.phase() == PointerPhase::Down {
            self.escaped = None;
        }
        let is_finger = pointer.kind() == dukui::widget::PointerKind::Touch;
        for told in self.held.told(kind, is_finger) {
            self.point(cx, told, pointer.position());
        }
    }

    /// Whether `pointer` asks for the menu of what is under it, or lets go
    /// the button that did.
    fn points(&mut self, cx: &mut EventCx<'_, C>, pointer: &PointerEvent) -> Option<Handled> {
        if pointer.button() != Some(PointerButton::Secondary) {
            return None;
        }
        let held = pointer.modifiers();
        match pointer.phase() {
            PointerPhase::Down if held.control && held.shift && !(held.alt || held.logo) => {
                let (x, y) = self.pixel(pointer.position());
                cx.send((self.sends.point?)(x, y));
                self.asks = true;
                // It is the menu around the picture that takes the press.
                Some(Handled::No)
            }
            PointerPhase::Up => mem::take(&mut self.asks).then_some(Handled::Yes),
            _ => None,
        }
    }

    fn key(&mut self, cx: &mut EventCx<'_, C>, key: &KeyEvent) {
        self.modifiers = key.modifiers();
        if key.phase() == KeyPhase::Down {
            self.left_by = None;
            if let Some(leave) = self.sends.leave.filter(|_| self.leaves(key)) {
                self.left_by = Some(key.code());
                cx.send(leave());
            }
        }
        if self.left_by != Some(key.code()) {
            cx.send((self.sends.input)(Input::Key(key.to_platform())));
        }
    }

    /// Draws a frame around each part of the picture that a game had drawn
    /// again, over the picture whose corner is at `origin`.
    fn paint_parts(&self, origin: Point, painter: &mut Painter<'_>) {
        let across = self.size.width / f64::from(self.pixels.0.max(1));
        let down = self.size.height / f64::from(self.pixels.1.max(1));
        for part in &self.game.parts {
            let [x, y, width, height] = [part.x, part.y, part.width, part.height].map(f64::from);
            let corner = Point::new(origin.x + x * across, origin.y + y * down);
            let place = Rect::new(corner, Size::new(width * across, height * down));
            painter.fill(&place, DRAWN_AGAIN.with_alpha(DRAWN_AGAIN_OVER));
            painter.stroke(&place.inset(0.75), DRAWN_AGAIN, &StrokeStyle::new(1.5));
        }
    }

    /// Whether `key`, which goes down, leaves the picture.
    fn leaves(&mut self, key: &KeyEvent) -> bool {
        let before = self.escaped.take();
        let held = key.modifiers();
        match key.code() {
            KeyCode::F6 => !(held.control || held.alt || held.logo),
            KeyCode::Escape => {
                let is_second = |before| key.time().saturating_sub(before) <= ESCAPES_WITHIN;
                let leaves = before.is_some_and(is_second);
                self.escaped = (!leaves).then(|| key.time());
                leaves
            }
            _ => false,
        }
    }
}

/// The pointer's buttons that the program was told are down.
#[derive(Default)]
struct Held(Vec<Button>);

impl Held {
    /// What the program is told when the pointer, a finger's if `is_finger`,
    /// did `kind`. Every button it was told is down it is also told is let
    /// go, before a pointer leaves that something took mid-press: the
    /// release never comes. A finger that lifts is over nothing any more.
    fn told(&mut self, kind: PointerKind, is_finger: bool) -> Vec<PointerKind> {
        let released = |button| PointerKind::Button { button, pressed: false };
        match kind {
            PointerKind::Button { button, pressed } => {
                self.0.retain(|held| *held != button);
                if pressed {
                    self.0.push(button);
                }
                let leaves = is_finger && !pressed;
                [kind].into_iter().chain(leaves.then_some(PointerKind::Leave)).collect()
            }
            PointerKind::Leave => {
                mem::take(&mut self.0).into_iter().map(released).chain([kind]).collect()
            }
            _ => vec![kind],
        }
    }
}

/// The shape the window's own pointer takes for `cursor`: it has none for
/// the corners of a window.
fn shape_of(cursor: Cursor) -> CursorShape {
    match cursor {
        Cursor::Shape(shape) => shape,
        Cursor::Side(Side::Across) => CursorShape::ColumnResize,
        Cursor::Side(Side::Down) => CursorShape::RowResize,
        Cursor::Side(Side::Falling | Side::Rising) => CursorShape::Crosshair,
    }
}

impl<C: Commands> Widget<C> for LiveWidget<C> {
    type Element = Live<C>;

    fn build(element: &Live<C>, _cx: &mut BuildCx<'_>) -> Self {
        LiveWidget {
            size: element.size,
            pixels: element.pixels,
            places: element.places.clone(),
            cursor: element.cursor,
            name: element.name.clone(),
            leaves_wheel: element.leaves_wheel,
            game: element.game.clone(),
            sends: element.sends,
            modifiers: Modifiers::default(),
            held: Held::default(),
            asks: false,
            escaped: None,
            left_by: None,
        }
    }

    fn update(&mut self, element: &Live<C>, cx: &mut UpdateCx<'_>) {
        if (self.size, self.pixels) != (element.size, element.pixels) {
            (self.size, self.pixels) = (element.size, element.pixels);
            self.places.clone_from(&element.places);
            cx.relayout();
        }
        if self.name != element.name {
            self.name = element.name.clone();
            cx.accessibility_changed();
        }
        self.leaves_wheel = element.leaves_wheel;
        if self.game != element.game {
            if self.game.parts != element.game.parts {
                cx.repaint();
            }
            self.game = element.game.clone();
        }
        (self.cursor, self.sends) = (element.cursor, element.sends);
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, _room: Constraints) -> Size {
        for (tile, place) in self.places.iter().enumerate().take(cx.child_count()) {
            cx.layout_child(tile, Constraints::tight(place.size));
            cx.place_child(tile, place.origin);
        }
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        for tile in 0..self.places.len() {
            cx.paint_child(tile, painter);
        }
        self.paint_parts(cx.bounds().origin, painter);
        // With nothing beside it there is no doubt what has the keyboard.
        if cx.ringed() && self.sends.leave.is_some() {
            let (inside, corner) = RING;
            cx.focus_ring(painter, &RoundedRect::new(cx.bounds().inset(inside), corner));
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => {
                if let Some(handled) = self.points(cx, pointer) {
                    return handled;
                }
                let Some(kind) = pointer.to_platform() else { return Handled::No };
                self.pointer(cx, pointer, kind);
            }
            Event::Scroll(_) if self.leaves_wheel => return Handled::No,
            Event::Scroll(scroll) => self.point(cx, scroll.to_platform(), scroll.position()),
            Event::Key(key) if self.game.has_bar && BAR_KEYS.contains(&key.code()) => {
                return Handled::No;
            }
            Event::Key(key) => self.key(cx, key),
            Event::Focus(focus) => cx.send((self.sends.input)(Input::Focus(*focus))),
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Group);
        node.set_name(self.name.clone());
        if self.sends.leave.is_some() {
            node.set_description(t!("status-leave"));
        }
        node.add_action(Action::Focus);
    }
}

/// A tile of the picture, whose element is its image.
struct TileWidget(Image);

impl<C: Commands> Widget<C> for TileWidget {
    type Element = Image;

    fn build(image: &Image, _cx: &mut BuildCx<'_>) -> Self {
        TileWidget(image.clone())
    }

    fn update(&mut self, image: &Image, cx: &mut UpdateCx<'_>) {
        if !self.0.is_clone_of(image) {
            self.0 = image.clone();
            cx.repaint();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.max
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        painter.image(&self.0, whole(cx.bounds(), &self.0, painter.scale()));
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

/// `bounds`, moved to begin at a pixel of the screen where `image` is as
/// large in the screen's pixels, `scale` to a logical one, as in its own:
/// it is then drawn as it is, and not smoothed.
fn whole(bounds: Rect, image: &Image, scale: f64) -> Rect {
    let same = |length: f64, pixels: u16| (length * scale - f64::from(pixels)).abs() < 0.01;
    if !same(bounds.width(), image.width()) || !same(bounds.height(), image.height()) {
        return bounds;
    }
    let at = |place: f64| (place * scale).round() / scale;
    Rect::new(Point::new(at(bounds.left()), at(bounds.top())), bounds.size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(button: Button, pressed: bool) -> PointerKind {
        PointerKind::Button { button, pressed }
    }

    #[test]
    fn a_press_that_is_cut_short_is_let_go_in_the_app_before_the_pointer_leaves() {
        let mut held = Held::default();
        for one in [Button::Primary, Button::Secondary] {
            assert_eq!(held.told(button(one, true), false), [button(one, true)]);
        }
        let released = button(Button::Secondary, false);
        assert_eq!(held.told(released, false), [released]);
        let left = held.told(PointerKind::Leave, false);
        assert_eq!(left, [button(Button::Primary, false), PointerKind::Leave]);
        assert_eq!(held.told(PointerKind::Leave, false), [PointerKind::Leave], "once");
    }

    #[test]
    fn a_finger_that_lifts_leaves_no_pointer_over_the_app() {
        let mut held = Held::default();
        held.told(button(Button::Primary, true), true);
        let lifted = held.told(button(Button::Primary, false), true);
        assert_eq!(lifted, [button(Button::Primary, false), PointerKind::Leave]);
    }
}
