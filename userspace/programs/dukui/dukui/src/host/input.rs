// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's input to a window: the pointer hit-tested to its widgets,
//! and the wheel to the scroll areas under it; keys are `keys.rs`'s.
//!
//! A press goes to the widgets under the pointer, which then get the
//! pointer's moves and its release wherever the pointer goes, as a
//! button that was pressed ends its press when the button comes up
//! outside it. Otherwise a widget the pointer leaves gets a
//! `PointerPhase::Leave`, so a hover shows only while the pointer is over
//! it, and the deepest widget under the pointer that names a shape for
//! the pointer has it shown.
//!
//! A press of the middle button on a text control pastes the primary
//! selection at the place it put the caret, when windowd offers one, as
//! it does while the person has middle-click paste on.

use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{
    Button, CursorShape, Modifiers, Platform, PointerEvent, PointerKind, WindowId,
};

use super::dock::Held;
use super::guard::{self, By};
use super::long_press::Resting;
use super::{Common, WindowHost, menus};
use crate::command::Route;
use crate::element::{Act, Node};
use crate::layout::{Point, Vector};
use crate::runtime::EditBy;
use crate::widget::{
    Event, PointerButton, PointerEvent as Pointing, PointerId, PointerKind as Device, PointerPhase,
    PointerSample,
};
use crate::window::FirstClick;
use crate::window_tree::NodeRef;
use crate::{Origin, Standard};

/// How many of the pointer's last places its next is foretold from: the
/// last three give its speed and how that changes.
const FORETOLD_FROM: usize = 3;

/// How long a finger is held on an element before it opens its context
/// menu, or is a long press of it.
pub(crate) const LONG_PRESS: Duration = Duration::from_millis(500);

/// How long that is for the person, in nanoseconds: as long as their
/// accessibility settings make it.
fn long_press() -> u64 {
    let held = crate::system::accessibility().timeout(LONG_PRESS);
    u64::try_from(held.as_nanos()).unwrap_or(u64::MAX)
}

/// What the pointer is over, and what took its press.
#[derive(Debug, Default)]
pub(super) struct Pointer {
    /// The widgets under it, the deepest first.
    hovered: Vec<NodeRef>,
    /// The widgets its press went to, until the last of its buttons comes
    /// up: they have the pointer, wherever it and they go.
    pressed: Option<Vec<NodeRef>>,
    /// Where that press came down, in the window's logical pixels.
    landed: Point,
    /// The buttons down.
    held: Vec<PointerButton>,
    /// Whether a panel that is only lent the keyboard has it.
    pub(super) lent: Lent,
    /// A finger's touch, until it lifts.
    touched: Option<Touched>,
    /// Where it was heard of last, and over which surface's layer; none
    /// once it left.
    last: Option<(Option<usize>, PointerEvent)>,
    /// Whether an open menu held it when the last turn ended.
    under_menu: bool,
    /// Its last places as it moved, the newest last.
    moves: Vec<PointerSample>,
    /// How far ahead of the input the frame it changes shows: the latch
    /// lead the window server told, which the foretold place is for.
    pub(super) lead: Duration,
    /// The shape it shows, and the window or surface it shows it over,
    /// once it was set.
    pub(super) cursor: Option<(WindowId, CursorShape)>,
}

/// Whether a panel that is only lent the keyboard has it
/// ([`dukui_platform::shell::Panel::lent`]).
#[derive(Debug, Default)]
pub(super) enum Lent {
    /// It has it from no press.
    #[default]
    No,
    /// A press gave it the keyboard, which goes back once the press is over.
    Pressed,
    /// The press was in a field: it has the keyboard until this widget, the
    /// one with the focus, goes.
    Used(NodeRef),
}

/// A finger's touch that has not lifted yet.
#[derive(Debug)]
struct Touched {
    /// The widgets it went to.
    chain: Vec<NodeRef>,
    /// Where it landed, in the window, and when, as its events say.
    at: (Point, Duration),
    /// When it has been held for [`LONG_PRESS`], on the clock the tips go
    /// by, until then.
    long: Option<u64>,
    /// The long press it may become.
    rests: Option<Resting>,
}

