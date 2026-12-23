// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What windowd does for the copies that desktopd keeps (ADR 1206): it
//! tells how the last copy is, has it written out for desktopd, lets
//! desktopd hold one, and presses Paste for the person in the window they
//! work in.
//!
//! What desktopd is not to have, [`crate::clipboard::last`] holds back. What
//! is held to here is when and for whom: nothing is told or read while the
//! session is locked, desktopd holds a copy only in the place of one whose
//! program ended or for the person, and no press reaches a program that
//! runs as the administrator.

use std::ffi::CString;
use std::os::fd::OwnedFd;

use smithay::reexports::wayland_server::backend::protocol::Argument;
use smithay::reexports::wayland_server::backend::{ClientId, Handle, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::seat::WaylandFocus;
use window_protocols::shell::{CopyState, Pasted, manager, session};

use super::Desktopd;
use super::serials::Use;
use crate::clients::Peer;
use crate::clipboard::Said;
use crate::clipboard::last::Last;
use crate::shell::Shell;

/// What desktopd was told of the copies, and the press that is due.
#[derive(Debug)]
pub struct Copies {
    /// How the last copy is, as desktopd was told, which takes it that there
    /// is none until it is told of one.
    said: Last,
    /// The program that is given a press of Paste as soon as what was asked
    /// is done.
    press: Option<ClientId>,
}

impl Default for Copies {
    fn default() -> Copies {
        Copies { said: Last::Cleared, press: None }
    }
}

impl Copies {
    /// The program that is given a press of Paste, once.
    pub fn take_press(&mut self) -> Option<ClientId> {
        self.press.take()
    }
}

impl Desktopd {
    /// Whether the session is locked, as desktopd was told.
    fn locked(&self) -> bool {
        self.session & session::LOCKED != 0
    }

    /// Tells desktopd that the last copy is `last`, if that is news to it.
    /// The end of a copy that it was never told of leaves it nothing to put
    /// back.
    fn copy_is(&mut self, last: Last) {
        let last = match last {
            Last::Ended(number) if !self.copies.said.is_of(number) => Last::Cleared,
            last => last,
        };
        if last == self.copies.said {
            return;
        }
        let (state, number, app, kinds) = match &last {
            Last::Cleared => (CopyState::Cleared, 0, "", 0),
            Last::Held { number, app, kinds } => (CopyState::Held, *number, &**app, *kinds),
            Last::Hidden => (CopyState::Hidden, 0, "", 0),
            Last::Ended(number) => (CopyState::ProgramEnded, *number, "", 0),
        };
        // An ID of a launcher has no zero byte.
        let app = CString::new(app).unwrap_or_default();
        let args = [
            Argument::Uint(state as u32),
            Argument::Uint(number),
            Argument::Str(Some(Box::new(app))),
            Argument::Uint(kinds),
        ];
        self.tell(manager::COPY, args);
        self.copies.said = last;
    }

    /// Tells desktopd where the person types on the screen of the key that
    /// comes next, if anyone knows.
    pub fn caret_is(&self, caret: Option<Rectangle<i32, Logical>>) {
        let caret = caret.unwrap_or_default();
        let side = |length: i32| Argument::Uint(u32::try_from(length).unwrap_or(0));
        let args = [
            Argument::Int(caret.loc.x),
            Argument::Int(caret.loc.y),
            side(caret.size.w),
            side(caret.size.h),
        ];
        self.tell(manager::CARET, args);
    }
}

impl Last {
    /// Whether it is the copy `number`, held or with its program ended.
    fn is_of(&self, number: u32) -> bool {
        match self {
            Last::Held { number: its, .. } | Last::Ended(its) => *its == number,
            Last::Cleared | Last::Hidden => false,
        }
    }
}

/// What desktopd made and can hold as a copy: one that it neither copied nor
/// dragged with before. Any other is of no use.
fn fresh(handle: &Handle, source: ObjectId) -> Option<WlDataSource> {
    let display = DisplayHandle::from(handle.clone());
    let source = WlDataSource::from_id(&display, source).ok()?;
    if source.data::<Said>().is_some_and(|said| said.used().is_ok()) {
        return Some(source);
    }
    source.cancelled();
    None
}

impl Shell {
    /// Tells desktopd how the last copy is, if that changed and the session
    /// is not locked.
    pub fn tell_copy(&mut self) {
        if !self.desktopd.is_there() || self.desktopd.locked() {
            return;
        }
        if let Some(last) = self.clipboard.last() {
            self.desktopd.copy_is(last);
        }
    }

    /// Has the copy `number` written into `pipe` as `kind`, for the object
    /// `sender` of desktopd's.
    pub(super) fn read_copy(&self, sender: &ObjectId, number: u32, kind: u32, pipe: &OwnedFd) {
        if self.desktopd.is_its(sender) && !self.desktopd.locked() {
            self.clipboard.read_last(number, kind, pipe);
        }
    }

    /// Has desktopd hold `source`, in the place of the copy `instead` whose
    /// program ended, or for the person's `serial` where that is 0.
    pub(super) fn offer_copy(
        &mut self,
        handle: &Handle,
        sender: &ObjectId,
        source: ObjectId,
        (instead, serial): (u32, u32),
    ) {
        let Some(source) = fresh(handle, source) else { return };
        // What is put back while nobody can see it is as little the person's
        // as a paste is.
        let may = self.desktopd.is_its(sender)
            && !self.desktopd.locked()
            && match instead {
                0 => self.person_copies(serial),
                // Told of it and with nothing copied since: what desktopd
                // puts back is no older than what is there.
                ended => {
                    self.desktopd.copies.said == Last::Ended(ended)
                        && self.clipboard.last() == Some(Last::Ended(ended))
                }
            };
        if may { self.clipboard.hold(source) } else { source.cancelled() }
    }

    /// Has desktopd hold `source` for the person's `serial`, and the window
    /// they work in given a press of Paste. The panel that has the keyboard
    /// gives it back for that, and keeps it where there is no press: it has
    /// something to say then.
    pub(super) fn paste_copy(
        &mut self,
        handle: &Handle,
        sender: &ObjectId,
        source: ObjectId,
        serial: u32,
    ) {
        let Some(source) = fresh(handle, source) else { return };
        if !self.desktopd.is_its(sender) || !self.person_copies(serial) {
            source.cancelled();
            return self.pasted(Pasted::Refused);
        }
        self.clipboard.hold(source);
        let window = self.active().and_then(|window| window.wl_surface()?.client());
        let outcome = match window {
            None => Pasted::NoWindow,
            Some(client) if Peer::of(&client).who.kind.elevated() => Pasted::Elevated,
            Some(client) => {
                self.desktopd.copies.press = Some(client.id());
                self.panel_gives_back_keys();
                Pasted::Pressed
            }
        };
        self.pasted(outcome);
    }

    /// Whether the person asked for a copy with `serial`, which is spent on
    /// it. Nobody copies while the session is locked.
    fn person_copies(&mut self, serial: u32) -> bool {
        !self.desktopd.locked() && self.person_asked(serial, Use::Request)
    }

    fn pasted(&self, outcome: Pasted) {
        self.desktopd.tell(manager::PASTED, [Argument::Uint(outcome as u32)]);
    }
}
