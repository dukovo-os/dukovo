// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `crop_frame(part, make)`: a frame over a picture that says which part of
//! it to keep.
//!
//! It is laid over the picture in a `stack!`, as large as the picture, and
//! shades what is outside of the part. The person drags the frame, or one of
//! the eight handles on its corners and edges, and with Shift held a corner
//! keeps the part's shape. The arrow keys move the frame by a pixel, with
//! Shift they move its right and lower edge, and with Ctrl they go ten at a
//! time. The screen reader has the four edges as sliders. Each sends the
//! command `make` gave with the new part, in the frame's own pixels from its
//! corner, never past its edges and never smaller than a person can take
//! hold of.
//!
//! In a [`zoomable`](super::zoomable) the frame zooms with its picture and
//! its line and handles stay as large as they are. When it takes the wrong
//! edge, see `Held::at`, which the pointer's cursor follows too.

#[cfg(all(test, feature = "testing"))]
mod tests;

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::look::Shown;
use crate::CursorShape;
use crate::access::{self, Action, Role};
use crate::command::{Commands, SetsValue, Uses, label_message};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::format;
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx, value_command,
};

/// The least width and height of the part, which leaves its handles apart.
const LEAST: f64 = 16.0;
/// How wide a handle is, and how near one a press takes it.
const HANDLE: f64 = 8.0;
const REACH: f64 = 9.0;
/// How wide the band of an edge is that a screen reader shows and presses.
const TARGET: f64 = 24.0;
/// How far a key goes, alone and with Ctrl held.
const STEP: f64 = 1.0;
const LEAP: f64 = 10.0;
/// What is outside of the part is shaded with.
const SHADE: Color = Color::hex("#060a14");
const SHADES: f32 = 0.55;

/// A frame that says which part to keep, as [`crop_frame`] makes it.
pub struct CropFrame<C> {
    part: Rect,
    shown: Act,
    send: Rc<dyn Fn(Rect) -> Act>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: std::marker::PhantomData<fn() -> C>,
}

/// Shows a frame around `part` of what it lies over, in logical pixels from
/// the corner of that, and sends the command `make` gives for the part the
/// person sets with the pointer or the keys. A `part` that reaches past the
/// edges is shown as far as they go.
///
/// ```
/// # use dukui::prelude::*;
/// # use dukui::layout::Rect;
/// # #[derive(Commands)]
/// # enum ShotCommand {
/// #     /// Sets the part to keep.
/// #     Keep(Rect),
/// # }
/// # fn view(picture: Element<ShotCommand>, keep: Rect) -> Element<ShotCommand> {
/// stack![picture, crop_frame(keep, ShotCommand::Keep)]
/// # }
/// ```
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn crop_frame<C, G>(part: Rect, make: impl Fn(Rect) -> G) -> CropFrame<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<Rect>,
{
    let route = C::route();
    let command = value_command(part, make);
    CropFrame {
        part,
        shown: Act::new(Rc::new(command.clone()), route),
        send: Rc::new(move |part| Act::new(Rc::new(command.clone().with_value(part)), route)),
        made: MadeAt::here(),
        _commands: std::marker::PhantomData,
    }
}

impl<C> IntoElement<C> for CropFrame<C> {
    fn into_element(self) -> Element<C> {
        let kind = CropKind { part: self.part, shown: self.shown, send: self.send };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made)
    }
}

#[derive(Clone)]
struct CropKind {
    part: Rect,
    /// The command made for the part that shows: it names the control.
    shown: Act,
    send: Rc<dyn Fn(Rect) -> Act>,
}

impl ElementKind for CropKind {
    fn name(&self) -> &'static str {
        "crop_frame"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(CropWidget {
            shown: Shown::of(cx.env, &self.shown),
            kind: self.clone(),
            size: Size::default(),
            grab: None,
            magnified: Cell::new(1.0),
        })
    }
}

/// Which end of the part moves along an axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Start,
    Finish,
}

/// What of the frame a press has hold of: the end it moves across and the
/// one down, or both ends of each for the whole frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    Whole,
    Ends { across: Option<End>, down: Option<End> },
}

