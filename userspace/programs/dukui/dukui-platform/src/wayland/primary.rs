// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The primary selection on windowd: `zwp_primary_selection_device_manager_v1`,
//! the seat's `zwp_primary_selection_device_v1`, the offer that tells what
//! is selected and the source that offers what the app selected (section
//! 16.5 of the design).
//!
//! It is the clipboard's twin, whose protocol it follows object for
//! object, and it gives the app the same [`Clipboard`] handle. What
//! differs is when it is used: the app puts its selection there as the
//! person selects, and reads it when the person middle-clicks. windowd
//! offers the manager always, and while the person has middle-click
//! paste off it cancels every selection and says that nothing is
//! selected. Without the manager there is no handle ([`Data::handle`]).
//!
//! The window server takes a selection only with the serial of a key or
//! button event of the app's own from the last second, a press or a
//! release. A selection made while a key or a button is held, as a drag
//! or a held Shift and arrow make it step by step, waits until one comes
//! up, and is offered then with that release's serial, once: a drag that
//! takes longer than a second ends in a selection windowd takes, and
//! the steps before cost nothing on the wire.
//!
//! A source the app offered stays its own until windowd cancels it,
//! which it does to a source it refuses, and to the one it held when it
//! takes another. So a selection windowd refuses leaves the one before
//! selected. A window server that cancels none does not have the app keep
//! every text it ever selected: the oldest goes at the clipboard's bound.

use std::io::{self, PipeReader};
use std::os::fd::AsFd;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wayland_client::protocol::wl_seat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_manager_v1, zwp_primary_selection_device_v1,
    zwp_primary_selection_offer_v1, zwp_primary_selection_source_v1,
};

use super::Told;
use super::clipboard::{Kinds, SOURCES_MOST, flush};
use crate::PlatformError;
use crate::clipboard::{self, Clipboard, Offer};

/// A key or a pointer button of the app's windows, by its evdev code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Input {
    Key(u32),
    Button(u32),
}

/// What the primary selection's objects heard, and what the handle needs
/// to speak for them.
#[derive(Debug, Default)]
struct Held {
    manager: Option<zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1>,
    device: Option<zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1>,
    queue: Option<QueueHandle<Told>>,
    /// The offer that is the selection, and its kinds.
    selection: Option<zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1>,
    kinds: Vec<String>,
    /// The sources the app offered that windowd has not canceled, the
    /// last offered last, with what each offers: [`SOURCES_MOST`] at the
    /// most, as the clipboard's.
    sources: Vec<(zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1, Arc<Offer>)>,
    /// What the app selected while a key or a button was held, to offer
    /// when one comes up.
    waiting: Option<Offer>,
    /// The keys and buttons held down in the app's windows.
    down: Vec<Input>,
    /// The serial of the last key or button event in the app's windows,
    /// a press or a release.
    serial: Option<u32>,
}

impl Held {
    /// Offers `offer` to windowd as the selection, as the answer to the
    /// event of `serial`.
    fn offer(&mut self, offer: Offer, serial: u32) -> Result<(), PlatformError> {
        let (Some(manager), Some(device), Some(queue)) = (&self.manager, &self.device, &self.queue)
        else {
            return Err(PlatformError::Lacks("zwp_primary_selection_device_manager_v1"));
        };
        let source = manager.create_source(queue, ());
        for kind in offer.kinds() {
            source.offer(kind);
        }
        device.set_selection(Some(&source), serial);
        if self.sources.len() == SOURCES_MOST {
            self.sources.remove(0).0.destroy();
        }
        self.sources.push((source, Arc::new(offer)));
        Ok(())
    }
}

fn locked(held: &Mutex<Held>) -> MutexGuard<'_, Held> {
    // Every change to what is held is a few assignments that leave it
    // whole.
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the Wayland platform keeps of the primary selection.
#[derive(Debug, Default)]
pub(super) struct Data {
    pub(super) manager:
        Option<zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1>,
    shared: Arc<Mutex<Held>>,
}

impl Data {
    /// The handle the app selects and reads with, if the window server
    /// offers a primary selection.
    pub(super) fn handle(&self, connection: &Connection) -> Option<Arc<dyn Clipboard>> {
        self.manager.as_ref()?;
        Some(Arc::new(WaylandPrimary {
            held: Arc::clone(&self.shared),
            connection: connection.clone(),
        }))
    }

