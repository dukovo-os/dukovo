// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clipboard on windowd: `wl_data_device_manager`, the seat's
//! `wl_data_device`, the `wl_data_offer` that tells what is on the
//! clipboard and the `wl_data_source` that offers what the app copied
//! (section 16.5 of the design).
//!
//! The window server takes a selection only with the serial of a key or
//! button press of the app's own, in the last second (section 45.4), so
//! the keyboard and the pointer hand every such serial to
//! [`Told::note_input`]. The handle the app copies and reads with
//! ([`WaylandClipboard`]) shares what the objects heard with the queue's
//! dispatching, through one lock that is never held while a message is
//! waited for.
//!
//! A source the app offered stays its own until windowd cancels it, which
//! it does to a source it refuses, and to the one it held when it takes
//! another. So a copy windowd refuses, as one that answers to a press of
//! too long ago, leaves the one before on the clipboard.
//!
//! A drag of the app's ([`Data::start_drag`]) offers one private kind,
//! [`DRAG_KIND`], whose data is never read: windowd lets the drag over
//! the app's own windows alone, and the app resolves the drop itself.
//! The drag starts from the last press of a pointer's button, which the
//! window server holds the pointer for; the device's enter, motion,
//! leave and drop over the app's windows become [`Event::Drag`], and the
//! source's end [`Event::DragEnded`]. Any other offer of a drag is let
//! go as it enters. When a copy does not reach other programs, look at
//! `WAYLAND_DEBUG=1` for the `set_selection` and the serial it carried;
//! when a drag ends as it starts, at the `start_drag` and its serial.

use std::io::{self, PipeReader};
use std::os::fd::AsFd;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::{wl_data_device, wl_data_device_manager, wl_data_offer};
use wayland_client::protocol::{wl_data_source, wl_seat, wl_surface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};

use super::primary::Input;
use super::window::refused;
use super::{Told, gone};
use crate::clipboard::{self, Clipboard, Offer};
use crate::{DragEvent, DropEffect, Event, PlatformError, WindowId};

/// The version of `wl_data_device_manager` the app binds: the lowest that
/// has everything used here is 1; 3 is what windowd's smithay offers.
pub(super) const MANAGER_VERSION: u32 = 3;

/// The one kind of data a drag of the app's offers. The drop is resolved
/// inside the app, so nothing reads it.
pub(super) const DRAG_KIND: &str = "application/x-dukovo-drag";

/// How many sources the app has offered at most without word of which the
/// window server holds. windowd answers each within a turn of its loop, and
/// the app makes no more copies than this in one.
pub(super) const SOURCES_MOST: usize = 16;

/// What the clipboard's objects heard, and what the handle needs to
/// speak for them.
#[derive(Debug, Default)]
pub(super) struct Held {
    manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    device: Option<wl_data_device::WlDataDevice>,
    queue: Option<QueueHandle<Told>>,
    /// The offer that is the clipboard's selection, and its kinds.
    selection: Option<wl_data_offer::WlDataOffer>,
    kinds: Vec<String>,
    /// The sources the app offered that the window server has not canceled,
    /// the last offered last, with what each offers.
    sources: Vec<(wl_data_source::WlDataSource, Arc<Offer>)>,
    /// The serial of the last key or button press in the app's windows.
    serial: Option<u32>,
    /// The serial of the last press of a pointer's button, which a drag
    /// starts from.
    button_serial: Option<u32>,
    /// The source of the app's drag, while one runs.
    drag: Option<wl_data_source::WlDataSource>,
    /// The window of the app's the drag is over, while it is over one.
    over: Option<Over>,
    /// The drag was dropped: the leave that follows the drop is none of
    /// the app's.
    dropped: bool,
}

/// The window a drag of the app's is over, and its offer.
#[derive(Debug)]
struct Over {
    window: WindowId,
    offer: wl_data_offer::WlDataOffer,
    /// The serial of the enter, which each acceptance names.
    serial: u32,
    /// What the app last said a drop there does.
    effect: Option<DropEffect>,
    /// Where on the window the drag was last told to be.
    at: (f64, f64),
}

/// The kinds an offer has told so far, kept in the object.
#[derive(Debug, Default)]
pub(super) struct Kinds(Mutex<Vec<String>>);

