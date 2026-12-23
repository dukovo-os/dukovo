// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeMap;

use launchers::{Launcher, System, Task};
use notifications::ROOT;
use window_protocols::shell::ScreenId;

use super::*;
use crate::taskbar::{History, Inputs, buttons};
use crate::text::Language;
use crate::text::english;

/// The system's apps of the menus, a person's bundle `a/x` with nine tasks
/// and everyone's `e/x`.
fn apps() -> Apps {
    let launcher = |id: &str, name: &str| Launcher {
        id: id.into(),
        name: name.into(),
        listed: true,
        ..Launcher::default()
    };
    let system = |id, name| System {
        launcher: Launcher { everyones: true, ..launcher(id, name) },
        program: "/system/commands/x".into(),
        arguments: vec![],
        task_arguments: BTreeMap::new(),
    };
    let tasks = (0..9).map(|n| Task { id: format!("t{n}"), name: format!("Task {n}") }).collect();
    let own = Launcher { tasks, ..launcher("a/x", "Alpha") };
    let everyones = Launcher { everyones: true, ..launcher("e/x", "Echo") };
    let systems =
        [("terminal", "Terminal"), ("logs", "Logs"), ("network", "Network"), ("disks", "Disks")];
    Apps::join(&[own, everyones], &systems.map(|(id, name)| system(id, name)), &Language::new("en"))
}

fn rules() -> Rules {
    Rules { administrator: true, uninstall: true }
}

/// The IDs of the lines, a separator as "-", a heading as "#" and a choice
/// that does not hold as "o", tasks left out.
fn ids(menu: &[Entry]) -> Vec<&str> {
    menu.iter()
        .filter_map(|entry| match entry {
            Entry::Line(line) => (!line.id.starts_with("task:")).then_some(line.id.as_str()),
            Entry::Choice(true, line) => Some(line.id.as_str()),
            Entry::Choice(false, _) => Some("o"),
            Entry::Heading(_) => Some("#"),
            Entry::Separator => Some("-"),
        })
        .collect()
}

fn found<'a>(menu: &'a [Entry], id: &str) -> &'a Line {
    menu.iter()
        .find_map(|entry| match entry {
            Entry::Line(line) if line.id == id => Some(line),
            _ => None,
        })
        .unwrap()
}

#[test]
fn an_apps_menu_has_what_can_be_done_with_it() {
    let (apps, desktop, rules) = (apps(), Desktop::default(), rules());
    let menu = app("a/x", &apps, &desktop, rules);
    assert_eq!(
        ids(&menu),
        ["open", "-", "-", "pin-menu", "pin-taskbar", "-", "details", "uninstall"]
    );
    let tasks = menu.iter().filter(|e| matches!(e, Entry::Line(l) if l.id.starts_with("task:")));
    assert_eq!(tasks.count(), TASKS_MOST);
    let menu = app("terminal", &apps, &desktop, rules);
    assert_eq!(
        ids(&menu),
        ["open", "run-as-administrator", "-", "pin-menu", "pin-taskbar", "-", "details"]
    );
    assert_eq!(found(&menu, "run-as-administrator").icon, Some(Icon::Set("shield")));
    assert_eq!(english(&found(&menu, "pin-menu").words), "Unpin from Super menu");
    assert_eq!(english(&found(&menu, "pin-taskbar").words), "Unpin from the taskbar");
    assert!(app("gone/x", &apps, &desktop, rules).is_empty());
}

#[test]
fn what_the_rules_and_fixed_keys_forbid_is_left_out() {
    let apps = apps();
    let guest = Rules { administrator: false, uninstall: false };
    let standard = Rules { administrator: false, ..rules() };
    for (rules, id, removes) in [
        (rules(), "a/x", true),
        (guest, "a/x", false),
        (standard, "a/x", true),
        (standard, "e/x", false),
    ] {
        let menu = app(id, &apps, &Desktop::default(), rules);
        assert_eq!(ids(&menu).contains(&"uninstall"), removes, "{rules:?} {id}");
    }
    let menu = app("terminal", &apps, &Desktop::default(), standard);
    assert!(!ids(&menu).contains(&"run-as-administrator"));
    let mut fixed = Desktop::default();
    fixed.fixed.extend(["taskbar.pinned", "super_menu.show_all"].map(String::from));
    assert!(!ids(&app("a/x", &apps, &fixed, rules())).contains(&"pin-taskbar"));
    assert_eq!(ids(&empty_part(&fixed)), ["show-pinned", "show-recent"]);
}

#[test]
fn an_empty_part_ticks_what_shows_and_a_line_turns_it_over() {
    let mut desktop = Desktop::default();
    desktop.super_menu.show_recent = false;
    let menu = empty_part(&desktop);
    let recent = found(&menu, "show-recent");
    assert_eq!(
        (recent.ticked, &recent.action),
        (Some(false), &Some(Action::Show(Part::Recent, true)))
    );
    assert_eq!(found(&menu, "show-pinned").ticked, Some(true));
}

#[test]
fn the_super_buttons_menu_shows_only_what_exists() {
    let menu = orb(&apps(), rules());
    assert_eq!(
        ids(&menu),
        [
            "apps",
            "-",
            "logs",
            "network",
            "disks",
            "-",
            "terminal",
            "terminal-administrator",
            "-",
            "search",
            "-",
            "leave",
            "desktop"
        ]
    );
    let leave = found(&menu, "leave");
    assert_eq!(leave.action, None);
    assert_eq!(
        ids(&leave.submenu),
        ["lock", "switch", "sign-out", "-", "sleep", "restart", "shut-down"]
    );
    let bare = orb(&Apps::default(), Rules::default());
    assert_eq!(ids(&bare), ["apps", "-", "search", "-", "leave", "desktop"]);
}

