// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The right-press menus of the Super button, the Super menu and the
//! taskbar, as lists of lines that one component draws, each line with what
//! it asks to be done.
//!
//! A line that cannot be done is left out, never dimmed: what a fixed key,
//! an app that is not there or the person's [`Rules`] do not allow has no
//! line. Lines that open a page of Settings are there where Settings is. An
//! app that runs from its developer's folder has lines of its own: it was
//! never installed, so there is nothing to uninstall.
//!
//! The person takes lines out of the menus of the Super button, of an app
//! and of the taskbar with "Edit this menu", the last line of each
//! (`menus.hidden` of desktop.json(5)). [`MenuName`] is the one table of
//! those menus and their lines: a word of the file that it does not have
//! hides nothing.

use std::iter;

use desktop_keys::Table;
use dukui::{Text, t};
use settings_file::desktop::Desktop;
use window_protocols::shell::How;

use crate::apps::{App, Apps};
use crate::preferences::{Bar, Part, Pins};
use crate::session::Ask;
use crate::startup::APPS_MOST;
use crate::super_menu::Place;
use crate::taskbar::Button;
use crate::uninstall::bundle_of;

/// The icon of a line for which an administrator is asked.
const SHIELD: &str = "shield";

/// The most tasks of an app that a menu has.
const TASKS_MOST: usize = 8;

/// The word in `menus.hidden` for all of an app's own tasks, which differ
/// from app to app.
const TASKS: &str = "tasks";

/// A menu that the person can edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuName {
    /// The menu of the Super button, and of Super+X.
    SuperButton,
    /// The menu of an app, wherever it stands.
    App,
    /// The menu of an empty part of the taskbar.
    Taskbar,
}

impl MenuName {
    /// Every menu that can be edited.
    pub const ALL: [MenuName; 3] = [MenuName::SuperButton, MenuName::App, MenuName::Taskbar];

    /// The word for it in `menus.hidden`.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            MenuName::SuperButton => "super-button",
            MenuName::App => "app",
            MenuName::Taskbar => "taskbar",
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
                TASKS,
                "pin-menu",
                "pin-taskbar",
                "start-at-sign-in",
                "details",
                "uninstall",
                "change",
                "remove",
                "close",
            ],
            MenuName::Taskbar => &["desktop", "locked", "hide", "icons", "settings"],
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
    if line.id.starts_with("task:") { TASKS } else { &line.id }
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
    /// Ask the session.
    Session(Ask),
}

/// The icon of a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Icon {
    /// One of the system's set, by its name.
    Set(&'static str),
    /// The own icon of the app with this launcher.
    App(String),
}

