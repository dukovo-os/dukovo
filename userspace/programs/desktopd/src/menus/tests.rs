// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeMap;

use launchers::{Launcher, System, Task};
use settings_file::desktop::Whose;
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
        pages: Vec::new(),
    };
    let tasks = (0..9).map(|n| Task { id: format!("t{n}"), name: format!("Task {n}") }).collect();
    let own = Launcher { tasks, ..launcher("a/x", "Alpha") };
    let everyones = Launcher { everyones: true, ..launcher("e/x", "Echo") };
    let systems =
        [("terminal", "Terminal"), ("logs", "Logs"), ("network", "Network"), ("disks", "Disks")];
    let mine = launchers::own::Own {
        file: "mine".into(),
        name: "Mine".into(),
        ..launchers::own::Own::default()
    };
    let systems = systems.map(|(id, name)| system(id, name));
    Apps::join(&[own, everyones], &systems, &[mine], &Language::new("en"))
}

fn rules() -> Rules {
    Rules { administrator: true, uninstall: true, settings: true }
}

/// The IDs of the lines, a separator as "-", tasks left out.
fn ids(menu: &[Entry]) -> Vec<&str> {
    menu.iter()
        .filter_map(|entry| match entry {
            Entry::Line(line) => (!line.id.starts_with("task:")).then_some(line.id.as_str()),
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
            "start-at-sign-in",
            "-",
            "details",
            "uninstall",
            "-",
            "edit-menu"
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
            "start-at-sign-in",
            "-",
            "details",
            "-",
            "edit-menu"
        ]
    );
    assert_eq!(found(&menu, "run-as-administrator").icon, Some(Icon::Set("shield")));
    assert_eq!(english(&found(&menu, "pin-menu").words), "Unpin from Super menu");
    assert_eq!(english(&found(&menu, "pin-taskbar").words), "Unpin from the taskbar");
    assert!(app("gone/x", &apps, &desktop, rules).is_empty());
}

#[test]
fn an_app_that_runs_from_a_folder_is_removed_and_never_uninstalled() {
    const NOTES: &str = "org.a.notes.dev/main";
    let task = Task { id: "new".into(), name: "New note".into() };
    let notes = Launcher {
        id: NOTES.into(),
        name: "Notes".into(),
        listed: true,
        tasks: vec![task],
        ..Launcher::default()
    };
    let apps = Apps::join(&[notes], &[], &[], &Language::new("en"));
    let start = || Some(Action::Start { app: NOTES.into(), task: None, how: How::Person });
    let removes = Some(Action::Uninstall(NOTES.into()));

    let menu = app(NOTES, &apps, &Desktop::default(), rules());
    let own = ["open", "-", "-", "pin-menu", "pin-taskbar", "-", "uninstall", "-", "edit-menu"];
    assert_eq!(ids(&menu), own);
    assert_eq!(english(&found(&menu, "uninstall").words), "Remove it...");
    assert_eq!(found(&menu, "uninstall").action, removes);
    // An app's icon with the wrench on it would not be made out in a menu.
    assert_eq!(found(&menu, "task:new").icon, Some(Icon::Set("developing")));
    let guest = app(NOTES, &apps, &Desktop::default(), Rules::default());
    assert!(!ids(&guest).contains(&"uninstall"));

    let menu = menu_of(&apps, Some(NOTES), 0);
    assert_eq!(ids(&menu), ["open", "-", "-", "pin-taskbar", "uninstall", "-", "edit-menu"]);
    assert_eq!(found(&menu, "open").action, start());
    // While it is open, "Open" shows the window used last.
    let menu = menu_of(&apps, Some(NOTES), 2);
    let open = ["open", "new-window", "-", "-", "pin-taskbar", "uninstall", "-", "close"];
    assert_eq!(ids(&menu), [&open[..], &["-", "edit-menu"]].concat());
    assert_eq!(found(&menu, "open").action, Some(Action::Raise(2)));
    assert_eq!(found(&menu, "new-window").action, start());
    assert_eq!(found(&menu, "uninstall").action, removes);
}

