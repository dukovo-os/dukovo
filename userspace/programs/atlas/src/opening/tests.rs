// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files that are opened from a window, with a docd that says what a test
//! has it say, and a bundled for the sheet that installs an app.

use std::fs::{File, Permissions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use file_kit::opening::Table;
use file_kit::places::Where;
use file_kit::work::Docd;
use file_types::marks;
use file_work::apps::{Answer, Manage, NotOpened, NotOpenedWhy, Opens, With};
use file_work::ask::{self, Ask};
use file_work::plan::Act;
use launchers::Launcher;
use launchers::openers::{Opener, Openers, Step};

use super::First;
use crate::common::Common;
use crate::kept::Kept;
use crate::pane::Left;
use crate::pictured::Pictured;
use crate::scratch::Scratch;
use crate::window::Atlas;
use file_work::testing::{PATIENCE, Played, done};

/// A home with a text and a script in its documents.
fn home() -> Scratch {
    let home = Scratch::new();
    home.write("documents/plan.txt", "First");
    home.write("documents/setup.sh", "#!/bin/sh\necho set up\n");
    let runs = Permissions::from_mode(0o755);
    std::fs::set_permissions(home.path("documents/setup.sh"), runs).unwrap();
    home
}

fn opener(launcher: &str, name: &str, step: Option<Step>) -> Opener {
    Opener {
        launcher: launcher.into(),
        key: None,
        name: name.into(),
        change: true,
        terminal: false,
        step,
        related: Vec::new(),
    }
}

/// Pages opens texts, nano can, as can Notes in the making, and Paint is
/// there for pictures.
fn table() -> Table {
    let pages = opener("org.example.pages/pages", "Pages", Some(Step::Person));
    let kind = |kind: &str, apps: Vec<Opener>| {
        let apps = apps.into();
        Openers { kind: kind.into(), words: String::new(), apps }
    };
    let notes = opener("org.example.notes.dev/notes", "Notes (developing)", None);
    let texts = kind("text/plain", vec![pages, opener("nano", "Text editor", None), notes]);
    let paint = opener("org.example.paint/paint", "Paint", None);
    let nano = Launcher { id: "nano".into(), ..Launcher::default() };
    Table::of(vec![texts, kind("image/png", vec![paint])], [nano])
}

/// A window at the documents of `home`, for the person whom `common` is of.
fn atlas(home: &Scratch, common: Common) -> TestApp {
    let at = Where::Folder(home.path("documents"));
    let app = App::new("org.dukovo.atlas.test")
        .model_with(move || common)
        .model_with(|| Pictured::new(Shared::of_app()))
        .model_with(Kept::default)
        .window(move || Atlas::at(at.clone(), Left::default()).window());
    let mut app = TestApp::new(app);
    app.resize(1280, 760);
    app.settle();
    app
}

/// A docd that opens nothing by itself, for the reason that `why` gives for
/// a file.
fn opens_nothing(home: &Scratch, why: impl Fn(&str) -> NotOpenedWhy + Send + 'static) -> Played {
    Played::new(home, move |ask| match ask {
        Ask::Manage(Manage::Open(open)) => {
            let left =
                open.files.iter().map(|file| NotOpened { file: file.clone(), why: why(file) });
            let opens = Opens { starts: Vec::new(), left: left.collect() };
            vec![ask::Answer::App(Answer::Opens(opens))]
        }
        Ask::Do(_) => vec![done(None, Vec::new())],
        _ => Vec::new(),
    })
}

/// The next files that docd is to open, and with which app.
fn asked_to_open(docd: &Played) -> (Vec<String>, Option<With>, bool) {
    loop {
        if let Ask::Manage(Manage::Open(open)) = docd.asked() {
            return (open.files, open.with, open.read_only);
        }
    }
}

fn on(home: &Scratch, docd: &Played) -> TestApp {
    atlas(home, home.common().served_by(Docd::new(&docd.socket)).with_openers(table()))
}

fn acts(_: &str) -> NotOpenedWhy {
    NotOpenedWhy::Acts("text/x-shellscript".into())
}

#[test]
fn files_go_to_docd_together_and_open_with_the_app_that_is_chosen() {
    let home = home();
    home.write("documents/list.txt", "Milk");
    let docd = opens_nothing(&home, |_| NotOpenedWhy::NoApp("text/plain".into()));
    let mut app = on(&home, &docd);
    app.click(Role::Row, "list.txt");
    app.press("shift+down");
    app.press("enter");
    app.settle();
    let both = ["documents/list.txt", "documents/plan.txt"].map(|name| home.path(name));
    assert_eq!(asked_to_open(&docd), (both.to_vec(), None, false));
    // Several that were not opened are counted.
    app.find_containing(Role::Alert, "2 files were not opened");

    app.click(Role::Row, "plan.txt");
    app.press("enter");
    app.settle();
    asked_to_open(&docd);
    app.expect(Role::Heading, "Nothing here opens “plan.txt”");
    app.click(Role::Button, "Open in Pages");
    app.settle();
    let pages = With::of("org.example.pages/pages");
    assert_eq!(asked_to_open(&docd), (vec![home.path("documents/plan.txt")], Some(pages), false));
}

#[test]
fn a_program_says_what_it_is_and_enter_runs_nothing() {
    let home = home();
    let docd = opens_nothing(&home, acts);
    let mut app = on(&home, &docd);
    app.click(Role::Row, "setup.sh");
    app.press("enter");
    app.settle();
    asked_to_open(&docd);
    app.expect(Role::Heading, "“setup.sh” is a program");
    app.find_containing(Role::Label, "Shell script, 1 KB. A program can do everything you can do.");
    app.check_accessibility();
    app.press("enter");
    app.expect_none(Role::Heading, "“setup.sh” is a program");

    app.press("enter");
    app.settle();
    asked_to_open(&docd);
    app.click(Role::Button, "Look at it");
    app.settle();
    let (files, with, read_only) = asked_to_open(&docd);
    assert_eq!(files, [home.path("documents/setup.sh")]);
    assert_eq!((with, read_only), (Some(With::of("org.example.pages/pages")), true));
}

#[test]
fn a_program_from_elsewhere_is_asked_about_twice() {
    let home = home();
    let file = File::open(home.path("documents/setup.sh")).unwrap();
    // The filesystem of the temporary files may keep no such mark.
    if sysapi::fs::set_xattr_of(&file, marks::URL, Some(b"https://example.org/setup.sh")).is_err() {
        return;
    }
    let docd = opens_nothing(&home, acts);
    let mut app = on(&home, &docd);
    app.click(Role::Row, "setup.sh");
    app.press("enter");
    app.settle();
    app.find_containing(Role::Label, "It came from example.org on");
    app.click(Role::Button, "Run in Terminal…");
    app.expect(Role::Heading, "Run “setup.sh”?");
    app.press("enter");
    app.expect_none(Role::Heading, "Run “setup.sh”?");
}

#[test]
fn an_app_in_the_making_opens_a_file_and_is_never_the_one_for_the_kind() {
    let home = home();
    let docd = opens_nothing(&home, acts);
    let mut app = on(&home, &docd);
    app.click(Role::Row, "plan.txt");
    app.run(crate::commands::AtlasCommand::Key(file_kit::menus::Does::OpenWithOther));
    app.settle();
    // What was ticked for another app does not go along to this one.
    let always = "Always open .txt files with it";
    app.click(Role::CheckBox, always);
    app.click(Role::ListItem, "Notes (developing)");
    app.settle();
    assert!(!app.find(Role::CheckBox, always).is_enabled());
    assert!(!app.find(Role::CheckBox, always).is_checked());
    app.press("enter");
    app.settle();
    let notes = With::of("org.example.notes.dev/notes");
    assert_eq!(asked_to_open(&docd), (vec![home.path("documents/plan.txt")], Some(notes), false));
}

/// These are the keys that the boot test atlas-apps presses.
#[test]
fn keys_alone_run_a_program_from_elsewhere_and_enter_alone_does_not() {
    let home = home();
    let file = File::open(home.path("documents/setup.sh")).unwrap();
    if marks::mark_saved(&file, "org.example.slips").is_err() {
        return;
    }
    let docd = opens_nothing(&home, acts);
    let mut app = on(&home, &docd);
    app.type_text("setup");
    for key in ["enter", "shift+tab", "enter"] {
        app.press(key);
        app.settle();
    }
    app.expect(Role::Heading, "Run “setup.sh”?");
    assert_eq!(app.focused().unwrap().text(), "Cancel");
    app.press("shift+tab");
    assert_eq!(app.focused().unwrap().text(), "Run it");
}

#[test]
fn every_app_is_in_open_with_and_one_not_made_for_the_kind_never_opens_it_always() {
    let home = home();
    let docd = opens_nothing(&home, acts);
    let mut app = on(&home, &docd);
    app.click(Role::Row, "plan.txt");
    app.run(crate::commands::AtlasCommand::Key(file_kit::menus::Does::OpenWithOther));
    app.settle();
    app.expect(Role::Heading, "Open “plan.txt” with");
    app.check_accessibility();
    app.expect(Role::ListItem, "Pages");
    let always = "Always open .txt files with it";
    assert!(app.find(Role::CheckBox, always).is_enabled());
    app.type_text("pai");
    app.settle();
    app.expect_none(Role::ListItem, "Pages");
    assert!(!app.find(Role::CheckBox, always).is_enabled());
    app.press("enter");
    app.settle();
    let paint = With::of("org.example.paint/paint");
    assert_eq!(asked_to_open(&docd), (vec![home.path("documents/plan.txt")], Some(paint), false));
    app.expect_none(Role::Heading, "Open “plan.txt” with");
}

/// These are the keys that the boot test atlas-apps presses.
#[test]
fn keys_alone_have_another_app_open_a_kind_from_then_on() {
    let home = home();
    let docd = opens_nothing(&home, acts);
    let (bundled, told) = keeps_what_is_chosen(&home);
    let common = home.common().served_by(Docd::new(&docd.socket)).with_openers(table());
    let mut app = atlas(&home, common.with_bundled(&bundled));
    app.type_text("plan");
    app.press("shift+f10");
    app.type_text("preview");
    app.press("up");
    app.press("right");
    app.type_text("c");
    app.press("enter");
    app.settle();
    app.expect(Role::Heading, "Open “plan.txt” with");
    app.type_text("text");
    app.settle();
    for key in ["tab", "tab", "space"] {
        app.press(key);
    }
    assert!(app.find(Role::CheckBox, "Always open .txt files with it").is_checked());
    app.press("tab");
    app.press("enter");
    app.settle();
    let plan = vec![home.path("documents/plan.txt")];
    assert_eq!(asked_to_open(&docd), (plan, Some(With::of("nano")), false));
    assert_eq!(told.recv_timeout(PATIENCE).unwrap(), "choose\tme\tnano\ttext/plain\n");
}

/// A bundled that keeps each app that is chosen for a kind. It gives what it
/// is asked.
fn keeps_what_is_chosen(home: &Scratch) -> (PathBuf, Receiver<String>) {
    let socket = PathBuf::from(home.path("bundled"));
    let listener = UnixListener::bind(&socket).unwrap();
    let (sender, told) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            (&stream).write_all(b"ok kept\n").unwrap();
            if sender.send(line).is_err() {
                return;
            }
        }
    });
    (socket, told)
}

