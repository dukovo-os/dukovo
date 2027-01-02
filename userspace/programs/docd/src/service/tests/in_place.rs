// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Folders that an app works in at their own paths (ADR 1471): how one gets
//! from the chooser into its view, and out of its hands.

use std::sync::Arc;

use file_work::apps::{self, Choose, How, Manage, NotInPlace, Refused as Not, Step};

use super::apps::{DESKTOP, DRAW, PLAY, app, home, refused, world};
use super::*;
use crate::hands::Entry;
use crate::tasks::{Came, Task};
use crate::who::App;

/// The connection of an app that may have folders in place.
const CODE: Conn = Conn(14);

fn code() -> Arc<App> {
    Arc::new(App { in_place: true, ..app("org.code", 74) })
}

fn choose(window: &str) -> apps::Ask {
    let how = How::FolderInPlace;
    let window = window.into();
    apps::Ask::Choose(Choose { how, kinds: Vec::new(), title: None, window, folder: None })
}

/// A world where the app waits for a folder from chooser 1, which `ONE`
/// shows.
fn chooses() -> World {
    let mut world = world();
    world.has_desktop();
    world.hears(Heard::Connected { conn: CODE, who: Who::App(code()) });
    world.hears(Heard::Greeted { conn: CODE, hello: Hello { version: VERSION } });
    world.asks_app(CODE, 1, choose("w"));
    world.manages(ONE, 1, Manage::Choosing { chooser: 1 });
    world.answers.clear();
    world.does.clear();
    world
}

fn in_place(step: Step) -> Task {
    Task::InPlace { chooser: 1, app: code(), folder: home("plans"), step }
}

fn came(step: Step, done: Result<(), Not>) -> Came {
    Came::InPlace { chooser: 1, folder: home("plans"), step, done }
}

fn chosen() -> Manage {
    Manage::Chosen { chooser: 1, files: vec![home("plans")], over: None }
}

#[test]
fn an_app_that_may_not_is_asked_for_no_folder_in_place() {
    let mut world = world();
    world.has_desktop();
    world.asks_app(DRAW, 1, choose("w"));
    assert_eq!(world.told_app(DRAW, 1), refused(Not::NotAllowed));
    assert_eq!(world.told_app(DESKTOP, 1), []);
}

#[test]
fn a_folder_is_looked_through_and_attached_before_the_chooser_closes() {
    let mut world = chooses();
    let folder = home("plans");
    world.manages(ONE, 2, Manage::MayChoose { chooser: 1, folder });
    assert_eq!(world.tasks(), [(ONE, 2, in_place(Step::Look))]);
    let keys = Not::InPlace(NotInPlace::Keys);
    world.hears(Heard::Came { conn: ONE, id: 2, came: came(Step::Look, Err(keys.clone())) });
    assert_eq!(world.told_app(ONE, 2), refused(keys.clone()));
    // What is refused later too is told to the person, who chooses again.
    for step in [Step::Search, Step::Attach] {
        world.manages(ONE, 3, chosen());
        assert_eq!(world.tasks(), [(ONE, 3, in_place(Step::Search))]);
        if step == Step::Attach {
            world.hears(Heard::Came { conn: ONE, id: 3, came: came(Step::Search, Ok(())) });
            assert_eq!(world.tasks(), [(ONE, 3, in_place(Step::Attach))]);
        }
        assert!(world.told_app(ONE, 3).is_empty(), "it is looked through");
        world.hears(Heard::Came { conn: ONE, id: 3, came: came(step, Err(keys.clone())) });
        assert_eq!(world.told_app(ONE, 3), refused(keys.clone()));
        assert!(world.told_app(ONE, 1).is_empty() && world.told_app(CODE, 1).is_empty());
    }
    world.manages(ONE, 4, chosen());
    world.hears(Heard::Came { conn: ONE, id: 4, came: came(Step::Search, Ok(())) });
    world.does.clear();
    world.hears(Heard::Came { conn: ONE, id: 4, came: came(Step::Attach, Ok(())) });
    assert_eq!(world.told_app(ONE, 4), [apps::Answer::Ok]);
    assert_eq!(world.told_app(ONE, 1), [apps::Answer::Ok], "the window closes");
    let task = Task::Chosen { how: How::FolderInPlace, files: vec![home("plans")] };
    assert_eq!(world.tasks(), [(CODE, 1, task)]);
}

#[test]
fn a_chooser_that_is_closed_while_the_folder_is_looked_through_gives_nothing() {
    let none = || apps::Answer::Handed(Group { rows: Vec::new(), more: false });
    let mut world = chooses();
    world.manages(ONE, 2, chosen());
    world.does.clear();
    world.hears(Heard::Left { conn: ONE });
    assert_eq!(world.told_app(CODE, 1), [none()]);
    world.hears(Heard::Came { conn: ONE, id: 2, came: came(Step::Search, Ok(())) });
    assert_eq!(world.does, [], "it is not attached");
}

