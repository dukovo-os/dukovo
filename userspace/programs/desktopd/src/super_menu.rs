// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Super menu: what it shows ([`model`]), how large it is ([`size`])
//! and what its keys and its search do ([`Menu`]).
//!
//! The menu has three areas that Tab goes round: the search field, the
//! panel with the apps, and the column of places. A view draws
//! [`Menu::rows`] of each and marks [`Menu::chosen`]; a press calls
//! [`Menu::press`].

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::path::PathBuf;

use dukui::{Text, t};
use file_kit::places::Places;
use settings_file::desktop::{SYSTEM_PLACES, SuperMenu as Settings};
use window_protocols::shell::How;

use crate::apps::Apps;
use crate::files::{ATLAS, COMPUTER, Opens};
use crate::search::{Action, Hit, Kind, Results, Target};
use crate::session::Ask;
use crate::text::Language;
use crate::usage::Usage;

/// The most tiles that a row of "Pinned" has.
pub const COLUMNS: usize = 5;

/// The most columns that "Recent" and "All apps" have.
pub const LIST_COLUMNS: usize = 2;

/// The rows of "Pinned" that show without scrolling.
pub const PINNED_ROWS: usize = 3;

/// The most apps and files in "Recent": two rows.
const RECENT_MOST: usize = 2 * LIST_COLUMNS;

/// How many files show beside other results, and where nothing else was
/// found.
const FILES_BESIDE: usize = 3;
const FILES_ALONE: usize = 5;

/// The most rows of search results, several screens of them.
const RESULTS_MOST: usize = 64;

/// The most pages and rows of Settings beside what else is found. The button
/// "Settings" over the results shows the rest.
const SETTINGS_BESIDE: usize = 5;

/// The size of the whole menu.
const WIDTH: u32 = 718;
const HEIGHT: u32 = 478;
/// The room that is kept free around it: it stands just above the taskbar.
pub const MARGIN: u32 = 2;
/// The width of the work area below which the places are a row of icons.
const NARROW_BELOW: u32 = 734;
/// The height of the work area below which the menu takes all of it.
const LOW_BELOW: u32 = 500;
/// The width of the column of places, with what is between it and the
/// panel.
pub const PLACES: u32 = 168;
/// What is left and right of the panel's content: the frame's edges and
/// the panel's own.
const BESIDE: u32 = 40;
/// The least width of a tile, and of a column of a list.
const TILE: u32 = 96;
const LISTED: u32 = 210;
/// The least width of the content in which a result shows large beside the
/// others.
const LARGE: u32 = 460;

/// How large the menu is, and what it has room for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// Whether the places are a row of icons above the search field.
    pub narrow: bool,
    /// How many tiles a row of "Pinned" has, up to [`COLUMNS`].
    pub columns: usize,
    /// How many columns "Recent" and "All apps" have, up to
    /// [`LIST_COLUMNS`].
    pub list_columns: usize,
    /// Whether the chosen result shows large beside the others, with what
    /// can be done with it.
    pub large: bool,
}

/// The size of the menu on a work area of `width` by `height`, which it is
/// never larger than.
#[must_use]
pub fn size(width: u32, height: u32) -> Size {
    let narrow = width < NARROW_BELOW;
    let least = width.saturating_sub(2 * MARGIN).min(WIDTH);
    let content = least.saturating_sub(BESIDE + if narrow { 0 } else { PLACES });
    let columns = |wide: u32, most: usize| ((content / wide) as usize).clamp(1, most);
    let high = height.saturating_sub(2 * MARGIN);
    Size {
        width: least,
        height: if height < LOW_BELOW { high } else { HEIGHT },
        narrow,
        columns: columns(TILE, COLUMNS),
        list_columns: columns(LISTED, LIST_COLUMNS),
        large: content >= LARGE,
    }
}

/// Who is signed in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    /// Their name.
    pub name: String,
    /// Their picture's file, if they have one.
    pub picture: Option<PathBuf>,
}

/// A place of the left column.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// A folder, which Atlas shows.
    Folder {
        /// The word for it in `super_menu.places`: one of the system's, or
        /// its path.
        word: String,
        /// Its whole path.
        path: String,
    },
    /// The drives and phones of this computer, which Atlas shows.
    Computer,
    /// Settings.
    Settings,
    /// The manual.
    Help,
    /// The Run box.
    Run,
}

impl Place {
    /// The place that `super_menu.places` names `word`, of the person whose
    /// folders are `folders`.
    fn of(word: &str, folders: &Places) -> Option<Place> {
        Some(match word {
            "computer" => Place::Computer,
            "settings" => Place::Settings,
            "help" => Place::Help,
            "run" => Place::Run,
            _ => {
                let path =
                    if word.starts_with('/') { word.to_owned() } else { folders.of_word(word)? };
                Place::Folder { word: word.to_owned(), path }
            }
        })
    }

