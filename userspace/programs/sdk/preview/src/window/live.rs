// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The live picture: what a program shows, drawn as an element of the
//! window, which hands all that the person does in it on to the program.
//!
//! It is one stop of Tab's. While it has the focus every key is the
//! program's, Tab and the window's own shortcuts with it, but for F6, which
//! goes to the window's next region, and a second Escape right after a
//! first, which gives the focus back to the window.
//!
//! Each of the picture's tiles is a widget of its own, so the window draws
//! only those that changed.

use std::time::Duration;

use dukui::access::{Action, Node, Role};
use dukui::command::{Commands, Uses};
use dukui::image::Image;
use dukui::layout::{Point, Rect, Size};
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, KeyCode, KeyEvent, KeyPhase, LayoutCx,
    PaintCx, PointerPhase, UpdateCx, Widget,
};
use dukui::{Element, IntoElement, Text};
use dukui_host::{Cursor, Input, Side};
use dukui_platform::{Button, CursorShape, Modifiers, PointerKind};

use crate::session::picture::{Picture, Tile};

/// How soon after a first Escape a second one leaves the picture.
const ESCAPES_WITHIN: Duration = Duration::from_millis(500);

/// What the picture sends: the commands of the component it is in.
pub struct Sends<C> {
    /// The person did this in the picture.
    pub input: fn(Input) -> C,
    /// The person leaves the picture by the keyboard.
    pub leave: fn() -> C,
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
    sends: Sends<C>,
}

/// Shows `picture`, `size` large, as the app of the window titled `name`,
/// over which the pointer looks like `cursor`.
pub fn live<V: Uses<C>, C: Commands>(
    picture: &Picture,
    size: Size,
    cursor: Option<Cursor>,
    name: Text,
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
    let element = Live { size, pixels, places, cursor, name, sends };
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
    sends: Sends<C>,
    /// The modifiers held when the person last did something that says so,
    /// which a turn of the wheel does not.
    modifiers: Modifiers,
    /// When Escape was last pressed, if no other key was since.
    escaped: Option<Duration>,
    /// The second Escape is held, and its release is not the program's.
    leaves: bool,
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

    fn key(&mut self, cx: &mut EventCx<'_, C>, key: &KeyEvent) {
        self.modifiers = key.modifiers();
        let escape = key.code() == KeyCode::Escape;
        if key.phase() == KeyPhase::Down {
            let before = self.escaped.take().filter(|_| escape);
            if before.is_some_and(|before| key.time().saturating_sub(before) <= ESCAPES_WITHIN) {
                self.leaves = true;
                cx.send((self.sends.leave)());
            } else if escape {
                self.escaped = Some(key.time());
            }
        }
        if !(escape && self.leaves) {
            cx.send((self.sends.input)(Input::Key(key.to_platform())));
        }
        if escape && matches!(key.phase(), KeyPhase::Up | KeyPhase::Cancel) {
            self.leaves = false;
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

/// Whether the person asks what the thing under the pointer is, which is a
/// menu of the window's.
fn asks(kind: PointerKind, modifiers: Modifiers) -> bool {
    matches!(kind, PointerKind::Button { button: Button::Secondary, .. })
        && modifiers.control
        && modifiers.shift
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
            sends: element.sends,
            modifiers: Modifiers::default(),
            escaped: None,
            leaves: false,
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
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => {
                self.modifiers = pointer.modifiers();
                let Some(kind) = pointer.to_platform() else { return Handled::No };
                if asks(kind, self.modifiers) {
                    return Handled::No;
                }
                self.point(cx, kind, pointer.position());
                if pointer.phase() == PointerPhase::Cancel {
                    self.escaped = None;
                }
            }
            Event::Scroll(scroll) => self.point(cx, scroll.to_platform(), scroll.position()),
            Event::Key(key) => self.key(cx, key),
            Event::Focus(focus) => cx.send((self.sends.input)(Input::Focus(*focus))),
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Group);
        node.set_name(self.name.clone());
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
