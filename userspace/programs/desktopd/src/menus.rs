// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The right-press menus of the Super button, the Super menu, the taskbar
//! and the desktop ([`desktop`]), as lists of lines that one component
//! draws, each line with what it asks to be done.
//!
//! A line that cannot be done is left out: what a fixed key, an app that is
//! not there or the person's [`Rules`] do not allow has no line. One that
//! only waits for a window to be there is dimmed instead. Lines that open a
//! page of Settings are there where Settings is. An app that runs from its
//! developer's folder has lines of its own: it was never installed, so there
//! is nothing to uninstall.
//!
//! The person takes lines out of the menus of the Super button, of an app,
//! of the taskbar and of the empty desktop with "Edit this menu", the last
//! line of each (`menus.hidden` of desktop.json(5)). [`MenuName`] is the one
//! table of those menus and their lines: a word of the file that it does not
//! have hides nothing.

pub mod desktop;

use std::path::PathBuf;
use std::{iter, mem};

use desktop_keys::Table;
use dukui::{Text, t};
use notifications::{Does, Group, Notification, Show, Switch};
use settings_file::desktop::{Desktop, desktop_word};
use uninstall::bundle_of;
use window_protocols::shell::{How, Layout, ScreenId};

pub use desktop::IconsAct;

use crate::apps::{App, Apps};
use crate::files::recent::{self, FileAct};
use crate::files::{self, ATLAS, COMPUTER, Lists, Opens};
use crate::pictures::Own;
use crate::preferences::{Bar, Part, Pins};
use crate::quick::Tile;
use crate::session::Ask;
use crate::startup::APPS_MOST;
use crate::super_menu::Place;
use crate::taskbar::Button;

/// The icon of a line for which an administrator is asked.
const SHIELD: &str = "shield";

/// The terminal's launcher.
pub const TERMINAL: &str = "terminal";

/// The most tasks of an app that a menu has.
const TASKS_MOST: usize = 8;

/// The ID of a system program's task that it runs as the administrator.
const ADMINISTRATOR: &str = "administrator";

/// The word in `menus.hidden` for all of an app's own tasks, which differ
/// from app to app.
const TASKS: &str = "tasks";

/// The word of an app's recent files, which come and go together.
const RECENT: &str = "recent";

/// A menu that the person can edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuName {
    /// The menu of the Super button, and of Super+X.
    SuperButton,
    /// The menu of an app, wherever it stands.
    App,
    /// The menu of an empty part of the taskbar.
    Taskbar,
    /// The menu of the empty desktop.
    Desktop,
}

impl MenuName {
    /// Every menu that can be edited.
    pub const ALL: [MenuName; 4] =
        [MenuName::SuperButton, MenuName::App, MenuName::Taskbar, MenuName::Desktop];

    /// The word for it in `menus.hidden`.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            MenuName::SuperButton => "super-button",
            MenuName::App => "app",
            MenuName::Taskbar => "taskbar",
            MenuName::Desktop => "desktop",
        }
    }

    /// The words in `menus.hidden` for every line of it that can be taken
    /// out.
    #[must_use]
    pub fn lines(self) -> &'static [&'static str] {
        match self {
            MenuName::SuperButton => &[
                "apps",
                "power-options",
                "logs",
                "network",
                "disks",
                "terminal",
                "terminal-administrator",
                "settings",
                "super-menu-settings",
                "search",
                "run",
                "leave",
                "desktop",
            ],
            MenuName::App => &[
                "open",
                "new-window",
                "run-as-administrator",
                RECENT,
                TASKS,
                "pin-menu",
                "pin-taskbar",
                "on-desktop",
                "start-at-sign-in",
                "details",
                "show-folder",
                "uninstall",
                "change",
                "remove",
                "close",
            ],
            MenuName::Taskbar => {
                &["every-window", "desktop", "arrange", "locked", "hide", "icons", "settings"]
            }
            MenuName::Desktop => &[
                "view",
                "sort",
                "new",
                "paste",
                "undo",
                "terminal",
                "atlas",
                "wallpaper",
                "display",
                "settings",
            ],
        }
    }
}

/// A line of a menu as "Edit this menu" lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct EditLine {
    /// Its word in `menus.hidden`.
    pub word: String,
    /// What it is called.
    pub words: Text,
}

/// The word in `menus.hidden` for `line`.
fn word_of(line: &Line) -> &str {
    match line.id.split_once(':') {
        Some(("task", _)) => TASKS,
        Some(("recent", _)) => RECENT,
        _ => &line.id,
    }
}

/// What the person's account may do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// Whether they are an administrator, whom elevate(8) lets run a
    /// program as one.
    pub administrator: bool,
    /// Whether they may remove apps, which a guest may not.
    pub uninstall: bool,
    /// Whether there is a Settings program to open a page of.
    pub settings: bool,
    /// Whether a system update waits that they may restart into.
    pub update: bool,
}

/// What is done with the desktops of a screen, each named by its place in
/// the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAct {
    /// Go to one, from its own menu.
    Go(u32),
    /// Go to one, from the list of them by name.
    Show(u32),
    /// Type its name, from its own menu.
    Name(u32),
    /// Type the name of the one that shows, from the list, where F2 does not
    /// reach it.
    NameShown(u32),
    /// Put one at another place of the row.
    Move(u32, u32),
    /// Close one, from its own menu.
    Close(u32),
    /// Close the one that shows, from the list, where Delete does not reach
    /// it.
    CloseShown(u32),
    /// Have one more.
    New,
    /// Open the overview.
    EveryDesktop,
}

