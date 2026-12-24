// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's hands are in the middle of that drives the desktop's
//! views while desktopd(8) takes its keys: a switch between the windows that
//! is held ([`switching`]), a swipe on a touchpad ([`swiping`]) and a look
//! through the windows ([`looking`]).
//!
//! Each is a small model that knows what goes on and says what is to be done
//! for it. It is told of a key, of the fingers, of the time, and of what
//! became of desktopd's panel, in whatever order these come. It knows neither
//! Wayland nor drawing, so that each order that a hand and a slow program can
//! bring about is a test of its own. The desktop does what the models say
//! (`desktop/driving.rs`).

use smithay::desktop::Window;

pub mod looking;
pub mod swiping;
pub mod switching;

/// What the person's hands are in the middle of.
#[derive(Debug, Default)]
pub struct Drives {
    /// The switch between the windows.
    pub switch: switching::Switch<Window>,
    /// The swipe.
    pub swipe: swiping::Swipes,
    /// The look through the windows.
    pub look: looking::Look,
}

impl Drives {
    /// Whether the hands are in the middle of anything.
    pub fn goes_on(&self) -> bool {
        self.switch.is_held() || self.swipe.goes_on() || self.look != looking::Look::None
    }

    /// When something of it is due that no hand brings about, on the
    /// monotonic clock.
    pub fn due(&self) -> Option<u64> {
        [self.switch.due(), self.look.due()].into_iter().flatten().min()
    }
}
