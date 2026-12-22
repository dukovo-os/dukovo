// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The check of the screens by eye, screen-check(8) itself, on the
//! desktop (ADR 0890): each screen shows the check's pictures pixel
//! for pixel, at a scale of its own too, the keys walk through them,
//! and the check ends in a line for each screen.

use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use display::loan::reader::Speech;
use input::abi::{KEY_1, KEY_4, KEY_BACKSPACE, KEY_ENTER, KEY_ESC, KEY_N, KEY_SPACE, KEY_Y};
use screen_check::desktop::Desktop as Checker;
use screen_check::page::{self, Screen};
use screen_check::pictures::Picture;
use screen_check::walk::Step;

use super::seeing::set;
use super::{PATIENCE, PERSON, World};
use crate::clients::{Kind, Serves, Who};

/// screen-check on the desktop of `world`, checking the screens
/// `named` or all of them: the lines it gives, and how it ended.
fn checking(world: &mut World, named: &[&str]) -> (Receiver<String>, Receiver<Result<(), String>>) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    world.desktop.take_in(ours, Who { user: PERSON, process: 0, kind: Kind::Own }).unwrap();
    let named: Vec<String> = named.iter().map(|name| (*name).to_owned()).collect();
    let (line, lines) = mpsc::channel();
    let (end, ended) = mpsc::channel();
    std::thread::spawn(move || {
        let checked = Checker::on(theirs).and_then(|mut desktop| {
            // The test that started the check may have failed meanwhile.
            screen_check::check(&mut desktop, &named, |said| drop(line.send(said)))
        });
        let _ = end.send(checked);
    });
    (lines, ended)
}

/// Turns the desktop until the screen at place `at` shows `step` of
/// the check of `screen`, pixel for pixel.
fn shows(world: &mut World, at: usize, step: Step, screen: &Screen, notice: Option<&str>) {
    let wanted = page::pixels(step, screen, notice);
    let until = Instant::now() + PATIENCE;
    loop {
        world.turn();
        let (width, pixels) = world.shows(at);
        assert_eq!(width, screen.size.0);
        // The fourth byte of a pixel is not shown.
        let same = pixels.len() == wanted.len()
            && pixels
                .as_chunks::<4>()
                .0
                .iter()
                .zip(wanted.as_chunks::<4>().0)
                .all(|(shown, wanted)| shown[..3] == wanted[..3]);
        if same {
            return;
        }
        assert!(Instant::now() < until, "the screen {} never showed {step:?}", screen.name);
    }
}

/// Turns the desktop until `from` gives something.
fn given<T>(world: &mut World, from: &Receiver<T>) -> T {
    let until = Instant::now() + PATIENCE;
    loop {
        if let Ok(given) = from.try_recv() {
            return given;
        }
        world.turn();
        assert!(Instant::now() < until, "the check gave nothing");
    }
}

/// Walks from the first page of the check of `screen`, at place `at`,
/// through every picture to the question.
fn through_the_pictures(world: &mut World, at: usize, screen: &Screen) {
    shows(world, at, Step::Start, screen, None);
    for picture in Picture::ALL {
        world.tap(KEY_SPACE);
        shows(world, at, Step::Shows(picture), screen, None);
    }
    world.tap(KEY_ENTER);
    shows(world, at, Step::Asks, screen, None);
}

#[test]
fn each_screen_is_filled_pixel_for_pixel_and_its_answer_is_given() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let (lines, ended) = checking(&mut world, &[]);
    let first = Screen { name: "virtio0/0".to_owned(), size: (1024, 768), place: (1, 2) };
    through_the_pictures(&mut world, 0, &first);
    // Backspace goes back to the last picture, and on again.
    world.tap(KEY_BACKSPACE);
    shows(&mut world, 0, Step::Shows(Picture::Bars), &first, None);
    world.tap(KEY_SPACE);
    shows(&mut world, 0, Step::Asks, &first, None);
    world.tap(KEY_Y);
    assert_eq!(given(&mut world, &lines), "screen virtio0/0 1024x768 whole");

    // The second screen's window has the keyboard as it shows.
    let second = Screen { name: "virtio0/1".to_owned(), size: (800, 600), place: (2, 2) };
    through_the_pictures(&mut world, 1, &second);
    world.tap(KEY_N);
    shows(&mut world, 1, Step::Which([false; 4]), &second, None);
    world.tap(KEY_ENTER);
    let first_mark = Some("Mark what you saw first, with 1 to 4.");
    shows(&mut world, 1, Step::Which([false; 4]), &second, first_mark);
    world.tap(KEY_4);
    let marked = Some("A picture cut off at an edge: marked");
    shows(&mut world, 1, Step::Which([false, false, false, true]), &second, marked);
    world.tap(KEY_1);
    world.tap(KEY_ENTER);
    assert_eq!(given(&mut world, &lines), "screen virtio0/1 800x600 flawed dots,cut");
    assert_eq!(given(&mut world, &ended), Ok(()));
}