#[test]
fn a_launcher_of_the_persons_own_is_changed_and_removed_in_place_of_details() {
    let (apps, desktop) = (apps(), Desktop::default());
    let menu = app("own/mine", &apps, &desktop, rules());
    let all =
        ["pin-menu", "pin-taskbar", "start-at-sign-in", "-", "change", "remove", "-", "edit-menu"];
    let start = ["open", "run-as-administrator", "-"];
    assert_eq!(ids(&menu), [&start[..], &all].concat());
    assert_eq!(found(&menu, "remove").action, Some(Action::Remove("own/mine".into())));
    let page = Action::Settings(format!("{OWN_PAGE}/mine"));
    assert_eq!(found(&menu, "change").action, Some(page));
    // Without a Settings program there is no page to open.
    let menu = app("own/mine", &apps, &desktop, Rules { settings: false, ..rules() });
    assert!(!ids(&menu).contains(&"change"));
    assert!(ids(&menu).contains(&"remove"));
}

#[test]
fn what_the_rules_and_fixed_keys_forbid_is_left_out() {
    let apps = apps();
    let guest = Rules::default();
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
    assert_eq!(ids(&empty_part(&fixed, Rules::default(), false)), ["show-pinned", "show-recent"]);
}

#[test]
fn an_empty_part_ticks_what_shows_and_a_line_turns_it_over() {
    let mut desktop = Desktop::default();
    desktop.super_menu.show_recent = false;
    let menu = empty_part(&desktop, rules(), false);
    let recent = found(&menu, "show-recent");
    assert_eq!(
        (recent.ticked, &recent.action),
        (Some(false), &Some(Action::Show(Part::Recent, true)))
    );
    assert_eq!(found(&menu, "show-pinned").ticked, Some(true));
    let page = Action::Settings("super-menu".into());
    assert_eq!(found(&menu, "super-menu-settings").action, Some(page));
}

#[test]
fn an_empty_part_of_all_apps_adds_a_program_before_its_last_line() {
    let desktop = Desktop::default();
    let menu = empty_part(&desktop, rules(), true);
    assert_eq!(ids(&menu)[ids(&menu).len() - 2..], ["add-program", "super-menu-settings"]);
    let page = Action::Settings("added-by-you/new".into());
    assert_eq!(found(&menu, "add-program").action, Some(page));
    assert!(!ids(&empty_part(&desktop, rules(), false)).contains(&"add-program"));
    assert!(!ids(&empty_part(&desktop, Rules::default(), true)).contains(&"add-program"));
}

#[test]
fn the_super_buttons_menu_shows_only_what_exists() {
    let menu = orb(&apps(), &Desktop::default(), rules());
    assert_eq!(
        ids(&menu),
        [
            "apps",
            "-",
            "power-options",
            "logs",
            "network",
            "disks",
            "-",
            "terminal",
            "terminal-administrator",
            "-",
            "settings",
            "super-menu-settings",
            "search",
            "run",
            "-",
            "leave",
            "desktop",
            "-",
            "edit-menu"
        ]
    );
    let leave = found(&menu, "leave");
    assert_eq!(leave.action, None);
    assert_eq!(
        ids(&leave.submenu),
        ["lock", "switch", "sign-out", "-", "sleep", "restart", "shut-down"]
    );
    let bare = orb(&Apps::default(), &Desktop::default(), Rules::default());
    assert_eq!(
        ids(&bare),
        ["apps", "-", "search", "run", "-", "leave", "desktop", "-", "edit-menu"]
    );
}

#[test]
fn the_other_menus_have_their_lines() {
    let (apps, desktop) = (apps(), Desktop::default());
    assert_eq!(ids(&account()), ["lock", "switch", "sign-out"]);
    assert_eq!(ids(&recent("a/x", &apps, &desktop)), ["open", "pin-menu", "-", "forget", "clear"]);
    assert_eq!(ids(&recent("terminal", &apps, &desktop)), ["open", "-", "forget", "clear"]);
    assert_eq!(ids(&strip()), ["desktop"]);
}

/// The menu of the button of the app `launcher` of `apps`, or of a program
/// that is none, with `count` windows, of which the last is used last.
fn menu_of(apps: &Apps, launcher: Option<&str>, count: u64) -> Vec<Entry> {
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
    let inputs =
        Inputs { pins: &pins, apps, windows: &windows, history: &history, administrator: true };
    let list = buttons(&inputs, &[(ScreenId(1), 0)]);
    button(&list[0], apps, &Desktop::default(), rules())
}

