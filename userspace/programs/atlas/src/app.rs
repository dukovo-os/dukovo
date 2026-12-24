// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program: one process with all the windows of a person, however often
//! `atlas` is started, and what it is started with.
//!
//! A folder on the command line opens there, and a file in its folder,
//! chosen. What is no folder has a link: `atlas:computer`, `atlas:trash`,
//! and `atlas:work` for the window with the work under way.

use std::path::Path;

use dukui::prelude::*;
use file_kit::places::{Places, Where};
use file_work::split;

use crate::commands::AtlasCommand;
use crate::common::Common;
use crate::kept::Kept;
use crate::pane::Left;
use crate::paths;
use crate::window::Atlas;
use crate::work_window::WorkWindow;

/// Atlas's name among the apps.
const ID: &str = "org.dukovo.atlas";
/// The scheme of the links to the places that are no folders.
const SCHEME: &str = "atlas";

/// Runs Atlas until its last window is closed.
///
/// # Errors
///
/// When there is no desktop to open a window on.
pub fn launch() -> dukui::Result {
    App::new(ID)
        .model_with(|| Common::new(Places::new(home()), sysapi::process::uid()))
        .stored::<Kept>()
        .window(|| Atlas::first().window())
        .on_open(AtlasCommand::Came)
        .launch()
}

/// The person's home, or the top of the main disk for somebody without one.
fn home() -> String {
    std::env::home_dir()
        .and_then(|home| home.into_os_string().into_string().ok())
        .unwrap_or_else(|| "/".into())
}

/// Something to open, as it was asked for from outside.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// A place, which is to be as this says.
    Place(Where, Left),
    /// The window with the work under way.
    Work,
}

/// What `opened` asks for. It looks at the disk.
#[must_use]
pub fn asked(opened: &Opened) -> Vec<Asked> {
    let files = opened.files().iter().filter_map(paths::of).map(|path| {
        let (place, coming) = to_show(path);
        Asked::Place(place, coming)
    });
    let links = opened.links().iter().filter_map(|link| match link.as_str().split_once(':')? {
        (SCHEME, "computer") => Some(Asked::Place(Where::Computer, Left::default())),
        (SCHEME, "trash") => Some(Asked::Place(Where::Trash, Left::default())),
        (SCHEME, "work") => Some(Asked::Work),
        _ => None,
    });
    files.chain(links).collect()
}

/// Where what is at `path` is shown: a folder opens, and anything else is
/// chosen in the folder it is in.
fn to_show(path: String) -> (Where, Left) {
    if !Path::new(&path).is_dir()
        && let Some((above, name)) = split(&path).filter(|(_, name)| !name.is_empty())
    {
        return (Where::Folder(above.to_owned()), Left::on(name.into()));
    }
    (Where::Folder(path), Left::default())
}

impl Atlas {
    /// The first window, or another one that was asked for by nothing but
    /// Atlas's name.
    fn first() -> Atlas {
        let place = Shared::<Common>::of_app().get().first_place();
        let mut atlas = Atlas::at(place, Left::default());
        // What it was started with comes with the first request to open.
        atlas.awaits = std::env::args_os().len() > 1;
        atlas
    }

    /// Somebody asked from outside for `opened`: looks at what it is, apart
    /// from the window, since a drive may be slow.
    pub(crate) fn came(&mut self, opened: Opened, cx: &mut Cx<Atlas>) {
        cx.spawn_blocking(move || asked(&opened), AtlasCommand::Show);
    }

    /// Opens what was asked for from outside.
    pub(crate) fn show_asked(&mut self, all: Vec<Asked>, cx: &mut Cx<Atlas>) {
        let mut places = Vec::new();
        for asked in all {
            match asked {
                Asked::Place(place, coming) => places.push((place, coming)),
                Asked::Work => {
                    cx.open_window(WorkWindow::window(self.common.clone()));
                }
            }
        }
        let mut places = places.into_iter();
        if std::mem::take(&mut self.awaits)
            && let Some((place, coming)) = places.next()
        {
            // The window that was made for it shows it, and nothing beside.
            self.start_at(place, coming, cx);
        }
        self.open_places(places, cx);
    }
}

#[cfg(test)]
mod tests {
    use file_kit::places::Where;

    use super::to_show;
    use crate::pane::Left;
    use crate::scratch::Scratch;

    #[test]
    fn a_folder_opens_and_a_file_is_chosen_in_its_folder() {
        let scratch = Scratch::new();
        scratch.write("notes/a.txt", "a");
        let notes = Where::Folder(scratch.path("notes"));
        assert_eq!(to_show(scratch.path("notes")), (notes.clone(), Left::default()));
        assert_eq!(to_show(scratch.path("notes/a.txt")), (notes, Left::on("a.txt".into())));
        assert_eq!(to_show("/".into()), (Where::Folder("/".into()), Left::default()));
    }
}
