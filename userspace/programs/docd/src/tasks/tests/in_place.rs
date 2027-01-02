// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Folders that an app works in at their own paths, with a runner that is
//! played.

use file_work::apps::{IN_PLACE_MAX, NotInPlace, Step};

use super::*;
use crate::desk::Conn;
use crate::in_place::tests::Played;

const RUNNER: Conn = Conn(3);

/// An app that may work in folders.
fn view() -> Who {
    let view = app("org.view");
    let of = view.app().unwrap();
    Who::App(Arc::new(App { in_place: true, key: of.key.clone(), ..**of }))
}

/// `org.view` with the folder `film`, and the runner of its run 71.
fn plays(name: &str) -> (World, Played) {
    let world = World::new(name);
    world.write("film/a.mp4", "x");
    let Common { hands, runners, .. } = &world.handing.common;
    let view = view();
    hands.begins(view.app().unwrap());
    let runner = Played::of(runners, view.app().unwrap(), RUNNER);
    (world, runner)
}

impl World {
    /// Has the runner do `step` with `film`, which says `said` to it once
    /// `meanwhile` is done.
    fn steps(
        &self,
        runner: &mut Played,
        step: Step,
        said: Result<(), NotInPlace>,
        meanwhile: impl FnOnce(),
    ) -> Result<(), Refused> {
        let view = view();
        let Who::App(view) = &view else { unreachable!() };
        let (app, folder) = (Arc::clone(view), self.path("film"));
        let task = Task::InPlace { chooser: 1, app, folder, step };
        let came = thread::scope(|scope| {
            let does = scope.spawn(|| self.does(&PERSON, task, Vec::new()).0);
            let (number, ..) = runner.is_asked(step);
            meanwhile();
            self.handing.common.runners.said(RUNNER, number, said);
            does.join().unwrap()
        });
        let Some(Came::InPlace { done, .. }) = came else { panic!("{came:?}") };
        done
    }

    /// The folders in place that the person sees.
    fn works_in(&self) -> Vec<String> {
        let held = self.handing.common.hands.held(|_| true).into_iter();
        held.filter(|held| held.in_place).map(|held| held.place).collect()
    }
}

/// A folder in an app's view is on the person's list before the app hears of
/// it, whether or not the chooser still waits.
#[test]
fn a_folder_is_on_the_persons_list_as_soon_as_it_is_in_the_view() {
    let (world, mut runner) = plays("lists");
    for step in [Step::Look, Step::Search] {
        assert_eq!(world.steps(&mut runner, step, Ok(()), || ()), Ok(()));
        assert!(world.works_in().is_empty(), "{step:?}");
    }
    let keys = Err(NotInPlace::Keys);
    let refused = world.steps(&mut runner, Step::Attach, keys, || ());
    assert_eq!(refused, Err(Refused::InPlace(NotInPlace::Keys)));
    assert!(world.works_in().is_empty(), "the view has it not");
    assert_eq!(world.steps(&mut runner, Step::Attach, Ok(()), || ()), Ok(()));
    assert_eq!(world.works_in(), [world.path("film")]);
}

/// What is in the view and cannot be listed would stay there unseen.
#[test]
fn an_app_ends_for_a_folder_in_its_view_that_gets_onto_no_list() {
    let (world, mut runner) = plays("unlisted");
    let gone = || fs::rename(world.path("film"), world.path("elsewhere")).unwrap();
    let done = world.steps(&mut runner, Step::Attach, Ok(()), gone);
    assert_eq!(done, Err(Refused::Failed(Why::Missing)));
    runner.is_taken_back(&world.path("film"));
    assert!(world.works_in().is_empty());
}

