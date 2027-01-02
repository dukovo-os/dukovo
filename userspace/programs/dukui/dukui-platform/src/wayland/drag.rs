// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags on windowd: the app's own, which goes over its windows and those
//! of other programs, and another program's over the app's windows
//! (section 16.4 of the design, ADRs 0844 and 1227).
//!
//! A drag starts from the last press of a pointer's button, which the
//! window server holds the pointer for ([`Told::start_drag`]). Its
//! `wl_data_source` offers what other programs can read of it, and
//! [`OWN_KIND`], which windowd tells to the app's own windows alone:
//! there the app resolves the drop itself and nothing is read. The enter,
//! motion, leave and drop that the seat's data device tells of either kind
//! become [`Event::Drag`], and the source's end [`Event::DragEnded`].
//!
//! `dukovo_drag_v1` says which modifiers are held and where the drag's
//! picture lies. Its events are taken from the connection as they are read,
//! before the queue's, so that what is known of both when a drag enters is
//! what was sent just before.
//!
//! When a drag ends as it starts, look at `WAYLAND_DEBUG=1` for the
//! `start_drag` and its serial; when nothing can be read of a drop, for the
//! `receive` and whether it came between the drop and the `finish`.

use std::fmt;
use std::io::{self, PipeReader};
use std::os::fd::AsFd;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sysapi::memory::MemoryFile;
use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::{
    wl_buffer, wl_data_device, wl_data_offer, wl_data_source, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::viewporter::client::wp_viewport;
use window_protocols::client::{Drag as Hands, DragTold};
use window_protocols::drag::{Held, OWN_KIND};

use super::Told;
use super::clipboard::{Kinds, flush, kinds_of};
use super::window::refused;
use crate::clipboard::{Offer, serve};
use crate::{
    DragEnd, DragEvent, DragOut, DragPicture, DropEffect, Dropped, Event, Incoming, Modifiers,
    PicturePlace, PlatformError, WindowId,
};

/// What the Wayland platform keeps of drags.
#[derive(Debug, Default)]
pub(super) struct Drags {
    /// What says which modifiers are held, bound when the window server
    /// offered it.
    pub(super) hands: Option<Hands>,
    held: Modifiers,
    picture: PicturePlace,
    /// The serial of the last press of a pointer's button.
    pressed: Option<u32>,
    /// The app's drag, while one runs.
    own: Option<Own>,
    /// The window of the app's that a drag is over.
    over: Option<Over>,
}

/// The drag that the app started.
#[derive(Debug)]
struct Own {
    source: wl_data_source::WlDataSource,
    /// Shown over the windows of other programs until the drag ends.
    _picture: Option<Picture>,
    /// It was dropped on one of the app's windows.
    here: bool,
    /// The person let go of it: the window server said that a drop was made.
    let_go: bool,
    /// What the window server said last that a drop does.
    does: DropEffect,
}

/// The window of the app's that a drag is over.
#[derive(Debug)]
struct Over {
    window: WindowId,
    carried: Carried,
    /// The serial of the enter, which each acceptance names.
    serial: u32,
    /// What the app last said a drop there does.
    effect: Option<DropEffect>,
    /// Where on the window the drag was last told to be.
    at: (f64, f64),
}

/// What a drag brings to a window of the app's.
#[derive(Debug)]
enum Carried {
    /// What the app holds itself: the offer is only to be answered.
    Own(wl_data_offer::WlDataOffer),
    /// Another program's.
    Theirs(Arc<Theirs>),
}

/// The offer of another program's drag, until the app is done with it.
struct Theirs {
    offer: wl_data_offer::WlDataOffer,
    connection: Connection,
    kinds: Vec<String>,
    actions: DndAction,
    stage: Mutex<Stage>,
}

/// How far another program's drag is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// It is over the window.
    Carried,
    /// It was dropped there.
    Dropped,
    /// The app is done with it, or it went elsewhere: the offer is gone.
    Over,
}

/// The action that stands for `effect`.
fn action_of(effect: DropEffect) -> DndAction {
    match effect {
        DropEffect::Move => DndAction::Move,
        DropEffect::Copy | DropEffect::Link => DndAction::Copy,
    }
}

