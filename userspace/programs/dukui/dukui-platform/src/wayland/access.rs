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
//!
//! The same `wanted` asks for the window's spots while a magnifier follows
//! the focus or the text cursor (ADR 1170): the app says where they are
//! whenever they move, and they go to windowd only while it asks, the
//! last said once more when it begins to. A popup has no accessible
//! object of its own, as the protocol describes a toplevel with its
//! popups: the spots the app says of a popup go to its toplevel's object,
//! moved by where the popup is against the toplevel.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;

use wayland_client::Proxy;
use wayland_client::backend::{Backend, ObjectId};
use window_protocols::accessibility::Spot;
use window_protocols::client::{Accessible, NotSent};

use super::Told;
use crate::access::{Listener, PIECE_MOST, WHOLE_MOST, pieces};
use crate::{Event, PlatformError, Rect, Spots, WindowId};

/// A spot as `spot` takes it: left, top, width and height, in the
/// toplevel's points.
type Place = (i32, i32, i32, i32);

/// The focus's place and the text cursor's, where there is each.
type Placed = [Option<Place>; 2];

/// A window's accessible object, and what its reader was sent.
#[derive(Debug)]
pub(super) struct Access {
    object: Accessible,
    listener: Listener,
    /// Where the app last said the focus and the text cursor are, in the
    /// toplevel or in one of its popups, in the toplevel's points.
    spots: Placed,
    /// Whether windowd asked for the spots when last heard, and so has
    /// been sent them since.
    spots_wanted: bool,
}

impl Access {
    /// What describes a window through `object`: nothing yet.
    fn new(object: Accessible) -> Access {
        Access { object, listener: Listener::default(), spots: [None, None], spots_wanted: false }
    }

    /// Sends each spot that differs from `before`: all of them when
    /// `before` is nowhere, since windowd forgets none when it stops
    /// asking but may have moved its view since.
    fn send_spots(&self, before: &Placed) -> Result<(), NotSent> {
        let all = *before == [None, None];
        for (spot, now, then) in
            [(Spot::Focus, self.spots[0], before[0]), (Spot::Caret, self.spots[1], before[1])]
        {
            if all || now != then {
                // A place of no size is nowhere.
                self.object.spot(spot, now.unwrap_or_default())?;
            }
        }
        Ok(())
    }

    /// Stops describing the window.
    pub(super) fn stop(self) {
        // A connection that is gone ends the object with it, so a request
        // that finds it gone says nothing more.
        let _ = self.object.stop();
    }
}

pub(super) fn not_sent(why: NotSent) -> PlatformError {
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

/// The place of a spot `place` of a window whose corner is `corner` in
/// its toplevel, in the toplevel's points. No place of a window's points
/// reaches past what an `int` holds.
fn area(place: Option<Rect>, corner: (i32, i32)) -> Option<Place> {
    let Rect { x, y, width, height } = place?;
    let int = |points: u32| i32::try_from(points).unwrap_or(i32::MAX);
    Some((
        int(x).saturating_add(corner.0),
        int(y).saturating_add(corner.1),
        int(width),
        int(height),
    ))
}

/// `bytes`'s length as a request names it: no piece is longer than
/// [`PIECE_MOST`], which fits.
fn length(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).unwrap_or(u32::MAX)
}

impl Told {
    /// Makes the accessible object of the toplevel `toplevel`, where
    /// windowd offers the protocol.
    pub(super) fn describe(&self, backend: &Backend, toplevel: &ObjectId) -> Option<Access> {
        let (registry, global) = self.registry.as_ref().zip(self.accessibility)?;
        // A connection that is gone is found when it is read: an object
        // that could not be asked for is not a failure of its own.
        Accessible::of(backend, &registry.id(), global, toplevel).ok().map(Access::new)
    }

    /// As [`Told::describe`], of the panel of `surface`.
    pub(super) fn describe_panel(&self, backend: &Backend, surface: &ObjectId) -> Option<Access> {
        let (registry, global) = self.registry.as_ref().zip(self.accessibility)?;
        Accessible::of_shell_surface(backend, &registry.id(), global, surface).ok().map(Access::new)
    }

    /// Tells the app whether a reader listens to each window, where that
    /// changed, and what the reader asked of its nodes.
    pub(super) fn hear_readers(&mut self) {
        let mut acted = false;
        for (window, shown) in &mut self.windows {
            let Some(access) = &mut shown.access else { continue };
            let window = *window;
            let wanted = access.object.wants_tree();
            if access.listener.listen(wanted, access.object.reader_began()) {
                self.events.push_back(Event::TreeWanted { window, wanted });
            }
            let spots_wanted = access.object.wants_spot();
            if spots_wanted && !access.spots_wanted {
                // A gone connection is found when it is read.
                let _ = access.send_spots(&[None, None]);
            }
            access.spots_wanted = spots_wanted;
            for asked in access.object.asked() {
                // An ask of a node the tree does not hold, or with an
                // argument the action does not take, is the reader's
                // mistake, and is dropped as a person's wrong typing is.
                let request = access.listener.request(asked.node, asked.action, &asked.argument);
                if let Some(request) = request {
                    self.events.push_back(Event::Act { window, request });
                    acted = true;
                }
            }
        }
        if acted {
            self.person_acted();
        }
    }

    /// Keeps where the focus and the text cursor of the window `id` are,
    /// and sends what changed of them while windowd asks for them: a
    /// popup's to its toplevel.
    pub(super) fn set_spots(&mut self, id: WindowId, spots: &Spots) -> Result<(), PlatformError> {
        let (toplevel, corner) = self.toplevel_of(id).ok_or(PlatformError::NoWindow(id))?;
        let window = self.windows.get_mut(&toplevel).ok_or(PlatformError::NoWindow(id))?;
        let Some(access) = &mut window.access else { return Ok(()) };
        let placed = [area(spots.focus, corner), area(spots.caret, corner)];
        let before = std::mem::replace(&mut access.spots, placed);
        if !access.spots_wanted {
            return Ok(());
        }
        access.send_spots(&before).map_err(not_sent)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_popup_s_spot_is_moved_by_its_corner_in_the_toplevel_and_may_lie_above_it() {
        let field = Rect { x: 4, y: 2, width: 80, height: 20 };
        assert_eq!(area(Some(field), (10, -40)), Some((14, -38, 80, 20)));
        assert_eq!(area(None, (10, -40)), None);
        let far = Rect { x: u32::MAX, y: 0, width: 1, height: 1 };
        assert_eq!(area(Some(far), (5, 0)), Some((i32::MAX, 0, 1, 1)));
    }
}
