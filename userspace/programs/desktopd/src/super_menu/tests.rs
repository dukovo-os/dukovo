// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeMap;

use launchers::{Launcher, System};

use super::*;
use crate::search::Index;

const NOW: u64 = 1_800_000_000;

fn launcher(id: &str, name: &str) -> Launcher {
    Launcher { id: id.into(), name: name.into(), listed: true, ..Launcher::default() }
}

/// `help`, and bundles' apps of these names, each with the ID `NAME/x` in
/// lower case.
fn apps(names: &[&str]) -> Apps {
    apps_in("en", names)
}

/// As [`apps`], in the order of `language`.
fn apps_in(language: &str, names: &[&str]) -> Apps {
    let help = System {
        launcher: launcher("help", "Help"),
        program: "/system/commands/man".into(),
        arguments: vec![],
        task_arguments: BTreeMap::new(),
        pages: Vec::new(),
        links: None,
        app: None,
        starts: true,
        administrator: Vec::new(),
    };
    let bundles: Vec<Launcher> =
        names.iter().enumerate().map(|(at, name)| launcher(&format!("b{at}/x"), name)).collect();
    Apps::join(&bundles, &[help], &[], &Language::new(language))
}

fn settings(pinned: &[&str]) -> Settings {
    Settings {
        pinned: pinned.iter().map(|&id| id.to_owned()).collect(),
        ..settings_file::desktop::Desktop::default().super_menu
    }
}

fn usage() -> Usage {
    Usage::load(crate::scratch::folder("menu").join("usage.json")).0
}

fn made(apps: &Apps, usage: &Usage, settings: &Settings, language: &str) -> Model {
    let person = Person { name: "Ana".into(), picture: None };
    let language = Language::new(language);
    model(Inputs {
        apps,
        usage,
        files: Vec::new(),
        settings,
        person: &person,
        folders: &Places::new("/users/ana"),
        language: &language,
        administrator: true,
        now: NOW,
    })
}

/// Seven pins in a row of five and one of two, two recent apps and "All
/// apps".
fn menu(width: u32) -> Menu {
    let apps = apps(&["A", "B", "C", "D", "E", "F", "G"]);
    let mut usage = usage();
    usage.opened("b0/x", "", NOW);
    usage.opened("b1/x", "", NOW);
    let pins = ["b0/x", "b1/x", "b2/x", "b3/x", "b4/x", "b5/x", "b6/x"];
    Menu::open(made(&apps, &usage, &settings(&pins), "en"), size(width, 1040))
}

fn app(id: &str) -> Item {
    Item::App(id.into())
}

fn recent(id: &str) -> Item {
    Item::Recent(id.into())
}

#[test]
fn the_menu_shows_the_person_the_places_that_open_and_what_is_pinned_and_recent() {
    let shown = menu(1920);
    let model = shown.model();
    assert_eq!(
        (model.person.as_ref().unwrap().name.as_str(), model.places.clone()),
        ("Ana", vec![Place::Help])
    );
    assert_eq!(model.pinned.as_ref().unwrap().len(), 7);
    let recent = model.recent.as_ref().unwrap().iter().map(|used| match used {
        Used::App(tile) => tile.app.as_str(),
        Used::File(file) => file.path.as_str(),
    });
    let recent: Vec<&str> = recent.collect();
    assert_eq!(recent, ["b1/x", "b0/x"]);
    assert_eq!(model.power, Some(Ask::ShutDown));
    let none = made(&Apps::default(), &usage(), &settings(&["gone/x"]), "en");
    assert_eq!((none.places, none.pinned, none.recent), (vec![], Some(vec![]), Some(vec![])));
}

#[test]
fn all_apps_go_under_their_folded_first_letter_and_digits_under_a_sign() {
    for (language, names, sections) in [
        ("en", &["7-Zip", "éclair", "Edit", "!x"][..], "#:!x,7-Zip E:éclair,Edit H:Help"),
        ("sv", &["Öl", "Orm", "Zoo"][..], "H:Help O:Orm,Öl Z:Zoo"),
        ("tr", &["ip", "Ip"][..], "H:Help I:Ip İ:ip"),
        ("ru", &["Яндекс"][..], "Я:Яндекс H:Help"),
    ] {
        let model = made(&apps_in(language, names), &usage(), &settings(&[]), language);
        let got: Vec<String> = model
            .all
            .iter()
            .map(|s| {
                let names: Vec<&str> = s.apps.iter().map(|t| t.name.as_str()).collect();
                format!("{}:{}", s.letter, names.join(","))
            })
            .collect();
        assert_eq!(got.join(" "), sections, "{language}");
    }
}

