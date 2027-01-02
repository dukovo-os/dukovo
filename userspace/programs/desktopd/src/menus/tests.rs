// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeMap;
use std::fs;

use file_kit::menus::Around;
use file_kit::places::{Places, Where};
use file_kit::views;
use file_work::apps::Recent;
use file_work::plan::Moment;
use launchers::{Developed, Launcher, System, Task};
use notifications::ROOT;
use settings_file::desktop::Whose;
use settings_file::files::Files;
use window_protocols::shell::ScreenId;

use super::desktop::{ground, icon};
use super::*;
use crate::files::recent::RecentFiles;
use crate::scratch;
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
        links: None,
        app: None,
        starts: true,
        administrator: Vec::new(),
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
    Rules { administrator: true, uninstall: true, settings: true, update: false }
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

/// The IDs of the tasks among the lines.
fn tasks_of(menu: &[Entry]) -> Vec<&str> {
    menu.iter().filter_map(|entry| entry.line()?.id.strip_prefix("task:")).collect()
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
            "on-desktop",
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
            "on-desktop",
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
fn what_an_app_added_is_removed_alone_by_whoever_sees_it() {
    const MAPS: &str = "org.a.web/maps";
    let maps = Launcher {
        id: MAPS.into(),
        name: "Maps".into(),
        added: true,
        listed: true,
        ..Launcher::default()
    };
    let apps = Apps::join(&[maps], &[], &[], &Language::new("en"));
    // The rule about uninstalling apps is about the app that added it.
    let menu = app(MAPS, &apps, &Desktop::default(), Rules::default());
    let removes = found(&menu, "uninstall");
    assert_eq!(english(&removes.words), "Remove it...");
    assert_eq!(removes.action, Some(Action::Uninstall(MAPS.into())));
    assert!(ids(&menu).contains(&"details"), "what is known of it still shows");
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
        developed: Some(Developed { folder: "/users/alex/notes".into(), build: "0".repeat(64) }),
        ..Launcher::default()
    };
    let apps = Apps::join(&[notes], &[], &[], &Language::new("en"));
    let start = || Some(Action::Start { app: NOTES.into(), task: None, how: How::Person });
    let removes = Some(Action::Uninstall(NOTES.into()));
    let shows = Some(Action::Files(Opens::Folder("/users/alex/notes".into())));

    let menu = app(NOTES, &apps, &Desktop::default(), rules());
    let own = ["open", "-", "-", "pin-menu", "pin-taskbar", "on-desktop", "-", "show-folder"];
    assert_eq!(ids(&menu), [&own[..], &["uninstall", "-", "edit-menu"]].concat());
    assert_eq!(english(&found(&menu, "show-folder").words), "Show its folder");
    assert_eq!(found(&menu, "show-folder").action, shows);
    assert_eq!(english(&found(&menu, "uninstall").words), "Remove it...");
    assert_eq!(found(&menu, "uninstall").action, removes);
    // An app's icon with the wrench on it would not be made out in a menu.
    assert_eq!(found(&menu, "task:new").icon, Some(Icon::Set("developing")));
    let guest = app(NOTES, &apps, &Desktop::default(), Rules::default());
    assert!(!ids(&guest).contains(&"uninstall"));

    let menu = menu_of(&apps, Some(NOTES), 0);
    let its = ["show-folder", "-", "pin-taskbar", "uninstall", "-"];
    assert_eq!(ids(&menu), [&["open", "-", "-"], &its[..], &["edit-menu"]].concat());
    assert_eq!(found(&menu, "open").action, start());
    // While it is open, "Open" shows the window used last.
    let menu = menu_of(&apps, Some(NOTES), 2);
    let open = ["open", "new-window", "-", "-"];
    assert_eq!(ids(&menu), [&open[..], &its, &["close", "-", "edit-menu"]].concat());
    assert_eq!(found(&menu, "open").action, Some(Action::Raise(2)));
    assert_eq!(found(&menu, "new-window").action, start());
    assert_eq!(found(&menu, "uninstall").action, removes);
}

