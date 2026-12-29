// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window, driven without a window server over files in a folder of its
//! own, with a docd that the test plays on a thread.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use dukui::access::Role;
use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::testing::TestApp;
use file_kit::drives::{Drives, Source};
use file_kit::work::Docd;
use file_versions::Snapshot;
use file_versions::testing::add_place;
use file_work::ask::{Answer, Ask, End, Say, Saying, Work};
use file_work::plan::{Act, May, Rights, Whom};
use file_work::said::{Checked, Ended, How, Left, Why};

use super::rights::PropertiesLevel;
use super::{Accounts, Of, Properties, PropertiesCommand, PropertiesPage};
use crate::common::Common;
use crate::insides::{Insides, shows};
use crate::pictured::Pictured;
use crate::scratch::Scratch;
use file_work::testing::Played;

/// The person who looks, in the files of the accounts.
const ME: u32 = 1000;

fn ended(left: Vec<Left>) -> Answer {
    let ended = Ended {
        how: How::Done,
        done: 1,
        of: 1,
        bytes: 0,
        stayed: 0,
        left: left.len() as u64,
        not_kept: Vec::new(),
        checked: Checked::No,
    };
    Answer::Ended(Box::new(End { act: Some(1), ended, left, made: Vec::new(), went: Vec::new() }))
}

/// A household of alex, who looks, and Dana.
fn accounts(scratch: &Scratch) -> Accounts {
    scratch.write(
        "passwd",
        "alex:x:1000:1000::/users/alex:/s\ndana:x:1001:1001:Dana:/users/dana:/s\n",
    );
    scratch.write("group", "alex:x:1000:\ndana:x:1001:\n");
    Accounts { passwd: scratch.path("passwd").into(), group: scratch.path("group").into() }
}

/// The window about `of` over the files of `scratch`, asking docd at
/// `socket`.
fn window(scratch: &Scratch, of: Of, socket: &str) -> TestApp {
    window_at(PropertiesPage::General, scratch, of, socket)
}

fn window_at(page: PropertiesPage, scratch: &Scratch, of: Of, socket: &str) -> TestApp {
    window_with(scratch.common(), page, scratch, of, socket)
}

fn window_with(
    common: Common,
    page: PropertiesPage,
    scratch: &Scratch,
    of: Of,
    socket: &str,
) -> TestApp {
    let (accounts, socket) = (accounts(scratch), socket.to_owned());
    let app = App::new("org.dukovo.atlas.test")
        .model_with(move || common)
        .model_with(|| Pictured::new(Shared::of_app()))
        .window(move || {
            let common = Shared::<Common>::of_app();
            let now = Date::new(2026, 12, 23).unwrap().at(Time::new(21, 0));
            let docd = Docd::new(socket.clone());
            let accounts = accounts.clone();
            let window = Properties::new(common, of.clone(), now, docd, ME, accounts);
            Properties { page, ..window }.into_window()
        });
    let mut app = TestApp::new(app);
    app.resize(460, 800);
    app.settle();
    app
}

/// Nobody listens here.
fn no_docd(scratch: &Scratch) -> String {
    scratch.path("nobody")
}

fn title(app: &mut TestApp) -> String {
    app.window(0).title().replace(['\u{2068}', '\u{2069}'], "")
}

fn said_somewhere(app: &mut TestApp, words: &str) {
    app.find_containing(Role::Label, words);
}

#[test]
fn a_file_is_said_with_its_name_its_kind_and_its_size() {
    let scratch = Scratch::new();
    scratch.write("docs/notes.txt", &"a".repeat(48_213));
    let of = Of::Files(vec![scratch.path("docs/notes.txt")]);
    let mut app = window(&scratch, of, &no_docd(&scratch));
    assert_eq!(title(&mut app), "Properties of notes.txt");
    assert_eq!(app.find(Role::TextField, "Name").value(), "notes.txt");
    said_somewhere(&mut app, "Text document");
    said_somewhere(&mut app, "49 KB (48,213 bytes)");
    app.check_accessibility();
}

