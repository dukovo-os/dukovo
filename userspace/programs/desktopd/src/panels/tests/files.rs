// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of the Desktop folder on the desktop, and Home, the Trash and
//! the drives beside them, with a docd that the test plays.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use dukui::clipboard::{ClipboardData, DataKind};
use dukui::drag::DropOperation;
use dukui::layout::Vector;
use file_kit::menus::Does;
use file_kit::opening::Table;
use file_work::apps::{self, Manage, Opens, Recent};
use file_work::ask::{Answer, Ask, Back, Doing, Refusal, Work};
use file_work::drives::Kind;
use file_work::plan::Act;
use file_work::said::{Left, Why};
use file_work::testing::{PATIENCE, Played, done};

use launchers::openers::{APP, Opener, Openers};
use settings_file::files::PERSONAL;

use super::quick::drives;
use super::*;
use crate::desk::WorkCommand;
use crate::desktop_files::DesktopFilesCommand;

/// Everything is on the desktop, with an app.
const ALL: &str = r#"{"icons": {"items": [{"launcher": "terminal"}],
    "home": true, "computer": true, "trash": true, "drives": true}}"#;

/// Only files are.
const FILES: &str = r#"{"icons": {"items": []}}"#;

/// The desktop's window, after the taskbar's.
const DESKTOP: usize = 1;

/// The desktop of a person with some files, whose docd is played.
struct Files {
    stage: Stage,
    docd: Played,
}

/// A desktop with `settings`, whose docd answers as `script` says.
fn shown(settings: &str, script: impl FnMut(&Ask) -> Vec<Answer> + Send + 'static) -> Files {
    let files = ["old.txt", "Notes.txt", "holiday.jpg"].map(|name| (name, name));
    shown_with(settings, &files, script)
}

/// The same with these files, each a name and what is in it.
fn shown_with(
    settings: &str,
    own: &[(&str, &str)],
    script: impl FnMut(&Ask) -> Vec<Answer> + Send + 'static,
) -> Files {
    let mut docd = None;
    let mut stage = Stage::made(settings, |home| {
        crate::first_time::shown(home).unwrap();
        fs::create_dir_all(home.join("desktop/Letters")).unwrap();
        for (name, text) in own {
            fs::write(home.join("desktop").join(name), text).unwrap();
        }
        let sandisk = drives(&[("SANDISK", Kind::Usb)]);
        fs::write(home.join("drives.json"), sandisk).unwrap();
        docd = Some(Played::new(home, script));
    });
    stage.app.settle();
    stage.app.window(DESKTOP);
    let mut files = Files { stage, docd: docd.unwrap() };
    files.shows(own[own.len() - 1].0);
    files
}

/// A docd that does all that it is asked for.
fn does_it(ask: &Ask) -> Vec<Answer> {
    match ask {
        Ask::Do(_) => vec![done(Some(7), Vec::new())],
        Ask::Manage(Manage::Open(_)) => vec![Answer::App(apps::Answer::Opens(Opens::default()))],
        _ => Vec::new(),
    }
}

impl Files {
    /// Goes on until `is_so`, since what is in a folder is told as it is
    /// read.
    fn until(&mut self, what: &str, mut is_so: impl FnMut(&mut Files) -> bool) {
        let begun = Instant::now();
        while !is_so(self) {
            assert!(begun.elapsed() < PATIENCE, "{what}");
            thread::sleep(Duration::from_millis(10));
            self.stage.app.settle();
        }
    }

    fn is_there(&mut self, name: &str) -> bool {
        self.names().iter().any(|own| own == name)
    }

    /// Waits for the icon with the name `name`.
    fn shows(&mut self, name: &str) {
        self.until(name, |files| files.is_there(name));
    }

    fn path(&self, name: &str) -> String {
        self.stage.home.join(name).into_os_string().into_string().unwrap()
    }

    /// Where the middle of the icon with the name `name` is.
    fn middle(&mut self, name: &str) -> (f64, f64) {
        let [x, y, width, height] = self.stage.app.find(Role::ListItem, name).place().unwrap();
        (f64::from(x) + f64::from(width) / 2.0, f64::from(y) + f64::from(height) / 2.0)
    }

