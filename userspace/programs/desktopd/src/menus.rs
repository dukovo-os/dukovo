// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The right-press menus of the Super button, the Super menu and the
//! taskbar, as lists of lines that one component draws, each line with what
//! it asks to be done.
//!
//! A line that cannot be done is left out, never dimmed: what a fixed key,
//! an app that is not there or the person's [`Rules`] do not allow has no
//! line. Rows that open a page of Settings are left out, since there is no
//! such window.

use dukui::{Text, t};
use notifications::{Does, Group, Notification, Show, Switch};
use settings_file::desktop::Desktop;
use window_protocols::shell::How;

use crate::apps::{App, Apps};
use crate::preferences::{Part, Pins};
use crate::session::Ask;
use crate::taskbar::Button;
use crate::uninstall::bundle_of;

/// The icon of a line for which an administrator is asked.
const SHIELD: &str = "shield";

/// The most tasks of an app that a menu has.
const TASKS_MOST: usize = 8;

/// What the person's account may do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// Whether they are an administrator, whom elevate(8) lets run a
    /// program as one.
    pub administrator: bool,
    /// Whether they may remove apps, which a guest may not.
    pub uninstall: bool,
}

/// What a line asks to be done.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// Open the Super menu at "All apps".
    AllApps,
    /// Open the Super menu to search.
    Search,
    /// Show the desktop.
    Desktop,
    /// Ask the session.
    Session(Ask),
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
            Action::Forget(_) | Action::Notes(NoteAsk::Remove(_)) => "list-remove",
            Action::AllApps => "view-grid",
            Action::Search => "edit-find",
            Action::Desktop => "user-desktop",
            Action::Session(Ask::Lock) => "lock",
            Action::Session(Ask::SwitchUser) => "system-users",
            // A task has its app's icon.
            Action::Start { app, task: Some(_), .. } => return Some(Icon::App(app.clone())),
            Action::Raise(_)
            | Action::Close(_)
            | Action::ClearRecent
            | Action::Show(..)
            | Action::Session(_)
            | Action::Notes(_) => return None,
        }))
    }

    /// The keys that ask it from anywhere, which the window server takes.
    #[must_use]
    pub fn keys(&self) -> &'static [&'static str] {
        match self {
            Action::Search => &["Super+S"],
            Action::Desktop => &["Super+D"],
            Action::Session(Ask::Lock) => &["Super+L"],
            _ => &[],
        }
    }

    /// The key that asks it of what the menu is of, which the panel takes.
    #[must_use]
    pub fn key_here(&self) -> Option<&'static str> {
        matches!(self, Action::Notes(NoteAsk::Remove(_))).then_some("Delete")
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
    /// What it asks; none for one that opens a submenu.
    pub action: Option<Action>,
    /// The lines below it.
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

