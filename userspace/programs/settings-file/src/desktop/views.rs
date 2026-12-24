// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `previews`, `switcher` and `spread`: the ways to see the windows small.

use std::ops::RangeInclusive;

/// How long the pointer can be asked to rest on a button of the taskbar
/// before its windows show, in milliseconds.
pub const WAITS: RangeInclusive<u32> = 0..=2000;

/// How large a preview over the taskbar is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewSize {
    /// Three quarters of the usual size.
    Small,
    /// The usual size.
    #[default]
    Medium,
    /// Half as large again.
    Large,
}

impl PreviewSize {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, PreviewSize); 3] = [
        ("small", PreviewSize::Small),
        ("medium", PreviewSize::Medium),
        ("large", PreviewSize::Large),
    ];
}

/// `previews`: the small windows over a button of the taskbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Previews {
    /// Whether they show as the pointer rests on a button. A press on the
    /// button of several windows, and the keys, open them all the same.
    pub show: bool,
    /// How large each is.
    pub size: PreviewSize,
    /// How long the pointer rests before they show, in milliseconds, within
    /// [`WAITS`].
    pub wait_ms: u32,
    /// Whether resting on one shows its window in place.
    pub peek: bool,
}

impl Default for Previews {
    fn default() -> Previews {
        Previews { show: true, size: PreviewSize::Medium, wait_ms: 400, peek: true }
    }
}

/// Whose windows Alt+Tab goes through: of one, or of every one there is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    /// The one the person is on.
    This,
    /// Every one.
    #[default]
    All,
}

impl Reach {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, Reach); 2] = [("this", Reach::This), ("all", Reach::All)];
}

/// `switcher`: Alt+Tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switcher {
    /// The desktops whose windows it has.
    pub desktops: Reach,
    /// The screens whose windows it has.
    pub screens: Reach,
    /// Whether it has minimized windows, after the others.
    pub minimized: bool,
}

impl Default for Switcher {
    fn default() -> Switcher {
        Switcher { desktops: Reach::This, screens: Reach::All, minimized: true }
    }
}

/// `spread`: every window side by side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spread {
    /// Whether it has minimized windows.
    pub minimized: bool,
    /// Whether each has its icon and title.
    pub titles: bool,
}

impl Default for Spread {
    fn default() -> Spread {
        Spread { minimized: false, titles: true }
    }
}
