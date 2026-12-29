// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the sidebar of a window knows: the folders of the home, which it
//! follows on the disk, those of each branch that is open, and how many
//! things are in the Trash.
//!
//! The favorites, the order and what is left out are the person's settings;
//! which groups are folded is the same in every window.

use std::collections::BTreeMap;
use std::sync::Arc;

use dukui::prelude::*;
use file_kit::drives::Drive;
use file_kit::list::{Folder, News, Phase};
use file_kit::order::Order;
use file_kit::places::{self, Where, phone_of};
use file_kit::search::Search;
use file_kit::views::View;
use file_work::join;
use file_work::places::EVERYONE;

use crate::commands::AtlasCommand;
use crate::common::Common;
use crate::kept::Kept;
use crate::pane::With;
use crate::window::Atlas;

/// A row of the sidebar.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Row {
    /// The heading of the favorites.
    Favorites,
    /// The person's home, over its folders.
    Home,
    /// This computer, over its drives.
    Computer,
    /// The Trash.
    Trash,
    /// The files that were opened lately.
    Recent,
    /// The favorite with this path.
    Favorite(Arc<str>),
    /// The search that is kept with this name.
    Search(Arc<str>),
    /// The folder with this path, in the home or beneath.
    Folder(Arc<str>),
    /// The drive with this device.
    Drive(Arc<str>),
    /// The phone or camera with this folder.
    Phone(Arc<str>),
    /// The folder for everybody here.
    Everyone,
    /// What others here share with the person.
    Shared,
    /// The network, over its places.
    Network,
    /// The place on another computer with this path.
    Place(Arc<str>),
}

/// What is said in the sidebar.
#[derive(Clone, Debug, PartialEq)]
pub enum OnSidebar {
    /// A reader of the folder with this path found something.
    News(String, News),
    /// A reader of the Trash did.
    TrashNews(News),
    /// A row was pressed, or Enter or Space opens it.
    Press(Row),
    /// The keyboard came to a row.
    Walk(Row),
    /// The keyboard came into the sidebar, or left it.
    Keyboard(bool),
    /// The favorites with these paths have no folder there.
    Gone(Vec<String>),
    /// A row was pressed with the middle button.
    Middle(Row),
    /// These rows show what is beneath them.
    Unfold(Keys<Row>),
    /// A row was moved, with the keys or by hand.
    Moved(Move<Row>),
    /// Something was dropped.
    Dropped(DropData),
    /// The place in use is to become a favorite.
    Add,
}

/// The sidebar of one window.
pub struct Sidebar {
    /// The folders whose folders show, by their paths: the home always, and
    /// each branch that is open.
    read: BTreeMap<String, Folder>,
    /// The Trash, for how many things are in it.
    trash: Option<Folder>,
    /// The row that the keyboard came to last.
    pub at: Option<Row>,
    /// Whether the sidebar has the keyboard.
    pub has_keyboard: bool,
    /// The paths of the favorites whose folder is not there.
    pub gone: Vec<String>,
}

impl Sidebar {
    /// One that knows nothing yet.
    #[must_use]
    pub fn new() -> Sidebar {
        Sidebar {
            read: BTreeMap::new(),
            trash: None,
            at: None,
            has_keyboard: false,
            gone: Vec::new(),
        }
    }

    /// Reads the home and the Trash, and follows them.
    pub fn wake(&mut self, with: With<'_>) {
        let home = with.common.places().home().to_owned();
        self.open(home, with);
        self.trash.get_or_insert_with(|| Folder::trash(with.common.docd().clone(), setup(with)));
    }

    fn open(&mut self, path: String, with: With<'_>) {
        self.read.entry(path).or_insert_with_key(|path| Folder::new(path, setup(with)));
    }

    /// Whether the folders beneath the one at `path` show.
    #[must_use]
    pub fn is_open(&self, path: &str) -> bool {
        self.read.contains_key(path)
    }

    /// Shows the folders beneath those with these paths, and beneath no
    /// others but the home.
    pub fn unfold(&mut self, paths: &[String], with: With<'_>) {
        let home = with.common.places().home();
        self.read.retain(|path, _| path == home || paths.contains(path));
        for path in paths {
            self.open(path.clone(), with);
        }
    }

    /// The paths of the folders whose branches are open.
    pub fn open_branches(&self) -> impl Iterator<Item = &str> {
        self.read.keys().map(String::as_str)
    }

    /// The folders in the one at `path`, by name: none while they are read.
    #[must_use]
    pub fn folders(&self, path: &str) -> Option<Vec<String>> {
        let rows = self.read.get(path)?;
        let keys = rows.keys();
        if *rows.phase() == Phase::Reading && keys.is_empty() {
            return None;
        }
        let folders = keys.iter().filter_map(|key| rows.get(key)).filter(|item| item.is_folder());
        Some(folders.map(|item| join(path, &item.name)).collect())
    }

    /// Whether the home was read to its end, so that a folder that comes
    /// from then on is a new one.
    #[must_use]
    pub fn knows(&self, home: &str) -> bool {
        self.read.get(home).is_some_and(|rows| *rows.phase() == Phase::Ready)
    }

    /// The rows of the Trash, once it was read.
    #[must_use]
    pub fn trash(&self) -> Option<&Folder> {
        self.trash.as_ref().filter(|trash| *trash.phase() == Phase::Ready)
    }

    /// How many things are in the Trash.
    #[must_use]
    pub fn in_trash(&self) -> usize {
        self.trash.as_ref().map_or(0, |trash| trash.keys().len())
    }

