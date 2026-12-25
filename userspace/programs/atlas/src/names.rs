// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is wrong with a name that a person types for a file: what the drive
//! refuses, and why.

use dukui::prelude::*;
use file_work::names::{NAME_MAX, Names, Refused};

use crate::common::Common;

/// The names that the drive takes on which the folder at `path` is.
#[must_use]
pub fn rules(path: &str, common: &Common) -> Names {
    let drive = common.drives().of(path);
    // What cannot be asked is found by docd when it gives the name.
    match drive.and_then(|drive| drive.said.format.as_deref()) {
        Some("FAT32" | "FAT16" | "FAT12" | "FAT" | "exFAT" | "NTFS") => Names::Windows,
        _ => Names::Any,
    }
}

/// What is wrong with `name` on a drive with these `rules`.
#[must_use]
pub fn wrong(name: &str, rules: Names) -> Option<Text> {
    let why = rules.check(name).err()?;
    Some(match why {
        Refused::Empty => t!("atlas-name-empty"),
        Refused::Dots => t!("atlas-name-dots"),
        Refused::Long => t!("atlas-name-long", most = NAME_MAX, has = name.len()),
        Refused::Character(c) if c.is_control() => t!("atlas-name-control"),
        Refused::Character(c) if rules == Names::Windows => {
            t!("atlas-name-character-drive", character = c.to_string())
        }
        Refused::Character(c) => t!("atlas-name-character", character = c.to_string()),
        Refused::End => t!("atlas-name-end"),
        Refused::Device => t!("atlas-name-device", name = name.to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use file_work::names::Names;

    use super::wrong;
    use crate::scratch::said;

    #[test]
    fn what_is_wrong_with_a_name_is_said() {
        let any = |name: &str| wrong(name, Names::Any).as_ref().map(said);
        let stick = |name: &str| wrong(name, Names::Windows).as_ref().map(said);
        assert_eq!(any("notes.txt"), None);
        assert_eq!(any("a:b"), None);
        assert_eq!(any("a/b").as_deref(), Some("A name cannot hold “/”"));
        assert_eq!(any("").as_deref(), Some("A file needs a name"));
        assert_eq!(stick("a:b").as_deref(), Some("This drive cannot write “:” in a name"));
        assert_eq!(
            stick("con.txt").as_deref(),
            Some("Windows keeps “con.txt” for itself, so this drive cannot use it")
        );
    }
}
