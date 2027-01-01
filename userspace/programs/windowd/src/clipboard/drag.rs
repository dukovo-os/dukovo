// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags within and between programs (`wl_data_device.start_drag`, ADRs
//! 0844 and 1227): what a program drags goes over its own windows and over
//! those of other programs, and is dropped on one of them.
//!
//! A drag starts from the press that holds the pointer: its serial is
//! that press's, the press was on a window of the program's, and the
//! button is still down. The drag then holds the pointer
//! ([`DragGrab`]) until the button goes up, and every window hears the
//! pointer leave. Each motion finds the surface under the pointer. A
//! window there is entered with an offer of what is dragged (its kinds
//! of data and the actions it allows), told of each motion, and left when
//! the pointer goes.
//!
//! A window of another program is told less ([`Drag::told`]): the kinds of
//! data that are for it ([`super::kinds`]), and nothing it can read until
//! the drag is dropped on it. Where no kind is, and between an elevated
//! program and any other, the window hears nothing, as if the pointer were
//! over no window. The lock ends a drag, and windowd's own cards are no
//! window to one.
//!
//! The program under the pointer does not have the keyboard, so it is told
//! which modifiers are held, and where the drag's picture is, by
//! `dukovo_drag_v1` ([`hands`]). Alt held at a drop on another program's
//! window has the files that are dropped be ones it can change, if the
//! program they are from allows it: windowd then asks that program for
//! [`FILES_TO_CHANGE`], which no other program can ask for.
//!
//! The picture a program gives the drag is drawn under the pointer over
//! every window, but for the program's own where it draws one itself, which
//! it says by the kind [`OWN_KIND`] ([`Clipboard::drag_picture`]).
//!
//! While the drag runs no window has the pointer to set its shape, so
//! windowd does, by what a drop would do ([`Clipboard::drag_shape`]):
//! the shape of a copy (also where the window would ask) or of a move
//! over a window that takes the drop, and that of no drop anywhere
//! else. A copy's shape is the arrow where the set of pointers has no
//! drawing of its own for it (ADR 0877).
//!
//! Let go over a window whose offer took a kind and an action, the drag is
//! dropped there: the window hears `drop`, the source `dnd_drop_performed`,
//! and `dnd_finished` once the window finishes with the offer. The window
//! has the keyboard from then on, for what it may ask. Let go off the
//! program's own windows where nothing takes it, the source hears
//! `dnd_drop_performed` and then `cancelled`. Let go on one of its windows
//! that does not take it, or when Escape is pressed, or the window the drag
//! started from, what it drags with or the program goes, the source hears
//! `cancelled` alone. A drag
//! asked for while one runs, or with no press of the program's holding the
//! pointer, is canceled at once, and the desktop's log says why
//! (`clipboard: ... may not drag: ...`).
//!
//! The keyboard stays where it is until the drop. A drag's offer is
//! never the clipboard's: what it reads it reads from the source of the
//! drag, and only while the offer is the drag's. A drag with no source is
//! the program's own, which it goes on with by the pointer's events.

pub mod hands;

use std::os::fd::AsFd;
use std::sync::{Arc, Mutex, PoisonError};

use smithay::desktop::utils::bbox_from_surface_tree;
use smithay::input::keyboard::ModifiersState;
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, ClickGrab, CursorIcon, Focus, GestureHoldBeginEvent,
    GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent,
    GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData,
    MotionEvent, PointerGrab, PointerInnerHandle, RelativeMotionEvent,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_data_device::WlDataDevice;
use smithay::reexports::wayland_server::protocol::wl_data_device_manager::DndAction;
use smithay::reexports::wayland_server::protocol::wl_data_offer::{self, WlDataOffer};
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, Resource, WEnum,
};
use smithay::utils::{Logical, Point, Rectangle, SERIAL_COUNTER, Serial};
use smithay::wayland::compositor::{self, HookId, SurfaceAttributes};
use sysapi::time::monotonic_ns;
use window_protocols::drag::{FILES_KIND, FILES_TO_CHANGE, Held, OWN_KIND};

use super::input::named;
use super::{Clipboard, Said, kinds};
use crate::clients::{Kind, Peer};
use crate::scene::Dragged;
use crate::shell::{Shell, root_of};

