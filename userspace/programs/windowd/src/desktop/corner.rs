// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pointer in the corner of a screen has the desktop do
//! ([`crate::hot_corner`]).
//!
//! It does what a key does, by the same way: Super+W, Super+Tab or Super+D
//! as built (windowd.json(5), `windows.corner`). So it does no more than the
//! key where desktopd is away or hangs, or where a game has the screen to
//! itself. A view opens on the screen whose corner it is.
//!
//! Nothing comes of it where the pointer was brought there by something else
//! that the person does, or belongs to a program ([`Desktop::corner_is_free`]).

use std::ops::Range;

use dukui_tokens::script::reads_from_the_right;
use input::abi::BTN_LEFT;
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::input::keyboard::ModifiersState;
use smithay::utils::{Logical, Point};
use window_protocols::shell::Key;

use super::{Desktop, Kept};
use crate::hot_corner::{HotCorner, corner_at};
use crate::keys::Ask;
use crate::link::Link;
use crate::settings::CornerDoes;

/// The codes of a mouse's buttons among those of all keys, as Linux has
/// them: `BTN_MOUSE` up to `BTN_JOYSTICK`.
const BUTTONS: Range<u16> = BTN_LEFT..BTN_LEFT + 16;

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// From now on the corner of a screen does `does`.
    pub(super) fn corner_is_to(&mut self, does: CornerDoes) {
        self.corner_does = does;
        if does == CornerDoes::Nothing {
            self.corner = HotCorner::Away;
        }
    }

    /// The corner that the pointer at `at` is in the outermost point of, and
    /// the name of its screen.
    fn corner_under(&self, at: Point<f64, Logical>) -> Option<(String, Point<f64, Logical>)> {
        let mirrored = self.languages().first().is_some_and(|first| reads_from_the_right(first));
        let mut screens = self.shell.windows.screens();
        let areas = screens.iter().map(|(_, area)| *area);
        let (screen, corner) = corner_at(areas, mirrored, at)?;
        Some((screens.swap_remove(screen).0, corner))
    }

    /// Whether the corner of the screen named `screen` does anything now. It
    /// does not while a button is down or something is dragged, a picture of
    /// the screen is marked, nobody sees the desktop, a card or something of
    /// the window manager's has the keyboard, a switch between the windows is
    /// held, a window fills that screen, or a program holds the pointer.
    fn corner_is_free(&self, screen: &str) -> bool {
        let shell = &self.shell;
        let presses = self.down.iter().any(|(code, _)| BUTTONS.contains(code));
        let drags = shell.clipboard.drags() || self.picturing.marks();
        let busy = self.manager.takes_pointer() && !self.manager.offers();
        let asked = shell.cards.takes_keys() || shell.drives.switch.takes_keys();
        let full = shell.windows.over_panels(screen) > 0;
        !(presses || drags || busy || asked || full || shell.held.is_some() || self.is_unseen())
    }

    /// The person's hand brought the pointer to where it is at `now_ns`.
    pub(super) fn corner_hears(&mut self, now_ns: u64) {
        if self.corner_does == CornerDoes::Nothing {
            return;
        }
        let at = self.shell.pointer_at();
        let under = self.corner_under(at);
        let free = under.as_ref().is_some_and(|(screen, _)| self.corner_is_free(screen));
        self.corner.moved(at, under.map(|(_, corner)| corner), free, now_ns);
    }

    /// It is `now_ns`: the corner that the pointer has rested in long enough
    /// does what it is to. Returns whether it did.
    pub(super) fn corner_step(&mut self, now_ns: u64) -> bool {
        if !self.corner.rested(now_ns) {
            return false;
        }
        let at = self.shell.pointer_at();
        // The screens may be others than those the pointer came to, and what
        // stands in the way may have come since.
        let Some((screen, _)) = self.corner_under(at) else { return false };
        if !self.corner_is_free(&screen) {
            return false;
        }
        let output = self.screens.outputs().into_iter().find(|output| output.name() == screen);
        let output = output.filter(|_| self.desktop_takes_keys(now_ns).is_some());
        let output = output.and_then(|output| self.shell.desktopd.output_of(&output));
        let key = |key: Key| match self.desktop_keys(output.is_some()) {
            Some(keys) => keys.becomes((key, 0)),
            // No desktopd is there to have it, and windowd has a list.
            None => (key == Key::Spread).then_some(Kept::Ask(Ask::List)),
        };
        let kept = match self.corner_does {
            CornerDoes::Nothing => None,
            CornerDoes::Spread => key(Key::Spread),
            CornerDoes::Overview => key(Key::Overview),
            CornerDoes::Clear => Some(Kept::Ask(Ask::Clear)),
        };
        match kept {
            Some(Kept::Ask(ask)) => self.ask(ask, at, None),
            Some(Kept::Desktop(key, number)) => {
                self.desktop_key((key, number), &ModifiersState::default(), output, now_ns);
            }
            _ => return false,
        }
        true
    }
}