    fn click(&mut self, name: &str) {
        self.stage.app.click(Role::ListItem, name);
    }

    /// The next work that docd is asked for.
    fn work(&mut self) -> Work {
        self.stage.app.settle();
        loop {
            if let Ask::Do(work) = self.docd.asked() {
                return work;
            }
        }
    }

    /// The names of the icons, as the grid has them.
    fn names(&mut self) -> Vec<String> {
        self.stage.app.find(Role::List, "Desktop").items()
    }
}

/// The items of `work`: each path with where it goes.
fn going(work: &Work) -> Vec<(&str, Option<&str>)> {
    work.items.items.iter().map(|item| (item.path.as_str(), item.to.as_deref())).collect()
}

#[test]
fn the_desktop_with_files_is_as_drawn() {
    for look in LOOKS {
        let mut files = shown(ALL, does_it);
        files.stage.look(look);
        files.stage.app.run(DesktopFilesCommand::Trash(true));
        files.click("Notes.txt");
        files.stage.app.settle();
        let (scheme, text_size, direction) = look;
        let variant = Variants::one(scheme, text_size, direction);
        files.stage.app.snapshot_in("desktop-files", variant);
    }
}

#[test]
fn a_photo_on_the_desktop_is_its_own_icon() {
    let photos = [("coast.jpg", "1200 800"), ("tower.jpg", "600 900"), ("broken.jpg", "none")];
    let mut files = shown_with(FILES, &photos, does_it);
    // The folder that is there is asked for too.
    let all = photos.len() + 1;
    files.until("no photo has a picture", |files| files.stage.pictured() == all);
    files.stage.app.snapshot("desktop-photos");
}

#[test]
fn the_places_come_first_then_the_apps_then_folders_and_files_by_name() {
    let mut files = shown(ALL, does_it);
    let names = files.names();
    let as_drawn = [
        "Home",
        "Computer",
        "Trash",
        "SANDISK",
        "Terminal",
        "Letters",
        "holiday.jpg",
        "Notes.txt",
        "old.txt",
    ];
    assert_eq!(names, as_drawn);
}

#[test]
fn a_files_menu_has_its_lines_with_a_row_of_pictures() {
    let mut files = shown(FILES, does_it);
    files.stage.app.right_click(Role::ListItem, "Notes.txt");
    files.stage.app.settle();
    for button in ["Cut", "Copy", "Rename", "Move to the Trash"] {
        files.stage.app.expect(Role::MenuItem, button);
    }
    files.stage.app.expect(Role::MenuItem, "Properties");
    files.stage.app.snapshot("desktop-file-menu");
}

#[test]
fn a_file_opens_through_docd() {
    let mut files = shown(FILES, does_it);
    files.stage.app.double_click(Role::ListItem, "Notes.txt");
    let path = files.path("desktop/Notes.txt");
    files.until("docd is not asked to open it", |files| {
        matches!(files.docd.asked_yet(), Some(Ask::Manage(Manage::Open(open))) if open.files == [path.clone()])
    });
}

#[test]
fn delete_takes_a_file_to_the_trash_and_undo_asks_docd_to_bring_it_back() {
    let mut files = shown(FILES, |ask| match ask {
        Ask::Do(_) => vec![done(Some(7), Vec::new())],
        Ask::Undo { act: 7 } => vec![done(None, Vec::new())],
        _ => Vec::new(),
    });
    files.click("old.txt");
    files.stage.app.press("Delete");
    let work = files.work();
    assert_eq!(
        (work.act.clone(), going(&work)),
        (Act::Trash, vec![(&*files.path("desktop/old.txt"), None)])
    );
    files.stage.app.settle();
    files.stage.app.find_containing(Role::Status, "old.txt");
    files.stage.app.click(Role::Button, "Undo");
    files.stage.app.settle();
    files.until("nothing is undone", |files| {
        matches!(files.docd.asked_yet(), Some(Ask::Undo { act: 7 }))
    });
}