/// What a line asks to be done.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Start an app, or one of its tasks.
    Start {
        /// The launcher's ID.
        app: String,
        /// The task's ID, if it is a task's line.
        task: Option<String>,
        /// As whom.
        how: How,
    },
    /// Pin an app.
    Pin(Pins, String),
    /// Take an app's pin out.
    Unpin(Pins, String),
    /// Show what is known of an app, in the Super menu.
    Details(String),
    /// Ask whether to remove an app.
    Uninstall(String),
    /// Remove a launcher of the person's own.
    Remove(String),
    /// Have an app start at a sign-in, or no longer.
    Startup(String, bool),
    /// Open the Run box.
    Run,
    /// Ask before the computer restarts into the update that waits.
    UpdateAndRestart,
    /// Start a line in the Run box, which says what becomes of it.
    RunLine {
        /// The line, as it was typed.
        line: String,
        /// Whether in a terminal that stays.
        terminal: bool,
    },
    /// Open this page of Settings.
    Settings(String),
    /// Show this window.
    Raise(u64),
    /// Close these windows.
    Close(Vec<u64>),
    /// Take an app out of "Recent".
    Forget(String),
    /// Empty "Recent".
    ClearRecent,
    /// Show or hide a part of the Super menu.
    Show(Part, bool),
    /// Take this place out of the Super menu.
    RemovePlace(String),
    /// Edit this menu, which has these lines when none is taken out.
    Edit(MenuName, Vec<EditLine>),
    /// Change the taskbar.
    Bar(Bar),
    /// Copy the date and the time.
    CopyTime,
    /// Open the Super menu at "All apps".
    AllApps,
    /// Open the Super menu to search.
    Search,
    /// Show the desktop.
    Desktop,
    /// Show every window side by side.
    EveryWindow,
    /// Lay the windows of a screen into a layout, or with none put them
    /// back.
    Arrange(ScreenId, Option<Layout>),
    /// Something of the desktops of a screen.
    Row(ScreenId, RowAct),
    /// Ask the session.
    Session(Ask),
    /// Something of the icons on the desktop.
    Icons(IconsAct),
    /// Open Atlas.
    Files(Opens),
    /// Something of a file that was used last.
    File(FileAct),
    /// Something to do with the file at this path, which the Super menu
    /// shows.
    Found(file_kit::menus::Does, String),
    /// Open the terminal in this folder.
    Terminal(PathBuf),
    /// Ask notifyd.
    Notes(NoteAsk),
}

/// What a line of a menu asks of notifyd.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteAsk {
    /// What a press on the button of this ID asks, of the notification with
    /// this number.
    Press(u64, String),
    /// How an app's notifications show.
    Show(Group, Show),
    /// Do not disturb.
    Quiet(Switch),
    /// Be done with this one.
    Remove(u64),
    /// Be done with these.
    Clear(Vec<u64>),
    /// Be done with all.
    ClearAll,
}

impl From<Opens> for Action {
    fn from(opens: Opens) -> Action {
        Action::Files(opens)
    }
}

impl From<FileAct> for Action {
    fn from(act: FileAct) -> Action {
        Action::File(act)
    }
}

/// The icon of a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Icon {
    /// One of the system's set, by its name.
    Set(&'static str),
    /// The own icon of the app with this launcher.
    App(String),
    /// One of the desktop's own.
    Own(Own),
}

impl Action {
    /// The icon of a line that asks it.
    fn icon(&self) -> Option<Icon> {
        Some(Icon::Set(match self {
            Action::Start { task: None, .. } => "folder-open",
            Action::Pin(..) | Action::Unpin(..) => "pin",
            Action::Details(_) => "dialog-information",
            Action::Uninstall(_) => "edit-delete",
            Action::Close(_)
            | Action::Forget(_)
            | Action::File(FileAct::Forget(_))
            | Action::Remove(_)
            | Action::RemovePlace(_)
            | Action::Notes(NoteAsk::Remove(_))
            | Action::Row(_, RowAct::Close(_) | RowAct::CloseShown(_)) => "list-remove",
            Action::Edit(..) | Action::Row(_, RowAct::Name(_) | RowAct::NameShown(_)) => {
                "edit-rename"
            }
            Action::Settings(_) => "preferences-system",
            Action::AllApps | Action::EveryWindow => "view-grid",
            Action::Search => "edit-find",
            Action::Desktop => "user-desktop",
            Action::CopyTime => "edit-copy",
            Action::Arrange(_, None) => "edit-undo",
            Action::Row(_, RowAct::Go(_)) => "folder-open",
            Action::Session(Ask::Lock) => "lock",
            Action::Session(Ask::SwitchUser) => "system-users",
            Action::Terminal(_) => "utilities-terminal",
            // A task has its app's icon, or the wrench alone, which would
            // not be made out on one so small.
            Action::Start { app, task: Some(_), .. } => {
                return Some(if launchers::is_developed(app) {
                    Icon::Set(app_icon::WRENCH)
                } else {
                    Icon::App(app.clone())
                });
            }
            Action::Icons(act) => return act.icon().map(Icon::Set),
            Action::Files(opens) => opens.icon(),
            Action::Raise(_)
            | Action::ClearRecent
            | Action::Run
            | Action::RunLine { .. }
            | Action::UpdateAndRestart
            | Action::Startup(..)
            | Action::Show(..)
            | Action::Bar(_)
            | Action::Arrange(..)
            | Action::Row(..)
            | Action::Session(_)
            // A file's line has the icon of its kind.
            | Action::File(FileAct::Open(..))
            | Action::Found(..)
            | Action::Notes(_) => return None,
        }))
    }

    /// Open Settings, on the page used last.
    #[must_use]
    pub fn settings() -> Action {
        Action::Start { app: SETTINGS.into(), task: None, how: How::Person }
    }

