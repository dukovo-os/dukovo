// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the Trash holds, summed up, and how its row says it: how many items,
//! how large they are, and how much of that is on a drive that can be taken
//! out.

use dukui::{Text, t};
use file_kit::drives::Drives;
use file_kit::list::Folder;
use file_kit::names::{self, Units};

/// The Trash in short.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Kept {
    /// How many items it has.
    pub(super) count: usize,
    /// How large they are, as far as that is known.
    bytes: u64,
    /// Whether that is all of it: what folders hold is counted by and by.
    is_whole: bool,
    /// What is on another drive than the home: the folder it is attached at
    /// and the bytes there, each drive once.
    elsewhere: Vec<(String, u64)>,
}

impl Kept {
    /// What `trash` holds by now.
    pub(super) fn of(trash: &Folder) -> Kept {
        let count = trash.count();
        let mut elsewhere: Vec<(String, u64)> = Vec::new();
        for item in trash.keys().into_iter().filter_map(|key| trash.get(&key)) {
            let Some(place) = item.trashed.as_ref().and_then(|its| its.drive.as_ref()) else {
                continue;
            };
            let bytes = item.size().unwrap_or(0);
            match elsewhere.iter_mut().find(|(its, _)| its == place) {
                Some((_, sum)) => *sum += bytes,
                None => elsewhere.push((place.clone(), bytes)),
            }
        }
        Kept {
            count: count.folders + count.files,
            bytes: count.bytes,
            is_whole: count.whole,
            elsewhere,
        }
    }

    /// The bytes on the drive at `place`, if something is there.
    pub(super) fn on(&self, place: &str) -> Option<u64> {
        let its = self.elsewhere.iter().find(|(its, _)| its == place);
        its.map(|(_, bytes)| *bytes)
    }

    /// The size, or how much of it is known.
    pub(super) fn size(&self, units: Units) -> Option<Text> {
        let size = names::size(self.bytes, units);
        match self {
            Kept { count: 0, .. } => None,
            Kept { is_whole: true, .. } => Some(size),
            Kept { .. } => Some(t!("trash-at-least", size = size)),
        }
    }

    /// "5 items, 1.2 GB of it on SANDISK".
    pub(super) fn line(&self, drives: &Drives, units: Units) -> Text {
        let items = t!("trash-holds", count = self.count);
        let words = |place: &str| {
            let drive = drives.all().iter().find(|drive| drive.path() == Some(place));
            drive.map_or_else(|| Text::data(place), |drive| drive.words())
        };
        match self.elsewhere.as_slice() {
            _ if self.count == 0 => t!("trash-nothing"),
            _ if !self.is_whole => t!("trash-counting", items = items),
            [] => items,
            [(place, bytes)] => {
                let size = names::size(*bytes, units);
                t!("trash-holds-on", items = items, size = size, drive = words(place))
            }
            several => {
                let size = names::size(several.iter().map(|(_, bytes)| bytes).sum(), units);
                t!("trash-holds-on-some", items = items, size = size, count = several.len())
            }
        }
    }
}
