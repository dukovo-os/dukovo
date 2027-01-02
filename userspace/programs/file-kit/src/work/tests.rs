// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The client, against a docd that is played.

use std::time::Duration;

use file_work::apps::{self, Choose, Choosing, Manage, Refused};
use file_work::archive::Unpack;
use file_work::ask::{
    Answer, Ask, Back, Doing, End, Items, OPEN_MAX, Refusal, Row, Say, Saying, State,
};
use file_work::plan::{Act, Item, Moment};
use file_work::said::{Checked, Ended, Group, How, Left, Progress, Why};
use file_work::sign_in::{SignIn, Signing};

use super::jobs::progress;
use super::played::{Played, begin, finish};
use super::{Failure, Jobs, JobsNews, Step, words};
use crate::places::Places;
use crate::scratch::{next, said};

fn doing(id: u64, act: Act) -> Doing {
    Doing { id, act, count: 1, first: "a".into(), from: None, to: None, client: None }
}

/// `done` files were done, and `left` were left out.
fn ended(done: u64, left: u64) -> Ended {
    Ended {
        how: How::Done,
        done,
        of: done + left,
        bytes: 0,
        stayed: 0,
        left,
        not_kept: Vec::new(),
        checked: Checked::No,
    }
}

fn end(done: u64) -> Box<End> {
    let (left, made, went) = (Vec::new(), Vec::new(), Vec::new());
    Box::new(End { act: Some(1), ended: ended(done, 0), left, made, went })
}

fn row(id: u64, state: State) -> Row {
    Row {
        doing: doing(id, Act::Copy),
        back: false,
        administrator: false,
        check: false,
        began: Moment(0, 0),
        state,
        progress: None,
        left: 0,
    }
}

fn left(path: &str, why: Why) -> Left {
    Left { path: path.into(), to: None, why, entry: None }
}

fn copies(count: usize, path: &str) -> Vec<Item> {
    (0..count).map(|n| Item::going(format!("/{n}{path}"), "/b")).collect()
}

#[test]
fn a_chooser_waits_for_what_it_is_to_show_and_hears_when_nobody_waits() {
    let mut played = Played::new();
    let docd = played.docd();
    let mut waits = docd.choosing(7);
    played.accept();
    assert_eq!(waits.wait(Duration::from_millis(1)), None, "docd has not said it");
    let choose = Choose {
        how: apps::How::One,
        kinds: Vec::new(),
        title: None,
        window: "cards".into(),
        folder: None,
    };
    let asked = Choosing { choose, app: None, folder: None };
    let id = played.asked_for(&Ask::Manage(Manage::Choosing { chooser: 7 }));
    played.answer(id, Answer::App(apps::Answer::Choosing(Box::new(asked.clone()))));
    assert_eq!(waits.wait(Duration::from_secs(20)), Some(asked));
    let mut waits = waits.with_end();
    played.answer(id, Answer::App(apps::Answer::Refused(Refused::NotAllowed)));
    assert_eq!(next(&mut waits), None);
}

#[test]
fn the_window_of_a_sign_in_waits_for_where_it_is() {
    let mut played = Played::new();
    let docd = played.docd();
    let mut waits = docd.signing(3);
    played.accept();
    let sign_in = SignIn {
        address: "https://accounts.example/".into(),
        callback: "org.draw:/back".into(),
        private: false,
        window: "cards".into(),
    };
    let signing = Signing { sign_in, app: Some("org.draw".into()) };
    let id = played.asked_for(&Ask::Manage(Manage::Signing { sign_in: 3 }));
    played.answer(id, Answer::App(apps::Answer::Signing(Box::new(signing.clone()))));
    assert_eq!(waits.wait(Duration::from_secs(20)), Some(signing));
    let mut waits = waits.with_end();
    played.answer(id, Answer::App(apps::Answer::Ok));
    assert_eq!(next(&mut waits), None);
}

