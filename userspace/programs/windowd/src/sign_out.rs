// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sign-out sheet: what windowd shows over the desktop when
//! windows hold the sign-out back (section 4.10 of the design,
//! [`crate::session_protocol`]).
//!
//! It is windowd's own panel, as the list of windows is, and it has the
//! keys and the pointer while it shows ([`crate::manager`]). It says
//! `These windows have unsaved work`, then a row for each window with
//! the name of its program and the window's title and a Show at its
//! right, then **Sign out anyway** and **Cancel**. Cancel has the keys
//! first, and Esc is Cancel. A press beside the sheet does nothing: only
//! its own rows end it.
//!
//! Show and Cancel end the sign-out, and Show brings its window to the
//! front with the keyboard so that the person can save its work. Sign
//! out anyway lets the session end. The sheet goes with any of them,
//! and when sessiond says the session is locked, which shows no
//! person's windows to whoever stands there.

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use window_frame::panel::Mark;

use crate::panel::Row;
use crate::session_protocol::Listed;

/// What the sheet says over its windows.
pub const HEADING: &str = "These windows have unsaved work";

/// What a window's row says at its right.
pub const SHOW: &str = "Show";

/// The row that signs out all the same.
pub const ANYWAY: &str = "Sign out anyway";

/// The row that cancels.
pub const CANCEL: &str = "Cancel";

/// What a window's row says for a window without a title.
const UNTITLED: &str = "Window";

/// What a row of the sheet does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Ends the sign-out and gives this window the keyboard.
    Show(WlSurface),
    /// Lets the session end.
    Anyway,
    /// Ends the sign-out.
    Cancel,
}

/// The sheet's rows, and what each does.
#[derive(Debug)]
pub struct Sheet {
    /// The panel's rows.
    pub rows: Vec<Row>,
    /// What each row does, in the rows' order: none for the heading
    /// and the room between the groups.
    pub choices: Vec<Option<Choice>>,
    /// The row of Cancel, which has the keys first.
    pub cancel: usize,
}

impl Sheet {
    /// The sheet for the windows `listed`.
    pub fn of(listed: &[Listed]) -> Sheet {
        let line = |words: &str, key, off| Row::Line {
            words: words.to_owned(),
            key,
            mark: Mark::None,
            off,
        };
        let mut rows = vec![line(HEADING, "", true), Row::Gap];
        let mut choices = vec![None, None];
        for window in listed {
            let title = if window.title.is_empty() { UNTITLED } else { &window.title };
            rows.push(line(&format!("{}: {title}", window.app), SHOW, false));
            choices.push(Some(Choice::Show(window.surface.clone())));
        }
        rows.push(Row::Gap);
        choices.push(None);
        rows.push(line(ANYWAY, "", false));
        choices.push(Some(Choice::Anyway));
        let cancel = rows.len();
        rows.push(line(CANCEL, "", false));
        choices.push(Some(Choice::Cancel));
        Sheet { rows, choices, cancel }
    }
}