impl Held {
    /// The eight handles, the corners first, as a small part has them close
    /// to the others.
    const HANDLES: [Held; 8] = {
        const fn ends(across: Option<End>, down: Option<End>) -> Held {
            Held::Ends { across, down }
        }
        const START: Option<End> = Some(End::Start);
        const FINISH: Option<End> = Some(End::Finish);
        [
            ends(START, START),
            ends(FINISH, START),
            ends(START, FINISH),
            ends(FINISH, FINISH),
            ends(None, START),
            ends(None, FINISH),
            ends(START, None),
            ends(FINISH, None),
        ]
    };

    /// Where the middle of the handle is on `part`.
    fn place(self, part: &Rect) -> Point {
        let Held::Ends { across, down } = self else { return part.center() };
        let along = |end, start: f64, middle: f64, finish: f64| match end {
            Some(End::Start) => start,
            Some(End::Finish) => finish,
            None => middle,
        };
        Point::new(
            along(across, part.left(), part.center().x, part.right()),
            along(down, part.top(), part.center().y, part.bottom()),
        )
    }

    /// What a press at `at` takes of the frame around `part`: a handle or an
    /// edge within `reach`, or else the whole where it is inside.
    fn at(at: Point, part: &Rect, reach: f64) -> Option<Held> {
        let near = |handle: &Held| {
            let apart = handle.place(part) - at;
            apart.x.abs() <= reach && apart.y.abs() <= reach
        };
        if let Some(handle) = Held::HANDLES.into_iter().find(near) {
            return Some(handle);
        }
        if !part.outset(reach).contains(at) {
            return None;
        }
        // The edge between two handles is as good as the handle on it, and
        // deep inside there is none.
        let edge = |start: f64, finish: f64, at: f64| {
            let hold = reach / 2.0;
            let ends = [(End::Start, start), (End::Finish, finish)];
            ends.into_iter().find(|(_, end)| (end - at).abs() <= hold).map(|(end, _)| end)
        };
        let across = edge(part.left(), part.right(), at.x);
        let down = edge(part.top(), part.bottom(), at.y);
        match (across, down) {
            (None, None) => part.contains(at).then_some(Held::Whole),
            (across, down) => Some(Held::Ends { across, down }),
        }
    }

    fn cursor(self) -> CursorShape {
        match self {
            Held::Whole => CursorShape::Move,
            Held::Ends { across: Some(_), down: Some(_) } => CursorShape::Crosshair,
            Held::Ends { across: Some(_), down: None } => CursorShape::ColumnResize,
            Held::Ends { .. } => CursorShape::RowResize,
        }
    }
}

/// The room the part is in: how large what the frame lies over is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Room(Size);

impl Room {
    /// `part` as large as it may be, and inside.
    fn fit(self, part: Rect) -> Rect {
        let axis = |start: f64, length: f64, room: f64| {
            let length = length.clamp(LEAST.min(room), room);
            (start.clamp(0.0, room - length), length)
        };
        let (x, width) = axis(part.left(), part.width(), self.0.width);
        let (y, height) = axis(part.top(), part.height(), self.0.height);
        Rect::new(Point::new(x, y), Size::new(width, height))
    }

    /// `part` with what is `held` of it moved `by`, and with its shape kept
    /// where `shaped`.
    fn moved(self, part: Rect, held: Held, by: Vector, shaped: bool) -> Rect {
        let Held::Ends { across, down } = held else {
            return self.fit(Rect::new(part.origin + by, part.size));
        };
        // An end stops at the room's edge, and at the least from the other.
        let axis = |end: Option<End>, (start, finish): (f64, f64), by: f64, room: f64| {
            let least = LEAST.min(room);
            match end {
                None => (start, finish),
                Some(End::Start) => ((start + by).clamp(0.0, (finish - least).max(0.0)), finish),
                Some(End::Finish) => (start, (finish + by).clamp((start + least).min(room), room)),
            }
        };
        let (left, right) = axis(across, (part.left(), part.right()), by.x, self.0.width);
        let (top, bottom) = axis(down, (part.top(), part.bottom()), by.y, self.0.height);
        let free = Rect::from_points(Point::new(left, top), Point::new(right, bottom));
        let (Some(across), Some(down), true) = (across, down, shaped) else { return free };
        // As large as both ends of the free part let it be, from the corner
        // that stays.
        let scale = (free.width() / part.width()).min(free.height() / part.height());
        let scale = scale.max(LEAST / part.width()).max(LEAST / part.height());
        let size = Size::new(part.width() * scale, part.height() * scale);
        let from = |end, start: f64, finish: f64, length: f64| match end {
            End::Start => finish - length,
            End::Finish => start,
        };
        let origin = Point::new(
            from(across, part.left(), part.right(), size.width),
            from(down, part.top(), part.bottom(), size.height),
        );
        self.fit(Rect::new(origin, size))
    }
}

