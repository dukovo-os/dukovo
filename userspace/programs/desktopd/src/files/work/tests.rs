// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use file_work::ask::Doing;
use file_work::plan::Moment;
use file_work::said::{Checked, Ended, Progress as Done, Why};

use super::*;

/// A watch at `at` seconds from its start, with no window of Atlas in front
/// unless it says so.
struct Stage {
    watch: Watch,
    start: Instant,
    places: Places,
    in_front: bool,
}

impl Stage {
    fn new() -> Stage {
        let places = Places::new("/users/dana");
        Stage { watch: Watch::default(), start: Instant::now(), places, in_front: false }
    }

    fn time(&self, at: u64) -> Instant {
        self.start + Duration::from_secs(at)
    }

    fn hears(&mut self, at: u64, news: JobsNews) -> Vec<Request> {
        self.watch.hears(news, self.in_front, self.time(at), &self.places)
    }

    fn row(&mut self, at: u64, row: Row) -> Vec<Request> {
        self.hears(at, JobsNews::Row(Box::new(row)))
    }

    fn look(&mut self, at: u64) -> Vec<Request> {
        self.watch.look(self.in_front, self.time(at), &self.places)
    }
}

/// The copy `id` of 214 files to `to`, of which 120 are done.
fn copy(id: u64, to: &str, state: State) -> Row {
    let doing = Doing {
        id,
        act: Act::Copy,
        count: 214,
        first: "/users/dana/pictures/a.jpg".into(),
        from: Some("/users/dana/pictures".into()),
        to: Some(to.into()),
        client: None,
    };
    let progress = Some(Done { done: 120, of: 214, ..Done::default() });
    let (began, left) = (Moment::default(), 0);
    Row { doing, back: false, administrator: false, check: false, began, state, progress, left }
}

fn ended(how: How, left: u64) -> State {
    let ended = Ended {
        how,
        done: 214 - left,
        of: 214,
        bytes: 0,
        stayed: 0,
        left,
        not_kept: Vec::new(),
        checked: Checked::No,
    };
    let (left, made, went) = (Vec::new(), Vec::new(), Vec::new());
    State::Ended(Box::new(End { act: None, ended, left, made, went }))
}

fn held() -> State {
    State::Held { why: Why::DriveGone, path: "/volumes/SANDISK/a.jpg".into(), by_itself: false }
}

/// The one notification that `asks` send, as its title, its text and its
/// buttons' words.
fn said(asks: &[Request]) -> (&str, &str, Vec<&str>) {
    let [Request::Send(send)] = asks else { panic!("{asks:?}") };
    send.check().unwrap();
    let words = send.actions.iter().map(|action| &*action.label).collect();
    (&send.title, &send.body, words)
}

fn withdraws(key: &str) -> Vec<Request> {
    vec![Request::Withdraw { key: key.into() }]
}

const STICK: &str = "/volumes/SANDISK/trip";

#[test]
fn the_end_of_long_work_is_told_with_the_ways_on() {
    let mut stage = Stage::new();
    assert_eq!(stage.row(0, copy(1, STICK, State::Running)), []);
    let asks = stage.row(10, copy(1, STICK, ended(How::Done, 0)));
    let buttons = vec!["Open", "Eject"];
    assert_eq!(said(&asks), ("214 items copied to trip", "You can take it out.", buttons));
    let [Request::Send(send)] = &asks[..] else { panic!() };
    assert_eq!(send.open.as_deref(), Some("open"));
    assert_eq!(send.actions[0].does, Some(Does::OpenFolder(STICK.into())));
    assert_eq!(send.actions[1].does, Some(Does::Eject("SANDISK".into())));
    assert_eq!(stage.hears(11, JobsNews::Off(1)), [], "it stays when its job is off the list");

    // On the main disk there is nothing to take out.
    stage.row(20, copy(2, "/users/dana/music", State::Running));
    let asks = stage.row(40, copy(2, "/users/dana/music", ended(How::Done, 0)));
    assert_eq!(said(&asks), ("214 items copied to Music", "", vec!["Open"]));
}

#[test]
fn a_drive_that_other_work_uses_is_not_to_be_taken_out_yet() {
    let mut stage = Stage::new();
    stage.row(0, copy(1, STICK, State::Running));
    stage.row(0, copy(2, "/volumes/SANDISK", State::Waiting));
    let asks = stage.row(30, copy(1, STICK, ended(How::Done, 0)));
    assert_eq!(said(&asks).1, "");
}