    /// The word for it in `super_menu.places`.
    #[must_use]
    pub fn word(&self) -> &str {
        match self {
            Place::Folder { word, .. } => word,
            Place::Computer => "computer",
            Place::Settings => "settings",
            Place::Help => "help",
            Place::Run => "run",
        }
    }

    /// What it is called, to the person whose folders are `folders`.
    #[must_use]
    pub fn name(&self, folders: &Places) -> Text {
        match self {
            Place::Folder { path, .. } => folders.words_in_list(path),
            Place::Computer => file_kit::places::computer(),
            Place::Settings => t!("settings"),
            Place::Help => t!("help"),
            Place::Run => t!("run"),
        }
    }

    /// The launcher that opens it, for one that a launcher opens.
    #[must_use]
    pub fn launcher(&self) -> Option<&'static str> {
        match self {
            Place::Folder { .. } | Place::Computer => Some(ATLAS),
            Place::Settings => Some("settings"),
            Place::Help => Some("help"),
            Place::Run => None,
        }
    }

    /// Whether it is of one kind with `other`: a folder, this computer, or
    /// a part of the desktop. The column has a gap between two kinds.
    #[must_use]
    pub fn is_akin(&self, other: &Place) -> bool {
        let kind = |place: &Place| match place {
            Place::Folder { .. } => 0,
            Place::Computer => 1,
            Place::Settings | Place::Help | Place::Run => 2,
        };
        kind(self) == kind(other)
    }

    /// What Enter with `key` on it does. Atlas never runs as the
    /// administrator, whatever is held.
    fn outcome(&self, key: Key) -> Outcome {
        match self {
            Place::Folder { path, .. } => Outcome::Files(Opens::Folder(path.into())),
            Place::Computer => open(ATLAS, Some(COMPUTER), Key::Enter),
            Place::Settings | Place::Help | Place::Run => {
                self.launcher().map_or(Outcome::Run, |app| open(app, None, key))
            }
        }
    }
}

/// An app as the panel shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    /// Its launcher's ID, by which its icon is found too.
    pub app: String,
    /// Its name.
    pub name: String,
    /// Whether it is marked "New".
    pub new: bool,
    /// When it was last started, in seconds since 1970.
    pub last: Option<u64>,
}

/// Something in "Recent".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Used {
    /// An app that was open.
    App(Tile),
    /// A file that was opened or saved.
    File(UsedFile),
}

/// A file that was used last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsedFile {
    /// Its path.
    pub path: String,
    /// When that was, in seconds since 1970.
    pub at: u64,
}

/// The apps of one letter in "All apps".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// The letter, or "#".
    pub letter: char,
    /// Its apps, in order.
    pub apps: Vec<Tile>,
}

/// What the menu shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Model {
    /// The person, unless their name and picture are hidden.
    pub person: Option<Person>,
    /// The places that something can open.
    pub places: Vec<Place>,
    /// "Pinned", unless the person hides it.
    pub pinned: Option<Vec<Tile>>,
    /// "Recent", unless the person hides it, the last used first.
    pub recent: Option<Vec<Used>>,
    /// "All apps"; the letters to jump by are its sections'.
    pub all: Vec<Section>,
    /// Whether there is a button that goes to "All apps".
    pub all_button: bool,
    /// Whether the panel is the list of apps itself, as it is with "Pinned"
    /// and "Recent" hidden.
    pub list_only: bool,
    /// What the power button does.
    pub power: Option<Ask>,
    /// The apps that can be started as the administrator.
    pub elevates: BTreeSet<String>,
}

impl Model {
    /// The app `id`, wherever the menu has it.
    #[must_use]
    pub fn tile(&self, id: &str) -> Option<&Tile> {
        let listed = self.all.iter().flat_map(|section| &section.apps);
        let recent = self.recent.iter().flatten().filter_map(|used| match used {
            Used::App(tile) => Some(tile),
            Used::File(_) => None,
        });
        let pinned = self.pinned.iter().flatten().chain(recent);
        pinned.chain(listed).find(|tile| tile.app == id)
    }

    /// Whether "Recent" has files, of which Atlas has more.
    #[must_use]
    pub fn has_recent_files(&self) -> bool {
        self.recent.iter().flatten().any(|used| matches!(used, Used::File(_)))
    }
}

