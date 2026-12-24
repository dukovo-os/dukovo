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
use smithay::input::keyboard::ModifiersState;

pub mod looking;
pub mod swiping;
pub mod switching;

/// What holds a switch between the windows, their list or a look through
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldBy {
    /// The modifiers of the key that began it: Alt or Super, as built.
    Keys {
        /// Whether Ctrl is one of them.
        ctrl: bool,
        /// Whether Alt is.
        alt: bool,
        /// Whether Super is.
        logo: bool,
    },
    /// The fingers of a swipe.
    Fingers,
}

impl HeldBy {
    /// What holds that which a key pressed with `held` held began. None for a
    /// key with neither Ctrl, Alt nor Super: there is nothing to let go of
    /// then.
    pub fn keys(held: &ModifiersState) -> Option<HeldBy> {
        let &ModifiersState { ctrl, alt, logo, .. } = held;
        (ctrl || alt || logo).then_some(HeldBy::Keys { ctrl, alt, logo })
    }

    /// Whether it holds still while the modifiers `held` are held.
    pub fn holds(self, held: &ModifiersState) -> bool {
        match self {
            HeldBy::Keys { ctrl, alt, logo } => {
                (held.ctrl || !ctrl) && (held.alt || !alt) && (held.logo || !logo)
            }
            HeldBy::Fingers => true,
        }
    }
}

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
