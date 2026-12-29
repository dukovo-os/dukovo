// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an AI client may have the desktop do (ADR 1271), as a type: an
//! [`Act`] names the very windows, desktops and values it is for, so that a
//! yes is for these and for nothing else.
//!
//! The desktop's own app, [`DESKTOP`], answers a client's call with its
//! acts, and actionsd(8) puts them on a card ([`Change::acts`]). The window
//! server writes the words of such a card itself, from the acts and from what
//! it knows of the windows, and does them once the person said yes to them.
//! An act that the window server would refuse now makes the card fail before
//! it shows.
//!
//! Which class an action of the desktop's has is its manifest's to say, but
//! no manifest loosens more than [`Act::may_be_loosened`] allows.
//!
//! [`Change::acts`]: crate::Change::acts

use serde::{Deserialize, Serialize};

use crate::{Fault, NAME_MOST, VALUE_MOST, counted, fits, needed};

/// The ID of the desktop's own app, the only one whose changes hold acts.
pub const DESKTOP: &str = "org.dukovo.desktop";

/// How many acts a card holds at the most: what a person can be asked to
/// read before one yes.
pub const ACTS_MOST: usize = 20;

/// How many bytes the name of a desktop has at the most, as the window
/// server takes it.
pub const DESKTOP_NAME_MOST: usize = 64;

/// A desktop of a screen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Desktop {
    /// The screen's name, as the window server gives it in `wl_output`.
    pub screen: String,
    /// The desktop's number on that screen, which stays its own wherever it
    /// goes in the row: not its place in the row.
    pub number: u32,
}

/// The places that windows are laid into side by side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    /// Two halves.
    Halves,
    /// Two thirds and one third.
    TwoThirds,
    /// Three columns.
    Columns,
    /// Four quarters.
    Quarters,
    /// One large, and two over each other beside it.
    Stacked,
    /// A quarter, a half and a quarter.
    Middle,
}

impl Layout {
    /// How many windows it has a place for.
    #[must_use]
    pub const fn places(self) -> usize {
        match self {
            Layout::Halves | Layout::TwoThirds => 2,
            Layout::Columns | Layout::Stacked | Layout::Middle => 3,
            Layout::Quarters => 4,
        }
    }
}

/// One thing the desktop does for a client.
///
/// A window is named by the number that the window server gives it, which no
/// other window of the session has, before or after it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Act {
    /// Show the window, in front of the others and with the keyboard.
    Show {
        /// The window.
        window: u64,
    },
    /// Minimize the window.
    Minimize {
        /// The window.
        window: u64,
    },
    /// Move the window to a desktop.
    MoveToDesktop {
        /// The window.
        window: u64,
        /// The desktop.
        to: Desktop,
    },
    /// Lay windows side by side on the desktop that a screen shows.
    Arrange {
        /// The screen's name.
        screen: String,
        /// The places.
        layout: Layout,
        /// The window of each place in its turn, one at least and no more
        /// than there are places. A window from another desktop or screen
        /// comes to this one.
        windows: Vec<u64>,
    },
    /// Have one more desktop on a screen.
    NewDesktop {
        /// The screen's name.
        screen: String,
    },
    /// Go to a desktop.
    SwitchDesktop {
        /// The desktop.
        to: Desktop,
    },
    /// Give a desktop a name.
    NameDesktop {
        /// The desktop.
        desktop: Desktop,
        /// The name, or nothing for its number alone.
        name: String,
    },
    /// Open an app.
    OpenApp {
        /// The ID of its launcher (launchers(5)): an installed app's or one
        /// of the system's, never one that the person wrote.
        launcher: String,
    },
    /// Lock the screen.
    Lock,
    /// Ask the window to close, as its close button does.
    Close {
        /// The window.
        window: u64,
    },
    /// Sign the person out.
    SignOut,
    /// Start the computer again.
    Restart,
    /// Turn the computer off.
    ShutDown,
    /// Have the person choose a picture of the screen to give the client.
    ChoosePicture {
        /// Why, in the client's words.
        reason: String,
    },
    /// Put a text on the clipboard.
    PutOnClipboard {
        /// The text.
        text: String,
    },
}

impl Act {
    /// Whether the person may choose not to be asked about it again. It is
    /// no for what loses something or gives something away: such an act is
    /// asked about each time, whatever else was chosen.
    #[must_use]
    pub const fn may_be_loosened(&self) -> bool {
        match self {
            Act::Show { .. }
            | Act::Minimize { .. }
            | Act::MoveToDesktop { .. }
            | Act::Arrange { .. }
            | Act::NewDesktop { .. }
            | Act::SwitchDesktop { .. }
            | Act::NameDesktop { .. }
            | Act::OpenApp { .. }
            | Act::Lock
            | Act::PutOnClipboard { .. } => true,
            Act::Close { .. }
            | Act::SignOut
            | Act::Restart
            | Act::ShutDown
            | Act::ChoosePicture { .. } => false,
        }
    }