    /// Makes the seat's device, once the window server offered both.
    pub(super) fn open(&mut self, seat: Option<&wl_seat::WlSeat>, queue: &QueueHandle<Told>) {
        let (Some(manager), Some(seat)) = (&self.manager, seat) else { return };
        let mut held = locked(&self.shared);
        if held.device.is_some() {
            return;
        }
        held.device = Some(manager.get_device(seat, queue, ()));
        held.manager = Some(manager.clone());
        held.queue = Some(queue.clone());
    }

    /// The serial of the last key or button event in the app's windows, a
    /// press or a release.
    pub(super) fn last_input(&self) -> Option<u32> {
        locked(&self.shared).serial
    }

    /// The app's windows were sent the event of `serial`: `input` went
    /// down if `pressed`, else up. A selection that waited for it to come
    /// up is offered with its serial; the loop sends it.
    pub(super) fn note_input(&self, serial: u32, input: Input, pressed: bool) {
        let mut held = locked(&self.shared);
        held.serial = Some(serial);
        if pressed {
            if !held.down.contains(&input) {
                held.down.push(input);
            }
            return;
        }
        held.down.retain(|down| *down != input);
        if let Some(offer) = held.waiting.take() {
            // A window server without the manager gives no handle, and so
            // nothing waits.
            let _ = held.offer(offer, serial);
        }
    }

    /// The app's windows lost the keyboard: the keys held come up
    /// elsewhere.
    pub(super) fn keyboard_left(&self) {
        locked(&self.shared).down.retain(|down| !matches!(down, Input::Key(_)));
    }

    /// The pointer left the app's windows: the buttons held come up
    /// elsewhere.
    pub(super) fn pointer_left(&self) {
        locked(&self.shared).down.retain(|down| !matches!(down, Input::Button(_)));
    }
}

/// The handle to the primary selection on the window server.
#[derive(Debug)]
struct WaylandPrimary {
    held: Arc<Mutex<Held>>,
    connection: Connection,
}

