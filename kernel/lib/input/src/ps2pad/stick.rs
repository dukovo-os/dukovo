// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A TrackPoint behind a touchpad, as a pointing stick of its own
//! (ADR 1138).
//!
//! A Synaptics pad passes its TrackPoint's own three-byte packets through
//! ([`Stick::guest`]); an Elantech pad decodes its TrackPoint's motion
//! into a packet of the pad's ([`Stick::moved`]); a 2015 ThinkPad wires
//! the TrackPoint's buttons to the pad ([`Stick::wired`]). Each way, the
//! hub hears one device: a pointer on BUS_I8042 with
//! INPUT_PROP_POINTING_STICK.

use radix_abi::input::{
    BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, BUS_I8042, INPUT_PROP_POINTER, INPUT_PROP_POINTING_STICK,
    REL_X, REL_Y,
};

use super::fingers::Saids;
use crate::device::About;
use crate::event::Said;
use crate::ps2::{Decoder, Feed, Packet, Protocol, SAID_MAX};

/// What the hub is told of a TrackPoint at `place`.
pub fn about(place: &str) -> About {
    let mut about = About::new(BUS_I8042, "TrackPoint", place);
    for button in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE] {
        about.keys.set(button, true);
    }
    about.moves.set(REL_X, true);
    about.moves.set(REL_Y, true);
    about.props.set(INPUT_PROP_POINTER, true);
    about.props.set(INPUT_PROP_POINTING_STICK, true);
    about
}

/// A TrackPoint's buttons and the packets of its own.
#[derive(Clone, Debug)]
pub struct Stick {
    /// Its own packets, which are a plain PS/2 mouse's.
    decoder: Decoder,
    /// The buttons its packets hold down, and those wired to the pad, as
    /// [`Packet::buttons`].
    own: u8,
    wired: u8,
    /// The buttons the hub last heard down.
    sent: u8,
}

impl Stick {
    /// A TrackPoint with nothing down.
    pub const fn new() -> Stick {
        Stick { decoder: Decoder::new(Protocol::Plain), own: 0, wired: 0, sent: 0 }
    }

    /// A packet of its own that came through the pad at `now_ns`.
    ///
    /// # Errors
    ///
    /// The TrackPoint reset itself, or sends what cannot be followed: the
    /// pad and it are to be probed again.
    pub fn guest(&mut self, bytes: [u8; 3], now_ns: u64, out: &mut Saids) -> Result<(), Feed> {
        for byte in bytes {
            match self.decoder.feed(byte, now_ns) {
                Feed::More | Feed::Dropped => {}
                Feed::Packet(packet) => self.moved(packet.buttons, packet.dx, packet.dy, out),
                lost @ (Feed::Reset | Feed::Garbled) => return Err(lost),
            }
        }
        Ok(())
    }

    /// It moved `dx` right and `dy` down, with `buttons` of its own down.
    pub fn moved(&mut self, buttons: u8, dx: i32, dy: i32, out: &mut Saids) {
        self.own = buttons;
        self.say(dx, dy, out);
    }

    /// The pad's packet says `buttons` of the TrackPoint's are down.
    pub fn wired(&mut self, buttons: u8, out: &mut Saids) {
        self.wired = buttons;
        self.say(0, 0, out);
    }

    /// Lets go of every button.
    pub fn release(&mut self, out: &mut Saids) {
        (self.own, self.wired) = (0, 0);
        self.say(0, 0, out);
        self.decoder = Decoder::new(Protocol::Plain);
    }

    fn say(&mut self, dx: i32, dy: i32, out: &mut Saids) {
        let packet = Packet { buttons: self.own | self.wired, dx, dy, wheel: 0 };
        let mut said = [Said::key(0, false); SAID_MAX];
        let count = packet.said(self.sent, &mut said);
        self.sent = packet.buttons;
        for &said in &said[..count] {
            out.push(said);
        }
    }
}

impl Default for Stick {
    fn default() -> Stick {
        Stick::new()
    }
}
