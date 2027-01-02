// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps desktopd has started (`dukovo_shell_manager_v1.launch`): what
//! is refused at once, how a start is answered, and where its window
//! opens.

use std::collections::BTreeMap;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use display::screen_link::{Launches, Opens, Says};
use input::abi::{KEY_A, KEY_D};
use launchers::run::{BYTES_MAX, Command};
use launchers::{Launcher, System, Task};
use sysapi::memory::MemoryFile;
use window_protocols::client::{ShellRun, ShellTold as Told};
use window_protocols::consent::How as ForClient;
use window_protocols::shell::{FOLDER_MOST, How, ID_MOST, state};

use super::consent::Actionsd;
use super::desks::{SUPER_CTRL, active, chord};
use super::desktopd::{Desktopd, shows, titled};
use super::foreign::{has_keys, shows_for};
use super::typed::program;
use super::who::app;
use super::{Program, World};
use crate::clients::Kind;
use crate::shell_protocol::launch::Start;

const NOTES: &str = "org.example.notes/main";

fn launcher(id: &str, tasks: &[&str]) -> Launcher {
    let task = |id: &&str| Task { id: (*id).to_owned(), name: String::new() };
    let tasks = tasks.iter().map(task).collect();
    Launcher { id: id.to_owned(), tasks, terminal: id == "logs", ..Launcher::default() }
}

/// The system's launchers in the tests: a terminal, the log in one, and
/// Settings, of which one process runs.
fn system() -> Vec<System> {
    let words = |words: &[&str]| words.iter().map(|&word| word.to_owned()).collect::<Vec<_>>();
    let terminal = System {
        launcher: launcher("terminal", &[]),
        program: "/system/commands/terminal".to_owned(),
        arguments: Vec::new(),
        task_arguments: BTreeMap::new(),
        pages: Vec::new(),
        links: None,
        app: None,
        starts: true,
        administrator: Vec::new(),
    };
    let logs = System {
        launcher: launcher("logs", &["boot"]),
        program: "/system/commands/log".to_owned(),
        arguments: words(&["-f"]),
        task_arguments: BTreeMap::from([("boot".to_owned(), words(&["-b"]))]),
        pages: vec!["this-week".to_owned()],
        links: None,
        app: Some("org.dukovo.logs".to_owned()),
        starts: true,
        administrator: Vec::new(),
    };
    let settings = System {
        launcher: launcher("settings", &[]),
        program: "/system/commands/settings".to_owned(),
        arguments: Vec::new(),
        task_arguments: BTreeMap::new(),
        pages: vec!["sound".to_owned()],
        links: None,
        app: Some("org.dukovo.settings".to_owned()),
        starts: true,
        administrator: Vec::new(),
    };
    vec![terminal, logs, settings]
}

/// A desktopd in a desktop that knows its launchers.
fn with_launchers() -> (World, Desktopd) {
    let mut world = World::one_screen();
    world.desktop.set_system_launchers(system());
    world.desktop.set_bundles(vec![launcher(NOTES, &["new"])]);
    let desktopd = Desktopd::on(&mut world);
    desktopd.told(&mut world);
    (world, desktopd)
}

/// Asks for `launcher`, and returns the start the session is to do.
fn asked(world: &mut World, desktopd: &Desktopd, launcher: &str, serial: u32) -> Start {
    desktopd.shell.launch(7, launcher, "", "", How::Person, serial).unwrap();
    desktopd.catches_up(world);
    let mut starts = world.desktop.take_launches();
    assert_eq!(starts.len(), 1);
    starts.remove(0)
}