#[test]
fn an_app_that_came_is_marked_new() {
    let mut usage = usage();
    usage.list(["help"], NOW);
    usage.list(["help", "b0/x"], NOW);
    let model = made(&apps(&["A"]), &usage, &settings(&[]), "en");
    let new: Vec<bool> = model.all.iter().flat_map(|s| &s.apps).map(|t| t.new).collect();
    assert_eq!(new, [true, false]);
}

#[test]
fn a_hidden_part_leaves_no_space_and_with_both_hidden_the_panel_is_the_app_list() {
    for (pinned, recent, all, rows) in [
        (true, true, true, 3),
        (false, true, true, 2),
        (true, false, false, 1),
        (false, false, true, 1),
        (false, false, false, 1),
    ] {
        let mut settings = settings(&["b0/x"]);
        (settings.show_pinned, settings.show_recent, settings.show_all) = (pinned, recent, all);
        let apps = apps(&["A"]);
        let mut usage = usage();
        usage.opened("b0/x", "", NOW);
        let shown = Menu::open(made(&apps, &usage, &settings, "en"), size(1920, 1040));
        let panel = shown.rows(Area::Panel);
        // With both hidden, one row per letter: "A" and "H".
        let want = if !pinned && !recent { 2 } else { rows };
        assert_eq!(panel.len(), want, "{pinned} {recent} {all}");
    }
}

#[test]
fn the_menu_is_whole_narrow_or_low_and_never_larger_than_the_work_area() {
    for (area, width, height, narrow, columns, list_columns, large) in [
        ((1920, 1040), 718, 478, false, 5, 2, true),
        ((734, 500), 718, 478, false, 5, 2, true),
        ((733, 500), 718, 478, true, 5, 2, true),
        ((734, 499), 718, 495, false, 5, 2, true),
        ((640, 440), 636, 436, true, 5, 2, true),
        // Words twice as large on the smallest screen.
        ((320, 220), 316, 216, true, 2, 1, false),
        ((0, 0), 0, 0, true, 1, 1, false),
    ] {
        let want = Size { width, height, narrow, columns, list_columns, large };
        assert_eq!(size(area.0, area.1), want, "{area:?}");
    }
}

#[test]
fn the_places_are_a_column_or_in_a_narrow_menu_a_row() {
    let leave = vec![Item::Lock, Item::Power, Item::PowerMenu];
    let help = Item::Place(Place::Help);
    assert_eq!(
        menu(1920).rows(Area::Places),
        [vec![Item::Name], vec![help.clone()], leave.clone()]
    );
    assert_eq!(menu(640).rows(Area::Places), [vec![Item::Name, help], leave]);
}

#[test]
fn keys_move_the_chosen_item_keeping_to_its_column() {
    use Key::{Down, End, Home, Left, PageDown, PageUp, Right, ShiftTab, Tab, Up};
    let mut shown = menu(1920);
    // The panel's rows: the button, five pins, two pins, two recent.
    let cases: [(Key, Area, Option<Item>); 20] = [
        (Down, Area::Panel, Some(Item::AllApps)),
        (Down, Area::Panel, Some(app("b0/x"))),
        (Right, Area::Panel, Some(app("b1/x"))),
        (Right, Area::Panel, Some(app("b2/x"))),
        (Right, Area::Panel, Some(app("b3/x"))),
        (Down, Area::Panel, Some(app("b6/x"))),
        (Down, Area::Panel, Some(recent("b0/x"))),
        (Up, Area::Panel, Some(app("b6/x"))),
        (Up, Area::Panel, Some(app("b3/x"))),
        (End, Area::Panel, Some(recent("b0/x"))),
        (Home, Area::Panel, Some(Item::AllApps)),
        (PageDown, Area::Panel, Some(recent("b1/x"))),
        (PageUp, Area::Panel, Some(Item::AllApps)),
        (Left, Area::Panel, Some(Item::AllApps)),
        (Up, Area::Field, None),
        (Tab, Area::Panel, Some(Item::AllApps)),
        (Tab, Area::Places, Some(Item::Name)),
        (Down, Area::Places, Some(Item::Place(Place::Help))),
        (Tab, Area::Field, None),
        (ShiftTab, Area::Places, Some(Item::Name)),
    ];
    for (step, (key, area, chosen)) in cases.into_iter().enumerate() {
        assert_eq!(shown.key(key), Outcome::Moved, "step {step}");
        assert_eq!((shown.area(), shown.chosen()), (area, chosen), "step {step} {key:?}");
    }
}

