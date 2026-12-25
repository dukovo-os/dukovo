// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeMap;

use launchers::{Launcher, System, Task};

use super::*;
use crate::text::{Language, english};

/// The system's Terminal, which has a task of its own, and a bundle `a/x`.
fn apps() -> Apps {
    let launcher = |id: &str, name: &str| Launcher {
        id: id.into(),
        name: name.into(),
        listed: true,
        ..Launcher::default()
    };
    let tasks = vec![Task { id: "new".into(), name: "New window".into() }];
    let terminal = System {
        launcher: Launcher { tasks, ..launcher("terminal", "Terminal") },
        program: "/system/commands/x".into(),
        arguments: vec![],
        task_arguments: BTreeMap::new(),
        pages: Vec::new(),
    };
    Apps::join(&[launcher("a/x", "Alpha")], &[terminal], &[], &Language::new("en"))
}

fn rules() -> Rules {
    Rules { administrator: true, uninstall: true, settings: true, update: false }
}

fn words(menu: &[Entry]) -> Vec<String> {
    menu.iter()
        .map(|entry| match entry {
            Entry::Line(line) | Entry::Choice(_, line) => english(&line.words),
            Entry::Heading(words) => english(words),
            Entry::Separator => "-".into(),
        })
        .collect()
}

fn under<'a>(menu: &'a [Entry], id: &str) -> &'a [Entry] {
    let found = menu.iter().find_map(|entry| match entry {
        Entry::Line(line) if line.id == id => Some(&line.submenu),
        _ => None,
    });
    found.map_or(&[], Vec::as_slice)
}

fn fixing(keys: &[&str]) -> Desktop {
    let mut desktop = Desktop::default();
    let fixed = keys.iter().map(|key| format!("\"{key}\"")).collect::<Vec<_>>().join(",");
    let _ = desktop.lay(
        "the system's",
        &format!("{{\"fixed\": [{fixed}]}}"),
        settings_file::desktop::Whose::System,
    );
    desktop
}

#[test]
fn an_icons_menu_has_what_can_be_done_with_one() {
    let ids = ["terminal".to_owned()];
    let menu = icon(&ids, &apps(), &Desktop::default(), rules());
    assert_eq!(
        words(&menu),
        [
            "Open",
            "Run as administrator",
            "-",
            "New window",
            "-",
            "Unpin from the taskbar",
            "Unpin from Super menu",
            "-",
            "Rename",
            "Remove from the desktop",
            "-",
            "App details"
        ]
    );
}

#[test]
fn the_icon_of_an_app_in_its_developers_folder_has_the_line_that_removes_it() {
    const NOTES: &str = "org.a.notes.dev/main";
    let notes = Launcher { id: NOTES.into(), name: "Notes".into(), ..Launcher::default() };
    let apps = Apps::join(&[notes], &[], &[], &Language::new("en"));
    let menu = |rules| icon(&[NOTES.to_owned()], &apps, &Desktop::default(), rules);
    let shown = menu(rules());
    assert!(!words(&shown).contains(&"App details".to_owned()));
    let Some(Entry::Line(last)) = shown.last() else { panic!("no last line") };
    assert_eq!(english(&last.words), "Remove it...");
    assert_eq!(last.action, Some(Action::Uninstall(NOTES.into())));
    let may_not = menu(Rules { uninstall: false, ..rules() });
    assert!(!words(&may_not).contains(&"Remove it...".to_owned()));
}

#[test]
fn a_menu_of_several_icons_opens_pins_and_removes_them() {
    let ids = ["terminal".to_owned(), "a/x".to_owned()];
    let menu = icon(&ids, &apps(), &Desktop::default(), rules());
    assert_eq!(
        words(&menu),
        ["Open", "-", "Pin to the taskbar", "Pin to Super menu", "-", "Remove from the desktop"]
    );
    let pinned = menu.iter().find_map(|entry| match entry {
        Entry::Line(line) if line.id == "pin-taskbar" => line.action.clone(),
        _ => None,
    });
    let unpinned = vec!["a/x".to_owned()];
    assert_eq!(pinned, Some(Action::Icons(IconsAct::Pin(Pins::Taskbar, unpinned))));
}

#[test]
fn the_empty_desktops_menu_has_view_sort_new_and_the_terminal() {
    let menu = ground(&apps(), &Desktop::default(), rules());
    let own = ["View", "Sort by", "-", "New", "-", "Open in Terminal", "-"];
    let pages =
        ["Change wallpaper...", "Display settings", "Desktop settings", "-", "Edit this menu"];
    assert_eq!(words(&menu), [&own[..], &pages].concat());
    assert_eq!(
        words(under(&menu, "view")),
        [
            "Large icons",
            "Medium icons",
            "Small icons",
            "-",
            "Line up on a grid",
            "Arrange by itself",
            "-",
            "Show icons on the desktop"
        ]
    );
    assert_eq!(words(under(&menu, "sort")), ["Name", "Kind"]);
    assert_eq!(words(under(&menu, "new")), ["App or program..."]);
    let dot = |entry: &Entry| match entry {
        Entry::Choice(chosen, _) => Some(*chosen),
        _ => None,
    };
    let dots: Vec<bool> = under(&menu, "view").iter().filter_map(dot).collect();
    assert_eq!(dots, [false, true, false]);
}

#[test]
fn what_a_fixed_key_decides_has_no_line() {
    let fixed = fixing(&["icons.items", "icons.size", "icons.grid"]);
    let without = Rules { settings: false, ..rules() };
    let menu = ground(&apps(), &fixed, without);
    assert_eq!(words(&menu), ["View", "-", "Open in Terminal", "-", "Edit this menu"]);
    assert_eq!(
        words(under(&menu, "view")),
        ["Arrange by itself", "-", "Show icons on the desktop"]
    );
    let ids = ["a/x".to_owned()];
    let menu = icon(&ids, &apps(), &fixed, rules());
    assert_eq!(
        words(&menu),
        ["Open", "-", "Pin to the taskbar", "Pin to Super menu", "-", "App details"]
    );
    assert!(add_line("a/x", &fixed).is_none());
    let all = ["items", "size", "grid", "arrange", "show", "sort"].map(|k| format!("icons.{k}"));
    let all = fixing(&all.each_ref().map(String::as_str));
    let menu = ground(&apps(), &all, without);
    assert_eq!(words(&menu), ["Open in Terminal", "-", "Edit this menu"]);
}
