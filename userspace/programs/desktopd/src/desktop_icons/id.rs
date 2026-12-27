// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an icon on the desktop is.

use std::sync::Arc;

use file_kit::names::Name;

/// What an icon is, which tells it from every other. An app is there by the
/// list in desktop.json(5); the others are there by its switches, for as long
/// as there is a file or a drive.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Id {
    /// The person's home folder.
    Home,
    /// The drives and phones of this computer.
    Computer,
    /// The Trash.
    Trash,
    /// The drive that has this device.
    Drive(String),
    /// The app with this launcher.
    App(String),
    /// What has this name in the Desktop folder.
    File(Name),
    /// The files that there are no places for.
    More,
}

/// The words that an [`Id`] with a name begins with, where one is written
/// down.
const DRIVE: &str = "drive:";
const APP: &str = "app:";
const FILE: &str = "file:";

impl Id {
    /// The launcher of an app.
    #[must_use]
    pub fn app(&self) -> Option<&str> {
        match self {
            Id::App(launcher) => Some(launcher),
            _ => None,
        }
    }

    /// The name of a file.
    #[must_use]
    pub fn file(&self) -> Option<&Name> {
        match self {
            Id::File(name) => Some(name),
            _ => None,
        }
    }

    /// The switch in the settings that shows it, by its key among those of
    /// the icons; none for what is there by a list, or with a drive.
    #[must_use]
    pub fn switch(&self) -> Option<&'static str> {
        match self {
            Id::Home => Some("home"),
            Id::Computer => Some("computer"),
            Id::Trash => Some("trash"),
            Id::Drive(_) | Id::App(_) | Id::File(_) | Id::More => None,
        }
    }

    /// The word for it in a file and in a drag.
    #[must_use]
    pub fn word(&self) -> String {
        match self {
            Id::Home => "home".into(),
            Id::Computer => "computer".into(),
            Id::Trash => "trash".into(),
            Id::More => "more".into(),
            Id::Drive(device) => format!("{DRIVE}{device}"),
            Id::App(launcher) => format!("{APP}{launcher}"),
            Id::File(name) => format!("{FILE}{name}"),
        }
    }

    /// The one that [`Id::word`] wrote as `word`.
    #[must_use]
    pub fn of_word(word: &str) -> Option<Id> {
        let named = |before: &str| word.strip_prefix(before).filter(|name| !name.is_empty());
        Some(match word {
            "home" => Id::Home,
            "computer" => Id::Computer,
            "trash" => Id::Trash,
            "more" => Id::More,
            _ => {
                let drive = named(DRIVE).map(|device| Id::Drive(device.to_owned()));
                let app = || named(APP).map(|launcher| Id::App(launcher.to_owned()));
                let file = || named(FILE).map(|name| Id::File(Arc::from(name)));
                return drive.or_else(app).or_else(file);
            }
        })
    }
}

#[cfg(test)]
impl From<&str> for Id {
    fn from(launcher: &str) -> Id {
        Id::App(launcher.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::Id;

    #[test]
    fn each_has_a_word_of_its_own() {
        let ids = [
            Id::Home,
            Id::Computer,
            Id::Trash,
            Id::More,
            Id::Drive("sdb1".into()),
            Id::App("org.example/main".into()),
            Id::File("app:trash".into()),
        ];
        for id in ids {
            assert_eq!(Id::of_word(&id.word()), Some(id));
        }
        assert_eq!(Id::of_word("file:"), None);
        assert_eq!(Id::of_word("notes.txt"), None);
    }
}