/// The cancel that a widget gets which loses the pointer at `event`, one of
/// the pointer's.
fn cancel_of(event: &Event) -> Option<Event> {
    let Event::Pointer(event) = event else { return None };
    let time = Duration::from_micros(event.time());
    let cancel = Pointing::builder(event.kind(), PointerPhase::Cancel, event.position(), time)
        .of_pointer(event.pointer());
    Some(Event::Pointer(cancel))
}

impl Pointer {
    /// The finger that is down opens no context menu however long it stays,
    /// and is no long press.
    pub(super) fn held_for_nothing(&mut self) {
        if let Some(touched) = &mut self.touched {
            (touched.long, touched.rests) = (None, None);
        }
    }

    /// Whether a button is down, also one whose press a drag took over.
    pub(super) fn is_down(&self) -> bool {
        self.holds_press() || !self.held.is_empty()
    }

    /// Whether a press holds the pointer, which its widgets keep until
    /// its last button comes up.
    pub(super) fn holds_press(&self) -> bool {
        self.pressed.is_some() || self.touched.is_some()
    }

    /// Where the press that holds the pointer came down, which may have
    /// moved off its widgets since; `at` while none does.
    pub(super) fn came_down(&self, at: Point) -> Point {
        if self.pressed.is_some() { self.landed } else { at }
    }

    /// The widgets a press went to, and the cancel they are owed, when
    /// the pointer left with a button down, as `left` tells. A pointer
    /// leaves mid-press only when something took it (a window move, a
    /// grab), so its release never comes: the press ends here, and the
    /// next press goes where the pointer is (section 16.3).
    fn cancel(&mut self, left: &Event) -> Option<(Vec<NodeRef>, Event)> {
        let cancel = cancel_of(left)?;
        let chain = self.pressed.take()?;
        self.held.clear();
        Some((chain, cancel))
    }

    /// The widgets a press went to, and the cancel they are owed, as a
    /// drag takes the pointer from them at the move `moved`.
    pub(super) fn give_up_press(&mut self, moved: &Event) -> Option<(Vec<NodeRef>, Event)> {
        let held = self.held.first().copied();
        let given_up = self.cancel(moved);
        if given_up.is_some() {
            // The button is still down: its release ends the drag.
            self.held.push(held.unwrap_or(PointerButton::Primary));
        }
        given_up
    }

    /// windowd took the pointer with its buttons down, whose releases the
    /// window is not told of.
    pub(super) fn released_elsewhere(&mut self) {
        self.held.clear();
    }

    /// Where it was heard of last, in the points of the window or the surface
    /// it is over.
    pub(super) fn last_place(&self) -> Option<Point> {
        self.last.map(|(_, event)| Point::new(event.x, event.y))
    }

    /// Where it is in the window whose text has the size `text_size`, and
    /// the modifiers held, while the primary button's press holds it there.
    pub(super) fn pressed_place(&self, text_size: f64) -> Option<(Point, Modifiers)> {
        let is_pressed = self.pressed.is_some() && self.held == [PointerButton::Primary];
        let (_, event) = self.last.filter(|(over, _)| is_pressed && over.is_none())?;
        Some((Point::new(event.x / text_size, event.y / text_size), event.modifiers))
    }

    /// The event of a mouse that goes on while the pointer is held at the
    /// place and the time `on`: how far the pointer would have gone, and how
    /// far the mouse itself went.
    pub(super) fn held_moved(
        &self,
        on: (Point, Duration),
        modifiers: Modifiers,
        (by, raw): (Vector, Vector),
    ) -> Event {
        let (at, time) = on;
        let moved = Pointing::builder(Device::Mouse, PointerPhase::Move, at, time)
            .with_modifiers(modifiers)
            .with_buttons(&self.held)
            .with_movement(by, raw);
        let sample = PointerSample::new(at, moved.time()).moved(by);
        Event::Pointer(moved.with_samples(vec![sample], Vec::new()))
    }

