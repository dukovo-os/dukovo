// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether the panel of the notification area's hidden icons is open, which
//! the arrow that opens it shows and closes it by.

use std::time::Instant;

use dukui::prelude::DateTime;

use super::{Desk, ONE_PRESS, Open};

/// The panel of the hidden icons, as the desk knows of it.
#[derive(Debug, Default)]
pub(super) struct Tray {
    /// How often it was opened.
    opened: u64,
    open: Option<Open>,
    closed: Option<Instant>,
}

impl Desk {
    /// The panel of the hidden icons, while it is open.
    #[must_use]
    pub fn tray(&self) -> Option<Open> {
        self.tray.open
    }

    /// The number of the next opening of it.
    #[must_use]
    pub fn next_tray(&self) -> u64 {
        self.tray.opened + 1
    }

    /// Whether the window server closed it just before `now`, as the arrow
    /// went down: that press is not one that opens it again.
    #[must_use]
    pub fn tray_just_closed(&self, now: DateTime) -> bool {
        let closed = self.tray.closed;
        closed.is_some_and(|at| self.clock.at(now).saturating_duration_since(at) < ONE_PRESS)
    }

    /// The panel opened, or the opening with this number closed: another can
    /// be open by then.
    pub(super) fn tray_is(&mut self, is: Result<Open, u64>) {
        match is {
            Ok(open) => (self.tray.opened, self.tray.open) = (open.number, Some(open)),
            Err(number) if number == self.tray.opened => {
                (self.tray.open, self.tray.closed) = (None, Some(self.now));
            }
            Err(_) => {}
        }
    }
}
