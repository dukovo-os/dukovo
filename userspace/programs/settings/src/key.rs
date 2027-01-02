// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names of the settings: which of the four files a key is in, and the
//! settings that the files give together.

use std::path::PathBuf;

use serde_json::Value;
use settings_file::desktop::{self, Desktop, Whose};
use settings_file::windows::{self, Windows};
use settings_file::{documents, files};

use crate::computer::Computer;

/// One of the files that Settings changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    /// desktop.json(5), the desktop's.
    Desktop,
    /// windowd.json(5), the window server's.
    Windows,
    /// files.json(5), Atlas's and the Trash's.
    Files,
    /// documents.json(5), which is for every app that has documents.
    Documents,
}

impl File {
    /// Every one.
    pub const ALL: [File; 4] = [File::Desktop, File::Windows, File::Files, File::Documents];

    /// Its name, one of [`FILES`](settings_file::lately::FILES).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            File::Desktop => "desktop.json",
            File::Windows => "windowd.json",
            File::Files => "files.json",
            File::Documents => "documents.json",
        }
    }
}

/// The name of a setting, as `GROUP.KEY`, or a word for a group that is
/// changed as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    /// A key of desktop.json(5), such as `taskbar.size`.
    Desktop(&'static str),
    /// A key of windowd.json(5), such as `pointer.speed`.
    Windows(&'static str),
    /// A key of files.json(5), such as `trash.days`.
    Files(&'static str),
    /// A key of documents.json(5), such as `versions.keep`.
    Documents(&'static str),
}

impl Key {
    /// The file it is in.
    #[must_use]
    pub fn file(self) -> File {
        match self {
            Key::Desktop(_) => File::Desktop,
            Key::Windows(_) => File::Windows,
            Key::Files(_) => File::Files,
            Key::Documents(_) => File::Documents,
        }
    }

    /// Its name in the file.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Key::Desktop(name) | Key::Windows(name) | Key::Files(name) | Key::Documents(name) => {
                name
            }
        }
    }

    /// The group it is in, if in one, and its own name there.
    #[must_use]
    pub fn path(self) -> (Option<&'static str>, &'static str) {
        let name = self.name();
        name.split_once('.').map_or((None, name), |(group, key)| (Some(group), key))
    }

    /// Whether its file has such a key.
    #[must_use]
    pub fn exists(self) -> bool {
        match self {
            Key::Desktop(name) => Desktop::keys().any(|key| key == name),
            Key::Windows(name) => windows::takes(name).is_some(),
            Key::Files(name) => files::Files::keys().any(|key| key == name),
            Key::Documents(name) => documents::Documents::keys().any(|key| key == name),
        }
    }

    /// The value that `word`, one of a choice, stands for: a flag for `true`
    /// and `false`, and a number in files.json(5), as `1000` and `1024`. In
    /// the other files a word of digits is a word.
    #[must_use]
    pub fn value_of(self, word: &str) -> Value {
        match (self, serde_json::from_str(word)) {
            (Key::Files(_), Ok(value @ Value::Number(_))) | (_, Ok(value @ Value::Bool(_))) => {
                value
            }
            _ => word.into(),
        }
    }
}

/// The word that stands for `value` in a choice, as [`Key::value_of`] takes
/// it: none for a key without a value.
#[must_use]
pub fn word_of(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(word) => word.clone(),
        value => value.to_string(),
    }
}

/// Where desktopd(8) keeps the startup apps' times, below the home folder.
const TIMES: &str = ".local/state/desktopd/startup.json";

/// Where bundled(8) answers.
const BUNDLED: &str = "/system/live/bundled/socket";

/// Where the files are, the system's of each and the person's.
#[derive(Clone, Debug)]
pub struct Files {
    /// The system's desktop.json and the person's.
    pub desktop: (PathBuf, PathBuf),
    /// The system's windowd.json and the person's.
    pub windows: (PathBuf, PathBuf),
    /// The system's files.json and the person's.
    pub files: (PathBuf, PathBuf),
    /// The system's documents.json and the person's.
    pub documents: (PathBuf, PathBuf),
    /// The folder of the person's own launchers, and of the system's.
    pub launchers: (PathBuf, PathBuf),
    /// How long each startup app took, which the desktop keeps.
    pub times: PathBuf,
    /// bundled's socket, for the apps that are installed.
    pub bundled: PathBuf,
    /// The person's home folder.
    pub home: PathBuf,
    /// What says and sets the computer's own settings.
    pub computer: Computer,
}