#[test]
fn work_is_asked_and_its_steps_are_told() {
    let mut played = Played::new();
    let docd = played.docd();
    let mut told = docd.act(Act::Copy, copies(1, ""));
    played.accept();
    let asked = played.asked();
    let Ask::Do(work) = &asked.ask else { panic!("{asked:?}") };
    assert_eq!((&work.act, work.items.items.len()), (&Act::Copy, 1));
    played.answer(asked.id, Answer::Job(3));
    assert_eq!(next(&mut told), Step::Job(3));
    played.answer(asked.id, Answer::Ended(end(1)));
    assert_eq!(next(&mut told), Step::Ended(end(1)));
    let mut told = docd.undo(9);
    let id = played.asked_for(&Ask::Undo { act: 9 });
    played.answer(id, Answer::Refused(Refusal::NotLast));
    assert_eq!(next(&mut told), Step::Refused(Failure::Refused(Refusal::NotLast)));
}

#[test]
fn who_asked_is_told_once_that_the_job_goes_on_and_no_administrator_is_asked() {
    let mut played = Played::new();
    let docd = played.docd();
    let _jobs = docd.jobs();
    played.accept();
    let list = played.asked_for(&Ask::Jobs);
    let is = |id, state| Answer::Row(Box::new(row(id, state)));
    played.answer(list, Answer::Jobs(Group { rows: Vec::new(), more: false }));
    let mut told = docd.act(Act::Copy, copies(1, ""));
    let asked = played.asked().id;
    played.answer(list, is(3, State::Asking));
    played.answer(asked, Answer::Job(3));
    played.answer(list, is(4, State::Running));
    assert_eq!(next(&mut told), Step::Job(3));
    played.answer(list, is(3, State::Running));
    assert_eq!(next(&mut told), Step::GoesOn);
    played.answer(list, is(3, State::Paused));
    played.answer(asked, Answer::Ended(end(1)));
    assert_eq!(next(&mut told), Step::Ended(end(1)));
    // The list may say it first.
    let mut told = docd.act(Act::Copy, copies(1, ""));
    let asked = played.asked().id;
    played.answer(list, is(5, State::Running));
    played.answer(asked, Answer::Job(5));
    assert_eq!(next(&mut told), Step::Job(5));
    assert_eq!(next(&mut told), Step::GoesOn);
}

#[test]
fn who_asked_is_told_each_time_that_the_job_waits_for_an_answer_about_names() {
    let mut played = Played::new();
    let docd = played.docd();
    let _jobs = docd.jobs();
    played.accept();
    let list = played.asked_for(&Ask::Jobs);
    played.answer(list, Answer::Jobs(Group { rows: Vec::new(), more: false }));
    let mut told = docd.act(Act::Copy, copies(5, ""));
    let asked = played.asked().id;
    played.answer(asked, Answer::Job(3));
    let is = |state| Answer::Row(Box::new(row(3, state)));
    // One more is found while it waits: the same question is about it too.
    for state in [State::Clashes(1), State::Clashes(2), State::Running, State::Clashes(1)] {
        played.answer(list, is(state));
    }
    played.answer(asked, Answer::Ended(end(5)));
    assert_eq!(next(&mut told), Step::Job(3));
    assert_eq!(next(&mut told), Step::GoesOn);
    assert_eq!(next(&mut told), Step::Names { job: 3, count: 1 });
    assert_eq!(next(&mut told), Step::Names { job: 3, count: 1 });
    assert_eq!(next(&mut told), Step::Ended(end(5)));
}

#[test]
fn who_asked_is_told_once_that_the_job_waits_for_a_password() {
    let mut played = Played::new();
    let docd = played.docd();
    let _jobs = docd.jobs();
    played.accept();
    let list = played.asked_for(&Ask::Jobs);
    played.answer(list, Answer::Jobs(Group { rows: Vec::new(), more: false }));
    let mut told = docd.act(Act::Unpack(Unpack::default()), copies(1, ""));
    let asked = played.asked().id;
    played.answer(asked, Answer::Job(3));
    let locked = |wrong| State::Locked { path: "/a.zip".into(), wrong };
    // Until it has the right one, the window that asks stays.
    for state in [locked(false), locked(true), State::Running, locked(false)] {
        played.answer(list, Answer::Row(Box::new(row(3, state))));
    }
    played.answer(asked, Answer::Ended(end(1)));
    assert_eq!(next(&mut told), Step::Job(3));
    assert_eq!(next(&mut told), Step::GoesOn);
    assert_eq!(next(&mut told), Step::Locked { job: 3 });
    assert_eq!(next(&mut told), Step::Locked { job: 3 });
    assert_eq!(next(&mut told), Step::Ended(end(1)));
}