/// What [`model`] is made of.
#[derive(Clone, Debug)]
pub struct Inputs<'a> {
    /// Every app.
    pub apps: &'a Apps,
    /// The person's starts.
    pub usage: &'a Usage,
    /// The files that they used, the last first.
    pub files: Vec<UsedFile>,
    /// `super_menu` of desktop.json.
    pub settings: &'a Settings,
    /// The person.
    pub person: &'a Person,
    /// Their folders.
    pub folders: &'a Places,
    /// Their language.
    pub language: &'a Language,
    /// Whether they can run a program as the administrator.
    pub administrator: bool,
    /// Seconds since 1970.
    pub now: u64,
}

/// What the menu shows.
#[must_use]
pub fn model(inputs: Inputs<'_>) -> Model {
    let Inputs { apps, usage, files, settings, person, folders, language, administrator, now } =
        inputs;
    let tile = |id: &str| {
        apps.get(id).map(|app| Tile {
            app: id.to_owned(),
            name: app.launcher.name.clone(),
            new: usage.is_new(id, now),
            last: usage.last(id),
        })
    };
    let pinned = settings.pinned.iter().filter_map(|id| tile(id)).collect();
    let started = usage.recent(usize::MAX).into_iter().filter_map(tile).take(RECENT_MOST);
    let files = files.into_iter().take(RECENT_MOST).map(Used::File);
    let mut recent: Vec<Used> = started.map(Used::App).chain(files).collect();
    // The apps keep the order that they were started in within a second.
    recent.sort_by_key(|used| {
        Reverse(match used {
            Used::App(tile) => tile.last.unwrap_or(0),
            Used::File(file) => file.at,
        })
    });
    recent.truncate(RECENT_MOST);
    let mut all: Vec<Section> = Vec::new();
    for tile in apps.listed().filter_map(|app| tile(&app.launcher.id)) {
        let letter = language.heading(&tile.name);
        // A language can order a letter apart from the one it folds to.
        match all.iter_mut().find(|section| section.letter == letter) {
            Some(section) => section.apps.push(tile),
            None => all.push(Section { letter, apps: vec![tile] }),
        }
    }
    let list_only = !settings.show_pinned && !settings.show_recent;
    Model {
        person: settings.show_person.then(|| person.clone()),
        places: settings
            .places
            .shown(&SYSTEM_PLACES)
            .iter()
            .filter_map(|word| Place::of(word, folders))
            .filter(|place| place.launcher().is_none_or(|id| apps.get(id).is_some()))
            .collect(),
        pinned: settings.show_pinned.then_some(pinned),
        recent: settings.show_recent.then_some(recent),
        all,
        all_button: settings.show_all && !list_only,
        list_only,
        power: Some(settings.power_button.into()),
        // Only a program of the system's runs as the administrator.
        elevates: apps
            .all()
            .filter(|app| administrator && app.systems)
            .map(|app| app.launcher.id.clone())
            .collect(),
    }
}

/// What stands over the first of the search results of one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heading {
    /// The best match.
    Best,
    /// Apps and their tasks.
    Apps,
    /// Open windows.
    Windows,
    /// Files and folders.
    Files,
    /// Pages of Settings.
    Settings,
    /// What the session does.
    Actions,
}

impl Heading {
    /// What it is called.
    #[must_use]
    pub fn name(self) -> Text {
        match self {
            Heading::Best => t!("best-match"),
            Heading::Apps => t!("apps"),
            Heading::Windows => t!("open-windows"),
            Heading::Files => t!("files"),
            Heading::Settings => t!("settings"),
            Heading::Actions => t!("actions"),
        }
    }

    /// The same in capitals, as it shows.
    #[must_use]
    pub fn capitals(self) -> Text {
        match self {
            Heading::Best => t!("best-match-heading"),
            Heading::Apps => t!("apps-heading"),
            Heading::Windows => t!("open-windows-heading"),
            Heading::Files => t!("files-heading"),
            Heading::Settings => t!("settings-heading"),
            Heading::Actions => t!("actions-heading"),
        }
    }
}

/// A row of search results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What was found.
    pub hit: Hit,
    /// The heading above it, on the first of its group.
    pub heading: Option<Heading>,
    /// Whether it is the best match, which shows larger.
    pub best: bool,
}

/// A group of results, which the person can ask to see alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// Apps and their tasks.
    Apps,
    /// Open windows.
    Windows,
    /// Files and folders.
    Files,
    /// Pages of Settings.
    Settings,
    /// What the session does.
    Actions,
}

impl Group {
    const ALL: [Group; 5] =
        [Group::Apps, Group::Windows, Group::Files, Group::Settings, Group::Actions];

    /// The group `hit` is in; a sum is in none.
    fn of(hit: &Hit) -> Option<Group> {
        match hit.target {
            Target::App(_) | Target::Task { .. } => Some(Group::Apps),
            Target::Window(_) => Some(Group::Windows),
            Target::Action(_) => Some(Group::Actions),
            Target::File(_) | Target::AllFiles(_) => Some(Group::Files),
            Target::Setting(_) => Some(Group::Settings),
            Target::Sum(_) | Target::Run(_) => None,
        }
    }