    /// The row of the desktop's keys that asks it from anywhere.
    fn row(&self) -> Option<&'static str> {
        match self {
            Action::Search => Some("search"),
            Action::Run => Some("run"),
            Action::Desktop => Some("clear"),
            Action::EveryWindow => Some("spread"),
            Action::Row(_, RowAct::EveryDesktop) => Some("overview"),
            Action::Session(Ask::Lock) => Some("lock"),
            asks => (*asks == Action::settings()).then_some("settings"),
        }
    }

    /// The key that asks it of what the menu is of, which the panel takes.
    fn key_here(&self) -> Option<&'static str> {
        match self {
            Action::Row(_, RowAct::Go(_)) => Some("Enter"),
            Action::Row(_, RowAct::Name(_)) => Some("F2"),
            Action::Row(_, RowAct::Close(_)) | Action::Notes(NoteAsk::Remove(_)) => Some("Delete"),
            Action::Icons(act) => act.key(),
            _ => None,
        }
    }
}

/// A line of a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// What it is known by, whatever its words.
    pub id: String,
    /// Its words.
    pub words: Text,
    /// Whether it shows but cannot be chosen.
    pub dimmed: bool,
    /// Whether it is ticked, for a line that can be.
    pub ticked: Option<bool>,
    /// Its icon: the shield where an administrator is asked.
    pub icon: Option<Icon>,
    /// The keys that do the same: where the menu is, or from anywhere once
    /// [`keyed`] has put them in.
    pub keys: Option<String>,
    /// The app that added it, as people call it, which shows beside its words.
    pub app: Option<Text>,
    /// What it asks; none for one that opens a submenu.
    pub action: Option<Action>,
    /// The lines below it, or those of a menu of its own for one that asks
    /// something: a right press on it opens that.
    pub submenu: Vec<Entry>,
}

/// An entry of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A line.
    Line(Line),
    /// One of a few lines of which one holds, and whether it is this one.
    Choice(bool, Line),
    /// What the lines below it are about.
    Heading(Text),
    /// A rule between two groups.
    Separator,
}

impl Entry {
    fn line(&self) -> Option<&Line> {
        match self {
            Entry::Line(line) | Entry::Choice(_, line) => Some(line),
            Entry::Heading(_) | Entry::Separator => None,
        }
    }
}

impl From<Line> for Entry {
    fn from(line: Line) -> Entry {
        Entry::Line(line)
    }
}

pub(crate) fn line(id: &str, words: Text, action: Action) -> Line {
    Line {
        id: id.to_owned(),
        words,
        dimmed: false,
        ticked: None,
        icon: action.icon(),
        keys: action.key_here().map(str::to_owned),
        app: None,
        action: Some(action),
        submenu: Vec::new(),
    }
}

/// The menu `name` of `groups`, without the lines that the person took
/// out, and with "Edit this menu" last where the list of those is not
/// fixed. A menu that has no line at all has none.
fn edited<E: Into<Entry>>(name: MenuName, groups: Vec<Vec<E>>, desktop: &Desktop) -> Vec<Entry> {
    let entries = |group: Vec<E>| group.into_iter().map(Into::into).collect();
    let groups: Vec<Vec<Entry>> = groups.into_iter().map(entries).collect();
    let mut all: Vec<EditLine> = Vec::new();
    for line in groups.iter().flatten().filter_map(Entry::line) {
        let word = word_of(line);
        if !all.iter().any(|its| its.word == word) {
            let words = match word {
                RECENT => t!("recent-files"),
                TASKS => t!("own-tasks"),
                _ => line.words.clone(),
            };
            all.push(EditLine { word: word.to_owned(), words });
        }
    }
    if all.is_empty() {
        return Vec::new();
    }
    let hidden = desktop.hidden_lines.get(name.word());
    let shows = |line: &Line| {
        let word = word_of(line);
        !name.lines().contains(&word)
            || hidden.is_none_or(|hidden| !hidden.iter().any(|its| its == word))
    };
    let edit = (!desktop.is_fixed("menus.hidden"))
        .then(|| line("edit-menu", t!("edit-menu"), Action::Edit(name, all)));
    let shown = groups.into_iter().map(|mut group| {
        group.retain(|entry| entry.line().is_none_or(shows));
        // A heading goes with the last line below it.
        let is_heading = |entry: Option<&Entry>| matches!(entry, None | Some(Entry::Heading(_)));
        let is_bare = |at: usize| is_heading(group.get(at)) && is_heading(group.get(at + 1));
        let bare: Vec<bool> = (0..group.len()).map(is_bare).collect();
        let kept = group.into_iter().zip(bare).filter(|(_, bare)| !bare);
        kept.map(|(entry, _)| entry).collect::<Vec<_>>()
    });
    joined(shown.chain(iter::once(edit.map(Entry::Line).into_iter().collect())))
}

/// The groups that have an entry, with a separator between two.
fn joined<E: Into<Entry>>(groups: impl IntoIterator<Item = Vec<E>>) -> Vec<Entry> {
    let mut menu = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !menu.is_empty() {
            menu.push(Entry::Separator);
        }
        menu.extend(group.into_iter().map(Into::into));
    }
    menu
}

/// `menu` with the keys of the desktop's that do what a line does, as
/// `table` has them.
#[must_use]
pub fn keyed(mut menu: Vec<Entry>, table: &Table) -> Vec<Entry> {
    for entry in &mut menu {
        let Entry::Line(line) = entry else { continue };
        if let Some(row) = line.action.as_ref().and_then(Action::row) {
            line.keys = table.shown(row);
        }
        line.submenu = keyed(mem::take(&mut line.submenu), table);
    }
    menu
}

fn start(app: &App, how: How) -> Action {
    Action::Start { app: app.launcher.id.clone(), task: None, how }
}

fn administrator_line(app: &App, rules: Rules) -> Option<Line> {
    // Only a program of the system's, or a command of the person's own, runs
    // as the administrator. Atlas never does: it asks for each job that needs
    // one.
    let may = rules.administrator && app.elevates() && app.launcher.id != ATLAS;
    let action = start(app, How::Administrator);
    let mut run = line("run-as-administrator", t!("run-as-administrator"), action);
    run.icon = Some(Icon::Set(SHIELD));
    may.then_some(run)
}

