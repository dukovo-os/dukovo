// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menus of the desktop: that of its icons and that of its empty
//! ground. A file has the menu that it has in Atlas, whose lines are
//! file-kit's.

use std::path::PathBuf;

use dukui::{Text, t};
use file_kit::drives::Drive;
use file_kit::menus::{self as files, Around, Does, Menu, Part, Ticked};
use settings_file::desktop::{Desktop, Sort};
use window_protocols::shell::How;

use super::{
    Action, Entry, Icon, Line, MenuName, Rules, administrator_line, edited, joined, line, start,
    tasks,
};
use crate::apps::Apps;
use crate::desktop_icons::Id;
use crate::files::Opens;
use crate::preferences::Pins;

/// The sizes the "View" menu has, the largest first.
const SIZES: [u32; 3] = [64, 48, 32];

/// What a line of these menus asks of the desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconsAct {
    /// Open these.
    Open(Vec<Id>),
    /// Type the name of this icon.
    Rename(Id),
    /// Take these off the desktop.
    Remove(Vec<Id>),
    /// Show what is known of these.
    Details(Vec<Id>),
    /// Do this with the files that are chosen, or in the Desktop folder.
    Files(Does),
    /// Have Atlas do this with what is at this path.
    Atlas(Does, String),
    /// Eject the drive that volumed calls this.
    Eject(String),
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
            IconsAct::Eject(_) => "media-eject",
            IconsAct::Files(_)
            | IconsAct::Atlas(..)
            | IconsAct::Size(_)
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
            IconsAct::Files(does) => does.key_shown(),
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
        of("on-desktop", t!("remove-from-desktop"), IconsAct::Remove(vec![Id::App(id.to_owned())]))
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

/// The menu of the chosen icons `chosen`, which are not all files.
#[must_use]
pub fn icon(chosen: &[Id], apps: &Apps, desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    let removed: Vec<Id> = chosen.iter().filter(|id| may_go(id, desktop)).cloned().collect();
    let remove = (!removed.is_empty())
        .then(|| of("remove", t!("remove-from-desktop"), IconsAct::Remove(removed)));
    let open = of("open", t!("open"), IconsAct::Open(chosen.to_vec()));
    let launchers: Option<Vec<String>> =
        chosen.iter().map(|id| id.app().map(str::to_owned)).collect();
    let [id] = chosen else {
        let pins = launchers.into_iter().flat_map(|launchers| {
            [Pins::Taskbar, Pins::SuperMenu].map(|pins| pin_all(&launchers, pins, desktop))
        });
        return joined([vec![open], pins.flatten().collect(), remove.into_iter().collect()]);
    };
    let Id::App(launcher) = id else {
        let empties = (*id == Id::Trash)
            .then(|| line("empty-trash", t!("empty-the-trash"), Opens::EmptyTrash.into()));
        return joined([
            [Some(open), empties].into_iter().flatten().collect(),
            remove.into_iter().collect(),
        ]);
    };
    let Some(app) = apps.get(launcher) else { return Vec::new() };
    let pins = [Pins::Taskbar, Pins::SuperMenu];
    let pins = pins.map(|pins| super::pin_line(launcher, pins, desktop));
    let rename = (!fixed(desktop, "items"))
        .then(|| of("rename", t!("rename"), IconsAct::Rename(id.clone())));
    // An app that runs from its developer's folder has that folder and the
    // line that removes it here too, in place of its details.
    let last = if app.is_developed() {
        [super::folder_line(app), super::remove_developed(app, rules)]
    } else {
        [Some(of("details", t!("app-details"), IconsAct::Details(vec![id.clone()]))), None]
    };
    joined([
        [Some(open), administrator_line(app, rules)].into_iter().flatten().collect(),
        tasks(app, rules),
        pins.into_iter().flatten().collect(),
        [rename, remove].into_iter().flatten().collect(),
        last.into_iter().flatten().collect(),
    ])
}

/// Whether the person may take the icon of `id` off the desktop: an app out
/// of the list, and what a switch shows by turning that off. A file goes to
/// the Trash instead.
#[must_use]
pub fn may_go(id: &Id, desktop: &Desktop) -> bool {
    match id {
        Id::App(_) => !fixed(desktop, "items"),
        id => id.switch().is_some_and(|key| !fixed(desktop, key)),
    }
}

/// The menu of `drive`, which is open.
#[must_use]
pub fn drive(drive: &Drive) -> Vec<Entry> {
    let open = of("open", t!("open"), IconsAct::Open(vec![Id::Drive(drive.said.device.clone())]));
    let eject = drive.said.name.clone().filter(|_| drive.can_be_ejected());
    let eject = eject.map(|name| of("eject", t!("eject"), IconsAct::Eject(name)));
    let asks = |id: &str, words: Text, does: Does| {
        let path = drive.path()?.to_owned();
        let icon = does.icon().map(Icon::Set);
        Some(Line { icon, ..of(id, words, IconsAct::Atlas(does, path)) })
    };
    let rename = drive
        .can_be_renamed()
        .then(|| asks("rename-drive", t!("rename-the-drive"), Does::RenameDrive))
        .flatten();
    let known = asks("properties", t!("properties"), Does::Properties);
    joined([
        [Some(open), eject].into_iter().flatten().collect(),
        [rename, known].into_iter().flatten().collect(),
    ])
}

