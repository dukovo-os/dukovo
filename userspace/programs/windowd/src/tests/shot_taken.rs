// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small picture of the one that was taken last (ADR 1317): how long it
//! stands, when its file is asked for, and that no end of desktopd's keeps the
//! file from the disk.

use std::path::PathBuf;
use std::sync::Arc;

use input::abi::{BTN_LEFT, KEY_A, KEY_ENTER, KEY_LEFTMETA, KEY_SYSRQ};
use window_protocols::client::ShotsTold;
use window_protocols::shell::SHOT_TAKEN;
use window_test::Client;

use super::World;
use super::moving::pass;
use super::shot_bar::{Bar, ON_BAR};
use crate::screen_picture::saving::{Heard, Made};
use crate::settings::{Looks, Settings};

/// Less than it stands, and what is more than the rest of that, in
/// milliseconds: what the desktop does between takes some, too.
const BEFORE: u64 = 3_500;
const AFTER: u64 = 1_600;

/// The thread that saves has encoded the picture `number`.
fn made(world: &mut World, number: u32) {
    let made = Made {
        number,
        size: (40, 30),
        png: Arc::new(b"whole".to_vec()),
        small: Arc::new(b"small".to_vec()),
        path: PathBuf::from("/home/pictures/one.png"),
    };
    let now = world.now();
    world.desktop.picture_heard(now, Heard::Made(made));
}

/// A desktop whose desktopd shows the picture 1 small.
fn standing() -> Bar {
    let mut bar = Bar::new();
    made(&mut bar.world, 1);
    let [ShotsTold::Taken(taken)] = &told(&mut bar)[..] else { panic!("it is not shown") };
    assert_eq!((taken.number, taken.size), (1, (40, 30)));
    assert_eq!((&**taken.small, &**taken.png), (&b"small"[..], &b"whole"[..]));
    assert_eq!(taken.path, "/home/pictures/one.png");
    bar.shows_named(SHOT_TAKEN);
    bar
}

fn told(bar: &mut Bar) -> Vec<ShotsTold> {
    bar.desktopd.told(&mut bar.world);
    bar.shots.told()
}

fn writes(bar: &mut Bar) -> Vec<u32> {
    bar.world.desktop.take_pictures_to_write()
}

#[test]
fn it_stands_for_five_seconds_and_its_file_is_written_as_it_goes() {
    let mut bar = standing();
    pass(&mut bar.world, BEFORE);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![], vec![]));
    pass(&mut bar.world, AFTER);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![1], vec![ShotsTold::PutAway(1)]));
    pass(&mut bar.world, BEFORE);
    assert!(writes(&mut bar).is_empty(), "once");
    let path = PathBuf::from("/home/pictures/two.png");
    bar.world.desktop.picture_heard(0, Heard::Written(1, Some(path)));
    bar.world.desktop.picture_heard(0, Heard::Written(2, None));
    let path = Some("/home/pictures/two.png".to_owned());
    assert_eq!(told(&mut bar), [ShotsTold::Saved(1, path), ShotsTold::Saved(2, None)]);
}

#[test]
fn it_stands_longer_for_who_set_that_and_for_who_hears_the_desktop() {
    let look = Looks { longer: true, ..Looks::default() };
    let mut bar = Bar::new();
    bar.world.desktop.set(&Settings { look, ..Settings::default() }).unwrap();
    made(&mut bar.world, 1);
    told(&mut bar);
    pass(&mut bar.world, BEFORE + 2 * AFTER);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![], vec![]));

    let mut bar = Bar::new();
    let reader = bar.world.reads();
    made(&mut bar.world, 1);
    told(&mut bar);
    let says = bar.world.own_words(&reader);
    assert_eq!(says, ["Super+A goes to the small picture"]);
    // A sentence before that one is still being said when five seconds are over.
    for _ in 0..4 {
        pass(&mut bar.world, BEFORE);
        assert_eq!((writes(&mut bar), told(&mut bar)), (vec![], vec![]));
    }
    pass(&mut bar.world, 2 * BEFORE);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![1], vec![ShotsTold::PutAway(1)]));
}

#[test]
fn it_stays_while_the_pointer_is_on_it_but_not_for_ever() {
    let mut bar = standing();
    bar.world.point(ON_BAR.0, ON_BAR.1);
    pass(&mut bar.world, BEFORE + 2 * AFTER);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![], vec![]));
    bar.world.point(5, 5);
    pass(&mut bar.world, 1_600);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![1], vec![ShotsTold::PutAway(1)]));

    made(&mut bar.world, 2);
    told(&mut bar);
    bar.world.point(ON_BAR.0, ON_BAR.1);
    bar.world.kernel.borrow_mut().now += 118_000_000_000;
    pass(&mut bar.world, 100);
    assert!(writes(&mut bar).is_empty(), "it is in use still");
    pass(&mut bar.world, 2_500);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![2], vec![ShotsTold::PutAway(2)]));
}

