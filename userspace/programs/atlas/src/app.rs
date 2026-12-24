// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program: one process with all the windows of a person, however often
//! `atlas` is started, and what it is started with.
//!
//! A folder on the command line opens there, and a file in its folder,
//! chosen. What is no folder has a link, with a window of its own: Home, This
//! computer, the Trash, the Trash with the question whether to empty it, and
//! the work under way (`atlas://home`, `atlas://computer`, `atlas://trash`,
//! `atlas://empty-trash`, `atlas://work`). With `atlas://by-size` the folders
//! named beside it open with the largest first, and with `atlas://bring-in`
//! the photos of the phones they are on are brought in.

use std::path::Path;

use dukui::Url;
use dukui::prelude::*;
use file_kit::places::{Places, Where, phone_of};
use file_work::split;

use crate::commands::AtlasCommand;
use crate::common::Common;
use crate::halves::Halves;
use crate::kept::Kept;
use crate::pane::{Left, Pane};
use crate::paths;
use crate::questions::Question;
use crate::window::Atlas;
use crate::work_window::WorkWindow;

/// Atlas's name among the apps.
const ID: &str = "org.dukovo.atlas";
/// The scheme of Atlas's own links.
const SCHEME: &str = "atlas";
/// The link that has folders open with the largest first.
const BY_SIZE: &str = "by-size";
/// The link that brings in photos from the phones that folders are on.
const BRING_IN: &str = "bring-in";

/// Runs Atlas until its last window is closed, and longer while a drive is
/// being ejected: what comes of that is still to be told.
///
/// # Errors
///
/// When there is no desktop to open a window on.
pub fn launch() -> dukui::Result {
    App::new(ID)
        .model_with(|| Common::new(Places::new(home()), sysapi::process::uid()))
        .stored::<Kept>()
        .window(|| Atlas::first().window())
        .opens_links(|link| Atlas::of_link(link).map(Atlas::window))
        .opens_links(|link| {
            (own(link)? == "work").then(|| WorkWindow::by_hand(Shared::<Common>::of_app()))
        })
        .on_open(AtlasCommand::Came)
        .stays_while(|common: &Common| common.asking().any_eject())
        .launch()
}

/// What `link` names, if it is one of Atlas's own.
fn own(link: &Url) -> Option<&str> {
    (link.scheme() == SCHEME).then(|| link.host())
}

/// The person's home, or the top of the main disk for somebody without one.
fn home() -> String {
    std::env::home_dir()
        .and_then(|home| home.into_os_string().into_string().ok())
        .unwrap_or_else(|| "/".into())
}

/// What was asked for from outside.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    /// The places to open, each to be as said beside it.
    places: Vec<(Where, Left)>,
    /// Whether they show with the largest first.
    by_size: bool,
    /// Whether the window that hears of it was opened for it.
    is_new: bool,
}

/// What `opened` asks for. It looks at the disk.
#[must_use]
pub fn asked(opened: &Opened) -> Asked {
    let has = |name| opened.links().iter().any(|link| own(link) == Some(name));
    let show = if has(BRING_IN) { to_bring_in } else { to_show };
    Asked {
        places: opened.files().iter().filter_map(paths::of).map(show).collect(),
        by_size: has(BY_SIZE),
        is_new: opened.has_new_window(),
    }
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

/// The page that brings in the photos of the phone that `path` is on. What
/// is on none is shown.
fn to_bring_in(path: String) -> (Where, Left) {
    match phone_of(&path) {
        Some(phone) => (Where::Photos(phone.to_owned()), Left::default()),
        None => to_show(path),
    }
}

/// Somebody asked from outside for `opened`: looks at what it is, apart from
/// the window, since a drive may be slow.
pub(crate) fn came(opened: Opened, cx: &mut Cx<Atlas>) {
    cx.spawn_blocking(move || asked(&opened), AtlasCommand::Show);
}

impl Atlas {
    /// The window that Atlas's name alone opens.
    fn first() -> Atlas {
        Atlas::at(Shared::<Common>::of_app().get().first_place(), Left::default())
    }

    /// The window of the place that `link` names, if it names one.
    fn of_link(link: &Url) -> Option<Atlas> {
        let at = |place| Atlas::at(place, Left::default());
        Some(match own(link)? {
            "home" => {
                let home = Shared::<Common>::of_app().get().places().home().to_owned();
                at(Where::Folder(home))
            }
            "computer" => at(Where::Computer),
            "trash" => at(Where::Trash),
            "empty-trash" => {
                let question = Some(Question::Empty { drive: None, there: None });
                Atlas { question, ..at(Where::Trash) }
            }
            _ => return None,
        })
    }

    /// Opens what was asked for from outside.
    pub(crate) fn show_asked(&mut self, asked: Asked, cx: &mut Cx<Atlas>) {
        let common = self.common.clone();
        let panes = asked.places.into_iter().map(|(place, coming)| {
            let pane = Pane::at(place, coming, &common.get());
            Halves::of(if asked.by_size { pane.by_size() } else { pane })
        });
        let mut panes = panes.peekable();
        if let Some(first) = panes.next_if(|_| asked.is_new) {
            // The window that was opened for it shows it, and nothing beside.
            self.begin_with(first, cx);
        }
        self.open_as_set(panes, cx);
    }
}

#[cfg(test)]
mod tests {
    use file_kit::places::Where;

    use super::{to_bring_in, to_show};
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

    #[test]
    fn photos_are_brought_in_from_a_phone_and_from_nothing_else() {
        let photos = Where::Photos("/phones/Pixel 9".into());
        let from = |path: &str| to_bring_in(path.into()).0;
        assert_eq!(from("/phones/Pixel 9"), photos);
        assert_eq!(from("/phones/Pixel 9/Card/DCIM"), photos);
        assert_eq!(from("/"), Where::Folder("/".into()));
    }
}