/// The tasks of `app`'s launcher. A system program's task "administrator"
/// starts it as the administrator, and shows only to one who may.
fn tasks(app: &App, rules: Rules) -> Vec<Line> {
    let has_line = |id: &str| app.launcher.id != ATLAS || files::is_in_menus(id);
    let tasks = app.launcher.tasks.iter().filter(|task| has_line(&task.id));
    tasks
        .take(TASKS_MOST)
        .filter_map(|task| {
            let asks = app.systems && task.id == ADMINISTRATOR;
            if asks && !rules.administrator {
                return None;
            }
            let how = if asks { How::Administrator } else { How::Person };
            let action =
                Action::Start { app: app.launcher.id.clone(), task: Some(task.id.clone()), how };
            let mut line = line(&format!("task:{}", task.id), Text::data(&task.name), action);
            if asks {
                line.icon = Some(Icon::Set(SHIELD));
            }
            Some(line)
        })
        .collect()
}

/// The line that pins `id` to `pins` or takes it out; none where the key is
/// fixed.
fn pin_line(id: &str, pins: Pins, desktop: &Desktop) -> Option<Line> {
    let (name, key) = match pins {
        Pins::SuperMenu => ("pin-menu", "super_menu.pinned"),
        Pins::Taskbar => ("pin-taskbar", "taskbar.pinned"),
    };
    let pinned = pins.of(desktop).iter().any(|pin| pin == id);
    let words = match (pins, pinned) {
        (Pins::SuperMenu, false) => t!("pin-to-menu"),
        (Pins::SuperMenu, true) => t!("unpin-from-menu"),
        (Pins::Taskbar, false) => t!("pin-to-taskbar"),
        (Pins::Taskbar, true) => t!("unpin-from-taskbar"),
    };
    let action = if pinned { Action::Unpin } else { Action::Pin };
    let made = line(name, words, action(pins, id.to_owned()));
    (!desktop.is_fixed(key)).then_some(made)
}

/// "Start it when I sign in" for the app that the settings call `id`, ticked
/// when it is so; none where the key is fixed, or where as many start as are
/// started.
fn startup_line(id: &str, desktop: &Desktop) -> Option<Line> {
    let session = &desktop.session;
    let on = session.starts().any(|app| app == id);
    let there = session.startup.iter().any(|app| app == id);
    let may = !desktop.is_fixed("session.startup") && (there || session.startup.len() < APPS_MOST);
    let action = Action::Startup(id.to_owned(), !on);
    let mut made = line("start-at-sign-in", t!("start-at-sign-in"), action);
    made.ticked = Some(on);
    may.then_some(made)
}

fn details(app: &App) -> Line {
    line("details", t!("app-details"), Action::Details(app.launcher.id.clone()))
}

/// The launcher of Settings.
pub const SETTINGS: &str = "settings";

/// The page of Settings with the launchers of the person's own.
pub const OWN_PAGE: &str = "added-by-you";

/// What stands in place of [`details`] for a launcher of the person's own,
/// of which nothing is known but what they said: "Change...".
fn change_line(app: &App, rules: Rules) -> Option<Line> {
    let file = launchers::own::file_of(&app.launcher.id)?;
    page("change", t!("change"), &format!("{OWN_PAGE}/{file}"), rules)
}

/// The line that opens the folder that an app runs from in Atlas.
fn folder_line(app: &App) -> Option<Line> {
    let folder = &app.launcher.developed.as_ref()?.folder;
    // One that a line cannot hold is not known here.
    let action = (!folder.is_empty()).then(|| Opens::Folder(folder.into()).into())?;
    Some(line("show-folder", t!("show-its-folder"), action))
}

/// The line that removes an app that runs from its developer's folder.
fn remove_developed(app: &App, rules: Rules) -> Option<Line> {
    let action = Action::Uninstall(app.launcher.id.clone());
    rules.uninstall.then(|| line("uninstall", t!("remove-developed-line"), action))
}

/// The line that removes what an app added. Nothing is uninstalled with it, so
/// no rule about that keeps it away.
fn remove_added(app: &App) -> Option<Line> {
    let action = Action::Uninstall(app.launcher.id.clone());
    Some(line("uninstall", t!("remove-developed-line"), action))
}

/// The lines about an app: what is known of it, and the one that removes it.
fn about(app: &App, rules: Rules) -> Vec<Line> {
    let lines = if app.launcher.added {
        [Some(details(app)), remove_added(app)]
    } else if app.is_developed() {
        [folder_line(app), remove_developed(app, rules)]
    } else if app.own.is_some() {
        let id = app.launcher.id.clone();
        [change_line(app, rules), Some(line("remove", t!("remove"), Action::Remove(id)))]
    } else {
        [Some(details(app)), uninstall_line(app, rules)]
    };
    lines.into_iter().flatten().collect()
}

/// The "Uninstall..." line. An app that is everyone's takes an
/// administrator.
fn uninstall_line(app: &App, rules: Rules) -> Option<Line> {
    bundle_of(&app.launcher.id)?;
    let may = rules.uninstall && (rules.administrator || !app.launcher.everyones);
    let mut remove =
        line("uninstall", t!("uninstall-line"), Action::Uninstall(app.launcher.id.clone()));
    if app.launcher.everyones {
        remove.icon = Some(Icon::Set(SHIELD));
    }
    may.then_some(remove)
}

/// The menu of an app in the Super menu, pinned or in "All apps".
#[must_use]
pub fn app(id: &str, apps: &Apps, desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    edited(MenuName::App, app_groups(id, apps, desktop, rules), desktop)
}

/// Every line of [`app`], for what shows an app large with what can be done
/// with it, which is no menu that the person edits.
#[must_use]
pub fn app_lines(id: &str, apps: &Apps, desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    joined(app_groups(id, apps, desktop, rules))
}