#[test]
fn keys_that_edit_text_are_the_fields() {
    let mut shown = menu(1920);
    for key in [Key::Left, Key::Right, Key::Home, Key::End, Key::Up, Key::Enter] {
        assert_eq!(shown.key(key), Outcome::Pass, "{key:?}");
    }
}

fn open_of(app: &str, how: How) -> Outcome {
    Outcome::Open { app: app.into(), task: None, how }
}

#[test]
fn enter_and_ctrl_enter_open_and_with_shift_as_administrator() {
    let cases = [
        (Key::Enter, open_of("b0/x", How::Person)),
        (Key::CtrlEnter, open_of("b0/x", How::Person)),
        // A bundle's app does not run as the administrator.
        (Key::CtrlShiftEnter, Outcome::Moved),
    ];
    for (key, want) in cases {
        let mut shown = menu(1920);
        shown.key(Key::Down);
        shown.key(Key::Down);
        assert_eq!(shown.key(key), want);
    }
}

#[test]
fn a_systems_app_opens_as_administrator() {
    let mut shown = menu(1920);
    let got = shown.activate(&Item::Place(Place::Help), Key::CtrlShiftEnter);
    assert_eq!(got, open_of("help", How::Administrator));
}

#[test]
fn each_item_of_the_places_does_its_own() {
    let mut shown = menu(1920);
    for (item, want) in [
        (Item::Name, Outcome::AccountMenu),
        (Item::Place(Place::Help), open_of("help", How::Person)),
        (Item::Lock, Outcome::Session(Ask::Lock)),
        (Item::Power, Outcome::Session(Ask::ShutDown)),
        (Item::PowerMenu, Outcome::PowerMenu),
    ] {
        assert_eq!(shown.press(&item, Key::Enter), want, "{item:?}");
    }
}

fn found(query: &str) -> Results {
    let apps = apps(&["Lockpick", "Dark room"]);
    let window = crate::search::Window { id: 7, title: "Lock notes".into(), app: "Pad".into() };
    Index::new(&apps, &Language::new("en")).search(query, &[window], &usage(), NOW, '.')
}

#[test]
fn recent_has_files_and_apps_by_when_they_were_used() {
    let apps = apps(&["A", "B", "C"]);
    let mut usage = usage();
    for (at, id) in [(NOW - 50, "b2/x"), (NOW - 30, "b0/x"), (NOW - 10, "b1/x")] {
        usage.opened(id, "", at);
    }
    let file = |path: &str, ago: u64| UsedFile { path: path.into(), at: NOW - ago };
    let made = model(Inputs {
        apps: &apps,
        usage: &usage,
        files: vec![file("/users/ana/a.txt", 20), file("/users/ana/b.txt", 40)],
        settings: &settings(&[]),
        person: &Person::default(),
        folders: &Places::new("/users/ana"),
        language: &Language::new("en"),
        administrator: false,
        now: NOW,
    });
    let mut shown = Menu::open(made, size(1920, 1040));
    let recent = |id: &str| Item::Recent(id.into());
    let file = |path: &str| Item::RecentFile(path.into());
    let rows = shown.rows(Area::Panel);
    let expected = [
        vec![Item::AllApps],
        vec![Item::MoreRecent],
        vec![recent("b1/x"), file("/users/ana/a.txt")],
        vec![recent("b0/x"), file("/users/ana/b.txt")],
    ];
    assert_eq!(rows, expected);
    let press = |shown: &mut Menu, item: &Item| shown.press(item, Key::Enter);
    let opened = press(&mut shown, &file("/users/ana/a.txt"));
    assert_eq!(opened, Outcome::File("/users/ana/a.txt".into()));
    assert_eq!(press(&mut shown, &Item::MoreRecent), Outcome::Files(Opens::Recent));
}

