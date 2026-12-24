// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The times of an app as its window server sees them, for any app and any
//! toolkit.
//!
//! A [`Relay`] stands between apps and their window server. It sends every
//! byte and descriptor on as it came, adds nothing, and notes what passed:
//! each key, motion, button and wheel step that went to an app, each size a
//! window was given, and each commit that came back. The pure functions
//! [`answers`], [`sizes`] and [`first_frame`] pair the two. It needs nothing
//! of the app, so the same numbers are read of DukUI's apps and of other
//! toolkits', on Dukovo and on Linux.
//!
//! An app is given the relay's socket as its `WAYLAND_DISPLAY`; the program
//! `wire-times` does that for one app and prints its times.
//!
//! When the numbers look wrong, look at what [`Relay::take`] gives: an app
//! with a [`What::Came`] and no commits draws through an object the relay
//! does not follow, and a line on the standard error says that the relay
//! stopped reading an app whose stream it could not follow.
#![forbid(unsafe_code)]

mod pairing;
mod relay;
mod spread;
mod watch;
mod wire;

pub use pairing::{Answers, Input, LATE, SILENCE, answers, first_frame, sizes};
pub use relay::{Relay, server_socket};
pub use spread::Spread;
pub use watch::{Watch, beats, last_frame};

/// One thing that passed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Passed {
    /// When, on CLOCK_MONOTONIC: for what goes to the app the moment before
    /// it is sent on, for what comes from the app the moment it was read.
    pub at_ns: u64,
    /// The app's connection, counted from 1.
    pub app: u32,
    /// What it was.
    pub what: What,
}

/// What passed. A surface is named by a number of the relay's own, counted
/// from 1 over all apps and never used again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    /// The app connected.
    Came,
    /// The app or the window server closed the connection.
    Went,
    /// A key went down, or came up.
    Key {
        /// The key, as evdev numbers it.
        code: u32,
        /// Whether it went down, or repeated.
        pressed: bool,
    },
    /// The pointer came onto a surface or moved on it.
    Motion {
        /// The surface.
        surface: u32,
        /// Where on it, from its left edge, in its coordinates.
        x: f64,
        /// Where on it, from its top edge.
        y: f64,
    },
    /// A button of the pointer went down, or came up.
    Button {
        /// The button, as evdev numbers it.
        code: u32,
        /// Whether it went down.
        pressed: bool,
    },
    /// The end of a `wl_pointer.frame` that scrolled. A seat older than
    /// version 5 sends no frame, so for one it is each step of an axis.
    Wheel,
    /// The window server gave a window a size: `xdg_surface.configure`.
    Configure {
        /// The window's surface.
        surface: u32,
        /// The width, or 0 where the app chooses it.
        width: i32,
        /// The height, or 0 where the app chooses it.
        height: i32,
        /// The serial the app acknowledges it with.
        serial: u32,
    },
    /// The app committed a surface.
    Commit {
        /// The surface.
        surface: u32,
        /// Whether a buffer was attached or damaged since the last commit,
        /// which one of a pointer's picture never says.
        pixels: bool,
        /// The serial of the configure acknowledged since the last commit.
        acked: Option<u32>,
    },
}