    /// What it is called.
    #[must_use]
    pub fn name(self) -> Text {
        match self {
            Group::Apps => t!("apps"),
            Group::Windows => t!("windows"),
            Group::Files => t!("files"),
            Group::Settings => t!("settings"),
            Group::Actions => t!("actions"),
        }
    }
}

/// The groups that have results, if there is more than one.
fn groups_of(results: &Results) -> Vec<Group> {
    let Results { best, apps, windows, actions, files, settings, .. } = results;
    let listed = apps.iter().chain(windows).chain(files).chain(settings).chain(actions);
    let hits: Vec<&Hit> = best.iter().chain(listed).collect();
    let has = |group: &Group| hits.iter().any(|hit| Group::of(hit) == Some(*group));
    let groups: Vec<Group> = Group::ALL.into_iter().filter(has).collect();
    if groups.len() > 1 { groups } else { Vec::new() }
}

/// The rows of `results`: the sum, the best match, and each group, or only
/// what is in the group `only`.
fn result_rows(results: &Results, only: Option<Group>) -> Vec<Row> {
    let Results { sum, best, apps, windows, files, all_files, settings, actions } = results;
    let mut others = best.iter().chain(sum).chain(apps).chain(windows).chain(settings);
    let is_other = |hit: &Hit| Group::of(hit) != Some(Group::Files);
    let most = match only {
        Some(Group::Files) => usize::MAX,
        _ if others.any(is_other) || !actions.is_empty() => FILES_BESIDE,
        _ => FILES_ALONE,
    };
    // With one group there is no button that shows it alone.
    let of_settings = match only {
        None if !groups_of(results).is_empty() => SETTINGS_BESIDE,
        _ => usize::MAX,
    };
    let files: Vec<&Hit> = files.iter().take(most).chain(all_files).collect();
    let groups: [(Option<Heading>, Vec<&Hit>); 7] = [
        (None, sum.iter().collect()),
        (Some(Heading::Best), best.iter().collect()),
        (Some(Heading::Apps), apps.iter().collect()),
        (Some(Heading::Windows), windows.iter().collect()),
        (Some(Heading::Files), files),
        (Some(Heading::Settings), settings.iter().take(of_settings).collect()),
        (Some(Heading::Actions), actions.iter().collect()),
    ];
    let shown = |hit: &&Hit| only.is_none() || Group::of(hit) == only;
    groups
        .into_iter()
        .flat_map(|(heading, hits)| {
            hits.into_iter().filter(shown).enumerate().map(move |(at, hit)| Row {
                hit: hit.clone(),
                heading: heading.filter(|_| at == 0),
                best: heading == Some(Heading::Best),
            })
        })
        .take(RESULTS_MOST)
        .collect()
}

/// What the panel shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// "Pinned" and "Recent".
    #[default]
    Home,
    /// "All apps".
    All,
    /// The results of what is typed.
    Search,
    /// What is known of one app, as the best match of a search shows it.
    Details(String),
}

/// An area that can have the keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Area {
    /// The search field.
    #[default]
    Field,
    /// The panel.
    Panel,
    /// What can be done with the app that the panel shows large.
    Actions,
    /// The groups of the results.
    Groups,
    /// The column of places, with the name, Lock and the power button.
    Places,
}

/// Something in the menu that can be chosen.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    /// The button to "All apps".
    AllApps,
    /// The button back.
    Back,
    /// An app, by its launcher's ID.
    App(String),
    /// An app in "Recent", likewise.
    Recent(String),
    /// A file in "Recent", by its path.
    RecentFile(String),
    /// The button to more files that were used lately.
    MoreRecent,
    /// A row of the search's results, by its number.
    Result(usize),
    /// What can be done with the app that shows large, by its number.
    Act(usize),
    /// A group of the results, or all of them.
    Group(Option<Group>),
    /// The person's name, which opens the account's menu.
    Name,
    /// A place.
    Place(Place),
    /// Lock.
    Lock,
    /// The power button.
    Power,
    /// Its arrow.
    PowerMenu,
}

/// A key the menu acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Up.
    Up,
    /// Down.
    Down,
    /// Left.
    Left,
    /// Right.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// Enter.
    Enter,
    /// Ctrl and Enter: a window more, which is what Enter opens too.
    CtrlEnter,
    /// Ctrl, Shift and Enter: as the administrator.
    CtrlShiftEnter,
    /// Tab.
    Tab,
    /// Shift and Tab.
    ShiftTab,
    /// Escape.
    Escape,
}