#[test]
fn a_buttons_menu_has_the_tasks_the_app_and_its_windows() {
    let apps = apps();
    let menu_of = |launcher, count| menu_of(&apps, launcher, count);
    let menu = menu_of(Some("a/x"), 3);
    assert_eq!(ids(&menu), ["-", "open", "pin-taskbar", "details", "-", "close", "-", "edit-menu"]);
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
    assert_eq!(
        ids(&pinned),
        ["open", "run-as-administrator", "pin-taskbar", "details", "-", "edit-menu"]
    );
    assert_eq!(ids(&menu_of(None, 1)), ["close", "-", "edit-menu"]);
}

#[test]
fn a_windows_menu_shows_it_or_closes_it() {
    let menu = window(7);
    assert_eq!(ids(&menu), ["show", "-", "close"]);
    assert_eq!(found(&menu, "show").action, Some(Action::Raise(7)));
    assert_eq!(found(&menu, "close").action, Some(Action::Close(vec![7])));
}

#[test]
fn a_menu_names_the_keys_as_they_are_and_none_for_a_line_whose_keys_were_taken_away() {
    let keys = |changes: &[(&str, &str)]| {
        let table = Table::new(changes.iter().copied()).0;
        let menu = keyed(orb(&apps(), &Desktop::default(), rules()), &table);
        ["search", "desktop", "logs"].map(|line| found(&menu, line).keys.clone())
    };
    let named = |keys: [&str; 3]| keys.map(|keys| (!keys.is_empty()).then(|| keys.to_owned()));
    assert_eq!(keys(&[]), named(["Super+S", "Super+D", ""]));
    assert_eq!(keys(&[("search", "Super+E"), ("clear", "")]), named(["Super+E", "", ""]));
    let menu = keyed(account(), &Table::default());
    assert_eq!(found(&menu, "lock").keys.as_deref(), Some("Super+L"));
}