#[test]
fn many_items_go_in_lines_that_docd_takes() {
    let mut played = Played::new();
    let docd = played.docd();
    let items = copies(3_000, &"/long".repeat(200));
    let mut told = docd.act(Act::Copy, items.clone());
    // What is asked meanwhile waits until all of them are over.
    let mut undo = docd.undo(1);
    played.accept();
    let first = played.asked();
    let Ask::Do(work) = first.ask else { panic!("no work") };
    let (mut came, mut more, mut lines) = (work.items.items, work.items.more, 1);
    while more {
        let asked = played.asked();
        assert_eq!(asked.id, first.id);
        let Ask::Items(Items { items, more: is_more }) = asked.ask else { panic!("no items") };
        came.extend(items);
        (more, lines) = (is_more, lines + 1);
    }
    assert!(lines > 1);
    assert_eq!(came, items);
    let id = played.asked_for(&Ask::Undo { act: 1 });
    played.answer(id, Answer::Ended(end(0)));
    assert_eq!(next(&mut undo), Step::Ended(end(0)));
    played.answer(first.id, Answer::Ended(end(3_000)));
    assert_eq!(next(&mut told), Step::Ended(end(3_000)));
}

#[test]
fn what_docd_was_doing_when_it_ended_is_lost_and_what_is_followed_goes_on() {
    let mut played = Played::new();
    let docd = played.docd();
    let mut jobs = docd.jobs();
    played.accept();
    let id = played.asked_for(&Ask::Jobs);
    let group = |rows, more| Answer::Jobs(Group { rows, more });
    played.answer(id, group(vec![row(1, State::Running)], true));
    played.answer(id, group(vec![row(2, State::Waiting)], false));
    let mut list = Jobs::default();
    list.hear(next(&mut jobs));
    assert_eq!(list.rows().len(), 2, "they come in groups, and are told at once");
    let mut told = docd.act(Act::Trash, copies(1, ""));
    played.asked();
    played.end();
    assert_eq!(next(&mut told), Step::Lost);
    assert_eq!(next(&mut jobs), JobsNews::Away);
    // Another docd is there: nobody has to ask it for the list again.
    played.accept();
    assert_eq!(played.asked_for(&Ask::Jobs), id);
    played.answer(id, group(vec![row(1, State::CutOff)], false));
    list.hear(JobsNews::Away);
    list.hear(next(&mut jobs));
    assert_eq!(list.get(1).unwrap().state, State::CutOff);
    assert_eq!(list.under_way().count(), 0);
}

#[test]
fn work_that_docd_heard_only_half_of_is_lost_whole() {
    let mut played = Played::new();
    let docd = played.docd();
    let mut told = docd.act(Act::Copy, copies(3_000, &"/long".repeat(200)));
    played.accept();
    let Ask::Do(work) = played.asked().ask else { panic!("no work") };
    assert!(work.items.more, "the rest is still to be said");
    played.end();
    assert_eq!(next(&mut told), Step::Lost);
    let mut told = docd.undo(1);
    played.accept();
    let id = played.asked_for(&Ask::Undo { act: 1 });
    played.answer(id, Answer::Ended(end(0)));
    assert_eq!(next(&mut told), Step::Ended(end(0)));
}

#[test]
fn a_list_that_was_cut_off_begins_anew() {
    let mut played = Played::new();
    let docd = played.docd();
    let mut jobs = docd.jobs();
    played.accept();
    let id = played.asked_for(&Ask::Jobs);
    let rows = |id, more| Answer::Jobs(Group { rows: vec![row(id, State::Running)], more });
    played.answer(id, rows(1, true));
    played.end();
    assert_eq!(next(&mut jobs), JobsNews::Away);
    played.accept();
    played.asked_for(&Ask::Jobs);
    played.answer(id, rows(1, false));
    assert_eq!(next(&mut jobs), JobsNews::All(vec![row(1, State::Running)]));
}

