// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program: one process with all the windows of a person, however often
//! `atlas` is started, and what it is started with.
//!
//! A folder on the command line opens there, and a file in its folder,
//! chosen. What is no folder has a link, with a window of its own: Home, This
//! computer, the Trash, the Trash with the question whether to empty it, the
//! work under way, and the sheet that connects to another computer
//! (`atlas://home`, `atlas://computer`, `atlas://trash`,
//! `atlas://empty-trash`, `atlas://work`, `atlas://connect`). With
//! `atlas://by-size` the folders named beside it open with the largest first,
//! and with `atlas://bring-in` the photos of the phones they are on are brought
//! in. With `atlas://preview` the files named beside it open in one window of
//! the preview: that is the system's own launcher for pictures, texts and
//! archives (launchers(5)).
//!
//! `atlas://search?WORDS` opens the search for what was typed in the Super
//! menu. Four more links are for the desktop, which has work done on files
//! too: the work in a window that closes with it (`atlas://following/JOB`), the
//! questions about names that are taken (`atlas://names/JOB-COUNT`) and for
//! the password of an archive (`atlas://password/JOB`), and a line of a menu
//! ([`asked`]).

use std::path::Path;
use std::sync::Arc;

use dukui::Url;
use dukui::prelude::*;
use file_kit::paste::path_of;
use file_kit::places::{Places, Where, phone_of};
use file_kit::search::Search;
use file_work::split;

use crate::address::path;
use crate::clients::Files;
use crate::commands::{AtlasCommand, OnTab};
use crate::common::Common;
use crate::halves::Halves;
use crate::kept::Kept;
use crate::pane::{Left, Pane};
use crate::pictured::Pictured;
use crate::questions::Question;
use crate::window::Atlas;
use crate::work_window::{WorkWindow, clashes, locked};
use crate::{asked, choosing};

/// Atlas's name among the apps.
const ID: &str = "org.dukovo.atlas";
/// The link that has folders open with the largest first.
const BY_SIZE: &str = "by-size";
/// The link that brings in photos from the phones that folders are on.
const BRING_IN: &str = "bring-in";
/// The link that has files open in the preview.
const PREVIEW: &str = "preview";

/// Runs Atlas until its last window is closed, and longer while a drive is
/// being ejected or an AI client has work done: what comes of that is still
/// to be told.
///
/// # Errors
///
/// When there is no desktop to open a window on.
pub fn launch() -> dukui::Result {
    app(|| Common::new(Places::new(home()), sysapi::process::uid())).launch()
}

/// Atlas, with what `common` makes for all its windows to share.
pub fn app(common: impl FnOnce() -> Common + 'static) -> App {
    App::new(ID)
        .model_with(common)
        .model_with(|| Pictured::new(Shared::of_app()))
        .model_with(|| Files::new(Shared::of_app()))
        .stored::<Kept>()
        .restores::<Atlas>()
        .window(|| Atlas::first().window())
        .opens_links(|link| Atlas::of_link(link).map(Atlas::window))
        .opens_links(|link| Atlas::asked(link).map(Atlas::window))
        .opens_links(asked::properties)
        .opens_links(asked::preview)
        .opens_links(|link| {
            let common = Shared::<Common>::of_app();
            match own(link)? {
                "work" => Some(WorkWindow::by_hand(common)),
                "following" => {
                    let job = link.path().trim_start_matches('/').parse().ok()?;
                    Some(WorkWindow::window(common, job))
                }
                _ => None,
            }
        })
        .opens_links(|link| {
            let names = (own(link)? == "names").then(|| link.path().trim_start_matches('/'))?;
            let (job, count) = names.split_once('-')?;
            let common = Shared::<Common>::of_app();
            let docd = common.get().docd().clone();
            Some(clashes::window(common, docd, job.parse().ok()?, count.parse().ok()?))
        })
        .opens_links(|link| {
            let job = (own(link)? == "password").then(|| link.path().trim_start_matches('/'))?;
            let common = Shared::<Common>::of_app();
            let docd = common.get().docd().clone();
            Some(locked::window(common, docd, job.parse().ok()?))
        })
        .opens_links(|link| (own(link)? == choosing::LINK).then(|| choosing::of_link(link))?)
        .opens_together(|opened| {
            let is_asked = opened.links().iter().any(|link| own(link) == Some(PREVIEW));
            let paths = || opened.files().iter().filter_map(path_of).collect::<Vec<_>>();
            is_asked.then(|| asked::preview_of(&paths()))?
        })
        .on_open(AtlasCommand::Came)
        .stays_while(Files::has_work)
}