impl Action {
    /// The icon of a line that asks it.
    fn icon(&self) -> Option<Icon> {
        Some(Icon::Set(match self {
            Action::Start { task: None, .. } => "folder-open",
            Action::Pin(..) | Action::Unpin(..) => "pin",
            Action::Details(_) => "dialog-information",
            Action::Uninstall(_) => "edit-delete",
            Action::Forget(_) | Action::Remove(_) | Action::RemovePlace(_) => "list-remove",
            Action::Edit(..) => "edit-rename",
            Action::Settings(_) => "preferences-system",
            Action::AllApps => "view-grid",
            Action::Search => "edit-find",
            Action::Desktop => "user-desktop",
            Action::CopyTime => "edit-copy",
            Action::Session(Ask::Lock) => "lock",
            Action::Session(Ask::SwitchUser) => "system-users",
            // A task has its app's icon, or the wrench alone, which would
            // not be made out on one so small.
            Action::Start { app, task: Some(_), .. } => {
                return Some(if launchers::is_developed(app) {
                    Icon::Set(app_icon::WRENCH)
                } else {
                    Icon::App(app.clone())
                });
            }
            Action::Raise(_)
            | Action::Close(_)
            | Action::ClearRecent
            | Action::Run
            | Action::Startup(..)
            | Action::Show(..)
            | Action::Bar(_)
            | Action::Session(_) => return None,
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
            Action::Session(Ask::Lock) => Some("lock"),
            asks => (*asks == Action::settings()).then_some("settings"),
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
    /// Whether it is ticked, for a line that can be.
    pub ticked: Option<bool>,
    /// Its icon: the shield where an administrator is asked.
    pub icon: Option<Icon>,
    /// The keys that ask it from anywhere, for a menu that names them
    /// ([`keyed`]).
    pub keys: Option<String>,
    /// What it asks; none for one that opens a submenu.
    pub action: Option<Action>,
    /// The lines below it.
    pub submenu: Vec<Entry>,
}

/// An entry of a menu.
#[derive(Clone, Debug, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "a menu has at most some tens, most of them lines")]
pub enum Entry {
    /// A line.
    Line(Line),
    /// A rule between two groups.
    Separator,
}

fn line(id: &str, words: Text, action: Action) -> Line {
    Line {
        id: id.to_owned(),
        words,
        ticked: None,
        icon: action.icon(),
        keys: None,
        action: Some(action),
        submenu: Vec::new(),
    }
}

/// The menu `name` of `groups`, without the lines that the person took
/// out, and with "Edit this menu" last where the list of those is not
/// fixed. A menu that has no line at all has none.
fn edited(name: MenuName, groups: Vec<Vec<Line>>, desktop: &Desktop) -> Vec<Entry> {
    let mut all: Vec<EditLine> = Vec::new();
    for line in groups.iter().flatten() {
        let word = word_of(line);
        if !all.iter().any(|its| its.word == word) {
            let words = if word == TASKS { t!("own-tasks") } else { line.words.clone() };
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
    let shown = groups.into_iter().map(|group| group.into_iter().filter(&shows).collect());
    joined(shown.chain(iter::once(edit.into_iter().collect())))
}

/// The groups that have a line, with a separator between two.
fn joined(groups: impl IntoIterator<Item = Vec<Line>>) -> Vec<Entry> {
    let mut menu = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !menu.is_empty() {
            menu.push(Entry::Separator);
        }
        menu.extend(group.into_iter().map(Entry::Line));
    }
    menu
}

/// `menu` with the keys of each line as `table` has them now.
#[must_use]
pub fn keyed(mut menu: Vec<Entry>, table: &Table) -> Vec<Entry> {
    for entry in &mut menu {
        let Entry::Line(line) = entry else { continue };
        let row = line.action.as_ref().and_then(Action::row);
        line.keys = row.and_then(|row| table.shown(row));
    }
    menu
}

fn start(app: &App, how: How) -> Action {
    Action::Start { app: app.launcher.id.clone(), task: None, how }
}

fn administrator_line(app: &App, rules: Rules) -> Option<Line> {
    // Only a program of the system's, or a command of the person's own, runs
    // as the administrator.
    let action = start(app, How::Administrator);
    let mut run = line("run-as-administrator", t!("run-as-administrator"), action);
    run.icon = Some(Icon::Set(SHIELD));
    (rules.administrator && app.elevates()).then_some(run)
}

fn tasks(app: &App) -> Vec<Line> {
    let tasks = app.launcher.tasks.iter().take(TASKS_MOST);
    tasks
        .map(|task| {
            let action = Action::Start {
                app: app.launcher.id.clone(),
                task: Some(task.id.clone()),
                how: How::Person,
            };
            line(&format!("task:{}", task.id), Text::data(&task.name), action)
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

/// "Start it when I sign in", ticked when it is so; none where the key is
/// fixed, or where as many start as are started.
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

/// The line that removes an app that runs from its developer's folder.
fn remove_developed(app: &App, rules: Rules) -> Option<Line> {
    let action = Action::Uninstall(app.launcher.id.clone());
    rules.uninstall.then(|| line("uninstall", t!("remove-developed-line"), action))
}

/// The lines about an app: what is known of it, and the one that removes it.
fn about(app: &App, rules: Rules) -> Vec<Line> {
    let lines = if app.is_developed() {
        [None, remove_developed(app, rules)]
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
    vec![
        open.into_iter().flatten().collect(),
        tasks(app),
        pins.into_iter()
            .flatten()
            .chain(startup_line(id, desktop).filter(|_| !app.is_developed()))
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

/// The menu of a place of the Super menu.
#[must_use]
pub fn place(place: Place, apps: &Apps, desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    let action = match place.launcher() {
        Some(id) => apps.get(id).map(|app| start(app, How::Person)),
        None => Some(Action::Run),
    };
    let open = action.map(|action| Line {
        icon: Some(Icon::Set("folder-open")),
        ..line("open", t!("open"), action)
    });
    let remove = Action::RemovePlace(place.word().to_owned());
    let remove = (!desktop.is_fixed("super_menu.places"))
        .then(|| line("remove-place", t!("remove-from-menu"), remove));
    let choose = page("choose-places", t!("choose-places"), "super-menu", rules)
        .map(|line| Line { icon: None, ..line });
    joined([open, remove, choose].map(|line| line.into_iter().collect()))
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
pub fn power() -> Vec<Entry> {
    joined([
        asks(&[Ask::Lock, Ask::SwitchUser, Ask::SignOut]),
        asks(&[Ask::Sleep, Ask::Restart, Ask::ShutDown]),
    ])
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
    let elevated = apps.get("terminal").and_then(|app| administrator_line(app, rules));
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
        ticked: None,
        keys: None,
        icon: None,
        action: None,
        submenu: power(),
    };
    let groups = vec![
        vec![line("apps", t!("all-apps"), Action::AllApps)],
        system.into_iter().flatten().collect(),
        [opens("terminal", t!("terminal"), "utilities-terminal"), elevated]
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

/// The menu of an app's button on the taskbar, pinned or running.
#[must_use]
pub fn button(button: &Button, apps: &Apps, desktop: &Desktop, rules: Rules) -> Vec<Entry> {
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
    let more = Line {
        icon: Some(Icon::App(id.clone())),
        ..line("open", Text::data(&app.launcher.name), start(app, own))
    };
    let run = administrator_line(app, rules).filter(|_| !button.key.elevated);
    let about = if app.own.is_some() { change_line(app, rules) } else { Some(details(app)) };
    let groups = vec![
        tasks(app),
        [Some(more), run, pin_line(id, Pins::Taskbar, desktop), about]
            .into_iter()
            .flatten()
            .collect(),
        close.into_iter().collect(),
    ];
    edited(MenuName::App, groups, desktop)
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
        tasks(app),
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
fn choose_icons(rules: Rules) -> Option<Line> {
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

/// The menu of an empty part of the taskbar.
#[must_use]
pub fn taskbar(desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    let bar = &desktop.taskbar;
    let switches = [
        switch(t!("lock-taskbar"), bar.locked, Bar::Locked, desktop),
        switch(t!("hide-taskbar"), bar.hide, Bar::Hide, desktop),
    ];
    let groups = vec![
        vec![show_desktop()],
        switches.into_iter().flatten().collect(),
        choose_icons(rules).into_iter().chain(taskbar_settings(rules)).collect(),
    ];
    edited(MenuName::Taskbar, groups, desktop)
}

/// The menu of an icon that the person hid from the bar, where one goes to
/// have it back.
#[must_use]
pub fn hidden_icons(rules: Rules) -> Vec<Entry> {
    joined([choose_icons(rules).into_iter().collect()])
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
pub fn strip() -> Vec<Entry> {
    joined([vec![show_desktop()]])
}

#[cfg(test)]
mod tests;