fn line(id: &str, words: Text, action: Action) -> Line {
    Line {
        id: id.to_owned(),
        words,
        ticked: None,
        icon: action.icon(),
        action: Some(action),
        submenu: Vec::new(),
    }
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

fn start(app: &App, how: How) -> Action {
    Action::Start { app: app.launcher.id.clone(), task: None, how }
}

fn administrator_line(app: &App, rules: Rules) -> Option<Line> {
    // Only a program of the system's runs as the administrator.
    let action = start(app, How::Administrator);
    let mut run = line("run-as-administrator", t!("run-as-administrator"), action);
    run.icon = Some(Icon::Set(SHIELD));
    (rules.administrator && app.systems).then_some(run)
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

fn details(app: &App) -> Line {
    line("details", t!("app-details"), Action::Details(app.launcher.id.clone()))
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
    let Some(app) = apps.get(id) else { return Vec::new() };
    let open =
        [Some(line("open", t!("open"), start(app, How::Person))), administrator_line(app, rules)];
    let pins = [Pins::SuperMenu, Pins::Taskbar].map(|pins| pin_line(id, pins, desktop));
    joined([
        open.into_iter().flatten().collect(),
        tasks(app),
        pins.into_iter().flatten().collect(),
        [Some(details(app)), uninstall_line(app, rules)].into_iter().flatten().collect(),
    ])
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

/// The menu of a place, which the launcher `id` opens.
#[must_use]
pub fn place(id: &str, apps: &Apps) -> Vec<Entry> {
    let open = apps.get(id).map(|app| line("open", t!("open"), start(app, How::Person)));
    joined([open.into_iter().collect()])
}

/// The menu of the window `id` among the search's results.
#[must_use]
pub fn window(id: u64) -> Vec<Entry> {
    let close = line("close", t!("close-windows", count = 1), Action::Close(vec![id]));
    joined([vec![line("show", t!("show-window"), Action::Raise(id))], vec![close]])
}

/// The menu of an empty part of the Super menu.
#[must_use]
pub fn empty_part(desktop: &Desktop) -> Vec<Entry> {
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
    joined([lines.collect()])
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
pub fn orb(apps: &Apps, rules: Rules) -> Vec<Entry> {
    let opens = |id: &str, words: Text, icon| {
        let app = apps.get(id)?;
        Some(Line { icon: Some(Icon::Set(icon)), ..line(id, words, start(app, How::Person)) })
    };
    let system = [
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
    let leave = Line {
        id: "leave".into(),
        words: t!("leave"),
        ticked: None,
        icon: None,
        action: None,
        submenu: power(),
    };
    joined([
        vec![line("apps", t!("all-apps"), Action::AllApps)],
        system.into_iter().flatten().collect(),
        [opens("terminal", t!("terminal"), "utilities-terminal"), elevated]
            .into_iter()
            .flatten()
            .collect(),
        vec![line("search", t!("search"), Action::Search)],
        vec![leave, line("desktop", t!("desktop"), Action::Desktop)],
    ])
}

/// The menu of an app's button on the taskbar, pinned or running.
#[must_use]
pub fn button(button: &Button, apps: &Apps, desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    let close = button.open().then(|| {
        let words = t!("close-windows", count = button.windows.len());
        line("close", words, Action::Close(button.windows.clone()))
    });
    let Some(app) = button.key.launcher().and_then(|id| apps.get(id)) else {
        return joined([close.into_iter().collect()]);
    };
    let id = &app.launcher.id;
    let own = if button.key.elevated { How::Administrator } else { How::Person };
    let more = Line {
        icon: Some(Icon::App(id.clone())),
        ..line("open", Text::data(&app.launcher.name), start(app, own))
    };
    let run = administrator_line(app, rules).filter(|_| !button.key.elevated);
    joined([
        tasks(app),
        [Some(more), run, pin_line(id, Pins::Taskbar, desktop), Some(details(app))]
            .into_iter()
            .flatten()
            .collect(),
        close.into_iter().collect(),
    ])
}

/// The menu of an empty part of the taskbar.
#[must_use]
pub fn taskbar() -> Vec<Entry> {
    joined([vec![line("desktop", t!("show-desktop"), Action::Desktop)]])
}

/// The menu of `note`, which is from `sender`: its own buttons, how that
/// one's show, which is `shown`, and the ways to be done with it and with
/// `all` of theirs.
#[must_use]
pub fn notification(note: &Notification, sender: &str, shown: Show, all: Vec<u64>) -> Vec<Entry> {
    let ask = |id: &str, words: Text, ask: NoteAsk| line(id, words, Action::Notes(ask));
    let own = note.actions.iter().map(|action| {
        let icon = match action.does {
            Some(Does::OpenFolder(_)) => Some("folder-open"),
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
pub fn bell(on: bool) -> Vec<Entry> {
    let mut clear = line("clear-all", t!("clear-all"), Action::Notes(NoteAsk::ClearAll));
    clear.icon = Some(Icon::Set("list-remove"));
    let mut menu = vec![Entry::Heading(t!("do-not-disturb"))];
    menu.extend(quiet(on));
    menu.extend([Entry::Separator, Entry::Line(clear)]);
    menu
}

#[cfg(test)]
mod tests;