fn app_groups(id: &str, apps: &Apps, desktop: &Desktop, rules: Rules) -> Vec<Vec<Line>> {
    let Some(app) = apps.get(id) else { return Vec::new() };
    let open =
        [Some(line("open", t!("open"), start(app, How::Person))), administrator_line(app, rules)];
    let pins = [Pins::SuperMenu, Pins::Taskbar].map(|pins| pin_line(id, pins, desktop));
    let on_desktop = desktop::add_line(id, desktop);
    vec![
        open.into_iter().flatten().collect(),
        tasks(app, rules),
        pins.into_iter()
            .flatten()
            .chain(on_desktop)
            .chain(startup_line(&app.launcher.said_id(), desktop).filter(|_| !app.is_developed()))
            .collect(),
        about(app, rules),
    ]
}

/// The menu of an app in "Recent".
#[must_use]
pub fn recent(id: &str, apps: &Apps, desktop: &Desktop) -> Vec<Entry> {
    let Some(app) = apps.get(id) else { return Vec::new() };
    let pinned = Pins::SuperMenu.of(desktop).iter().any(|pin| pin == id);
    let pin = pin_line(id, Pins::SuperMenu, desktop).filter(|_| !pinned);
    let forget = line("forget", t!("forget"), Action::Forget(id.to_owned()));
    joined([
        [Some(line("open", t!("open"), start(app, How::Person))), pin]
            .into_iter()
            .flatten()
            .collect(),
        vec![forget, line("clear", t!("clear-list"), Action::ClearRecent)],
    ])
}

/// What can be done with `line`, offered as a command where a search finds
/// nothing.
#[must_use]
pub fn run_line(command: &str) -> Vec<Entry> {
    let run = |id: &str, words: Text, icon, terminal: bool| {
        let action = Action::RunLine { line: command.to_owned(), terminal };
        Entry::Line(Line { icon: Some(Icon::Set(icon)), ..line(id, words, action) })
    };
    vec![
        run("run", t!("run"), "folder-open", false),
        run("run-in-terminal", t!("run-in-terminal"), "terminal", true),
    ]
}

/// The menu of a place of the Super menu.
#[must_use]
pub fn place(place: &Place, apps: &Apps, desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    let app = place.launcher().and_then(|id| apps.get(id));
    let action = match place {
        Place::Folder { path, .. } => app.map(|_| Opens::Folder(path.into()).into()),
        Place::Computer => app.map(|app| Action::Start {
            app: app.launcher.id.clone(),
            task: Some(COMPUTER.into()),
            how: How::Person,
        }),
        Place::Settings | Place::Help => app.map(|app| start(app, How::Person)),
        Place::Run => Some(Action::Run),
    };
    let open = action.map(|action| Line {
        icon: Some(Icon::Set("folder-open")),
        ..line("open", t!("open"), action)
    });
    let terminal = match place {
        Place::Folder { path, .. } => apps.get(TERMINAL).map(|_| {
            line("open-in-terminal", t!("open-in-terminal"), Action::Terminal(path.into()))
        }),
        _ => None,
    };
    let remove = Action::RemovePlace(place.word().to_owned());
    let remove = (!desktop.is_fixed("super_menu.places"))
        .then(|| line("remove-place", t!("remove-from-menu"), remove));
    let choose = page("choose-places", t!("choose-places"), "super-menu", rules)
        .map(|line| Line { icon: None, ..line });
    joined([
        [open, terminal].into_iter().flatten().collect(),
        remove.into_iter().collect(),
        choose.into_iter().collect(),
    ])
}

/// The menu of the window `id` among the search's results.
#[must_use]
pub fn window(id: u64) -> Vec<Entry> {
    let close = line("close", t!("close-windows", count = 1), Action::Close(vec![id]));
    joined([vec![line("show", t!("show-window"), Action::Raise(id))], vec![close]])
}

/// The menu of an empty part of the Super menu, which over "All apps",
/// where `all_apps` says it is, offers to add a program.
#[must_use]
pub fn empty_part(desktop: &Desktop, rules: Rules, all_apps: bool) -> Vec<Entry> {
    let menu = &desktop.super_menu;
    let parts = [
        (Part::Pinned, t!("show-pinned"), menu.show_pinned),
        (Part::Recent, t!("show-recent"), menu.show_recent),
        (Part::All, t!("show-all"), menu.show_all),
    ];
    let lines = parts
        .into_iter()
        .filter(|(part, _, _)| !desktop.is_fixed(&format!("super_menu.{}", part.key())))
        .map(|(part, words, shown)| {
            let id = part.key().replace('_', "-");
            Line { ticked: Some(shown), ..line(&id, words, Action::Show(part, !shown)) }
        });
    // Settings opens its empty row for the word "new".
    let add = all_apps.then(|| {
        let empty_row = format!("{OWN_PAGE}/new");
        page("add-program", t!("add-program"), &empty_row, rules)
    });
    let goes: Vec<Line> = add.flatten().into_iter().chain(super_menu_settings(rules)).collect();
    joined([lines.collect(), goes])
}

fn asks(of: &[Ask]) -> Vec<Line> {
    of.iter().map(|&ask| line(ask.word(), ask.name(), Action::Session(ask))).collect()
}

/// The account's menu, on the person's name.
#[must_use]
pub fn account() -> Vec<Entry> {
    joined([asks(&[Ask::Lock, Ask::SwitchUser, Ask::SignOut])])
}

/// The menu of the power button's arrow.
#[must_use]
pub fn power(update: bool) -> Vec<Entry> {
    let mut machine = asks(&[Ask::Sleep, Ask::Restart, Ask::ShutDown]);
    if update {
        let action = Action::UpdateAndRestart;
        let line = line("update-and-restart", t!("update-and-restart"), action);
        // Just above "Restart".
        machine.insert(1.min(machine.len()), line);
    }
    joined([asks(&[Ask::Lock, Ask::SwitchUser, Ask::SignOut]), machine])
}