/// What bundled says of Meander, which `refusal` keeps from being installed.
fn meander(refusal: &str) -> String {
    format!(
        r#"{{"id": "org.example.meander", "name": "Meander", "version": "1.3.0",
        "publisher": "Example", "trust": {{"kind": "bound", "since": "2026-10-09T08:00:00Z"}},
        "bytes": 14000000, "sha256": "5e", "installed": null, "services_need_everyone": false,
        "permissions": [{{"name": "network.local", "lets": "Use the network at home",
            "why": "To look for other players here"}}], "refusal": {refusal}}}"#
    )
}

/// A bundled that offers what `facts` say, or refuses the file if they are
/// an error, and does what it is told. It gives the answer.
fn bundled(home: &Scratch, facts: String) -> (PathBuf, Receiver<String>) {
    let socket = PathBuf::from(home.path("bundled"));
    let listener = UnixListener::bind(&socket).unwrap();
    let (sender, told) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let mut input = BufReader::new(&stream);
            let mut line = String::new();
            input.read_line(&mut line).unwrap();
            if !line.starts_with("install") {
                continue;
            }
            let refuses = facts.starts_with("error ");
            let offer = format!("document {}\n{facts}question\n", facts.len());
            let offer = if refuses { facts.clone() } else { offer };
            (&stream).write_all(offer.as_bytes()).unwrap();
            line.clear();
            input.read_line(&mut line).unwrap();
            let end = if line == "yes\n" { "ok installed\n" } else { "error not installed\n" };
            // Whoever closed the sheet waits no longer.
            let _ = (&stream).write_all(end.as_bytes());
            if sender.send(line).is_err() {
                return;
            }
        }
    });
    (socket, told)
}