#[test]
fn a_folder_that_is_attached_already_goes_to_the_app_though_the_window_went() {
    let none = || apps::Answer::Handed(Group { rows: Vec::new(), more: false });
    for done in [Ok(()), Err(Not::InPlace(NotInPlace::Moved))] {
        let mut world = chooses();
        world.manages(ONE, 2, chosen());
        world.hears(Heard::Came { conn: ONE, id: 2, came: came(Step::Search, Ok(())) });
        world.hears(Heard::Left { conn: ONE });
        assert!(world.told_app(CODE, 1).is_empty(), "nobody knows yet");
        world.does.clear();
        world.hears(Heard::Came { conn: ONE, id: 2, came: came(Step::Attach, done.clone()) });
        if done.is_ok() {
            let how = How::FolderInPlace;
            let task = Task::Chosen { how, files: vec![home("plans")] };
            assert_eq!(world.tasks(), [(CODE, 1, task)]);
        } else {
            assert_eq!(world.told_app(CODE, 1), [none()]);
        }
        assert!(world.service.apps.choosers.is_empty());
    }
}

/// The path is no key. What an app names is looked up in what it has.
#[test]
fn another_app_has_nothing_by_the_path_of_a_folder_in_place() {
    let mut world = world();
    let hands = world.service.apps.common.hands.clone();
    let place = home("plans");
    let entry =
        Entry { place: place.clone(), in_place: true, ..super::apps::entry(("", true, true)) };
    assert_eq!(hands.hand(&app("org.draw", 71).key, None, vec![entry]), Some(vec![3]));
    for path in [place.clone(), format!("{place}/deep/a.txt")] {
        world.asks_app(PLAY, 1, apps::Ask::Again { files: vec![path.clone()] });
        assert_eq!(world.told_app(PLAY, 1), refused(Not::NotYours), "{path}");
        world.asks_app(PLAY, 2, apps::Ask::LetGo { files: vec![path.clone()] });
        assert_eq!(world.told_app(PLAY, 2), [apps::Answer::Ok]);
    }
    assert_eq!(world.does, []);
    // Nor has the app itself by a path of `/documents`, where its runner would
    // not be asked.
    let name = "/documents/3/plans".to_owned();
    world.asks_app(DRAW, 1, apps::Ask::Again { files: vec![name] });
    assert_eq!(world.told_app(DRAW, 1), refused(Not::NotYours));
    world.asks_app(DRAW, 2, apps::Ask::Again { files: vec![place.clone()] });
    let tasks = world.tasks();
    let [(DRAW, 2, Task::Again(given))] = &tasks[..] else { panic!("{tasks:?}") };
    assert_eq!((given[0].path(), given[0].entry.in_place), (place.clone(), true));
    world.asks_app(DRAW, 3, apps::Ask::LetGo { files: vec![place] });
    assert_eq!(hands.held(|of| of.id == "org.draw").len(), 2, "off the list");
}

/// A world where `org.draw` has `plans` on its list, and the folder's number.
/// With `works`, a run of it has the folder in its view.
fn has_plans(works: bool) -> (World, u64) {
    let world = world();
    let hands = &world.service.apps.common.hands;
    let draw = app("org.draw", 71);
    hands.begins(&draw);
    let entry =
        Entry { place: home("plans"), in_place: true, ..super::apps::entry(("", true, true)) };
    let number = hands.hand(&draw.key, None, vec![entry]).unwrap()[0];
    assert!(!works || hands.works_in(&draw, number));
    (world, number)
}

/// Where the person sees folders that `org.draw` works in.
fn listed(world: &World) -> Vec<String> {
    let held = world.service.apps.common.hands.held(|of| of.id == "org.draw");
    held.into_iter().filter(|held| held.in_place).map(|held| held.place).collect()
}

/// The folder may hold keys by now. Until the runner looked at it, docd does
/// nothing there for the app.
#[test]
fn docd_opens_no_door_to_a_folder_that_the_runner_did_not_put_into_the_view() {
    let file = home("plans/deep/a.txt");
    let asks = || {
        let files = vec![file.clone()];
        let offered = vec![apps::Offered::At(file.clone())];
        [
            apps::Ask::Trash { files: files.clone() },
            apps::Ask::Offer(apps::Offer { files: offered, change: true }),
            apps::Ask::Versions { file: file.clone() },
            apps::Ask::Version { file: file.clone(), id: "1".into() },
            apps::Ask::Move { file: file.clone(), name: Some("b.txt".into()), folder: None },
            apps::Ask::PutBack { file: file.clone() },
            apps::Ask::Watch { file: file.clone() },
            apps::Ask::Write { file: file.clone(), hash: [0; 32] },
        ]
    };
    for ask in asks() {
        let (mut world, _) = has_plans(false);
        world.asks_app(DRAW, 1, ask.clone());
        let left = vec![(file.clone(), Not::NotYours)];
        let told = world.told_app(DRAW, 1);
        assert!(told == refused(Not::NotYours) || told == [apps::Answer::Left(left)], "{ask:?}");
        assert_eq!(world.does, [], "{ask:?}");
        let (mut world, _) = has_plans(true);
        world.asks_app(DRAW, 1, ask.clone());
        assert!(world.told_app(DRAW, 1).is_empty(), "{ask:?}");
        assert!(!world.does.is_empty(), "{ask:?}");
    }
}