/// What `link` names, if it is one of Atlas's own.
fn own(link: &Url) -> Option<&str> {
    (link.scheme() == path::OWN).then(|| link.host())
}

/// The home of the person who runs this, or the top of the main disk for somebody without one.
#[must_use]
pub fn home() -> String {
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
    let files = opened.files().iter().filter_map(path_of).map(show);
    let folders = opened.links().iter().filter_map(asked::in_folder);
    Asked {
        places: files.chain(folders).collect(),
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
        let name = own(link)?;
        if name == "empty-trash" {
            let question = Some(Question::Empty { drive: None, there: None });
            return Some(Atlas { question, ..at(Where::Trash) });
        }
        if name == "connect" {
            let mut atlas = at(Where::Network);
            atlas.connect();
            return Some(atlas);
        }
        let common = Shared::<Common>::of_app();
        let common = common.get();
        if let Some(typed) = file_kit::asked::of_search(link.as_str()) {
            // Everywhere, as it was looked for where it was typed.
            let mut search = Search::begun_at(&Where::Computer, common.places());
            search.typed = typed;
            return Some(at(Where::Search(Arc::new(search))));
        }
        path::own(name, common.places().home()).map(at)
    }

    /// Opens what was asked for from outside. What this window has open already
    /// shows in the tab it has: the window came to the front for it.
    pub(crate) fn show_asked(&mut self, asked: Asked, cx: &mut Cx<Atlas>) {
        let mut begins = asked.is_new;
        let mut others = Vec::new();
        for (place, coming) in asked.places {
            if !begins && !asked.by_size && self.shows_again(&place, &coming, cx) {
                continue;
            }
            let pane = Pane::at(place, coming, &self.common.get());
            let halves = Halves::of(if asked.by_size { pane.by_size() } else { pane });
            if std::mem::take(&mut begins) {
                // The window that was opened for it shows it, and nothing beside.
                self.begin_with(halves, cx);
            } else {
                others.push(halves);
            }
        }
        self.open_as_set(others.into_iter(), cx);
    }

    /// Shows the tab that is at `place`, as `coming` says. Returns whether
    /// there is one.
    fn shows_again(&mut self, place: &Where, coming: &Left, cx: &mut Cx<Atlas>) -> bool {
        let tab = self.tabs.iter().find(|tab| tab.holds.used().place() == place).map(|tab| tab.id);
        let Some(tab) = tab else { return false };
        self.on_tab(tab, OnTab::Show, cx);
        self.use_goes(place.clone(), coming.clone(), cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use dukui::access::Role;
    use dukui::testing::TestApp;
    use file_kit::places::Where;

    use super::{Asked, app, to_bring_in, to_show};
    use crate::commands::AtlasCommand;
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
    fn a_folder_that_is_open_already_shows_where_it_is() {
        let scratch = Scratch::new();
        scratch.write("notes/a.txt", "a");
        scratch.folder("letters");
        let common = scratch.common();
        let mut app = TestApp::new(app(move || common));
        app.settle();
        let asks = |app: &mut TestApp, path: &str| {
            let places = vec![to_show(scratch.path(path))];
            app.run(AtlasCommand::Show(Asked { places, by_size: false, is_new: false }));
            app.settle();
        };
        app.run(AtlasCommand::Show(Asked {
            places: vec![to_show(scratch.path("notes"))],
            by_size: false,
            is_new: true,
        }));
        app.settle();
        asks(&mut app, "letters");
        app.expect(Role::Tab, "letters");
        app.expect_none(Role::Row, "a.txt");
        asks(&mut app, "notes/a.txt");
        assert!(app.find(Role::Row, "a.txt").is_selected());
        // There would be two to find if it had opened once more.
        assert!(app.find(Role::Tab, "notes").is_selected());
        assert_eq!(app.windows(), 1);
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