/// The sheet for the file of Meander on a window, with a bundled that says
/// `facts` of it and gives what it is told.
fn sheet(home: &Scratch, docd: &Played, facts: String) -> (TestApp, Receiver<String>) {
    home.write("documents/meander.dkv", "an app");
    let (socket, told) = bundled(home, facts);
    let common = home.common().served_by(Docd::new(&docd.socket)).with_bundled(&socket);
    let mut app = atlas(home, common);
    app.click(Role::Row, "meander.dkv");
    app.press("enter");
    app.settle();
    (app, told)
}

fn a_bundle(_: &str) -> NotOpenedWhy {
    NotOpenedWhy::Acts("application/vnd.dukovo.bundle".into())
}

#[test]
fn an_app_s_file_shows_what_it_may_do_and_is_installed_once_the_person_says_so() {
    let home = home();
    let docd = opens_nothing(&home, a_bundle);
    let (mut app, told) = sheet(&home, &docd, meander("null"));
    app.expect(Role::Heading, "Meander 1.3.0");
    app.find_containing(Role::Label, "From Example, whose key you know since October 9");
    app.expect(Role::Label, "Not see your files, unless you hand it one");
    app.check_accessibility();
    app.click(Role::Button, "Install");
    app.settle();
    assert_eq!(told.recv_timeout(PATIENCE).unwrap(), "yes\n");
    app.settle();
    app.expect_none(Role::Heading, "Meander 1.3.0");
    // Its file has done what it was there for.
    loop {
        if let Ask::Do(work) = docd.asked() {
            assert_eq!(work.act, Act::Trash);
            assert_eq!(work.items.items[0].path, home.path("documents/meander.dkv"));
            break;
        }
    }
    let begun = Instant::now();
    loop {
        app.settle();
        let said = app.note().expect("a note says that it was installed").text;
        if said == "Meander was installed. meander.dkv moved to the Trash" {
            break;
        }
        assert_eq!(said, "Meander was installed");
        assert!(begun.elapsed() < PATIENCE, "nothing says that the file went");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_sheet_says_that_an_app_sees_no_files_only_of_one_that_cannot_reach_them() {
    let blind = "Not see your files, unless you hand it one";
    // What debugs the person's other programs reads what those read, and what
    // administers disks or services reads the disks, or starts what reads them.
    for (may, is_blind) in [
        ("network.local", true),
        ("processes.debug", false),
        ("admin.storage", false),
        ("admin.services", false),
        ("admin.users-files", false),
        ("runs-with-your-access", false),
        ("files.documents", false),
    ] {
        let home = home();
        let docd = opens_nothing(&home, a_bundle);
        let facts = meander("null").replace("network.local", may);
        let (mut app, _told) = sheet(&home, &docd, facts);
        app.expect(Role::Heading, "Meander 1.3.0");
        if is_blind {
            app.expect(Role::Label, blind);
        } else {
            app.expect_none(Role::Label, blind);
        }
    }
}

#[test]
fn the_sheet_says_all_that_an_app_adds_and_what_waits_for_the_person_s_word() {
    let home = home();
    let docd = opens_nothing(&home, a_bundle);
    let adds = r#""adds": {"settings": ["General", "Boats"], "file_actions": [{"name":
        "Play this map", "types": ["text/*"]}], "links": ["meander"], "start": true,
        "search": "boat", "notices": ["Your turn"],
        "shortcuts": [{"name": "Pause", "keys": "Ctrl+Alt+P"}]}, "refusal""#;
    let facts = meander("null").replace(r#""refusal""#, adds);
    let (mut app, _told) = sheet(&home, &docd, facts);
    let lines = [
        "Put “Play this map” in the menu of files",
        "Open links of these kinds",
        "meander",
        "Start when you sign in, once you allow it",
        "Answer in the search after the word “boat”",
        "Have Ctrl+Alt+P work everywhere, once you allow it",
        "Pause",
        "Send notifications of kinds that you can turn off",
        "Your turn",
        "Have pages in Settings",
        "General, Boats",
    ];
    for line in lines {
        app.expect(Role::Label, line);
    }
    app.check_accessibility();
    app.find(Role::Dialog, "Meander 1.3.0").snapshot("install-adds");
}