/// The menu `menu` of files: the pictures at its top, and what is below. A
/// line asks what `asks` makes of it.
#[must_use]
pub fn of_files(menu: &Menu, asks: &dyn Fn(Does) -> Action) -> (Vec<Line>, Vec<Entry>) {
    let row = menu.row.iter().map(|line| of_file(line, asks)).collect();
    (row, entries(&menu.parts, asks))
}

/// What a line of the menu of the files on the desktop asks.
#[must_use]
pub fn of_chosen(does: Does) -> Action {
    Action::Icons(IconsAct::Files(does))
}

/// The line `line` of a menu of files, which asks what `asks` makes of it.
#[must_use]
pub fn of_file(line: &files::Line, asks: &dyn Fn(Does) -> Action) -> Line {
    Line {
        dimmed: line.refusal.is_some(),
        ticked: match line.ticked {
            Some(Ticked::Tick(on)) => Some(on),
            Some(Ticked::Dot(_)) | None => None,
        },
        icon: line.icon.map(Icon::Set),
        app: line.app.clone(),
        ..super::line(line.does.id(), line.words.clone(), asks(line.does.clone()))
    }
}

fn entries(parts: &[Part], asks: &dyn Fn(Does) -> Action) -> Vec<Entry> {
    let entry = |part: &Part| match part {
        Part::Rule => Entry::Separator,
        Part::Line(line) => match line.ticked {
            Some(Ticked::Dot(on)) => Entry::Choice(on, of_file(line, asks)),
            _ => Entry::Line(of_file(line, asks)),
        },
        Part::More { id, words, icon, parts } => {
            let icon = icon.map(Icon::Set);
            Entry::Line(Line { icon, ..under(id, words.clone(), entries(parts, asks)) })
        }
    };
    parts.iter().map(entry).collect()
}

/// A line that opens `entries`.
fn under(id: &str, words: Text, entries: Vec<Entry>) -> Line {
    Line {
        id: id.to_owned(),
        words,
        dimmed: false,
        ticked: None,
        icon: None,
        keys: None,
        app: None,
        action: None,
        submenu: entries,
    }
}

/// A line that opens `entries`, if there are any.
fn submenu(id: &str, words: Text, icon: &'static str, entries: Vec<Entry>) -> Option<Line> {
    let icon = Some(Icon::Set(icon));
    (!entries.is_empty()).then(|| Line { icon, ..under(id, words, entries) })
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

/// The menu of the empty desktop, with the lines of the Desktop folder if
/// its files show: `folder` is what is around there.
#[must_use]
pub fn ground(
    apps: &Apps,
    desktop: &Desktop,
    rules: Rules,
    folder: Option<&Around<'_>>,
) -> Vec<Entry> {
    let sorts = [
        ("sort-name", t!("sort-by-name"), Sort::Name),
        ("sort-changed", t!("sort-by-changed"), Sort::Changed),
        ("sort-kind", t!("sort-by-kind"), Sort::Kind),
        ("sort-size", t!("sort-by-size"), Sort::Size),
    ];
    let may_sort = !fixed(desktop, "items") && !fixed(desktop, "sort");
    // Apps have no size and are not changed.
    let of_files = |sort: &Sort| matches!(sort, Sort::Changed | Sort::Size);
    let sorts = sorts
        .into_iter()
        .filter(|(_, _, sort)| may_sort && (folder.is_some() || !of_files(sort)))
        .map(|(id, words, sort)| of(id, words, IconsAct::Sort(sort)));
    let app = (!fixed(desktop, "items"))
        .then(|| of("new-app", t!("app-or-program"), IconsAct::AddDialog).into());
    let made = folder.and_then(Around::news).map_or_else(Vec::new, |news| match news {
        Part::More { parts, .. } => entries(&parts, &of_chosen),
        part => entries(&[part], &of_chosen),
    });
    let asks = |does: [Does; 2]| {
        let lines =
            folder.into_iter().flat_map(|folder| does.clone().map(|does| folder.line(does)));
        lines.map(|line| of_file(&line, &of_chosen)).collect::<Vec<_>>()
    };
    let path = folder.and_then(Around::folder).map(PathBuf::from);
    let terminal = apps.get("terminal").map(|app| {
        let start = path.clone().map_or_else(|| start(app, How::Person), Action::Terminal);
        let open = line("terminal", t!("open-in-terminal"), start);
        Line { icon: Some(Icon::Set("utilities-terminal")), ..open }
    });
    let atlas = path.map(|path| {
        let open = line("atlas", t!("open-in-atlas"), Opens::Folder(path).into());
        Line { icon: Some(Icon::Set("folder")), ..open }
    });
    let view = submenu("view", t!("view"), "view-grid", view(desktop));
    let sort = submenu("sort", t!("sort-by"), "view-sort", joined([sorts.collect()]));
    let new = [made, app.into_iter().collect()];
    let new = submenu("new", t!("new-on-desktop"), "list-add", joined(new));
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
        new.into_iter().chain(asks([Does::Paste, Does::Undo])).collect(),
        [terminal, atlas].into_iter().flatten().collect(),
        pages.into_iter().flatten().collect(),
    ];
    edited(MenuName::Desktop, groups, desktop)
}

#[cfg(test)]
mod tests;