/// A drag of the frame or of one of its handles.
#[derive(Clone, Copy)]
struct Grab {
    held: Held,
    /// Where the press was, and the part as it was then.
    from: Point,
    part: Rect,
}

/// The edges that the screen reader has as sliders, by the key of its part,
/// with the words that name each.
const EDGES: [(Held, &str); 4] = [
    (Held::HANDLES[6], "dukui-crop-left"),
    (Held::HANDLES[4], "dukui-crop-top"),
    (Held::HANDLES[7], "dukui-crop-right"),
    (Held::HANDLES[5], "dukui-crop-bottom"),
];

struct CropWidget {
    kind: CropKind,
    shown: Shown,
    size: Size,
    grab: Option<Grab>,
    /// How much larger it was last drawn than it is, which its handles are
    /// not.
    magnified: Cell<f64>,
}

impl CropWidget {
    fn room(&self) -> Room {
        Room(self.size)
    }

    /// The part as it shows.
    fn part(&self) -> Rect {
        self.room().fit(self.kind.part)
    }

    fn go_to(&self, cx: &mut EventCx<'_>, part: Rect) {
        if self.shown.available && part != self.kind.part {
            cx.send_edit((self.kind.send)(part));
        }
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let at = pointer.position();
        let held = Held::at(at, &self.part(), REACH / self.magnified.get());
        match (pointer.phase(), self.grab) {
            (PointerPhase::Down, _) => {
                // A press beside the frame is for what it lies over.
                let Some(held) = held else { return Handled::No };
                self.grab = Some(Grab { held, from: at, part: self.part() });
            }
            (PointerPhase::Move, Some(Grab { held, from, part })) => {
                let shaped = pointer.modifiers().shift;
                self.go_to(cx, self.room().moved(part, held, at - from, shaped));
            }
            (PointerPhase::Up | PointerPhase::Leave | PointerPhase::Cancel, _) => self.grab = None,
            (PointerPhase::Scroll | PointerPhase::PenGesture, _) => return Handled::No,
            _ => {}
        }
        let held = self.grab.map(|grab| grab.held).or(held);
        cx.set_cursor(held.map_or(CursorShape::Default, Held::cursor));
        if held.is_some() { Handled::Yes } else { Handled::No }
    }

    fn key(&self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let with = key.modifiers();
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        if !pressed || with.alt || with.logo {
            return Handled::No;
        }
        let step = if with.control { LEAP } else { STEP };
        let by = match key.key() {
            Key::Named(Named::Left) => Vector::new(-step, 0.0),
            Key::Named(Named::Right) => Vector::new(step, 0.0),
            Key::Named(Named::Up) => Vector::new(0.0, -step),
            Key::Named(Named::Down) => Vector::new(0.0, step),
            _ => return Handled::No,
        };
        // The right and the lower edge, of which a key moves one.
        let held = if with.shift { Held::HANDLES[3] } else { Held::Whole };
        self.go_to(cx, self.room().moved(self.part(), held, by, false));
        Handled::Yes
    }

