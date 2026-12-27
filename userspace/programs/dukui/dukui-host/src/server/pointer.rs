// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pointer does in the room: over which window it is, what a
//! press takes hold of, and an app's drag.
//!
//! A press holds the pointer until every button is up again: what it began
//! on, a window's content, its title bar, an edge or a button, hears of it
//! wherever the pointer goes. A press on nothing of the app's takes the
//! grab of its menus, as a press in another program does on Dukovo. Where
//! the pointer leaves with a button down, somebody took it away, and what
//! was held is let go of with nothing done.

use std::time::Duration;

use dukui_platform::{
    Button, CursorShape, DragEnd, DragEvent, DropEffect, Event, Modifiers, PlatformError,
    PointerEvent, PointerKind, Size, WindowId,
};
use window_frame::{Bar, Button as Knob, Edge, Layout, Margins, Part, Shape};

use super::{Server, now, pair, refused, size_of};
use crate::desk::{Cursor, Dress, News, Side};

/// How soon after another a press on a title bar makes the two a double
/// one, and how far from it, in pixels.
const DOUBLE: Duration = Duration::from_millis(500);
const DOUBLE_NEAR: f64 = 4.0;

/// What is under a place of the room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    /// What the app draws of this window.
    Content(WindowId),
    /// A part of this window's frame.
    Frame(WindowId, Part),
    /// A window that a modal dialog keeps the person from.
    Veiled(WindowId),
    /// The wallpaper.
    Nothing,
}

/// What a press took hold of.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Grip {
    #[default]
    None,
    /// What the app draws of a window.
    Content(WindowId),
    /// A window's title bar: the window goes with the pointer.
    Bar { window: WindowId, from: (f64, f64), at: (i32, i32) },
    /// An edge of a window, which was of this place and size.
    Edge { window: WindowId, edge: Edge, from: (f64, f64), at: (i32, i32), size: Size },
    /// A button of a frame.
    Knob(WindowId, Knob),
    /// Nothing that hears of it.
    Dead,
}

/// An app's own drag.
#[derive(Clone, Copy, Debug)]
struct Drag {
    from: WindowId,
    over: Option<WindowId>,
    effect: Option<DropEffect>,
}

/// The pointer.
#[derive(Debug, Default)]
pub(super) struct Pointer {
    at: (f64, f64),
    /// Whether it is in the picture at all.
    inside: bool,
    modifiers: Modifiers,
    /// The window whose content it is on, which was told so.
    over: Option<WindowId>,
    /// The part of a frame it is on.
    frame: Option<(WindowId, Part)>,
    grip: Grip,
    /// How many buttons are down.
    down: u32,
    drag: Option<Drag>,
    /// When and where a title bar was last pressed.
    pressed: Option<(WindowId, Duration, (f64, f64))>,
}

impl Server {
    /// What is at the pixel `at`.
    fn spot(&self, at: (f64, f64)) -> Spot {
        let (x, y) = (at.0.floor() as i32, at.1.floor() as i32);
        for id in self.stack().into_iter().rev() {
            let window = &self.windows[&id];
            if window.popup() {
                let takes = window.grabs()
                    || matches!(window.role, dukui_platform::Role::Popup { pointer: true, .. });
                if takes && self.surface(id).contains(x, y) {
                    return Spot::Content(id);
                }
                continue;
            }
            let corner = self.corner(id);
            match self.layout(id).part_at(x - corner.0, y - corner.1) {
                Part::Outside => {}
                Part::Content if self.veiled(id) => return Spot::Veiled(id),
                Part::Content => return Spot::Content(id),
                part => return Spot::Frame(id, part),
            }
        }
        Spot::Nothing
    }

    /// The window whose content is at the pixel `at`, and where in it.
    pub fn window_at(&self, at: (f64, f64)) -> Option<(WindowId, (f64, f64))> {
        match self.spot(at) {
            Spot::Content(window) => Some((window, self.within(window, at))),
            Spot::Frame(..) | Spot::Veiled(_) | Spot::Nothing => None,
        }
    }

    /// Where the pixel `at` is in `window`, in the window's points.
    fn within(&self, window: WindowId, at: (f64, f64)) -> (f64, f64) {
        let (surface, scale) = (self.surface(window), self.zoom.number());
        ((at.0 - f64::from(surface.x)) / scale, (at.1 - f64::from(surface.y)) / scale)
    }