impl Theirs {
    fn stage(&self) -> MutexGuard<'_, Stage> {
        // It is one value.
        self.stage.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends it, unless it is over already: with what was done, if it was
    /// dropped and something was.
    fn end(&self, effect: Option<DropEffect>) {
        let before = std::mem::replace(&mut *self.stage(), Stage::Over);
        if before == Stage::Over {
            return;
        }
        if let Some(effect) = effect.filter(|_| before == Stage::Dropped) {
            // What its program does not allow would leave the offer with
            // no action at all, and it is an error to finish such a one.
            let action = action_of(effect);
            if self.actions.contains(action) {
                self.offer.set_actions(action, action);
            }
            self.offer.finish();
        }
        self.offer.destroy();
        // A connection that is gone is found by the loop's next read.
        let _ = flush(&self.connection);
    }
}

impl fmt::Debug for Theirs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Theirs")
            .field("kinds", &self.kinds)
            .field("actions", &self.actions)
            .field("stage", &*self.stage())
            .finish_non_exhaustive()
    }
}

impl Drop for Theirs {
    fn drop(&mut self) {
        self.end(None);
    }
}

impl Dropped for Theirs {
    fn receive(&self, mime: &str) -> Result<PipeReader, PlatformError> {
        let stage = self.stage();
        if *stage != Stage::Dropped || !self.kinds.iter().any(|kind| kind == mime) {
            let why = format!("what was dropped has no {mime}, or not any more");
            return Err(PlatformError::Io(io::Error::new(io::ErrorKind::NotFound, why)));
        }
        let (reader, writer) = io::pipe()?;
        self.offer.receive(mime.to_owned(), writer.as_fd());
        drop(stage);
        flush(&self.connection)?;
        Ok(reader)
    }

    fn finish(&self, effect: Option<DropEffect>) {
        self.end(effect);
    }
}

impl Over {
    /// Says what a drop does.
    fn answer(&mut self, effect: Option<DropEffect>) {
        self.effect = effect;
        let (offer, kind) = match &self.carried {
            Carried::Own(offer) => (offer, Some(OWN_KIND.to_owned())),
            Carried::Theirs(theirs) => (&theirs.offer, theirs.kinds.first().cloned()),
        };
        let action = effect.map_or(DndAction::empty(), action_of);
        offer.accept(self.serial, kind.filter(|_| effect.is_some()));
        offer.set_actions(action, action);
    }

    /// The drag went elsewhere, or is no more.
    fn leave(self) {
        match self.carried {
            Carried::Own(offer) => offer.destroy(),
            Carried::Theirs(theirs) => theirs.end(None),
        }
    }
}

/// What shows with the pointer: a surface of its own, with one buffer.
#[derive(Debug)]
struct Picture {
    surface: wl_surface::WlSurface,
    viewport: Option<wp_viewport::WpViewport>,
    buffer: wl_buffer::WlBuffer,
    pool: wl_shm_pool::WlShmPool,
    corner: (i32, i32),
}

/// The surface of a drag's picture, among the app's windows'.
struct OfPicture;

impl Picture {
    /// The surface that shows `picture`, which shows nothing until
    /// [`Picture::show`].
    fn new(told: &Told, picture: &DragPicture, queue: &QueueHandle<Told>) -> io::Result<Picture> {
        let lacks = || io::Error::from(io::ErrorKind::Unsupported);
        let compositor = told.compositor.as_ref().ok_or_else(lacks)?;
        let shm = told.shm.as_ref().ok_or_else(lacks)?;
        // Without it a picture of another scale would show too large.
        let scaled = (picture.scale - 1.0).abs() > f64::EPSILON;
        let viewporter = told.viewporter.as_ref();
        if scaled && viewporter.is_none() {
            return Err(lacks());
        }
        let (width, height) = (i32::from(picture.width), i32::from(picture.height));
        let length = usize::from(picture.width) * usize::from(picture.height) * 4;
        let size = i32::try_from(length).map_err(|_| lacks())?;
        if length == 0 || picture.pixels.len() != length {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut memory = MemoryFile::new()?;
        memory.set_len(length as u64)?;
        let (mut mapping, descriptor) = memory.seal_and_give(length)?;
        mapping.bytes_mut()[..length].copy_from_slice(&picture.pixels);
        let pool = shm.create_pool(descriptor.as_fd(), size, queue, ());
        let format = wl_shm::Format::Argb8888;
        let buffer = pool.create_buffer(0, width, height, width * 4, format, queue, ());
        let surface = compositor.create_surface(queue, OfPicture);
        let viewport = viewporter.map(|all| all.get_viewport(&surface, queue, ()));
        if let Some(viewport) = &viewport {
            let side = |pixels: i32| (f64::from(pixels) / picture.scale).round().max(1.0) as i32;
            viewport.set_destination(side(width), side(height));
        }
        let corner = (picture.corner.0.round() as i32, picture.corner.1.round() as i32);
        Ok(Picture { surface, viewport, buffer, pool, corner })
    }

    /// Shows it with its corner where it is from the pointer, which the
    /// surface can say once a drag has it.
    fn show(&self) {
        let (x, y) = self.corner;
        if self.surface.version() >= 5 {
            self.surface.offset(x, y);
            self.surface.attach(Some(&self.buffer), 0, 0);
        } else {
            self.surface.attach(Some(&self.buffer), x, y);
        }
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.surface.commit();
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        self.surface.destroy();
        self.buffer.destroy();
        self.pool.destroy();
    }
}

impl Drags {
    /// The window server sent the app's windows the press of `serial` of a
    /// pointer's button.
    pub(super) fn pressed(&mut self, serial: u32) {
        self.pressed = Some(serial);
    }