/// The role of a surface that is a drag's picture.
pub const ICON: &str = "wl_data_device.icon";

/// A drag under way.
#[derive(Debug)]
pub struct Drag {
    /// What the program drags with.
    source: WlDataSource,
    /// The program that drags.
    program: Client,
    /// What the program gave to be drawn under the pointer.
    icon: Option<Icon>,
    /// The modifiers that are held.
    held: Held,
    /// The window the drag started from, and the hook that ends the
    /// drag when that window goes.
    origin: (WlSurface, HookId),
    /// The window the pointer is over, if it hears of the drag.
    over: Option<Over>,
}

/// The picture of a drag.
#[derive(Debug)]
struct Icon {
    surface: WlSurface,
    /// Where its corner is from the pointer.
    corner: Point<i32, Logical>,
}

/// The window that the pointer is over, and what it was offered.
#[derive(Debug)]
struct Over {
    surface: WlSurface,
    /// Whether it is another program's than the one that drags.
    across: bool,
    /// An offer for each of its program's data devices.
    offers: Vec<(WlDataDevice, WlDataOffer)>,
    taking: Arc<Taking>,
    /// Where on the window the program was last told the pointer is.
    at: (f64, f64),
}

/// What a window said of an offer of a drag: the state that its offers
/// through each of the program's data devices share.
#[derive(Debug)]
struct Taking(Mutex<Took>);

#[derive(Debug)]
struct Took {
    /// Whether the offer is the drag's: the pointer is over its window,
    /// or the drag was dropped there and the window has not finished.
    live: bool,
    /// Whether the window takes one of the kinds of data dragged.
    takes_kind: bool,
    /// The action the window and the source agree on.
    action: DndAction,
    dropped: bool,
    /// Whether the person held Alt as they dropped.
    alt: bool,
    finished: bool,
}

impl Taking {
    fn live() -> Taking {
        let took = Took {
            live: true,
            takes_kind: false,
            action: DndAction::empty(),
            dropped: false,
            alt: false,
            finished: false,
        };
        Taking(Mutex::new(took))
    }