#[test]
fn a_name_that_cannot_be_is_said_and_nothing_is_asked() {
    let scratch = Scratch::new();
    scratch.write("docs/a.txt", "a");
    scratch.write("docs/b.txt", "b");
    let docd = Played::new(&scratch, |_| vec![ended(Vec::new())]);
    let of = Of::Files(vec![scratch.path("docs/a.txt")]);
    let mut app = window(&scratch, of, &docd.socket);
    app.find(Role::TextField, "Name").perform(dukui::access::Action::Focus);
    app.press("ctrl+a");
    app.type_text("b.txt");
    app.press("enter");
    app.settle();
    let said = app.find(Role::TextField, "Name").description();
    assert!(said.contains("There is already a file with that name"), "{said}");
    assert!(docd.was_left_alone());
}

#[test]
fn a_new_name_goes_to_docd() {
    let scratch = Scratch::new();
    scratch.write("docs/a.txt", "a");
    let (from, to) = (scratch.path("docs/a.txt"), scratch.path("docs/new.txt"));
    let moved = (from.clone(), to.clone());
    let docd = Played::new(&scratch, move |_| {
        fs::rename(&moved.0, &moved.1).unwrap();
        vec![ended(Vec::new())]
    });
    let mut app = window(&scratch, Of::Files(vec![from.clone()]), &docd.socket);
    app.find(Role::TextField, "Name").perform(dukui::access::Action::Focus);
    app.press("ctrl+a");
    app.type_text("new.txt");
    app.press("enter");
    app.settle();
    let Ask::Do(Work { act, items, .. }) = docd.asked() else { panic!("no work was asked") };
    assert_eq!(act, Act::Rename);
    assert_eq!(items.items[0].path, from);
    assert_eq!(items.items[0].to.as_deref(), Some(to.as_str()));
    assert!(items.items[0].seen.is_some(), "docd is told which file was meant");
    assert_eq!(title(&mut app), "Properties of new.txt");
}

#[test]
fn a_folder_that_programs_look_for_is_asked_about_before_its_name_changes() {
    let scratch = Scratch::new();
    scratch.folder("documents");
    let (from, to) = (scratch.path("documents"), scratch.path("papers"));
    let moved = (from.clone(), to.clone());
    let docd = Played::new(&scratch, move |_| {
        fs::rename(&moved.0, &moved.1).unwrap();
        vec![ended(Vec::new())]
    });
    let mut app = window(&scratch, Of::Files(vec![from]), &docd.socket);
    for (answer, name) in [("Cancel", "documents"), ("Rename it", "papers")] {
        app.find(Role::TextField, "Name").perform(dukui::access::Action::Focus);
        app.press("ctrl+a");
        app.type_text("papers");
        app.press("enter");
        app.settle();
        app.expect(Role::AlertDialog, "Rename this folder?");
        assert!(docd.was_left_alone(), "it is asked first");
        app.click(Role::Button, answer);
        app.settle();
        assert_eq!(app.find(Role::TextField, "Name").value(), name);
    }
    let Ask::Do(Work { act, items, .. }) = docd.asked() else { panic!("no work was asked") };
    assert_eq!((act, items.items[0].to.clone()), (Act::Rename, Some(to)));
}

#[test]
fn a_shared_folder_is_asked_about_before_its_name_changes() {
    let scratch = Scratch::new();
    scratch.folder("lake");
    let (from, to) = (scratch.path("lake"), scratch.path("sea"));
    let share = format!("[[share]]\nname = \"Lake\"\nfolder = \"{from}\"\n");
    scratch.write(".others/shares.toml", &share);
    let docd = Played::new(&scratch, move |_| vec![ended(Vec::new())]);
    let mut app = window(&scratch, Of::Files(vec![from]), &docd.socket);
    for answer in ["Cancel", "Continue"] {
        app.find(Role::TextField, "Name").perform(dukui::access::Action::Focus);
        app.press("ctrl+a");
        app.type_text("sea");
        app.press("enter");
        app.settle();
        app.expect(Role::AlertDialog, "Stop sharing “Lake” on the network?");
        assert!(docd.was_left_alone(), "it is asked first");
        app.click(Role::Button, answer);
        app.settle();
    }
    let Ask::Do(Work { act, items, .. }) = docd.asked() else { panic!("no work was asked") };
    assert_eq!((act, items.items[0].to.clone()), (Act::Rename, Some(to)));
}