#[test]
fn a_sheet_that_is_left_installs_nothing() {
    let home = home();
    let docd = opens_nothing(&home, a_bundle);
    let (mut app, told) = sheet(&home, &docd, meander("null"));
    app.press("escape");
    app.settle();
    assert_eq!(told.recv_timeout(PATIENCE).unwrap(), "", "it hears no yes");
    app.expect_none(Role::Heading, "Meander 1.3.0");
    app.expect_none(Role::Heading, "This app cannot be installed");
}

#[test]
fn an_app_that_cannot_be_installed_says_why() {
    let home = home();
    let docd = opens_nothing(&home, a_bundle);
    let why = r#""Its signature does not match what is inside.""#;
    let (mut app, _told) = sheet(&home, &docd, meander(why));
    app.expect(Role::Heading, "This app cannot be installed");
    app.expect(Role::Label, "Its signature does not match what is inside.");
    app.press("enter");
    app.expect_none(Role::Heading, "This app cannot be installed");
}

#[test]
fn a_damaged_file_says_so_in_plain_words_and_where_for_who_looks_closer() {
    let home = home();
    let docd = opens_nothing(&home, a_bundle);
    let why = "bin/meander: damaged: fewer bytes than it says";
    let (mut app, _told) = sheet(&home, &docd, format!("error {why}\n"));
    app.find_containing(Role::Label, "It was damaged on the way, or changed by someone.");
    assert_eq!(app.find(Role::Button, "Show details").description(), "");
    app.click(Role::Button, "Show details");
    assert_eq!(app.find(Role::Button, "Hide details").description(), why);
    app.click(Role::Button, "Close");
    app.expect_none(Role::Heading, "This app cannot be installed");
}