    fn with<T>(&self, what: impl FnOnce(&mut Took) -> T) -> T {
        what(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// What an offer of a drag offers.
#[derive(Debug)]
pub struct DragOffer {
    source: WlDataSource,
    /// The kinds of data the window was told of.
    kinds: Vec<String>,
    /// Whether the window is another program's than the one that drags.
    across: bool,
    taking: Arc<Taking>,
}

impl DragOffer {
    /// What the source is asked for when the window reads data of the kind
    /// `kind`, if it may: another program's window once the drag was dropped
    /// on it, and files to change where the person held Alt and the source
    /// has them.
    fn read(&self, kind: String) -> Option<String> {
        let (dropped, alt) =
            self.taking.with(|took| took.live.then_some((took.dropped, took.alt)))?;
        let may = self.source.is_alive() && self.kinds.contains(&kind) && (dropped || !self.across);
        let to_change = || {
            let said = self.source.data::<Said>();
            said.is_some_and(|said| said.kinds().iter().any(|kind| kind == FILES_TO_CHANGE))
        };
        if self.across && alt && kind == FILES_KIND && to_change() {
            return may.then(|| FILES_TO_CHANGE.to_owned());
        }
        may.then_some(kind)
    }
}

/// The action a drop takes, of those the source allows (`source`) and
/// the window would take (`window`): the window's `preferred` one if
/// both allow it, else asking, copying and moving in that order, as the
/// protocol's reference compositor chooses.
pub fn chosen(source: DndAction, window: DndAction, preferred: DndAction) -> DndAction {
    let both = source & window;
    let single = [DndAction::Ask, DndAction::Copy, DndAction::Move];
    if single.contains(&preferred) && both.contains(preferred) {
        return preferred;
    }
    single.into_iter().find(|action| both.contains(*action)).unwrap_or(DndAction::empty())
}

/// Whether `object` is of the program `program`.
fn is_of(object: &impl Resource, program: &Client) -> bool {
    object.client().is_some_and(|client| client == *program)
}

/// Where the picture `icon` lies from the pointer: an empty rectangle for one
/// with nothing drawn yet.
fn lies(icon: &Icon) -> Rectangle<i32, Logical> {
    bbox_from_surface_tree(&icon.surface, icon.corner)
}

/// The time now as the protocols carry it: the monotonic clock's, in
/// milliseconds, the low 32 bits.
fn now_ms() -> u32 {
    (monotonic_ns() / 1_000_000) as u32
}

impl Drag {
    /// The kinds of data that a window of `program` is told of: none for a
    /// window that hears nothing of the drag.
    fn told(&self, program: &Client) -> Vec<String> {
        let elevated = |program: &Client| Peer::of(program).who.kind == Kind::Elevated;
        if *program != self.program && (elevated(program) || elevated(&self.program)) {
            return Vec::new();
        }
        kinds::told_to(&self.source, program)
    }

    /// Enters the window `surface` of `program` at `at`, with an offer of
    /// what is dragged, of the kinds `told`, through each of the program's
    /// data devices.
    fn enter(
        &self,
        devices: &[WlDataDevice],
        display: &DisplayHandle,
        (surface, program, told): (WlSurface, &Client, &[String]),
        at: (f64, f64),
        serial: u32,
    ) -> Over {
        let taking = Arc::new(Taking::live());
        let across = *program != self.program;
        let actions = self.source.data::<Said>().map_or(DndAction::empty(), Said::actions);
        let mut offers = Vec::new();
        for device in devices.iter().filter(|device| is_of(*device, program)) {
            let offer = DragOffer {
                source: self.source.clone(),
                kinds: told.to_vec(),
                across,
                taking: Arc::clone(&taking),
            };
            let made = program.create_resource::<WlDataOffer, DragOffer, Shell>(
                display,
                device.version(),
                offer,
            );
            let Ok(offer) = made else { continue };
            device.data_offer(&offer);
            for kind in told {
                offer.offer(kind.clone());
            }
            if offer.version() >= 3 {
                offer.source_actions(actions);
            }
            device.enter(serial, &surface, at.0, at.1, Some(&offer));
            offers.push((device.clone(), offer));
        }
        Over { surface, across, offers, taking, at }
    }

    /// Takes the hook off the window the drag started from: the drag
    /// ends.
    fn unhook(&self) {
        compositor::remove_destruction_hook(&self.origin.0, self.origin.1.clone());
    }
}

impl Over {
    /// The pointer left the window, or the drag ended with nothing
    /// dropped: the window's offers are spent.
    fn leave(self) {
        self.taking.with(|took| took.live = false);
        for (device, _) in &self.offers {
            device.leave();
        }
    }
}

impl Took {
    /// Whether a drop here is taken: the window takes a kind of data
    /// and an action. A program older than the drop's actions
    /// (version 3) takes a drop by its kind alone.
    fn takes(&self, version: u32) -> bool {
        self.live && self.takes_kind && (!self.action.is_empty() || version < 3)
    }
}

impl Clipboard {
    /// Whether a drag runs.
    pub fn drags(&self) -> bool {
        self.drag.is_some()
    }

    /// The surface that the drag under way began on.
    pub fn drag_origin(&self) -> Option<&WlSurface> {
        self.drag.as_ref().map(|drag| &drag.origin.0)
    }

    /// The pointer's shape while a drag runs, which says what a drop
    /// where it is would do: no window has the pointer to set it.
    pub fn drag_shape(&self) -> Option<CursorIcon> {
        let over = self.drag.as_ref()?.over.as_ref();
        let action = over.and_then(|over| {
            let version = over.offers.first()?.1.version();
            over.taking.with(|took| took.takes(version).then_some(took.action))
        });
        Some(match action {
            Some(action) if action == DndAction::Move => CursorIcon::Move,
            // Asking has no shape of its own and reads as a copy.
            Some(_) => CursorIcon::Copy,
            None => CursorIcon::NotAllowed,
        })
    }

    /// The picture to draw under the pointer while a drag runs, and where
    /// its corner is from there. A program that has a kind of its own for
    /// what it drags draws the picture in its own windows itself.
    pub fn drag_picture(&self) -> Option<(&WlSurface, Point<i32, Logical>)> {
        let drag = self.drag.as_ref()?;
        let icon = drag.icon.as_ref().filter(|icon| icon.surface.is_alive())?;
        let own = drag.over.as_ref().is_some_and(|over| !over.across);
        let draws = || {
            let said = drag.source.data::<Said>();
            said.is_some_and(|said| said.kinds().iter().any(|kind| kind == OWN_KIND))
        };
        (!own || !draws()).then_some((&icon.surface, icon.corner))
    }

    /// Whether what is dragged has a picture, which shows or not by the
    /// window it is over.
    fn drag_has_picture(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.icon.is_some())
    }

    /// The program that drags drew `surface` anew: if it is the drag's
    /// picture, it lies where that says from now on.
    pub fn picture_drawn(&mut self, surface: &WlSurface) {
        let Some(drag) = self.drag.as_mut() else { return };
        let Some(icon) = drag.icon.as_mut().filter(|icon| icon.surface == *surface) else { return };
        let moved = compositor::with_states(surface, |states| {
            states.cached_state.get::<SurfaceAttributes>().current().buffer_delta.take()
        });
        icon.corner += moved.unwrap_or_default();
        if let Some(over) = &drag.over {
            self.hands.picture(&over.surface, lies(icon));
        }
    }

    /// The person holds the modifiers `held`.
    pub fn drag_held(&mut self, held: Held) {
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.held != held) else { return };
        drag.held = held;
        if let Some(over) = &drag.over {
            self.hands.held(&over.surface, held);
        }
    }

    /// The pointer is at `location` on the desktop, over `focus`, a
    /// surface with the place of its corner, or over no program's
    /// surface. A surface whose program is told of no kind of data is no
    /// surface to the drag.
    fn drag_over(
        &mut self,
        focus: Option<(WlSurface, Point<f64, Logical>)>,
        location: Point<f64, Logical>,
        serial: u32,
        time: u32,
    ) {
        let Some(drag) = self.drag.as_mut() else { return };
        let on = focus.as_ref().map(|(surface, _)| surface);
        if let Some(over) = drag.over.take_if(|over| Some(&over.surface) != on) {
            over.leave();
        }
        let Some((surface, corner)) = focus else { return };
        let at: (f64, f64) = (location - corner).into();
        if let Some(over) = &mut drag.over {
            // A window that changed under a pointer that did not move is
            // not told of a motion.
            if over.at != at {
                over.at = at;
                for (device, _) in &over.offers {
                    device.motion(time, at.0, at.1);
                }
            }
            return;
        }
        let Some(program) = surface.client() else { return };
        let told = drag.told(&program);
        if told.is_empty() {
            return;
        }
        self.hands.held(&surface, drag.held);
        self.hands.picture(&surface, drag.icon.as_ref().map_or_default(lies));
        let entered = (surface, &program, &told[..]);
        drag.over = Some(drag.enter(&self.devices, &self.display, entered, at, serial));
    }

    /// The button that held the pointer went up: the drag is dropped on
    /// the window it is over if that window takes it, and canceled
    /// otherwise.
    fn drop_drag(&mut self) {
        let Some(drag) = self.drag.take() else { return };
        drag.unhook();
        let Drag { source, over, held, .. } = drag;
        // A program that drags between its own windows cannot tell from a
        // cancel alone whether what it dragged was let go off them or given
        // up: for the first, it hears first that a drop was made.
        let Some(over) = over else {
            said_dropped(&source);
            return source.cancelled();
        };
        let version = over.offers.first().map_or(3, |(_, offer)| offer.version());
        if !over.taking.with(|took| took.takes(version)) {
            if over.across {
                said_dropped(&source);
            }
            over.leave();
            return source.cancelled();
        }
        over.taking.with(|took| (took.dropped, took.alt) = (true, held.alt));
        // The window is left as the pointer is its own again; the offer
        // stays the drag's until the window finishes with it.
        for (device, _) in &over.offers {
            device.drop();
            device.leave();
        }
        if let Some(program) = over.offers.first().and_then(|(device, _)| device.client()) {
            self.inputs.brought(&program.id(), monotonic_ns());
        }
        self.dropped_on = Some(over.surface);
        said_dropped(&source);
    }

    /// Ends the drag with nothing dropped: the window it is over hears
    /// the pointer leave, and the source that the drag is canceled.
    fn cancel_drag(&mut self) {
        let Some(drag) = self.drag.take() else { return };
        drag.unhook();
        if let Some(over) = drag.over {
            over.leave();
        }
        drag.source.cancelled();
    }
}

/// Tells `source` that a drop was made, if its version has the word for it.
fn said_dropped(source: &WlDataSource) {
    if source.version() >= 3 {
        source.dnd_drop_performed();
    }
}

/// The modifiers `keys` as a drag's window is told of them.
fn held_of(keys: &ModifiersState) -> Held {
    Held { shift: keys.shift, ctrl: keys.ctrl, alt: keys.alt, logo: keys.logo }
}

impl Shell {
    /// `program` asks to drag what `source` has from its window
    /// `origin`, by the press of `serial`, with `icon` drawn under the
    /// pointer. Refused, the source is canceled, which the program reads
    /// as a drag dropped nowhere.
    pub(super) fn start_drag(
        &mut self,
        program: &Client,
        source: WlDataSource,
        (origin, icon): (WlSurface, Option<WlSurface>),
        serial: Serial,
    ) {
        let start = match self.drag_press(program, &origin, serial) {
            Ok(start) => start,
            Err(why) => {
                crate::log::say(&format!("clipboard: {} may not drag: {why}", named(program)));
                return source.cancelled();
            }
        };
        let Some(pointer) = self.seat.get_pointer() else { return source.cancelled() };
        let hook = compositor::add_destruction_hook(&origin, |shell: &mut Shell, gone| {
            shell.drag_origin_gone(gone);
        });
        let icon = icon.map(|surface| {
            self.windows.tell_at(&surface, pointer.current_location());
            Icon { surface, corner: Point::default() }
        });
        self.clipboard.drag = Some(Drag {
            source,
            program: program.clone(),
            icon,
            held: self.held(),
            origin: (origin, hook),
            over: None,
        });
        pointer.set_grab(self, DragGrab { start }, serial, Focus::Clear);
        // The desktop finds what is under the pointer as it settles, and
        // the drag enters the window there without waiting for a motion.
        self.changed.windows = true;
    }