#[test]
fn the_last_answers_of_a_docd_that_ends_are_heard() {
    for _ in 0..20 {
        let mut played = Played::new();
        let docd = played.docd();
        let mut told = docd.undo(1);
        played.accept();
        let id = played.asked_for(&Ask::Undo { act: 1 });
        // It ends with a request of ours unread.
        let _other = docd.undo(2);
        played.answer(id, Answer::Ended(end(4)));
        played.end();
        assert_eq!(next(&mut told), Step::Ended(end(4)));
    }
}

#[test]
fn a_docd_that_ends_again_and_again_is_not_asked_all_the_time() {
    let mut played = Played::new();
    let docd = played.docd();
    let mut jobs = docd.jobs();
    let mut waits = Vec::new();
    for _ in 0..4 {
        let began = std::time::Instant::now();
        played.accept();
        waits.push(began.elapsed());
        played.end();
        // What is asked before the end was noticed is lost with it.
        assert_eq!(next(&mut jobs), JobsNews::Away);
    }
    assert!(waits[3] > std::time::Duration::from_millis(900), "{waits:?}");
    // The next try would be in two seconds, but a person asks now.
    let began = std::time::Instant::now();
    let mut told = docd.undo(1);
    played.accept();
    assert!(began.elapsed() < waits[3], "{:?}", began.elapsed());
    let id = loop {
        let asked = played.asked();
        if asked.ask != Ask::Jobs {
            break asked.id;
        }
    };
    played.answer(id, Answer::Ended(end(1)));
    assert_eq!(next(&mut told), Step::Ended(end(1)));
}

#[test]
fn without_a_docd_the_person_is_told_after_a_few_tries() {
    let docd = super::Docd::new("/nowhere/docd");
    let mut told = docd.act(Act::Trash, copies(1, ""));
    assert_eq!(next(&mut told), Step::Refused(Failure::NoService));
    let answer = finish(docd.say(1, Saying::Stop));
    assert_eq!(answer, Err(Failure::NoService));
}

#[test]
fn letting_go_ends_what_is_followed_and_no_work() {
    let mut played = Played::new();
    let docd = played.docd();
    let mut back = docd.back();
    played.accept();
    let id = played.asked_for(&Ask::Back);
    let undo = Back { undo: Some(doing(4, Act::Move)), redo: None };
    played.answer(id, Answer::Back(Box::new(undo.clone())));
    assert_eq!(next(&mut back), undo);
    let work = docd.act(Act::Trash, copies(1, ""));
    played.asked();
    drop(work);
    drop(back);
    let asked = played.asked();
    assert_eq!((asked.id, asked.ask), (id, Ask::Close), "the work was not called off");
    // The last thing asked reaches docd though the program is done with it.
    let told = docd.empty_trash(None);
    drop((told, docd));
    played.asked_for(&Ask::Empty { drive: None });
}

#[test]
fn one_more_than_docd_takes_waits_for_its_turn() {
    let mut played = Played::new();
    let docd = played.docd();
    let mut told: Vec<_> = (0..=OPEN_MAX as u64).map(|act| docd.undo(act)).collect();
    played.accept();
    let ids: Vec<u32> =
        (0..OPEN_MAX as u64).map(|act| played.asked_for(&Ask::Undo { act })).collect();
    played.answer(ids[5], Answer::Ended(end(5)));
    assert_eq!(next(&mut told[5]), Step::Ended(end(5)));
    let last = played.asked_for(&Ask::Undo { act: OPEN_MAX as u64 });
    played.answer(last, Answer::Ended(end(1)));
    assert_eq!(next(&mut told[OPEN_MAX]), Step::Ended(end(1)));
}