/// The menu of the Super button, and of Super+X.
#[must_use]
pub fn orb(apps: &Apps, desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    let opens = |id: &str, words: Text, icon| {
        let app = apps.get(id)?;
        Some(Line { icon: Some(Icon::Set(icon)), ..line(id, words, start(app, How::Person)) })
    };
    let power_options = page("power-options", t!("power-options"), "power", rules)
        .map(|line| Line { icon: Some(Icon::Set("battery")), ..line });
    let system = [
        power_options,
        opens("logs", t!("logs"), "text-x-log"),
        opens("network", t!("network"), "network-workgroup"),
        opens("disks", t!("disks"), "drive-harddisk"),
    ];
    let elevated = apps.get(TERMINAL).and_then(|app| administrator_line(app, rules));
    let elevated = elevated.map(|run| Line {
        id: "terminal-administrator".into(),
        words: t!("terminal-as-administrator"),
        ..run
    });
    let settings = rules.settings.then(|| Line {
        icon: Some(Icon::App(SETTINGS.into())),
        ..line("settings", t!("settings"), Action::settings())
    });
    let leave = Line {
        id: "leave".into(),
        words: t!("leave"),
        dimmed: false,
        ticked: None,
        keys: None,
        app: None,
        icon: None,
        action: None,
        submenu: power(rules.update),
    };
    let groups = vec![
        vec![line("apps", t!("all-apps"), Action::AllApps)],
        system.into_iter().flatten().collect(),
        [opens(TERMINAL, t!("terminal"), "utilities-terminal"), elevated]
            .into_iter()
            .flatten()
            .collect(),
        [
            settings,
            super_menu_settings(rules).map(|line| Line { icon: None, ..line }),
            Some(line("search", t!("search"), Action::Search)),
            Some(line("run", t!("run-line"), Action::Run)),
        ]
        .into_iter()
        .flatten()
        .collect(),
        vec![leave, line("desktop", t!("desktop"), Action::Desktop)],
    ];
    edited(MenuName::SuperButton, groups, desktop)
}

/// The menu of an app's button on the taskbar, pinned or running. Atlas's
/// has the folders of `lists` too, and that of another app its files.
#[must_use]
pub fn button(
    button: &Button,
    apps: &Apps,
    desktop: &Desktop,
    lists: &Lists,
    rules: Rules,
) -> Vec<Entry> {
    let close = button.open().then(|| {
        let words = t!("close-windows", count = button.windows.len());
        line("close", words, Action::Close(button.windows.clone()))
    });
    let Some(app) = button.key.launcher().and_then(|id| apps.get(id)) else {
        return edited(MenuName::App, vec![close.into_iter().collect()], desktop);
    };
    if app.is_developed() {
        return edited(
            MenuName::App,
            developed_button(app, button, close, desktop, rules),
            desktop,
        );
    }
    let id = &app.launcher.id;
    let own = if button.key.elevated { How::Administrator } else { How::Person };
    let is_atlas = id == ATLAS;
    let words = if is_atlas { t!("new-window") } else { Text::data(&app.launcher.name) };
    let more = Line { icon: Some(Icon::App(id.clone())), ..line("open", words, start(app, own)) };
    let asks = app.systems && app.launcher.tasks.iter().any(|task| task.id == ADMINISTRATOR);
    // The app's own task says the same, where it has one.
    let run = administrator_line(app, rules).filter(|_| !button.key.elevated && !asks);
    let about = if app.own.is_some() { change_line(app, rules) } else { Some(details(app)) };
    let tasks = if is_atlas {
        files::list(&lists.folders)
    } else {
        let mut own = recent::list(id, &lists.recent);
        own.extend(under_heading(tasks(app, rules)));
        own
    };
    let own = [Some(more), run, pin_line(id, Pins::Taskbar, desktop), about];
    let own = own.into_iter().flatten().map(Entry::Line).collect();
    edited(MenuName::App, vec![tasks, own, close.into_iter().map(Entry::Line).collect()], desktop)
}

/// `tasks` under what they are called.
fn under_heading(tasks: Vec<Line>) -> Vec<Entry> {
    let heading = (!tasks.is_empty()).then(|| Entry::Heading(t!("tasks")));
    heading.into_iter().chain(tasks.into_iter().map(Entry::Line)).collect()
}

/// The lines of the button of an app that runs from its developer's folder:
/// "Open" shows the window used last, where one is open.
fn developed_button(
    app: &App,
    button: &Button,
    close: Option<Line>,
    desktop: &Desktop,
    rules: Rules,
) -> Vec<Vec<Line>> {
    let start = start(app, How::Person);
    let open = match button.windows.first() {
        Some(&window) => {
            let shows = line("open", t!("open"), Action::Raise(window));
            let another = Line { icon: None, ..line("new-window", t!("new-window"), start) };
            vec![Line { icon: Some(Icon::Set("folder-open")), ..shows }, another]
        }
        None => vec![line("open", t!("open"), start)],
    };
    let pin = pin_line(&app.launcher.id, Pins::Taskbar, desktop);
    vec![
        open,
        tasks(app, rules),
        folder_line(app).into_iter().collect(),
        pin.into_iter().chain(remove_developed(app, rules)).collect(),
        close.into_iter().collect(),
    ]
}

fn show_desktop() -> Line {
    line("desktop", t!("show-desktop"), Action::Desktop)
}

/// A line that turns a setting of the taskbar over, which is `on`: `bar`
/// with whether it is to be. None where the key is fixed.
fn switch(words: Text, on: bool, bar: fn(bool) -> Bar, desktop: &Desktop) -> Option<Line> {
    let bar = bar(!on);
    let made = Line { ticked: Some(on), ..line(bar.key(), words, Action::Bar(bar)) };
    (!desktop.is_fixed(&format!("taskbar.{}", bar.key()))).then_some(made)
}

/// The line that opens the taskbar's page of Settings.
fn taskbar_settings(rules: Rules) -> Option<Line> {
    page("settings", t!("taskbar-settings"), "taskbar", rules)
}