    /// The modifiers that the person holds, as a drag's window is told.
    pub fn held(&self) -> Held {
        let keyboard = self.seat.get_keyboard();
        keyboard.map_or_default(|keyboard| held_of(&keyboard.modifier_state()))
    }

    /// The picture of what is dragged, where it shows on the desktop.
    pub fn dragged(&self) -> Option<Dragged<'_>> {
        let (surface, corner) = self.clipboard.drag_picture()?;
        Some(Dragged { surface, at: self.pointer_at().to_i32_floor() + corner })
    }

    /// Gives the keyboard to the window that something was dropped on, for
    /// what it may ask: whether to copy or to move, or a name.
    pub fn go_to_dropped(&mut self) {
        let dropped = self.clipboard.dropped_on.take();
        let window =
            dropped.and_then(|surface| self.windows.of_surface(&root_of(&surface)).cloned());
        if let Some(window) = window
            && self.active() != Some(&window)
        {
            self.focus(Some(&window));
        }
    }

    /// The press that holds the pointer for `program`'s drag from
    /// `origin` by `serial`, or why there is none.
    fn drag_press(
        &self,
        program: &Client,
        origin: &WlSurface,
        serial: Serial,
    ) -> Result<GrabStartData<Shell>, &'static str> {
        if self.clipboard.drags() {
            return Err("a drag runs already");
        }
        let pointer = self.seat.get_pointer().ok_or("the desktop has no pointer")?;
        // The implicit grab of a press, and not a menu's or a drag's.
        let pressed = pointer.with_grab(|_, grab| grab.is::<ClickGrab<Shell>>());
        let start = pointer.grab_start_data().filter(|_| pressed == Some(true));
        let start = start.filter(|_| pointer.has_grab(serial));
        let start = start.ok_or("no button it was sent the press of with that serial is down")?;
        let on = start.focus.as_ref().map(|(surface, _)| surface.client());
        let own = |of: Option<Client>| of.is_some_and(|of| of == *program);
        if !on.is_some_and(own) || !own(origin.client()) {
            return Err("the press was not on a window of its own");
        }
        Ok(start)
    }

    /// Ends the drag with nothing dropped, as Escape does, and gives the
    /// pointer back to the window under it.
    pub fn end_drag(&mut self) {
        if !self.clipboard.drags() {
            return;
        }
        let Some(pointer) = self.seat.get_pointer() else { return };
        // The drag's grab cancels the drag as it is unset.
        pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), now_ms());
    }

    /// The window `gone` went: a drag that started from it ends.
    fn drag_origin_gone(&mut self, gone: &WlSurface) {
        if self.clipboard.drag.as_ref().is_some_and(|drag| drag.origin.0 == *gone) {
            self.end_drag();
        }
    }

    /// `source` is gone: a drag of it ends.
    pub(super) fn drag_source_gone(&mut self, source: &WlDataSource) {
        if self.clipboard.drag.as_ref().is_some_and(|drag| drag.source == *source) {
            self.end_drag();
        }
    }
}

