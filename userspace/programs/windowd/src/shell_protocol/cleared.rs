// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desk that is cleared, and back: Super+D, and desktopd's `clear`.

use smithay::desktop::Window;

use crate::shell::Shell;
use crate::windows::Windows;

/// What clearing the desk minimized, for the next to bring back.
#[derive(Debug)]
pub struct Cleared {
    /// The windows that showed, from the back to the front.
    showed: Vec<Window>,
    /// The one that had the keyboard.
    active: Option<Window>,
    /// Every window there was.
    all: Vec<Window>,
    /// How often a window had been brought forward ([`Windows::uses`]).
    uses: u64,
}

impl Cleared {
    /// Whether nothing was opened or brought forward since, so that what
    /// was minimized comes back.
    fn holds(&self, windows: &Windows) -> bool {
        windows.uses() == self.uses
            && windows.space.elements().next().is_none()
            && windows.opened().iter().all(|framed| self.all.contains(&framed.window))
    }
}

impl Shell {
    /// Minimizes the windows that show, on every screen, or, if the last
    /// that this did was that and no window was opened or brought forward
    /// since, brings back exactly those: over one another as they were,
    /// and with the keyboard where it was.
    pub fn clear_desk(&mut self) {
        let last = self.desktopd.cleared.take().filter(|last| last.holds(&self.windows));
        if let Some(last) = last {
            self.windows.put_back(&last.showed);
            let had = last.active.filter(|window| self.windows.framed(window).is_some());
            self.focus(had.or_else(|| self.windows.next_for_keys()).as_ref());
            // The window with the keyboard came to the front for it.
            self.windows.put_back(&last.showed);
        } else {
            let active = self.active().cloned();
            let showed = self.windows.clear();
            if showed.is_empty() {
                return;
            }
            self.focus(None);
            let all = self.windows.opened().iter().map(|framed| framed.window.clone()).collect();
            let uses = self.windows.uses();
            self.desktopd.cleared = Some(Cleared { showed, active, all, uses });
        }
        self.changed.windows = true;
    }
}
