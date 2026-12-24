// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menus of the desktop: that of its icons and that of its empty
//! ground.

use dukui::{Text, t};
use settings_file::desktop::{Desktop, Sort};
use window_protocols::shell::How;

use super::{
    Action, Entry, Icon, Line, MenuName, Rules, administrator_line, edited, joined, line, start,
    tasks,
};
use crate::apps::Apps;
use crate::preferences::Pins;

/// The sizes the "View" menu has, the largest first.
const SIZES: [u32; 3] = [64, 48, 32];

/// What a line of these menus asks of the desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconsAct {
    /// Open these apps.
    Open(Vec<String>),
    /// Type the name of this icon.
    Rename(String),
    /// Take these off the desktop.
    Remove(Vec<String>),
    /// Show what is known of this app.
    Details(String),
    /// Put this app on the desktop.
    Add(String),
    /// Pin these apps.
    Pin(Pins, Vec<String>),
    /// Have the icons this large.
    Size(u32),
    /// Have them go to the cells of a grid, or not.
    Grid(bool),
    /// Have them kept in order with no gaps, or not.
    Arrange(bool),
    /// Show them, or not.
    Show(bool),
    /// Put them in this order once.
    Sort(Sort),
    /// Ask which app to add.
    AddDialog,
}

impl IconsAct {
    /// The icon of a line that asks it.
    pub(super) fn icon(&self) -> Option<&'static str> {
        Some(match self {
            IconsAct::Open(_) | IconsAct::AddDialog => "folder-open",
            IconsAct::Rename(_) => "edit-rename",
            IconsAct::Remove(_) => "list-remove",
            IconsAct::Details(_) => "dialog-information",
            IconsAct::Add(_) => "list-add",
            IconsAct::Pin(..) => "pin",
            IconsAct::Size(_)
            | IconsAct::Grid(_)
            | IconsAct::Arrange(_)
            | IconsAct::Show(_)
            | IconsAct::Sort(_) => return None,
        })
    }

    /// The key that asks it on the desktop.
    pub(super) fn key(&self) -> Option<&'static str> {
        match self {
            IconsAct::Open(_) => Some("Enter"),
            IconsAct::Rename(_) => Some("F2"),
            IconsAct::Remove(_) => Some("Delete"),
            IconsAct::Details(_) => Some("Alt+Enter"),
            _ => None,
        }
    }
}

/// Whether the key `icons`.`key` is fixed for everyone.
#[must_use]
pub fn fixed(desktop: &Desktop, key: &str) -> bool {
    desktop.is_fixed(&format!("icons.{key}"))
}

fn of(id: &str, words: Text, act: IconsAct) -> Line {
    line(id, words, Action::Icons(act))
}

/// The line that puts the app `id` on the desktop or takes it off, for
/// the menu of an app elsewhere; none where the list is fixed.
pub(super) fn add_line(id: &str, desktop: &Desktop) -> Option<Line> {
    let there = desktop.icons.items.iter().any(|item| item.launcher == id);
    let made = if there {
        of("on-desktop", t!("remove-from-desktop"), IconsAct::Remove(vec![id.to_owned()]))
    } else {
        of("on-desktop", t!("add-to-desktop"), IconsAct::Add(id.to_owned()))
    };
    // The keys of the desktop are not this menu's.
    let made = Line { keys: None, ..made };
    (!fixed(desktop, "items")).then_some(made)
}

/// The pins that not every one of `ids` has yet.
fn pin_all(ids: &[String], pins: Pins, desktop: &Desktop) -> Option<Line> {
    let (name, key, words) = match pins {
        Pins::Taskbar => ("pin-taskbar", "taskbar.pinned", t!("pin-to-taskbar")),
        Pins::SuperMenu => ("pin-menu", "super_menu.pinned", t!("pin-to-menu")),
    };
    let without: Vec<String> =
        ids.iter().filter(|id| !pins.of(desktop).contains(id)).cloned().collect();
    let may = !without.is_empty() && !desktop.is_fixed(key);
    may.then(|| of(name, words, IconsAct::Pin(pins, without)))
}

