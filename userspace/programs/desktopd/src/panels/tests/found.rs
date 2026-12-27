// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of the Super menu: those that a search finds, with a findd that
//! the test plays, and those in "Recent".

use std::fs::File;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use file_work::apps::{self, Manage, Opens, Recent};
use file_work::ask::{Answer, Ask};
use file_work::plan::{Act, Moment};
use file_work::testing::{PATIENCE, Played, done};
use finding::ask::{Answer as Found, Ask as Seek};
use finding::order::Why;
use finding::testing::{findd, row};

use super::*;
use crate::desk::WorkCommand;
use crate::files::recent::RecentFiles;

/// The second that the clock of a test shows.
const NOW: u64 = 1_797_076_800;

/// Pins that leave room for what else shows.
const PINNED: &str = r#"{"super_menu": {"pinned": ["terminal", "web"]}}"#;

/// The menu of a person with some files, whose docd is played.
struct Menu {
    stage: Stage,
    docd: Played,
}

/// Makes the files of `home`, each changed on a day that stays the same.
fn made(home: &Path) {
    crate::first_time::shown(home).unwrap();
    let touch = |name: &str| {
        let changed = SystemTime::UNIX_EPOCH + Duration::from_secs(NOW - 21 * 86_400);
        File::open(home.join(name)).unwrap().set_modified(changed).unwrap();
    };
    let write = |name: &str, what: &str| {
        fs::write(home.join(name), what).unwrap();
        touch(name);
    };
    fs::create_dir_all(home.join("documents/Taxes 2026")).unwrap();
    fs::create_dir_all(home.join("documents/house")).unwrap();
    write("documents/Taxes 2026/one.txt", "12345");
    write("documents/house/property tax.pdf", "%PDF");
    write("documents/notes.txt", "Pay the tax.");
    write("documents/budget.ods", "tax");
    write("documents/house/lake.jpg", "1200 800");
    // The folder was last changed as the file was put in there.
    touch("documents/Taxes 2026");
}

/// The menu, opened, over a findd that finds the photo of [`made`] for "lake"
/// and its other files for whatever else is typed.
fn opened(script: impl FnMut(&Ask) -> Vec<Answer> + Send + 'static) -> Menu {
    let mut docd = None;
    let mut stage = Stage::made(PINNED, |home| {
        made(home);
        docd = Some(Played::new(home, script));
        let top = home.to_str().unwrap().to_owned();
        findd(home.join("findd"), move |ask| {
            let row = |folder: &str, name: &str, why| row(&format!("{top}/{folder}"), name, why);
            if let Seek::Find(find) = ask
                && find.question.to_string() == "lake"
            {
                let lake = row("documents/house", "lake.jpg", Why::Begins);
                return vec![(0, Found::Found(vec![lake])), finding::testing::done(1)];
            }
            let rows = vec![
                row("documents", "Taxes 2026", Why::Begins),
                row("documents/house", "property tax.pdf", Why::Word),
                row("documents", "notes.txt", Why::Inside),
                row("documents", "budget.ods", Why::Inside),
            ];
            vec![(0, Found::Found(rows)), finding::testing::done(4)]
        });
    });
    stage.app.settle();
    stage.menu();
    Menu { stage, docd: docd.unwrap() }
}

/// A docd that does all that it is asked for.
fn does_it(ask: &Ask) -> Vec<Answer> {
    match ask {
        Ask::Do(_) => vec![done(Some(7), Vec::new())],
        Ask::Undo { .. } => vec![done(None, Vec::new())],
        Ask::Manage(Manage::Open(_)) => vec![Answer::App(apps::Answer::Opens(Opens::default()))],
        _ => Vec::new(),
    }
}

impl Menu {
    fn path(&self, name: &str) -> String {
        self.stage.home.join(name).into_os_string().into_string().unwrap()
    }

    /// Types `typed` and has the files come.
    fn types(&mut self, typed: &str) {
        self.stage.app.type_text(typed);
        self.stage.app.settle();
    }