#[test]
fn a_launcher_of_the_persons_own_is_changed_and_removed_in_place_of_details() {
    let (apps, desktop) = (apps(), Desktop::default());
    let menu = app("own/mine", &apps, &desktop, rules());
    let start = ["open", "run-as-administrator", "-"];
    let has = ["pin-menu", "pin-taskbar", "on-desktop", "start-at-sign-in", "-"];
    let last = ["change", "remove", "-", "edit-menu"];
    assert_eq!(ids(&menu), [&start[..], &has, &last].concat());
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
}

#[test]
fn the_strip_s_menu_ticks_whether_resting_looks_through_unless_that_is_fixed() {
    let mut desktop = Desktop::default();
    let menu = strip(&desktop, rules());
    assert_eq!(ids(&menu), ["desktop", "look_through", "-", "desktop-settings"]);
    assert_eq!(found(&menu, "look_through").ticked, Some(false));
    let turned = Some(Action::Bar(Bar::LookThrough(true)));
    assert_eq!(found(&menu, "look_through").action, turned);
    let without = Rules { settings: false, ..rules() };
    assert_eq!(ids(&strip(&desktop, without)), ["desktop", "look_through"]);
    desktop.fixed.insert("taskbar.look_through".to_owned());
    assert_eq!(ids(&strip(&desktop, without)), ["desktop"]);
}

/// A screen as the taskbar's menu finds it, which three layouts suit.
fn stands(arranged: bool, windows: bool) -> super::Desk<'static> {
    let layouts = &[Layout::Halves, Layout::TwoThirds, Layout::Middle];
    super::Desk { screen: ScreenId(1), arranged, layouts, windows }
}

/// The taskbar's menu of a desktop with `desktop` as its settings.
fn bar(desktop: &Desktop, rules: Rules) -> Vec<Entry> {
    taskbar(stands(false, true), desktop, rules)
}

#[test]
fn the_taskbar_s_menu_shows_every_window_and_lays_them_out_or_puts_them_back() {
    let desktop = Desktop::default();
    let of = |desk| taskbar(desk, &desktop, rules());
    let menu = of(stands(false, true));
    assert_eq!(ids(&menu)[..4], ["every-window", "desktop", "arrange", "-"]);
    let arrange = found(&menu, "arrange");
    assert_eq!(english(&arrange.words), "Arrange the windows");
    assert_eq!(ids(&arrange.submenu), ["halves", "two-thirds", "middle"]);
    let halves = found(&arrange.submenu, "halves");
    assert_eq!(halves.action, Some(Action::Arrange(ScreenId(1), Some(Layout::Halves))));
    assert!(!halves.dimmed);
    let back = of(stands(true, true));
    let back = &found(&back, "arrange").submenu;
    assert_eq!(ids(back), ["halves", "two-thirds", "middle", "-", "back"]);
    assert_eq!(found(back, "back").action, Some(Action::Arrange(ScreenId(1), None)));
    let none = of(stands(false, false));
    assert!(found(&found(&none, "arrange").submenu, "halves").dimmed, "there is no window");
    let unknown = super::Desk { layouts: &[], ..stands(false, true) };
    assert_eq!(ids(&of(unknown))[..3], ["every-window", "desktop", "-"]);
}

#[test]
fn a_desktop_s_menu_leaves_out_what_cannot_be_done() {
    let screen = ScreenId(1);
    let desktop =
        |screen, place, count| super::desktop((screen, "a/0"), place, count, false, rules());
    let middle = desktop(screen, 1, 3);
    assert_eq!(ids(&middle), ["go", "name", "wallpaper", "-", "left", "right", "-", "close"]);
    let wallpaper = found(&middle, "wallpaper");
    assert_eq!(wallpaper.action, Some(Action::Settings("wallpaper/a-0-2".to_owned())));
    assert_eq!(english(&wallpaper.words), "Change its wallpaper...");
    let keys = |id| found(&middle, id).keys.as_deref();
    assert_eq!(
        [keys("go"), keys("name"), keys("close")],
        [Some("Enter"), Some("F2"), Some("Delete")]
    );
    assert_eq!(found(&middle, "left").action, Some(Action::Row(screen, RowAct::Move(1, 0))));
    assert_eq!(found(&middle, "right").action, Some(Action::Row(screen, RowAct::Move(1, 2))));
    let first = ["go", "name", "wallpaper", "-", "right", "-", "close"];
    assert_eq!(ids(&desktop(screen, 0, 2)), first);
    assert_eq!(ids(&desktop(screen, 0, 1)), ["go", "name", "wallpaper"]);
    let without = Rules { settings: false, ..rules() };
    assert_eq!(ids(&super::desktop((screen, "a/0"), 0, 1, false, without)), ["go", "name"]);
}