#[test]
fn the_other_menus_have_their_lines() {
    let (apps, desktop) = (apps(), Desktop::default());
    assert_eq!(ids(&account()), ["lock", "switch", "sign-out"]);
    assert_eq!(ids(&recent("a/x", &apps, &desktop)), ["open", "pin-menu", "-", "forget", "clear"]);
    assert_eq!(ids(&recent("terminal", &apps, &desktop)), ["open", "-", "forget", "clear"]);
    assert_eq!(ids(&place("terminal", &apps)), ["open"]);
    assert!(place("help", &apps).is_empty());
    assert_eq!(ids(&taskbar()), ["desktop"]);
}

#[test]
fn a_buttons_menu_has_the_tasks_the_app_and_its_windows() {
    let apps = apps();
    let menu_of = |launcher: Option<&str>, count: u64| {
        let windows: Vec<_> = (1..=count)
            .map(|id| window_protocols::client::ShellWindow {
                id,
                launcher: launcher.map(str::to_owned),
                screen: Some(ScreenId(1)),
                ..Default::default()
            })
            .collect();
        let mut history = History::default();
        history.windows(&windows, std::time::Instant::now());
        let pins = launcher.map(str::to_owned).into_iter().collect::<Vec<_>>();
        let inputs = Inputs {
            pins: &pins,
            apps: &apps,
            windows: &windows,
            history: &history,
            administrator: true,
        };
        let list = buttons(&inputs, ScreenId(1), 0);
        button(&list[0], &apps, &Desktop::default(), rules())
    };
    let menu = menu_of(Some("a/x"), 3);
    assert_eq!(ids(&menu), ["-", "open", "pin-taskbar", "details", "-", "close"]);
    assert_eq!(english(&found(&menu, "open").words), "Alpha");
    // The app's own icon is on its line and on its tasks.
    let own = Some(Icon::App("a/x".into()));
    let lines = menu.iter().filter_map(|entry| match entry {
        Entry::Line(line) if line.icon == own => Some(line.id.as_str()),
        _ => None,
    });
    assert_eq!(lines.filter(|id| id.starts_with("task:")).count(), TASKS_MOST);
    assert_eq!(found(&menu, "open").icon, own);
    assert_eq!(found(&menu, "close").icon, None);
    assert_eq!(english(&found(&menu, "close").words), "Close all 3 windows");
    assert_eq!(english(&found(&menu_of(Some("a/x"), 1), "close").words), "Close window");
    let pinned = menu_of(Some("terminal"), 0);
    assert_eq!(ids(&pinned), ["open", "run-as-administrator", "pin-taskbar", "details"]);
    assert_eq!(ids(&menu_of(None, 1)), ["close"]);
}

#[test]
fn a_windows_menu_shows_it_or_closes_it() {
    let menu = window(7);
    assert_eq!(ids(&menu), ["show", "-", "close"]);
    assert_eq!(found(&menu, "show").action, Some(Action::Raise(7)));
    assert_eq!(found(&menu, "close").action, Some(Action::Close(vec![7])));
}

#[test]
fn a_notification_s_menu_has_its_own_buttons_the_choice_that_holds_and_the_ways_to_be_done() {
    let button = |id: &str, label: &str, does| notifications::Action {
        id: id.into(),
        label: label.into(),
        does,
    };
    let mosaic = Notification {
        id: 3,
        name: "mosaic".into(),
        actions: vec![button("play", "Play it", None), button("later", "Later", None)],
        open: Some("play".into()),
        ..Notification::default()
    };
    let menu = notification(&mosaic, "Mine Mosaic", Show::Center, vec![3, 1]);
    assert_eq!(
        ids(&menu),
        ["own:play", "own:later", "-", "#", "o", "quietly", "o", "-", "remove", "remove-all"]
    );
    let heading = menu.iter().find_map(|entry| match entry {
        Entry::Heading(words) => Some(english(words)),
        _ => None,
    });
    assert_eq!(heading.as_deref(), Some("From Mine Mosaic"));
    let play = found(&menu, "own:play");
    assert_eq!(play.icon, Some(Icon::Set("folder-open")), "it is what a press on it does");
    assert_eq!(play.action, Some(Action::Notes(NoteAsk::Press(3, "play".into()))));
    assert_eq!(found(&menu, "own:later").icon, None);
    let remove = found(&menu, "remove").action.as_ref().unwrap();
    assert_eq!((remove, remove.key_here()), (&Action::Notes(NoteAsk::Remove(3)), Some("Delete")));
    let all = found(&menu, "remove-all").action.as_ref().unwrap();
    assert_eq!((all, all.key_here()), (&Action::Notes(NoteAsk::Clear(vec![3, 1])), None));

    let eject = button("eject", "Eject again", Some(Does::Eject("HOLIDAY".into())));
    let usb = Notification {
        user: Some(ROOT),
        app: Some("USB".into()),
        actions: vec![eject],
        ..Notification::default()
    };
    let menu = notification(&usb, "USB", Show::Banner, vec![]);
    assert_eq!(found(&menu, "own:eject").icon, Some(Icon::Set("media-eject")));
    // The choice is about all of the system's.
    let heading =
        |entry: &Entry| matches!(entry, Entry::Heading(w) if english(w) == "From the system");
    assert!(menu.iter().any(heading));
}
