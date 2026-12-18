// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window's accessible object (`dukovo_accessibility_v1`, version 2
//! where windowd has it): the window's tree goes to the screen reader in
//! memory files while windowd wants it, and the reader's asks come back.
//!
//! windowd says with `wanted` whether a reader listens, and stops a
//! program that has 64 updates waiting by saying nobody does, until the
//! reader has read them; the app is told each change
//! ([`Event::TreeWanted`]), and its first update after a reader listens
//! again holds the whole tree. An update larger than a file of 256 KiB
//! goes as `update_part` pieces and the `update` of its last piece; to a
//! windowd of version 1, which takes no pieces, an update is cut to one
//! file (`crate::access`). When the reader reads nothing of a window,
//! `WAYLAND_DEBUG=1` shows whether `wanted` came and the updates went.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;

use wayland_client::Proxy;
use window_protocols::client::{Accessible, NotSent};

use super::Told;
use crate::access::{Listener, PIECE_MOST, WHOLE_MOST, pieces};
use crate::{Event, PlatformError, WindowId};

/// A window's accessible object, and what its reader was sent.
#[derive(Debug)]
pub(super) struct Access {
    object: Accessible,
    listener: Listener,
}

impl Access {
    /// Stops describing the window.
    pub(super) fn stop(self) {
        // A connection that is gone ends the object with it, so a request
        // that finds it gone says nothing more.
        let _ = self.object.stop();
    }
}

fn not_sent(why: NotSent) -> PlatformError {
    match why {
        NotSent::Gone => PlatformError::Gone,
        // A piece goes only to a windowd that takes pieces, and an update
        // carries no text.
        NotSent::Older | NotSent::ZeroByte | NotSent::TooLong => {
            PlatformError::Lacks("dukovo_accessibility_v1 version 2")
        }
    }
}

/// A memory file that holds `bytes`, which windowd reads as one piece.
fn filled(bytes: &[u8]) -> Result<File, PlatformError> {
    let file = sysapi::memory::MemoryFile::new().and_then(sysapi::memory::MemoryFile::into_fd)?;
    let mut file = File::from(file);
    file.write_all(bytes)?;
    Ok(file)
}

/// `bytes`'s length as a request names it: no piece is longer than
/// [`PIECE_MOST`], which fits.
fn length(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).unwrap_or(u32::MAX)
}

impl Told {
    /// Makes the accessible object of the toplevel `toplevel`, where
    /// windowd offers the protocol.
    pub(super) fn describe_window(
        &self,
        toplevel: &impl Proxy,
        backend: &wayland_client::backend::Backend,
    ) -> Option<Access> {
        let (registry, global) = self.registry.as_ref().zip(self.accessibility)?;
        // A connection that is gone is found when it is read: an object
        // that could not be asked for is not a failure of its own.
        let object = Accessible::of(backend, &registry.id(), global, &toplevel.id()).ok()?;
        Some(Access { object, listener: Listener::default() })
    }

    /// Tells the app whether a reader listens to each window, where that
    /// changed, and what the reader asked of its nodes.
    pub(super) fn hear_readers(&mut self) {
        for (window, shown) in &mut self.windows {
            let Some(access) = &mut shown.access else { continue };
            let window = *window;
            let wanted = access.object.wants_tree();
            if access.listener.listen(wanted) {
                self.events.push_back(Event::TreeWanted { window, wanted });
            }
            for asked in access.object.asked() {
                // An ask of a node the tree does not hold, or with an
                // argument the action does not take, is the reader's
                // mistake, and is dropped as a person's wrong typing is.
                let request = access.listener.request(asked.node, asked.action, &asked.argument);
                if let Some(request) = request {
                    self.events.push_back(Event::Act { window, request });
                }
            }
        }
    }

    /// Sends what the reader of the window `id` is to be sent of `update`.
    pub(super) fn send_tree(
        &mut self,
        id: WindowId,
        update: accesskit::TreeUpdate,
    ) -> Result<(), PlatformError> {
        let window = self.windows.get_mut(&id).ok_or(PlatformError::NoWindow(id))?;
        let Some(access) = &mut window.access else { return Ok(()) };
        let in_parts = access.object.takes_parts();
        let most = if in_parts { WHOLE_MOST } else { PIECE_MOST };
        let Some(bytes) = access.listener.take(update, most) else { return Ok(()) };
        let (before, last) = pieces(&bytes);
        for piece in before {
            access.object.update_part(filled(piece)?.as_fd(), length(piece)).map_err(not_sent)?;
        }
        access.object.update(filled(last)?.as_fd(), length(last)).map_err(not_sent)
    }
}