#[test]
fn the_question_about_the_trash_of_a_drive_has_words_on_each_answer() {
    let scratch = Scratch::new();
    let stick = r#"{"drives":[{"name":"SANDISK","device":"sdb1","place":"/volumes/SANDISK",
        "kind":"usb","state":"open","size":32000000000,"whose":"files"}]}"#;
    scratch.write("drives.json", stick);
    let list = scratch.path("drives.json").into();
    let drives = Drives::from_source(Source { list, me: ME, room: |_| None });
    let common = scratch.common().with_drives(drives);
    let of = Of::Drive("sdb1".into());
    let page = PropertiesPage::General;
    let mut app = window_with(common, page, &scratch, of, &no_docd(&scratch));
    app.run(PropertiesCommand::AskEmpty);
    app.settle();
    // What cannot be taken back is never what Enter does.
    assert!(app.find(Role::Button, "Keep them").has_focus());
    app.expect(Role::Button, "Empty the Trash");
}

#[test]
fn who_may_use_it_is_said_and_changed_by_docd() {
    let scratch = Scratch::new();
    scratch.write("docs/a.txt", "a");
    let path = scratch.path("docs/a.txt");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    // The person may not: docd leaves it, and does it as an administrator.
    let docd = Played::new(&scratch, {
        let path = path.clone();
        move |ask| match ask {
            Ask::Say(_) => vec![ended(Vec::new())],
            _ => {
                let left = Left { path: path.clone(), to: None, entry: None, why: Why::Denied };
                vec![Answer::Job(4), ended(vec![left])]
            }
        }
    });
    let mut app = window(&scratch, Of::Files(vec![path.clone()]), &docd.socket);
    app.click(Role::Tab, "Who may use it");
    said_somewhere(&mut app, "can change this file");
    said_somewhere(&mut app, "Others cannot open it.");
    app.check_accessibility();
    app.click(Role::CheckBox, "May be run as a program");
    app.settle();
    let Ask::Do(Work { act, items, .. }) = docd.asked() else { panic!("no work was asked") };
    assert_eq!(act, Act::Rights(Rights { run: Some(true), ..Rights::default() }));
    assert_eq!(items.items[0].path, path);
    let again = Say { job: 4, say: Saying::Again { administrator: true } };
    assert_eq!(docd.asked(), Ask::Say(again));
}

#[test]
fn a_right_goes_to_the_file_under_the_name_that_it_is_being_given() {
    let scratch = Scratch::new();
    scratch.write("docs/a.txt", "a");
    let (old, new) = (scratch.path("docs/a.txt"), scratch.path("docs/b.txt"));
    let moved = (old.clone(), new.clone());
    let (go, gone) = std::sync::mpsc::channel();
    let docd = Played::new(&scratch, move |ask| {
        if matches!(ask, Ask::Do(Work { act: Act::Rename, .. })) {
            gone.recv().unwrap();
            fs::rename(&moved.0, &moved.1).unwrap();
        }
        vec![ended(Vec::new())]
    });
    let mut app = window(&scratch, Of::Files(vec![old.clone()]), &docd.socket);
    app.click(Role::TextField, "Name");
    app.press("Ctrl+A");
    app.type_text("b.txt");
    // The field that is left gives the name, which takes until the next press
    // came.
    app.click(Role::Tab, "Who may use it");
    app.click(Role::CheckBox, "May be run as a program");
    go.send(()).unwrap();
    app.settle();
    let Ask::Do(Work { act, items, .. }) = docd.asked() else { panic!("no work was asked") };
    assert_eq!((act, &items.items[0].path), (Act::Rename, &old));
    let Ask::Do(Work { act, items, .. }) = docd.asked() else { panic!("no work was asked") };
    assert_eq!(act, Act::Rights(Rights { run: Some(true), ..Rights::default() }));
    assert_eq!(items.items[0].path, new);
}

#[test]
fn what_docd_refuses_is_said_and_the_disk_keeps_showing() {
    let scratch = Scratch::new();
    scratch.write("docs/a.txt", "a");
    let path = scratch.path("docs/a.txt");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    let docd = Played::new(&scratch, {
        let path = path.clone();
        move |_| {
            let left = Left { path: path.clone(), to: None, entry: None, why: Why::ReadOnly };
            vec![ended(vec![left])]
        }
    });
    let mut app = window(&scratch, Of::Files(vec![path]), &docd.socket);
    app.click(Role::Tab, "Who may use it");
    app.click(Role::CheckBox, "May be run as a program");
    app.settle();
    app.find_containing(Role::Status, "Not changed:");
    assert!(!app.find(Role::CheckBox, "May be run as a program").is_checked());
}