    /// Takes in what is said of the modifiers and the picture, and gives
    /// what of it changed.
    fn hear(&mut self) -> (Option<Modifiers>, Option<PicturePlace>) {
        let before = (self.held, self.picture);
        for told in self.hands.as_ref().map_or_default(Hands::told) {
            match told {
                DragTold::Held(held) => self.held = held_of(held),
                DragTold::Picture((x, y), (width, height)) => {
                    let [x, y, width, height] = [x, y, width, height].map(f64::from);
                    self.picture = PicturePlace { x, y, width, height };
                }
            }
        }
        let held = (self.held != before.0).then_some(self.held);
        (held, (self.picture != before.1).then_some(self.picture))
    }

    /// Says what a drop of the drag over one of the app's windows does
    /// where it is. Returns whether the window server was told: not of
    /// what it knows, nor of a drag over none of the app's windows.
    pub(super) fn set_drop(&mut self, effect: Option<DropEffect>) -> bool {
        let Some(over) = self.over.as_mut().filter(|over| over.effect != effect) else {
            return false;
        };
        over.answer(effect);
        true
    }

    /// Ends the app's drag with nothing dropped.
    pub(super) fn end(&mut self) {
        // The window server cancels a drag whose source goes.
        let Some(own) = self.own.take() else { return };
        own.source.destroy();
        if let Some(over) = self.over.take() {
            over.leave();
        }
    }
}

/// The modifiers as the window server says them of a drag.
fn held_of(held: Held) -> Modifiers {
    Modifiers {
        shift: held.shift,
        control: held.ctrl,
        alt: held.alt,
        logo: held.logo,
        ..Modifiers::default()
    }
}

impl Told {
    /// Starts a drag of `out` from `window` with the last press of a
    /// pointer's button.
    pub(super) fn start_drag(
        &mut self,
        window: WindowId,
        out: DragOut,
    ) -> Result<(), PlatformError> {
        let open = self.windows.get(&window).ok_or(PlatformError::NoWindow(window))?;
        let Some((manager, device, queue)) = self.data.starts() else {
            return Err(PlatformError::Lacks("wl_data_device_manager"));
        };
        if self.drags.own.is_some() {
            return Err(refused("a drag of the app's runs already"));
        }
        let kinds = out.offer.kinds();
        // A drag whose picture cannot be made goes without one.
        let made = |picture| Picture::new(self, picture, &queue).ok();
        let picture = out.picture.as_ref().filter(|_| !kinds.is_empty()).and_then(made);
        let source = manager.create_data_source(&queue, Arc::new(out.offer));
        source.offer(OWN_KIND.to_owned());
        for kind in kinds {
            source.offer(kind);
        }
        let mut actions =
            out.effects.iter().fold(DndAction::empty(), |all, one| all | action_of(*one));
        actions.set(DndAction::Ask, out.asks);
        source.set_actions(actions);
        // With no press at all, the serial is one no event had, and the
        // window server ends the drag as it starts.
        let serial = self.drags.pressed.unwrap_or(0);
        let shown = picture.as_ref().map(|picture| &picture.surface);
        device.start_drag(Some(&source), &open.surface, shown, serial);
        if let Some(picture) = &picture {
            picture.show();
        }
        self.drags.own = Some(Own {
            source,
            _picture: picture,
            here: false,
            let_go: false,
            does: DropEffect::Copy,
        });
        Ok(())
    }

