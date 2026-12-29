// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::log::{End, InApp, Said};
use crate::samples::{NOW, Scratch, key, program, typing};
use crate::who::{Identity, Owner};

const NOBODY: Finds<'static> = &|_| None;

fn mark(number: u64, at: u64) -> Mark {
    Mark {
        number,
        by: MarkBy::Client { name: "Terminal's client".into() },
        action: "note.set-pinned".into(),
        item: format!("Note {number}"),
        at,
    }
}

fn with(marks: Vec<Mark>) -> Marks {
    let mut known = Marks::default();
    known.told(&key("notes"), marks, NOBODY);
    known
}

fn numbers(marks: &Marks, asked: &[u64]) -> Option<Vec<u64>> {
    let met = marks.met(&key("notes"), asked)?;
    Some(met.iter().map(|kept| kept.mark.number).collect())
}

fn record(action: &str, at: u64) -> Record {
    Record {
        at,
        by: By::Client {
            name: "Terminal's client".into(),
            owner: Owner::Terminal,
            key: String::new(),
        },
        app: Some(InApp { key: key("notes"), name: "Notes".into() }),
        what: What::Call {
            action: action.into(),
            arguments: Vec::new(),
            targets: Vec::new(),
            answer: None,
            end: End::Done { undo: None },
            said: Said::AtEnd,
        },
    }
}

#[test]
fn marks_are_met_by_their_numbers_each_once_and_only_all_of_them() {
    let marks = with(vec![mark(1, 10), mark(2, 20)]);
    assert_eq!(numbers(&marks, &[2, 1, 2]), Some(vec![1, 2]));
    assert_eq!(numbers(&marks, &[1, 3]), None);
    assert_eq!(numbers(&marks, &[]), None);
    assert!(marks.met(&key("mail"), &[1]).is_none(), "they are of the app that told them");
}

#[test]
fn a_mark_that_ended_is_gone_and_one_said_again_takes_its_place() {
    let mut marks = with(vec![mark(1, 10), mark(2, 20)]);
    let renamed = Mark { item: "Groceries".into(), ..mark(2, 20) };
    marks.changed(&key("notes"), vec![renamed], &[1, 9], NOBODY);
    assert_eq!(numbers(&marks, &[1]), None);
    assert_eq!(marks.met(&key("notes"), &[2]).unwrap()[0].mark.item, "Groceries");
}

#[test]
fn an_app_that_starts_again_tells_its_marks_anew_and_who_left_them_is_still_known() {
    let left = typing(5);
    let mut marks = Marks::default();
    marks.changed(&key("notes"), vec![mark(1, 10), mark(2, 20)], &[], &|_| Some(left.clone()));
    let other = Mark { action: "note.erase".into(), ..mark(2, 20) };
    marks.told(&key("notes"), vec![mark(1, 10), other], NOBODY);
    let known = marks.met(&key("notes"), &[1, 2]).unwrap();
    assert_eq!(known[0].left_by, Some(left));
    assert_eq!(known[1].left_by, None, "another mark under a number that was there");
}

#[test]
fn a_refusal_for_good_is_for_one_use_of_one_mark_and_outlives_a_restart() {
    let mut marks = with(vec![mark(1, 10), mark(2, 20)]);
    marks.refuse(&key("notes"), Wants::Send, &[1, 9]);
    let refused = |marks: &Marks, wants, number| marks.is_refused(&key("notes"), wants, &[number]);
    assert!(refused(&marks, Wants::Send, 1));
    assert!(marks.is_refused(&key("notes"), Wants::Send, &[2, 1]));
    assert!(!refused(&marks, Wants::Print, 1) && !refused(&marks, Wants::Send, 2));
    assert!(!refused(&marks, Wants::Send, 9), "there was no such mark");
    marks.told(&key("notes"), vec![mark(1, 10)], NOBODY);
    assert!(refused(&marks, Wants::Send, 1));
    marks.changed(&key("notes"), Vec::new(), &[1], NOBODY);
    marks.changed(&key("notes"), vec![mark(1, 30)], &[], NOBODY);
    assert!(!refused(&marks, Wants::Send, 1));
}

/// The marks 1 and 3 by the person typing, and 2 by a program.
fn left_by_two() -> Marks {
    let mut marks = Marks::default();
    let left = vec![mark(1, 10), mark(2, 20), mark(3, 30)];
    marks.changed(&key("notes"), left, &[], &|mark| {
        Some(if mark.number == 2 { program(7) } else { typing(5) })
    });
    marks
}