    /// Tells the app what the pointer did over `window`.
    fn tell_pointer(&mut self, window: WindowId, kind: PointerKind) {
        let (x, y) = self.within(window, self.pointer.at);
        self.events.push(Event::Pointer(PointerEvent {
            window,
            kind,
            x,
            y,
            modifiers: self.pointer.modifiers,
            time: now(),
        }));
    }

    pub(super) fn point(&mut self, kind: PointerKind, at: (f64, f64), modifiers: Modifiers) {
        self.pointer.modifiers = modifiers;
        if at.0.is_finite() && at.1.is_finite() {
            self.pointer.at = at;
        }
        self.pointer.inside = kind != PointerKind::Leave;
        match kind {
            PointerKind::Leave if self.pointer.down > 0 => self.take_away(),
            PointerKind::Enter | PointerKind::Move | PointerKind::Leave => self.carry(),
            PointerKind::Button { button, pressed: true } => self.press(button),
            PointerKind::Button { button, pressed: false } => self.release(button),
            PointerKind::Scroll { .. } => {
                let over = match self.pointer.grip {
                    Grip::Content(window) => Some(window),
                    Grip::None => self.pointer.over,
                    _ => None,
                };
                if let Some(window) = over.filter(|_| self.pointer.drag.is_none()) {
                    self.tell_pointer(window, kind);
                }
            }
        }
    }

    /// The pointer is gone in the middle of a press: its releases will not
    /// come, and the press does nothing.
    fn take_away(&mut self) {
        self.pointer.down = 0;
        if self.pointer.drag.is_some() {
            if let Some(window) = self.pointer.drag.and_then(|drag| drag.over) {
                self.events.push(Event::Drag { window, event: DragEvent::Leave });
            }
            self.end_drag(true);
        }
        match std::mem::take(&mut self.pointer.grip) {
            Grip::Content(window) => {
                self.pointer.over = None;
                self.tell_pointer(window, PointerKind::Leave);
            }
            Grip::Edge { window, .. } => self.stretched(window),
            Grip::None | Grip::Bar { .. } | Grip::Knob(..) | Grip::Dead => {}
        }
        self.hover();
        self.moved();
    }

    /// The edge of the window is let go of.
    fn stretched(&mut self, window: WindowId) {
        if let Some(held) = self.windows.get_mut(&window) {
            held.resizing = false;
        }
        self.configure(window);
    }

    /// The pointer moved: what it holds goes with it.
    fn carry(&mut self) {
        if self.pointer.drag.is_some() {
            return self.carry_drag();
        }
        let scale = self.zoom.number();
        let (x, y) = self.pointer.at;
        let by = |from: (f64, f64)| {
            (((x - from.0) / scale).round() as i32, ((y - from.1) / scale).round() as i32)
        };
        match self.pointer.grip {
            Grip::None => self.hover(),
            Grip::Dead => {}
            Grip::Content(window) => self.tell_pointer(window, PointerKind::Move),
            Grip::Knob(..) => {
                self.look_at_frame();
            }
            Grip::Bar { window, from, at } => {
                let (across, down) = by(from);
                self.move_to(window, (at.0 + across, at.1 + down));
            }
            Grip::Edge { window, edge, from, at, size } => {
                self.stretch_by(window, edge, by(from), (at, size));
            }
        }
    }

    /// Looks at what the pointer is on now, and tells the windows it left
    /// and came onto. Does nothing while a press holds the pointer.
    pub(super) fn hover(&mut self) {
        if self.pointer.grip != Grip::None || self.pointer.drag.is_some() {
            return;
        }
        let over = match self.look_at_frame() {
            Spot::Content(window) => Some(window),
            _ => None,
        };
        let before = self.pointer.over;
        if before == over {
            if let Some(window) = over {
                self.tell_pointer(window, PointerKind::Move);
            }
            return;
        }
        if let Some(window) = before {
            self.tell_pointer(window, PointerKind::Leave);
        }
        self.pointer.over = over;
        if let Some(window) = over {
            self.tell_pointer(window, PointerKind::Enter);
        }
    }