/// The pointer while a drag holds it: it is no window's, and the drag
/// finds the window under it at each motion.
pub struct DragGrab {
    /// The press the drag started from.
    start: GrabStartData<Shell>,
}

impl PointerGrab<Shell> for DragGrab {
    fn motion(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        // One that stays where it is tells what came to lie under it, and is
        // no step of the person's.
        if handle.current_location() != event.location {
            shell.carried_over(focus.as_ref().map(|(surface, _)| surface));
        }
        handle.motion(shell, None, event);
        shell.clipboard.drag_over(focus, event.location, event.serial.into(), event.time);
        // The picture goes with the pointer.
        shell.changed.windows |= shell.clipboard.drag_has_picture();
    }

    fn relative_motion(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(shell, None, event);
    }

    fn button(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        event: &ButtonEvent,
    ) {
        if handle.current_pressed().is_empty() {
            shell.clipboard.drop_drag();
            handle.unset_grab(self, shell, event.serial, event.time, true);
        }
    }

    fn axis(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        details: AxisFrame,
    ) {
        handle.axis(shell, details);
    }

    fn frame(&mut self, shell: &mut Shell, handle: &mut PointerInnerHandle<'_, Shell>) {
        handle.frame(shell);
    }

    fn gesture_swipe_begin(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        event: &GestureSwipeBeginEvent,
    ) {
        handle.gesture_swipe_begin(shell, event);
    }