/// The line that opens the page where the icons of the notification area
/// are chosen, which is the taskbar's.
#[must_use]
pub fn choose_icons(rules: Rules) -> Option<Line> {
    page("icons", t!("choose-icons"), "taskbar", rules).map(|line| Line { icon: None, ..line })
}

/// The line that opens the Super menu's page of Settings.
fn super_menu_settings(rules: Rules) -> Option<Line> {
    page("super-menu-settings", t!("super-menu-settings"), "super-menu", rules)
}

/// A line that opens a page of Settings, where Settings is.
fn page(id: &str, words: Text, page: &str, rules: Rules) -> Option<Line> {
    rules.settings.then(|| line(id, words, Action::Settings(page.to_owned())))
}

/// What the taskbar's menu goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desk<'a> {
    /// The screen of the taskbar.
    pub screen: ScreenId,
    /// Whether the window server can put the windows of the screen back.
    pub arranged: bool,
    /// The layouts that suit the screen.
    pub layouts: &'a [Layout],
    /// Whether a window of the screen's desktop shows.
    pub windows: bool,
}

/// What laying the windows of a screen side by side opens.
fn layouts(desk: Desk<'_>) -> Vec<Entry> {
    let lay = |&layout: &Layout| {
        let (id, words) = match layout {
            Layout::Halves => ("halves", t!("lay-halves")),
            Layout::TwoThirds => ("two-thirds", t!("lay-two-thirds")),
            Layout::Columns => ("columns", t!("lay-columns")),
            Layout::Quarters => ("quarters", t!("lay-quarters")),
            Layout::Stacked => ("stacked", t!("lay-stacked")),
            Layout::Middle => ("middle", t!("lay-middle")),
        };
        let lay = line(id, words, Action::Arrange(desk.screen, Some(layout)));
        Line { dimmed: !desk.windows, ..lay }
    };
    let back = line("back", t!("put-them-back"), Action::Arrange(desk.screen, None));
    joined([
        desk.layouts.iter().map(lay).collect(),
        desk.arranged.then_some(back).into_iter().collect(),
    ])
}

/// The menu of an empty part of the taskbar.
#[must_use]
pub fn taskbar(desk: Desk<'_>, desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    let arrange = Line {
        id: "arrange".into(),
        words: t!("arrange-windows"),
        dimmed: false,
        ticked: None,
        icon: Some(Icon::Own(Own::Layouts)),
        keys: None,
        app: None,
        action: None,
        submenu: layouts(desk),
    };
    let arrange = (!arrange.submenu.is_empty()).then_some(arrange);
    let every = line("every-window", t!("every-window"), Action::EveryWindow);
    let bar = &desktop.taskbar;
    let switches = [
        switch(t!("lock-taskbar"), bar.locked, Bar::Locked, desktop),
        switch(t!("hide-taskbar"), bar.hide, Bar::Hide, desktop),
    ];
    let groups = vec![
        [Some(every), Some(show_desktop()), arrange].into_iter().flatten().collect(),
        switches.into_iter().flatten().collect(),
        choose_icons(rules).into_iter().chain(taskbar_settings(rules)).collect(),
    ];
    edited(MenuName::Taskbar, groups, desktop)
}

/// The menu of the clock, which can show the date or, on a low bar, cannot.
#[must_use]
pub fn clock(desktop: &Desktop, rules: Rules, has_date: bool) -> Vec<Entry> {
    let bar = &desktop.taskbar;
    let switches = [
        switch(t!("show-date"), bar.date, Bar::Date, desktop).filter(|_| has_date),
        switch(t!("show-seconds"), bar.seconds, Bar::Seconds, desktop),
    ];
    let copy = line("copy", t!("copy-time"), Action::CopyTime);
    joined([
        switches.into_iter().flatten().collect(),
        iter::once(copy).chain(taskbar_settings(rules)).collect(),
    ])
}

/// The menu of the strip at the taskbar's end.
#[must_use]
pub fn strip(desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    let on = desktop.taskbar.look_through;
    let look = switch(t!("look-through"), on, Bar::LookThrough, desktop);
    let settings = page("desktop-settings", t!("desktop-settings"), "desktop", rules);
    joined([
        iter::once(show_desktop()).chain(look).collect(),
        settings.into_iter().collect::<Vec<_>>(),
    ])
}

/// The menu of a desktop in the overview, at `place` of `count` on `screen`,
/// a screen and its name. Its row is `mirrored` in a language read from the
/// right, where the place before is the one to the right.
#[must_use]
pub fn desktop(
    (screen, name): (ScreenId, &str),
    place: u32,
    count: u32,
    mirrored: bool,
    rules: Rules,
) -> Vec<Entry> {
    let row = |act| Action::Row(screen, act);
    let before = place.checked_sub(1);
    let after = Some(place + 1).filter(|&after| after < count);
    let (to_left, to_right) = if mirrored { (after, before) } else { (before, after) };
    let moved = |id, words, to: u32| line(id, words, row(RowAct::Move(place, to)));
    let left = to_left.map(|to| moved("left", t!("move-left"), to));
    let right = to_right.map(|to| moved("right", t!("move-right"), to));
    let close = (count > 1).then(|| line("close", t!("close-it"), row(RowAct::Close(place))));
    let its = format!("wallpaper/{}", desktop_word(name, place + 1));
    let wallpaper = page("wallpaper", t!("change-its-wallpaper"), &its, rules)
        .map(|line| Line { icon: Some(Icon::Set("image-x-generic")), ..line });
    joined([
        [
            Some(line("go", t!("go-to-it"), row(RowAct::Go(place)))),
            Some(line("name", t!("name-it"), row(RowAct::Name(place)))),
            wallpaper,
        ]
        .into_iter()
        .flatten()
        .collect(),
        [left, right].into_iter().flatten().collect(),
        close.into_iter().collect(),
    ])
}