#[test]
fn an_app_that_works_in_as_many_folders_as_it_can_have_asks_for_no_more() {
    let (world, mut runner) = plays("many");
    let who = view();
    let entry = world.hand(&who, "film", true);
    let hands = &world.handing.common.hands;
    hands.take_back("org.view", &[]);
    let many = (0..IN_PLACE_MAX).map(|number| {
        let place = world.path(&number.to_string());
        Entry { place, in_place: true, ..entry.clone() }
    });
    let key = &who.app().unwrap().key;
    hands.hand(key, None, many.collect()).unwrap();
    let Who::App(app) = &who else { unreachable!() };
    let (app, folder) = (Arc::clone(app), world.path("film"));
    let task = Task::InPlace { chooser: 1, app, folder, step: Step::Look };
    let Some(Came::InPlace { done, .. }) = world.does(&PERSON, task, Vec::new()).0 else {
        panic!("nothing came")
    };
    assert_eq!(done, Err(Refused::InPlace(NotInPlace::TooMany)));
    hands.take_back("org.view", &[world.path("0")]);
    assert_eq!(world.steps(&mut runner, Step::Look, Ok(()), || ()), Ok(()));
}

/// An app opens its folder again while the person takes it back.
#[test]
fn a_folder_that_was_taken_back_while_it_was_put_into_the_view_ends_the_app() {
    for back in [false, true] {
        let (world, mut runner) = plays(&format!("again-{back}"));
        let view = view();
        let entry = Entry { in_place: true, ..world.hand(&view, "film", true) };
        let hands = &world.handing.common.hands;
        hands.take_back("org.view", &[]);
        let app = view.app().unwrap();
        let number = hands.hand(&app.key, None, vec![entry.clone()]).unwrap()[0];
        // It is there already, and stays on the list until the app has ended.
        assert!(hands.works_in(app, number));
        let given = Given::of(Some(number), entry, String::new(), false);
        let answers = thread::scope(|scope| {
            let does = scope.spawn(|| world.does(&view, Task::Again(vec![given]), Vec::new()).1);
            let (number, ..) = runner.is_asked(Step::Search);
            world.handing.common.runners.said(RUNNER, number, Ok(()));
            let (number, ..) = runner.is_asked(Step::Attach);
            if back {
                assert_eq!(hands.take_back("org.view", &[]), [world.path("film")]);
            }
            world.handing.common.runners.said(RUNNER, number, Ok(()));
            does.join().unwrap()
        });
        if back {
            assert_eq!(answers, [Answer::Refused(Refused::NotYours)]);
            runner.is_taken_back(&world.path("film"));
        } else {
            let [Answer::Handed(group)] = &answers[..] else { panic!("{answers:?}") };
            assert_eq!(group.rows[0].path, world.path("film"), "at its own path");
        }
    }
}

/// An app that brings a ticket of its own, or has itself opened with a file of
/// its own, would else have what is in the folder after it is taken back.
#[test]
fn an_app_makes_no_second_way_into_a_folder_that_it_works_in() {
    let (world, mut runner) = plays("second-way");
    fs::create_dir(world.path("film/cuts")).unwrap();
    assert_eq!(world.steps(&mut runner, Step::Attach, Ok(()), || ()), Ok(()));
    let view = view();
    let names = ["film/cuts", "film/a.mp4", "film"];
    let files = names.map(|name| world.file(name)).to_vec();
    let (rows, _) = world.rows(&view, Task::Give(files));
    for (row, name) in rows.iter().zip(names) {
        assert_eq!((row.path.clone(), row.folder), (world.path(name), name != "film/a.mp4"));
    }
    let opens = world.opens(&view, &["film/a.mp4"], Some("org.view"));
    assert_eq!(opens.starts[0].files, [world.path("film/a.mp4")]);
    let hands = &world.handing.common.hands;
    assert_eq!(hands.held(|_| true).len(), 1, "the folder alone");
    // What is beside it, and what the person chooses in it, is for itself.
    world.write("b.png", "x");
    let files = vec![world.file("b.png"), world.file("film/a.mp4")];
    let (rows, _) = world.rows(&view, Task::Give(files));
    assert_eq!(rows[0].path, "/documents/2/b.png");
    assert_eq!(rows[1].path, world.path("film/a.mp4"));
    let task = Task::Chosen { how: How::One, files: vec![world.path("film/a.mp4")] };
    assert_eq!(world.rows(&view, task).0[0].path, "/documents/3/a.mp4");
    assert_eq!(world.rows(&app("org.cut"), Task::Give(vec![world.file("film/a.mp4")])).0.len(), 1);
    assert_eq!(hands.held(|key| key.id == "org.cut").len(), 1);
}