    /// `event` with what the platform leaves out: every button held, and
    /// for a move, how far it is from the place before, the place reported and
    /// the one the pointer will most likely be at when the frame shows
    /// (section 16.3).
    fn complete(&mut self, event: Event) -> Event {
        let Event::Pointer(pointer) = event else { return event };
        let pointer = match (pointer.phase(), pointer.button()) {
            (PointerPhase::Down, Some(button)) => {
                if !self.held.contains(&button) {
                    self.held.push(button);
                }
                pointer.of_button(button, &self.held)
            }
            (PointerPhase::Up, Some(button)) => {
                self.held.retain(|held| *held != button);
                pointer.of_button(button, &self.held)
            }
            (PointerPhase::Move, _) => {
                let at = pointer.position();
                let before = self.moves.last().map_or(at, PointerSample::position);
                let by = Vector::new(at.x - before.x, at.y - before.y);
                let sample = PointerSample::new(at, pointer.time()).moved(by);
                self.moves.push(sample);
                if self.moves.len() > FORETOLD_FROM {
                    self.moves.remove(0);
                }
                let lead = u64::try_from(self.lead.as_micros()).unwrap_or(u64::MAX);
                let predicted = foretold(&self.moves, lead).into_iter().collect();
                pointer
                    .with_buttons(&self.held)
                    .with_movement(by, by)
                    .with_samples(vec![sample], predicted)
            }
            (PointerPhase::Leave, _) => {
                self.moves.clear();
                pointer.with_buttons(&self.held)
            }
            _ => pointer.with_buttons(&self.held),
        };
        Event::Pointer(pointer)
    }
}

/// Where the pointer that went through `moves`, the newest last, will
/// most likely be `lead` microseconds after the newest: on from it at its
/// speed, as that speed was changing. None from fewer than two places, or
/// two at one instant.
fn foretold(moves: &[PointerSample], lead: u64) -> Option<PointerSample> {
    let [.., before, last] = moves else { return None };
    let seconds = |from: &PointerSample, to: &PointerSample| {
        let micros = to.time().checked_sub(from.time()).filter(|micros| *micros > 0)?;
        Some(micros as f64 / 1e6)
    };
    let speed = |from: &PointerSample, to: &PointerSample| {
        let took = seconds(from, to)?;
        let (from, to) = (from.position(), to.position());
        Some(((to.x - from.x) / took, (to.y - from.y) / took))
    };
    let now = speed(before, last)?;
    let change = match moves {
        [.., first, before, last] => speed(first, before)
            .zip(seconds(first, last))
            .map(|(then, took)| ((now.0 - then.0) / (took / 2.0), (now.1 - then.1) / (took / 2.0))),
        _ => None,
    };
    let (ax, ay) = change.unwrap_or((0.0, 0.0));
    let ahead = lead as f64 / 1e6;
    let at = last.position();
    let x = at.x + now.0 * ahead + 0.5 * ax * ahead * ahead;
    let y = at.y + now.1 * ahead + 0.5 * ay * ahead * ahead;
    Some(PointerSample::new(Point::new(x, y), last.time().saturating_add(lead)))
}

impl WindowHost {
    /// The paths of the widgets under the pointer, the deepest first.
    pub(crate) fn hovered(&self) -> Vec<Vec<usize>> {
        self.tree.find_all(&self.pointer.hovered)
    }

