// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The choice of the one backlight that drives the panel.
//!
//! Native whenever Intel's panel PWM is found: on Intel firmware `_BCM`
//! often only posts to the graphics OpRegion's mailbox, which a graphics
//! driver services and Dukovo has none of. Otherwise ACPI video, if
//! `_BCL` lists two levels or more and `_BQC` moved after the first
//! `_BCM`; otherwise none. The other is not registered, so that nothing
//! fights over the panel. The boot setting `backlight=video` or
//! `backlight=native` overrides it.

use core::fmt;

/// What the firmware's ACPI video offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Video {
    /// No video bus, no output device with `_BCL`, or no `_BCM`.
    Absent,
    /// `_BCL` lists fewer than two levels.
    FewLevels,
    /// `_BQC` is missing or did not follow the first `_BCM`.
    Stuck,
    /// `_BCL` lists two levels or more and `_BQC` follows `_BCM`.
    Works,
}

/// A backlight the boot setting `backlight=` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    /// `backlight=video`: ACPI video.
    Video,
    /// `backlight=native`: the graphics device's own.
    Native,
}

/// The backlight that drives the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Intel's panel PWM.
    Native,
    /// ACPI video.
    Video,
    /// None: the panel's brightness is the firmware's.
    Nothing,
}

/// Why [`choose`] picked what it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Because {
    /// Intel's panel PWM was found.
    PwmFound,
    /// No native backlight, and ACPI video works.
    VideoWorks,
    /// The boot setting named the backlight.
    Named(Named),
    /// The boot setting named a backlight the machine does not have.
    NamedAbsent(Named),
    /// No native backlight, and ACPI video has no video bus or levels.
    NothingFound,
    /// No native backlight, and `_BCL` lists fewer than two levels.
    FewLevels,
    /// No native backlight, and `_BQC` does not follow `_BCM`.
    Stuck,
}

/// What [`choose`] decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    /// The backlight.
    pub pick: Pick,
    /// Why.
    pub because: Because,
}

/// Picks the backlight for a machine whose Intel panel PWM is found if
/// `native`, whose ACPI video is `video`, and whose boot setting names
/// `named`, if any.
pub fn choose(native: bool, video: Video, named: Option<Named>) -> Decision {
    let decision = |pick, because| Decision { pick, because };
    match named {
        Some(Named::Native) if native => decision(Pick::Native, Because::Named(Named::Native)),
        // Named, the firmware's backlight is used though its `_BQC` is
        // stuck: the person knows better than the check.
        Some(Named::Video) if matches!(video, Video::Works | Video::Stuck) => {
            decision(Pick::Video, Because::Named(Named::Video))
        }
        Some(named) => decision(Pick::Nothing, Because::NamedAbsent(named)),
        None if native => decision(Pick::Native, Because::PwmFound),
        None => match video {
            Video::Works => decision(Pick::Video, Because::VideoWorks),
            Video::Absent => decision(Pick::Nothing, Because::NothingFound),
            Video::FewLevels => decision(Pick::Nothing, Because::FewLevels),
            Video::Stuck => decision(Pick::Nothing, Because::Stuck),
        },
    }
}

impl fmt::Display for Because {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Because::PwmFound => "the graphics device's panel PWM is on",
            Because::VideoWorks => "there is no panel PWM, and ACPI video's `_BQC` follows `_BCM`",
            Because::Named(Named::Video) => "`backlight=video` says so",
            Because::Named(Named::Native) => "`backlight=native` says so",
            Because::NamedAbsent(Named::Video) => {
                "`backlight=video` names ACPI video, which has no brightness levels"
            }
            Because::NamedAbsent(Named::Native) => {
                "`backlight=native` names a panel PWM, which the firmware did not leave on"
            }
            Because::NothingFound => "there is no panel PWM and no ACPI video backlight",
            Because::FewLevels => "there is no panel PWM, and `_BCL` lists fewer than two levels",
            Because::Stuck => "there is no panel PWM, and `_BQC` does not follow `_BCM`",
        })
    }
}
