// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop holds of its session, its panels and the windows, as
//! the window server last said it. It is plain data, so a program that
//! speaks to no window server has it too.

use super::{ScreenId, state};

/// How the session is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Session {
    /// The screen is locked.
    pub locked: bool,
    /// The session has the machine's screens.
    pub front: bool,
    /// The person signed in, and the window server did not start again
    /// in a session that went on.
    pub new: bool,
}

/// Where a surface lies, as its next commit has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lies {
    /// Its size, 0 for from one edge to the other.
    pub size: (u32, u32),
    /// The edges it lies at, the bits of [`edge`](super::edge).
    pub edges: u32,
    /// How far it keeps off them: top, right, bottom, left.
    pub margin: [i32; 4],
    /// How much of the screen it keeps free of windows.
    pub reserve: u32,
}

/// A window as the window server last said it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    /// Its number, which no other window has while the list lasts.
    pub id: u64,
    /// The app it belongs to: a launcher's ID, or none for a program with
    /// no launcher.
    pub launcher: Option<String>,
    /// For a program with no launcher, the application ID it gave itself,
    /// which proves nothing.
    pub program: String,
    /// It is a program's that runs as the administrator.
    pub elevated: bool,
    /// Its title.
    pub title: String,
    /// How it is, the bits of [`state`].
    pub state: u32,
    /// Its screen, once it was said.
    pub screen: Option<ScreenId>,
    /// The number of its desktop, from 0.
    pub desktop: u32,
    /// Its place on the screen: x, y, width, height.
    pub place: (i32, i32, u32, u32),
    /// A number that is larger the later it had the keyboard.
    pub used: u32,
}

impl Window {
    /// Whether it has all of `bits` of [`state`].
    #[must_use]
    pub fn is(&self, bits: u32) -> bool {
        self.state & bits == bits
    }

    /// Whether it is the one the person works in: it has the keyboard.
    #[must_use]
    pub fn active(&self) -> bool {
        self.is(state::ACTIVE)
    }
}

/// The desktops of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desktops {
    /// The screen.
    pub screen: ScreenId,
    /// How many it has.
    pub count: u32,
    /// The number of the one that shows, from 0.
    pub shown: u32,
}

/// The windows and the desktops, as of the last `done`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    /// The windows, in the order they opened.
    pub windows: Vec<Window>,
    /// Each screen's desktops.
    pub desktops: Vec<Desktops>,
}
