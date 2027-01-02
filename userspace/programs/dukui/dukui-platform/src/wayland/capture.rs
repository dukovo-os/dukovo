// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The captures of the screen that the app asks the window server for
//! (`dukovo_capture_v1`, dukovo-capture(7)).
//!
//! What the window server tells of one comes to the UI thread as every event
//! does, while the thread that read a frame gives it back itself: the
//! connection takes requests from any thread. The window server goes by the
//! app's object for the permissions, which is there for as long as the
//! connection is. Where no picker shows, its log says why (`log desktop
//! windowd`).

use std::fs::File;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wayland_client::backend::Backend;
use window_protocols::client::{Capture, CaptureTold, NotSent};

use super::{Told, access};
use crate::capture::{self, Frame, SharedMemory, Wants};
use crate::{Event, PlatformError};

/// One capture, until the app is done with it or it ended.
#[derive(Debug)]
pub(super) struct Link {
    capture: Mutex<Option<Capture>>,
    backend: Backend,
}

impl Link {
    fn capture(&self) -> MutexGuard<'_, Option<Capture>> {
        self.capture.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends what was asked: the UI thread, which sends all else, may sleep.
    /// What the connection has no room for goes with its next requests, and
    /// one that is gone is found when it is read.
    fn send(&self, asked: Result<(), NotSent>) {
        if asked.is_ok() {
            let _ = self.backend.flush();
        }
    }
}

impl capture::Link for Link {
    fn release(&self, number: u32) {
        if let Some(capture) = &*self.capture() {
            self.send(capture.release(number));
        }
    }

    fn stop(&self) {
        if let Some(capture) = self.capture().take() {
            self.send(capture.stop());
        }
    }
}

impl Told {
    /// Asks the window server for `wants` after the last thing the person
    /// did, over the connection of `backend`.
    pub(super) fn capture(
        &mut self,
        id: u32,
        wants: &Wants,
        backend: Backend,
    ) -> Result<Arc<dyn capture::Link>, PlatformError> {
        let captures = self.captures.as_ref();
        let captures = captures.ok_or(PlatformError::Lacks("captures of the screen"))?;
        let serial = self.person_serial();
        let capture = match wants {
            Wants::Pick(asks) => captures.pick(asks, serial),
            Wants::Again { token, pointer, max_rate } => {
                captures.restore(token, *pointer, *max_rate, serial)
            }
        };
        let capture = Mutex::new(Some(capture.map_err(access::not_sent)?));
        let link = Arc::new(Link { capture, backend });
        self.captured.push((id, Arc::clone(&link)));
        Ok(link)
    }

    /// Takes in what each capture heard. One that ended is let go.
    pub(super) fn hear_captures(&mut self) {
        let events = &mut self.events;
        self.captured.retain(|(id, link)| {
            let Some(heard) = link.capture().as_ref().map(Capture::told) else { return false };
            let mut goes_on = true;
            for told in heard {
                goes_on &= !matches!(told, CaptureTold::Ended(_));
                events.push_back(Event::Capture { id: *id, told: told_of(told) });
            }
            if !goes_on {
                capture::Link::stop(&**link);
            }
            goes_on
        });
    }
}

/// What the window server told, as the app is told it.
fn told_of(told: CaptureTold) -> capture::Told {
    match told {
        CaptureTold::Chosen { source, token } => capture::Told::Chosen { source, token },
        // A frame that is past the memory's end is one that cannot be read.
        CaptureTold::Memory { memory, .. } => {
            capture::Told::Memory(SharedMemory(Arc::new(File::from(memory))))
        }
        CaptureTold::Changed(area) => capture::Told::Changed(area),
        CaptureTold::Pointer(at) => capture::Told::Pointer(at),
        CaptureTold::Frame(frame) => capture::Told::Frame(Frame {
            number: frame.number,
            offset: frame.offset,
            size: frame.size,
            stride: frame.stride,
            time_ns: frame.time_ns,
        }),
        CaptureTold::Ended(reason) => capture::Told::Ended(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::{Asks, How, Kind, Pointer};

    #[test]
    fn with_no_window_server_that_captures_a_request_is_refused_and_not_awaited() {
        let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let sources = vec![Kind::Window];
        let asks = Asks { sources, how: How::Stream, pointer: Pointer::Drawn, max_rate: 0 };
        let mut told = Told::default();
        let asked = told.capture(1, &Wants::Pick(asks), backend);
        assert!(matches!(asked, Err(PlatformError::Lacks(_))), "{asked:?}");
        told.hear_captures();
        assert!(told.events.is_empty() && told.captured.is_empty());
    }
}
