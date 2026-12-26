// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sounds and haptics (sections 16.3 and 22.7 of the design): what `run`
//! asks of the speakers and of a touchpad or a pen that can give a feel.
//!
//! `cx.play_sound` and `cx.haptic` only record a [`Feedback`] in the
//! `cx`'s core. The runtime hands the record to the window host after the
//! frame that shows the change, and tests read it. Sounds play from Phase
//! 32 and haptics from Phase 31, with the hardware.

use std::borrow::Cow;

/// Names a short sound from the person's sound theme, or one of the app's own.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Sound {
    /// Long work the person waited for has finished.
    Done,
    /// Something failed that the person must see to.
    Error,
    /// Something needs the person's care before it goes on.
    Warning,
    /// Something arrived that the app shows, such as a message in an open
    /// chat.
    Message,
    /// Something was moved to the trash.
    Trash,
    /// A picture or a screenshot was taken.
    Shutter,
    /// The app's own, by the name of a file in its bundle's `sounds/`
    /// folder without its extension.
    Asset(Cow<'static, str>),
}

impl Sound {
    /// The app's own sound `name`, from its bundle's `sounds/` folder.
    #[must_use]
    pub fn asset(name: impl Into<Cow<'static, str>>) -> Sound {
        Sound::Asset(name.into())
    }
}

/// Names a short tap on a touchpad or a pen that can give a feel, where a drag meets something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Haptic {
    /// A dragged item lines up with a guide, or a split or an edge snaps.
    Alignment,
    /// A value passes a notch, or a zoom reaches its actual size.
    LevelChange,
    /// Any other tap.
    Generic,
}

/// Holds what a `run` asked for that the person feels or hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Feedback {
    /// A sound to play.
    Sound(Sound),
    /// A haptic tap to give.
    Haptic(Haptic),
}

#[cfg(test)]
mod tests {
    use super::{Haptic, Sound};

    #[test]
    fn an_apps_own_sound_is_named_by_its_file() {
        assert_eq!(Sound::asset("chime"), Sound::Asset("chime".into()));
        assert_ne!(Sound::asset("chime"), Sound::Done);
        let name = String::from("ding");
        assert_eq!(Sound::asset(name), Sound::asset("ding"));
    }

    #[test]
    fn the_haptics_are_told_apart() {
        assert_ne!(Haptic::Alignment, Haptic::LevelChange);
        assert_ne!(Haptic::LevelChange, Haptic::Generic);
    }
}
