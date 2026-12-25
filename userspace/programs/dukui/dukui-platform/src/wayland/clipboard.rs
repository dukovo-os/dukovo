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
//! The device also tells of drags, which are in [`super::drag`]. When a copy
//! does not reach other programs, look at `WAYLAND_DEBUG=1` for the
//! `set_selection` and the serial it carried.

use std::io::{self, PipeReader};
use std::os::fd::AsFd;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::{wl_data_device, wl_data_device_manager, wl_data_offer};
use wayland_client::protocol::{wl_data_source, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};

use super::primary::Input;
use super::{Told, gone};
use crate::clipboard::{self, Clipboard, Offer};
use crate::{Event, PlatformError};

/// The version of `wl_data_device_manager` the app binds: the lowest that
/// has everything used here is 1; 3 is what windowd's smithay offers.
pub(super) const MANAGER_VERSION: u32 = 3;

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
}

/// What an offer has told so far, kept in the object: its kinds, and for a
/// drag what its program lets a drop do.
#[derive(Debug, Default)]
pub(super) struct Kinds {
    kinds: Mutex<Vec<String>>,
    actions: Mutex<Option<DndAction>>,
}

impl Kinds {
    pub(super) fn push(&self, kind: String) {
        self.kinds.lock().unwrap_or_else(PoisonError::into_inner).push(kind);
    }

    pub(super) fn all(&self) -> Vec<String> {
        self.kinds.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// What a drop may do, which a program of before version 3 of the
    /// protocol does not say.
    pub(super) fn actions(&self) -> Option<DndAction> {
        *self.actions.lock().unwrap_or_else(PoisonError::into_inner)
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

    /// What a drag is started with: a new source's manager, and the device
    /// and the queue that its events come by.
    pub(super) fn starts(
        &self,
    ) -> Option<(
        wl_data_device_manager::WlDataDeviceManager,
        wl_data_device::WlDataDevice,
        QueueHandle<Told>,
    )> {
        let held = locked(&self.shared);
        Some((held.manager.clone()?, held.device.clone()?, held.queue.clone()?))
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
            locked(&self.data.shared).serial = Some(serial);
            if matches!(input, Input::Button(_)) {
                self.drags.pressed(serial);
            }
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

    fn is_own(&self) -> bool {
        // The window server cancels it once something else is there.
        !locked(&self.held).sources.is_empty()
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
        connection: &Connection,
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
            other => told.drag_told(other, connection),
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
        match event {
            wl_data_offer::Event::Offer { mime_type } => kinds.push(mime_type),
            wl_data_offer::Event::SourceActions { source_actions } => {
                let actions = source_actions.into_result().ok();
                *kinds.actions.lock().unwrap_or_else(PoisonError::into_inner) = actions;
            }
            _ => {}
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

/// The kinds a `wl_data_offer` told.
pub(super) fn kinds_of(offer: &wl_data_offer::WlDataOffer) -> Vec<String> {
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
    fn the_serial_of_the_last_press_is_kept_for_the_next_copy_and_popup() {
        let mut told = Told::default();
        assert_eq!(locked(&told.data.shared).serial, None);
        told.note_input(41, Input::Key(30), true);
        told.note_input(42, Input::Key(30), false);
        assert_eq!(locked(&told.data.shared).serial, Some(41));
        assert_eq!(told.pressed, Some(41));
    }
}