#[test]
fn super_a_puts_the_keys_on_it_and_back_and_it_stays_while_it_has_them() {
    let mut bar = standing();
    bar.world.chord(KEY_LEFTMETA, KEY_A);
    assert_eq!(bar.asks(Client::keyboard_on_panel), Some(0));
    pass(&mut bar.world, BEFORE + 2 * AFTER);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![], vec![]));
    bar.world.chord(KEY_LEFTMETA, KEY_A);
    assert_eq!(bar.asks(Client::keyboard_on_panel), None);
    pass(&mut bar.world, AFTER);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![1], vec![ShotsTold::PutAway(1)]));
}

#[test]
fn what_the_person_does_with_it_has_the_file_written_at_once_and_only_once() {
    let mut bar = standing();
    let serial = bar.pressed();
    for (number, wrong) in [(1, serial.wrapping_add(1000)), (1, 0)] {
        bar.shots.save(number, wrong).unwrap();
        told(&mut bar);
        assert!(writes(&mut bar).is_empty(), "without a press of the person's");
    }
    bar.shots.save(1, serial).unwrap();
    told(&mut bar);
    assert_eq!(writes(&mut bar), [1]);
    bar.world.point(5, 5);
    pass(&mut bar.world, BEFORE + AFTER);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![], vec![ShotsTold::PutAway(1)]));
    // One that is gone has no file to wait for any more.
    let serial = bar.pressed();
    bar.shots.save(1, serial).unwrap();
    told(&mut bar);
    assert!(writes(&mut bar).is_empty());
}

#[test]
fn a_drag_of_it_has_the_file_written_and_goes_on_past_its_time() {
    let mut bar = standing();
    bar.world.point(ON_BAR.0, ON_BAR.1);
    bar.world.button(BTN_LEFT, true);
    told(&mut bar);
    assert!(writes(&mut bar).is_empty(), "a press alone is none");
    bar.asks(|client| client.drag_panel(0, &["image/png"], "whole"));
    told(&mut bar);
    assert_eq!(writes(&mut bar), [1]);
    // Its surface is what the drag began on, and ends it when it goes.
    bar.world.point(5, 5);
    pass(&mut bar.world, BEFORE + 2 * AFTER);
    assert_eq!(told(&mut bar), []);
    bar.world.button(BTN_LEFT, false);
    pass(&mut bar.world, AFTER);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![], vec![ShotsTold::PutAway(1)]));
}

#[test]
fn a_desktopd_that_ends_costs_no_picture() {
    let mut bar = standing();
    let Bar { mut world, desktopd, shots, .. } = {
        pass(&mut bar.world, 100);
        bar
    };
    drop((shots, desktopd.shell, desktopd.windows, desktopd.keys));
    desktopd.program.ends(&mut world);
    pass(&mut world, BEFORE + AFTER);
    assert_eq!(world.desktop.take_pictures_to_write(), [1]);
    // Without one there is nobody to show the next.
    made(&mut world, 2);
    assert_eq!(world.desktop.take_pictures_to_write(), [2]);
}

#[test]
fn while_the_session_is_locked_a_picture_is_written_at_once() {
    let mut bar = Bar::new();
    let now = bar.world.now();
    bar.world.desktop.lock(true, now);
    made(&mut bar.world, 1);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![1], vec![]));
}

#[test]
fn a_session_that_locks_has_the_file_of_the_one_that_stands_written() {
    let mut bar = standing();
    let now = bar.world.now();
    bar.world.desktop.lock(true, now);
    assert_eq!(writes(&mut bar), [1]);
    pass(&mut bar.world, BEFORE + AFTER);
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![], vec![ShotsTold::PutAway(1)]));
}

#[test]
fn the_next_one_takes_its_place_and_neither_is_in_a_picture() {
    let mut bar = standing();
    bar.world.tap(KEY_SYSRQ);
    bar.world.tap(KEY_ENTER);
    let taken = bar.world.picture().pixels;
    let (x, y) = (ON_BAR.0 as u32, ON_BAR.1 as u32);
    let seen = super::screen_pictures::at(&taken, (x, y)).0;
    assert_eq!(seen, crate::screens::BACKGROUND);
    told(&mut bar);
    made(&mut bar.world, 2);
    assert_eq!(told(&mut bar).len(), 1);
    pass(&mut bar.world, BEFORE + AFTER);
    // The thread wrote the first before it had the second.
    assert_eq!((writes(&mut bar), told(&mut bar)), (vec![2], vec![ShotsTold::PutAway(2)]));
}