/// Files that a search found, whose names begin with what was typed.
fn files(names: &[&str]) -> Vec<Hit> {
    let hit = |name: &&str| Hit {
        target: Target::File(format!("/users/ana/{name}")),
        name: (*name).to_owned(),
        kind: crate::search::Kind::Start,
        matched: Vec::new(),
    };
    names.iter().map(hit).collect()
}

/// What the rows of `shown` open, with a mark before the first of a group.
fn listed(shown: &Menu) -> Vec<String> {
    let row = |row: &Row| {
        let mark = row.heading.map_or(String::new(), |heading| format!("{heading:?}: "));
        format!("{mark}{}", row.hit.name)
    };
    shown.results().iter().map(row).collect()
}

#[test]
fn three_files_show_beside_other_results_five_alone_and_all_when_they_are_asked_for() {
    let names = ["1", "2", "3", "4", "5", "6", "7"];
    let mut shown = menu(1920);
    shown.typed("loc", &found("loc").with_files(files(&names), Some("loc")));
    let among = listed(&shown);
    assert_eq!(among[..2], ["Best: Lockpick", "Windows: Lock notes"]);
    assert_eq!(among[2..6], ["Files: 1", "2", "3", "loc"]);
    assert!(among[6].starts_with("Actions: "));
    let groups = [Group::Apps, Group::Windows, Group::Files, Group::Actions];
    assert_eq!(shown.groups(), groups);
    shown.press(&Item::Group(Some(Group::Files)), Key::Enter);
    assert_eq!(listed(&shown), ["Files: 1", "2", "3", "4", "5", "6", "7", "loc"]);

    shown.typed("x", &Results::default().with_files(files(&names), Some("x")));
    assert_eq!(listed(&shown), ["Best: 1", "Files: 2", "3", "4", "5", "6", "x"]);
    assert_eq!(shown.key(Key::Enter), Outcome::File("/users/ana/1".into()));
    shown.press(&Item::Result(6), Key::Enter);
    assert_eq!(shown.press(&Item::Result(6), Key::Enter), Outcome::AllFiles("x".into()));
}

#[test]
fn five_of_settings_show_beside_other_results_and_all_alone_or_when_they_are_asked_for() {
    let setting = |at: usize| Hit {
        target: Target::Setting(format!("taskbar/{at}")),
        name: format!("{at}"),
        kind: crate::search::Kind::Start,
        matched: Vec::new(),
    };
    let settings: Vec<Hit> = (0..70).map(setting).collect();
    let mut shown = menu(1920);
    let found = Results { settings, ..found("lockpick") };
    shown.typed("lockpick", &found);
    assert_eq!(listed(&shown), ["Best: Lockpick", "Settings: 0", "1", "2", "3", "4"]);
    shown.press(&Item::Group(Some(Group::Settings)), Key::Enter);
    assert_eq!(shown.results().len(), RESULTS_MOST);
    // No button shows them alone where nothing else was found.
    shown.typed("x", &Results { best: None, ..found });
    assert_eq!((shown.groups(), shown.results().len()), (Vec::new(), RESULTS_MOST));
    let opens = Outcome::Settings("taskbar/6".into());
    assert_eq!(shown.press(&Item::Result(6), Key::Enter), opens);
}

#[test]
fn files_that_come_leave_the_choice_to_whoever_made_one() {
    let near = found("lokcpick");
    assert_eq!(near.best.as_ref().unwrap().kind, crate::search::Kind::Near);
    let with_files = near.clone().with_files(files(&["lokcpick.txt"]), Some("lokcpick"));
    let target = |shown: &Menu| shown.results()[shown.result().unwrap()].hit.target.clone();
    let mut shown = menu(1920);
    shown.typed("lokcpick", &near);
    shown.files_came(&with_files);
    assert_eq!(target(&shown), Target::File("/users/ana/lokcpick.txt".into()));

    let few = found("loc");
    shown.typed("loc", &few);
    shown.key(Key::Down);
    let before = target(&shown);
    shown.files_came(&few.with_files(files(&["1", "2"]), Some("loc")));
    assert_eq!(target(&shown), before);
}