#[test]
fn the_taskbars_menu_turns_its_switches_over_and_leaves_out_what_is_fixed() {
    let mut desktop = Desktop::default();
    let menu = taskbar(&desktop, rules());
    assert_eq!(
        ids(&menu),
        ["desktop", "-", "locked", "hide", "-", "icons", "settings", "-", "edit-menu"]
    );
    let locked = found(&menu, "locked");
    assert_eq!(
        (locked.ticked, &locked.action),
        (Some(true), &Some(Action::Bar(Bar::Locked(false))))
    );
    let hide = found(&menu, "hide");
    assert_eq!((hide.ticked, &hide.action), (Some(false), &Some(Action::Bar(Bar::Hide(true)))));
    let _ = desktop.lay("the system's", r#"{"fixed": ["taskbar.hide"]}"#, Whose::System);
    assert_eq!(
        ids(&taskbar(&desktop, rules())),
        ["desktop", "-", "locked", "-", "icons", "settings", "-", "edit-menu"]
    );
}

#[test]
fn the_clocks_menu_has_what_it_shows_and_a_copy_of_it() {
    let desktop = Desktop::default();
    let menu = clock(&desktop, rules(), true);
    assert_eq!(ids(&menu), ["date", "seconds", "-", "copy", "settings"]);
    assert_eq!(found(&menu, "date").ticked, Some(true));
    assert_eq!(ids(&clock(&desktop, rules(), false)), ["seconds", "-", "copy", "settings"]);
    assert_eq!(found(&menu, "seconds").action, Some(Action::Bar(Bar::Seconds(true))));
}

#[test]
fn a_page_of_settings_has_a_line_only_where_there_are_settings() {
    let desktop = Desktop::default();
    let without = Rules { settings: false, ..rules() };
    let page = Some(Action::Settings("taskbar".to_owned()));
    for menu in [taskbar(&desktop, rules()), clock(&desktop, rules(), true)] {
        assert_eq!(found(&menu, "settings").action, page);
    }
    assert!(!ids(&taskbar(&desktop, without)).contains(&"settings"));
}

#[test]
fn an_app_s_menu_ticks_whether_it_starts_at_a_sign_in_and_leaves_the_line_out_when_it_cannot() {
    let (apps, mut desktop) = (apps(), Desktop::default());
    let line = |desktop: &Desktop| {
        let menu = app("a/x", &apps, desktop, rules());
        ids(&menu).contains(&"start-at-sign-in").then(|| {
            let line = found(&menu, "start-at-sign-in").clone();
            (line.ticked, line.action)
        })
    };
    let asks = |on| Some(Action::Startup("a/x".into(), on));
    assert_eq!(line(&desktop), Some((Some(false), asks(true))));
    desktop.session.startup = vec!["a/x".into()];
    assert_eq!(line(&desktop), Some((Some(true), asks(false))));
    // One that is turned off is not so, and is turned on again.
    desktop.session.startup_off = vec!["a/x".into()];
    assert_eq!(line(&desktop), Some((Some(false), asks(true))));
    desktop.session.startup = (0..APPS_MOST).map(|n| format!("app{n}")).collect();
    assert_eq!(line(&desktop), None);
    desktop.session.startup = Vec::new();
    desktop.fixed.insert("session.startup".into());
    assert_eq!(line(&desktop), None);
}

/// The pages of Settings that the lines of `menu` open, and those of its
/// submenus.
fn pages_of(menu: &[Entry]) -> Vec<String> {
    let lines = menu.iter().filter_map(|entry| match entry {
        Entry::Line(line) => Some(line),
        Entry::Separator => None,
    });
    lines
        .flat_map(|line| {
            let its = match &line.action {
                Some(Action::Settings(page)) => Some(page.clone()),
                _ => None,
            };
            its.into_iter().chain(pages_of(&line.submenu))
        })
        .collect()
}

#[test]
fn every_page_that_a_menu_opens_is_one_that_the_launcher_of_settings_names() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
    let settings = launchers::system_launcher(&folder, SETTINGS).unwrap();
    let (apps, desktop, rules) = (apps(), Desktop::default(), rules());
    let menus = [
        app("a/x", &apps, &desktop, rules),
        app("own/mine", &apps, &desktop, rules),
        recent("a/x", &apps, &desktop),
        place(Place::Help, &places_apps(), &desktop, rules),
        empty_part(&desktop, rules, true),
        account(),
        power(),
        orb(&apps, &desktop, rules),
        taskbar(&desktop, rules),
        clock(&desktop, rules, true),
        strip(),
    ];
    let mut pages: Vec<String> = menus.iter().flat_map(|menu| pages_of(menu)).collect();
    pages.sort();
    pages.dedup();
    // The lines there are, so that none is missed for want of its app.
    let own = format!("{OWN_PAGE}/mine");
    let empty_row = format!("{OWN_PAGE}/new");
    assert_eq!(pages, [own.as_str(), empty_row.as_str(), "power", "super-menu", "taskbar"]);
    // The Run box opens the page of the person's own launchers as well.
    for page in pages.iter().map(String::as_str).chain([OWN_PAGE]) {
        assert!(settings.command(Some(page)).is_some(), "{page} is no page of Settings");
    }
}

/// Settings and the manual, which the places open.
fn places_apps() -> Apps {
    let system = |id: &str| System {
        launcher: Launcher { id: id.into(), name: id.into(), ..Launcher::default() },
        program: "/system/commands/x".into(),
        arguments: vec![],
        task_arguments: BTreeMap::new(),
        pages: Vec::new(),
    };
    Apps::join(&[], &["settings", "help"].map(system), &[], &Language::new("en"))
}