#[test]
fn an_app_whose_maker_nobody_knows_is_not_installed_by_enter() {
    let home = home();
    let docd = opens_nothing(&home, a_bundle);
    let known = r#"{"kind": "bound", "since": "2026-10-09T08:00:00Z"}"#;
    let facts = meander("null").replace(known, r#"{"kind": "unknown"}"#);
    let facts = facts.replace(r#""Meander""#, r#""Bank\u202emoc""#);
    let (mut app, told) = sheet(&home, &docd, facts);
    app.expect(Role::Heading, "Bank□moc 1.3.0");
    app.press("enter");
    app.settle();
    assert_eq!(told.recv_timeout(PATIENCE).unwrap(), "", "it hears no yes");

    // The keys that the boot test atlas-apps presses to install one.
    app.press("enter");
    app.settle();
    app.press("shift+tab");
    app.press("enter");
    app.settle();
    assert_eq!(told.recv_timeout(PATIENCE).unwrap(), "yes\n");
}

#[test]
fn a_pipe_in_the_place_of_a_file_keeps_nobody_waiting() {
    let home = home();
    let pipe = home.path("documents/pipe");
    sysapi::fs::make_fifo(Path::new(&pipe), 0o600).unwrap();
    assert_eq!(First::read(pipe).unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
}