    /// Notes which part of a frame the pointer is on, whose button lights
    /// up, and gives what it is on.
    fn look_at_frame(&mut self) -> Spot {
        let inside = self.pointer.inside;
        let spot = if inside { self.spot(self.pointer.at) } else { Spot::Nothing };
        let frame = match spot {
            Spot::Frame(window, part) => Some((window, part)),
            _ => None,
        };
        let button = |frame: Option<(WindowId, Part)>| {
            frame.filter(|(_, part)| matches!(part, Part::Button(_)))
        };
        if button(self.pointer.frame) != button(frame) {
            self.moved();
        }
        self.pointer.frame = frame;
        spot
    }

    /// The button of the window's frame the pointer is on, and the one that
    /// is held down.
    pub fn buttons(&self, id: WindowId) -> (Option<Knob>, Option<Knob>) {
        let lit = match self.pointer.frame {
            Some((window, Part::Button(button))) if window == id => Some(button),
            _ => None,
        };
        match self.pointer.grip {
            Grip::Knob(window, held) => {
                let lit = lit.filter(|lit| window == id && *lit == held);
                (lit, lit)
            }
            _ => (lit, None),
        }
    }

    fn press(&mut self, button: Button) {
        if self.pointer.drag.is_some() {
            return;
        }
        self.pointer.down += 1;
        if self.pointer.grip != Grip::None {
            if let Grip::Content(window) = self.pointer.grip {
                self.tell_pointer(window, PointerKind::Button { button, pressed: true });
            }
            return;
        }
        // The press may come with no move before it.
        self.hover();
        let spot = self.spot(self.pointer.at);
        if let Spot::Content(window) = spot {
            if !self.windows[&window].popup() {
                self.raise(window);
            }
            self.pointer.grip = Grip::Content(window);
            self.tell_pointer(window, PointerKind::Button { button, pressed: true });
            return;
        }
        self.pointer.grip = Grip::Dead;
        if self.dismiss_popups() {
            return;
        }
        match spot {
            Spot::Frame(window, part) => {
                self.raise(window);
                if button == Button::Primary {
                    self.pointer.grip = self.grip_of(window, part);
                    self.moved();
                }
            }
            Spot::Veiled(window) => self.raise(window),
            Spot::Nothing | Spot::Content(_) => self.show_minimized(),
        }
    }

    /// What a press on `part` of the window's frame takes hold of.
    fn grip_of(&mut self, window: WindowId, part: Part) -> Grip {
        let held = &self.windows[&window];
        let (at, size, shape) = (held.at, held.size, held.shape);
        let from = self.pointer.at;
        match part {
            Part::Button(button) => Grip::Knob(window, button),
            Part::Edge(edge) if shape == Shape::Normal && !self.veiled(window) => {
                Grip::Edge { window, edge, from, at, size }
            }
            Part::Title => {
                let near = |(other, when, place): &(WindowId, Duration, (f64, f64))| {
                    let (x, y) = (place.0 - from.0, place.1 - from.1);
                    *other == window
                        && now().saturating_sub(*when) <= DOUBLE
                        && x.abs().max(y.abs()) <= DOUBLE_NEAR * self.zoom.number()
                };
                if self.pointer.pressed.as_ref().is_some_and(near) {
                    self.pointer.pressed = None;
                    self.act(window, Knob::Maximize);
                    return Grip::Dead;
                }
                self.pointer.pressed = Some((window, now(), from));
                if shape == Shape::Normal { Grip::Bar { window, from, at } } else { Grip::Dead }
            }
            _ => Grip::Dead,
        }
    }

    fn release(&mut self, button: Button) {
        if self.pointer.drag.is_some() {
            self.pointer.down = self.pointer.down.saturating_sub(1);
            if self.pointer.down == 0 {
                self.let_go();
            }
            return;
        }
        if let Grip::Content(window) = self.pointer.grip {
            self.tell_pointer(window, PointerKind::Button { button, pressed: false });
        }
        self.pointer.down = self.pointer.down.saturating_sub(1);
        if self.pointer.down > 0 {
            return;
        }
        let grip = std::mem::take(&mut self.pointer.grip);
        match grip {
            Grip::Knob(window, held) => {
                self.look_at_frame();
                self.moved();
                if self.pointer.frame == Some((window, Part::Button(held))) {
                    self.act(window, held);
                }
            }
            Grip::Edge { window, .. } => self.stretched(window),
            _ => {}
        }
        self.hover();
    }