fn fixed(key: &str) -> Desktop {
    let mut desktop = Desktop::default();
    let text = format!(r#"{{"fixed": ["{key}"]}}"#);
    assert_eq!(desktop.lay("the system's", &text, Whose::System), [""; 0]);
    desktop
}

/// `desktop.json` with the lines `lines` taken out of the menu `menu`.
fn hiding(menu: MenuName, lines: &[&str]) -> Desktop {
    let mut desktop = Desktop::default();
    let mut menus = serde_json::Map::new();
    menus.insert(menu.word().into(), lines.into());
    let text = serde_json::json!({ "menus": { "hidden": menus } }).to_string();
    assert_eq!(desktop.lay("the person's", &text, Whose::Person), [""; 0]);
    desktop
}

#[test]
fn a_places_menu_opens_it_takes_it_out_and_goes_to_choose_places() {
    let (apps, desktop) = (places_apps(), Desktop::default());
    let menu = place(Place::Help, &apps, &desktop, rules());
    assert_eq!(ids(&menu), ["open", "-", "remove-place", "-", "choose-places"]);
    assert_eq!(found(&menu, "remove-place").action, Some(Action::RemovePlace("help".into())));
    let run = place(Place::Run, &apps, &desktop, rules());
    assert_eq!(found(&run, "open").action, Some(Action::Run));
    // Nothing is changed of a fixed list, and no page is where Settings is not.
    let menu = place(Place::Help, &apps, &fixed("super_menu.places"), Rules::default());
    assert_eq!(ids(&menu), ["open"]);
}

#[test]
fn edit_this_menu_is_last_in_the_three_menus_and_lists_every_line() {
    let (apps, desktop) = (apps(), Desktop::default());
    for (name, menu) in [
        (MenuName::SuperButton, orb(&apps, &desktop, rules())),
        (MenuName::App, app("a/x", &apps, &desktop, rules())),
        (MenuName::App, app("own/mine", &apps, &desktop, rules())),
        (MenuName::Taskbar, taskbar(&desktop, rules())),
    ] {
        let Some(Entry::Line(last)) = menu.last() else { panic!("{name:?} has no last line") };
        let Some(Action::Edit(of, lines)) = &last.action else { panic!("{name:?}: {last:?}") };
        assert_eq!((last.id.as_str(), *of), ("edit-menu", name));
        let listed: Vec<&str> = lines.iter().map(|line| line.word.as_str()).collect();
        let had: Vec<&str> = ids(&menu).into_iter().filter(|id| *id != "-").collect();
        assert!(had[..had.len() - 1].iter().all(|id| listed.contains(id)), "{listed:?}");
        // The table that says what can be taken out has all of them.
        assert!(listed.iter().all(|word| name.lines().contains(word)), "{name:?} {listed:?}");
    }
    assert!(MenuName::ALL.iter().all(|name| !name.lines().contains(&"edit-menu")));
}

#[test]
fn an_apps_tasks_are_one_line_of_the_list() {
    let menu = app("a/x", &apps(), &Desktop::default(), rules());
    let Some(Entry::Line(Line { action: Some(Action::Edit(_, lines)), .. })) = menu.last() else {
        panic!("no list")
    };
    let tasks: Vec<_> = lines.iter().filter(|line| line.word == "tasks").collect();
    assert_eq!(tasks.len(), 1);
    assert_eq!(english(&tasks[0].words), "The app's own tasks");
    let hidden = hiding(MenuName::App, &["tasks"]);
    let menu = app("a/x", &apps(), &hidden, rules());
    assert!(!menu.iter().any(|e| matches!(e, Entry::Line(l) if l.id.starts_with("task:"))));
}

#[test]
fn a_group_whose_lines_are_all_taken_out_leaves_no_separator() {
    let hidden = hiding(MenuName::Taskbar, &["locked", "hide", "edit-menu", "gone"]);
    assert_eq!(
        ids(&taskbar(&hidden, rules())),
        ["desktop", "-", "icons", "settings", "-", "edit-menu"]
    );
    let all = hiding(MenuName::Taskbar, MenuName::Taskbar.lines());
    assert_eq!(ids(&taskbar(&all, rules())), ["edit-menu"]);
}

#[test]
fn a_line_taken_out_of_one_menu_stays_in_another() {
    let hidden = hiding(MenuName::Taskbar, &["desktop"]);
    assert!(ids(&orb(&apps(), &hidden, rules())).contains(&"desktop"));
}

#[test]
fn a_fixed_list_of_what_is_taken_out_has_no_line_to_edit_it() {
    let menu = taskbar(&fixed("menus.hidden"), rules());
    assert!(!ids(&menu).contains(&"edit-menu"));
}

#[test]
fn what_shows_an_app_large_has_every_line_and_no_line_to_edit() {
    let hidden = hiding(MenuName::App, &["open", "details"]);
    let lines = app_lines("e/x", &apps(), &hidden, rules());
    let ids = ids(&lines);
    assert!(ids.contains(&"open") && ids.contains(&"details") && !ids.contains(&"edit-menu"));
}
