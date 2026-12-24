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

/// The IDs of the lines, a separator as "-", tasks left out.
fn ids(menu: &[Entry]) -> Vec<&str> {
    menu.iter()
        .filter_map(|entry| match entry {
            Entry::Line(line) | Entry::Choice(_, line) => {
                (!line.id.starts_with("task:")).then_some(line.id.as_str())
            }
            Entry::Heading(_) => None,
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
        [
            "open",
            "-",
            "-",
            "pin-menu",
            "pin-taskbar",
            "add-to-desktop",
            "-",
            "details",
            "uninstall"
        ]
    );
    let tasks = menu.iter().filter(|e| matches!(e, Entry::Line(l) if l.id.starts_with("task:")));
    assert_eq!(tasks.count(), TASKS_MOST);
    let menu = app("terminal", &apps, &desktop, rules);
    assert_eq!(
        ids(&menu),
        [
            "open",
            "run-as-administrator",
            "-",
            "pin-menu",
            "pin-taskbar",
            "remove-from-desktop",
            "-",
            "details"
        ]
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
}

/// The taskbar's menu on screen 1, which three layouts suit.
fn bar(arranged: bool, windows: bool) -> Vec<Entry> {
    let layouts = &[Layout::Halves, Layout::TwoThirds, Layout::Middle];
    taskbar(super::Desk { screen: ScreenId(1), arranged, layouts, windows })
}

#[test]
fn the_taskbar_s_menu_shows_every_window_and_lays_them_out_or_puts_them_back() {
    let menu = bar(false, true);
    assert_eq!(ids(&menu), ["every-window", "desktop", "arrange"]);
    assert_eq!(
        found(&menu, "every-window").action.as_ref().map(Action::keys),
        Some(&["Super+W"][..])
    );
    let arrange = found(&menu, "arrange");
    assert_eq!(english(&arrange.words), "Arrange the windows");
    assert_eq!(ids(&arrange.submenu), ["halves", "two-thirds", "middle"]);
    let halves = found(&arrange.submenu, "halves");
    assert_eq!(halves.action, Some(Action::Arrange(ScreenId(1), Some(Layout::Halves))));
    assert!(!halves.dimmed);
    let back = bar(true, true);
    let back = &found(&back, "arrange").submenu;
    assert_eq!(ids(back), ["halves", "two-thirds", "middle", "-", "back"]);
    assert_eq!(found(back, "back").action, Some(Action::Arrange(ScreenId(1), None)));
    let none = bar(false, false);
    assert!(found(&found(&none, "arrange").submenu, "halves").dimmed, "there is no window");
    let unknown = super::Desk { screen: ScreenId(1), arranged: false, layouts: &[], windows: true };
    assert_eq!(ids(&taskbar(unknown)), ["every-window", "desktop"]);
}

#[test]
fn a_desktop_s_menu_leaves_out_what_cannot_be_done() {
    let screen = ScreenId(1);
    let desktop = |screen, place, count| super::desktop(screen, place, count, false);
    let middle = desktop(screen, 1, 3);
    assert_eq!(ids(&middle), ["go", "name", "-", "left", "right", "-", "close"]);
    let keys = |id| found(&middle, id).action.as_ref().map(Action::keys);
    assert_eq!(
        [keys("go"), keys("name"), keys("close")],
        [Some(&["Enter"][..]), Some(&["F2"][..]), Some(&["Delete"][..])]
    );
    assert_eq!(found(&middle, "left").action, Some(Action::Row(screen, RowAct::Move(1, 0))));
    assert_eq!(found(&middle, "right").action, Some(Action::Row(screen, RowAct::Move(1, 2))));
    assert_eq!(ids(&desktop(screen, 0, 2)), ["go", "name", "-", "right", "-", "close"]);
    assert_eq!(ids(&desktop(screen, 0, 1)), ["go", "name"]);
}

#[test]
fn in_a_row_read_from_the_right_a_desktop_moves_the_way_it_is_seen_to() {
    let screen = ScreenId(1);
    let middle = super::desktop(screen, 1, 3, true);
    assert_eq!(found(&middle, "left").action, Some(Action::Row(screen, RowAct::Move(1, 2))));
    assert_eq!(found(&middle, "right").action, Some(Action::Row(screen, RowAct::Move(1, 0))));
    let first = super::desktop(screen, 0, 2, true);
    assert_eq!(ids(&first), ["go", "name", "-", "left", "-", "close"], "it is the rightmost");
}

#[test]
fn the_desktops_button_s_menu_lists_them_with_the_one_that_shows_ticked() {
    let names = |count: usize| (0..count).map(|at| Text::data(&format!("d{at}"))).collect();
    let menu = desktops(ScreenId(1), names(3), 1, 16);
    assert_eq!(
        ids(&menu),
        ["desktop:0", "desktop:1", "desktop:2", "-", "new", "name", "close", "-", "every-desktop"]
    );
    assert_eq!(found(&menu, "desktop:1").ticked, Some(true));
    assert_eq!(found(&menu, "desktop:0").ticked, Some(false));
    let close = Action::Row(ScreenId(1), RowAct::CloseShown(1));
    assert!(close.keys().is_empty(), "Delete does not reach the taskbar");
    assert_eq!(found(&menu, "close").action, Some(close));
    let full = desktops(ScreenId(1), names(16), 0, 16);
    assert!(!ids(&full).contains(&"new"), "a row holds no more");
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
            work: None,
            administrator: true,
        };
        let list = buttons(&inputs, ScreenId(1), 0);
        button(&list[0], &apps, &Desktop::default(), &Folders::default(), rules())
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
        ["own:play", "own:later", "-", "banners", "quietly", "off", "-", "remove", "remove-all"]
    );
    let holds = menu.iter().filter(|entry| matches!(entry, Entry::Choice(true, _)));
    assert_eq!(ids(&holds.cloned().collect::<Vec<_>>()), ["quietly"]);
    assert!(matches!(menu[3], Entry::Heading(_)), "it stands over the choice");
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

#[test]
fn a_system_programs_administrator_task_asks_for_one_and_replaces_the_line() {
    let task = |id: &str, name: &str| Task { id: id.into(), name: name.into() };
    let launcher = Launcher {
        id: "terminal".into(),
        name: "Terminal".into(),
        everyones: true,
        tasks: vec![
            task("window", "New window"),
            task("administrator", "New window as administrator"),
        ],
        ..Launcher::default()
    };
    let system = System {
        launcher,
        program: "/system/commands/terminal".into(),
        arguments: vec![],
        task_arguments: BTreeMap::new(),
    };
    let apps = Apps::join(&[], &[system], &Language::new("en"));
    let desktop = Desktop::default();
    let menu = app("terminal", &apps, &desktop, rules());
    assert!(ids(&menu).contains(&"run-as-administrator"), "the Super menu keeps its line");
    let history = History::default();
    let pins = vec!["terminal".to_owned()];
    let inputs = Inputs {
        pins: &pins,
        apps: &apps,
        windows: &[],
        history: &history,
        work: None,
        administrator: true,
    };
    let pinned = buttons(&inputs, ScreenId(1), 0);
    let menu = button(&pinned[0], &apps, &desktop, &Folders::default(), rules());
    assert!(!ids(&menu).contains(&"run-as-administrator"));
    let asks = found(&menu, "task:administrator");
    assert_eq!(asks.icon, Some(Icon::Set("shield")));
    assert!(matches!(&asks.action, Some(Action::Start { how: How::Administrator, .. })));
    let standard = Rules { administrator: false, ..rules() };
    let menu = button(&pinned[0], &apps, &desktop, &Folders::default(), standard);
    assert!(menu.iter().all(|e| !matches!(e, Entry::Line(l) if l.id == "task:administrator")));
}

#[test]
fn atlas_has_its_own_list_and_never_runs_as_the_administrator() {
    let tasks = ["window", "home", "here", "work", "empty-trash"];
    let tasks = tasks.map(|id| Task { id: id.into(), name: id.into() }).to_vec();
    let atlas = System {
        launcher: Launcher {
            id: ATLAS.into(),
            name: "Atlas".into(),
            listed: true,
            everyones: true,
            tasks,
            ..Launcher::default()
        },
        program: "/system/commands/atlas".into(),
        arguments: vec![],
        task_arguments: BTreeMap::new(),
    };
    let apps = Apps::join(&[], &[atlas], &Language::new("en"));
    let desktop = Desktop::default();
    let menu = app(ATLAS, &apps, &desktop, rules());
    let shown = menu.iter().filter_map(|entry| match entry {
        Entry::Line(line) => line.id.strip_prefix("task:"),
        _ => None,
    });
    assert_eq!(shown.collect::<Vec<_>>(), ["work", "empty-trash"]);
    assert!(!ids(&menu).contains(&"run-as-administrator"));
    let history = History::default();
    let pins = vec![ATLAS.to_owned()];
    let inputs = Inputs {
        pins: &pins,
        apps: &apps,
        windows: &[],
        history: &history,
        work: None,
        administrator: true,
    };
    let pinned = buttons(&inputs, ScreenId(1), 0);
    let menu = button(&pinned[0], &apps, &desktop, &Folders::default(), rules());
    assert_eq!(ids(&menu), ["work", "empty-trash", "-", "open", "pin-taskbar", "details"]);
    assert_eq!(english(&found(&menu, "open").words), "New window");
}
