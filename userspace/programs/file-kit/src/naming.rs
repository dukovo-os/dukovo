// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is wrong with a name that a person types for a file: what the drive
//! refuses, and why.

use dukui::{Text, t};
use file_work::names::{NAME_MAX, Names, Refused};

use crate::drives::Drive;

/// The names that `drive` takes, where the file is.
#[must_use]
pub fn rules(drive: Option<&Drive>) -> Names {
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
        Refused::Empty => t!("file-kit-wrong-empty"),
        Refused::Dots => t!("file-kit-wrong-dots"),
        Refused::Long => t!("file-kit-wrong-long", most = NAME_MAX, has = name.len()),
        Refused::Character(c) if c.is_control() => t!("file-kit-wrong-control"),
        Refused::Character(c) if rules == Names::Windows => {
            t!("file-kit-wrong-character-drive", character = c.to_string())
        }
        Refused::Character(c) => t!("file-kit-wrong-character", character = c.to_string()),
        Refused::End => t!("file-kit-wrong-end"),
        Refused::Device => t!("file-kit-wrong-device", name = name.to_owned()),
    })
}

/// That there is already a file with that name, or a folder if `is_folder`.
#[must_use]
pub fn is_there(is_folder: bool) -> Text {
    if is_folder { t!("file-kit-wrong-folder-there") } else { t!("file-kit-wrong-there") }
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