/// The menu of the chosen icons, of which `chosen` are the launchers' IDs.
#[must_use]
pub fn icon(chosen: &[String], apps: &Apps, desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    let remove = (!fixed(desktop, "items"))
        .then(|| of("remove", t!("remove-from-desktop"), IconsAct::Remove(chosen.to_vec())));
    let open = of("open", t!("open"), IconsAct::Open(chosen.to_vec()));
    let pins = [Pins::Taskbar, Pins::SuperMenu];
    let [id] = chosen else {
        let pins = pins.map(|pins| pin_all(chosen, pins, desktop));
        return joined([
            vec![open],
            pins.into_iter().flatten().collect(),
            remove.into_iter().collect(),
        ]);
    };
    let Some(app) = apps.get(id) else { return Vec::new() };
    let pins = pins.map(|pins| super::pin_line(id, pins, desktop));
    let rename = (!fixed(desktop, "items"))
        .then(|| of("rename", t!("rename"), IconsAct::Rename(id.clone())));
    // An app that runs from its developer's folder has the line that removes
    // it here too, in place of its details.
    let last = if app.is_developed() {
        super::remove_developed(app, rules)
    } else {
        Some(of("details", t!("app-details"), IconsAct::Details(id.clone())))
    };
    joined([
        [Some(open), administrator_line(app, rules)].into_iter().flatten().collect(),
        tasks(app, rules),
        pins.into_iter().flatten().collect(),
        [rename, remove].into_iter().flatten().collect(),
        last.into_iter().collect(),
    ])
}

/// A line that opens `entries`, if there are any.
fn submenu(id: &str, words: Text, icon: &'static str, entries: Vec<Entry>) -> Option<Line> {
    (!entries.is_empty()).then(|| Line {
        id: id.to_owned(),
        words,
        dimmed: false,
        ticked: None,
        icon: Some(Icon::Set(icon)),
        keys: None,
        action: None,
        submenu: entries,
    })
}

/// What "View" holds.
fn view(desktop: &Desktop) -> Vec<Entry> {
    let icons = &desktop.icons;
    let free = |key: &str| !fixed(desktop, key);
    let sizes = SIZES.iter().filter(|_| free("size")).map(|&size| {
        let (id, words) = match size {
            64 => ("large", t!("icons-large")),
            48 => ("medium", t!("icons-medium")),
            _ => ("small", t!("icons-small")),
        };
        Entry::Choice(icons.size == size, of(id, words, IconsAct::Size(size)))
    });
    let ticked =
        |id: &str, words, on, act| Entry::Line(Line { ticked: Some(on), ..of(id, words, act) });
    let grid = free("grid")
        .then(|| ticked("grid", t!("line-up"), icons.grid, IconsAct::Grid(!icons.grid)));
    let arrange = free("arrange").then(|| {
        ticked("arrange", t!("arrange-by-itself"), icons.arrange, IconsAct::Arrange(!icons.arrange))
    });
    let show = free("show")
        .then(|| ticked("show", t!("show-icons"), icons.show, IconsAct::Show(!icons.show)));
    joined([
        sizes.collect(),
        [grid, arrange].into_iter().flatten().collect(),
        show.into_iter().collect(),
    ])
}

/// The menu of the empty desktop.
#[must_use]
pub fn ground(apps: &Apps, desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    let sorts = [
        ("sort-name", t!("sort-by-name"), Sort::Name),
        ("sort-kind", t!("sort-by-kind"), Sort::Kind),
    ];
    let may_sort = !fixed(desktop, "items") && !fixed(desktop, "sort");
    let sorts = sorts.into_iter().filter(|_| may_sort);
    let sorts = sorts.map(|(id, words, sort)| of(id, words, IconsAct::Sort(sort)));
    let new = (!fixed(desktop, "items"))
        .then(|| of("new-app", t!("app-or-program"), IconsAct::AddDialog));
    let terminal = apps.get("terminal").map(|app| {
        let open = line("terminal", t!("open-in-terminal"), start(app, How::Person));
        Line { icon: Some(Icon::Set("utilities-terminal")), ..open }
    });
    let view = submenu("view", t!("view"), "view-grid", view(desktop));
    let sort = submenu("sort", t!("sort-by"), "view-sort", joined([sorts.collect()]));
    let new = submenu("new", t!("new-on-desktop"), "list-add", joined([new.into_iter().collect()]));
    let page = |id: &str, words: Text, page: &str, icon| {
        super::page(id, words, page, rules).map(|line| Line { icon: Some(Icon::Set(icon)), ..line })
    };
    let pages = [
        page("wallpaper", t!("change-wallpaper"), "wallpaper", "image-x-generic"),
        page("display", t!("display-settings"), "display", "computer"),
        page("settings", t!("desktop-settings"), "desktop", "preferences-system"),
    ];
    let groups = vec![
        [view, sort].into_iter().flatten().collect(),
        new.into_iter().collect(),
        terminal.into_iter().collect(),
        pages.into_iter().flatten().collect(),
    ];
    edited(MenuName::Desktop, groups, desktop)
}

#[cfg(test)]
mod tests;