impl Kinds {
    pub(super) fn push(&self, kind: String) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(kind);
    }

    pub(super) fn all(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// What the Wayland platform keeps of the clipboard.
#[derive(Debug, Default)]
pub(super) struct Data {
    pub(super) manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    shared: Arc<Mutex<Held>>,
}

fn locked(held: &Mutex<Held>) -> MutexGuard<'_, Held> {
    // Every change to what is held is a few assignments that leave it
    // whole.
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Data {
    /// The handle the app copies and reads the clipboard with.
    pub(super) fn handle(&self, connection: &Connection) -> Arc<dyn Clipboard> {
        Arc::new(WaylandClipboard {
            held: Arc::clone(&self.shared),
            connection: connection.clone(),
        })
    }

    /// Makes the seat's data device, once the window server offered both.
    pub(super) fn open(&mut self, seat: Option<&wl_seat::WlSeat>, queue: &QueueHandle<Told>) {
        let (Some(manager), Some(seat)) = (&self.manager, seat) else { return };
        let mut held = locked(&self.shared);
        if held.device.is_some() {
            return;
        }
        held.device = Some(manager.get_data_device(seat, queue, ()));
        held.manager = Some(manager.clone());
        held.queue = Some(queue.clone());
    }

    /// Starts a drag from `surface`, a window's, with the last press of a
    /// pointer's button.
    pub(super) fn start_drag(&self, surface: &wl_surface::WlSurface) -> Result<(), PlatformError> {
        let mut held = locked(&self.shared);
        let held = &mut *held;
        let (Some(manager), Some(device), Some(queue)) = (&held.manager, &held.device, &held.queue)
        else {
            return Err(PlatformError::Lacks("wl_data_device_manager"));
        };
        if held.drag.is_some() {
            return Err(refused("a drag of the app's runs already"));
        }
        let source = manager.create_data_source(queue, ());
        source.offer(DRAG_KIND.to_owned());
        source.set_actions(DndAction::Copy | DndAction::Move);
        // With no press at all, the serial is one no event had, and the
        // window server ends the drag as it starts.
        device.start_drag(Some(&source), surface, None, held.button_serial.unwrap_or(0));
        held.drag = Some(source);
        held.dropped = false;
        Ok(())
    }

    /// Says what a drop of the app's drag does where it is. Returns
    /// whether the window server was told: not of what it knows, nor of a
    /// drag over none of the app's windows.
    pub(super) fn set_drop(&self, effect: Option<DropEffect>) -> bool {
        let mut held = locked(&self.shared);
        let Some(over) = held.over.as_mut().filter(|over| over.effect != effect) else {
            return false;
        };
        over.effect = effect;
        let action = match effect {
            Some(DropEffect::Move) => DndAction::Move,
            Some(DropEffect::Copy | DropEffect::Link) => DndAction::Copy,
            None => DndAction::empty(),
        };
        over.offer.accept(over.serial, effect.map(|_| DRAG_KIND.to_owned()));
        over.offer.set_actions(action, action);
        true
    }

    /// Ends the app's drag with nothing dropped.
    pub(super) fn end_drag(&self) {
        let mut held = locked(&self.shared);
        // The window server cancels a drag whose source goes.
        if let Some(source) = held.drag.take() {
            source.destroy();
        }
        if let Some(over) = held.over.take() {
            over.offer.destroy();
        }
    }
}

impl Data {
    /// Makes the source that offers `offer` and gives it to `give`, which
    /// has the window server take it, in place of the one before if it does.
    pub(super) fn offer(
        &self,
        offer: Arc<Offer>,
        give: impl FnOnce(&wl_data_source::WlDataSource),
    ) -> Result<(), PlatformError> {
        locked(&self.shared).offer(offer, give)
    }

    /// Lets go of what the app offers, if it does.
    pub(super) fn let_go(&self) {
        locked(&self.shared).let_go();
    }
}

impl Held {
    /// Lets go of what the app offers. Returns whether there was any.
    fn let_go(&mut self) -> bool {
        let sources = std::mem::take(&mut self.sources);
        // A source that is no longer the selection leaves the one that is.
        sources.iter().for_each(|(source, _)| source.destroy());
        !sources.is_empty()
    }

    /// As [`Data::offer`].
    fn offer(
        &mut self,
        offer: Arc<Offer>,
        give: impl FnOnce(&wl_data_source::WlDataSource),
    ) -> Result<(), PlatformError> {
        let (Some(manager), Some(queue)) = (&self.manager, &self.queue) else {
            return Err(PlatformError::Lacks("wl_data_device_manager"));
        };
        let source = manager.create_data_source(queue, ());
        for kind in offer.kinds() {
            source.offer(kind);
        }
        give(&source);
        if self.sources.len() == SOURCES_MOST {
            self.sources.remove(0).0.destroy();
        }
        self.sources.push((source, offer));
        Ok(())
    }
}

impl Told {
    /// The app's windows were sent the event of `serial`: `input` went
    /// down if `pressed`, else up. A copy answers to the last press, a
    /// selection to the last press or release ([`super::primary`]).
    pub(super) fn note_input(&mut self, serial: u32, input: Input, pressed: bool) {
        if pressed {
            let mut held = locked(&self.data.shared);
            held.serial = Some(serial);
            if matches!(input, Input::Button(_)) {
                held.button_serial = Some(serial);
            }
            drop(held);
            self.pressed = Some(serial);
        }
        self.primary.note_input(serial, input, pressed);
    }
}

/// The handle to the clipboard on the window server.
#[derive(Debug)]
struct WaylandClipboard {
    held: Arc<Mutex<Held>>,
    connection: Connection,
}

/// Sends what was asked of the window server; a connection that is full
/// sends the rest when the loop can write.
pub(super) fn flush(connection: &Connection) -> Result<(), PlatformError> {
    use wayland_client::backend::WaylandError;
    match connection.flush() {
        Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
        result => result.map_err(gone),
    }
}

impl Clipboard for WaylandClipboard {
    fn set(&self, offer: Offer) -> Result<(), PlatformError> {
        let mut held = locked(&self.held);
        let device = held.device.clone().ok_or(PlatformError::Lacks("wl_data_device_manager"))?;
        let serial = held.serial.ok_or_else(|| {
            PlatformError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no key or button was pressed in the app's windows to copy after",
            ))
        })?;
        held.offer(Arc::new(offer), |source| device.set_selection(Some(source), serial))?;
        drop(held);
        flush(&self.connection)
    }

    fn clear(&self) {
        if !locked(&self.held).let_go() {
            return;
        }
        // A connection that is gone is found by the loop's next read.
        let _ = flush(&self.connection);
    }

    fn kinds(&self) -> Vec<String> {
        locked(&self.held).kinds.clone()
    }

    fn receive(&self, mime: &str) -> Result<PipeReader, PlatformError> {
        let reader = {
            let held = locked(&self.held);
            let offer = held.selection.as_ref().filter(|_| held.kinds.iter().any(|k| k == mime));
            let offer = offer.ok_or_else(|| {
                PlatformError::Io(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("the clipboard holds no {mime}"),
                ))
            })?;
            let (reader, writer) = io::pipe()?;
            offer.receive(mime.to_owned(), writer.as_fd());
            reader
        };
        flush(&self.connection)?;
        Ok(reader)
    }
}

