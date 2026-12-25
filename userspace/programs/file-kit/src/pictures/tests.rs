// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use file_work::ask::{Answer, Ask};
use file_work::inside::{self, Taken};

use super::*;
use crate::scratch::{Scratch, facts, item};
use crate::work::played::{Played, finish};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn wanted(name: &str, side: u32) -> Wanted {
    let stamp = (Moment(5, 0), 10);
    Wanted { path: format!("/home/{name}"), stamp, side, with_facts: false }
}

fn asks(name: &str, side: u32) -> Ask {
    Ask::Inside(inside::Ask::Picture { file: format!("/home/{name}"), side, large: false })
}

fn begun() -> (Played, Pictures<u8>) {
    let played = Played::new();
    let pictures = Pictures::new(&played.docd());
    (played, pictures)
}

/// Takes in what docd answered next.
fn hear(pictures: &mut Pictures<u8>) -> bool {
    let answers = Arc::clone(&pictures.answers);
    let mut answers = answers.lock().unwrap();
    pictures.hear(finish(answers.recv()).unwrap())
}

fn color(pictures: &Pictures<u8>, name: &str) -> Option<[u8; 4]> {
    let picture = pictures.get(&format!("/home/{name}"))?;
    Some(*picture.drawn_pixels().first_chunk().unwrap())
}

#[test]
fn a_picture_is_asked_for_once_and_stays() {
    let (mut played, mut pictures) = begun();
    pictures.want(1, vec![wanted("a", 256), wanted("b", 256)]);
    played.accept();
    let (a, b) = (played.asked_for(&asks("a", 256)), played.asked_for(&asks("b", 256)));
    assert_eq!(color(&pictures, "a"), None);
    // Another view that wants no larger one asks for nothing.
    pictures.want(2, vec![wanted("a", 128)]);
    played.answer_picture(b, (2, 1), BLUE);
    played.answer_picture(a, (1, 2), RED);
    assert!(hear(&mut pictures) && hear(&mut pictures));
    assert_eq!((color(&pictures, "a"), color(&pictures, "b")), (Some(RED), Some(BLUE)));
    pictures.want(2, vec![wanted("a", 512)]);
    // It is there until the larger one is.
    assert_eq!(color(&pictures, "a"), Some(RED));
    let a = played.asked_for(&asks("a", 512));
    played.answer_picture(a, (4, 4), BLUE);
    assert!(hear(&mut pictures));
    assert_eq!(color(&pictures, "a"), Some(BLUE));
}

#[test]
fn what_is_scrolled_away_is_taken_back() {
    let (mut played, mut pictures) = begun();
    pictures.want(1, vec![wanted("a", 128), wanted("b", 128)]);
    pictures.want(2, vec![wanted("b", 128)]);
    played.accept();
    let (first, second) = (played.asked(), played.asked());
    let a = if first.ask == asks("a", 128) { first } else { second };
    assert_eq!(a.ask, asks("a", 128));
    pictures.want(1, vec![wanted("c", 128)]);
    let (one, other) = (played.asked(), played.asked());
    let close = if one.ask == Ask::Close { &one } else { &other };
    assert_eq!((close.id, &close.ask), (a.id, &Ask::Close));
    // The second view still wants the other one.
    pictures.let_go(&1);
    let close = played.asked();
    assert_eq!(close.ask, Ask::Close);
    pictures.let_go(&2);
    assert_eq!(played.asked().ask, Ask::Close);
}

#[test]
fn a_file_that_changed_keeps_its_picture_until_there_is_the_new_one() {
    let (mut played, mut pictures) = begun();
    pictures.want(1, vec![wanted("a", 128)]);
    played.accept();
    let old = played.asked_for(&asks("a", 128));
    played.answer_picture(old, (1, 1), RED);
    hear(&mut pictures);
    let changed = Wanted { stamp: (Moment(6, 0), 10), ..wanted("a", 128) };
    pictures.want(1, vec![changed]);
    assert_eq!(color(&pictures, "a"), Some(RED));
    let new = played.asked_for(&asks("a", 128));
    played.answer_picture(new, (1, 1), BLUE);
    hear(&mut pictures);
    assert_eq!(color(&pictures, "a"), Some(BLUE));
}