#[test]
fn in_a_row_read_from_the_right_a_desktop_moves_the_way_it_is_seen_to() {
    let screen = ScreenId(1);
    let middle = super::desktop((screen, "a/0"), 1, 3, true, rules());
    assert_eq!(found(&middle, "left").action, Some(Action::Row(screen, RowAct::Move(1, 2))));
    assert_eq!(found(&middle, "right").action, Some(Action::Row(screen, RowAct::Move(1, 0))));
    let first = super::desktop((screen, "a/0"), 0, 2, true, rules());
    assert_eq!(ids(&first), ["go", "name", "wallpaper", "-", "left", "-", "close"], "rightmost");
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
    let close = found(&menu, "close");
    assert_eq!(close.action, Some(Action::Row(ScreenId(1), RowAct::CloseShown(1))));
    assert_eq!(close.keys, None, "Delete does not reach the taskbar");
    let full = desktops(ScreenId(1), names(16), 0, 16);
    assert!(!ids(&full).contains(&"new"), "a row holds no more");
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
    let inputs = Inputs {
        pins: &pins,
        apps,
        windows: &windows,
        history: &history,
        work: None,
        administrator: true,
    };
    let list = buttons(&inputs, &[(ScreenId(1), 0)]);
    button(&list[0], apps, &Desktop::default(), &Lists::default(), rules())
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
    assert_eq!(found(&menu, "close").icon, Some(Icon::Set("list-remove")));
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
    assert_eq!(keys(&[("search", "Super+J"), ("clear", "")]), named(["Super+J", "", ""]));
    let built = Table::default();
    let shown = |menu, line| found(&keyed(menu, &built), line).keys.clone();
    assert_eq!(shown(account(), "lock").as_deref(), Some("Super+L"));
    let menu = bar(&Desktop::default(), rules());
    assert_eq!(shown(menu, "every-window").as_deref(), Some("Super+W"));
    let row = desktops(ScreenId(1), vec![Text::data("d")], 0, 16);
    assert_eq!(shown(row, "every-desktop").as_deref(), Some("Super+Tab"));
}

#[test]
fn every_row_that_a_line_names_is_one_of_the_desktops_keys() {
    let asks = [
        Action::Search,
        Action::Run,
        Action::Desktop,
        Action::EveryWindow,
        Action::Row(ScreenId(1), RowAct::EveryDesktop),
        Action::Session(Ask::Lock),
        Action::settings(),
    ];
    for ask in asks {
        let row = ask.row().unwrap();
        assert!(Table::default().shown(row).is_some(), "{row}");
    }
}

#[test]
fn a_key_of_what_the_menu_is_of_stays_as_it_is() {
    let menu = keyed(super::desktop((ScreenId(1), "a/0"), 1, 3, false, rules()), &Table::default());
    assert_eq!(found(&menu, "name").keys.as_deref(), Some("F2"));
}