    /// Whether it is asked for alone: what ends the session leaves no time
    /// for another act, and a card that the person chooses something on or
    /// reads a text on has no room for one.
    #[must_use]
    pub const fn stands_alone(&self) -> bool {
        matches!(
            self,
            Act::SignOut
                | Act::Restart
                | Act::ShutDown
                | Act::Lock
                | Act::ChoosePicture { .. }
                | Act::PutOnClipboard { .. }
        )
    }

    /// The windows that it is for.
    #[must_use]
    pub fn windows(&self) -> &[u64] {
        match self {
            Act::Show { window }
            | Act::Minimize { window }
            | Act::MoveToDesktop { window, .. }
            | Act::Close { window } => std::slice::from_ref(window),
            Act::Arrange { windows, .. } => windows,
            Act::NewDesktop { .. }
            | Act::SwitchDesktop { .. }
            | Act::NameDesktop { .. }
            | Act::OpenApp { .. }
            | Act::Lock
            | Act::SignOut
            | Act::Restart
            | Act::ShutDown
            | Act::ChoosePicture { .. }
            | Act::PutOnClipboard { .. } => &[],
        }
    }

    fn check(&self) -> Result<(), Fault> {
        match self {
            Act::Arrange { screen, layout, windows } => {
                needed("a screen's name", screen, NAME_MOST)?;
                counted("windows", windows, true, layout.places())?;
                let twice = |(at, window)| windows[..at].contains(window);
                if windows.iter().enumerate().any(twice) {
                    return Err(Fault::Count("places for one window"));
                }
                Ok(())
            }
            Act::MoveToDesktop { to: Desktop { screen, .. }, .. }
            | Act::SwitchDesktop { to: Desktop { screen, .. } }
            | Act::NewDesktop { screen } => needed("a screen's name", screen, NAME_MOST),
            Act::NameDesktop { desktop, name } => {
                needed("a screen's name", &desktop.screen, NAME_MOST)?;
                fits("a desktop's name", name, DESKTOP_NAME_MOST)
            }
            Act::OpenApp { launcher } => needed("a launcher's ID", launcher, NAME_MOST),
            Act::ChoosePicture { reason } => needed("a reason", reason, NAME_MOST),
            Act::PutOnClipboard { text } => {
                if text.is_empty() {
                    return Err(Fault::Empty("a text"));
                }
                fits("a text", text, VALUE_MOST)
            }
            Act::Show { .. }
            | Act::Minimize { .. }
            | Act::Close { .. }
            | Act::Lock
            | Act::SignOut
            | Act::Restart
            | Act::ShutDown => Ok(()),
        }
    }
}

/// Checks the acts of one yes, of which there may be none.
pub(crate) fn check(acts: &[Act]) -> Result<(), Fault> {
    counted("acts", acts, false, ACTS_MOST)?;
    if acts.len() > 1 && acts.iter().any(Act::stands_alone) {
        return Err(Fault::Count("acts beside one that stands alone"));
    }
    acts.iter().try_for_each(Act::check)
}

/// Checks acts that the person said they need not be asked about, one at
/// least.
fn check_loosened(acts: &[Act]) -> Result<(), Fault> {
    counted("acts", acts, true, ACTS_MOST)?;
    check(acts)?;
    if acts.iter().all(Act::may_be_loosened) { Ok(()) } else { Err(Fault::Loose) }
}

/// The acts that `file` holds for the request `loosened` of
/// `dukovo_consent_v1`: one at least, and none that is always asked about.
///
/// # Errors
///
/// What is wrong with it.
pub fn read_loosened(file: &[u8]) -> Result<Vec<Act>, Fault> {
    if file.len() > crate::CARD_MOST {
        return Err(Fault::Long("the acts"));
    }
    let acts: Vec<Act> =
        serde_json::from_slice(file).map_err(|error| Fault::Unread(error.to_string()))?;
    check_loosened(&acts)?;
    Ok(acts)
}

/// `acts` as the file of the request `loosened` holds them.
///
/// # Errors
///
/// What is wrong with them. The window server ends the connection that a file
/// with such a fault comes on.
pub fn write_loosened(acts: &[Act]) -> Result<Vec<u8>, Fault> {
    check_loosened(acts)?;
    let file = serde_json::to_vec(acts).map_err(|error| Fault::Unread(error.to_string()))?;
    if file.len() > crate::CARD_MOST { Err(Fault::Long("the acts")) } else { Ok(file) }
}
