// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktops after the next sign-in (windowd.json(5),
//! `windows.keep_desktops`): as the person left them, with what the sign-in
//! starts on its own ones, or one on each screen with everything on it.

use std::path::{Path, PathBuf};

use display_pattern::pattern;
use input::abi::{KEY_D, KEY_LEFT, KEY_RIGHT};
use serde_json::{Value, json};
use window_test::Open;

use super::desks::{SUPER_CTRL, active, chord};
use super::kept::{closes, drags, file, opens, opens_unseen};
use super::screens::set;
use super::who::{app, quiet_app};
use super::{World, framed};
use crate::screens::BACKGROUND;

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

const SCREENS: [Option<(u32, u32)>; 1] = [Some((1024, 768))];

const FORGETS: &str = r#"{"windows": {"keep_desktops": false}}"#;

/// The apps whose windows the tests open.
const MAIL: &str = "org.example.mail";
const NOTES: &str = "org.example.notes";

/// A desktop that a person signs in to, whose desktops stay as they were if
/// `stay`.
fn signs_in(file: &Path, stay: bool) -> World {
    let mut world = World::new(&SCREENS, false);
    if !stay {
        set(&mut world, FORGETS);
    }
    world.desktop.keep_places(file.to_owned(), None, stay);
    assert_eq!(world.desktop.said(), Vec::<String>::new());
    world
}

/// The place of the desktop that shows, and how many there are.
fn row(world: &mut World) -> (usize, usize) {
    let windows = &world.desktop.shell().windows;
    let row = windows.desks().row(&windows.screens()[0].0);
    (row.shown(), row.count())
}

/// Where the own pixels begin of a window whose frame's corner is at
/// `corner`.
fn own(corner: (i32, i32)) -> (u32, u32) {
    let (layout, _) = framed(SIZE);
    ((corner.0 + layout.surface.x) as u32, (corner.1 + layout.surface.y) as u32)
}

/// Whether the window drawn with the pattern of `seed` shows with its frame's
/// corner at `corner`.
fn shows_at(world: &mut World, corner: (i32, i32), seed: u32) -> bool {
    let (x, y) = own(corner);
    world.colour(x + 9, y + 9) == pattern::colour(seed, 9, 9)
}

/// A file of three desktops of which the second showed, with the window of
/// the mail on the first, where it was dragged to, and the one of the notes
/// on the third. Beside it that place, and the one of the notes.
fn left_behind(test: &str) -> (PathBuf, [(i32, i32); 2]) {
    let file = file(test);
    let mut world = signs_in(&file, true);
    let mail = world.program_as(app(MAIL));
    let (_, corner) = framed(SIZE);
    opens(&mut world, &mail, "main", SIZE, 1);
    let moved = drags(&mut world, corner);
    chord(&mut world, &SUPER_CTRL, KEY_D);
    chord(&mut world, &SUPER_CTRL, KEY_D);
    let notes = world.program_as(app(NOTES));
    opens(&mut world, &notes, "main", SIZE, 2);
    let notes_at = world.desktop.shell().windows.opened()[1].frame().loc;
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    assert_eq!(row(&mut world), (1, 3));
    world.desktop.write_places();
    (file, [moved, (notes_at.x, notes_at.y)])
}

fn removes(file: &Path) {
    std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
}

#[test]
fn desktops_are_as_they_were_and_what_the_sign_in_starts_is_on_its_own_one() {
    let (file, [mail_at, notes_at]) = left_behind("desks-stay");
    let mut world = signs_in(&file, true);
    assert_eq!(row(&mut world), (1, 3));
    let mail = world.program_as(quiet_app(MAIL));
    opens_unseen(&mut world, &mail, "main", SIZE, 11);
    let notes = world.program_as(quiet_app(NOTES));
    opens_unseen(&mut world, &notes, "main", SIZE, 12);
    assert!(!active(&mut world, &mail) && !active(&mut world, &notes));
    assert_eq!(row(&mut world), (1, 3), "a window took the person to its desktop");
    assert!(!shows_at(&mut world, mail_at, 11) && !shows_at(&mut world, notes_at, 12));
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    assert!(shows_at(&mut world, mail_at, 11) && !shows_at(&mut world, notes_at, 12));
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    assert!(shows_at(&mut world, notes_at, 12));
    removes(&file);
}

