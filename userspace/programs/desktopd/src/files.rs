// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Atlas, the file manager, as the desktop opens it: by Super+E, for the
//! folder of a notification, and from its own list on the taskbar, which
//! has the person's favorites, the folders they opened last, and what Atlas
//! does without a window ([`list`]).
//!
//! Atlas itself writes both kinds of folders down, the favorites in
//! files.json(5) and the others in its state. The desk reads them again
//! when either file changes ([`Folders::read`]).

use std::path::{Path, PathBuf};

use dukui::{Text, t};
use file_kit::lately::{self, Lately};
use file_kit::places::Places;
use settings_file::files::{self, Files};

use self::recent::RecentFiles;
use crate::menus::{Entry, Icon, Line, line};

pub mod by_itself;
pub mod found;
pub mod phones;
pub mod plugged;
pub mod recent;
pub mod room;
pub mod work;

/// Atlas's launcher.
pub const ATLAS: &str = "atlas";

/// The task that opens the drives and phones of this computer.
pub const COMPUTER: &str = "computer";

/// The task that opens the folder it is started in.
const HERE: &str = "here";

/// The task that shows what takes the most room in it.
const BY_SIZE: &str = "by-size";

/// The task that shows the photos on the phone whose folder it is started
/// in.
const BRING_IN: &str = "bring-in";

/// How many favorites the list has, which are more than a person picks from
/// at a glance.
const FAVORITES_MOST: usize = 10;

/// How many folders that were opened last it has.
const RECENT_MOST: usize = 5;

/// What Atlas is opened for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opens {
    /// A window of this folder.
    Folder(PathBuf),
    /// One with what takes the most room in it first.
    BySize(PathBuf),
    /// The drives and phones of this computer.
    Computer,
    /// What is in the Trash.
    Trash,
    /// The files that were used last.
    Recent,
    /// The photos on the phone or camera that this folder is of.
    BringIn(PathBuf),
    /// The window of the work that runs.
    Work,
    /// The same for the job with this number, which closes by itself once the
    /// work is done.
    Following(u64),
    /// The window that asks what becomes of the names that are taken, of the
    /// job with this number and so many files.
    Names(u64, u64),
    /// The window that asks for the password of an archive, for the job with
    /// this number.
    Password(u64),
    /// The question whether to empty the Trash.
    EmptyTrash,
}

impl Opens {
    /// The task of Atlas's launcher, and the folder it is started in.
    #[must_use]
    pub fn start(self) -> (Option<String>, Option<PathBuf>) {
        let (task, folder) = match self {
            Opens::Folder(folder) => (Some(HERE), Some(folder)),
            Opens::BySize(folder) => (Some(BY_SIZE), Some(folder)),
            Opens::Computer => (Some(COMPUTER), None),
            Opens::Trash => (Some("trash"), None),
            Opens::Recent => (Some("recent"), None),
            Opens::BringIn(folder) => (Some(BRING_IN), Some(folder)),
            Opens::Work => (Some("work"), None),
            Opens::Following(job) => return (Some(format!("following/{job}")), None),
            Opens::Names(job, count) => return (Some(format!("names/{job}-{count}")), None),
            Opens::Password(job) => return (Some(format!("password/{job}")), None),
            Opens::EmptyTrash => (Some("empty-trash"), None),
        };
        (task.map(str::to_owned), folder)
    }

    /// The icon of a line that asks it.
    #[must_use]
    pub fn icon(&self) -> &'static str {
        match self {
            Opens::Folder(_) | Opens::BySize(_) => "folder",
            Opens::Computer => "computer",
            Opens::Trash => "user-trash",
            Opens::Recent => "clock",
            Opens::BringIn(_) => "folder-pictures",
            Opens::Work | Opens::Following(_) | Opens::Names(..) => "folder-copy",
            Opens::Password(_) => "package-x-generic",
            Opens::EmptyTrash => "user-trash-full",
        }
    }
}

/// Whether the menus have a line for the task `task` of Atlas's launcher.
/// The others are for the desktop to start: with a window open or closed
/// the list has what a person wants of them.
#[must_use]
pub fn is_in_menus(task: &str) -> bool {
    matches!(task, "work" | "empty-trash")
}

/// Whether the task `task` of Atlas's launcher is about the folder that it is
/// started in. The search has none to give, so it leaves these out.
#[must_use]
pub fn is_about_a_folder(task: &str) -> bool {
    matches!(task, HERE | BY_SIZE | BRING_IN)
}

/// A folder as the list shows it.
#[derive(Clone, Debug, PartialEq)]
struct Folder {
    path: String,
    words: Text,
    icon: &'static str,
}

/// The folders of Atlas's list on the taskbar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folders {
    favorites: Vec<Folder>,
    recent: Vec<Folder>,
}

/// The files that have the folders of the person whose home folder is
/// `home`.
#[must_use]
pub fn kept_in(home: &Path) -> [PathBuf; 2] {
    [home.join(files::PERSONAL), home.join(lately::FILE)]
}

/// What the menus of the taskbar's buttons have of files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lists {
    /// Those of Atlas.
    pub folders: Folders,
    /// Those of the other apps.
    pub recent: RecentFiles,
}

impl Folders {
    /// Those of the person whose home folder is `home`: none that is gone,
    /// and none twice. It waits for the drives they are on.
    #[must_use]
    pub fn read(home: &Path) -> Folders {
        let Some(places) = home.to_str().map(Places::new) else { return Folders::default() };
        let (kept, _) = Files::read(Path::new(files::SYSTEM), Some(&home.join(files::PERSONAL)));
        let is_there = |path: &&str| Path::new(path).is_dir();
        let folder = |path: &str, words: Option<&String>| Folder {
            words: words.map_or_else(|| places.words(path), |own| Text::data(own)),
            icon: places.icon(path),
            path: path.to_owned(),
        };
        let favorites = kept.sidebar.favorites.iter();
        let favorites: Vec<Folder> = favorites
            .filter(|favorite| is_there(&favorite.path.as_str()))
            .map(|favorite| folder(&favorite.path, favorite.name.as_ref()))
            .take(FAVORITES_MOST)
            .collect();
        let lately = Lately::read(&places);
        let recent = lately.folders().filter(|path| favorites.iter().all(|its| its.path != *path));
        let recent = recent.filter(is_there).map(|path| folder(path, None)).take(RECENT_MOST);
        Folders { recent: recent.collect(), favorites }
    }
}

/// Atlas's list on the taskbar: the folders under their headings, and the
/// tasks.
#[must_use]
pub fn list(folders: &Folders) -> Vec<Entry> {
    let group = |id: &str, heading: Text, folders: &[Folder]| {
        let lines = folders.iter().map(|folder| {
            let action = Opens::Folder(PathBuf::from(&folder.path)).into();
            let line = line(&format!("task:{id}:{}", folder.path), folder.words.clone(), action);
            Line { icon: Some(Icon::Set(folder.icon)), ..line }.into()
        });
        let lines: Vec<Entry> = lines.collect();
        let heading = (!lines.is_empty()).then_some(Entry::Heading(heading));
        heading.into_iter().chain(lines)
    };
    let tasks = [
        line("task:work", t!("show-running-work"), Opens::Work.into()),
        line("task:empty-trash", t!("empty-the-trash"), Opens::EmptyTrash.into()),
    ];
    group("favorite", t!("pinned-folders"), &folders.favorites)
        .chain(group("recent", t!("recent-folders"), &folders.recent))
        .chain([Entry::Heading(t!("tasks"))])
        .chain(tasks.map(Entry::Line))
        .collect()
}

#[cfg(test)]
mod tests;