/// Why the start of `launcher` with `task` as `how` is refused.
fn why(
    world: &mut World,
    desktopd: &Desktopd,
    launcher: &str,
    task: &str,
    how: How,
) -> Option<String> {
    desktopd.shell.launch(9, launcher, task, "", how, 0).unwrap();
    let told = desktopd.told(world);
    match (&told[..], world.desktop.take_launches().len()) {
        ([], 1) => None,
        ([Told::NotLaunched { token: 9, why }], 0) => Some(why.clone()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_start_is_given_to_the_session_and_its_answer_to_desktopd_under_its_own_number() {
    let (mut world, desktopd) = with_launchers();
    let [serial, another] = [(); 2].map(|()| desktopd.serial(&mut world));
    desktopd.shell.launch(70, NOTES, "new", "", How::Person, serial).unwrap();
    desktopd.shell.launch(71, "logs", "", "", How::Administrator, another).unwrap();
    desktopd.catches_up(&mut world);
    let starts = world.desktop.take_launches();
    let [notes, logs] = &starts[..] else { panic!("{starts:?}") };
    assert_eq!((&*notes.launcher, notes.task.as_deref()), (NOTES, Some("new")));
    assert_eq!((notes.how, notes.by_person), (How::Person, true));
    assert_eq!((&*logs.launcher, logs.task.as_deref()), ("logs", None));
    assert_eq!((logs.how, logs.by_person), (How::Administrator, true));
    assert!(world.desktop.take_launches().is_empty());
    world.desktop.launched(logs.token, Err("The administrator said no."));
    world.desktop.launched(notes.token, Ok(40));
    let why = "The administrator said no.".to_owned();
    let expected = [Told::NotLaunched { token: 71, why }, Told::Launched(70)];
    assert_eq!(desktopd.told(&mut world), expected);
    // An answer to nothing that waits is none.
    world.desktop.launched(notes.token, Ok(41));
    world.desktop.launched(u32::MAX, Err("No."));
    assert_eq!(desktopd.told(&mut world), []);
}

/// What sessiond is asked to start, of all it is told.
fn sessiond_starts(world: &mut World) -> Vec<Says> {
    world.desktop.launch_by_sessiond();
    let mut says = world.desktop.take_says();
    says.retain(|says| matches!(says, Says::Launch { .. }));
    says
}

#[test]
fn sessiond_starts_what_a_launcher_names_and_its_answer_reaches_desktopd() {
    let (mut world, desktopd) = with_launchers();
    world.desktop.sessiond_is_there(true);
    let [serial, another] = [(); 2].map(|()| desktopd.serial(&mut world));
    desktopd.shell.launch(70, NOTES, "new", "", How::Person, serial).unwrap();
    // Without the person's serial a program opens behind.
    desktopd.shell.launch(71, NOTES, "", "", How::Person, 0).unwrap();
    desktopd.shell.launch(72, "logs", "boot", "", How::Person, 0).unwrap();
    desktopd.shell.launch(73, "terminal", "", "", How::Administrator, another).unwrap();
    desktopd.catches_up(&mut world);
    let starts = sessiond_starts(&mut world);
    let asked: Vec<_> = starts
        .iter()
        .map(|says| match says {
            Says::Launch { launcher, task, how, .. } => (&**launcher, task.as_deref(), *how),
            other => panic!("{other:?}"),
        })
        .collect();
    let expected = [
        (NOTES, Some("new"), Launches::InFront),
        (NOTES, None, Launches::Behind),
        ("logs", Some("boot"), Launches::InTerminal),
        ("terminal", None, Launches::Administrator),
    ];
    assert_eq!(asked, expected);
    let numbers = starts.iter().map(|says| match says {
        Says::Launch { serial, .. } => *serial,
        other => panic!("{other:?}"),
    });
    let numbers: Vec<u32> = numbers.collect();
    world.desktop.app_started(numbers[1], Ok(40));
    let why = "The app is not installed.";
    world.desktop.app_started(numbers[0], Err(why));
    let refused = |token, why: &str| Told::NotLaunched { token, why: why.to_owned() };
    assert_eq!(desktopd.told(&mut world), [Told::Launched(71), refused(70, why)]);
    // What sessiond had not answered as it went, it never will.
    world.desktop.sessiond_is_there(false);
    let gone = "The session lost its sign-in screen.";
    assert_eq!(desktopd.told(&mut world), [refused(72, gone), refused(73, gone)]);
    world.desktop.app_started(numbers[2], Ok(41));
    assert_eq!(desktopd.told(&mut world), []);
}

#[test]
fn one_press_starts_every_chosen_icon_for_the_person_and_nothing_as_the_administrator() {
    let (mut world, desktopd) = with_launchers();
    let serial = desktopd.serial(&mut world);
    for (token, launcher) in [(70, NOTES), (71, "logs"), (72, NOTES)] {
        desktopd.shell.launch(token, launcher, "", "", How::Person, serial).unwrap();
    }
    desktopd.shell.launch(73, "logs", "", "", How::Administrator, serial).unwrap();
    desktopd.catches_up(&mut world);
    let starts = world.desktop.take_launches();
    assert_eq!(starts.len(), 3);
    assert!(starts.iter().all(|start| start.by_person), "{starts:?}");
    let why = "Only the person can start something as the administrator.".to_owned();
    assert_eq!(desktopd.told(&mut world), [Told::NotLaunched { token: 73, why }]);
}

#[test]
fn a_page_of_a_system_launcher_is_asked_for_as_a_task_is() {
    let (mut world, desktopd) = with_launchers();
    desktopd.shell.launch(9, "logs", "this-week", "", How::Person, 0).unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!(world.desktop.take_launches().len(), 1);
}

#[test]
fn every_page_of_settings_is_opened_from_the_desktop() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
    let settings = launchers::system_launcher(&folder, "settings").unwrap();
    let mut pages = settings.pages.clone();
    assert!(pages.len() > 1);
    // A page may be asked for with the thing on it that is to show.
    pages.push(format!("{}/mine", pages[0]));
    let mut world = World::one_screen();
    world.desktop.set_system_launchers(vec![settings]);
    let desktopd = Desktopd::on(&mut world);
    desktopd.told(&mut world);
    for page in pages {
        desktopd.shell.launch(9, "settings", &page, "", How::Person, 0).unwrap();
        desktopd.catches_up(&mut world);
        let starts = world.desktop.take_launches();
        let [start] = &starts[..] else { panic!("{page}: {starts:?}") };
        assert_eq!(start.task.as_deref(), Some(&*page));
        world.desktop.launched(start.token, Ok(40));
        assert_eq!(desktopd.told(&mut world), [Told::Launched(9)]);
    }
    let unknown = why(&mut world, &desktopd, "settings", "fonts", How::Person);
    assert_eq!(unknown.as_deref(), Some("The app has no such task."));
}

#[test]
fn an_installed_app_starts_as_at_sign_in_and_a_program_of_the_system_s_does_not() {
    let (mut world, desktopd) = with_launchers();
    let mut why =
        |launcher: &str, task: &str| why(&mut world, &desktopd, launcher, task, How::Quiet);
    assert_eq!(why(NOTES, "@sign-in"), None);
    for (launcher, task) in [("logs", "@sign-in"), (NOTES, "@sign-out"), (NOTES, "@")] {
        let why = why(launcher, task);
        assert_eq!(why.as_deref(), Some("The app has no such task."), "{launcher} {task}");
    }
}

#[test]
fn what_cannot_be_started_is_refused_at_once_with_words() {
    let (mut world, desktopd) = with_launchers();
    let why = |world: &mut World, launcher: &str, task: &str, how| {
        why(world, &desktopd, launcher, task, how)
    };
    let person = How::Person;
    for unknown in ["", "help", "org.example.other/main", "org.example.notes", "../logs", "logs/x"]
    {
        let why = why(&mut world, unknown, "", person);
        assert_eq!(why.as_deref(), Some("There is no app of that name."), "{unknown}");
    }
    let no_task = why(&mut world, "logs", "new", person);
    assert_eq!(no_task.as_deref(), Some("The app has no such task."));
    let sandboxed = why(&mut world, NOTES, "", How::Administrator);
    let words = "Only the system's own programs run as the administrator.";
    assert_eq!(sandboxed.as_deref(), Some(words));
    let alone = why(&mut world, "logs", "boot", How::Administrator);
    let words = "Only the person can start something as the administrator.";
    assert_eq!(alone.as_deref(), Some(words));
    let now = world.now();
    world.desktop.lock(true, now);
    desktopd.told(&mut world);
    let locked = why(&mut world, "logs", "", person);
    assert_eq!(locked.as_deref(), Some("The screen is locked."));
    world.desktop.lock(false, now);
    world.kernel.borrow_mut().lend(false);
    desktopd.told(&mut world);
    let away = why(&mut world, "logs", "", person);
    assert_eq!(away.as_deref(), Some("Another screen session shows."));
}

#[test]
fn a_program_of_the_system_s_starts_in_the_folder_it_is_asked_to_and_an_app_does_not() {
    let (mut world, desktopd) = with_launchers();
    world.desktop.sessiond_is_there(true);
    let folder = "/volumes/My stick";
    desktopd.shell.launch(70, "terminal", "", folder, How::Person, 0).unwrap();
    desktopd.shell.launch(71, "terminal", "", "", How::Person, 0).unwrap();
    desktopd.shell.launch(72, NOTES, "", folder, How::Person, 0).unwrap();
    let why = "Only the system's own programs start in a folder.".to_owned();
    assert_eq!(desktopd.told(&mut world), [Told::NotLaunched { token: 72, why }]);
    let starts = sessiond_starts(&mut world);
    let folders: Vec<_> = starts
        .iter()
        .map(|says| match says {
            Says::Launch { launcher, folder, .. } => (&**launcher, folder.as_deref()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(folders, [("terminal", Some(folder)), ("terminal", None)]);
}

#[test]
fn a_folder_that_is_no_absolute_path_or_is_too_long_ends_the_connection() {
    let longest = "/f".repeat(FOLDER_MOST / 2);
    for folder in ["home", "../etc", "/a\nb"] {
        let (mut world, desktopd) = with_launchers();
        desktopd.shell.launch(1, "terminal", "", folder, How::Person, 0).unwrap();
        assert!(desktopd.is_ended(&mut world), "{folder:?}");
    }
    let (mut world, desktopd) = with_launchers();
    desktopd.shell.launch(1, "terminal", "", &longest, How::Person, 0).unwrap();
    assert_eq!(desktopd.told(&mut world), []);
    assert_eq!(world.desktop.take_launches()[0].folder.as_deref(), Some(&*longest));
}

#[test]
fn a_launcher_s_id_that_is_too_long_or_holds_a_control_character_ends_the_connection() {
    for id in ["a\nb".to_owned(), "\u{7f}".to_owned()] {
        let (mut world, desktopd) = with_launchers();
        desktopd.shell.launch(1, &id, "", "", How::Person, 0).unwrap();
        assert!(desktopd.is_ended(&mut world), "{id:?}");
        let (mut world, desktopd) = with_launchers();
        desktopd.shell.launch(1, "logs", &id, "", How::Person, 0).unwrap();
        assert!(desktopd.is_ended(&mut world), "{id:?}");
    }
    let (mut world, desktopd) = with_launchers();
    let longest = "a".repeat(ID_MOST);
    assert!(why(&mut world, &desktopd, &longest, "", How::Person).is_some());
}

#[test]
fn no_more_starts_wait_than_the_bound_and_one_that_is_answered_makes_room() {
    let (mut world, desktopd) = with_launchers();
    for token in 0..17 {
        desktopd.shell.launch(token, "terminal", "", "", How::Person, 0).unwrap();
    }
    let why = "Too many apps are being started.".to_owned();
    assert_eq!(desktopd.told(&mut world), [Told::NotLaunched { token: 16, why }]);
    let starts = world.desktop.take_launches();
    assert_eq!(starts.len(), 16);
    world.desktop.launched(starts[3].token, Ok(40));
    assert_eq!(desktopd.told(&mut world), [Told::Launched(3)]);
    desktopd.shell.launch(17, "terminal", "", "", How::Person, 0).unwrap();
    assert_eq!(desktopd.told(&mut world), []);
    assert_eq!(world.desktop.take_launches().len(), 1);
}

#[test]
fn a_start_that_a_desktopd_of_before_asked_for_is_not_answered_to_the_next() {
    let (mut world, desktopd) = with_launchers();
    let start = asked(&mut world, &desktopd, "terminal", 0);
    drop(desktopd);
    world.settle();
    let desktopd = Desktopd::on(&mut world);
    desktopd.told(&mut world);
    world.desktop.launched(start.token, Ok(40));
    assert_eq!(desktopd.told(&mut world), []);
    // Whose the window is stays known.
    let terminal = program(&mut world, 40, Kind::Own);
    shows(&mut world, &terminal, "Shell");
    let window = desktopd.window(&mut world, 0);
    assert_eq!(window.launcher.as_deref(), Some("terminal"));
}

/// Has the terminal started for `serial`, and shows its window after what
/// `meanwhile` does.
fn opens(
    world: &mut World,
    desktopd: &Desktopd,
    serial: u32,
    meanwhile: impl FnOnce(&mut World),
) -> Program {
    let start = asked(world, desktopd, "terminal", serial);
    world.desktop.launched(start.token, Ok(40));
    let terminal = program(world, 40, Kind::Own);
    meanwhile(world);
    shows(world, &terminal, "Shell");
    terminal
}

#[test]
fn a_window_that_the_person_asked_for_opens_in_front_with_the_keyboard() {
    let (mut world, desktopd) = with_launchers();
    let _other = titled(&mut world, "Letter");
    let serial = desktopd.serial(&mut world);
    let terminal = opens(&mut world, &desktopd, serial, |_| {});
    assert!(active(&mut world, &terminal));
    let window = desktopd.window(&mut world, 1);
    assert_eq!((window.launcher.as_deref(), window.state), (Some("terminal"), state::ACTIVE));
    assert_eq!(world.desktop.titles_shown(), ["Letter", "Shell"]);
}

#[test]
fn a_window_that_the_person_did_not_ask_for_opens_behind() {
    let (mut world, desktopd) = with_launchers();
    let other = titled(&mut world, "Letter");
    let terminal = opens(&mut world, &desktopd, 0, |_| {});
    assert!(active(&mut world, &other) && !active(&mut world, &terminal));
    assert_eq!(world.desktop.titles_shown(), ["Shell", "Letter"]);
}

#[test]
fn a_program_of_the_system_starts_for_a_client_by_its_launcher_and_opens_behind() {
    let (mut world, _desktopd) = with_launchers();
    world.desktop.sessiond_is_there(true);
    let actionsd = Actionsd::on(&mut world);
    let other = titled(&mut world, "Letter");
    actionsd.consent.start(70, "org.dukovo.logs", ForClient::Quiet).unwrap();
    actionsd.consent.start(71, "org.dukovo.logs", ForClient::Shown).unwrap();
    // The launcher's own ID is no app's, and nor is an app a launcher.
    actionsd.consent.start(72, "org.dukovo.terminal", ForClient::Quiet).unwrap();
    actionsd.catches_up(&mut world);
    let logs = |serial, how| {
        let launcher = "logs".to_owned();
        let (task, folder, activation) = (None, None, None);
        Says::Launch { serial, launcher, task, folder, how, activation }
    };
    let app = Says::App { serial: 3, id: "org.dukovo.terminal".into(), opens: Opens::Nothing };
    let says = world.desktop.take_says();
    assert_eq!(says, [logs(1, Launches::Windowless), logs(2, Launches::Behind), app]);
    // Each of its windows opens behind until the person used one.
    world.desktop.app_started(1, Ok(40));
    let _logs = ["Log", "Log of today"].map(|title| {
        let log = program(&mut world, 40, Kind::Own);
        shows(&mut world, &log, title);
        assert!(active(&mut world, &other), "{title}");
        log
    });
    assert_eq!(world.desktop.titles_shown(), ["Log", "Log of today", "Letter"]);
}

#[test]
fn a_window_opens_behind_once_the_person_went_on_in_another() {
    let (mut world, desktopd) = with_launchers();
    let other = titled(&mut world, "Letter");
    let serial = desktopd.serial(&mut world);
    let terminal = opens(&mut world, &desktopd, serial, |world| {
        // Past the time in which what is typed waits for a panel.
        world.kernel.borrow_mut().pass(300_000_000);
        world.tap(KEY_A);
    });
    assert!(active(&mut world, &other) && !active(&mut world, &terminal));
}

#[test]
fn a_second_press_in_the_desktop_leaves_what_the_first_started_in_front() {
    let (mut world, desktopd) = with_launchers();
    let other = titled(&mut world, "Letter");
    let serial = desktopd.serial(&mut world);
    let terminal = opens(&mut world, &desktopd, serial, |world| {
        desktopd.serial(world);
    });
    assert!(active(&mut world, &terminal) && !active(&mut world, &other));
}

#[test]
fn what_the_person_does_between_the_press_and_the_start_is_work_elsewhere() {
    let (mut world, desktopd) = with_launchers();
    let [settings, letter] = with_settings_running(&mut world);
    let serial = desktopd.serial(&mut world);
    world.kernel.borrow_mut().pass(300_000_000);
    world.types_into(&letter);
    // desktopd was slow to ask.
    let start = asked(&mut world, &desktopd, "settings", serial);
    world.desktop.launched(start.token, Ok(40));
    world.opens_with(&settings, start.activation.unwrap(), 3);
    assert!(world.works_in(&letter) && !world.works_in(&settings));
}

#[test]
fn only_the_first_window_of_a_start_is_held_to_it() {
    let (mut world, desktopd) = with_launchers();
    let _other = titled(&mut world, "Letter");
    let start = asked(&mut world, &desktopd, NOTES, 0);
    world.desktop.launched(start.token, Ok(40));
    // The process of the start is the runner's, not the app's.
    let [first, second] = [0; 2].map(|_| world.program_as(app("org.example.notes")));
    shows(&mut world, &first, "First");
    assert!(!active(&mut world, &first));
    shows(&mut world, &second, "Second");
    assert!(active(&mut world, &second));
    assert_eq!(desktopd.window(&mut world, 1).launcher.as_deref(), Some(NOTES));
}

/// Settings, which runs for an AI client in the process 39 and has no window,
/// and a letter that the person has in front.
fn with_settings_running(world: &mut World) -> [Program; 2] {
    world.desktop.sessiond_is_there(true);
    let actionsd = Actionsd::on(world);
    let letter = titled(world, "Letter");
    actionsd.consent.start(70, "org.dukovo.settings", ForClient::Quiet).unwrap();
    actionsd.catches_up(world);
    let says = world.desktop.take_says();
    let [Says::Launch { serial, how: Launches::Windowless, activation: None, .. }] = says[..]
    else {
        panic!("{says:?}")
    };
    world.desktop.app_started(serial, Ok(39));
    [program(world, 39, Kind::Own), letter]
}

/// Starts Settings for a press of the person's in the desktop, as the process
/// `process`. Returns the token that it is given.
fn settings_started(world: &mut World, desktopd: &Desktopd, process: u64) -> String {
    let serial = desktopd.serial(world);
    let start = asked(world, desktopd, "settings", serial);
    world.desktop.launched(start.token, Ok(process));
    start.activation.unwrap()
}

#[test]
fn a_program_that_runs_comes_back_from_the_minimized_ones_and_the_person_goes_to_its_desktop() {
    let (mut world, desktopd) = with_launchers();
    let [settings, letter] = with_settings_running(&mut world);
    let token = settings_started(&mut world, &desktopd, 40);
    world.opens_with(&settings, token, 3);
    world.ask(&settings, |client| client.minimize().unwrap());
    world.settle();
    assert!(world.works_in(&letter));
    let token = settings_started(&mut world, &desktopd, 41);
    world.comes_forward(&settings, token);
    assert!(world.works_in(&settings));
    assert_eq!(world.desktop.titles_shown().len(), 2);

    chord(&mut world, &SUPER_CTRL, KEY_D);
    assert_eq!(world.desktop.titles_shown().len(), 0);
    let token = settings_started(&mut world, &desktopd, 42);
    world.comes_forward(&settings, token);
    assert_eq!(world.desktop.titles_shown().len(), 2);
    assert!(world.works_in(&settings));
    // What nobody asked for brings nobody anywhere.
    chord(&mut world, &SUPER_CTRL, KEY_D);
    let of_nothing = world.ask(&settings, |client| client.token(None).unwrap());
    world.comes_forward(&settings, of_nothing);
    assert_eq!(world.desktop.titles_shown().len(), 0);
}

/// What the window server says of how `launcher` opens, which the desktop
/// starts itself for its input `serial`: whether that was a press, and the
/// token.
fn opens_here(
    world: &mut World,
    desktopd: &Desktopd,
    launcher: &str,
    serial: u32,
) -> (bool, String) {
    desktopd.shell.open_here(9, launcher, serial).unwrap();
    let answer = desktopd.told(world).into_iter().find_map(|told| match told {
        Told::OpensFor { token: 9, pressed, activation } => Some((pressed, activation)),
        _ => None,
    });
    answer.unwrap()
}

#[test]
fn what_the_desktop_starts_itself_for_the_person_comes_in_front_by_a_token_too() {
    let (mut world, desktopd) = with_launchers();
    let [settings, letter] = with_settings_running(&mut world);
    // Nothing that the person did in the desktop led to it.
    assert_eq!(opens_here(&mut world, &desktopd, "settings", 0), (false, String::new()));
    let serial = desktopd.serial(&mut world);
    let (pressed, token) = opens_here(&mut world, &desktopd, "settings", serial);
    assert!(pressed);
    world.opens_with(&settings, token, 3);
    assert!(world.works_in(&settings) && !world.works_in(&letter));
    assert_eq!(desktopd.window(&mut world, 1).launcher.as_deref(), Some("settings"));
}

#[test]
fn a_program_that_hears_of_a_press_in_the_desktop_comes_in_front_and_is_taken_for_no_app() {
    let (mut world, desktopd) = with_launchers();
    let [_, letter] = with_settings_running(&mut world);
    let program = program(&mut world, 45, Kind::Own);
    let serial = desktopd.serial(&mut world);
    let (pressed, token) = opens_here(&mut world, &desktopd, "", serial);
    assert!(pressed);
    world.opens_with(&program, token, 3);
    assert!(world.works_in(&program) && !world.works_in(&letter));
    assert_eq!(desktopd.window(&mut world, 1).launcher, None);
}

#[test]
fn a_program_that_runs_comes_in_front_by_the_token_of_the_start_that_was_handed_to_it() {
    let (mut world, desktopd) = with_launchers();
    let [settings, letter] = with_settings_running(&mut world);
    // The process that was started hands over what it was started with and
    // ends, and Settings opens its first window.
    let token = settings_started(&mut world, &desktopd, 40);
    world.opens_with(&settings, token.clone(), 3);
    assert!(world.works_in(&settings) && !world.works_in(&letter));
    let window = desktopd.window(&mut world, 1);
    assert_eq!(window.launcher.as_deref(), Some("settings"));
    // The person goes on in the letter, and opens another page.
    let answer = world.token_of_a_key(&settings);
    world.comes_forward(&letter, answer);
    assert!(world.works_in(&letter));
    world.comes_forward(&settings, token);
    assert!(world.works_in(&letter), "a token is good once");
    let token = settings_started(&mut world, &desktopd, 41);
    world.comes_forward(&settings, token);
    assert!(world.works_in(&settings));
}

#[test]
fn a_program_that_the_person_started_and_left_for_another_comes_up_behind_that() {
    let (mut world, desktopd) = with_launchers();
    let [settings, letter] = with_settings_running(&mut world);
    let token = settings_started(&mut world, &desktopd, 40);
    // Past the time in which what is typed waits for a panel.
    world.kernel.borrow_mut().pass(300_000_000);
    world.types_into(&letter);
    // A press in the desktop after that does not bring it back.
    desktopd.serial(&mut world);
    world.opens_with(&settings, token, 3);
    assert!(world.works_in(&letter) && !world.works_in(&settings));
}

#[test]
fn one_start_brings_one_window_in_front() {
    let (mut world, desktopd) = with_launchers();
    let [settings, letter] = with_settings_running(&mut world);
    // The process that was started opens the window itself, with no token.
    let token = settings_started(&mut world, &desktopd, 40);
    let started = program(&mut world, 40, Kind::Own);
    shows(&mut world, &started, "Settings");
    assert!(active(&mut world, &started));
    let answer = world.token_of_a_key(&started);
    world.comes_forward(&letter, answer);
    // The other finds the token, and is worth nothing by it.
    world.opens_with(&settings, token, 3);
    assert!(world.works_in(&letter) && !world.works_in(&settings));
}

#[test]
fn a_window_that_comes_before_the_answer_to_its_start_is_that_start_s() {
    let (mut world, desktopd) = with_launchers();
    let _letter = titled(&mut world, "Letter");
    let serial = desktopd.serial(&mut world);
    let start = asked(&mut world, &desktopd, NOTES, serial);
    let notes = world.program_as(app("org.example.notes"));
    world.opens_with(&notes, start.activation.unwrap(), 3);
    assert!(world.works_in(&notes));
    world.desktop.launched(start.token, Ok(40));
    // The window of a second start is not taken for that of the first.
    let quiet = asked(&mut world, &desktopd, NOTES, 0);
    world.desktop.launched(quiet.token, Ok(41));
    let later = world.program_as(app("org.example.notes"));
    shows(&mut world, &later, "Later");
    assert!(!active(&mut world, &later) && active(&mut world, &notes));
}

#[test]
fn a_token_goes_with_what_the_person_starts_and_has_windows_and_with_nothing_else() {
    let (mut world, desktopd) = with_launchers();
    let mut given = |launcher: &str, how, serial| {
        desktopd.shell.launch(7, launcher, "", "", how, serial).unwrap();
        desktopd.catches_up(&mut world);
        let starts = world.desktop.take_launches();
        let [start] = &starts[..] else { panic!("{starts:?}") };
        start.activation.is_some()
    };
    assert!(!given("settings", How::Person, 0));
    assert!(!given(NOTES, How::Quiet, 0));
    let mut pressed = |launcher, how| {
        let serial = desktopd.serial(&mut world);
        desktopd.shell.launch(8, launcher, "", "", how, serial).unwrap();
        desktopd.catches_up(&mut world);
        world.desktop.take_launches().remove(0).activation.is_some()
    };
    assert!(pressed("settings", How::Person) && pressed(NOTES, How::Person));
    // All that is typed in a terminal would have it.
    assert!(!pressed("terminal", How::Person) && !pressed("logs", How::Person));
    assert!(!pressed("settings", How::Administrator) && !pressed("settings", How::Quiet));
}

#[test]
fn the_system_s_own_launchers_have_the_command_that_starts_them() {
    let (world, _desktopd) = with_launchers();
    let command = |id, task| world.desktop.command_of(id, task);
    assert_eq!(command("terminal", None).unwrap(), ["/system/commands/terminal"]);
    // One that runs in a terminal has one, and a task its own arguments.
    assert_eq!(command("logs", None).unwrap(), ["terminal", "/system/commands/log", "-f"]);
    assert_eq!(command("logs", Some("boot")).unwrap(), ["terminal", "/system/commands/log", "-b"]);
    assert_eq!(command("logs", Some("new")), None);
    assert_eq!(command(NOTES, None), None);
}

/// A command of the person's own.
fn backup() -> Command {
    let words = ["./backup.sh", "--to=a b"].map(str::to_owned).to_vec();
    Command { folder: "/users/ana/scripts".into(), words }
}

/// Has desktopd ask, under `token`, for what `file` holds, started for the
/// launcher `launcher`.
fn runs(desktopd: &Desktopd, token: u32, file: &OwnedFd, launcher: &str, serial: u32) {
    let run = ShellRun { command: file.as_fd(), launcher, terminal: false, how: How::Person };
    desktopd.shell.run(token, run, serial).unwrap();
}

#[test]
fn a_command_of_the_person_s_reaches_sessiond_with_its_file_and_its_window_is_its_launcher_s() {
    let (mut world, desktopd) = with_launchers();
    world.desktop.sessiond_is_there(true);
    let serials = [(); 3].map(|()| desktopd.serial(&mut world));
    let file = backup().seal().unwrap();
    runs(&desktopd, 70, &file, "own/backup", serials[0]);
    runs(&desktopd, 71, &file, "", serials[1]);
    let (command, how) = (file.as_fd(), How::Administrator);
    let run = ShellRun { command, launcher: "", terminal: false, how };
    desktopd.shell.run(72, run, serials[2]).unwrap();
    desktopd.catches_up(&mut world);
    world.desktop.launch_by_sessiond();
    let mut says = world.desktop.take_says();
    says.retain(|says| matches!(says, Says::Run { .. }));
    let numbers: Vec<u32> = says
        .iter()
        .map(|says| match says {
            Says::Run { serial, .. } => *serial,
            other => panic!("{other:?}"),
        })
        .collect();
    let given = |says: &Says| match says {
        Says::Run { activation, .. } => activation.clone(),
        other => panic!("{other:?}"),
    };
    let run = |at: usize, terminal, administrator, launcher: Option<&str>| Says::Run {
        serial: numbers[at],
        terminal,
        administrator,
        launcher: launcher.map(str::to_owned),
        activation: given(&says[at]),
    };
    // What runs as the administrator is answered in a terminal.
    let expected = [
        run(0, false, false, Some("own/backup")),
        run(1, false, false, None),
        run(2, true, true, None),
    ];
    assert_eq!(says, expected);
    // What sessiond hears reads as it was said, or the token has not the form
    // that sessiond knows.
    let read = says.iter().map(|says| Says::parse(says.line().trim_end()).unwrap());
    let read: Vec<_> = read.map(|says| given(&says).is_some()).collect();
    assert_eq!(read, [true, true, false]);
    for number in &numbers {
        let file = world.desktop.take_command(*number).unwrap();
        assert_eq!(Command::unseal(file), Ok(backup()));
        assert!(world.desktop.take_command(*number).is_none());
    }
    // Each process is the program's own, and of the launcher it was started
    // for alone; the terminal's window is the terminal's.
    for (number, process) in numbers.into_iter().zip([40, 41, 42]) {
        world.desktop.app_started(number, Ok(process));
    }
    let launched = [70, 71, 72].map(Told::Launched);
    assert_eq!(desktopd.told(&mut world), launched);
    let programs = [40, 41, 42].map(|process| program(&mut world, process, Kind::Own));
    programs.iter().for_each(|program| shows(&mut world, program, "Backup"));
    let list = desktopd.list(&mut world);
    let launchers: Vec<_> = list.windows.iter().map(|w| w.launcher.as_deref()).collect();
    assert_eq!(launchers, [Some("own/backup"), None, Some("terminal")]);
}

#[test]
fn a_window_that_came_back_to_another_window_server_is_of_the_launcher_sessiond_says() {
    // This one has started nothing itself, and hears of each before desktopd
    // is there.
    let mut world = World::one_screen();
    world.desktop.set_system_launchers(system());
    for (process, launcher) in [(40, "settings"), (41, "terminal"), (42, "own/backup")] {
        world.desktop.was_started_for(process, launcher);
    }
    // What ran in a terminal is said as one of them too, once the desktop is
    // up.
    world.desktop.terminal_started(41);
    world.desktop.terminal_started(42);
    let programs = [40, 41, 42, 43].map(|process| program(&mut world, process, Kind::Own));
    programs.iter().for_each(|program| shows(&mut world, program, "Back"));
    let desktopd = Desktopd::on(&mut world);
    let list = desktopd.list(&mut world);
    let launchers: Vec<_> = list.windows.iter().map(|w| w.launcher.as_deref()).collect();
    assert_eq!(launchers, [Some("settings"), Some("terminal"), Some("own/backup"), None]);
}

#[test]
fn a_window_that_was_told_before_sessiond_answered_is_told_again_as_its_launcher_s() {
    let (mut world, desktopd) = with_launchers();
    let back = program(&mut world, 40, Kind::Own);
    shows(&mut world, &back, "Settings");
    assert_eq!(desktopd.list(&mut world).windows[0].launcher, None);
    world.desktop.was_started_for(40, "settings");
    world.desktop.launchers_said();
    assert_eq!(desktopd.list(&mut world).windows[0].launcher.as_deref(), Some("settings"));
}

#[test]
fn a_command_that_may_not_run_is_refused_with_words_and_none_runs_without_the_person() {
    let (mut world, desktopd) = with_launchers();
    let sealed = backup().seal().unwrap();
    let why = |world: &mut World, file: &OwnedFd, launcher: &str, serial| {
        runs(&desktopd, 9, file, launcher, serial);
        let told = desktopd.told(world);
        assert!(world.desktop.take_launches().is_empty());
        let [Told::NotLaunched { token: 9, why }] = &told[..] else { panic!("{told:?}") };
        why.clone()
    };
    let serial = desktopd.serial(&mut world);
    let only = "Only the person can start a command of their own.";
    assert_eq!(why(&mut world, &sealed, "", 0), only);
    // A command longer than any is, and a file that can still change.
    let mut long = MemoryFile::new().unwrap();
    long.set_len(BYTES_MAX as u64 + 1).unwrap();
    let (_, long) = long.seal_and_give(BYTES_MAX + 1).unwrap();
    assert_eq!(why(&mut world, &long, "", serial), "The command is too long.");
    let open = MemoryFile::new().and_then(MemoryFile::into_fd).unwrap();
    assert_eq!(why(&mut world, &open, "", serial), "The command could not be read.");
    // Its window is no launcher's but one of the person's own.
    for other in ["logs", NOTES, "own/", "own/a/b"] {
        assert_eq!(why(&mut world, &sealed, other, serial), "There is no app of that name.");
    }
    let now = world.now();
    world.desktop.lock(true, now);
    desktopd.told(&mut world);
    assert_eq!(why(&mut world, &sealed, "", serial), "The screen is locked.");
    world.desktop.lock(false, now);
    world.kernel.borrow_mut().lend(false);
    desktopd.told(&mut world);
    assert_eq!(why(&mut world, &sealed, "", serial), "Another screen session shows.");
}

#[test]
fn one_press_starts_the_commands_of_every_chosen_icon() {
    let (mut world, desktopd) = with_launchers();
    let serial = desktopd.serial(&mut world);
    let file = backup().seal().unwrap();
    for token in [70, 71] {
        runs(&desktopd, token, &file, "", serial);
    }
    assert_eq!(desktopd.told(&mut world), []);
    let starts = world.desktop.take_launches();
    assert_eq!(starts.len(), 2);
    for start in starts {
        assert_eq!((start.command, start.by_person), (Some(backup()), true));
    }
}

#[test]
fn what_starts_quietly_is_only_what_the_person_s_launcher_says_and_it_opens_behind() {
    let (mut world, desktopd) = with_launchers();
    let folder = std::env::temp_dir().join(format!("windowd-quiet-{}", std::process::id()));
    let own = launchers::own::Own {
        file: "backup".into(),
        name: "Backup".into(),
        command: backup(),
        ..launchers::own::Own::default()
    };
    launchers::own::write(&folder, &own).unwrap();
    world.desktop.set_own_launchers(folder.clone());
    let quiet = |world: &mut World, command: &Command, launcher: &str, terminal| {
        let file = command.seal().unwrap();
        let run = ShellRun { command: file.as_fd(), launcher, terminal, how: How::Quiet };
        desktopd.shell.run(9, run, 0).unwrap();
        desktopd.catches_up(world);
        world.desktop.take_launches()
    };
    let starts = quiet(&mut world, &backup(), "own/backup", false);
    let [start] = &starts[..] else { panic!("{starts:?}") };
    assert_eq!((start.how, start.by_person), (How::Person, false));
    let other = Command { folder: String::new(), words: vec!["rm".into()] };
    assert!(quiet(&mut world, &other, "own/backup", false).is_empty());
    assert!(quiet(&mut world, &backup(), "own/backup", true).is_empty());
    assert!(quiet(&mut world, &backup(), "own/gone", false).is_empty());
    assert!(quiet(&mut world, &backup(), "", false).is_empty());
    // An app is started quietly as one without the person's serial is, even
    // when a serial of theirs is given.
    let serial = desktopd.serial(&mut world);
    desktopd.shell.launch(10, "logs", "", "", How::Quiet, serial).unwrap();
    desktopd.catches_up(&mut world);
    let starts = world.desktop.take_launches();
    let [start] = &starts[..] else { panic!("{starts:?}") };
    assert_eq!((start.how, start.by_person), (How::Person, false));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_chooser_that_is_started_quietly_has_the_keys_of_the_window_it_is_of() {
    let (mut world, desktopd) = with_launchers();
    let draw = world.window_of(app("org.example.draw"), 7);
    let name = world.ask(&draw, |client| client.export().unwrap());
    // The person pressed something in the app, and nothing of the desktop's.
    desktopd.shell.launch(11, "logs", "this-week/3", "", How::Quiet, 0).unwrap();
    desktopd.catches_up(&mut world);
    let starts = world.desktop.take_launches();
    let [start] = &starts[..] else { panic!("{starts:?}") };
    world.desktop.launched(start.token, Ok(40));
    let chooser = program(&mut world, 40, Kind::Own);
    shows_for(&mut world, &chooser, name);
    assert!(has_keys(&mut world, &chooser));
}