impl Dispatch<wl_data_device_manager::WlDataDeviceManager, ()> for Told {
    fn event(
        _told: &mut Told,
        _manager: &wl_data_device_manager::WlDataDeviceManager,
        _event: wl_data_device_manager::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        // The manager has no events.
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for Told {
    fn event(
        told: &mut Told,
        _device: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            wl_data_device::Event::Selection { id } => {
                let kinds = id.as_ref().map_or_default(kinds_of);
                let mut held = locked(&told.data.shared);
                if let Some(before) = std::mem::replace(&mut held.selection, id) {
                    before.destroy();
                }
                held.kinds.clone_from(&kinds);
                drop(held);
                told.events.push_back(Event::Clipboard(kinds));
            }
            wl_data_device::Event::Enter { serial, surface, x, y, id: Some(offer) } => {
                let window = surface.data::<WindowId>().copied();
                let mut held = locked(&told.data.shared);
                let (Some(window), true) = (window, held.drag.is_some()) else {
                    // A drag the app did not start is none of its own.
                    return offer.destroy();
                };
                // Nothing is taken until the app says what a drop does.
                let over = Over { window, offer, serial, at: (x, y), effect: None };
                if let Some(before) = held.over.replace(over) {
                    before.offer.destroy();
                }
                told.events.push_back(Event::Drag { window, event: DragEvent::Enter { x, y } });
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                let mut held = locked(&told.data.shared);
                let Some(over) = held.over.as_mut() else { return };
                over.at = (x, y);
                let event = DragEvent::Motion { x, y };
                told.events.push_back(Event::Drag { window: over.window, event });
            }
            wl_data_device::Event::Leave => {
                let mut held = locked(&told.data.shared);
                if let Some(over) = held.over.take() {
                    over.offer.destroy();
                    let event = DragEvent::Leave;
                    told.events.push_back(Event::Drag { window: over.window, event });
                }
            }
            wl_data_device::Event::Drop => {
                let mut held = locked(&told.data.shared);
                let Some(over) = held.over.take() else { return };
                held.dropped = true;
                // The data is never read, so the app finishes at once. A
                // drop let go as the app said that it does nothing after
                // all took nothing, which the offer's end says: to finish
                // it is an error that ends the connection.
                if over.effect.is_some() {
                    over.offer.finish();
                }
                over.offer.destroy();
                let (x, y) = over.at;
                told.events.push_back(Event::Drag {
                    window: over.window,
                    event: DragEvent::Drop { x, y },
                });
            }
            _ => {}
        }
    }

    event_created_child!(Told, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, Kinds::default()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, Kinds> for Told {
    fn event(
        _told: &mut Told,
        _offer: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        kinds: &Kinds,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            kinds.push(mime_type);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for Told {
    fn event(
        told: &mut Told,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let mut held = locked(&told.data.shared);
        if held.drag.as_ref().is_some_and(|drag| drag.id() == source.id()) {
            if let Some(dropped) = drag_ended(&event, held.dropped) {
                held.drag = None;
                source.destroy();
                told.events.push_back(Event::DragEnded { dropped });
            }
            // A drag's kind is never read: `send`'s pipe closes with it.
            return;
        }
        let ours = held.sources.iter().position(|(kept, _)| kept.id() == source.id());
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                // A kind that is not held, or a source that is no longer
                // the app's, is answered by closing the pipe, which is an
                // empty read.
                let bytes = ours.and_then(|at| held.sources[at].1.bytes(&mime_type));
                if let Some(bytes) = bytes {
                    // A pipe that cannot be served is closed with `fd`.
                    let _ = clipboard::serve(fd.into(), bytes);
                }
            }
            wl_data_source::Event::Cancelled => {
                if let Some(at) = ours {
                    held.sources.remove(at);
                }
                source.destroy();
            }
            _ => {}
        }
    }
}

/// Whether `event` of the drag's source ends the drag, and if so whether
/// it was dropped: the window server ends a drag the app's window took
/// with `dnd_finished`, and any other with `cancelled`.
fn drag_ended(event: &wl_data_source::Event, dropped: bool) -> Option<bool> {
    match event {
        wl_data_source::Event::DndFinished => Some(dropped),
        wl_data_source::Event::Cancelled => Some(false),
        _ => None,
    }
}

/// The kinds a `wl_data_offer` told.
fn kinds_of(offer: &wl_data_offer::WlDataOffer) -> Vec<String> {
    offer.data::<Kinds>().map_or_default(Kinds::all)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::*;

    fn connection() -> Connection {
        let (ours, _server) = UnixStream::pair().unwrap();
        Connection::from_socket(ours).unwrap()
    }

    #[test]
    fn a_window_server_with_no_data_device_manager_has_no_clipboard() {
        let data = Data::default();
        let clipboard = data.handle(&connection());
        assert!(matches!(
            clipboard.set(Offer::default()),
            Err(PlatformError::Lacks("wl_data_device_manager"))
        ));
        assert!(clipboard.kinds().is_empty());
        assert!(clipboard.receive("text/plain").is_err());
        clipboard.clear();
    }

    #[test]
    fn a_drag_starts_from_the_last_press_of_a_button_and_not_of_a_key() {
        let mut told = Told::default();
        told.note_input(41, Input::Button(0x110), true);
        told.note_input(42, Input::Key(30), true);
        told.note_input(43, Input::Button(0x110), false);
        assert_eq!(locked(&told.data.shared).button_serial, Some(41));
        assert_eq!(told.pressed, Some(42));
    }

    #[test]
    fn a_drag_ends_dropped_only_when_finished_after_a_drop() {
        let finished = wl_data_source::Event::DndFinished;
        let cancelled = wl_data_source::Event::Cancelled;
        assert_eq!(drag_ended(&finished, true), Some(true));
        assert_eq!(drag_ended(&cancelled, true), Some(false));
        assert_eq!(drag_ended(&cancelled, false), Some(false));
        assert_eq!(drag_ended(&wl_data_source::Event::DndDropPerformed, true), None);
    }

    #[test]
    fn the_serial_of_the_last_press_is_kept_for_the_next_copy_and_popup() {
        let mut told = Told::default();
        assert_eq!(locked(&told.data.shared).serial, None);
        told.note_input(41, Input::Key(30), true);
        told.note_input(42, Input::Key(30), false);
        assert_eq!(locked(&told.data.shared).serial, Some(41));
        assert_eq!(told.pressed, Some(41));
    }
}