#[test]
fn what_the_person_takes_back_ends_the_marks_of_that_client_in_that_app() {
    let mut marks = left_by_two();
    let who = typing(5).identity;
    assert!(marks.take_back(&who, Some(&key("mail"))).is_empty());
    assert_eq!(marks.ended(&key("notes")), [] as [u64; 0]);
    assert_eq!(marks.take_back(&who, None), [key("notes")]);
    assert_eq!(marks.ended(&key("notes")), [1, 3]);
    assert_eq!(numbers(&marks, &[1]), None);
    assert_eq!(numbers(&marks, &[2]), Some(vec![2]));
    assert!(marks.take_back(&who, None).is_empty(), "they ended");
}

#[test]
fn a_mark_the_person_ended_stays_ended_until_the_app_says_so_and_over_a_restart() {
    let folder = Scratch::new("marks-ended");
    let store = Store::new(folder.dir());
    let mut marks = left_by_two();
    marks.take_back(&typing(5).identity, None);
    marks.take_back(&program(7).identity, None);
    marks.save(&store).unwrap();
    let (mut marks, lost) = Marks::open(&store);
    assert_eq!(lost, None);
    assert_eq!(marks.ended(&key("notes")), [1, 2, 3]);
    // It has the first two still, and says that one of them is gone.
    marks.told(&key("notes"), vec![mark(1, 10), mark(2, 20), mark(4, 40)], NOBODY);
    assert_eq!(numbers(&marks, &[1]), None);
    assert_eq!(numbers(&marks, &[4]), Some(vec![4]));
    marks.changed(&key("notes"), vec![mark(1, 50)], &[2], NOBODY);
    assert_eq!(numbers(&marks, &[1]), None, "it had not heard yet");
    assert_eq!(marks.ended(&key("notes")), [1]);
    marks.changed(&key("notes"), Vec::new(), &[1, 4], NOBODY);
    assert!(marks.apps.is_empty(), "nothing is left to say");
}

#[test]
fn only_so_many_marks_that_ended_are_known() {
    let most = MARKS_MOST as u64;
    let mut marks = Marks::default();
    for from in [0, most] {
        let left = (from..from + most).map(|number| mark(number, number)).collect();
        marks.changed(&key("notes"), left, &[], &|_| Some(typing(5)));
        marks.take_back(&typing(5).identity, None);
    }
    let ended = marks.ended(&key("notes"));
    assert_eq!((ended.len(), ended[0]), (MARKS_MOST, most));
}

#[test]
fn a_mark_that_is_told_again_as_it_was_keeps_what_is_known_of_it() {
    let left: Finds<'_> = &|_| Some(program(7));
    let mut marks = Marks::default();
    marks.changed(&key("notes"), vec![mark(1, 10)], &[], left);
    marks.refuse(&key("notes"), Wants::Send, &[1]);
    marks.changed(&key("notes"), vec![mark(1, 10)], &[], NOBODY);
    assert!(marks.is_refused(&key("notes"), Wants::Send, &[1]));
    assert_eq!(marks.met(&key("notes"), &[1]).unwrap()[0].left_by, Some(program(7)));
    // What it says of another item was not refused.
    let other = Mark { item: "Taxes".into(), ..mark(1, 10) };
    marks.changed(&key("notes"), vec![other], &[], NOBODY);
    assert!(!marks.is_refused(&key("notes"), Wants::Send, &[1]));
}

#[test]
fn of_too_many_marks_the_oldest_go() {
    let most = MARKS_MOST as u64;
    let marks = with((0..most + 2).map(|number| mark(number, number)).collect());
    assert_eq!(numbers(&marks, &[1]), None);
    assert_eq!(numbers(&marks, &[2, most + 1]), Some(vec![2, most + 1]));
}

#[test]
fn a_long_text_of_a_mark_is_cut() {
    let long = "ä".repeat(5000);
    let by = MarkBy::Page { site: long.clone() };
    let marks = with(vec![Mark { number: 1, by, action: long.clone(), item: long, at: 1 }]);
    let kept = &marks.met(&key("notes"), &[1]).unwrap()[0].mark;
    assert!(name(kept).len() <= 400 && kept.action.len() <= 400 && kept.item.len() <= 1000);
    assert!(kept.item.ends_with('…'));
}

