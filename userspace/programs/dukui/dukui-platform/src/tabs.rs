// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows as tabs of one frame, as an app asks for them and hears of them.
//!
//! The window server holds the frame, draws the bar of tabs and says which
//! windows share it: a tab is a window like any other to the app. An app says
//! as it opens a window which others it goes with ([`TabGroup`]), and may then
//! ask for what the window's menu has ([`TabAct`]). When a window that should
//! be a tab is alone, compare the groups of the two: only windows of one name,
//! and both private or neither, go together.

use crate::WindowId;

/// How many bytes the name of a group of tabs has at the most.
pub const GROUP_NAME_MOST: usize = window_protocols::tabs::NAME_MOST;

/// Whether a window opens as a tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tabbing {
    /// It is never one.
    Never,
    /// As the person has it.
    #[default]
    Automatic,
    /// It opens as a tab of the window of its group that was used last.
    Preferred,
}

/// Which windows a window goes with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabGroup {
    /// Whether it opens as a tab.
    pub tabbing: Tabbing,
    /// The name of the group, of [`GROUP_NAME_MOST`] bytes at the most:
    /// windows of the same name go together.
    pub name: String,
    /// Whether the app opens another tab when it hears
    /// [`Event::NewTab`](crate::Event::NewTab): the bar has a plus then.
    pub makes: bool,
    /// Whether the bar shows while the window is the only tab of its frame
    /// too.
    pub always: bool,
    /// The window it opens as the tab after, whatever the person has.
    pub beside: Option<WindowId>,
}

/// Where a window is among the tabs of its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabPlace {
    /// Which tab it is, counted from 0.
    pub place: u32,
    /// How many tabs its frame has.
    pub count: u32,
    /// How many windows of its group are in other frames.
    pub others: u32,
}

impl Default for TabPlace {
    /// The only tab of its frame and the only window of its group.
    fn default() -> TabPlace {
        TabPlace { place: 0, count: 1, others: 0 }
    }
}

/// What an app asks of the tabs of a window's frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabAct {
    /// Show the tab after the one in front, round from the last to the
    /// first.
    ShowNext,
    /// Show the one before.
    ShowPrevious,
    /// Give the window a frame of its own.
    MoveOut,
    /// Gather all windows of its group in its frame.
    MergeAll,
}