    /// What the seat's data device said of a drag over the app's windows.
    pub(super) fn drag_told(&mut self, event: wl_data_device::Event, connection: &Connection) {
        match event {
            wl_data_device::Event::Enter { serial, surface, x, y, id: Some(offer) } => {
                let Some(&window) = surface.data::<WindowId>() else { return offer.destroy() };
                self.drags.hear();
                let (carried, from) = if self.drags.own.is_some() {
                    (Carried::Own(offer), None)
                } else {
                    let (theirs, incoming) = self.incoming(offer, connection);
                    (Carried::Theirs(theirs), Some(incoming))
                };
                let (x, y) = self.within(Some(window), (x, y));
                // Nothing is taken until the app says what a drop does.
                let over = Over { window, carried, serial, at: (x, y), effect: None };
                if let Some(before) = self.drags.over.replace(over) {
                    before.leave();
                }
                self.events
                    .push_back(Event::Drag { window, event: DragEvent::Enter { x, y, from } });
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                let Some(window) = self.drags.over.as_ref().map(|over| over.window) else {
                    return;
                };
                let (x, y) = self.within(Some(window), (x, y));
                if let Some(over) = &mut self.drags.over {
                    over.at = (x, y);
                }
                self.events.push_back(Event::Drag { window, event: DragEvent::Motion { x, y } });
            }
            wl_data_device::Event::Leave => {
                // The leave that follows a drop finds none.
                let Some(over) = self.drags.over.take() else { return };
                let window = over.window;
                over.leave();
                self.events.push_back(Event::Drag { window, event: DragEvent::Leave });
            }
            wl_data_device::Event::Drop => {
                let Some(over) = self.drags.over.take() else { return };
                let Over { window, carried, effect, at: (x, y), .. } = over;
                match carried {
                    // The data is never read, so the app finishes at once.
                    // A drop let go as the app said that it does nothing
                    // after all took nothing, which the offer's end says:
                    // to finish it is an error that ends the connection.
                    Carried::Own(offer) => {
                        if effect.is_some() {
                            offer.finish();
                        }
                        offer.destroy();
                        if let Some(own) = &mut self.drags.own {
                            own.here = true;
                        }
                    }
                    Carried::Theirs(theirs) if effect.is_some() => {
                        *theirs.stage() = Stage::Dropped;
                    }
                    Carried::Theirs(theirs) => theirs.end(None),
                }
                self.events.push_back(Event::Drag { window, event: DragEvent::Drop { x, y } });
            }
            _ => {}
        }
    }

    /// What `offer` says of another program's drag, and the handle its data
    /// is read by.
    fn incoming(
        &self,
        offer: wl_data_offer::WlDataOffer,
        connection: &Connection,
    ) -> (Arc<Theirs>, Incoming) {
        let kinds = kinds_of(&offer);
        // A program that says nothing lets a drop copy.
        let said = offer.data::<Kinds>().and_then(Kinds::actions);
        let actions = said.unwrap_or(DndAction::Copy);
        let effects = [(DndAction::Copy, DropEffect::Copy), (DndAction::Move, DropEffect::Move)];
        let effects = effects.into_iter().filter(|(action, _)| actions.contains(*action));
        let effects = effects.map(|(_, effect)| effect).collect();
        let theirs = Arc::new(Theirs {
            offer,
            connection: connection.clone(),
            kinds: kinds.clone(),
            actions,
            stage: Mutex::new(Stage::Carried),
        });
        let incoming = Incoming {
            kinds,
            effects,
            asks: actions.contains(DndAction::Ask),
            held: self.drags.held,
            picture: self.drags.picture,
            data: Arc::clone(&theirs) as Arc<dyn Dropped>,
        };
        (theirs, incoming)
    }