/// What came of a key or a press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The key is the search field's.
    Pass,
    /// What the menu shows or has chosen changed, or nothing did.
    Moved,
    /// Close the menu.
    Close,
    /// Start an app, or a task of it.
    Open {
        /// The launcher's ID.
        app: String,
        /// The task's ID.
        task: Option<String>,
        /// As whom.
        how: How,
    },
    /// Have Atlas open this.
    Files(Opens),
    /// Open the file or folder at this path.
    File(String),
    /// Have Atlas show every file that this finds.
    AllFiles(String),
    /// Show a window.
    Show(u64),
    /// Do what is number so many of what [`Menu::set_actions`] counted.
    Act(usize),
    /// Turn the dark theme on or off.
    DarkTheme,
    /// Turn do not disturb on or off.
    DoNotDisturb,
    /// Open the Run box.
    Run,
    /// Start this line as the Run box does.
    RunLine(String),
    /// Open this page of Settings.
    Settings(String),
    /// Copy a sum's result.
    Copy(String),
    /// Ask the session.
    Session(Ask),
    /// Open the account's menu.
    AccountMenu,
    /// Open the power button's menu.
    PowerMenu,
}

/// The menu while it is open.
#[derive(Debug, Default)]
pub struct Menu {
    model: Model,
    size: Size,
    view: View,
    /// The view that "App details" was opened from.
    before: View,
    area: Area,
    /// The place of the chosen item in its area, counted through the rows.
    at: usize,
    /// The column that Up and Down keep to.
    column: usize,
    query: String,
    found: Results,
    only: Option<Group>,
    results: Vec<Row>,
    /// The result that is chosen while another area has the keyboard.
    result: usize,
    /// How much can be done with the app that shows large.
    actions: usize,
    /// The rows that Page Up and Page Down go.
    page: usize,
}

impl Menu {
    /// The menu as it opens: at the top, with an empty field.
    #[must_use]
    pub fn open(model: Model, size: Size) -> Menu {
        Menu { model, size, page: PINNED_ROWS, ..Menu::default() }
    }

    /// Its size.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }

    /// What it shows.
    #[must_use]
    pub fn model(&self) -> &Model {
        &self.model
    }

    /// What the panel shows.
    #[must_use]
    pub fn view(&self) -> &View {
        &self.view
    }

    /// The area with the keyboard.
    #[must_use]
    pub fn area(&self) -> Area {
        self.area
    }

    /// What is typed.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The results of what is typed.
    #[must_use]
    pub fn results(&self) -> &[Row] {
        &self.results
    }

    /// The groups that have results, if there is more than one.
    #[must_use]
    pub fn groups(&self) -> Vec<Group> {
        groups_of(&self.found)
    }

    /// The group that shows alone, if one does.
    #[must_use]
    pub fn only(&self) -> Option<Group> {
        self.only
    }

    /// The number of the result that is chosen, which shows large.
    #[must_use]
    pub fn result(&self) -> Option<usize> {
        let at = if self.area == Area::Field { self.at } else { self.result };
        (self.view == View::Search && at < self.results.len()).then_some(at)
    }

    /// Says how much can be done with the app that shows large: the one of
    /// [`Menu::result`], or of "App details".
    pub fn set_actions(&mut self, count: usize) {
        self.actions = count;
        if self.area == Area::Actions && self.at >= count {
            self.back_to_field();
        }
    }

    /// Says how many rows of the panel show, for Page Up and Page Down.
    pub fn set_page(&mut self, rows: usize) {
        self.page = rows.max(1);
    }

    /// The items of `area`, row by row, as they lie.
    #[must_use]
    pub fn rows(&self, area: Area) -> Vec<Vec<Item>> {
        match area {
            Area::Field => Vec::new(),
            Area::Panel => self.panel(),
            Area::Actions => {
                let shows = matches!(self.view, View::Search | View::Details(_));
                let count = if shows { self.actions } else { 0 };
                (0..count).map(|at| vec![Item::Act(at)]).collect()
            }
            Area::Groups => {
                let groups: Vec<Item> =
                    self.groups().into_iter().map(|group| Item::Group(Some(group))).collect();
                if groups.is_empty() {
                    return Vec::new();
                }
                vec![[Item::Group(None)].into_iter().chain(groups).collect()]
            }
            Area::Places => self.places(),
        }
    }

