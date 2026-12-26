// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Folders as they were: the way there and back, the line of moments, what
//! is gone since, and putting something back.

use dukui::access::Action;
use dukui::testing::Found;
use file_kit::menus::Does;
use file_kit::places::Places;
use file_kit::work::Docd;
use file_versions::Snapshot;
use file_versions::testing::add_place;
use file_work::ask::{Answer, Ask, Doing, Row, Say, Saying, State, Work};
use file_work::plan::{Act, Item, Moment};
use file_work::said::{Choice, Clash, Group, Side};
use file_work::testing::done;

use super::*;
use crate::commands::AtlasCommand;

/// The moments of the snapshots: 2 PM on November 14 and 24 and on December
/// 4, 2019, in seconds since 1970.
const MOMENTS: [i64; 3] = [1_573_740_000, 1_574_604_000, 1_575_468_000];

/// A home in `now`, whose papers were others at each moment.
fn papers() -> Scratch {
    let scratch = Scratch::new();
    scratch.write("now/papers/budget.txt", "it is long by now");
    scratch.folder("now/papers/taxes");
    scratch.folder("now/music");
    let snapshots = MOMENTS.map(|made| {
        let was = format!("was-{made}");
        scratch.write(&format!("{was}/papers/budget.txt"), "short");
        scratch.write(&format!("{was}/papers/old plan.txt"), "gone since");
        scratch.long_ago(&format!("{was}/papers/budget.txt"));
        scratch.long_ago(&format!("{was}/papers/old plan.txt"));
        scratch.folder(&format!("{was}/papers/taxes"));
        Snapshot { name: made.to_string(), made, folder: scratch.path(&was).into() }
    });
    scratch.write(&format!("was-{}/papers/taxes/2018.txt", MOMENTS[2]), "2018");
    add_place(scratch.path("now").into(), snapshots.into());
    scratch
}

fn common(scratch: &Scratch) -> Common {
    Common::new(Places::new(scratch.path("now")), u32::MAX - 1)
}

/// The papers as they were last.
fn at_last_papers(scratch: &Scratch, common: Common) -> TestApp {
    let mut app = atlas_of(common, Where::Folder(scratch.path("now/papers")));
    app.run(AtlasCommand::Key(Does::EarlierVersions));
    wait_for(&mut app, "the papers as they were", |app| title(app).contains("December 4"));
    wait_for(&mut app, "all moments", |app| app.find(Role::Slider, "Moment").value() != "0");
    app
}

fn moment(app: &mut TestApp) -> Found<'_> {
    app.find(Role::Slider, "Moment")
}

#[test]
fn a_folder_shows_as_it_was_and_the_way_leads_back() {
    let scratch = papers();
    let mut app = at_last_papers(&scratch, common(&scratch));
    assert_eq!(title(&mut app), "papers, December 4, 2019");
    app.expect(Role::Row, "old plan.txt");
    app.check_accessibility();
    app.find(Role::Slider, "Moment").snapshot("moments");
    // Down in it, it is the same moment.
    app.double_click(Role::Row, "taxes");
    wait_for(&mut app, "the taxes", |app| title(app) == "taxes, December 4, 2019");
    wait_for(&mut app, "the file", |app| app.has(Role::Row, "2018.txt"));
    app.run(AtlasCommand::Key(Does::Up));
    wait_for(&mut app, "the papers", |app| title(app) == "papers, December 4, 2019");
    app.click(Role::Button, "Back to now");
    wait_for(&mut app, "the papers of now", |app| title(app) == "papers");
    app.expect_none(Role::Slider, "Moment");
    app.expect_none(Role::Row, "old plan.txt");
}

#[test]
fn the_line_goes_from_moment_to_moment_and_is_one_place_in_the_history() {
    let scratch = papers();
    let mut app = at_last_papers(&scratch, common(&scratch));
    moment(&mut app).perform(Action::Focus);
    app.press("left");
    wait_for(&mut app, "one before", |app| title(app) == "papers, November 24, 2019");
    app.press("home");
    wait_for(&mut app, "the first", |app| title(app) == "papers, November 14, 2019");
    moment(&mut app).perform(Action::Increment);
    wait_for(&mut app, "one after", |app| title(app) == "papers, November 24, 2019");
    app.run(AtlasCommand::Key(Does::Back));
    wait_for(&mut app, "where it began", |app| title(app) == "papers");
    app.run(AtlasCommand::Key(Does::Forward));
    wait_for(&mut app, "the same moment", |app| title(app) == "papers, November 24, 2019");
    moment(&mut app).perform(Action::Focus);
    app.press("end");
    wait_for(&mut app, "now", |app| title(app) == "papers");
}