    fn gesture_swipe_update(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        event: &GestureSwipeUpdateEvent,
    ) {
        handle.gesture_swipe_update(shell, event);
    }

    fn gesture_swipe_end(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        event: &GestureSwipeEndEvent,
    ) {
        handle.gesture_swipe_end(shell, event);
    }

    fn gesture_pinch_begin(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        event: &GesturePinchBeginEvent,
    ) {
        handle.gesture_pinch_begin(shell, event);
    }

    fn gesture_pinch_update(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        event: &GesturePinchUpdateEvent,
    ) {
        handle.gesture_pinch_update(shell, event);
    }

    fn gesture_pinch_end(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        event: &GesturePinchEndEvent,
    ) {
        handle.gesture_pinch_end(shell, event);
    }

    fn gesture_hold_begin(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        event: &GestureHoldBeginEvent,
    ) {
        handle.gesture_hold_begin(shell, event);
    }

    fn gesture_hold_end(
        &mut self,
        shell: &mut Shell,
        handle: &mut PointerInnerHandle<'_, Shell>,
        event: &GestureHoldEndEvent,
    ) {
        handle.gesture_hold_end(shell, event);
    }

    fn start_data(&self) -> &GrabStartData<Shell> {
        &self.start
    }

    /// The grab ends with the drag, or before it: replaced by another
    /// grab, or discarded as the window pressed on went. A drag that
    /// still runs then is canceled.
    fn unset(&mut self, shell: &mut Shell) {
        shell.clipboard.cancel_drag();
        shell.changed.windows = true;
    }
}

