// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `taskbar`: the bar with the windows, along an edge of each screen.

use std::ops::RangeInclusive;

/// How high the bar can be, in points: from what an icon can still be
/// told in, to one that a finger finds.
pub const SIZES: RangeInclusive<u32> = 28..=72;

/// How far apart the sizes are that its slider has.
pub const SIZE_STEP: u32 = 2;

/// How clear the bar can be, in percent: from solid to none at all.
pub const TRANSPARENCIES: RangeInclusive<u32> = 0..=100;

/// The edge of a screen that the bar lies along. Left and right are the
/// screen's, in a language that is written from right to left too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Edge {
    /// The bottom edge.
    #[default]
    Bottom,
    /// The left edge.
    Left,
    /// The right edge.
    Right,
    /// The top edge.
    Top,
}

impl Edge {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, Edge); 4] = [
        ("bottom", Edge::Bottom),
        ("left", Edge::Left),
        ("right", Edge::Right),
        ("top", Edge::Top),
    ];

    /// Whether the bar is a column there.
    #[must_use]
    pub fn is_side(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }
}

/// When a button of the bar has its window's title beside the icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Labels {
    /// Never: an app has one button, whatever its windows.
    #[default]
    Never,
    /// Each window has a button of its own while there is room, and an app
    /// has one when there is not.
    WhenRoom,
    /// Each window always has a button of its own.
    Always,
}

impl Labels {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, Labels); 3] =
        [("never", Labels::Never), ("when-room", Labels::WhenRoom), ("always", Labels::Always)];
}

/// The screens that have a bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarScreens {
    /// Every one.
    #[default]
    All,
    /// The main one alone.
    Main,
}

impl BarScreens {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, BarScreens); 2] =
        [("all", BarScreens::All), ("main", BarScreens::Main)];
}

/// The windows that the bar of a screen has buttons for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarWindows {
    /// Those on its own screen.
    #[default]
    ThisScreen,
    /// Those of every screen.
    Every,
}

impl BarWindows {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, BarWindows); 2] =
        [("this-screen", BarWindows::ThisScreen), ("every", BarWindows::Every)];
}

/// When the taskbar has the button of the desktops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DesktopsButton {
    /// Once a screen has two desktops.
    #[default]
    WhenUsed,
    /// Always.
    Always,
    /// Never.
    Never,
}

impl DesktopsButton {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, DesktopsButton); 3] = [
        ("when-used", DesktopsButton::WhenUsed),
        ("always", DesktopsButton::Always),
        ("never", DesktopsButton::Never),
    ];
}

/// An icon of the notification area that the person can hide, so that it
/// shows only while the area is open. The clock is none: it cannot be hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaIcon {
    /// How the machine is connected.
    Network,
    /// The sound's volume.
    Volume,
    /// The battery.
    Battery,
}

impl AreaIcon {
    /// The word for each, as the file has them, in the order that the area
    /// shows them.
    pub const WORDS: [(&str, AreaIcon); 3] = [
        ("network", AreaIcon::Network),
        ("volume", AreaIcon::Volume),
        ("battery", AreaIcon::Battery),
    ];

    /// The word for it.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            AreaIcon::Network => "network",
            AreaIcon::Volume => "volume",
            AreaIcon::Battery => "battery",
        }
    }
}

/// The least a bar along the top or the bottom is high, in points, for its
/// clock to have the date: two lines of words and the room around them.
pub const DATE_LEAST: u32 = 36;

/// `taskbar`: the bar with the windows.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "each is a switch of its own in Settings")]
pub struct Taskbar {
    /// The edge it lies along.
    pub edge: Edge,
    /// How high it is, in points, within [`SIZES`]. At a side it sets the
    /// size of what is in the column, whose width follows.
    pub size: u32,
    /// How clear it is, in percent.
    pub transparency: u32,
    /// Whether the person cannot drag it to another edge or size.
    pub locked: bool,
    /// Whether it slides away until the pointer comes to its edge.
    pub hide: bool,
    /// When its buttons have titles.
    pub labels: Labels,
    /// Which screens have one.
    pub screens: BarScreens,
    /// Which windows it has buttons for.
    pub windows: BarWindows,
    /// Whether its clock has the date.
    pub date: bool,
    /// Whether its clock has the seconds, and changes with each.
    pub seconds: bool,
    /// Whether what the battery holds stands beside its icon.
    pub battery_percent: bool,
    /// The words of the icons of the notification area that show only while
    /// it is open. One that this version has no [`AreaIcon`] for is passed
    /// over, and kept for a version that has.
    pub hidden_icons: Vec<String>,
    /// When it has the button of the desktops.
    pub desktops_button: DesktopsButton,
    /// Whether its end has the strip that shows the desktop.
    pub show_desktop: bool,
    /// Whether resting on that strip shows the desktop through the windows.
    pub look_through: bool,
    /// The launchers that are always on it, by their IDs, in order.
    pub pinned: Vec<String>,
}

impl Taskbar {
    /// Whether the clock of a bar at this edge and of this size has room for
    /// the date.
    #[must_use]
    pub fn has_room_for_date(&self) -> bool {
        self.edge.is_side() || self.size >= DATE_LEAST
    }

    /// Whether `icon` shows only while the notification area is open.
    #[must_use]
    pub fn hides(&self, icon: AreaIcon) -> bool {
        self.hidden_icons.iter().any(|word| word == icon.word())
    }
}

impl Default for Taskbar {
    fn default() -> Taskbar {
        Taskbar {
            edge: Edge::Bottom,
            size: 40,
            transparency: 25,
            locked: true,
            hide: false,
            labels: Labels::Never,
            screens: BarScreens::All,
            windows: BarWindows::ThisScreen,
            date: true,
            seconds: false,
            battery_percent: false,
            hidden_icons: Vec::new(),
            desktops_button: DesktopsButton::WhenUsed,
            show_desktop: true,
            look_through: false,
            pinned: ["atlas", "terminal", "settings"].map(str::to_owned).to_vec(),
        }
    }
}