#[test]
fn a_detailed_right_gives_the_whole_mode() {
    let scratch = Scratch::new();
    scratch.write("docs/a.txt", "a");
    let path = scratch.path("docs/a.txt");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let docd = Played::new(&scratch, |_| vec![ended(Vec::new())]);
    let mut app = window(&scratch, Of::Files(vec![path]), &docd.socket);
    app.click(Role::Tab, "Who may use it");
    app.click(Role::Button, "Detailed rights");
    said_somewhere(&mut app, "rw-r-----");
    app.click(Role::CheckBox, "Others: Read");
    app.settle();
    let Ask::Do(Work { act, .. }) = docd.asked() else { panic!("no work was asked") };
    assert_eq!(act, Act::Rights(Rights { mode: Some(0o644), ..Rights::default() }));
}

#[test]
fn somebody_is_added_to_the_list_and_may_look() {
    let scratch = Scratch::new();
    scratch.write("docs/a.txt", "a");
    let docd = Played::new(&scratch, |_| vec![ended(Vec::new())]);
    let of = Of::Files(vec![scratch.path("docs/a.txt")]);
    let mut app = window(&scratch, of, &docd.socket);
    app.click(Role::Tab, "Who may use it");
    app.click(Role::Button, "Add a person or group…");
    app.click(Role::Button, "Add");
    app.settle();
    let Ask::Do(Work { act, .. }) = docd.asked() else { panic!("no work was asked") };
    // The first person listed who does not own the file, which is the tests'.
    let first = if sysapi::process::uid() == ME { 1001 } else { ME };
    let may = vec![(Whom::Person(first), May::Read)];
    assert_eq!(act, Act::Rights(Rights { may, ..Rights::default() }));
}

#[test]
fn a_choice_for_who_left_the_list_meanwhile_gives_nobody_anything() {
    let scratch = Scratch::new();
    scratch.write("docs/a.txt", "a");
    let docd = Played::new(&scratch, |_| vec![ended(Vec::new())]);
    let of = Of::Files(vec![scratch.path("docs/a.txt")]);
    let mut app = window(&scratch, of, &docd.socket);
    app.click(Role::Tab, "Who may use it");
    let level =
        |whom: Whom| PropertiesCommand::Level { whom: whom.into(), value: PropertiesLevel::Change };
    app.run(level(Whom::Person(1001)));
    // Nor is one added who cannot be, by now.
    app.click(Role::Button, "Add a person or group…");
    app.run(PropertiesCommand::Pick(Whom::Person(sysapi::process::uid()).into()));
    app.click(Role::Button, "Add");
    app.settle();
    assert!(docd.was_left_alone());
    app.run(level(Whom::Others));
    let Ask::Do(Work { act, .. }) = docd.asked() else { panic!("no work was asked") };
    let may = vec![(Whom::Others, May::Change)];
    assert_eq!(act, Act::Rights(Rights { may, ..Rights::default() }));
}

#[test]
fn a_folder_counts_what_it_holds() {
    let scratch = Scratch::new();
    scratch.write("docs/one", "123");
    scratch.write("docs/deep/two", "45");
    let of = Of::Files(vec![scratch.path("docs")]);
    let mut app = window(&scratch, of, &no_docd(&scratch));
    said_somewhere(&mut app, "in 2 files");
}

#[test]
fn several_say_how_many_of_which_sorts_there_are() {
    let scratch = Scratch::new();
    for name in ["docs/a.jpg", "docs/b.jpg", "docs/c.pdf"] {
        scratch.write(name, "x");
    }
    scratch.folder("docs/d");
    let paths = ["a.jpg", "b.jpg", "c.pdf", "d"].map(|name| scratch.path(&format!("docs/{name}")));
    let mut app = window_of_paths(&scratch, &paths);
    assert_eq!(title(&mut app), "Properties of 4 items");
    said_somewhere(&mut app, "2 pictures, 1 document, 1 folder");
    said_somewhere(&mut app, "What you change here goes to all 4.");
    app.check_accessibility();
}

/// The window about several paths of one folder.
fn window_of_paths(scratch: &Scratch, paths: &[String]) -> TestApp {
    let common = scratch.common();
    let (accounts, socket) = (accounts(scratch), no_docd(scratch));
    let paths = paths.to_vec();
    let app = App::new("org.dukovo.atlas.test")
        .model_with(move || common)
        .model_with(|| Pictured::new(Shared::of_app()))
        .window(move || {
            let common = Shared::<Common>::of_app();
            let now = Date::new(2026, 12, 23).unwrap().at(Time::new(21, 0));
            let of = Of::Files(vec![paths[0].clone()]);
            let mut window =
                Properties::new(common, of, now, Docd::new(socket.clone()), ME, accounts.clone());
            window.subject = super::Subject::Files(paths.clone());
            window.into_window()
        });
    let mut app = TestApp::new(app);
    app.resize(400, 700);
    app.settle();
    app
}