#[test]
fn a_file_goes_and_comes_as_the_folder_says_and_the_others_stay() {
    let mut files = shown(FILES, does_it);
    let notes = files.middle("Notes.txt");
    fs::remove_file(files.path("desktop/holiday.jpg")).unwrap();
    files.until("it is still there", |files| !files.is_there("holiday.jpg"));
    assert_eq!(files.middle("Notes.txt"), notes, "it moved into the place that is free");
    fs::write(files.path("desktop/another.txt"), "").unwrap();
    files.shows("another.txt");
    assert_eq!(files.middle("Notes.txt"), notes);
}

#[test]
fn a_new_name_is_refused_as_it_is_typed_and_a_good_one_is_docds_to_give() {
    let mut files = shown(FILES, does_it);
    files.click("old.txt");
    files.stage.app.press("F2");
    let field = files.stage.app.focused().unwrap();
    assert_eq!(field.value(), "old.txt");
    // The ending stays unless the person goes there.
    files.stage.app.type_text("Notes");
    let wrong = files.stage.app.focused().unwrap().description();
    assert!(wrong.contains("already"), "{wrong}");
    files.stage.app.snapshot("desktop-wrong-name");
    files.stage.app.press("Enter");
    files.stage.app.settle();
    assert_eq!(files.stage.app.focused().unwrap().value(), "Notes.txt", "it waits");
    files.stage.app.press("ctrl+a");
    files.stage.app.type_text("new.txt");
    files.stage.app.press("Enter");
    let work = files.work();
    assert_eq!(work.act, Act::Rename);
    let (from, to) = (files.path("desktop/old.txt"), files.path("desktop/new.txt"));
    assert_eq!(going(&work), [(&*from, Some(&*to))]);
}

#[test]
fn a_file_with_a_new_name_stays_where_it_is_and_chosen() {
    let mut files = shown(FILES, |ask| match ask {
        Ask::Do(work) => {
            let item = &work.items.items[0];
            fs::rename(&item.path, item.to.as_ref().unwrap()).unwrap();
            vec![done(Some(7), vec![item.to.clone().unwrap()])]
        }
        _ => Vec::new(),
    });
    let place = files.middle("Letters");
    files.click("Letters");
    files.stage.app.press("F2");
    files.stage.app.type_text("Zebras");
    files.stage.app.press("Enter");
    files.shows("Zebras");
    files.until("it is not chosen", |files| {
        files.stage.app.find(Role::ListItem, "Zebras").is_selected()
    });
    assert_eq!(files.middle("Zebras"), place);
}

#[test]
fn a_new_folder_gets_its_name_where_it_stands() {
    let mut files = shown(FILES, |ask| match ask {
        Ask::Do(work) if work.act == Act::MakeFolder => {
            let to = work.items.items[0].to.clone().unwrap();
            fs::create_dir(&to).unwrap();
            vec![done(Some(7), vec![to])]
        }
        Ask::Do(_) => vec![done(Some(8), Vec::new())],
        _ => Vec::new(),
    });
    files.stage.app.right_click(Role::List, "Desktop");
    files.stage.app.click(Role::MenuItem, "New");
    files.stage.app.click(Role::MenuItem, "Folder");
    files.until("it is given no name", |files| {
        files.stage.app.focused().is_some_and(|field| field.value() == "New folder")
    });
    files.stage.app.type_text("Plans");
    files.stage.app.press("Enter");
    let made = files.work();
    assert_eq!(made.act, Act::MakeFolder);
    let named = files.work();
    let (from, to) = (files.path("desktop/New folder"), files.path("desktop/Plans"));
    assert_eq!((named.act.clone(), going(&named)), (Act::Rename, vec![(&*from, Some(&*to))]));
}

#[test]
fn a_new_folder_that_is_made_while_a_menu_is_open_is_named_once_the_menu_is_gone() {
    let (answer, answered) = mpsc::channel();
    let mut files = shown(FILES, move |ask| match ask {
        Ask::Do(work) if work.act == Act::MakeFolder => {
            let to = work.items.items[0].to.clone().unwrap();
            fs::create_dir(&to).unwrap();
            answered.recv_timeout(PATIENCE).unwrap();
            vec![done(Some(7), vec![to])]
        }
        _ => Vec::new(),
    });
    files.stage.app.right_click(Role::List, "Desktop");
    files.stage.app.click(Role::MenuItem, "New");
    files.stage.app.click(Role::MenuItem, "Folder");
    files.stage.app.press("shift+F10");
    files.stage.app.find(Role::MenuItem, "New");
    answer.send(()).unwrap();
    files.shows("New folder");
    // The answer comes on a thread of its own.
    for _ in 0..30 {
        thread::sleep(Duration::from_millis(10));
        files.stage.app.settle();
    }
    files.stage.app.press("Escape");
    files.until("it is given no name", |files| {
        files.stage.app.focused().is_some_and(|field| field.value() == "New folder")
    });
}