    /// The next thing that docd is asked but for what it tells everybody.
    fn asked(&mut self) -> Ask {
        let begun = Instant::now();
        loop {
            self.stage.app.settle();
            match self.docd.asked_yet() {
                Some(ask @ (Ask::Do(_) | Ask::Undo { .. } | Ask::Manage(Manage::Open(_)))) => {
                    return ask;
                }
                Some(_) => {}
                None => {
                    assert!(begun.elapsed() < PATIENCE, "docd is asked nothing");
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
}

#[test]
fn files_are_among_what_is_found_with_the_first_of_them_large() {
    let mut menu = opened(does_it);
    menu.types("tax");
    menu.stage.app.snapshot("super-menu-files");
}

#[test]
fn a_photo_that_is_found_shows_what_is_in_it() {
    let mut menu = opened(does_it);
    menu.types("lake");
    let begun = Instant::now();
    while menu.stage.pictured() == 0 {
        assert!(begun.elapsed() < PATIENCE, "the photo has no picture");
        thread::sleep(Duration::from_millis(10));
        menu.stage.app.settle();
    }
    menu.stage.app.snapshot("super-menu-photo");
}

#[test]
fn without_an_index_no_letter_has_the_home_looked_through() {
    let asked = Arc::new(AtomicUsize::new(0));
    let mut stage = Stage::made(PINNED, |home| {
        made(home);
        let own = home.join(settings_file::files::PERSONAL);
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(own, r#"{"format": 1, "search": {"files": false}}"#).unwrap();
        let asked = asked.clone();
        findd(home.join("findd"), move |_| {
            asked.fetch_add(1, Ordering::Relaxed);
            vec![finding::testing::done(0)]
        });
    });
    stage.app.settle();
    stage.menu();
    stage.app.type_text("tax");
    stage.app.settle();
    assert_eq!(asked.load(Ordering::Relaxed), 0);
}

#[test]
fn enter_opens_the_file_that_is_chosen_and_the_reader_says_where_it_is() {
    let mut menu = opened(does_it);
    menu.types("tax");
    assert_eq!(menu.stage.said(), "Taxes 2026, Folder in Documents");
    menu.stage.app.press("Down");
    assert_eq!(menu.stage.said(), "property tax.pdf, Documents › house");
    menu.stage.app.press("Down");
    assert_eq!(menu.stage.said(), "notes.txt, has “tax” inside");
    menu.stage.app.press("Enter");
    let Ask::Manage(Manage::Open(open)) = menu.asked() else { panic!("nothing is opened") };
    assert_eq!(open.files, [menu.path("documents/notes.txt")]);
}

#[test]
fn a_file_goes_to_the_trash_from_here_and_comes_back() {
    let mut menu = opened(does_it);
    menu.types("tax");
    menu.stage.app.right_click(Role::ListItem, "notes.txt, has “tax” inside");
    menu.stage.app.click(Role::MenuItem, "Move to the Trash");
    let Ask::Do(work) = menu.asked() else { panic!("nothing is done") };
    assert_eq!(
        (work.act, &*work.items.items[0].path),
        (Act::Trash, &*menu.path("documents/notes.txt"))
    );
    menu.stage.app.settle();
    menu.stage.app.expect_none(Role::ListItem, "notes.txt, has “tax” inside");
    menu.stage.app.click(Role::Button, "Undo");
    assert!(matches!(menu.asked(), Ask::Undo { act: 7 }));
    menu.stage.app.settle();
    menu.stage.app.expect(Role::ListItem, "notes.txt, has “tax” inside");
}

#[test]
fn a_file_that_does_not_go_stays_in_the_list() {
    let mut menu = opened(|ask| match ask {
        Ask::Do(_) => vec![Answer::Refused(file_work::ask::Refusal::TooMany)],
        _ => Vec::new(),
    });
    menu.types("tax");
    menu.stage.app.right_click(Role::ListItem, "notes.txt, has “tax” inside");
    menu.stage.app.click(Role::MenuItem, "Move to the Trash");
    menu.asked();
    menu.stage.app.settle();
    menu.stage.app.expect(Role::ListItem, "notes.txt, has “tax” inside");
}

#[test]
fn recent_has_files_beside_apps() {
    let mut menu = opened(does_it);
    let used = |name: &str, ago: u64| Recent {
        path: menu.path(name),
        at: Moment(i64::try_from(NOW - ago).unwrap(), 0),
        times: 1,
        app: None,
    };
    let used = vec![used("documents/budget.ods", 8 * 60), used("documents/notes.txt", 86_400)];
    let recent = RecentFiles::read(used, &menu.stage.home);
    menu.stage.app.run(DeskCommand::Work(WorkCommand::Recent(recent)));
    menu.stage.app.settle();
    menu.stage.app.window(2);
    menu.stage.app.snapshot("super-menu-recent-files");
    menu.stage.app.click(Role::ListItem, "budget.ods, 8 minutes ago");
    let Ask::Manage(Manage::Open(open)) = menu.asked() else { panic!("nothing is opened") };
    assert_eq!(open.files, [menu.path("documents/budget.ods")]);
}