#[test]
fn the_taskbars_menu_turns_its_switches_over_and_leaves_out_what_is_fixed() {
    let mut desktop = Desktop::default();
    let menu = bar(&desktop, rules());
    assert_eq!(
        ids(&menu),
        [
            "every-window",
            "desktop",
            "arrange",
            "-",
            "locked",
            "hide",
            "-",
            "icons",
            "settings",
            "-",
            "edit-menu"
        ]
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
        ids(&bar(&desktop, rules())),
        [
            "every-window",
            "desktop",
            "arrange",
            "-",
            "locked",
            "-",
            "icons",
            "settings",
            "-",
            "edit-menu"
        ]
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
    for menu in [bar(&desktop, rules()), clock(&desktop, rules(), true)] {
        assert_eq!(found(&menu, "settings").action, page);
    }
    assert!(!ids(&bar(&desktop, without)).contains(&"settings"));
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
        Entry::Line(line) | Entry::Choice(_, line) => Some(line),
        Entry::Heading(_) | Entry::Separator => None,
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
        place(&Place::Help, &places_apps(), &desktop, rules),
        empty_part(&desktop, rules, true),
        account(),
        power(false),
        orb(&apps, &desktop, rules),
        bar(&desktop, rules),
        clock(&desktop, rules, true),
        strip(&desktop, rules),
        ground(&apps, &desktop, rules, None),
        icon(&["a/x".into()], &apps, &desktop, rules),
        desktops(ScreenId(1), vec![Text::data("d")], 0, 16),
        bell(false, rules),
        quiet(false),
        Tile::ALL.iter().filter_map(|tile| tile_settings(*tile, rules)).map(Entry::Line).collect(),
    ];
    let mut pages: Vec<String> = menus.iter().flat_map(|menu| pages_of(menu)).collect();
    pages.sort();
    pages.dedup();
    // The lines there are, so that none is missed for want of its app.
    let own = format!("{OWN_PAGE}/mine");
    let empty_row = format!("{OWN_PAGE}/new");
    assert_eq!(
        pages,
        [
            "accessibility",
            &own,
            &empty_row,
            "colors",
            "desktop",
            "display",
            "notifications",
            "power",
            "super-menu",
            "taskbar",
            "wallpaper",
        ]
    );
    // The Run box opens the page of the person's own launchers as well.
    for page in pages.iter().map(String::as_str).chain([OWN_PAGE]) {
        assert!(settings.command(Some(page)).is_some(), "{page} is no page of Settings");
    }
}

/// Settings and the manual, which the places open.
fn places_apps() -> Apps {
    systems(&["settings", "help"])
}

/// The programs `ids` of the system's alone.
fn systems(ids: &[&str]) -> Apps {
    let system = |id: &str| System {
        launcher: Launcher { id: id.into(), name: id.into(), ..Launcher::default() },
        program: "/system/commands/x".into(),
        arguments: vec![],
        task_arguments: BTreeMap::new(),
        pages: Vec::new(),
        links: None,
        app: None,
        starts: true,
        administrator: Vec::new(),
    };
    let systems: Vec<System> = ids.iter().map(|id| system(id)).collect();
    Apps::join(&[], &systems, &[], &Language::new("en"))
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
    let menu = place(&Place::Help, &apps, &desktop, rules());
    assert_eq!(ids(&menu), ["open", "-", "remove-place", "-", "choose-places"]);
    assert_eq!(found(&menu, "remove-place").action, Some(Action::RemovePlace("help".into())));
    let run = place(&Place::Run, &apps, &desktop, rules());
    assert_eq!(found(&run, "open").action, Some(Action::Run));
    // Nothing is changed of a fixed list, and no page is where Settings is not.
    let menu = place(&Place::Help, &apps, &fixed("super_menu.places"), Rules::default());
    assert_eq!(ids(&menu), ["open"]);
}

