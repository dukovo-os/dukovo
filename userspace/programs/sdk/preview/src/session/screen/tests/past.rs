// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app that shows, the program 1, asks for how it was.

use super::*;

/// The app asks for how it was after `step`.
fn asks(rig: &mut Rig, step: u64) {
    rig.says(1, Say::Past { file: "past".into(), step });
}

/// The copy `number` did `kept` steps of 9.
fn played(rig: &mut Rig, number: u64, kept: u64) {
    rig.says(number, Say::Played { kept, steps: 9, stopped: None, differs: None });
}

/// One whose program 2 shows the app as it was after the step 3.
fn past() -> Rig {
    let mut rig = Rig::showing();
    asks(&mut rig, 3);
    rig.paints(2, 5);
    played(&mut rig, 2, 3);
    rig.asked();
    rig
}

fn shows(kept: u64) -> Asked {
    Asked::Told(Tell::PastShows { kept, stopped: None, differs: None })
}

fn failed(why: &str) -> Asked {
    Asked::Told(Tell::PastFailed(why.into()))
}

/// The number of the copy that shows.
fn number(rig: &Rig) -> Option<u64> {
    rig.screen.past().shown().map(|shown| shown.number)
}

#[test]
fn a_step_shows_in_a_copy_beside_the_app_that_begins_with_its_files() {
    let mut rig = Rig::showing();
    asks(&mut rig, 3);
    let plays = Tell::Past { file: "past".into(), step: 3 };
    let start = (2, started("quick", false));
    assert_eq!(rig.asked(), [start, told(2, plays), shown(2), told(2, Tell::Painted)]);
    // It says that it shows before its picture is here.
    played(&mut rig, 2, 3);
    assert_eq!((number(&rig), rig.asked()), (None, vec![]));
    rig.paints(2, 5);
    assert_eq!((number(&rig), rig.asked()), (Some(2), vec![(1, shows(3))]));
    assert_eq!((rig.color(), rig.screen.number()), (7, Some(1)), "the app itself stays");
}

#[test]
fn the_last_step_asked_for_is_next_and_the_one_before_stays_until_it_shows() {
    let mut rig = past();
    for step in [4, 5, 6] {
        asks(&mut rig, step);
    }
    rig.paints(3, 5);
    assert_eq!(number(&rig), Some(2));
    rig.asked();
    played(&mut rig, 3, 4);
    let plays = Tell::Past { file: "past".into(), step: 6 };
    let asked = rig.asked();
    let starts = [(4, started("quick", false)), told(4, plays)];
    assert_eq!(asked[..4], [&[(2, Asked::Dropped), (1, shows(4))], &starts[..]].concat());
    assert_eq!(number(&rig), Some(3));
    // The end of the one before is no news.
    rig.ends(2, true);
    assert!(rig.asked().is_empty());
}

#[test]
fn a_copy_that_does_not_show_ends_the_one_before_and_the_app_hears_why() {
    let foreign =
        Say::Played { kept: 0, steps: 0, stopped: Some("no\nrecording".into()), differs: None };
    let mut rig = past();
    asks(&mut rig, 4);
    rig.asked();
    rig.says(3, foreign);
    let dropped = [(3, Asked::Dropped), (2, Asked::Dropped)];
    assert_eq!(rig.asked(), [&dropped[..], &[(1, failed("no recording"))]].concat());
    assert_eq!(number(&rig), None);

    asks(&mut rig, 4);
    rig.asked();
    rig.ends(4, false);
    assert_eq!(rig.asked(), [(4, Asked::Dropped), (1, failed("exit status: 1"))]);

    rig.screen.starts.broken = true;
    asks(&mut rig, 4);
    assert_eq!(rig.asked(), [(1, failed("there is no such program"))]);
}

#[test]
fn a_copy_that_never_comes_to_the_step_is_ended() {
    let mut rig = Rig::showing();
    asks(&mut rig, 4);
    rig.asked();
    let until = rig.screen.wakes_at().unwrap();
    assert_eq!(until, rig.now + PLAYS_MOST);
    rig.screen.time(until - Duration::from_millis(1));
    assert!(rig.asked().is_empty());
    rig.screen.time(until);
    assert_eq!(rig.asked(), [(2, Asked::Dropped), (1, failed("timed out"))]);
    assert_eq!(rig.screen.wakes_at(), None);
}

#[test]
fn a_copy_that_the_person_closes_is_told_unless_another_comes() {
    let mut rig = past();
    rig.ends(2, true);
    assert_eq!(rig.asked(), [(2, Asked::Dropped), (1, Asked::Told(Tell::PastClosed))]);

    let mut rig = past();
    asks(&mut rig, 4);
    rig.asked();
    rig.ends(2, true);
    assert_eq!((number(&rig), rig.asked()), (None, vec![(2, Asked::Dropped)]));
    rig.paints(3, 5);
    played(&mut rig, 3, 4);
    assert_eq!((number(&rig), rig.asked()), (Some(3), vec![(1, shows(4))]));
}

#[test]
fn copies_end_when_the_app_is_done_with_them_and_with_the_app() {
    let is_over = |rig: &Rig| {
        let dropped = [(2, Asked::Dropped), (3, Asked::Dropped)];
        let asked = rig.asked();
        dropped.iter().all(|one| asked.contains(one)) && number(rig).is_none()
    };
    let two = || {
        let mut rig = past();
        asks(&mut rig, 4);
        rig.asked();
        rig
    };
    let mut rig = two();
    rig.says(1, Say::PastEnd);
    assert!(is_over(&rig));
    let mut rig = two();
    rig.ends(1, false);
    assert!(is_over(&rig));
    let mut rig = two();
    rig.build("quick");
    assert!(is_over(&rig));
    // The app that goes gets none.
    asks(&mut rig, 5);
    assert!(rig.asked().is_empty());
}

#[test]
fn a_copy_has_the_size_of_the_apps_window_until_its_own_window_has_another() {
    let mut rig = Rig::showing();
    let room = |width, height| Tell::Input(Input::Room(Room { width, height, scale: 1.5 }));
    rig.screen.input(Input::Room(Room { width: 3000, height: 2000, scale: 1.5 }));
    let size = Size { width: 760, height: 481 };
    let main = dukui_host::News::Main {
        title: "Notes".into(),
        size,
        room: size,
        limits: dukui_platform::Limits::default(),
        edited: false,
    };
    rig.says(1, Say::News(main));
    asks(&mut rig, 3);
    assert!(rig.asked().contains(&told(2, room(1140, 722))));
    rig.paints(2, 5);
    played(&mut rig, 2, 3);
    rig.asked();
    let has = Room { width: 900, height: 600, scale: 1.5 };
    rig.screen.past_mut().has_room(has);
    rig.screen.past_mut().has_room(has);
    assert_eq!(rig.asked(), [told(2, room(900, 600))], "it is told once");
    asks(&mut rig, 4);
    assert!(rig.asked().contains(&told(3, room(900, 600))));
}

#[test]
fn a_copy_is_shown_as_the_app_is() {
    let mut rig = past();
    let light = Shown { scheme: dukui_platform::Scheme::Light, ..Shown::default() };
    rig.screen.show_with(light.clone());
    let tell = Tell::Shown(Box::new(light));
    assert_eq!(rig.asked(), [told(2, tell.clone()), told(1, tell)]);
}