    fn panel(&self) -> Vec<Vec<Item>> {
        let Size { columns, list_columns, .. } = self.size;
        let apps = |tiles: &[Tile], columns: usize, item: fn(String) -> Item| {
            let items: Vec<Item> = tiles.iter().map(|t| item(t.app.clone())).collect();
            items.chunks(columns.max(1)).map(<[Item]>::to_vec).collect::<Vec<_>>()
        };
        let all = || self.model.all.iter().flat_map(|s| apps(&s.apps, list_columns, Item::App));
        match &self.view {
            View::Home if self.model.list_only => all().collect(),
            View::Home => {
                let button = self.model.all_button.then(|| vec![Item::AllApps]);
                let pinned = self.model.pinned.iter().flat_map(|t| apps(t, columns, Item::App));
                let recent = self.model.recent.iter().flatten().map(|used| match used {
                    Used::App(tile) => Item::Recent(tile.app.clone()),
                    Used::File(file) => Item::RecentFile(file.path.clone()),
                });
                let recent: Vec<Item> = recent.collect();
                let recent = recent.chunks(list_columns.max(1)).map(<[Item]>::to_vec);
                let more = self.model.has_recent_files().then(|| vec![Item::MoreRecent]);
                button.into_iter().chain(pinned).chain(more).chain(recent).collect()
            }
            View::All => [vec![Item::Back]].into_iter().chain(all()).collect(),
            View::Search => (0..self.results.len()).map(|at| vec![Item::Result(at)]).collect(),
            View::Details(_) => vec![vec![Item::Back]],
        }
    }

    fn places(&self) -> Vec<Vec<Item>> {
        let places = self.model.places.iter().cloned().map(Item::Place);
        let power = self.model.power.map(|_| [Item::Power, Item::PowerMenu]);
        let leave = [Item::Lock].into_iter().chain(power.into_iter().flatten()).collect();
        let name = self.model.person.as_ref().map(|_| Item::Name);
        let mut rows: Vec<Vec<Item>> = if self.size.narrow {
            vec![name.into_iter().chain(places).collect()]
        } else {
            name.into_iter().chain(places).map(|item| vec![item]).collect()
        };
        rows.retain(|row| !row.is_empty());
        rows.push(leave);
        rows
    }

    /// The chosen item. While something is typed and the field has the
    /// keyboard, it is the row that Enter opens.
    #[must_use]
    pub fn chosen(&self) -> Option<Item> {
        let area = match self.area {
            Area::Field if self.view == View::Search => Area::Panel,
            area => area,
        };
        self.rows(area).into_iter().flatten().nth(self.at)
    }

    fn go(&mut self, view: View) {
        self.view = view;
        self.area = Area::Field;
        self.at = 0;
        self.column = 0;
    }

    /// Takes what the field has, `query`, and what was found for it. An
    /// empty query goes back to the top.
    pub fn typed(&mut self, query: &str, results: &Results) {
        query.clone_into(&mut self.query);
        self.only = None;
        if query.is_empty() {
            self.forget();
            self.go(View::Home);
        } else {
            self.found = results.clone();
            self.results = result_rows(results, None);
            self.offer_run();
            self.go(View::Search);
        }
    }

    /// Where nothing is found, offers what is typed as a command.
    fn offer_run(&mut self) {
        let line = &self.query;
        if !self.results.is_empty() || !crate::run::may_be_run(line) {
            return;
        }
        let target = Target::Run(line.clone());
        let hit = Hit { target, name: line.clone(), kind: Kind::Start, matched: Vec::new() };
        self.results.push(Row { hit, heading: None, best: false });
    }

    /// Whether the search found anything, a command that is only offered
    /// aside.
    pub fn finds_anything(&self) -> bool {
        self.results.iter().any(|row| !matches!(row.hit.target, Target::Run(_)))
    }

    /// Forgets what was typed and found.
    fn forget(&mut self) {
        self.query.clear();
        self.found = Results::default();
        self.results.clear();
    }

    /// Gives the keyboard back to the field, and to the result it was on.
    fn back_to_field(&mut self) {
        self.area = Area::Field;
        self.at = if self.view == View::Search { self.result } else { 0 };
        self.column = 0;
    }

    /// Shows only the results in `group`, or all of them. The keyboard
    /// stays on the groups if it is there.
    fn show_only(&mut self, group: Option<Group>) {
        self.only = group;
        self.results = result_rows(&self.found, group);
        self.result = 0;
        if self.area != Area::Groups {
            self.back_to_field();
        }
    }

    /// Leaves "App details" for what showed before, as when its app went.
    pub fn leave_details(&mut self) {
        if matches!(self.view, View::Details(_)) {
            self.back();
        }
    }

    /// Goes to "All apps".
    pub fn show_all(&mut self) {
        self.go(View::All);
    }

    /// Shows what is known of the app `id`.
    pub fn details(&mut self, id: &str) {
        if !matches!(self.view, View::Details(_)) {
            self.before = self.view.clone();
        }
        self.go(View::Details(id.to_owned()));
    }

