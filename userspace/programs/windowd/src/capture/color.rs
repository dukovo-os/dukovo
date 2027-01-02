// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one color that a program has the person point at (`pick_color` of
//! `dukovo_capture_v1`, ADR 1274).
//!
//! **Any program may ask**, also one that may not capture: the person sees
//! whom the color is for, points at it, and what is told is three numbers.
//! What keeps it at that is here. A program is told **once for each thing that
//! the person did in it**, by the same count as a capture ([`Acts`]), so one
//! that asks again and again learns nothing of what lies under a pointer that
//! it follows. Nothing is told while the person looks for the color, and
//! nobody but them ends that with one: [`crate::screen_picture::eyedropper`]
//! is what they do it with.
//!
//! [`Acts`]: crate::acts::Acts

use std::ffi::CString;
use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{ClientId, Handle, ObjectData, ObjectId};
use window_protocols::capture::{REASON_MOST, Reason, color, object};

use super::{Captures, Who, Why};
use crate::clipboard::input::Inputs;
use crate::shell::Shell;

/// A color that the person is to point at.
#[derive(Clone, Debug)]
pub struct Wanted {
    /// The protocol's object, which hears of it.
    pub object: ObjectId,
    /// The process that asks.
    pub process: u64,
    /// The surface of the window that the color is for.
    pub window: ObjectId,
    /// What for, in the program's words, or nothing.
    pub reason: String,
    /// Whose acts it counts with.
    asker: String,
}

/// A request for a color, read.
pub(super) struct Asked {
    pub(super) object: ObjectId,
    window: ObjectId,
    reason: String,
    serial: u32,
}

/// Reads the arguments of the request `pick_color`.
///
/// # Errors
///
/// The number of the protocol's error, and what it says.
pub(super) fn read(args: &[Argument<ObjectId, OwnedFd>]) -> Result<Asked, (u32, CString)> {
    let [
        Argument::NewId(object),
        Argument::Object(window),
        Argument::Str(Some(reason)),
        Argument::Uint(serial),
    ] = args
    else {
        return Err((object::BAD_VALUE, c"an argument is none of the protocol's".to_owned()));
    };
    let reason = reason.to_str().ok().filter(|reason| reason.len() <= REASON_MOST);
    let bad = || (object::BAD_TEXT, c"the reason is too long or not UTF-8".to_owned());
    // What moves words about or shows as nothing is not shown.
    let reason = consent::plain(reason.ok_or_else(bad)?).trim().to_owned();
    Ok(Asked { object: object.clone(), window: window.clone(), reason, serial: *serial })
}

impl Captures {
    /// The color that the person is to point at, if a program wants one.
    pub fn color(&self) -> Option<&Wanted> {
        self.color.as_ref()
    }

    /// `who` asks for a color as `asked` says at `now_ns`: the person points
    /// at one, or it hears that they do not.
    pub(super) fn ask_color(&mut self, now_ns: u64, who: &Who, asked: Asked, inputs: &Inputs) {
        let Asked { object, window, reason, serial } = asked;
        // No bundle's ID has a space.
        let asker = who.bundle.clone().unwrap_or_else(|| format!("process {}", who.process));
        let why = if self.away {
            Some(Why::Away)
        } else if self.asks_the_person() {
            Some(Why::Picking)
        } else {
            let pressed = self.acts.count(inputs, (&asker, &who.program), serial, now_ns);
            (!pressed).then_some(Why::NoPress)
        };
        if let Some(why) = why {
            self.tell(&object, color::ENDED, [Argument::Uint(why.reason() as u32)]);
            self.say_refused(who, why, "is given no color");
            return;
        }
        self.color = Some(Wanted { object, process: who.process, window, reason, asker });
    }

    /// The person points at no color for `object` any more, if they did, and
    /// what they did before that counts for nothing else. Returns whether
    /// they did.
    fn color_over(&mut self, object: &ObjectId) -> bool {
        let wanted = self.color.take_if(|wanted| wanted.object == *object);
        if let Some(wanted) = &wanted {
            self.acts.over(&wanted.asker);
        }
        wanted.is_some()
    }

    /// The person pointed at the color of `red`, `green` and `blue` for
    /// `object`: its program is told that, and nothing after it.
    pub fn give_color(&mut self, object: &ObjectId, [red, green, blue]: [u8; 3]) {
        if self.color_over(object) {
            let rgb = u32::from_be_bytes([0, red, green, blue]);
            self.tell(object, color::COLOR, [Argument::Uint(rgb)]);
        }
    }

    /// The program of `object` gets no color, for `reason`.
    pub fn end_color(&mut self, object: &ObjectId, reason: Reason) {
        if self.color_over(object) {
            self.tell(object, color::ENDED, [Argument::Uint(reason as u32)]);
        }
    }
}

/// A color of a program's.
#[derive(Debug)]
pub(super) struct OfColor;

impl ObjectData<Shell> for OfColor {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // `destroy`, its one request, is told of in `destroyed`.
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        id: ObjectId,
    ) {
        shell.captures.unmade(client);
        shell.captures.color_over(&id);
    }
}
