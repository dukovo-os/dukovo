// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system's Terminal in a place of an app's window
//! (`dukovo_terminal_pane_v1`, dukovo-terminal-pane(7), ADR 1476).
//!
//! An app names a pane by a number of its own. It opens one on the UI thread
//! ([`Platform::open_pane`](crate::Platform::open_pane)), and says where the
//! pane is with the frame that has room for it ([`Commit::panes`]): the window
//! server moves both at once. What it tells of a pane comes as
//! [`Event::Pane`](crate::Event::Pane), and is all that an app ever learns of
//! one. Where a pane does not show, `log desktop windowd` says why.
//!
//! [`Commit::panes`]: crate::present::Commit::panes

use std::fmt;

pub use window_protocols::terminal_pane::{
    Answer, FOLDER_MOST, LEAST, LINE_MOST, PANES_MOST, State,
};

/// What the window server told of a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// There is this of a Terminal from now on.
    State(State),
    /// What became of the line of this number.
    Answer(u32, Answer),
    /// A command ended in it: what the app shows may be old.
    CommandEnded,
    /// The person closed it. What runs in it goes on, and it shows again only
    /// once the app opens it again.
    ClosedByPerson,
}

/// Where a pane is from a frame on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The pane.
    pub pane: u32,
    /// Its left and top edge, width and height in points, from the corner of
    /// what the app draws. One with no width and height is put away.
    pub place: [i32; 4],
}

impl Placed {
    /// The place of a pane that is put away.
    pub const AWAY: [i32; 4] = [0; 4];
}

/// What lets go of a pane, for the app that drops it.
pub trait Link: fmt::Debug {
    /// The app has no use for the pane any more. What runs in its Terminal
    /// goes on, in a window of its own.
    fn let_go(&self);
}