#[test]
fn what_was_left_out_is_a_press_away() {
    let mut stage = Stage::new();
    stage.row(0, copy(1, STICK, State::Running));
    let asks = stage.row(30, copy(1, STICK, ended(How::Done, 2)));
    let (title, _, buttons) = said(&asks);
    assert!(title.starts_with("212 of 214 copied. "), "{title}");
    assert_eq!(buttons, ["Show"]);
}

#[test]
fn quick_work_stopped_work_and_what_atlas_shows_are_not_told() {
    for (how, seconds, in_front) in
        [(How::Done, 9, false), (How::Stopped, 60, false), (How::Done, 60, true)]
    {
        let mut stage = Stage::new();
        stage.row(0, copy(1, STICK, State::Running));
        stage.in_front = in_front;
        assert_eq!(stage.row(seconds, copy(1, STICK, ended(how, 0))), []);
    }
    // One that ended before the desk was there was told by the one before.
    let mut stage = Stage::new();
    assert_eq!(stage.hears(60, JobsNews::All(vec![copy(1, STICK, ended(How::Done, 2))])), []);
}

#[test]
fn work_that_waits_for_the_person_is_told_until_it_goes_on() {
    let mut stage = Stage::new();
    stage.row(0, copy(1, STICK, State::Running));
    assert_eq!(stage.row(3, copy(1, STICK, held())), []);
    assert_eq!(stage.watch.due(), Some(stage.time(8)));
    // Atlas says it while it is in front, and once it is not the desk does.
    stage.in_front = true;
    assert_eq!(stage.look(8), []);
    stage.in_front = false;
    let asks = stage.look(9);
    let (title, body, buttons) = said(&asks);
    assert_eq!((title, buttons), ("Copying 214 items from Pictures to trip", vec!["Show"]));
    assert!(body.starts_with("SANDISK "), "{body}");
    assert_eq!((stage.look(10), stage.watch.due()), (vec![], None), "once is enough");
    assert_eq!(stage.row(11, copy(1, STICK, State::Running)), withdraws("work/1"));

    // The end takes the place of a notice that still stands.
    stage.row(12, copy(1, STICK, held()));
    assert_eq!(stage.look(17).len(), 1);
    let asks = stage.row(18, copy(1, STICK, ended(How::Done, 0)));
    assert_eq!(said(&asks).0, "214 items copied to trip");
}

#[test]
fn work_that_was_cut_off_is_offered_at_once() {
    let mut stage = Stage::new();
    let asks = stage.hears(0, JobsNews::All(vec![copy(7, STICK, State::CutOff)]));
    let whole = "120 of 214 files are there and whole.";
    assert_eq!(said(&asks), ("A copy to SANDISK was cut off", whole, vec!["Go on", "Leave it"]));
    let [Request::Send(send)] = &asks[..] else { panic!() };
    let does: Vec<_> = send.actions.iter().map(|action| action.does.clone()).collect();
    assert_eq!(does, [Some(Does::GoOn(7)), Some(Does::LeaveIt(7))]);
    assert_eq!(send.open, None);
    // They went on with it in Atlas, or on another desktop.
    assert_eq!(stage.row(5, copy(7, STICK, State::Running)), withdraws("work/7"));

    let mut stage = Stage::new();
    let undo = Row { back: true, ..copy(8, STICK, State::CutOff) };
    let asks = stage.hears(0, JobsNews::All(vec![undo]));
    assert_eq!(said(&asks).0, "Undo: copying 214 items was cut off after 120");
    assert_eq!(stage.hears(5, JobsNews::Off(8)), withdraws("work/8"));
}

#[test]
fn the_button_shows_how_far_all_of_it_is() {
    let mut stage = Stage::new();
    assert_eq!(stage.watch.share(), None);
    let half = |id, state| {
        let progress = Some(Done { bytes: 1, bytes_of: 2, ..Done::default() });
        Row { progress, ..copy(id, STICK, state) }
    };
    stage.row(0, half(1, State::Running));
    assert_eq!(stage.watch.share(), Some((Progress::Normal, 500)));
    stage.row(0, half(2, State::Paused));
    assert_eq!(stage.watch.share(), Some((Progress::Normal, 500)));
    stage.row(0, half(1, held()));
    assert_eq!(stage.watch.share(), Some((Progress::Paused, 500)));
    stage.row(0, half(1, State::CutOff));
    stage.row(0, half(2, ended(How::Done, 0)));
    assert_eq!(stage.watch.share(), None);
}