#[test]
fn a_folders_menu_opens_it_in_atlas_or_the_terminal() {
    let folder = Place::Folder { word: "music".into(), path: "/users/ana/music".into() };
    let (all, desktop) = (systems(&["atlas", "terminal", "settings"]), Desktop::default());
    let menu = place(&folder, &all, &desktop, rules());
    let lines = ["open", "open-in-terminal", "-", "remove-place", "-", "choose-places"];
    assert_eq!(ids(&menu), lines);
    let path = std::path::PathBuf::from("/users/ana/music");
    let opens = Action::Files(crate::files::Opens::Folder(path.clone()));
    assert_eq!(found(&menu, "open").action, Some(opens));
    assert_eq!(found(&menu, "open-in-terminal").action, Some(Action::Terminal(path)));
    assert_eq!(found(&menu, "remove-place").action, Some(Action::RemovePlace("music".into())));
    // The computer is no folder, so no terminal opens in it.
    let menu = place(&Place::Computer, &all, &desktop, rules());
    assert_eq!(ids(&menu), ["open", "-", "remove-place", "-", "choose-places"]);
    // Without the program there is no line.
    let menu = place(&folder, &systems(&["atlas"]), &desktop, Rules::default());
    assert_eq!(ids(&menu), ["open", "-", "remove-place"]);
}

#[test]
fn edit_this_menu_is_last_in_the_menus_that_can_be_edited_and_lists_every_line() {
    let (apps, desktop) = (apps(), Desktop::default());
    let places = Places::new("/home/ada");
    let at = Where::Folder("/home/ada/Desktop".into());
    let view = views::first(&at, &Files::default(), &places);
    let folder = Around::new(&places, &at, &view);
    for (name, menu) in [
        (MenuName::SuperButton, orb(&apps, &desktop, rules())),
        (MenuName::App, app("a/x", &apps, &desktop, rules())),
        (MenuName::App, app("own/mine", &apps, &desktop, rules())),
        (MenuName::Taskbar, bar(&desktop, rules())),
        (MenuName::Desktop, ground(&apps, &desktop, rules(), None)),
        (MenuName::Desktop, ground(&apps, &desktop, rules(), Some(&folder))),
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
        ids(&bar(&hidden, rules())),
        ["every-window", "desktop", "arrange", "-", "icons", "settings", "-", "edit-menu"]
    );
    let all = hiding(MenuName::Taskbar, MenuName::Taskbar.lines());
    assert_eq!(ids(&bar(&all, rules())), ["edit-menu"]);
}

#[test]
fn a_line_taken_out_of_one_menu_stays_in_another() {
    let hidden = hiding(MenuName::Taskbar, &["desktop"]);
    assert!(ids(&orb(&apps(), &hidden, rules())).contains(&"desktop"));
}

#[test]
fn a_fixed_list_of_what_is_taken_out_has_no_line_to_edit_it() {
    let menu = bar(&fixed("menus.hidden"), rules());
    assert!(!ids(&menu).contains(&"edit-menu"));
}

#[test]
fn what_shows_an_app_large_has_every_line_and_no_line_to_edit() {
    let hidden = hiding(MenuName::App, &["open", "details"]);
    let lines = app_lines("e/x", &apps(), &hidden, rules());
    let ids = ids(&lines);
    assert!(ids.contains(&"open") && ids.contains(&"details") && !ids.contains(&"edit-menu"));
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
    let menu = notification(&mosaic, "Mine Mosaic", Show::Center, vec![3, 1], rules());
    assert_eq!(
        ids(&menu),
        [
            "own:play",
            "own:later",
            "-",
            "banners",
            "quietly",
            "off",
            "-",
            "remove",
            "remove-all",
            "-",
            "notification-settings",
        ]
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
    let menu = notification(&usb, "USB", Show::Banner, vec![], rules());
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
        pages: Vec::new(),
        links: None,
        app: None,
        starts: true,
        administrator: Vec::new(),
    };
    let apps = Apps::join(&[], &[system], &[], &Language::new("en"));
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
    let pinned = buttons(&inputs, &[(ScreenId(1), 0)]);
    let menu = button(&pinned[0], &apps, &desktop, &Lists::default(), rules());
    assert!(!ids(&menu).contains(&"run-as-administrator"));
    let asks = found(&menu, "task:administrator");
    assert_eq!(asks.icon, Some(Icon::Set("shield")));
    assert!(matches!(&asks.action, Some(Action::Start { how: How::Administrator, .. })));
    let standard = Rules { administrator: false, ..rules() };
    let menu = button(&pinned[0], &apps, &desktop, &Lists::default(), standard);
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
        pages: vec![],
        links: None,
        app: None,
        starts: true,
        administrator: Vec::new(),
        task_arguments: BTreeMap::new(),
    };
    let apps = Apps::join(&[], &[atlas], &[], &Language::new("en"));
    let desktop = Desktop::default();
    let menu = app(ATLAS, &apps, &desktop, rules());
    assert_eq!(tasks_of(&menu), ["work", "empty-trash"]);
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
    let pinned = buttons(&inputs, &[(ScreenId(1), 0)]);
    let list = |desktop| button(&pinned[0], &apps, desktop, &Lists::default(), rules());
    let menu = list(&desktop);
    assert_eq!(tasks_of(&menu), ["work", "empty-trash"]);
    assert_eq!(ids(&menu), ["-", "open", "pin-taskbar", "details", "-", "edit-menu"]);
    assert_eq!(english(&found(&menu, "open").words), "New window");
    let mut without = Desktop::default();
    without.hidden_lines.insert("app".into(), vec!["tasks".into()]);
    let menu = list(&without);
    assert!(!menu.iter().any(|entry| matches!(entry, Entry::Heading(_))));
    assert_eq!(ids(&menu), ["open", "pin-taskbar", "details", "-", "edit-menu"]);
}