/// The menu of the taskbar's desktops button: the desktops of `screen` by
/// their `names`, with the one at `shown` ticked, and what is done with
/// them, up to `most` desktops.
#[must_use]
pub fn desktops(screen: ScreenId, names: Vec<Text>, shown: u32, most: usize) -> Vec<Entry> {
    let row = |act| Action::Row(screen, act);
    let count = names.len();
    let listed = (0u32..).zip(names).map(|(place, name)| {
        let id = format!("desktop:{place}");
        Line { ticked: Some(place == shown), ..line(&id, name, row(RowAct::Show(place))) }
    });
    let new = (count < most).then(|| line("new", t!("new-desktop"), row(RowAct::New)));
    let close =
        (count > 1).then(|| line("close", t!("close-this-one"), row(RowAct::CloseShown(shown))));
    let name = line("name", t!("name-this-one"), row(RowAct::NameShown(shown)));
    joined([
        listed.collect(),
        [new, Some(name), close].into_iter().flatten().collect(),
        vec![line("every-desktop", t!("every-desktop"), row(RowAct::EveryDesktop))],
    ])
}

/// The menu of `note`, which is from `sender`: its own buttons, how that
/// one's show, which is `shown`, and the ways to be done with it and with
/// `all` of theirs.
#[must_use]
pub fn notification(
    note: &Notification,
    sender: &str,
    shown: Show,
    all: Vec<u64>,
    rules: Rules,
) -> Vec<Entry> {
    let ask = |id: &str, words: Text, ask: NoteAsk| line(id, words, Action::Notes(ask));
    let own = note.actions.iter().map(|action| {
        let icon = match action.does {
            Some(Does::OpenFolder(_) | Does::OpenBySize(_)) => Some("folder-open"),
            Some(Does::BringInPhotos(_)) => Some("folder-pictures"),
            Some(Does::EmptyTrash) => Some(Opens::EmptyTrash.icon()),
            Some(Does::ShowWork) => Some(Opens::Work.icon()),
            Some(Does::Eject(_)) => Some("media-eject"),
            _ => (note.open.as_ref() == Some(&action.id)).then_some("folder-open"),
        };
        let press = NoteAsk::Press(note.id, action.id.clone());
        let line = ask(&format!("own:{}", action.id), Text::data(&action.label), press);
        Line { icon: icon.map(Icon::Set), ..line }
    });
    let mut menu = joined([own.collect()]);
    if !menu.is_empty() {
        menu.push(Entry::Separator);
    }
    // The person chooses about all of the system's at once.
    let group = note.group();
    menu.push(Entry::Heading(match group {
        Group::System => t!("from-system"),
        _ => t!("from-app", app = Text::data(sender)),
    }));
    for (id, words, show) in [
        ("banners", t!("show-banners"), Show::Banner),
        ("quietly", t!("show-quietly"), Show::Center),
        ("off", t!("turn-off"), Show::Off),
    ] {
        menu.push(Entry::Choice(show == shown, ask(id, words, NoteAsk::Show(group.clone(), show))));
    }
    menu.push(Entry::Separator);
    let remove = ask("remove", t!("remove-note"), NoteAsk::Remove(note.id));
    let all = ask("remove-all", t!("remove-all-of-app"), NoteAsk::Clear(all));
    menu.extend([remove, all].map(Entry::Line));
    with_notification_settings(menu, rules)
}

/// The line that opens the page of notifications.
#[must_use]
pub fn notification_settings(rules: Rules) -> Option<Line> {
    page("notification-settings", t!("notification-settings"), "notifications", rules)
}

/// The line that opens the page where what `tile` turns is set. The network
/// has no page.
#[must_use]
pub fn tile_settings(tile: Tile, rules: Rules) -> Option<Line> {
    let (id, words, its) = match tile {
        Tile::Quiet => return notification_settings(rules),
        Tile::Night => ("display-settings", t!("display-settings"), "display"),
        Tile::Dark => ("theme-settings", t!("theme-settings"), "colors"),
        Tile::Aids => ("aids-settings", t!("accessibility-settings"), "accessibility"),
        Tile::Power => ("power-options", t!("power-options"), "power"),
        Tile::Network => return None,
    };
    page(id, words, its, rules)
}

/// `menu` with [`notification_settings`] as its last line.
fn with_notification_settings(mut menu: Vec<Entry>, rules: Rules) -> Vec<Entry> {
    if let Some(line) = notification_settings(rules) {
        menu.extend([Entry::Separator, Entry::Line(line)]);
    }
    menu
}

/// For how long do not disturb is to be on, and while it is `on` that it is
/// not to be: the lines of the bell's menu and of the tile's.
#[must_use]
pub fn quiet(on: bool) -> Vec<Entry> {
    let switch = |name: &str, words: Text, switch: Switch| {
        Entry::Line(line(name, words, Action::Notes(NoteAsk::Quiet(switch))))
    };
    let mut lines = vec![
        switch("quiet-hour", t!("quiet-hour"), Switch::Hour),
        switch("quiet-tomorrow", t!("quiet-tomorrow"), Switch::Tomorrow),
        switch("quiet-on", t!("quiet-on"), Switch::On),
    ];
    if on {
        lines.push(switch("quiet-off", t!("quiet-off"), Switch::Off));
    }
    lines
}

/// The menu of the bell while do not disturb is `on` or not.
#[must_use]
pub fn bell(on: bool, rules: Rules) -> Vec<Entry> {
    let mut clear = line("clear-all", t!("clear-all"), Action::Notes(NoteAsk::ClearAll));
    clear.icon = Some(Icon::Set("list-remove"));
    let mut menu = vec![Entry::Heading(t!("do-not-disturb"))];
    menu.extend(quiet(on));
    menu.extend([Entry::Separator, Entry::Line(clear)]);
    with_notification_settings(menu, rules)
}

#[cfg(test)]
mod tests;
