// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What comes of a drive that was plugged in, or a disc that was put in, as
//! the person chose in Settings. volumed(8) sends the notification that it is
//! ready, and knows alone that a person plugged it in and did not, say, give
//! it another name. So the desktop goes by that notification, which it shows,
//! or takes back at once and opens the drive in Atlas, or does no more.

use notifications::{Does, Group, Notification};
use settings_file::files::{Drives, Plugged};

/// Who tells of drives, and what the keys of those notifications begin with.
const VOLUMED: (&str, &str) = ("volumed", "volume/");

/// What volumed says the notification of a disc is from.
pub const DISC: &str = "Disc";

/// Where the drive is open that `note` says is ready, if it says so, and what
/// `chosen` has for it.
#[must_use]
pub fn ready<'a>(note: &'a Notification, chosen: &Drives) -> Option<(&'a str, Plugged)> {
    let (name, begins) = VOLUMED;
    let is_volumeds = note.group() == Group::System && note.name == name;
    if !is_volumeds || !note.key.as_ref().is_some_and(|key| key.starts_with(begins)) {
        return None;
    }
    let place = note.actions.iter().find_map(|action| match &action.does {
        Some(Does::OpenFolder(place)) => Some(place.as_str()),
        _ => None,
    });
    let is_disc = note.app.as_deref() == Some(DISC);
    Some((place?, if is_disc { chosen.disc } else { chosen.stick }))
}