    /// Does what a button of a frame does.
    fn act(&mut self, window: WindowId, button: Knob) {
        let Some(held) = self.windows.get_mut(&window) else { return };
        match button {
            Knob::Close => self.events.push(Event::Close(window)),
            Knob::Maximize if held.shape == Shape::Maximized => self.fill(window, Shape::Normal),
            Knob::Maximize => self.fill(window, Shape::Maximized),
            Knob::Minimize => {
                // There is no wallpaper to bring it back where the first
                // window fills the picture.
                held.minimized = self.dress != Dress::Bare;
                self.say(News::Minimized(true));
                self.refocus();
                self.moved();
            }
        }
    }

    /// Brings back what is minimized: there is no taskbar to do it from.
    fn show_minimized(&mut self) {
        let minimized: Vec<WindowId> = self
            .windows
            .iter()
            .filter(|(_, window)| window.minimized)
            .map(|(window, _)| *window)
            .collect();
        for window in minimized {
            self.raise(window);
        }
    }

    /// Takes the grab of every popup that has one, the last opened first.
    /// Returns whether there was any.
    fn dismiss_popups(&mut self) -> bool {
        let popups = self.windows.iter().rev().filter(|(_, window)| window.grabs());
        let dismissed: Vec<Event> =
            popups.map(|(window, _)| Event::Dismissed { window: *window }).collect();
        let any = !dismissed.is_empty();
        self.events.extend(dismissed);
        any
    }

    fn move_to(&mut self, window: WindowId, at: (i32, i32)) {
        let margins = Margins::of(&self.dressing.theme, Shape::Normal, Bar::Full);
        let Some(held) = self.windows.get(&window) else { return };
        let at = self.kept(at, margins.around(pair(held.size)).0);
        if at == held.at {
            return;
        }
        self.windows.entry(window).and_modify(|held| (held.at, held.moved) = (at, true));
        self.moved();
    }

    /// Has the window's `edge` go `by` points from where the window was
    /// `at`, `size` large.
    fn stretch_by(
        &mut self,
        window: WindowId,
        edge: Edge,
        by: (i32, i32),
        (at, size): ((i32, i32), Size),
    ) {
        let least = Layout::least(&self.dressing.theme, Bar::Full);
        let Some(held) = self.windows.get_mut(&window) else { return };
        let (width, height) = pair(size);
        let side = |start: i32, before: bool, after: bool, by: i32| match (before, after) {
            (true, _) => start - by,
            (_, true) => start + by,
            _ => start,
        };
        let asked = size_of((
            side(width, edge.left(), edge.right(), by.0).max(least.0),
            side(height, edge.top(), edge.bottom(), by.1).max(least.1),
        ));
        let fitted = held.limits.fit(asked);
        let grown = pair(fitted);
        // The edge across from the one that is held stays where it is.
        let x = if edge.left() { at.0 + width - grown.0 } else { at.0 };
        let y = if edge.top() { at.1 + height - grown.1 } else { at.1 };
        let changes = held.size != fitted || !held.resizing;
        (held.at, held.size, held.moved, held.resizing) = ((x, y), fitted, true, true);
        if changes {
            self.configure(window);
            self.moved();
        }
    }

    /// The window is gone: nothing holds it, is over it or is dragged from
    /// it any more.
    pub(super) fn pointer_lost(&mut self, window: WindowId) {
        let pointer = &mut self.pointer;
        pointer.over = pointer.over.filter(|over| *over != window);
        pointer.frame = pointer.frame.filter(|(over, _)| *over != window);
        let held = match pointer.grip {
            Grip::Content(held) | Grip::Knob(held, _) => Some(held),
            Grip::Bar { window: held, .. } | Grip::Edge { window: held, .. } => Some(held),
            Grip::None | Grip::Dead => None,
        };
        if held == Some(window) {
            pointer.grip = if pointer.down > 0 { Grip::Dead } else { Grip::None };
        }
        if let Some(drag) = &mut pointer.drag {
            drag.over = drag.over.filter(|over| *over != window);
            if drag.from == window {
                self.end_drag(true);
            }
        }
    }