#[test]
fn what_has_no_picture_is_asked_for_again_once_it_changed() {
    let (mut played, mut pictures) = begun();
    pictures.want(1, vec![wanted("a", 128), wanted("b", 128)]);
    played.accept();
    let nothing = |why| Answer::Inside(inside::Answer::Nothing(why));
    let a = played.asked_for(&asks("a", 128));
    let b = played.asked_for(&asks("b", 128));
    played.answer(a, nothing(Nothing::Damaged));
    // Nobody could look: another try may do.
    played.answer(b, nothing(Nothing::Busy));
    assert!(hear(&mut pictures) && hear(&mut pictures));
    pictures.want(1, vec![wanted("a", 128), wanted("b", 128)]);
    played.asked_for(&asks("b", 128));
    let changed = Wanted { stamp: (Moment(6, 0), 10), ..wanted("a", 128) };
    pictures.want(1, vec![changed, wanted("b", 128)]);
    played.asked_for(&asks("a", 128));
    // With another setting there may be one after all.
    pictures.forget();
    let again = [played.asked(), played.asked(), played.asked(), played.asked()];
    assert_eq!(again.iter().filter(|asked| asked.ask == Ask::Close).count(), 2);
}

#[test]
fn a_view_with_a_line_for_it_hears_what_is_in_a_file() {
    let (mut played, mut pictures) = begun();
    pictures.want(1, vec![Wanted { with_facts: true, ..wanted("a", 128) }]);
    played.accept();
    let preview = inside::Ask::Preview { file: "/home/a".into(), side: 128 };
    let id = played.asked_for(&Ask::Inside(preview));
    let taken = Taken { year: 2026, month: 8, day: 3, hour: 19, minute: 41, second: 0 };
    let facts = vec![Fact::Taken(taken)];
    let preview = inside::Preview { facts: facts.clone(), picture: None, text: None, holds: None };
    played.answer(id, Answer::Inside(inside::Answer::Preview(Box::new(preview))));
    assert!(hear(&mut pictures));
    assert_eq!(pictures.about("/home/a").unwrap().facts, facts);
    // There is no picture, and nobody asks for one.
    pictures.want(2, vec![wanted("a", 512)]);
    pictures.want(3, vec![wanted("b", 128)]);
    played.asked_for(&asks("b", 128));
}

#[test]
fn pictures_that_nobody_wants_go_when_they_are_too_many() {
    let (mut played, mut pictures) = begun();
    pictures.want(1, vec![wanted("0", 128)]);
    played.accept();
    // Each takes 8,000 bytes with what is drawn of it, and 20,000 may be
    // spare.
    for number in 0..6 {
        let name = number.to_string();
        if number > 0 {
            pictures.want(1, vec![wanted(&name, 128)]);
        }
        let id = played.asked_for(&asks(&name, 128));
        played.answer_picture(id, (10, 100), RED);
        hear(&mut pictures);
    }
    let there: Vec<bool> =
        (0..6).map(|name| color(&pictures, &name.to_string()).is_some()).collect();
    assert_eq!(there, [false, false, false, true, true, true]);
}

#[test]
fn only_files_that_may_have_a_picture_are_asked_for() {
    let scratch = Scratch::new();
    let wants = |name: &str, what, with_facts| {
        let item = item(name, what).with_facts(facts(10, 5));
        Wanted::of(&item, &scratch.path(""), 48.0, with_facts)
    };
    let small = |what| {
        let item = item("walks", what).with_facts(facts(10, 5));
        Wanted::of(&item, &scratch.path(""), 32.0, false)
    };
    assert_eq!(wants("a.jpg", What::File, false).unwrap().side, 128);
    assert!(wants("letter.odt", What::File, false).is_some());
    assert!(wants("Noto.ttf", What::File, false).is_some());
    assert!(wants("notes.txt", What::File, false).is_none());
    assert!(wants("notes.txt", What::File, true).is_some());
    assert!(wants("a.zip", What::File, true).is_none());
    assert!(wants("a.jpg", What::Special, false).is_none());
    // Of a folder, what is in it could not be told apart on a small icon.
    assert!(wants("walks", What::Folder, false).is_some());
    assert!(small(What::Folder).is_none());
    // Not before it is known when it was changed.
    assert_eq!(Wanted::of(&item("a.jpg", What::File), "/", 48.0, false), None);
}