#[test]
fn typing_shows_rows_that_enter_opens_with_the_first_chosen() {
    let mut shown = menu(1920);
    shown.typed("loc", &found("loc"));
    assert_eq!((shown.view(), shown.area()), (&View::Search, Area::Field));
    let headings: Vec<_> = shown.results().iter().map(|r| r.heading).collect();
    assert_eq!(headings, [Heading::Best, Heading::Windows, Heading::Actions].map(Some));
    assert_eq!(shown.chosen(), Some(Item::Result(0)));
    assert_eq!(shown.key(Key::Enter), open_of("b0/x", How::Person));
    assert_eq!(shown.key(Key::Down), Outcome::Moved);
    assert_eq!((shown.area(), shown.key(Key::Enter)), (Area::Field, Outcome::Show(7)));
    shown.key(Key::Down);
    assert_eq!(shown.key(Key::Enter), Outcome::Session(Ask::Lock));
    assert_eq!(shown.key(Key::Left), Outcome::Pass);
    shown.typed("18*24", &found("18*24"));
    assert_eq!(shown.key(Key::Enter), Outcome::Copy("432".into()));
    shown.typed("dark theme", &found("dark theme"));
    assert_eq!(shown.key(Key::Enter), Outcome::DarkTheme);
    shown.typed("qqqq |", &found("qqqq |"));
    assert_eq!((shown.results().len(), shown.key(Key::Enter)), (0, Outcome::Moved));
}

#[test]
fn tab_goes_from_the_results_to_what_can_be_done_with_the_chosen_one_and_back_to_it() {
    let mut shown = menu(1920);
    shown.typed("lock", &found("lock"));
    shown.key(Key::Down);
    assert_eq!(shown.result(), Some(1));
    // A window has nothing to do beside opening it.
    shown.key(Key::Tab);
    assert_eq!((shown.area(), shown.result()), (Area::Places, Some(1)));
    shown.key(Key::ShiftTab);
    shown.set_actions(3);
    for (key, area, chosen) in [
        (Key::Tab, Area::Actions, Item::Act(0)),
        (Key::Down, Area::Actions, Item::Act(1)),
        (Key::Down, Area::Actions, Item::Act(2)),
    ] {
        shown.key(key);
        assert_eq!((shown.area(), shown.chosen()), (area, Some(chosen)));
    }
    assert_eq!((shown.key(Key::Enter), shown.result()), (Outcome::Act(2), Some(1)));
    shown.set_actions(1);
    assert_eq!((shown.area(), shown.chosen()), (Area::Field, Some(Item::Result(1))));
}

#[test]
fn a_group_of_the_results_shows_alone_and_the_groups_show_only_with_two() {
    let mut shown = menu(1920);
    shown.typed("lock", &found("lock"));
    assert_eq!(shown.groups(), [Group::Apps, Group::Windows, Group::Actions]);
    shown.key(Key::ShiftTab);
    assert_eq!((shown.area(), shown.chosen()), (Area::Groups, Some(Item::Group(None))));
    shown.key(Key::Right);
    shown.key(Key::Right);
    shown.key(Key::Enter);
    assert_eq!((shown.only(), shown.area()), (Some(Group::Windows), Area::Groups));
    assert_eq!(shown.results().len(), 1);
    assert_eq!(shown.press(&Item::Group(None), Key::Enter), Outcome::Moved);
    assert_eq!((shown.only(), shown.results().len()), (None, 3));
    shown.press(&Item::Group(Some(Group::Actions)), Key::Enter);
    shown.typed("dark theme", &found("dark theme"));
    assert_eq!((shown.only(), shown.groups()), (None, Vec::new()));
}