#[test]
fn what_the_person_opens_after_the_sign_in_shows_where_they_are() {
    let (file, [mail_at, notes_at]) = left_behind("person-opens");
    let mut world = signs_in(&file, true);
    // One that they start themselves.
    let mail = world.program_as(app(MAIL));
    opens(&mut world, &mail, "main", SIZE, 11);
    assert!(shows_at(&mut world, mail_at, 11) && active(&mut world, &mail));
    closes(&mut world, &mail);
    // One that the sign-in started, whose window they went to and closed.
    let notes = world.program_as(quiet_app(NOTES));
    opens_unseen(&mut world, &notes, "main", SIZE, 12);
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    assert!(shows_at(&mut world, notes_at, 12) && active(&mut world, &notes));
    closes(&mut world, &notes);
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    opens(&mut world, &notes, "main", SIZE, 13);
    assert!(shows_at(&mut world, notes_at, 13));
    assert_eq!(row(&mut world), (1, 3));
    removes(&file);
}

#[test]
fn an_app_the_sign_in_started_that_the_person_asks_for_opens_where_they_are() {
    let (file, [mail_at, _]) = left_behind("asked-for");
    let mut world = signs_in(&file, true);
    let front = world.program();
    world.show(&front, SIZE, 10);
    let mail = world.program_as(quiet_app(MAIL));
    let token = world.token_of_a_key(&front);
    world.ask(&mail, move |client| {
        client.open(Open { name: Some("main"), ..Open::default() }).unwrap();
        client.come_forward(&token).unwrap();
    });
    world.show(&mail, SIZE, 11);
    world.settle();
    assert!(shows_at(&mut world, mail_at, 11) && active(&mut world, &mail));
    removes(&file);
}

#[test]
fn without_them_each_window_is_at_its_place_on_the_one_desktop() {
    let (file, [mail_at, notes_at]) = left_behind("one-desk");
    let mut world = signs_in(&file, false);
    assert_eq!(row(&mut world), (0, 1));
    let mail = world.program_as(quiet_app(MAIL));
    opens(&mut world, &mail, "main", SIZE, 11);
    assert!(shows_at(&mut world, mail_at, 11));
    let notes = world.program_as(quiet_app(NOTES));
    opens(&mut world, &notes, "main", SIZE, 12);
    // It is behind the first, and seen beside it.
    let at = world.desktop.shell().windows.opened()[1].frame().loc;
    assert_eq!((at.x, at.y), notes_at);
    assert_eq!(world.desktop.titles_shown().len(), 2);
    removes(&file);
}

#[test]
fn turned_off_while_the_desktop_runs_the_file_has_nothing_of_them_and_the_person_still_does() {
    let (file, _) = left_behind("turned-off");
    let mut world = signs_in(&file, true);
    set(&mut world, FORGETS);
    assert_eq!(row(&mut world), (1, 3), "the desktops went at once");
    world.desktop.write_places();
    let text = std::fs::read_to_string(&file).unwrap();
    let kept: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((&kept["screens"], &kept["splits"]), (&json!([]), &json!([])), "{text}");
    let windows = kept["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 2);
    assert!(windows.iter().all(|window| window["desktop"] == 0), "{text}");
    let mut next = signs_in(&file, false);
    assert_eq!(row(&mut next), (0, 1));
    // Turned on again, what there is then is kept.
    set(&mut world, "{}");
    world.desktop.write_places();
    let mut next = signs_in(&file, true);
    assert_eq!(row(&mut next), (1, 3));
    assert_eq!(next.colour(500, 400), BACKGROUND);
    removes(&file);
}