#[test]
fn nothing_is_changed_there_and_a_file_is_only_looked_at() {
    let scratch = papers();
    let mut app = at_last_papers(&scratch, common(&scratch));
    app.click(Role::Row, "old plan.txt");
    app.expect_none(Role::Button, "Rename");
    app.expect_none(Role::Button, "New folder");
    assert!(app.find(Role::Button, "Put this one back").is_enabled());
    app.press("f2");
    app.press("delete");
    app.settle();
    app.expect_none(Role::TextField, "Rename");
    // It is a second click on the row that is chosen, however slow the
    // machine is.
    app.advance(Duration::from_secs(1));
    app.double_click(Role::Row, "old plan.txt");
    app.settle();
    wait_for(&mut app, "the preview", |app| app.windows() == 2);
}

#[test]
fn a_folder_with_no_past_says_so() {
    let scratch = papers();
    let mut app = atlas_of(common(&scratch), Where::Folder(scratch.path("now/music")));
    app.run(AtlasCommand::Key(Does::EarlierVersions));
    let none = "No earlier versions. No copies are made of what is here.";
    wait_for(&mut app, "that there are none", |app| app.has(Role::Heading, none));
    app.expect(Role::Button, "Open the settings");
    app.click(Role::Button, "Close");
    app.settle();
    assert_eq!(title(&mut app), "Music");
}

/// The work that docd is asked for next.
fn work(docd: &Played) -> (Act, Vec<Item>) {
    loop {
        if let Ask::Do(Work { act, items, .. }) = docd.asked() {
            return (act, items.items);
        }
    }
}

#[test]
fn what_is_put_back_is_copied_to_its_place_and_can_be_undone() {
    let scratch = papers();
    let docd = Played::new(&scratch, |ask| match ask {
        Ask::Do(_) => vec![done(Some(8), Vec::new())],
        _ => Vec::new(),
    });
    let served = common(&scratch).served_by(Docd::new(docd.socket.clone()));
    let mut app = at_last_papers(&scratch, served);
    app.click(Role::Row, "old plan.txt");
    app.click(Role::Button, "Put this one back");
    app.settle();
    wait_for(&mut app, "the note", |app| app.has(Role::Button, "Undo"));
    let (act, items) = work(&docd);
    assert_eq!(act, Act::Copy);
    let from = scratch.path(&format!("was-{}/papers/old plan.txt", MOMENTS[2]));
    let to = scratch.path("now/papers/old plan.txt");
    assert_eq!((&items[0].path, items[0].to.as_ref()), (&from, Some(&to)));
    app.find_containing(Role::Status, "put back");
}

#[test]
fn what_is_there_now_makes_room_in_the_trash_with_no_question() {
    let scratch = papers();
    let side = |path: String| Side { path, folder: false, size: 5, modified: Moment(0, 0) };
    let clash = Clash {
        id: 1,
        from: side(scratch.path("was/papers/budget.txt")),
        to: side(scratch.path("now/papers/budget.txt")),
        trash: true,
    };
    let docd = Played::new(&scratch, move |ask| match ask {
        Ask::Jobs => {
            let doing = Doing::of(&Act::Copy, &[]);
            let row = Row {
                doing: Doing { id: 3, ..doing },
                back: false,
                administrator: false,
                check: false,
                began: Moment(0, 0),
                state: State::Clashes(1),
                progress: None,
                left: 0,
            };
            vec![Answer::Jobs(Group { rows: Vec::new(), more: false }), Answer::Row(Box::new(row))]
        }
        Ask::Do(_) => vec![Answer::Job(3), done(None, Vec::new())],
        Ask::Clashes { job: 3 } => {
            vec![Answer::Clashes(Group { rows: vec![clash.clone()], more: false })]
        }
        Ask::Say(_) => vec![Answer::Ok],
        _ => Vec::new(),
    });
    let served = common(&scratch).served_by(Docd::new(docd.socket.clone()));
    let mut app = at_last_papers(&scratch, served);
    app.click(Role::Row, "budget.txt");
    app.click(Role::Button, "Put this one back");
    let mut said = None;
    wait_for(&mut app, "docd's answer", |_| {
        said = iter::from_fn(|| docd.asked_yet()).find_map(|ask| match ask {
            Ask::Say(Say { job: 3, say: Saying::Answer(answer) }) => Some(answer),
            _ => None,
        });
        said.is_some()
    });
    assert_eq!(said.unwrap().others, Choice::Replace);
    app.settle();
    // The window of the work may be there, and none that asks.
    for window in 0..app.windows() {
        app.window(window);
        app.expect_none(Role::Heading, "One file is there already. What should happen to it?");
    }
}

#[test]
fn a_search_that_finds_nothing_leads_to_what_was_there() {
    let scratch = papers();
    let mut app = atlas_of(common(&scratch), Where::Folder(scratch.path("now/papers")));
    app.run(AtlasCommand::Key(Does::Search));
    app.type_text("zebra");
    app.press("enter");
    wait_for(&mut app, "nothing", |app| app.has(Role::Button, "Look in earlier versions"));
    app.click(Role::Button, "Look in earlier versions");
    wait_for(&mut app, "the last moment", |app| title(app) == "papers, December 4, 2019");
}