    /// The paths of what is in the Trash that is on `drive`.
    #[must_use]
    pub fn trash_on(&self, drive: &Drive) -> Vec<String> {
        let Some(trash) = &self.trash else { return Vec::new() };
        let items = trash.keys();
        let items = items.iter().filter_map(|key| trash.get(key));
        let there = items.filter(|item| {
            let on = item.trashed.as_ref().and_then(|trashed| trashed.drive.as_deref());
            on.is_some() && on == drive.path()
        });
        there.map(|item| item.key.to_string()).collect()
    }

    /// Takes in what a reader found.
    pub fn hear(&mut self, path: &str, news: News, cx: &mut Cx<Atlas>) {
        if let Some(rows) = self.read.get_mut(path) {
            rows.hear(news, cx);
        }
    }

    /// Takes in what the reader of the Trash found.
    pub fn hear_trash(&mut self, news: News, cx: &mut Cx<Atlas>) {
        if let Some(trash) = &mut self.trash {
            trash.hear(news, cx);
        }
    }

    /// What its readers find.
    pub fn news(&self) -> impl Iterator<Item = dukui::Subscription<AtlasCommand>> {
        let folders = self.read.iter().map(|(path, rows)| {
            let path = path.clone();
            rows.news(move |news| AtlasCommand::Sidebar(OnSidebar::News(path.clone(), news)))
        });
        let trash = self.trash.iter();
        let trash =
            trash.map(|rows| rows.news(|news| AtlasCommand::Sidebar(OnSidebar::TrashNews(news))));
        folders.chain(trash)
    }
}

/// How the sidebar reads a folder: by name, with nothing counted.
fn setup(with: With<'_>) -> file_kit::list::Setup {
    let view = View { order: Order::default(), ..with.common.view(&Where::Computer) };
    let mut setup = with.common.setup(&view, false, with.now);
    setup.sizes = false;
    setup
}

/// Whether the folder at `path` came to the home since the person looked
/// last.
#[must_use]
pub fn is_new(path: &str, common: &Common, kept: &Kept) -> bool {
    let is_home = file_work::split(path).is_some_and(|(above, _)| above == common.places().home());
    is_home && kept.known.as_ref().is_some_and(|known| !known.iter().any(|one| one == path))
}

/// The row that is the place `at`, among those that show.
#[must_use]
pub fn row_of(at: &Where, common: &Common) -> Option<Row> {
    let past;
    let path = match at {
        Where::Folder(path) | Where::Administrator(path) => path,
        Where::Earlier(was) => {
            past = was.now();
            &past
        }
        Where::Computer => return Some(Row::Computer),
        Where::Trash => return Some(Row::Trash),
        Where::Recent => return Some(Row::Recent),
        Where::Shared => return Some(Row::Shared),
        Where::Network => return Some(Row::Network),
        Where::Search(search) => {
            return common.kept_search(search).map(|kept| Row::Search(kept.name.as_str().into()));
        }
        // A press on the phone leads to its files.
        Where::Photos(_) => return None,
    };
    if path == common.places().home() {
        return Some(Row::Home);
    }
    if path == EVERYONE {
        return Some(Row::Everyone);
    }
    if common.others().place(path).is_some() {
        return Some(Row::Place(path.as_str().into()));
    }
    // A computer has no row of its own, and belongs under Network.
    if places::computer_of(path).is_some() {
        return Some(Row::Network);
    }
    let drive = common.drives().all().iter().find(|drive| drive.path() == Some(path));
    if let Some(drive) = drive {
        return Some(Row::Drive(drive.said.device.as_str().into()));
    }
    if phone_of(path) == Some(path) {
        return Some(Row::Phone(path.as_str().into()));
    }
    let is_favorite = common.files().sidebar.favorites.iter().any(|one| one.path == *path);
    let in_home = file_work::is_in(path, common.places().home());
    match (in_home, is_favorite) {
        (true, _) => Some(Row::Folder(path.as_str().into())),
        (false, true) => Some(Row::Favorite(path.as_str().into())),
        (false, false) => None,
    }
}

/// Where a press on `row` leads: nowhere for a heading, and for a drive
/// that is not open.
#[must_use]
pub fn place_of(row: &Row, common: &Common) -> Option<Where> {
    match row {
        Row::Favorites => None,
        Row::Home => Some(Where::Folder(common.places().home().to_owned())),
        Row::Computer => Some(Where::Computer),
        Row::Trash => Some(Where::Trash),
        Row::Recent => Some(Where::Recent),
        Row::Shared => Some(Where::Shared),
        Row::Network => Some(Where::Network),
        Row::Everyone => Some(Where::Folder(EVERYONE.to_owned())),
        Row::Favorite(path) | Row::Folder(path) | Row::Phone(path) | Row::Place(path) => {
            Some(Where::Folder(path.to_string()))
        }
        Row::Search(name) => {
            let kept = common.files().search.kept.iter().find(|kept| kept.name == **name)?;
            Some(Where::Search(Arc::new(Search::of_kept(kept, common.places().home()))))
        }
        Row::Drive(device) => {
            let path = common.drive(device)?.path()?.to_owned();
            Some(Where::Folder(path))
        }
    }
}

/// The name of a group in what is kept, for those that fold.
#[must_use]
pub fn group(row: &Row) -> Option<&'static str> {
    match row {
        Row::Favorites => Some("favorites"),
        Row::Home => Some("home"),
        Row::Computer => Some("computer"),
        Row::Network => Some("network"),
        _ => None,
    }
}

/// The words of the place `path` as a favorite.
#[must_use]
pub fn favorite_words(path: &str, common: &Common) -> Text {
    let favorites = &common.files().sidebar.favorites;
    let own = favorites.iter().find(|one| one.path == path).and_then(|one| one.name.clone());
    own.map_or_else(|| common.places().words(path), |own| Text::data(&own))
}