#[test]
fn escape_goes_one_step_back_and_then_closes() {
    let mut shown = menu(1920);
    shown.typed("lock", &found("lock"));
    shown.details("b0/x");
    shown.details("b1/x");
    assert_eq!(shown.view(), &View::Details("b1/x".into()));
    assert_eq!(shown.rows(Area::Panel), [[Item::Back]]);
    assert_eq!((shown.key(Key::Escape), shown.view().clone()), (Outcome::Moved, View::Search));
    assert_eq!((shown.key(Key::Escape), shown.query()), (Outcome::Moved, ""));
    shown.show_all();
    assert_eq!((shown.key(Key::Escape), shown.view().clone()), (Outcome::Moved, View::Home));
    assert_eq!(shown.key(Key::Escape), Outcome::Close);
    shown.typed("a", &found("a"));
    shown.typed("", &Results::default());
    assert_eq!(shown.view(), &View::Home);
}

#[test]
fn a_letter_goes_to_its_first_app_in_all_apps() {
    let mut shown = menu(1920);
    shown.jump('C');
    assert_eq!((shown.view(), shown.chosen()), (&View::All, Some(app("b2/x"))));
    shown.jump('Q');
    assert_eq!(shown.chosen(), Some(app("b2/x")));
}

#[test]
fn a_model_made_anew_keeps_what_is_chosen() {
    let mut shown = menu(1920);
    shown.show_all();
    shown.jump('C');
    let model = made(&apps(&["D", "E", "C", "A"]), &usage(), &settings(&[]), "en");
    let (whole, none) = (size(1920, 1040), Results::default());
    shown.refresh(model, whole, &none);
    assert_eq!(shown.chosen(), Some(app("b2/x")));
    shown.refresh(Model::default(), whole, &none);
    assert_eq!(shown.chosen(), Some(Item::Back));
}

#[test]
fn a_result_stays_chosen_while_windows_come_and_go() {
    let mut shown = menu(1920);
    let before = found("loc");
    shown.typed("loc", &before);
    shown.key(Key::Down);
    let window = |menu: &Menu| menu.result().map(|at| menu.results()[at].hit.target.clone());
    assert_eq!(window(&shown), Some(Target::Window(7)));
    let more = Results { apps: before.best.clone().into_iter().collect(), ..before.clone() };
    shown.refresh(Model::default(), size(1920, 1040), &more);
    assert_eq!((shown.result(), window(&shown)), (Some(2), Some(Target::Window(7))));
    let gone = Results { windows: Vec::new(), ..before };
    shown.refresh(Model::default(), size(1920, 1040), &gone);
    assert_eq!(shown.result(), Some(0), "the best match, now that the window is closed");
}

/// Settings and the manual, which the places open.
fn systems() -> Apps {
    let system = |id: &str| launchers::System {
        launcher: Launcher { id: id.into(), name: id.into(), ..Launcher::default() },
        program: "/system/commands/x".into(),
        arguments: vec![],
        task_arguments: std::collections::BTreeMap::new(),
        pages: Vec::new(),
        links: None,
        app: None,
        starts: true,
        administrator: Vec::new(),
    };
    Apps::join(&[], &["atlas", "settings", "help"].map(system), &[], &Language::new("en"))
}