#[test]
fn a_screen_with_a_scale_shows_the_pictures_in_its_own_pixels() {
    let mut world = World::one_screen();
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 1.5}}}"#);
    let (lines, ended) = checking(&mut world, &["virtio0/0"]);
    let screen = Screen { name: "virtio0/0".to_owned(), size: (1024, 768), place: (1, 1) };
    shows(&mut world, 0, Step::Start, &screen, None);
    for picture in Picture::ALL {
        world.tap(KEY_SPACE);
        // The grid's lines are one pixel of the screen wide, and its
        // edge is the screen's.
        shows(&mut world, 0, Step::Shows(picture), &screen, None);
    }
    // Esc ends the check where it is.
    world.tap(KEY_ESC);
    assert_eq!(given(&mut world, &lines), "screen virtio0/0 1024x768 left");
    assert_eq!(given(&mut world, &ended), Ok(()));
}

#[test]
fn a_screen_that_is_not_there_ends_the_check_with_its_name() {
    let mut world = World::one_screen();
    let (_lines, ended) = checking(&mut world, &["HDMI-A-9"]);
    assert_eq!(
        given(&mut world, &ended),
        Err("no screen is called HDMI-A-9: there is virtio0/0".to_owned())
    );
}

/// Turns the desktop until its reader was given `wanted` to say, and
/// returns the words it was given up to then.
fn heard(world: &mut World, wanted: &str) -> Vec<String> {
    let mut words = Vec::new();
    let until = Instant::now() + PATIENCE;
    while words.last().map(String::as_str) != Some(wanted) {
        world.turn();
        let (speech, _) = world.desktop.read_out();
        words.extend(speech.into_iter().filter_map(|speech| match speech {
            Speech::Now(words) | Speech::Say(words) => Some(words),
            _ => None,
        }));
        assert!(Instant::now() < until, "the reader said {words:?} and never {wanted:?}");
    }
    words
}

#[test]
fn the_reader_says_each_picture_by_its_name_and_reads_the_questions() {
    let mut world = World::one_screen();
    // desktop-reader(8) itself, as windowd takes in the one it started.
    let (ours, theirs) = UnixStream::pair().unwrap();
    let who = Who { user: PERSON, process: 0, kind: Kind::Own };
    world.desktop.take_in_started(ours, who, Serves::Reader).unwrap();
    std::thread::spawn(move || desktop_reader::read_desktop(theirs));
    assert_eq!(heard(&mut world, "Desktop"), ["Desktop"]);
    let (lines, ended) = checking(&mut world, &[]);
    let screen = Screen { name: "virtio0/0".to_owned(), size: (1024, 768), place: (1, 1) };
    // The window is named as it takes the keyboard, and then its
    // first page is read.
    let start = page::said(Step::Start, &screen);
    assert_eq!(heard(&mut world, &start), ["Screen check, window".to_owned(), start.clone()]);
    // The picture that shows is named, and nothing else is said.
    world.tap(KEY_SPACE);
    let red = "Red. The whole screen should be red.";
    assert_eq!(heard(&mut world, red), [red]);
    for picture in &Picture::ALL[1..] {
        world.tap(KEY_SPACE);
        heard(&mut world, &page::said(Step::Shows(*picture), &screen));
    }
    world.tap(KEY_SPACE);
    let asks = page::said(Step::Asks, &screen);
    assert_eq!(heard(&mut world, &asks), std::slice::from_ref(&asks));
    world.tap(KEY_N);
    heard(&mut world, &page::said(Step::Which([false; 4]), &screen));
    // What a number marked is said, and not the whole page again.
    world.tap(KEY_1);
    let marked = "Dots that stay dark or lit: marked";
    assert_eq!(heard(&mut world, marked), [marked]);
    world.tap(KEY_ENTER);
    assert_eq!(given(&mut world, &lines), "screen virtio0/0 1024x768 flawed dots");
    assert_eq!(given(&mut world, &ended), Ok(()));
}