#[test]
fn a_file_dropped_on_a_folder_or_the_trash_goes_there() {
    let mut files = shown(ALL, does_it);
    files.stage.app.drag((Role::ListItem, "old.txt"), (Role::ListItem, "Letters"));
    let work = files.work();
    let (from, to) = (files.path("desktop/old.txt"), files.path("desktop/Letters/old.txt"));
    assert_eq!((work.act.clone(), going(&work)), (Act::Move, vec![(&*from, Some(&*to))]));
    files.stage.app.drag((Role::ListItem, "Notes.txt"), (Role::ListItem, "Trash"));
    let work = files.work();
    let from = files.path("desktop/Notes.txt");
    assert_eq!((work.act.clone(), going(&work)), (Act::Trash, vec![(&*from, None)]));
}

#[test]
fn a_file_dropped_on_the_trash_is_asked_about_if_the_person_wants_that() {
    let mut files = shown(ALL, does_it);
    let own = PathBuf::from(files.path(PERSONAL));
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::write(own, r#"{"ask_trash": true}"#).unwrap();
    for _ in 0..50 {
        thread::sleep(Duration::from_millis(10));
        files.stage.app.settle();
    }
    files.stage.app.drag((Role::ListItem, "Notes.txt"), (Role::ListItem, "Trash"));
    files.stage.app.settle();
    // Atlas asks, and docd is asked for nothing before that.
    while let Some(ask) = files.docd.asked_yet() {
        assert!(!matches!(ask, Ask::Do(_)), "{ask:?}");
    }
}

#[test]
fn a_file_of_another_window_comes_into_the_folder_and_stands_where_it_was_dropped() {
    let mut files = shown(FILES, |ask| match ask {
        Ask::Do(work) => {
            let to = work.items.items[0].to.clone().unwrap();
            fs::copy(&work.items.items[0].path, &to).unwrap();
            vec![done(Some(7), vec![to])]
        }
        _ => Vec::new(),
    });
    let report = files.path("report.txt");
    fs::write(&report, "").unwrap();
    let drag = ClipboardData::files([FileRef::at(&report)]);
    let to = (Role::List, "Desktop");
    let does = files.stage.app.drag_from_another_app(&drag, to, Modifiers::CTRL);
    assert_eq!(does, Some(DropOperation::Copy));
    let work = files.work();
    let to = files.path("desktop/report.txt");
    assert_eq!((work.act.clone(), going(&work)), (Act::Copy, vec![(&*report, Some(&*to))]));
    files.shows("report.txt");
    let [_, _, width, height] = files.stage.app.find(Role::List, "Desktop").place().unwrap();
    let (x, y) = files.middle("report.txt");
    let off = (x - f64::from(width) / 2.0, y - f64::from(height) / 2.0);
    assert!(off.0.abs() < 90.0 && off.1.abs() < 84.0, "it stands {off:?} from the drop");
}

/// A desktop that a copy of `report.txt` was dropped on, which docd has ended
/// and whose file is yet to show.
fn while_a_copy_comes() -> Files {
    let mut files = shown(FILES, |ask| match ask {
        Ask::Do(work) if work.act == Act::Copy => {
            vec![done(Some(7), vec![work.items.items[0].to.clone().unwrap()])]
        }
        Ask::Do(_) => vec![done(Some(8), Vec::new())],
        _ => Vec::new(),
    });
    let report = files.path("report.txt");
    fs::write(&report, "").unwrap();
    let drag = ClipboardData::files([FileRef::at(&report)]);
    files.stage.app.drag_from_another_app(&drag, (Role::List, "Desktop"), Modifiers::CTRL);
    assert_eq!(files.work().act, Act::Copy);
    files
}

#[test]
fn an_open_menu_is_about_the_icon_it_was_opened_on_whatever_arrives() {
    let mut files = while_a_copy_comes();
    files.stage.app.right_click(Role::ListItem, "old.txt");
    fs::write(files.path("desktop/report.txt"), "").unwrap();
    // The icons cannot be asked for it while the menu is in front of them.
    for _ in 0..50 {
        thread::sleep(Duration::from_millis(10));
        files.stage.app.settle();
    }
    files.stage.app.click(Role::MenuItem, "Move to the Trash");
    let work = files.work();
    let from = files.path("desktop/old.txt");
    assert_eq!((work.act.clone(), going(&work)), (Act::Trash, vec![(&*from, None)]));
}

#[test]
fn what_arrives_on_the_desktop_leaves_a_choice_alone_that_was_made_since() {
    let mut files = while_a_copy_comes();
    files.click("old.txt");
    fs::write(files.path("desktop/report.txt"), "").unwrap();
    files.shows("report.txt");
    files.stage.app.press("Delete");
    let work = files.work();
    let from = files.path("desktop/old.txt");
    assert_eq!((work.act.clone(), going(&work)), (Act::Trash, vec![(&*from, None)]));
}

#[test]
fn an_icon_dropped_on_the_ground_only_stands_elsewhere() {
    let mut files = shown(ALL, does_it);
    let before = files.middle("Notes.txt");
    files.stage.app.drag_by(before, Vector::new(400.0, 100.0));
    files.stage.app.settle();
    let after = files.middle("Notes.txt");
    assert!((after.0 - before.0 - 400.0).abs() < 90.0, "{after:?}");
    while let Some(ask) = files.docd.asked_yet() {
        assert!(!matches!(ask, Ask::Do(_)), "{ask:?}");
    }
    // The place outlives the desktop.
    let kept = files.path(crate::desktop_icons::kept::PERSONAL);
    files.until("the place is not written", |_| {
        fs::read_to_string(&kept).is_ok_and(|text| text.contains("Notes.txt"))
    });
}

#[test]
fn an_order_that_settings_gives_takes_the_places_that_files_were_put_at() {
    let mut files = shown(ALL, does_it);
    let before = files.middle("Notes.txt");
    files.stage.app.drag_by(before, Vector::new(400.0, 100.0));
    files.stage.app.settle();
    let sorted =
        |by: &str| ALL.replacen(r#"{"icons": {"#, &format!(r#"{{"icons": {{"sort": "{by}", "#), 1);
    files.stage.set(&sorted("none"));
    files.stage.app.settle();
    assert!((files.middle("Notes.txt").0 - before.0 - 400.0).abs() < 90.0);
    files.stage.set(&sorted("name"));
    files.stage.app.settle();
    assert_eq!(files.middle("Notes.txt"), before);
}

#[test]
fn ctrl_z_undoes_what_was_done_last_in_any_window() {
    let mut files = shown(FILES, |ask| match ask {
        Ask::Undo { .. } => vec![done(None, Vec::new())],
        _ => Vec::new(),
    });
    let last = Doing {
        id: 3,
        act: Act::Move,
        count: 1,
        first: "a.txt".into(),
        from: None,
        to: None,
        client: None,
    };
    let back = Back { undo: Some(last), redo: None };
    files.stage.app.run(DesktopFilesCommand::Back(Box::new(back)));
    files.click("old.txt");
    files.stage.app.press("ctrl+z");
    files.until("nothing is undone", |files| {
        matches!(files.docd.asked_yet(), Some(Ask::Undo { act: 3 }))
    });
}

#[test]
fn the_switches_take_the_files_and_the_places_off() {
    let mut files = shown(ALL, does_it);
    files.stage.set(r#"{"icons": {"items": [{"launcher": "terminal"}], "files": false}}"#);
    assert_eq!(files.names(), ["Terminal"]);
    files.stage.app.right_click(Role::List, "Desktop");
    files.stage.app.expect_none(Role::MenuItem, "Paste");
    files.stage.app.press("Escape");
    files.stage.set(FILES);
    files.shows("Notes.txt");
}

#[test]
fn home_leaves_the_desktop_by_its_menu_and_undo_brings_it_back() {
    let mut files = shown(ALL, does_it);
    files.stage.app.right_click(Role::ListItem, "Home");
    files.stage.app.click(Role::MenuItem, "Remove from the desktop");
    files.stage.app.settle();
    assert!(!files.is_there("Home"));
    assert_eq!(files.stage.settings()["icons"]["home"], false);
    files.stage.app.click(Role::Button, "Undo");
    files.stage.app.settle();
    assert!(files.is_there("Home"));
}

#[test]
fn what_does_not_fit_is_behind_one_icon_that_says_how_many() {
    let mut files = shown(FILES, does_it);
    for number in 0..200 {
        fs::write(files.path(&format!("desktop/many-{number:03}.txt")), "").unwrap();
    }
    files.until("nothing says how many more there are", |files| {
        files.names().last().is_some_and(|last| last.starts_with("and ") && last.ends_with(" more"))
    });
    let names = files.names();
    let last: usize = names.last().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    files.until("the files are not all counted", |files| {
        let names = files.names();
        let more = names.last().unwrap().split(' ').nth(1).map(str::parse::<usize>);
        more == Some(Ok(204 - (names.len() - 1)))
    });
    assert!(last > 0);
}

#[test]
fn many_folders_wait_for_atlas_s_question_and_none_is_left_out() {
    let mut files = shown(FILES, does_it);
    for number in 0..20 {
        fs::create_dir(files.path(&format!("desktop/folder-{number:02}"))).unwrap();
    }
    files.shows("folder-19");
    files.stage.asked();
    files.click("Letters");
    files.stage.app.press("Ctrl+A");
    files.stage.app.press("Enter");
    files.stage.app.settle();
    let asked = files.stage.asked();
    let opens = |asked: &ShellRequest| match asked {
        ShellRequest::Launch { launcher, task, .. } => Some((launcher.clone(), task.clone())),
        _ => None,
    };
    let asked: Vec<_> = asked.iter().filter_map(opens).collect();
    let [(app, Some(page))] = &asked[..] else { panic!("{asked:?}") };
    assert_eq!(app, "atlas");
    let link = page.replace("asked", ".run/atlas-asked");
    let link = fs::read_to_string(files.stage.home.join(link)).unwrap();
    let (does, paths) = file_kit::asked::of_link(&link).unwrap();
    // The new ones, the one that was there, and the three files.
    assert_eq!((does, paths.len()), (Does::Open, 20 + 1 + 3));
}

/// The desktop's files, where "Notes" and the terminal open text.
fn with_openers() -> Files {
    let mut files = shown(
        r#"{"icons": {"items": [{"launcher": "notes"}, {"launcher": "mail"}]},
            "taskbar": {"pinned": ["atlas", "notes", "mail"]}}"#,
        does_it,
    );
    let notes = Opener {
        launcher: "notes".into(),
        key: None,
        name: "Notes".into(),
        change: true,
        terminal: false,
        step: None,
        related: Vec::new(),
    };
    let text = Openers { kind: "text/plain".into(), words: String::new(), apps: [notes].into() };
    let table = Table::of(vec![text], []);
    files.stage.app.run(DesktopFilesCommand::Openers(Some(table)));
    files.stage.app.settle();
    files
}

#[test]
fn a_line_that_an_app_added_has_the_app_beside_it() {
    let mut files = with_openers();
    let line = Opener {
        launcher: "org.example.count/main@file-count".into(),
        key: None,
        name: "Count words".into(),
        change: false,
        terminal: false,
        step: None,
        related: vec![format!("{APP}Count")],
    };
    let text = Openers { kind: "text/plain".into(), words: String::new(), apps: [line].into() };
    let table = Table::of(Vec::new(), []).with_lines(vec![text]);
    files.stage.app.run(DesktopFilesCommand::Openers(Some(table)));
    files.stage.app.right_click(Role::ListItem, "old.txt");
    let line = files.stage.app.find(Role::MenuItem, "Count words").description();
    assert_eq!(line, "Count");
}

/// The files that docd is asked to open, and the launcher they are opened
/// with.
fn opened(files: &mut Files) -> (Vec<String>, String) {
    files.stage.app.settle();
    loop {
        if let Ask::Manage(Manage::Open(open)) = files.docd.asked() {
            return (open.files, open.with.unwrap().app);
        }
    }
}

#[test]
fn files_dropped_on_an_app_open_with_it_wherever_its_icon_is() {
    let mut files = with_openers();
    let path = files.path("desktop/old.txt");
    files.stage.app.drag((Role::ListItem, "old.txt"), (Role::ListItem, "Notes"));
    assert_eq!(opened(&mut files), (vec![path.clone()], "notes".to_owned()));
    files.stage.app.drag_to_window((Role::ListItem, "old.txt"), 0, (Role::Button, "Notes"));
    assert_eq!(opened(&mut files), (vec![path.clone()], "notes".to_owned()));
    // One that opens no files takes none.
    files.stage.app.window(DESKTOP);
    let before = files.middle("old.txt");
    files.stage.app.drag((Role::ListItem, "old.txt"), (Role::ListItem, "Mail"));
    files.stage.app.settle();
    assert_ne!(files.middle("old.txt"), before, "it stands elsewhere");
    while let Some(ask) = files.docd.asked_yet() {
        assert!(!matches!(ask, Ask::Manage(_) | Ask::Do(_)), "{ask:?}");
    }
}

#[test]
fn a_folder_dropped_on_atlas_is_pinned_there() {
    let mut files = with_openers();
    files.stage.app.drag_to_window((Role::ListItem, "Letters"), 0, (Role::Button, "Atlas"));
    let (folder, kept) = (files.path("desktop/Letters"), files.path(PERSONAL));
    files.until("it is not pinned", |_| {
        fs::read_to_string(&kept).is_ok_and(|text| text.contains(&folder))
    });
}

/// The windows that came to the front since this was last asked.
fn fronted(files: &mut Files) -> Vec<u64> {
    let fronted = files.stage.asked().into_iter().filter_map(|request| match request {
        ShellRequest::Activate(window) => Some(window),
        _ => None,
    });
    fronted.collect()
}

#[test]
fn files_held_over_an_app_bring_its_window_or_its_previews() {
    let mut files = with_openers();
    let drag = ClipboardData::files([FileRef::at(files.path("desktop/old.txt"))]);
    files.stage.windows(vec![window(1, "mail"), window(2, "notes"), window(3, "notes")]);
    files.stage.app.settle();
    files.stage.app.window(0);
    files.stage.asked();
    files.stage.app.hold_from_another_app(&drag, (Role::Button, "Mail, 1 window"));
    files.stage.app.advance(Duration::from_secs(1));
    assert_eq!(fronted(&mut files), [1]);
    files.stage.app.hold_from_another_app(&drag, (Role::Button, "Notes, 2 windows"));
    files.stage.app.advance(Duration::from_secs(1));
    files.stage.app.settle();
    files.stage.app.window(2);
    files.stage.app.hold_from_another_app(&drag, (Role::ListItem, "notes 2, Notes"));
    files.stage.app.advance(Duration::from_secs(1));
    assert_eq!(fronted(&mut files), [2]);
}

#[test]
fn the_button_of_an_app_has_its_last_files_and_each_can_be_taken_out() {
    let mut files = with_openers();
    let path = files.path("desktop/old.txt");
    let app = Some("notes".to_owned());
    let used = vec![Recent { path: path.clone(), at: <_>::default(), times: 1, app }];
    files.stage.app.run(DeskCommand::Work(WorkCommand::Used(used)));
    files.stage.app.settle();
    files.stage.app.window(0);
    files.stage.app.set_screen(0, 760, 1280, 760);
    files.stage.app.right_click(Role::Button, "Notes");
    files.stage.app.click(Role::MenuItem, "old.txt");
    assert_eq!(opened(&mut files), (vec![path.clone()], "notes".to_owned()));
    files.stage.app.right_click(Role::Button, "Notes");
    files.stage.app.settle();
    files.stage.app.snapshot("menu-recent-files");
    files.stage.app.right_click(Role::MenuItem, "old.txt");
    files.stage.app.click(Role::MenuItem, "Remove from this list");
    let forgot = loop {
        if let Ask::Manage(Manage::Forget { files }) = files.docd.asked() {
            break files;
        }
    };
    assert_eq!(forgot, [path]);
}

#[test]
fn a_drop_with_the_other_button_asks_what_becomes_of_the_files() {
    let mut files = with_openers();
    let path = files.path("desktop/old.txt");
    let onto = (Role::ListItem, "Letters");
    files.stage.app.drag_with_secondary((Role::ListItem, "old.txt"), onto);
    files.stage.app.click(Role::MenuItem, "Copy here");
    let work = files.work();
    assert_eq!((work.act, work.items.items[0].path.as_str()), (Act::Copy, path.as_str()));
    // On the desktop itself "Move here" has the icon stand there.
    files.stage.app.settle();
    let before = files.middle("old.txt");
    files.stage.app.drag_with_secondary((Role::ListItem, "old.txt"), (Role::ListItem, "Mail"));
    files.stage.app.click(Role::MenuItem, "Move here");
    files.stage.app.settle();
    assert_ne!(files.middle("old.txt"), before);
    while let Some(ask) = files.docd.asked_yet() {
        assert!(!matches!(ask, Ask::Do(_)), "{ask:?}");
    }
}

#[test]
fn text_that_is_pasted_makes_a_file_which_waits_for_a_name() {
    let mut files = shown(FILES, |ask| match ask {
        Ask::Do(work) => {
            let item = &work.items.items[0];
            let to = item.to.clone().unwrap();
            fs::copy(&item.path, &to).unwrap();
            vec![done(Some(7), vec![to])]
        }
        _ => Vec::new(),
    });
    files.click("old.txt");
    files.stage.app.set_clipboard(&ClipboardData::text("Buy milk"));
    files.stage.app.press("Ctrl+V");
    let work = files.work();
    let path = files.path("desktop/Pasted text.txt");
    assert_eq!((work.act, work.items.items[0].to.as_ref()), (Act::MakeFile, Some(&path)));
    assert_eq!(fs::read(path).unwrap(), b"Buy milk");
    files.until("its name is not typed", |files| {
        files.stage.app.focused().is_some_and(|field| field.value() == "Pasted text.txt")
    });
}

#[test]
fn files_that_were_cut_stay_on_the_clipboard_until_docd_takes_them() {
    let mut refused = 0;
    let mut files = shown(FILES, move |ask| match ask {
        Ask::Do(_) if refused < 2 => {
            refused += 1;
            vec![Answer::Refused(Refusal::TooMany)]
        }
        Ask::Do(_) => vec![done(Some(7), Vec::new())],
        _ => Vec::new(),
    });
    let song = files.path("song.flac");
    fs::write(&song, "la").unwrap();
    files.click("old.txt");
    files.stage.app.set_clipboard(&ClipboardData::files([FileRef::at(&song)]).cut());
    for _ in 0..3 {
        files.stage.app.press("Ctrl+V");
        assert_eq!(files.work().act, Act::Move);
        files.stage.app.settle();
    }
    files.until("what was moved can be pasted", |files| {
        files.stage.app.clipboard().is_none_or(|held| !held.has(DataKind::Files))
    });
}

#[test]
fn what_cannot_go_to_the_trash_is_left_to_atlas_to_delete_for_good() {
    let mut files = shown(FILES, |ask| match ask {
        Ask::Do(Work { act: Act::Trash, items, .. }) => {
            let Answer::Ended(mut end) = done(None, Vec::new()) else { return Vec::new() };
            (end.ended.done, end.ended.left) = (0, 1);
            let path = items.items[0].path.clone();
            end.left = vec![Left { path, to: None, why: Why::NoTrash, entry: None }];
            vec![Answer::Ended(end)]
        }
        _ => does_it(ask),
    });
    files.click("old.txt");
    files.stage.app.press("Delete");
    assert_eq!(files.work().act, Act::Trash);
    files.stage.app.settle();
    assert_eq!(files.stage.launched(), [("atlas".to_owned(), How::Person)]);
}