#[test]
fn an_app_s_files_and_tasks_are_taken_out_of_its_menu_each_with_their_heading() {
    let home = scratch::folder("menu-recent");
    let path = home.join("plan.txt").to_str().unwrap().to_owned();
    fs::write(&path, "").unwrap();
    let app = Some("a/x".into());
    let recent = vec![Recent { path: path.clone(), at: Moment::default(), times: 1, app }];
    let lists = Lists { recent: RecentFiles::read(recent, &home), ..Lists::default() };
    let apps = apps();
    let pins = vec!["a/x".to_owned()];
    let history = History::default();
    let inputs = Inputs {
        pins: &pins,
        apps: &apps,
        windows: &[],
        history: &history,
        work: None,
        administrator: false,
    };
    let pinned = buttons(&inputs, &[(ScreenId(1), 0)]);
    let headings = |hidden: &[&str]| {
        let mut desktop = Desktop::default();
        let hidden = hidden.iter().map(|&word| word.to_owned()).collect();
        desktop.hidden_lines.insert("app".into(), hidden);
        let menu = button(&pinned[0], &apps, &desktop, &lists, rules());
        let headings = menu.iter().filter_map(|entry| match entry {
            Entry::Heading(words) => Some(english(words)),
            _ => None,
        });
        (headings.collect::<Vec<_>>(), menu)
    };
    let (both, menu) = headings(&[]);
    assert_eq!(both, ["Recent", "Tasks"]);
    let line = found(&menu, &format!("recent:{path}"));
    let open = Action::File(FileAct::Open(path.clone(), "a/x".into()));
    assert_eq!((english(&line.words), &line.action), ("plan.txt".into(), &Some(open)));
    let forget = found(&line.submenu, "forget-file");
    assert_eq!(forget.action, Some(Action::File(FileAct::Forget(path))));
    let Some(Entry::Line(edit)) = menu.last() else { panic!("{menu:?}") };
    let Some(Action::Edit(_, lines)) = &edit.action else { panic!("{edit:?}") };
    assert!(
        lines
            .iter()
            .any(|its| (&*its.word, english(&its.words)) == ("recent", "Recent files".into()))
    );
    assert_eq!(headings(&["recent"]).0, ["Tasks"]);
    assert_eq!(headings(&["tasks"]).0, ["Recent"]);
    assert!(headings(&["recent", "tasks"]).0.is_empty());
}

#[test]
fn the_bell_s_menu_ends_with_the_way_to_the_page_of_notifications() {
    assert_eq!(ids(&bell(false, rules())).last(), Some(&"notification-settings"));
    let without = Rules { settings: false, ..rules() };
    assert_eq!(ids(&bell(false, without)).last(), Some(&"clear-all"));
}