    /// Sends the pointer's `event` to the widgets it is for.
    pub(super) fn pointer<P: Platform>(&mut self, app: &mut Common<P>, event: &PointerEvent) {
        let in_window = self.pointer_layer.is_none();
        if matches!(event.kind, PointerKind::Enter | PointerKind::Move) {
            self.keyboard.pointer_moved();
        }
        let here = !matches!(event.kind, PointerKind::Leave);
        self.pointer.last = here.then_some((self.pointer_layer, *event));
        if self.pointer_in_overlay()
            && (self.palette_pointer(app, event) || self.emoji_pointer(app, event))
        {
            return;
        }
        let text_size = self.tree.env().text_size;
        let at = Point::new(event.x / text_size, event.y / text_size);
        if matches!(event.kind, PointerKind::Button { pressed: true, .. }) {
            self.find_before_press(app, in_window.then_some(at));
        }
        self.lay_out(app);
        self.point_lists(app, event, in_window.then_some(at));
        if self.list_pointer(app, event) {
            return;
        }
        if matches!(event.kind, PointerKind::Button { pressed: true, .. })
            && !self.pointer_in_card()
        {
            self.tip_pressed(app);
        }
        // A press in the window outside the popups that grab closes them,
        // as windowd leaves a press in the app's own window to the app.
        if in_window
            && matches!(event.kind, PointerKind::Button { pressed: true, .. })
            && self.pointer.pressed.is_none()
            && self.pressed_outside_surfaces(app)
        {
            return;
        }
        let widget_event = self.pointer.complete(Event::from_platform(event, text_size));
        if self.drag_pointer(app, event, at, &widget_event, in_window)
            || (in_window && self.pan_pointer(app, event, at, &widget_event))
        {
            return;
        }
        let mut pressed = self.pointer.pressed.take();
        let mut sent = pressed
            .as_mut()
            .map_or_else(Vec::new, |chain| self.take_from_covered(chain, &widget_event));
        self.pointer.pressed = pressed;
        let dispatched = match event.kind {
            PointerKind::Leave => {
                if let Some((chain, cancel)) = self.pointer.cancel(&widget_event) {
                    sent.extend(self.tree.deliver(&self.tree.find_all(&chain), &cancel).sent);
                }
                sent.extend(self.hover(&[], event));
                None
            }
            PointerKind::Scroll { .. } => {
                let chain = self.hit_to_scroll(at);
                Some(self.tree.deliver(&chain, &widget_event))
            }
            PointerKind::Button { pressed: true, button } => {
                // A second button pressed goes where the first went.
                let chain = match &self.pointer.pressed {
                    Some(chain) => self.tree.find_all(chain),
                    None => self.hit_at(at),
                };
                self.let_lists_go(chain.first().map(Vec::as_slice));
                if self.pointer.pressed.is_none() {
                    self.pointer.landed = at;
                    if self.only_brings_the_window(app) || self.press_held_back(app, &chain, at) {
                        // Its release goes to no widget either.
                        self.pointer.pressed = Some(Vec::new());
                        return;
                    }
                }
                if self.panel.is_some_and(|placed| placed.panel.lent) {
                    self.pointer.lent = Lent::Pressed;
                }
                self.tree.show_ring(false);
                self.keys.used = false;
                // A card takes the pointer and not the keyboard: its button
                // leaves the person in what the card is about.
                if !self.pointer_in_card() {
                    self.tree.focus_pressed(&chain);
                }
                self.pressed_outside_field(&chain);
                let pressed = self.pointer.pressed.take();
                let first = pressed.is_none();
                self.pointer.pressed = pressed.or_else(|| Some(self.tree.node_refs(&chain)));
                // A drag starts only in the window, which alone it moves
                // over.
                if in_window
                    && first
                    && button == Button::Secondary
                    && let Some(chosen) = self.hold_back_press(&chain, at, &widget_event)
                {
                    self.send(app, &chosen);
                    return;
                }
                let dispatched = self.tree.deliver(&chain, &widget_event);
                if in_window && button == Button::Primary && first {
                    let taken_by = dispatched.by.as_deref();
                    if !self.pan_pressed(&chain, (at, event.time), taken_by) {
                        self.drag_pressed(&chain, at, taken_by, button);
                    }
                }
                if button == Button::Middle {
                    self.paste_primary(app, &chain);
                }
                Some(dispatched)
            }
            PointerKind::Button { pressed: false, .. } => {
                // The widgets the press went to keep the pointer until
                // its last button comes up.
                let captured = if self.pointer.held.is_empty() {
                    self.pointer.pressed.take()
                } else {
                    self.pointer.pressed.clone()
                };
                let chain =
                    captured.map_or_else(|| self.hit_at(at), |chain| self.tree.find_all(&chain));
                if let Some(press) = self.take_held_back() {
                    sent.extend(self.tree.deliver(&chain, &press).sent);
                }
                let dispatched = self.tree.deliver(&chain, &widget_event);
                if let Some(lit) = self.lit_at(at) {
                    sent.extend(self.hover(&lit, event));
                }
                Some(dispatched)
            }
            PointerKind::Enter | PointerKind::Move => match &self.pointer.pressed {
                Some(chain) => Some(self.tree.deliver(&self.tree.find_all(chain), &widget_event)),
                None => {
                    let dispatched = self.lit_at(at).map(|chain| {
                        sent.extend(self.hover(&chain, event));
                        self.tree.deliver(&chain, &widget_event)
                    });
                    let cursor = dispatched.as_ref().and_then(|dispatched| dispatched.cursor);
                    self.set_cursor(app, cursor.unwrap_or_default());
                    dispatched
                }
            },
        };
        if let Some(dispatched) = dispatched {
            sent.extend(dispatched.sent);
        }
        self.send(app, &sent);
        // Nothing may change that would lay the window out.
        self.return_lent_keyboard(app);
    }