/// The settings of a person whose desktop.json has `super_menu`.
fn of(super_menu: &str) -> Settings {
    let mut desktop = settings_file::desktop::Desktop::default();
    let text = format!(r#"{{"super_menu": {super_menu}}}"#);
    let person = settings_file::desktop::Whose::Person;
    assert_eq!(desktop.lay("the person's", &text, person), [""; 0]);
    desktop.super_menu
}

/// The words of the places that `model` has.
fn words(model: &Model) -> String {
    let words: Vec<&str> = model.places.iter().map(Place::word).collect();
    words.join(" ")
}

#[test]
fn the_places_are_as_the_person_has_them() {
    let places = |settings: &str| words(&made(&systems(), &usage(), &of(settings), "en"));
    assert_eq!(places("{}"), "home documents pictures music downloads computer settings help");
    let changed = r#"{"places": {"order": ["run", "/data", "help"], "added": ["run", "/data"]}}"#;
    assert_eq!(
        places(changed),
        "home documents pictures music downloads computer settings run /data help"
    );
    let hidden = r#"{"places": {"hidden": ["settings", "home", "music", "computer"]}}"#;
    assert_eq!(places(hidden), "documents pictures downloads help");
    // What nothing is there to open has no line.
    let bare = made(&Apps::default(), &usage(), &of(r#"{"places": {"added": ["run"]}}"#), "en");
    assert_eq!(bare.places, [Place::Run]);
}

#[test]
fn a_place_opens_what_it_is_called() {
    let settings = of(r#"{"places": {"added": ["run", "/data/plans"]}}"#);
    let model = made(&systems(), &usage(), &settings, "en");
    let folders = Places::new("/users/ana");
    let mut shown = Menu::open(model.clone(), size(1920, 1040));
    let folder = |path: &str| Outcome::Files(Opens::Folder(path.into()));
    let computer = |how| Outcome::Open { app: ATLAS.into(), task: Some("computer".into()), how };
    let opens = [
        ("Home", folder("/users/ana")),
        ("Documents", folder("/users/ana/documents")),
        ("Pictures", folder("/users/ana/pictures")),
        ("Music", folder("/users/ana/music")),
        ("Downloads", folder("/users/ana/downloads")),
        ("plans", folder("/data/plans")),
        ("Computer", computer(How::Person)),
        ("Settings", open_of("settings", How::Person)),
        ("Help", open_of("help", How::Person)),
        ("Run", Outcome::Run),
    ];
    assert_eq!(model.places.len(), opens.len());
    for (place, (name, opens)) in model.places.iter().zip(opens) {
        assert_eq!(crate::text::english(&place.name(&folders)), name);
        let item = Item::Place(place.clone());
        assert_eq!(shown.press(&item, Key::Enter), opens, "{name}");
        // Atlas never runs as the administrator.
        if place.launcher() == Some(ATLAS) {
            assert_eq!(shown.press(&item, Key::CtrlShiftEnter), opens, "{name}");
        }
    }
}

#[test]
fn a_gap_parts_the_folders_the_computer_and_the_rest() {
    let model = made(&systems(), &usage(), &of(r#"{"places": {"added": ["/data"]}}"#), "en");
    let gaps = model.places.windows(2).filter(|two| !two[0].is_akin(&two[1]));
    let after: Vec<&str> = gaps.map(|two| two[0].word()).collect();
    assert_eq!(after, ["/data", "computer"]);
}

#[test]
fn without_the_person_the_column_starts_with_the_places() {
    let only = r#"{"show_person": false, "places": {"hidden":
        ["home", "documents", "pictures", "music", "downloads", "computer"]}}"#;
    let model = made(&systems(), &usage(), &of(only), "en");
    assert_eq!(model.person, None);
    for (width, first) in [
        (1920, vec![vec![Item::Place(Place::Settings)], vec![Item::Place(Place::Help)]]),
        (640, vec![vec![Item::Place(Place::Settings), Item::Place(Place::Help)]]),
    ] {
        let rows = Menu::open(model.clone(), size(width, 1040)).rows(Area::Places);
        assert_eq!(rows[..rows.len() - 1], first[..], "{width}");
    }
}

#[test]
fn do_not_disturb_is_found_by_its_words_and_enter_turns_it() {
    let mut shown = menu(1280);
    for words in ["do not disturb", "quiet", "mute notifications", "focus"] {
        shown.typed(words, &found(words));
        assert_eq!(shown.key(Key::Enter), Outcome::DoNotDisturb, "{words}");
    }
}

#[test]
fn where_nothing_is_found_enter_runs_what_is_typed_unless_the_run_box_cannot() {
    let mut shown = menu(1280);
    shown.typed("qqqq now", &found("qqqq now"));
    assert_eq!(shown.key(Key::Enter), Outcome::RunLine("qqqq now".into()));
    for line in ["qqqq | zzzz", "qqqq \"open"] {
        shown.typed(line, &found(line));
        assert_eq!((shown.results().len(), shown.key(Key::Enter)), (0, Outcome::Moved), "{line}");
    }
}

#[test]
fn the_keyboard_leaves_the_actions_of_a_result_that_went_and_the_details_of_an_app() {
    let mut shown = menu(1280);
    shown.typed("dark theme", &found("dark theme"));
    shown.set_actions(2);
    shown.key(Key::Tab);
    assert_eq!(shown.area(), Area::Actions);
    let (model, size) = (shown.model().clone(), shown.size());
    shown.refresh(model, size, &found("18*24"));
    assert_eq!(shown.area(), Area::Field);
    shown.details("a/x");
    shown.leave_details();
    assert_eq!(*shown.view(), View::Search);
}