    /// Chooses the first app under `letter` in "All apps".
    pub fn jump(&mut self, letter: char) {
        let Some(section) = self.model.all.iter().find(|s| s.letter == letter) else { return };
        let Some(tile) = section.apps.first() else { return };
        let first = Item::App(tile.app.clone());
        if !self.model.list_only {
            self.view = View::All;
        }
        if let Some(at) = self.panel().into_iter().flatten().position(|item| item == first) {
            self.area = Area::Panel;
            self.at = at;
            self.column = 0;
        }
    }

    /// Takes the results with the files that were found for what is typed.
    /// The first row stays the chosen one until the person chooses another:
    /// they come with the letter that was typed.
    pub fn files_came(&mut self, results: &Results) {
        let is_first = self.area == Area::Field && self.at == 0;
        self.refresh(self.model.clone(), self.size, results);
        if is_first && self.view == View::Search {
            self.at = 0;
            self.result = 0;
        }
    }

    /// Takes what is made anew: what the menu shows, its size, and what
    /// was found for what is typed. What was chosen stays chosen, if it is
    /// still there.
    pub fn refresh(&mut self, model: Model, size: Size, results: &Results) {
        let chosen = self.chosen();
        let result = self.result().map(|at| self.results[at].hit.target.clone());
        self.model = model;
        self.size = size;
        if self.view == View::Search {
            self.found = results.clone();
            self.results = result_rows(results, self.only);
            self.offer_run();
            let still = |row: &Row| Some(&row.hit.target) == result.as_ref();
            let found = self.results.iter().position(still);
            self.result = found.unwrap_or(0);
            // What could be done with one that went is not done with another.
            if result.is_some() && found.is_none() && self.area == Area::Actions {
                self.back_to_field();
            }
            if self.area == Area::Field {
                self.at = self.result;
                return;
            }
        }
        let area = if self.area == Area::Field { Area::Panel } else { self.area };
        let items: Vec<Item> = self.rows(area).into_iter().flatten().collect();
        self.at = chosen
            .and_then(|chosen| items.iter().position(|item| *item == chosen))
            .unwrap_or_else(|| self.at.min(items.len().saturating_sub(1)));
        if items.is_empty() {
            self.area = Area::Field;
        }
    }

    /// What a press on `item` does, or Enter with `key` on it.
    fn activate(&mut self, item: &Item, key: Key) -> Outcome {
        let came = self.outcome(item, key);
        match &came {
            Outcome::Open { app, how: How::Administrator, .. }
                if !self.model.elevates.contains(app) =>
            {
                Outcome::Moved
            }
            _ => came,
        }
    }

    fn outcome(&mut self, item: &Item, key: Key) -> Outcome {
        match item {
            Item::AllApps => self.show_all(),
            Item::Back => return self.back(),
            Item::App(app) | Item::Recent(app) => return open(app, None, key),
            Item::Result(at) => {
                return self.results.get(*at).map_or(Outcome::Moved, |row| hit(&row.hit, key));
            }
            Item::RecentFile(path) => return Outcome::File(path.clone()),
            Item::MoreRecent => return Outcome::Files(Opens::Recent),
            Item::Name => return Outcome::AccountMenu,
            Item::Act(at) => return Outcome::Act(*at),
            Item::Group(group) => self.show_only(*group),
            Item::Place(place) => return place.outcome(key),
            Item::Lock => return Outcome::Session(Ask::Lock),
            Item::Power => return self.model.power.map_or(Outcome::Moved, Outcome::Session),
            Item::PowerMenu => return Outcome::PowerMenu,
        }
        Outcome::Moved
    }

    /// A press on `item` with the pointer, which does what Enter does with
    /// what is held: `key`.
    pub fn press(&mut self, item: &Item, key: Key) -> Outcome {
        self.activate(item, key)
    }

    /// One step back: from "App details" and "All apps" and the results,
    /// and at the top, out.
    fn back(&mut self) -> Outcome {
        match self.view {
            View::Details(_) => {
                let before = std::mem::take(&mut self.before);
                self.go(before);
            }
            View::Search => {
                self.forget();
                self.go(View::Home);
            }
            View::All => self.go(View::Home),
            View::Home => return Outcome::Close,
        }
        Outcome::Moved
    }

    /// Gives the keyboard to the next area that has something, or with
    /// `back` the one before.
    fn tab(&mut self, back: bool) {
        // The results are the field's to go through.
        let order: &[Area] = if self.view == View::Search {
            &[Area::Field, Area::Actions, Area::Places, Area::Groups]
        } else {
            &[Area::Field, Area::Panel, Area::Actions, Area::Places]
        };
        if self.area == Area::Field {
            self.result = self.at;
        }
        let here = order.iter().position(|&area| area == self.area).unwrap_or(0);
        let step = if back { order.len() - 1 } else { 1 };
        let next = (1..=order.len())
            .map(|n| order[(here + n * step) % order.len()])
            .find(|&area| area == Area::Field || !self.rows(area).is_empty());
        match next {
            Some(area) if area != Area::Field => {
                self.area = area;
                self.at = 0;
                self.column = 0;
            }
            _ => self.back_to_field(),
        }
    }