impl Files {
    /// The system's files and those of the person whose home folder is
    /// `home`.
    #[must_use]
    pub fn of_the_system(home: &std::path::Path) -> Files {
        Files {
            desktop: (desktop::SYSTEM.into(), home.join(desktop::PERSONAL)),
            windows: (windows::SYSTEM.into(), home.join(windows::PERSONAL)),
            files: (files::SYSTEM.into(), home.join(files::PERSONAL)),
            documents: (documents::SYSTEM.into(), home.join(documents::PERSONAL)),
            launchers: (home.join(launchers::own::PERSONAL), launchers::DIR.into()),
            times: home.join(TIMES),
            bundled: BUNDLED.into(),
            home: home.into(),
            computer: Computer::of_the_system(home),
        }
    }

    /// Files that all lie below `folder`, for a test.
    #[must_use]
    pub fn below(folder: &std::path::Path) -> Files {
        Files {
            desktop: (folder.join("system/desktop.json"), folder.join(desktop::PERSONAL)),
            windows: (folder.join("system/windowd.json"), folder.join(windows::PERSONAL)),
            files: (folder.join("system/files.json"), folder.join(files::PERSONAL)),
            documents: (folder.join("system/documents.json"), folder.join(documents::PERSONAL)),
            launchers: (folder.join(launchers::own::PERSONAL), folder.join("system/launchers")),
            times: folder.join(TIMES),
            bundled: folder.join("bundled"),
            home: folder.into(),
            computer: Computer::below(folder),
        }
    }

    /// The person's own of `file`.
    #[must_use]
    pub fn personal(&self, file: File) -> &std::path::Path {
        match file {
            File::Desktop => &self.desktop.1,
            File::Windows => &self.windows.1,
            File::Files => &self.files.1,
            File::Documents => &self.documents.1,
        }
    }

    /// The system's of `file`.
    #[must_use]
    pub fn system(&self, file: File) -> &std::path::Path {
        match file {
            File::Desktop => &self.desktop.0,
            File::Windows => &self.windows.0,
            File::Files => &self.files.0,
            File::Documents => &self.documents.0,
        }
    }
}

/// What the files set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held {
    /// What desktop.json does.
    pub desktop: Desktop,
    /// What windowd.json does.
    pub windows: Windows,
    /// What files.json does.
    pub files: files::Files,
    /// What documents.json does.
    pub documents: documents::Documents,
}

impl Held {
    /// Lays `text`, which `file` holds, over these. What is wrong in it is
    /// passed over here: the program that reads the file for its own use
    /// says it in the system's log.
    pub fn lay(&mut self, file: File, text: &str, whose: Whose) {
        match file {
            File::Desktop => drop(self.desktop.lay("desktop.json", text, whose)),
            File::Windows => self.windows.lay(text, whose),
            File::Files => drop(self.files.lay("files.json", text, whose)),
            File::Documents => drop(self.documents.lay("documents.json", text, whose)),
        }
    }

    /// The value of `key` as its file would have it; null for one that is
    /// not set and is nothing as built.
    #[must_use]
    pub fn value(&self, key: Key) -> Value {
        match key {
            Key::Desktop(name) => self.desktop.value(name).unwrap_or(Value::Null),
            Key::Windows(name) => self.windows.value(name),
            Key::Files(name) => self.files.value(name).unwrap_or(Value::Null),
            Key::Documents(name) => self.documents.value(name).unwrap_or(Value::Null),
        }
    }

    /// Whether the system's file fixes `key`.
    #[must_use]
    pub fn is_fixed(&self, key: Key) -> bool {
        match key {
            Key::Desktop(name) => self.desktop.is_fixed(name),
            Key::Windows(name) => self.windows.is_fixed(name),
            Key::Files(name) => self.files.is_fixed(name),
            Key::Documents(name) => self.documents.is_fixed(name),
        }
    }
}