    /// What the pointer is to look like where it is.
    pub(super) fn pointer_shape(&self) -> Cursor {
        if let Some(drag) = &self.pointer.drag {
            return Cursor::Shape(match drag.effect {
                Some(DropEffect::Copy) => CursorShape::Copy,
                Some(DropEffect::Move) => CursorShape::Move,
                Some(DropEffect::Link) => CursorShape::Link,
                None => CursorShape::NotAllowed,
            });
        }
        let edge = match (self.pointer.grip, self.pointer.frame) {
            (Grip::Edge { edge, .. }, _) => Some(edge),
            (Grip::None, Some((window, Part::Edge(edge)))) => {
                (!self.veiled(window)).then_some(edge)
            }
            _ => None,
        };
        if let Some(edge) = edge {
            return Cursor::Side(match edge {
                Edge::Left | Edge::Right => Side::Across,
                Edge::Top | Edge::Bottom => Side::Down,
                Edge::TopLeft | Edge::BottomRight => Side::Falling,
                Edge::TopRight | Edge::BottomLeft => Side::Rising,
            });
        }
        let over = match self.pointer.grip {
            Grip::Content(window) => Some(window),
            Grip::None => self.pointer.over,
            _ => None,
        };
        let shape = over.and_then(|window| self.windows.get(&window)).map(|window| window.cursor);
        Cursor::Shape(shape.unwrap_or_default())
    }

    // An app's drag.

    pub fn start_drag(&mut self, window: WindowId) -> Result<(), PlatformError> {
        self.window(window)?;
        if self.pointer.drag.is_some() {
            return Err(refused("a drag of the app's runs already"));
        }
        if self.pointer.grip != Grip::Content(window) {
            return Err(refused("no press on the window holds the pointer"));
        }
        // The pointer is over no window while the drag has it.
        self.tell_pointer(window, PointerKind::Leave);
        self.pointer.over = None;
        self.pointer.grip = Grip::Dead;
        self.pointer.drag = Some(Drag { from: window, over: None, effect: None });
        self.carry_drag();
        Ok(())
    }

    pub fn set_drop(&mut self, effect: Option<DropEffect>) {
        if let Some(drag) = self.pointer.drag.as_mut().filter(|drag| drag.over.is_some()) {
            drag.effect = effect;
        }
    }

    /// Ends the app's drag with nothing dropped, and says so if `told`.
    pub fn end_drag(&mut self, told: bool) {
        if self.pointer.drag.take().is_some() && told {
            self.events.push(Event::DragEnded(DragEnd::Nowhere));
        }
    }

    /// Where the pointer is on `window`, in the window's points.
    fn place_on(&self, window: WindowId) -> (f64, f64) {
        self.within(window, self.pointer.at)
    }

    fn carry_drag(&mut self) {
        let inside = self.pointer.inside;
        let over = match self.spot(self.pointer.at) {
            Spot::Content(window) if inside => Some(window),
            _ => None,
        };
        let Some(drag) = &mut self.pointer.drag else { return };
        let before = drag.over;
        if before != over {
            (drag.over, drag.effect) = (over, None);
            if let Some(window) = before {
                self.events.push(Event::Drag { window, event: DragEvent::Leave });
            }
        }
        if let Some(window) = over {
            let (x, y) = self.place_on(window);
            let event = if before == over {
                DragEvent::Motion { x, y }
            } else {
                DragEvent::Enter { x, y, from: None }
            };
            self.events.push(Event::Drag { window, event });
        }
    }

    /// The person lets go of the drag: it is dropped where the app said that
    /// a drop does something.
    fn let_go(&mut self) {
        let Some(drag) = self.pointer.drag.take() else { return };
        let dropped = drag.over.filter(|_| drag.effect.is_some());
        match (dropped, drag.over) {
            (Some(window), _) => {
                let (x, y) = self.place_on(window);
                self.events.push(Event::Drag { window, event: DragEvent::Drop { x, y } });
            }
            (None, Some(window)) => {
                self.events.push(Event::Drag { window, event: DragEvent::Leave });
            }
            (None, None) => {}
        }
        let end = if dropped.is_some() { DragEnd::Here } else { DragEnd::Nowhere };
        self.events.push(Event::DragEnded(end));
        self.pointer.grip = Grip::None;
        self.hover();
    }
}