    /// Chooses the row `row` of `rows`, keeping to the column.
    fn choose_row(&mut self, rows: &[Vec<Item>], row: usize) {
        let before: usize = rows[..row].iter().map(Vec::len).sum();
        self.at = before + self.column.min(rows[row].len() - 1);
    }

    /// Moves the chosen item among the rows of `area`.
    fn step(&mut self, area: Area, key: Key) {
        let rows = self.rows(area);
        let count: usize = rows.iter().map(Vec::len).sum();
        if count == 0 {
            return;
        }
        let at = self.at.min(count - 1);
        let mut before = 0;
        let row = rows.iter().position(|row| {
            let here = at < before + row.len();
            if !here {
                before += row.len();
            }
            here
        });
        let row = row.unwrap_or(0);
        let last = rows.len() - 1;
        match key {
            Key::Up => self.choose_row(&rows, row.saturating_sub(1)),
            Key::Down => self.choose_row(&rows, (row + 1).min(last)),
            Key::PageUp => self.choose_row(&rows, row.saturating_sub(self.page)),
            Key::PageDown => self.choose_row(&rows, row.saturating_add(self.page).min(last)),
            _ => {
                self.at = match key {
                    Key::Left => at.saturating_sub(1),
                    Key::Right => (at + 1).min(count - 1),
                    Key::Home => 0,
                    _ => count - 1,
                };
                let mut left = self.at;
                for row in &rows {
                    if left < row.len() {
                        break;
                    }
                    left -= row.len();
                }
                self.column = left;
            }
        }
    }

    /// A key that moves, while the field has the keyboard: it goes through
    /// the results, or leaves the field for the panel, or is the field's.
    fn in_field(&mut self, key: Key) -> Outcome {
        let searching = self.view == View::Search;
        match key {
            Key::Up | Key::Down | Key::PageUp | Key::PageDown if searching => {
                self.step(Area::Panel, key);
            }
            Key::Down if !self.panel().is_empty() => {
                self.area = Area::Panel;
                self.at = 0;
                self.column = 0;
            }
            _ => return Outcome::Pass,
        }
        Outcome::Moved
    }

    /// What `key` does.
    pub fn key(&mut self, key: Key) -> Outcome {
        match key {
            Key::Escape => return self.back(),
            Key::Tab => self.tab(false),
            Key::ShiftTab => self.tab(true),
            Key::Enter | Key::CtrlEnter | Key::CtrlShiftEnter => {
                if self.area == Area::Field && self.view != View::Search {
                    return Outcome::Pass;
                }
                return self.chosen().map_or(Outcome::Moved, |item| self.activate(&item, key));
            }
            _ if self.area == Area::Field => return self.in_field(key),
            // Up from the first row goes back to the field.
            Key::Up
                if self.area != Area::Places
                    && self.rows(self.area).first().is_some_and(|row| self.at < row.len()) =>
            {
                self.back_to_field();
            }
            _ => self.step(self.area, key),
        }
        Outcome::Moved
    }
}

/// What Enter with `key` does on the app `app` or its task.
fn open(app: &str, task: Option<&str>, key: Key) -> Outcome {
    let how = if key == Key::CtrlShiftEnter { How::Administrator } else { How::Person };
    Outcome::Open { app: app.to_owned(), task: task.map(str::to_owned), how }
}

/// What Enter with `key` does on a result.
fn hit(hit: &Hit, key: Key) -> Outcome {
    match &hit.target {
        Target::App(app) => open(app, None, key),
        Target::Task { app, task } => open(app, Some(task), key),
        Target::Window(window) => Outcome::Show(*window),
        Target::Sum(value) => Outcome::Copy(value.clone()),
        Target::Setting(page) => Outcome::Settings(page.clone()),
        Target::File(path) => Outcome::File(path.clone()),
        Target::AllFiles(typed) => Outcome::AllFiles(typed.clone()),
        Target::Action(Action::Run) => Outcome::Run,
        Target::Action(Action::DoNotDisturb) => Outcome::DoNotDisturb,
        Target::Run(line) => Outcome::RunLine(line.clone()),
        // The one action left that is not the session's is the dark theme.
        Target::Action(action) => Ask::of(*action).map_or(Outcome::DarkTheme, Outcome::Session),
    }
}

#[cfg(test)]
mod tests;
