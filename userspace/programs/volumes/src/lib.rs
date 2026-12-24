// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The volumes a person can pull out: those of sticks, cards and discs that
//! volumed(8) mounted at `/volumes` (ADR 1209).
//!
//! volumed writes the list to [`PATH`] at each change, in place of the one
//! before, and the desktop watches the file. How much room a volume has is
//! not in it: that changes all the time, and statvfs(3) of its place says
//! it. When a stick that is plugged in is missing from the list, `log
//! volumed` says why it was not mounted.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

/// The file that has the list.
pub const PATH: &str = "/system/live/disk/volumes.json";

/// The most volumes listed, far more than a machine has sockets for.
pub const MOST: usize = 64;

/// A volume.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volume {
    /// Its name, which is its place's in `/volumes`: what `eject` takes.
    pub name: String,
    /// What it is on.
    pub kind: Kind,
    /// Nothing can be written to it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
}

impl Volume {
    /// Where it is mounted.
    #[must_use]
    pub fn place(&self) -> String {
        format!("/volumes/{}", self.name)
    }
}

/// What a volume is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A stick, or a disk on a cable.
    Usb,
    /// A memory card.
    Card,
    /// A disc in an optical drive.
    Disc,
}

/// The list in `text`, the file's.
///
/// # Errors
///
/// When it is no such list, in words.
pub fn read(text: &str) -> Result<Vec<Volume>, String> {
    let mut volumes: Vec<Volume> =
        serde_json::from_str(text).map_err(|error| format!("{PATH}: {error}"))?;
    volumes.truncate(MOST);
    Ok(volumes)
}

/// The file's text for `volumes`.
#[must_use]
pub fn write(volumes: &[Volume]) -> String {
    let volumes = &volumes[..volumes.len().min(MOST)];
    // Names and two flags always have a JSON form.
    let mut text = serde_json::to_string(volumes).unwrap_or_else(|_| "[]".into());
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_reads_back_as_it_was_written() {
        let volumes = [
            Volume { name: "HOLIDAY".into(), kind: Kind::Usb, read_only: false },
            Volume { name: "Disc \"1\"".into(), kind: Kind::Disc, read_only: true },
        ];
        let text = write(&volumes);
        assert!(text.starts_with(r#"[{"name":"HOLIDAY","kind":"usb"},"#), "{text}");
        assert_eq!(read(&text).unwrap(), volumes);
        assert_eq!(volumes[0].place(), "/volumes/HOLIDAY");
        assert_eq!(read(&write(&[])).unwrap(), []);
        assert!(read("no list").is_err());
    }

    #[test]
    fn a_list_is_bounded_on_both_sides() {
        let one = Volume { name: "x".into(), kind: Kind::Card, read_only: false };
        let text = write(&vec![one.clone(); MOST + 1]);
        assert_eq!(read(&text).unwrap().len(), MOST);
        let more = serde_json::to_string(&vec![one; MOST + 1]).unwrap();
        assert_eq!(read(&more).unwrap().len(), MOST);
    }
}