    /// Whether the window lost the keyboard to another program's and has not
    /// got it back.
    #[cfg(feature = "testing")]
    pub(crate) fn is_without_keyboard(&self) -> bool {
        self.keyboard.is_away()
    }

    /// Whether the press that comes down now gives the window the keyboard
    /// and does nothing else, as the app said of its window.
    fn only_brings_the_window<P: Platform>(&mut self, app: &Common<P>) -> bool {
        self.keyboard.pressed((app.clock)()) && self.first_click == FirstClick::Ignored
    }

    /// Sends `escape` to what the pointer holds when the press passed the
    /// focus on, as a press on a table's header does: the focus path does
    /// not lead to it. Returns whether it let go.
    pub(super) fn held_escape<P: Platform>(&mut self, app: &mut Common<P>, escape: &Event) -> bool {
        let held = self.pointer.pressed.as_deref().and_then(|chain| self.tree.passing_on(chain));
        let Some(held) = held else { return false };
        let dispatched = self.tree.deliver(&[held], escape);
        self.send(app, &dispatched.sent);
        dispatched.handled
    }

    /// A finger touched the platform's window `window` at `(x, y)`, in
    /// its points, at `time`, or lifted from it when not `down`: the
    /// window itself, or one of its surfaces, in which the touch is
    /// hit-tested alone, as the pointer is. The touch lands on the control
    /// whose touch target holds it, and the widgets it went to keep the
    /// finger until it lifts, wherever it lifts, or until it has been held
    /// long enough to open a context menu (`tick_touch`). A touch on the
    /// window while popups that grab are open closes them and goes no
    /// further, as a press does. A touch hides the focus ring and gives no
    /// focus.
    pub(crate) fn touch<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        window: WindowId,
        (x, y): (f64, f64),
        down: bool,
        time: Duration,
    ) {
        if down {
            let text_size = self.tree.env().text_size;
            let at = Point::new(x / text_size, y / text_size);
            self.find_before_press(app, (window == self.id).then_some(at));
            // Which finger a touch is of is not told: the widgets that the one
            // before went to would never hear of its lift.
            let lost = self.give_up_touch(time);
            self.send(app, &lost);
        }
        self.lay_out(app);
        self.tree.show_ring(false);
        self.keys.used = false;
        self.tree.set_long_press(None);
        let kept = if down { None } else { self.pointer.touched.take() };
        let mut sent = Vec::new();
        let (chain, landed) = match kept {
            Some(mut kept) => {
                let (at, _) = kept.at;
                let lifts = Pointing::builder(Device::Touch, PointerPhase::Up, at, time)
                    .of_pointer(PointerId::contact(1));
                sent = self.take_from_covered(&mut kept.chain, &Event::Pointer(lifts));
                (self.tree.find_all(&kept.chain), at)
            }
            None => {
                let Some((layer, corner)) = self.touched_surface(app, window, down) else { return };
                let text_size = self.tree.env().text_size;
                let at = Point::new(corner.x + x / text_size, corner.y + y / text_size);
                if down && layer.is_none() && self.pressed_outside_surfaces(app) {
                    // Its lift goes to no widget, as no widget had its touch.
                    let at = (at, time);
                    self.pointer.touched =
                        Some(Touched { chain: Vec::new(), at, long: None, rests: None });
                    return;
                }
                let (mut chain, at) = self.tree.hit_touch(at, layer);
                if down {
                    if self.only_brings_the_window(app) || self.press_held_back(app, &chain, at) {
                        chain.clear();
                    }
                    let now = self.tip_now(app);
                    let long = Some(now.saturating_add(long_press()));
                    let rests = self.rests_on(&chain, at, now);
                    let chain = self.tree.node_refs(&chain);
                    self.pointer.touched = Some(Touched { chain, at: (at, time), long, rests });
                }
                (chain, at)
            }
        };
        self.touch_lists(app, &chain);
        let (phase, held): (_, &[PointerButton]) = if down {
            (PointerPhase::Down, &[PointerButton::Primary])
        } else {
            (PointerPhase::Up, &[])
        };
        let event = Pointing::builder(Device::Touch, phase, landed, time)
            .of_pointer(PointerId::contact(1))
            .of_button(PointerButton::Primary, held);
        sent.extend(self.tree.deliver(&chain, &Event::Pointer(event)).sent);
        self.guard.arrives(Some(By::Press(landed)));
        self.send(app, &sent);
        self.guard.arrives(None);
    }

    /// Takes the pointer from those of `chain`, the widgets a press went
    /// to, that the view has covered since, as a loading placeholder does:
    /// `event`, the next of the pointer, reaches them no longer, and they
    /// get the cancel they are owed. Returns the commands they sent.
    fn take_from_covered(
        &mut self,
        chain: &mut Vec<NodeRef>,
        event: &Event,
    ) -> Vec<(Vec<usize>, Act)> {
        let covered: Vec<_> =
            chain.iter().filter_map(|node| self.tree.find_covered(node)).collect();
        let Some(cancel) = cancel_of(event).filter(|_| !covered.is_empty()) else {
            return Vec::new();
        };
        chain.retain(|node| self.tree.find_covered(node).is_none());
        self.tree.deliver(&covered, &cancel).sent
    }

    /// Takes the touch under way, now `time`, from the widgets it went to, and
    /// gives the commands they send for that: its lift goes to none.
    pub(super) fn give_up_touch(&mut self, time: Duration) -> Vec<(Vec<usize>, Act)> {
        let Some(touched) = &mut self.pointer.touched else { return Vec::new() };
        let (chain, (at, _)) = (std::mem::take(&mut touched.chain), touched.at);
        let lost = Pointing::builder(Device::Touch, PointerPhase::Cancel, at, time)
            .of_pointer(PointerId::contact(1))
            .of_button(PointerButton::Primary, &[]);
        self.tree.deliver(&self.tree.find_all(&chain), &Event::Pointer(lost)).sent
    }

    /// Has a finger held for [`LONG_PRESS`] by `now` be a long press of the
    /// element it rests on (`long_press.rs`), or open the context menu under
    /// it, as a press of the secondary button does (section 16.6): the
    /// widgets lose the touch, whose lift then goes to none. Where there
    /// is neither, the touch goes on, and no widget has a second press.
    pub(super) fn tick_touch<P: Platform>(&mut self, app: &mut Common<P>, now: u64) {
        let Some(touched) = &mut self.pointer.touched else { return };
        let Some(long) = touched.long else { return };
        let mut rests = touched.rests.take();
        if now < long {
            if let Some(rests) = &mut rests {
                self.step_ring(rests, (now, long));
            }
            if let Some(touched) = &mut self.pointer.touched {
                touched.rests = rests;
            }
            return;
        }
        touched.long = None;
        let ((at, landed), chain) = (touched.at, touched.chain.clone());
        let time = landed.saturating_add(Duration::from_nanos(long_press()));
        self.tree.set_long_press(None);
        if rests.is_some_and(|rests| self.long_pressed(app, &rests, time)) {
            return;
        }
        let chain = self.tree.find_all(&chain);
        if !self.tree.opens_menu(&chain) {
            return;
        }
        let secondary = PointerButton::Secondary;
        let asks = Pointing::builder(Device::Touch, PointerPhase::Down, at, time)
            .of_pointer(PointerId::contact(1))
            .of_button(secondary, &[secondary]);
        let asked = self.tree.deliver(&chain, &Event::Pointer(asks));
        if !asked.handled {
            return;
        }
        let mut sent = self.give_up_touch(time);
        sent.extend(asked.sent);
        self.send(app, &sent);
        self.lay_out(app);
    }

    /// When a finger that is down has been held long enough to open a
    /// context menu or to be a long press, or shows how far it is, on the app's
    /// clock, as the tips go by.
    pub(super) fn touch_due(&self) -> Option<u64> {
        let touched = self.pointer.touched.as_ref()?;
        let long = touched.long?;
        Some(touched.rests.as_ref().map_or(long, |rests| rests.due(long)))
    }

    /// The pointer moved over the widgets of `chain`: each it left is
    /// told so, one the view has covered since too. Returns the commands
    /// they sent.
    fn hover(&mut self, chain: &[Vec<usize>], event: &PointerEvent) -> Vec<(Vec<usize>, Act)> {
        let left = PointerEvent { kind: PointerKind::Leave, ..*event };
        let leave = Event::from_platform(&left, self.tree.env().text_size);
        let mut sent = Vec::new();
        let hovered = self.tree.node_refs(chain);
        for was in std::mem::replace(&mut self.pointer.hovered, hovered) {
            if !self.pointer.hovered.contains(&was)
                && let Some(path) = self.tree.find(&was).or_else(|| self.tree.find_covered(&was))
            {
                sent.extend(self.tree.deliver(&[path], &leave).sent);
            }
        }
        sent
    }

    /// Lights what is under the pointer once no menu holds it: nothing
    /// moved it, so nothing else tells of it. Nothing is lit when it left,
    /// or lay on a surface that closed with the menu.
    pub(super) fn hover_again<P: Platform>(&mut self, app: &mut Common<P>) {
        let under = self.under_menu();
        let held = std::mem::replace(&mut self.pointer.under_menu, under);
        if under || !held || self.pointer.holds_press() {
            return;
        }
        let last = self.pointer.last;
        let last = last.filter(|(layer, _)| layer.is_none_or(|layer| self.shows_layer(layer)));
        let text_size = self.tree.env().text_size;
        let Some((layer, event)) = last else {
            let nowhere = PointerEvent {
                window: self.id,
                kind: PointerKind::Leave,
                x: 0.0,
                y: 0.0,
                modifiers: Modifiers::default(),
                time: Duration::ZERO,
            };
            let sent = self.hover(&[], &nowhere);
            self.send(app, &sent);
            return;
        };
        let event = PointerEvent { kind: PointerKind::Move, ..event };
        let at = Point::new(event.x / text_size, event.y / text_size);
        self.pointer_layer = layer;
        let chain = self.hit_at(at);
        let mut sent = self.hover(&chain, &event);
        let dispatched = self.tree.deliver(&chain, &Event::from_platform(&event, text_size));
        self.set_cursor(app, dispatched.cursor.unwrap_or_default());
        self.pointer_layer = None;
        sent.extend(dispatched.sent);
        self.send(app, &sent);
    }

    /// Sends the commands widgets sent, each with the path of its widget,
    /// runs them in a batch, and shows the view they leave.
    pub(super) fn send<P: Platform>(&mut self, app: &mut Common<P>, sent: &[(Vec<usize>, Act)]) {
        let Some(view) = self.view.clone() else { return };
        self.send_in(app, &view, sent);
    }

    /// [`WindowHost::send`] from elements at paths of `view`, which may
    /// be a view the window showed before, as the one a drag began in:
    /// each command marked `confirm` is held for the person's answer.
    pub(super) fn send_in<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Rc<Node>,
        sent: &[(Vec<usize>, Act)],
    ) {
        if sent.is_empty() {
            return;
        }
        for (path, act) in sent {
            if self.is_held_back(app, (view, path), act) {
                continue;
            }
            if act.unasked {
                let state = app.runtime.act_state(self.root, view, path, act);
                if self.refused(&state) {
                    continue;
                }
            }
            if act.route == Route::Shower {
                self.tell_shower(app, path, act);
                continue;
            }
            let (path, act) = if act.route == Route::Standard {
                match menus::offered_around(view, path, act) {
                    Some((path, act)) => (path, act),
                    None => {
                        if let Some(standard) = Standard::from_id(act.command.id()) {
                            self.choose_standard(standard);
                        }
                        continue;
                    }
                }
            } else {
                (path.as_slice(), act)
            };
            if act.ask || act.command.attributes().confirm {
                match app.runtime.address_of(self.root, view, path, act) {
                    Some(to) => {
                        let held = Held { to, command: act.command.clone_command(), drop: None };
                        self.ask_confirm(app, held, act.emphasis());
                    }
                    None => crate::log::debug(format_args!(
                        "{} needs a confirmation, but nothing receives it; it is dropped",
                        act.command.id()
                    )),
                }
                continue;
            }
            let edit_by = match (&act.run, act.edit) {
                // A text control's edits merge while it is the same
                // control, which its widget's serial names.
                (Some(mark), _) => self
                    .tree
                    .serial_at(path)
                    .map(|control| EditBy::Text { control, mark: mark.clone() }),
                (None, true) => Some(EditBy::Value),
                (None, false) => None,
            };
            app.runtime.send_act_by(self.root, view, path, act, Origin::Person, edit_by);
        }
        self.run_batch(app);
    }

    /// Whether `act`, which the element at `path` of `view` sends as the
    /// person used it, is not run, as what they used was not what they saw
    /// (`guard.rs`). The app's log says so then.
    pub(super) fn is_held_back<P: Platform>(
        &mut self,
        app: &Common<P>,
        (view, path): (&Rc<Node>, &[usize]),
        act: &Act,
    ) -> bool {
        if !act.edit && self.guard.came_too_soon(guard::now(app)) {
            guard::say_too_soon(&*act.command);
            return true;
        }
        // What a drag sends is of the view it began in, which the person
        // chose from with the press that began it.
        let shows = self.view.as_ref().is_some_and(|shown| Rc::ptr_eq(shown, view));
        let is_held_back =
            shows && self.guard.holds_back(&self.tree, view, path, act, guard::now(app));
        if is_held_back {
            guard::say_held_back(&*act.command);
        }
        is_held_back
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64, micros: u64) -> PointerSample {
        PointerSample::new(Point::new(x, y), micros)
    }

    #[test]
    fn a_steady_pointer_is_foretold_on_at_its_speed() {
        let moves = [at(0.0, 0.0, 0), at(10.0, 5.0, 10_000), at(20.0, 10.0, 20_000)];
        let next = foretold(&moves, 10_000).expect("two places or more foretell one");
        assert!((next.position().x - 30.0).abs() < 1e-9, "{next:?}");
        assert!((next.position().y - 15.0).abs() < 1e-9, "{next:?}");
        assert_eq!(next.time(), 30_000);
    }

    #[test]
    fn a_pointer_speeding_up_is_foretold_further() {
        let moves = [at(0.0, 0.0, 0), at(10.0, 0.0, 10_000), at(30.0, 0.0, 20_000)];
        let next = foretold(&moves, 10_000).expect("three places foretell one");
        // 2,000 points a second, gaining 100,000 a second each second.
        assert!(next.position().x > 50.0, "{next:?}");
    }

    #[test]
    fn one_place_or_two_at_one_instant_foretell_nothing() {
        assert!(foretold(&[at(0.0, 0.0, 0)], 10_000).is_none());
        assert!(foretold(&[at(0.0, 0.0, 5), at(4.0, 0.0, 5)], 10_000).is_none());
    }
}
