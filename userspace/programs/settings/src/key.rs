// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names of the settings: which of the two files a key is in, and the
//! settings that both files give together.

use std::path::PathBuf;

use serde_json::Value;
use settings_file::desktop::{self, Desktop, Whose};
use settings_file::windows::{self, Windows};

use crate::host;

/// One of the files that Settings changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    /// desktop.json(5), the desktop's.
    Desktop,
    /// windowd.json(5), the window server's.
    Windows,
}

impl File {
    /// Both.
    pub const ALL: [File; 2] = [File::Desktop, File::Windows];
}

/// The name of a setting, as `GROUP.KEY`, or a word for a group that is
/// changed as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    /// A key of desktop.json(5), such as `taskbar.size`.
    Desktop(&'static str),
    /// A key of windowd.json(5), such as `pointer.speed`.
    Windows(&'static str),
}

impl Key {
    /// The file it is in.
    #[must_use]
    pub fn file(self) -> File {
        match self {
            Key::Desktop(_) => File::Desktop,
            Key::Windows(_) => File::Windows,
        }
    }

    /// Its name in the file.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Key::Desktop(name) | Key::Windows(name) => name,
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
        }
    }
}

/// Where desktopd(8) keeps the startup apps' times, below the home folder.
const TIMES: &str = ".local/state/desktopd/startup.json";

/// Where bundled(8) answers.
const BUNDLED: &str = "/system/live/bundled/socket";

/// Where the two files are, the system's of each and the person's.
#[derive(Clone, Debug)]
pub struct Files {
    /// The system's desktop.json and the person's.
    pub desktop: (PathBuf, PathBuf),
    /// The system's windowd.json and the person's.
    pub windows: (PathBuf, PathBuf),
    /// The folder of the person's own launchers, and of the system's.
    pub launchers: (PathBuf, PathBuf),
    /// How long each startup app took, which the desktop keeps.
    pub times: PathBuf,
    /// bundled's socket, for the apps that are installed.
    pub bundled: PathBuf,
    /// The person's home folder.
    pub home: PathBuf,
    /// The kernel's account of the input devices ([`crate::machine`]).
    pub inputs: PathBuf,
    /// Where the pages find the machine's commands and files.
    pub host: host::Paths,
}

impl Files {
    /// The system's files and those of the person whose home folder is
    /// `home`.
    #[must_use]
    pub fn of_the_system(home: &std::path::Path) -> Files {
        Files {
            desktop: (desktop::SYSTEM.into(), home.join(desktop::PERSONAL)),
            windows: (windows::SYSTEM.into(), home.join(windows::PERSONAL)),
            launchers: (home.join(launchers::own::PERSONAL), launchers::DIR.into()),
            times: home.join(TIMES),
            bundled: BUNDLED.into(),
            home: home.into(),
            inputs: crate::machine::STATE.into(),
            host: host::Paths::of_the_system(),
        }
    }

    /// Files that all lie below `folder`, for a test.
    #[must_use]
    pub fn below(folder: &std::path::Path) -> Files {
        Files {
            desktop: (folder.join("system/desktop.json"), folder.join(desktop::PERSONAL)),
            windows: (folder.join("system/windowd.json"), folder.join(windows::PERSONAL)),
            launchers: (folder.join(launchers::own::PERSONAL), folder.join("system/launchers")),
            times: folder.join(TIMES),
            bundled: folder.join("bundled"),
            home: folder.into(),
            inputs: folder.join("inputs"),
            host: host::Paths::below(folder),
        }
    }

    /// The person's own of `file`.
    #[must_use]
    pub fn personal(&self, file: File) -> &std::path::Path {
        match file {
            File::Desktop => &self.desktop.1,
            File::Windows => &self.windows.1,
        }
    }

    /// The system's of `file`.
    #[must_use]
    pub fn system(&self, file: File) -> &std::path::Path {
        match file {
            File::Desktop => &self.desktop.0,
            File::Windows => &self.windows.0,
        }
    }
}

/// What both files set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held {
    /// What desktop.json does.
    pub desktop: Desktop,
    /// What windowd.json does.
    pub windows: Windows,
}

impl Held {
    /// Lays `text`, which `file` holds, over these. What is wrong in it is
    /// passed over here: the program that reads the file for its own use
    /// says it in the system's log.
    pub fn lay(&mut self, file: File, text: &str, whose: Whose) {
        match file {
            File::Desktop => drop(self.desktop.lay("desktop.json", text, whose)),
            File::Windows => self.windows.lay(text, whose),
        }
    }

    /// The value of `key` as its file would have it; null for one that is
    /// not set and is nothing as built.
    #[must_use]
    pub fn value(&self, key: Key) -> Value {
        match key {
            Key::Desktop(name) => self.desktop.value(name).unwrap_or(Value::Null),
            Key::Windows(name) => self.windows.value(name),
        }
    }

    /// Whether the system's file fixes `key`.
    #[must_use]
    pub fn is_fixed(&self, key: Key) -> bool {
        match key {
            Key::Desktop(name) => self.desktop.is_fixed(name),
            Key::Windows(name) => self.windows.is_fixed(name),
        }
    }
}