    /// Tells the app of what changed about the drag over one of its
    /// windows: the modifiers, and where the picture lies.
    pub(super) fn hear_drag(&mut self) {
        let (held, picture) = self.drags.hear();
        let Some(over) = &self.drags.over else { return };
        let window = over.window;
        let told = [held.map(DragEvent::Held), picture.map(DragEvent::Picture)];
        self.events.extend(told.into_iter().flatten().map(|event| Event::Drag { window, event }));
    }
}

/// The app's drag, with what it offers.
impl Dispatch<wl_data_source::WlDataSource, Arc<Offer>> for Told {
    fn event(
        told: &mut Told,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        offer: &Arc<Offer>,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_data_source::Event::Send { mime_type, fd } = event {
            // The pipe of a kind that is not held closes with `fd`, and so
            // does one that cannot be served.
            if let Some(bytes) = offer.bytes(&mime_type) {
                let _ = serve(fd.into(), bytes);
            }
            return;
        }
        let Some(own) = told.drags.own.as_mut().filter(|own| own.source.id() == source.id()) else {
            return;
        };
        if let wl_data_source::Event::Action { dnd_action: WEnum::Value(action) } = event {
            if !action.is_empty() {
                own.does =
                    if action == DndAction::Move { DropEffect::Move } else { DropEffect::Copy };
            }
            return;
        }
        // windowd says that a drop was made, and then that the drag is
        // canceled, for one let go where none of the app's windows is and
        // nothing takes it.
        if matches!(event, wl_data_source::Event::DndDropPerformed) {
            own.let_go = true;
        }
        let Some(end) = ended(&event, (own.here, own.let_go), own.does) else { return };
        told.drags.own = None;
        source.destroy();
        told.events.push_back(Event::DragEnded(end));
    }
}

/// How `event` of the drag's source ends the drag, if it does: the window
/// server ends one that a window took with `dnd_finished`, and any other
/// with `cancelled`. `here` says whether it was dropped on a window of the
/// app's, `let_go` whether it was let go of at all, and `does` what a drop
/// did last.
fn ended(
    event: &wl_data_source::Event,
    (here, let_go): (bool, bool),
    does: DropEffect,
) -> Option<DragEnd> {
    match event {
        wl_data_source::Event::DndFinished if here => Some(DragEnd::Here),
        wl_data_source::Event::DndFinished => Some(DragEnd::Elsewhere(does)),
        wl_data_source::Event::Cancelled if let_go && !here => Some(DragEnd::LetGo),
        wl_data_source::Event::Cancelled => Some(DragEnd::Nowhere),
        _ => None,
    }
}

impl Dispatch<wl_surface::WlSurface, OfPicture> for Told {
    fn event(
        _told: &mut Told,
        _surface: &wl_surface::WlSurface,
        _event: wl_surface::Event,
        _: &OfPicture,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        // Which screens it is on, which changes nothing about it.
    }
}

delegate_noop!(Told: wl_shm_pool::WlShmPool);
// It is written once, and what the window server does with it after is all
// the same.
delegate_noop!(Told: ignore wl_buffer::WlBuffer);

#[cfg(test)]
mod tests {
    use super::super::primary::Input;
    use super::*;

    #[test]
    fn a_drag_starts_from_the_last_press_of_a_button_and_not_of_a_key() {
        let mut told = Told::default();
        told.note_input(41, Input::Button(0x110), true);
        told.note_input(42, Input::Key(30), true);
        told.note_input(43, Input::Button(0x110), false);
        assert_eq!(told.drags.pressed, Some(41));
        assert_eq!(told.pressed, Some(42));
    }

    #[test]
    fn a_drag_ends_where_it_was_taken() {
        let finished = wl_data_source::Event::DndFinished;
        let cancelled = wl_data_source::Event::Cancelled;
        let does = DropEffect::Move;
        assert_eq!(ended(&finished, (true, true), does), Some(DragEnd::Here));
        assert_eq!(ended(&finished, (false, true), does), Some(DragEnd::Elsewhere(does)));
        assert_eq!(ended(&cancelled, (true, false), does), Some(DragEnd::Nowhere));
        assert_eq!(ended(&cancelled, (false, true), does), Some(DragEnd::LetGo));
        assert_eq!(ended(&wl_data_source::Event::DndDropPerformed, (false, true), does), None);
    }

    #[test]
    fn a_window_server_with_no_data_device_manager_starts_no_drag() {
        let started = Told::default().start_drag(WindowId(1), DragOut::default());
        assert!(matches!(started, Err(PlatformError::NoWindow(WindowId(1)))));
    }
}