impl Clipboard for WaylandPrimary {
    fn set(&self, offer: Offer) -> Result<(), PlatformError> {
        let mut held = locked(&self.held);
        let serial = held.serial.ok_or_else(|| {
            PlatformError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no key or button was pressed in the app's windows to select after",
            ))
        })?;
        if !held.down.is_empty() {
            held.waiting = Some(offer);
            return Ok(());
        }
        held.waiting = None;
        held.offer(offer, serial)?;
        drop(held);
        flush(&self.connection)
    }

    fn clear(&self) {
        let mut held = locked(&self.held);
        held.waiting = None;
        let sources = std::mem::take(&mut held.sources);
        drop(held);
        if sources.is_empty() {
            return;
        }
        // A source that is no longer the selection leaves the one that is.
        for (source, _) in sources {
            source.destroy();
        }
        // A connection that is gone is found by the loop's next read.
        let _ = flush(&self.connection);
    }

    fn is_own(&self) -> bool {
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
                    format!("the primary selection holds no {mime}"),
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

impl Dispatch<zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1, ()>
    for Told
{
    fn event(
        _told: &mut Told,
        _manager: &zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1,
        _event: zwp_primary_selection_device_manager_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        // The manager has no events.
    }
}

impl Dispatch<zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, ()> for Told {
    fn event(
        told: &mut Told,
        _device: &zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1,
        event: zwp_primary_selection_device_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        // The app is told nothing: it reads the selection when the person
        // middle-clicks.
        if let zwp_primary_selection_device_v1::Event::Selection { id } = event {
            let kinds = id.as_ref().map_or_default(kinds_of);
            let mut held = locked(&told.primary.shared);
            if let Some(before) = std::mem::replace(&mut held.selection, id) {
                before.destroy();
            }
            held.kinds = kinds;
        }
    }

    event_created_child!(Told, zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, [
        zwp_primary_selection_device_v1::EVT_DATA_OFFER_OPCODE =>
            (zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, Kinds::default()),
    ]);
}

impl Dispatch<zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, Kinds> for Told {
    fn event(
        _told: &mut Told,
        _offer: &zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1,
        event: zwp_primary_selection_offer_v1::Event,
        kinds: &Kinds,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let zwp_primary_selection_offer_v1::Event::Offer { mime_type } = event {
            kinds.push(mime_type);
        }
    }
}

impl Dispatch<zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1, ()> for Told {
    fn event(
        told: &mut Told,
        source: &zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1,
        event: zwp_primary_selection_source_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let mut held = locked(&told.primary.shared);
        let ours = held.sources.iter().position(|(kept, _)| kept.id() == source.id());
        match event {
            zwp_primary_selection_source_v1::Event::Send { mime_type, fd } => {
                // A kind that is not held, or a source that is no longer
                // the app's, is answered by closing the pipe, which is an
                // empty read.
                let offer = ours.map(|at| &held.sources[at].1);
                let bytes = offer.and_then(|offer| offer.bytes(&mime_type));
                if let Some(bytes) = bytes {
                    // A pipe that cannot be served is closed with `fd`.
                    let _ = clipboard::serve(fd.into(), bytes);
                }
            }
            zwp_primary_selection_source_v1::Event::Cancelled => {
                if let Some(at) = ours {
                    held.sources.remove(at);
                }
                source.destroy();
            }
            _ => {}
        }
    }
}

/// The kinds a primary selection offer told.
fn kinds_of(offer: &zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1) -> Vec<String> {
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
    fn a_window_server_with_no_primary_selection_manager_gives_the_app_no_handle() {
        assert!(Data::default().handle(&connection()).is_none());
    }

    #[test]
    fn the_serial_of_the_last_press_or_release_is_kept_for_the_next_selection() {
        let data = Data::default();
        assert_eq!(locked(&data.shared).serial, None);
        data.note_input(41, Input::Button(0x110), true);
        assert_eq!(locked(&data.shared).serial, Some(41));
        data.note_input(42, Input::Button(0x110), false);
        assert_eq!(locked(&data.shared).serial, Some(42));
    }

    #[test]
    fn no_more_sources_are_kept_than_a_window_server_has_word_of_and_the_oldest_goes() {
        // The other end is a window server that answers nothing.
        let (ours, _server) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(ours).unwrap();
        let queue = connection.new_event_queue::<Told>();
        let handle = queue.handle();
        let registry = connection.display().get_registry(&handle, ());
        let seat = registry.bind(1, 1, &handle, ());
        let mut data = Data { manager: Some(registry.bind(2, 1, &handle, ())), ..Data::default() };
        data.open(Some(&seat), &handle);
        let primary = data.handle(&connection).unwrap();
        for serial in 0..40 {
            data.note_input(serial, Input::Button(0x110), true);
            data.note_input(serial, Input::Button(0x110), false);
            primary.set(Offer::default()).unwrap();
        }
        let sources = |data: &Data| -> Vec<_> {
            locked(&data.shared).sources.iter().map(|(source, _)| source.clone()).collect()
        };
        let kept = sources(&data);
        assert_eq!(kept.len(), SOURCES_MOST);
        primary.set(Offer::default()).unwrap();
        assert_eq!(sources(&data)[..SOURCES_MOST - 1], kept[1..]);
        assert!(!kept[0].is_alive() && kept[1].is_alive());
    }

    #[test]
    fn what_is_held_down_is_forgotten_where_it_cannot_come_up() {
        let data = Data::default();
        data.note_input(1, Input::Key(42), true);
        data.note_input(2, Input::Button(0x110), true);
        data.keyboard_left();
        assert_eq!(locked(&data.shared).down, [Input::Button(0x110)]);
        data.note_input(3, Input::Key(42), true);
        data.pointer_left();
        assert_eq!(locked(&data.shared).down, [Input::Key(42)]);
        data.note_input(4, Input::Key(42), false);
        assert_eq!(locked(&data.shared).down, []);
    }

    #[test]
    fn a_selection_made_while_a_key_is_held_waits_for_it_to_come_up() {
        let data = Data::default();
        let primary = WaylandPrimary { held: Arc::clone(&data.shared), connection: connection() };
        data.note_input(7, Input::Key(42), true);
        primary.set(Offer::default()).unwrap();
        primary.set(Offer { sensitive: true, ..Offer::default() }).unwrap();
        assert_eq!(
            locked(&data.shared).waiting,
            Some(Offer { sensitive: true, ..Offer::default() })
        );
        primary.clear();
        assert_eq!(locked(&data.shared).waiting, None);
    }
}