impl Dispatch<WlDataOffer, DragOffer> for Shell {
    fn request(
        _shell: &mut Shell,
        _client: &Client,
        offer: &WlDataOffer,
        request: wl_data_offer::Request,
        of: &DragOffer,
        _display: &DisplayHandle,
        _init: &mut DataInit<'_, Shell>,
    ) {
        use wl_data_offer::Request;
        match request {
            Request::Accept { mime_type, .. } => {
                let takes = mime_type.as_ref().is_some_and(|kind| of.kinds.contains(kind));
                // What was dropped stays as the window took it: an answer
                // to a motion before the drop comes after it.
                let dropped = of.taking.with(|took| {
                    if !took.dropped {
                        took.takes_kind = takes;
                    }
                    took.dropped
                });
                if !dropped {
                    of.source.target(mime_type.filter(|_| takes));
                }
            }
            Request::Receive { mime_type, fd } => {
                if let Some(kind) = of.read(mime_type) {
                    of.source.send(kind, fd.as_fd());
                }
            }
            Request::SetActions { dnd_actions, preferred_action } => {
                set_actions(offer, of, dnd_actions, preferred_action);
            }
            Request::Finish => finish(offer, of),
            // `destroy` is told of in `destroyed`.
            _ => {}
        }
    }

    fn destroyed(_shell: &mut Shell, _client: ClientId, _offer: &WlDataOffer, of: &DragOffer) {
        // A drop the window lets go of unfinished took nothing.
        let unfinished = of.taking.with(|took| took.dropped && !took.finished);
        if unfinished && of.source.version() >= 3 {
            of.source.cancelled();
        }
    }
}

/// The window says which actions it would take a drop with through
/// `offer`, and which it prefers.
fn set_actions(
    offer: &WlDataOffer,
    of: &DragOffer,
    actions: WEnum<DndAction>,
    preferred: WEnum<DndAction>,
) {
    let (Ok(actions), Ok(preferred)) = (actions.into_result(), preferred.into_result()) else {
        let why = "the actions are not the protocol's";
        return offer.post_error(wl_data_offer::Error::InvalidActionMask, why);
    };
    if preferred.bits().count_ones() > 1 {
        let why = "the preferred action is more than one";
        return offer.post_error(wl_data_offer::Error::InvalidAction, why);
    }
    let source = of.source.data::<Said>().map_or(DndAction::empty(), Said::actions);
    let action = chosen(source, actions, preferred);
    let changed = of.taking.with(|took| {
        // After the drop, only a window that asks the person what to do
        // says the action yet.
        let open = !took.dropped || took.action == DndAction::Ask;
        let changed = took.live && open && took.action != action;
        if changed {
            took.action = action;
        }
        changed
    });
    if changed {
        offer.action(action);
        of.source.action(action);
    }
}

/// The window is done with a drop through `offer`.
fn finish(offer: &WlDataOffer, of: &DragOffer) {
    let finished = of.taking.with(|took| {
        let done = took.dropped && !took.finished && took.takes_kind && !took.action.is_empty();
        if done {
            (took.finished, took.live) = (true, false);
        }
        done
    });
    if finished {
        of.source.dnd_finished();
    } else {
        let why = "nothing was dropped through the offer that took a kind and an action";
        offer.post_error(wl_data_offer::Error::InvalidFinish, why);
    }
}

#[cfg(test)]
mod tests {
    use smithay::reexports::wayland_server::protocol::wl_data_device_manager::DndAction;

    use super::chosen;

    #[test]
    fn the_window_s_preferred_action_is_taken_when_both_allow_it() {
        let both = DndAction::Copy | DndAction::Move;
        assert_eq!(chosen(both, both, DndAction::Move), DndAction::Move);
        assert_eq!(chosen(both, both, DndAction::Copy), DndAction::Copy);
    }

    #[test]
    fn without_a_preference_both_allow_copying_is_chosen_before_moving() {
        let both = DndAction::Copy | DndAction::Move;
        assert_eq!(chosen(both, both, DndAction::empty()), DndAction::Copy);
        assert_eq!(chosen(both, DndAction::Move, DndAction::Copy), DndAction::Move);
    }

    #[test]
    fn an_action_only_one_side_allows_is_none() {
        assert_eq!(chosen(DndAction::Copy, DndAction::Move, DndAction::Move), DndAction::empty());
        assert_eq!(
            chosen(DndAction::empty(), DndAction::Copy, DndAction::Copy),
            DndAction::empty()
        );
    }
}