#[test]
fn a_word_to_a_job_is_answered_and_what_it_left_comes_whole() {
    let mut played = Played::new();
    let docd = played.docd();
    let paused = begin(docd.say(3, Saying::Pause));
    played.accept();
    let id = played.asked_for(&Ask::Say(Say { job: 3, say: Saying::Pause }));
    played.answer(id, Answer::Ok);
    assert_eq!(finish(paused), Ok(()));
    let left = begin(docd.left(3));
    let id = played.asked_for(&Ask::Left { job: 3 });
    let row = |path: &str| self::left(path, Why::Denied);
    played.answer(id, Answer::Left(Group { rows: vec![row("/a")], more: true }));
    played.answer(id, Answer::Left(Group { rows: vec![row("/b")], more: false }));
    assert_eq!(finish(left), Ok(vec![row("/a"), row("/b")]));
    let clashes = begin(docd.clashes(4));
    let id = played.asked_for(&Ask::Clashes { job: 4 });
    played.answer(id, Answer::Refused(Refusal::NoJob));
    assert_eq!(finish(clashes), Err(Failure::Refused(Refusal::NoJob)));
}

#[test]
fn docd_ends_a_look_with_the_last_view_that_shares_it() {
    let mut played = Played::new();
    let docd = played.docd();
    let (around, beneath) = (docd.keep_look("/users/kim"), docd.keep_look("/users/kim/a"));
    let elsewhere = docd.keep_look("/users/kimberly");
    drop(around);
    drop(elsewhere);
    played.accept();
    let folder = "/users/kimberly".to_owned();
    assert_eq!(played.asked().ask, Ask::EndLook { folder });
    drop(beneath);
    let folder = "/users/kim/a".to_owned();
    assert_eq!(played.asked().ask, Ask::EndLook { folder });
}

#[test]
fn the_list_of_jobs_follows_and_says_how_far_all_are() {
    let mut jobs = Jobs::default();
    assert_eq!(jobs.progress(), None);
    let at = |bytes, bytes_of, done, of| {
        let progress = Progress { done, of, bytes, bytes_of, ..Progress::default() };
        Row { progress: Some(progress), ..row(1, State::Running) }
    };
    jobs.hear(JobsNews::All(vec![at(50, 100, 0, 9)]));
    assert_eq!(jobs.progress(), Some(0.5), "by its bytes");
    jobs.hear(JobsNews::Row(Box::new(row(2, State::Waiting))));
    assert_eq!(jobs.progress(), Some(0.25), "one that waits is still to be done");
    jobs.hear(JobsNews::Row(Box::new(at(0, 0, 3, 4))));
    assert_eq!(jobs.rows().len(), 2);
    assert_eq!(progress(jobs.get(1).unwrap()), Some(0.75), "by its files");
    assert_eq!(progress(&at(0, 0, 0, 0)), None);
    jobs.hear(JobsNews::Off(1));
    jobs.hear(JobsNews::Row(Box::new(row(2, State::Ended(end(1))))));
    assert_eq!(jobs.progress(), None, "nothing is under way");
}

#[test]
fn a_list_that_is_as_it_was_is_no_change() {
    let mut jobs = Jobs::default();
    assert!(!jobs.hear(JobsNews::All(Vec::new())), "most of the time there are none");
    assert!(jobs.hear(JobsNews::All(vec![row(1, State::Running)])));
    assert!(!jobs.hear(JobsNews::All(vec![row(1, State::Running)])));
    assert!(!jobs.hear(JobsNews::Row(Box::new(row(1, State::Running)))));
    assert!(jobs.hear(JobsNews::Row(Box::new(row(1, State::Waiting)))));
    assert!(jobs.hear(JobsNews::Off(1)));
    assert!(!jobs.hear(JobsNews::Off(1)));
    assert!(jobs.hear(JobsNews::Off(2)), "it is known to be over from now on");
    assert!(jobs.hear(JobsNews::Away));
    assert!(!jobs.hear(JobsNews::Away));
}