    /// Moves the edge that the reader has as the slider `edge`.
    fn act(&self, cx: &mut EventCx<'_>, action: &Action, edge: u64) -> Handled {
        let Some((held, _)) = usize::try_from(edge).ok().and_then(|edge| EDGES.get(edge)) else {
            return Handled::No;
        };
        let place = held.place(&self.part());
        let across = matches!(held, Held::Ends { across: Some(_), .. });
        let now = if across { place.x } else { place.y };
        let by = match action {
            Action::Increment => STEP,
            Action::Decrement => -STEP,
            Action::SetValue(to) if to.is_finite() => to - now,
            _ => return Handled::No,
        };
        let by = if across { Vector::new(by, 0.0) } else { Vector::new(0.0, by) };
        self.go_to(cx, self.room().moved(self.part(), *held, by, false));
        Handled::Yes
    }
}

impl AnyWidget for CropWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<CropKind>() else { return };
        let available = self.shown.available;
        let moved = kind.part != self.kind.part;
        self.kind = kind.clone();
        self.shown = Shown::of(cx.env, &self.kind.shown);
        if moved || available != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        // What it lies over says how large it is.
        self.size = room.min;
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let magnified = painter.magnified().max(f64::MIN_POSITIVE);
        self.magnified.set(magnified);
        let bounds = cx.bounds();
        let own = self.part();
        let part = Rect::new(own.origin + (bounds.origin - Point::default()), own.size);
        let shade = SHADE.with_alpha(SHADES);
        let beside = |from: (f64, f64), to: (f64, f64)| {
            Rect::from_points(Point::new(from.0, from.1), Point::new(to.0, to.1))
        };
        for outside in [
            beside((bounds.left(), bounds.top()), (bounds.right(), part.top())),
            beside((bounds.left(), part.bottom()), (bounds.right(), bounds.bottom())),
            beside((bounds.left(), part.top()), (part.left(), part.bottom())),
            beside((part.right(), part.top()), (bounds.right(), part.bottom())),
        ] {
            painter.fill(&outside, shade);
        }
        // White with a dark edge shows on any picture.
        let (white, dark) = (Color::rgb8(255, 255, 255), SHADE);
        let line = if cx.high_contrast() { 2.0 } else { 1.0 } / magnified;
        painter.stroke(&part.outset(line * 1.5), dark.with_alpha(0.6), &StrokeStyle::new(line));
        painter.stroke(&part.outset(line / 2.0), white, &StrokeStyle::new(line));
        if !self.shown.available {
            return;
        }
        let fill = if cx.ringed() { cx.color(Token::Focus) } else { white };
        for handle in Held::HANDLES {
            let half = HANDLE / 2.0 / magnified;
            let middle = handle.place(&part);
            let square = Rect::new(middle, Size::default()).outset(half);
            painter.fill(&square.outset(1.0 / magnified), dark);
            painter.fill(&square, fill);
        }
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if !self.shown.available {
            return Handled::No;
        }
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) => self.key(cx, key),
            Event::Action(action) => {
                cx.part().map_or(Handled::No, |edge| self.act(cx, action, edge))
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        let part = self.part();
        node.set_role(Role::Group);
        node.set_name(label_message(&*self.kind.shown.command));
        let [width, height] =
            [part.width(), part.height()].map(|side| format::number(side.round()));
        node.set_description(
            Text::message("dukui-crop-size").arg("width", width).arg("height", height),
        );
        let corner = cx.bounds().origin - Point::default();
        for (key, (held, name)) in (0..).zip(EDGES) {
            let place = held.place(&part);
            let across = matches!(held, Held::Ends { across: Some(_), .. });
            let (now, most) =
                if across { (place.x, self.size.width) } else { (place.y, self.size.height) };
            let mut edge = access::Node::default();
            edge.set_role(Role::Slider);
            edge.set_name(Text::message(name));
            edge.set_value(now.round(), 0.0..=most);
            if self.shown.available {
                edge.add_action(Action::Increment);
                edge.add_action(Action::Decrement);
                edge.add_action(Action::SetValue(now));
            }
            // A band along the edge, short of the corners, which are two's.
            let long = |side: f64| (side - TARGET).max(HANDLE);
            let size = if across {
                Size::new(TARGET, long(part.height()))
            } else {
                Size::new(long(part.width()), TARGET)
            };
            let middle = Vector::new(size.width / 2.0, size.height / 2.0);
            node.add_part(key, Rect::new(place + corner - middle, size), edge);
        }
    }
}