#[test]
fn a_mark_points_to_the_call_that_left_it() {
    let marks = with(vec![mark(1, NOW.wall)]);
    assert!(marks.point_to(&record("note.set-pinned", NOW.wall - 600)));
    assert!(!marks.point_to(&record("note.erase", NOW.wall)));
    assert!(!marks.point_to(&record("note.set-pinned", NOW.wall - 2 * NEAR)));
    let other = Record { by: By::App, ..record("note.set-pinned", NOW.wall) };
    assert!(!marks.point_to(&other));
    let other = Record {
        app: Some(InApp { key: key("mail"), name: "Notes".into() }),
        ..record("note.set-pinned", NOW.wall)
    };
    assert!(!marks.point_to(&other));
    assert!(!marks.point_to(&record("note.set-pinned", u64::MAX)));
}

#[test]
fn the_last_mark_is_named_but_one_whose_command_elevates_comes_first() {
    let who = program(7);
    let mut marks = Marks::default();
    let repair = Mark { action: "disk.repair".into(), ..mark(1, 10) };
    marks.changed(&key("notes"), vec![repair, mark(3, 30), mark(2, 20)], &[], &|_| {
        Some(who.clone())
    });
    let left = |elevates: &dyn Fn(&str) -> bool| {
        marks.who_left(&key("notes"), elevates).map(|kept| kept.mark.number)
    };
    assert_eq!(left(&|_| false), Some(3));
    assert_eq!(left(&|action| action == "disk.repair"), Some(1));
    assert!(marks.who_left(&key("mail"), &|_| true).is_none());
}

#[test]
fn the_marks_of_an_app_that_was_removed_go() {
    let mut marks = with(vec![mark(1, 10)]);
    marks.keep(|app| *app == key("notes"));
    assert_eq!(numbers(&marks, &[1]), Some(vec![1]));
    marks.keep(|app| *app != key("notes"));
    assert_eq!(numbers(&marks, &[1]), None);
}

/// The app `mail` as a client, which is the same one in every session.
fn mail() -> Named {
    Named { identity: Identity::App(key("mail")), ..typing(5) }
}

#[test]
fn what_is_known_of_the_marks_outlives_the_service() {
    let scratch = Scratch::new("marks-kept");
    let store = Store::new(scratch.dir());
    let mut marks = Marks::default();
    marks.save(&store).unwrap();
    assert!(store.folder().names().unwrap().is_empty(), "there is nothing to write");
    let finds: Finds<'_> = &|mark| Some(if mark.number == 1 { mail() } else { program(7) });
    marks.changed(&key("notes"), vec![mark(1, 10), mark(2, 20)], &[], finds);
    marks.refuse(&key("notes"), Wants::Send, &[2]);
    assert!(marks.is_unsaved());
    marks.save(&store).unwrap();
    assert!(!marks.is_unsaved());

    let (mut again, lost) = Marks::open(&store);
    assert_eq!(lost, None);
    assert!(!again.is_unsaved());
    let known = again.met(&key("notes"), &[1, 2]).unwrap();
    assert_eq!(known[0].left_by, Some(mail()));
    assert_eq!(known[1].left_by, None, "its process is gone");
    assert!(again.is_refused(&key("notes"), Wants::Send, &[2]));
    assert!(!again.is_refused(&key("notes"), Wants::Send, &[1]));
    assert!(again.point_to(&record("note.set-pinned", 10)), "the log keeps what it points to");
    again.told(&key("notes"), vec![mark(1, 10), mark(2, 20)], NOBODY);
    assert!(!again.is_unsaved(), "an app that has the same marks still changes nothing");
    again.changed(&key("notes"), Vec::new(), &[1], NOBODY);
    assert!(again.is_unsaved());
}

#[test]
fn an_app_with_many_marks_crowds_out_only_its_own_oldest_in_the_file() {
    let scratch = Scratch::new("marks-many");
    let store = Store::new(scratch.dir());
    let mut marks = Marks::default();
    let most = STORED_OF_ONE as u64;
    marks.told(&key("mail"), vec![mark(1, 1)], NOBODY);
    marks.told(&key("notes"), (0..=most).map(|number| mark(number, 9)).collect(), NOBODY);
    marks.save(&store).unwrap();
    let (again, _) = Marks::open(&store);
    assert!(again.met(&key("mail"), &[1]).is_some());
    assert_eq!(numbers(&again, &[0]), None);
    assert_eq!(numbers(&again, &[1, most]), Some(vec![1, most]));
}