#[test]
fn a_job_that_is_off_the_list_is_told_from_one_that_is_not_on_it_yet() {
    let mut jobs = Jobs::default();
    assert!(!jobs.is_off(1));
    jobs.hear(JobsNews::All(vec![row(1, State::Running), row(4, State::Running)]));
    assert!(!jobs.is_off(1));
    assert!(jobs.is_off(3), "it was over before the list came");
    assert!(!jobs.is_off(5), "docd has not told of it yet");
    jobs.hear(JobsNews::Row(Box::new(row(5, State::Running))));
    assert!(!jobs.is_off(5));
    jobs.hear(JobsNews::Off(5));
    assert!(jobs.is_off(5));
    jobs.hear(JobsNews::Off(7));
    assert!(jobs.is_off(7), "it was over before this program asked");
    jobs.hear(JobsNews::Away);
    assert!(!jobs.is_off(5), "the next docd counts for itself");
}

#[test]
fn what_is_done_and_what_was_left_out_is_said_in_words() {
    let places = Places::new("/users/dana");
    let act = |act, count, to: Option<&str>| Doing {
        count,
        first: "/users/dana/a.txt".into(),
        to: to.map(str::to_owned),
        ..doing(1, act)
    };
    let copied = act(Act::Copy, 14, Some("/volumes/SANDISK"));
    assert_eq!(said(&words::done(&copied, &places)), "14 items copied to SANDISK");
    let trashed = act(Act::Trash, 1, None);
    assert_eq!(said(&words::done(&trashed, &places)), "a.txt moved to the Trash");
    assert_eq!(said(&words::undo(&trashed)), "Undo moving a.txt to the Trash");
    let by_client = Doing { client: Some("Helper".into()), ..trashed };
    assert_eq!(said(&words::undo(&by_client)), "Undo moving a.txt to the Trash (Helper)");
    let some = |left: Vec<Left>| End { left, ended: ended(212, 2), ..*end(0) };
    let left = |why| self::left("/a", why);
    let words = |end: &End| said(&words::ended(&copied, end, &places));
    let one_reason = some(vec![left(Why::Unreadable), left(Why::Unreadable)]);
    assert_eq!(words(&one_reason), "212 of 214 copied. 2 could not be read");
    let two_reasons = some(vec![left(Why::Unreadable), left(Why::Denied)]);
    assert_ne!(words(&two_reasons), words(&one_reason), "no reason is one for both");
    let stayed = |done, stayed, left| {
        let ended = Ended { stayed, ..ended(done, left) };
        End { ended, left: vec![self::left("/a", Why::Denied); left as usize], ..*end(0) }
    };
    assert_eq!(words(&stayed(14, 2, 0)), "12 of 14 copied. 2 were there already");
    assert_eq!(words(&stayed(1, 1, 0)), "Nothing was copied. One was there already");
    assert_eq!(
        words(&stayed(13, 2, 1)),
        "11 of 14 copied. One is not yours to change. 2 were there already"
    );
    let held = State::Held { why: Why::Full, path: "/volumes/SANDISK/a".into(), by_itself: true };
    let held = Row { doing: copied, ..row(1, held) };
    assert!(said(&words::state(&held, &places)).starts_with("SANDISK is full"));
    // An undo says what is undone, and what it could not undo.
    let undone = |end| Row { back: true, state: State::Ended(end), ..held.clone() };
    let words = |end| said(&words::state(&undone(end), &places));
    assert_eq!(words(end(14)), "Undone: copying 14 items");
    let left = some(vec![left(Why::Denied), left(Why::Denied)]);
    assert_eq!(words(Box::new(left)), "212 of 214 done. 2 are not yours to change");
}

#[test]
fn the_time_left_is_round_and_never_promises_a_second() {
    let left = |seconds| said(&words::time_left(seconds));
    assert_eq!((left(0), left(5)), (left(1), "A few seconds left".to_owned()));
    assert_eq!(left(17), "About 20 seconds left");
    assert_eq!(left(55), "About 55 seconds left");
    assert_eq!(left(56), "About a minute left");
    assert_eq!(left(61), "About 2 minutes left");
    assert_eq!(left(3_571), "About an hour left");
    assert_eq!(left(9_000), "About 3 hours left");
}