#[test]
fn a_link_says_where_it_leads_and_whether_that_is_there() {
    let scratch = Scratch::new();
    scratch.folder("docs/site");
    scratch.write("docs/site/index.html", "x");
    std::os::unix::fs::symlink("site", scratch.path("docs/to site")).unwrap();
    let of = Of::Files(vec![scratch.path("docs/to site")]);
    let mut app = window(&scratch, of, &no_docd(&scratch));
    said_somewhere(&mut app, "Link to a folder");
    said_somewhere(&mut app, "Yes, a folder with 1 item");
    app.expect(Role::Button, "Show what it points to");
    app.expect(Role::Button, "Change…");
    app.check_accessibility();
}

#[test]
fn the_checksum_is_counted_when_asked() {
    let scratch = Scratch::new();
    scratch.write("docs/abc", "abc");
    let of = Of::Files(vec![scratch.path("docs/abc")]);
    let mut app = window(&scratch, of, &no_docd(&scratch));
    app.click(Role::Button, "Count it");
    app.settle();
    said_somewhere(&mut app, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    app.expect(Role::Button, "Copy");
    app.expect_none(Role::Label, "The same as the one you copied");
}

#[test]
fn a_checksum_that_was_copied_before_is_compared() {
    let scratch = Scratch::new();
    scratch.write("docs/abc", "abc");
    let of = Of::Files(vec![scratch.path("docs/abc")]);
    let mut app = window(&scratch, of, &no_docd(&scratch));
    let sum = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD  abc";
    app.set_clipboard(&ClipboardData::text(sum));
    app.click(Role::Button, "Count it");
    app.settle();
    app.expect(Role::Label, "The same as the one you copied");
}

#[test]
fn a_download_says_where_it_came_from_until_that_is_forgotten() {
    let scratch = Scratch::new();
    scratch.write("docs/setup.iso", "x");
    let path = scratch.path("docs/setup.iso");
    let url = b"https://example.org/setup.iso";
    // A temporary folder that keeps no attributes has nothing to show.
    if sysapi::fs::set_xattr(path.as_ref(), file_types::marks::URL, url).is_err() {
        return;
    }
    let mut app = window(&scratch, Of::Files(vec![path]), &no_docd(&scratch));
    said_somewhere(&mut app, "example.org on");
    app.click(Role::Button, "Forget this");
    app.settle();
    app.expect_none(Role::Button, "Forget this");
}

#[test]
fn what_is_gone_is_said_to_be() {
    let scratch = Scratch::new();
    let of = Of::Files(vec![scratch.path("never")]);
    let mut app = window(&scratch, of, &no_docd(&scratch));
    app.expect(Role::Heading, "It is not there any more");
}

/// A letter that was another three times, the last time at 2 PM of the day
/// that the window opens on.
fn letters() -> Scratch {
    let scratch = Scratch::new();
    let moments =
        [(1_796_900_400, "Dear"), (1_797_775_200, "Dear all"), (1_798_034_400, "Dear all,")];
    let snapshots = moments.map(|(made, text)| {
        let was = format!("was-{made}");
        scratch.write(&format!("{was}/letter.odt"), text);
        Snapshot { name: made.to_string(), made, folder: scratch.path(&was).into() }
    });
    scratch.write("now/letter.odt", "Dear all, it is Christmas");
    scratch.long_ago("now/letter.odt");
    add_place(scratch.path("now").into(), snapshots.into());
    scratch
}

/// The window of the letter at its page with the versions.
fn versions(scratch: &Scratch, socket: &str) -> TestApp {
    let mut app = window(scratch, Of::Files(vec![scratch.path("now/letter.odt")]), socket);
    app.click(Role::Tab, "Previous versions");
    app.settle();
    app
}

#[test]
fn a_file_has_its_versions_and_the_latest_is_chosen() {
    let scratch = letters();
    let mut app = versions(&scratch, &no_docd(&scratch));
    app.expect(Role::ListItem, "Now, December 6, 2019");
    app.expect(Role::ListItem, "Today, 14:00");
    assert!(app.find(Role::ListItem, "Today, 14:00").is_selected());
    app.check_accessibility();
    app.resize(460, 560);
    app.settle();
    app.snapshot("versions");
    // Now is no version to be put back.
    app.click(Role::ListItem, "Now, December 6, 2019");
    app.settle();
    assert!(!app.find(Role::Button, "Put this one back").is_enabled());
    assert!(app.find(Role::Button, "Preview").is_enabled());
}

/// These are the keys that the boot test atlas-inside presses.
#[test]
fn keys_alone_put_the_latest_version_back() {
    let scratch = letters();
    let docd = Played::new(&scratch, |ask| match ask {
        Ask::Do(_) => vec![ended(Vec::new())],
        _ => Vec::new(),
    });
    let of = Of::Files(vec![scratch.path("now/letter.odt")]);
    let mut app = window_at(PropertiesPage::Earlier, &scratch, of, &docd.socket);
    for key in ["tab", "tab", "enter"] {
        app.press(key);
    }
    app.settle();
    let work = std::iter::from_fn(|| docd.asked_yet()).find_map(|ask| match ask {
        Ask::Do(work) => Some(work),
        _ => None,
    });
    let item = work.expect("docd was asked").items.items[0].clone();
    assert_eq!(item.path, scratch.path("was-1798034400/letter.odt"));
    assert_eq!(item.to, Some(scratch.path("now/letter.odt")));
}

#[test]
fn a_version_is_looked_at_before_it_is_put_back_and_that_can_be_undone() {
    let scratch = letters();
    let docd = Played::new(&scratch, |ask| match ask {
        Ask::Do(_) | Ask::Undo { .. } => vec![ended(Vec::new())],
        _ => Vec::new(),
    });
    let mut app = versions(&scratch, &docd.socket);
    app.click(Role::Button, "Preview");
    app.settle();
    assert_eq!(app.windows(), 2);
    app.window(0);
    app.click(Role::Button, "Put this one back");
    app.settle();
    let work = std::iter::from_fn(|| docd.asked_yet()).find_map(|ask| match ask {
        Ask::Do(work) => Some(work),
        _ => None,
    });
    let Work { act, items, .. } = work.expect("docd was asked");
    assert_eq!(act, Act::Copy);
    assert_eq!(items.items[0].path, scratch.path("was-1798034400/letter.odt"));
    assert_eq!(items.items[0].to, Some(scratch.path("now/letter.odt")));
    app.click(Role::Button, "Undo");
    app.settle();
    assert!(std::iter::from_fn(|| docd.asked_yet()).any(|ask| matches!(ask, Ask::Undo { .. })));
}

#[test]
fn the_preview_of_a_version_shows_what_was_in_it_and_that_of_now_what_is() {
    let scratch = letters();
    let (insides, docd) = Insides::in_home(&scratch);
    insides.put_text(scratch.path("was-1798034400/letter.odt"), "As it was");
    insides.put_text(scratch.path("now/letter.odt"), "As it is");
    let common = scratch.common().served_by(docd);
    let of = Of::Files(vec![scratch.path("now/letter.odt")]);
    let page = PropertiesPage::Earlier;
    let mut app = window_with(common, page, &scratch, of, &no_docd(&scratch));
    app.click(Role::Button, "Preview");
    shows(&mut app, 1, "letter.odt", "As it was");
    app.window(0);
    app.click(Role::ListItem, "Now, December 6, 2019");
    app.click(Role::Button, "Preview");
    shows(&mut app, 2, "letter.odt", "As it is");
}

#[test]
fn a_file_with_no_past_says_so_and_a_folder_has_no_such_page() {
    let scratch = Scratch::new();
    scratch.write("now/new.txt", "new");
    scratch.folder("now/work");
    add_place(scratch.path("now").into(), Vec::new());
    let of = |name: &str| Of::Files(vec![scratch.path(name)]);
    let mut app = window(&scratch, of("now/new.txt"), &no_docd(&scratch));
    app.click(Role::Tab, "Previous versions");
    app.settle();
    app.expect(Role::Heading, "No earlier versions. No copies are made of what is here.");
    app.expect(Role::Button, "Open the settings");
    drop(app);
    let mut app = window(&scratch, of("now/work"), &no_docd(&scratch));
    app.expect_none(Role::Tab, "Previous versions");
}