/// What an app gives back it has until it has ended, and the person sees that
/// and can take it back.
#[test]
fn a_folder_that_an_app_gives_back_is_on_the_persons_list_until_the_app_has_ended() {
    let (mut world, _) = has_plans(true);
    let hands = world.service.apps.common.hands.clone();
    let files = || vec![home("plans")];
    world.asks_app(DRAW, 1, apps::Ask::LetGo { files: files() });
    assert_eq!(world.told_app(DRAW, 1), [apps::Answer::Ok]);
    assert_eq!(listed(&world), files());
    let its = hands.held_by(&app("org.draw", 71).key);
    assert!(!its.iter().any(|held| held.in_place), "the app is told that it has none");
    world.asks_app(DRAW, 2, apps::Ask::Again { files: files() });
    assert_eq!(world.told_app(DRAW, 2), refused(Not::NotYours), "its token opens nothing");
    world.manages(ONE, 1, Manage::TakeBack { app: "org.draw".into(), files: Vec::new() });
    let task = Task::TakeBack { app: "org.draw".into(), folders: files() };
    assert_eq!(world.tasks(), [(ONE, 1, task)]);
    hands.ended(71);
    assert_eq!(listed(&world), [""; 0]);
}

/// Who takes a folder back is told so once the app has ended, and the list says
/// until then that it has it.
#[test]
fn nobody_is_told_that_a_folder_is_taken_back_before_the_app_ended() {
    for done in [true, false] {
        let (mut world, _) = has_plans(true);
        let folders = vec![home("plans")];
        let back = Manage::TakeBack { app: "org.draw".into(), files: folders.clone() };
        world.manages(ONE, 1, back);
        assert_eq!(listed(&world), folders);
        let task = Task::TakeBack { app: "org.draw".into(), folders: folders.clone() };
        assert_eq!(world.tasks(), [(ONE, 1, task)]);
        let came = Came::OutOfReach { app: "org.draw".into(), folders: folders.clone(), done };
        world.hears(Heard::Came { conn: ONE, id: 1, came });
        if done {
            assert!(world.told_app(ONE, 1).is_empty(), "nor before that is on the disk");
            world.hears(Heard::Came { conn: ONE, id: 1, came: Came::TakenBack(Ok(())) });
            assert_eq!(world.told_app(ONE, 1), [apps::Answer::Ok]);
            assert_eq!(listed(&world), [""; 0]);
        } else {
            assert_eq!(world.told_app(ONE, 1), refused(Not::StillRuns));
            assert_eq!(listed(&world), folders, "it can be tried again");
        }
    }
    let (mut world, _) = has_plans(false);
    world.manages(ONE, 1, Manage::TakeBack { app: "org.draw".into(), files: Vec::new() });
    assert_eq!(listed(&world), [""; 0], "no run has it");
}

/// A docd that is started again knows no more which folders are in the view of
/// an app that runs, or that one was taken back meanwhile.
#[test]
fn a_run_from_before_ends_for_a_folder_that_is_not_on_the_list() {
    let (mut world, _) = has_plans(false);
    let outbox = Arc::new(crate::outbox::Outbox::default());
    world.service.apps.common.runners.begins(&app("org.draw", 71), (TWO, 1), Arc::clone(&outbox));
    world.manages(TWO, 2, Manage::WorksIn { folder: home("plans") });
    world.manages(TWO, 2, Manage::WorksIn { folder: home("old") });
    world.asks_app(DRAW, 1, apps::Ask::Trash { files: vec![home("plans/a.txt")] });
    assert!(world.told_app(DRAW, 1).is_empty(), "the app has the first as before");
    let (to, from) = std::os::unix::net::UnixStream::pair().unwrap();
    outbox.finish();
    outbox.write_to(&to);
    drop(to);
    let said = std::io::read_to_string(&from).unwrap();
    let said: Vec<&str> = said.lines().collect();
    assert_eq!(said.len(), 2, "that docd serves it, and this: {said:?}");
    assert!(said[1].contains("taken-back") && said[1].contains(&home("old")), "{said:?}");
}
