// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where windows are on their way, with letters for windows.

use super::*;

const MS: u64 = 1_000_000;
/// The first frame of a way, and frames so many milliseconds into it.
const START: u64 = 1_000 * MS;

/// A frame that shows a way `ms` milliseconds in, whose first frame was the
/// one at [`START`]: that one shows eight already.
const fn into(ms: u64) -> u64 {
    START + (ms - 8) * MS
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// The window `window` with its frame at `frame`, showing there.
fn shown(window: char, frame: Rectangle<i32, Logical>) -> Own<char> {
    Own { window, frame, shows: Some(Pose::whole(frame)) }
}

/// Two windows that show, `a` and `b`, and one that is minimized, `m`.
fn windows() -> Vec<Own<char>> {
    let minimized = rect(10, 10, 200, 100);
    vec![
        shown('a', rect(0, 0, 400, 200)),
        shown('b', rect(300, 300, 200, 200)),
        Own { window: 'm', frame: minimized, shows: None },
    ]
}

fn target(window: char, within: Rectangle<i32, Logical>) -> Target<char> {
    Target { window, within, strength: 1.0 }
}

/// A view with those `targets` over a ground of which a third shows.
fn asked(targets: Vec<Target<char>>) -> Asked<char> {
    Asked { targets, front: None, ground: 0.25 }
}

/// Motions of 200 ms.
fn way() -> Way {
    Way::new(200 * MS, false)
}

/// Scenes with a view of `a` and `b` on the screen `s`, that has not begun.
fn opened() -> Scenes<char> {
    let mut scenes = Scenes::default();
    scenes.commit("s", &asked(both()), way(), &windows());
    scenes
}

/// Where that view has the two.
fn both() -> Vec<Target<char>> {
    vec![target('a', rect(500, 0, 100, 100)), target('b', rect(700, 0, 100, 100))]
}

fn pose(scenes: &Scenes<char>, window: char) -> Option<Pose> {
    let own = windows().into_iter().find(|own| own.window == window).unwrap();
    scenes.pose("s", &own)
}

fn told(scenes: &mut Scenes<char>) -> Vec<Told> {
    scenes
        .take_told()
        .into_iter()
        .map(|(screen, told)| {
            assert_eq!(screen, "s");
            told
        })
        .collect()
}

#[test]
fn windows_go_from_their_places_to_their_targets_and_the_view_says_it_arrived() {
    let mut scenes = opened();
    assert!(scenes.lives("s") && scenes.moves("s"));
    assert_eq!(pose(&scenes, 'a'), Some(Pose::whole(rect(0, 0, 400, 200))));
    assert!(scenes.step(START));
    assert!(scenes.step(into(100)));
    // Half of the time is seven eighths of the way, and 400 by 200 fits into
    // 100 by 100 as 100 by 50.
    let half = pose(&scenes, 'a').unwrap();
    assert!((half.place.loc.x - 437.5).abs() < 1e-6, "{half:?}");
    assert!((half.place.size.w - 137.5).abs() < 1e-6, "{half:?}");
    assert!((scenes.ground("s") - 0.34375).abs() < 1e-6, "{}", scenes.ground("s"));
    assert_eq!(told(&mut scenes), []);
    assert!(!scenes.step(into(200)));
    assert_eq!(pose(&scenes, 'a').unwrap().place, rect(500, 25, 100, 50).to_f64());
    assert_eq!(pose(&scenes, 'b').unwrap().place, rect(700, 0, 100, 100).to_f64());
    assert_eq!((scenes.ground("s"), scenes.others("s")), (0.25, 0.0));
    assert_eq!(told(&mut scenes), [Told::Arrived]);
    // It lives on, and nothing more is due or told.
    assert!(!scenes.step(into(900)));
    assert!(scenes.lives("s") && !scenes.moves("s"));
    assert_eq!(told(&mut scenes), []);
}

#[test]
fn leaving_ends_in_the_windows_own_places_and_the_view_is_over() {
    let mut scenes = opened();
    scenes.step(START);
    scenes.step(into(200));
    told(&mut scenes);
    scenes.leave("s", way(), &windows());
    assert!(scenes.step(START + 1000 * MS));
    assert!(scenes.lives("s"));
    assert!(!scenes.step(START + 1192 * MS));
    assert!(!scenes.lives("s"));
    assert_eq!(told(&mut scenes), [Told::Left]);
    assert_eq!((scenes.ground("s"), scenes.others("s")), (1.0, 1.0));
    // Leaving where there is no view is answered too.
    scenes.leave("s", way(), &windows());
    assert_eq!(told(&mut scenes), [Told::Left]);
}

#[test]
fn a_commit_starts_from_where_everything_is() {
    let mut scenes = opened();
    scenes.step(START);
    scenes.step(into(100));
    let (a, ground) = (pose(&scenes, 'a'), scenes.ground("s"));
    let elsewhere = vec![target('a', rect(0, 500, 100, 100)), target('b', rect(0, 0, 9, 9))];
    scenes.commit("s", &asked(elsewhere), way(), &windows());
    assert_eq!((pose(&scenes, 'a'), scenes.ground("s")), (a, ground));
    // So does leaving in the middle of it.
    scenes.step(START + 1000 * MS);
    scenes.step(START + 1050 * MS);
    let a = pose(&scenes, 'a');
    scenes.leave("s", way(), &windows());
    assert_eq!(pose(&scenes, 'a'), a);
    // Neither of the ways that were cut short is told of.
    assert_eq!(told(&mut scenes), []);
}

#[test]
fn a_window_without_a_target_fades_out_where_it_is() {
    let mut scenes = Scenes::default();
    let targets = vec![target('a', rect(500, 0, 100, 100))];
    scenes.commit("s", &asked(targets), way(), &windows());
    scenes.step(START);
    scenes.step(into(100));
    let b = pose(&scenes, 'b').unwrap();
    assert_eq!(b.place, rect(300, 300, 200, 200).to_f64());
    assert!((b.strength - 0.125).abs() < 1e-6, "{b:?}");
    scenes.step(into(200));
    assert_eq!(pose(&scenes, 'b'), None);
}

#[test]
fn a_window_that_did_not_show_fades_in_at_its_target_and_out_as_the_view_goes() {
    let mut scenes = Scenes::default();
    let place = rect(500, 0, 200, 100);
    let whole = Pose { place: place.to_f64(), strength: 1.0 };
    scenes.commit("s", &asked(vec![target('m', place)]), way(), &windows());
    assert_eq!(pose(&scenes, 'm'), None);
    scenes.step(START);
    scenes.step(into(100));
    let half = pose(&scenes, 'm').unwrap();
    assert_eq!(half.place, whole.place);
    assert!((half.strength - 0.875).abs() < 1e-6);
    scenes.step(into(200));
    assert_eq!(pose(&scenes, 'm'), Some(whole));
    scenes.leave("s", way(), &windows());
    scenes.step(START + 1000 * MS);
    scenes.step(START + 1092 * MS);
    assert!((pose(&scenes, 'm').unwrap().strength - 0.125).abs() < 1e-6);
    // A window that opened since fades in at its own place.
    let new = shown('n', rect(1, 2, 30, 40));
    let half = scenes.pose("s", &new).unwrap();
    assert_eq!(half.place, new.frame.to_f64());
    assert!((half.strength - 0.875).abs() < 1e-6);
}

#[test]
fn a_window_that_opens_under_a_view_does_not_show_before_it_has_a_target() {
    let mut scenes = opened();
    scenes.step(START);
    scenes.step(into(200));
    let new = shown('n', rect(1, 2, 30, 40));
    assert_eq!(scenes.pose("s", &new), None);
}

#[test]
fn the_window_in_front_is_so_for_as_long_as_each_commit_says() {
    let mut scenes = opened();
    assert_eq!(scenes.front("s"), None);
    let front = Asked { front: Some('b'), ..asked(vec![target('b', rect(0, 0, 9, 9))]) };
    scenes.commit("s", &front, way(), &windows());
    assert_eq!(scenes.front("s"), Some(&'b'));
    scenes.commit("s", &asked(Vec::new()), way(), &windows());
    assert_eq!(scenes.front("s"), None);
}

#[test]
fn where_nothing_moves_the_windows_are_at_their_targets_with_the_first_frame() {
    let mut scenes = Scenes::default();
    let targets = vec![target('a', rect(500, 0, 100, 100))];
    let still = Way::new(200 * MS, true);
    scenes.commit("s", &asked(targets), still, &windows());
    // Until then the picture of how it was is taken.
    assert!(scenes.way("s").is_some_and(Way::waits_for_picture));
    assert_eq!(pose(&scenes, 'a'), Some(Pose::whole(rect(0, 0, 400, 200))));
    assert!(scenes.step(START));
    assert_eq!(pose(&scenes, 'a').unwrap().place, rect(500, 25, 100, 50).to_f64());
    assert_eq!((pose(&scenes, 'b'), scenes.ground("s")), (None, 0.25));
    assert_eq!(told(&mut scenes), []);
    assert!(!scenes.step(into(100)));
    assert_eq!(told(&mut scenes), [Told::Arrived]);
}

#[test]
fn fingers_have_the_windows_where_they_are_and_let_them_go_on() {
    let mut scenes = opened();
    scenes.follow("s", 0.5);
    // No clock moves them, and nothing is due.
    assert!(!scenes.step(START) && !scenes.step(START + 9000 * MS));
    let held = pose(&scenes, 'a').unwrap();
    assert_eq!(held.place.loc, (250.0, 12.5).into());
    scenes.let_go("s", true, &windows());
    assert_eq!(pose(&scenes, 'a'), Some(held));
    // Half of the time is left.
    let from = START + 9000 * MS;
    assert!(scenes.step(from) && scenes.step(from + 91 * MS));
    assert!(!scenes.step(from + 92 * MS));
    assert_eq!(told(&mut scenes), [Told::Arrived]);
}

#[test]
fn fingers_that_go_back_from_the_opening_take_the_view_back() {
    // Whether desktopd changed it on its way or not.
    for changed in [false, true] {
        let mut scenes = opened();
        scenes.follow("s", 0.25);
        scenes.step(START);
        if changed {
            scenes.commit("s", &asked(both()), way(), &windows());
            scenes.follow("s", 0.25);
        }
        assert!(scenes.is_open("s") && !scenes.is_taken_back("s"));
        scenes.let_go("s", false, &windows());
        assert!(!scenes.is_open("s") && scenes.is_taken_back("s"));
        scenes.step(START);
        assert!(!scenes.step(START + 42 * MS));
        assert!(!scenes.lives("s"));
        assert_eq!(told(&mut scenes), [Told::TakenBack], "{changed}");
    }
}

#[test]
fn fingers_that_go_back_from_leaving_have_the_view_again() {
    let mut scenes = opened();
    scenes.step(START);
    scenes.step(into(200));
    told(&mut scenes);
    let there = pose(&scenes, 'a');
    scenes.leave("s", way(), &windows());
    scenes.follow("s", 0.5);
    scenes.step(into(300));
    assert_ne!(pose(&scenes, 'a'), there);
    scenes.let_go("s", false, &windows());
    scenes.step(into(300));
    scenes.step(into(400));
    assert_eq!((pose(&scenes, 'a'), scenes.ground("s")), (there, 0.25));
    assert_eq!(told(&mut scenes), [Told::Arrived]);
    assert!(scenes.lives("s"));
}

#[test]
fn fingers_have_no_hold_on_a_view_that_rests_or_on_none() {
    let mut scenes = opened();
    scenes.follow("other", 0.5);
    scenes.let_go("s", false, &windows());
    scenes.step(START);
    scenes.step(into(200));
    let there = pose(&scenes, 'a');
    scenes.follow("s", 0.5);
    scenes.let_go("s", false, &windows());
    assert!(!scenes.step(into(300)));
    assert_eq!(pose(&scenes, 'a'), there);
    assert!(!scenes.lives("other"));
}

#[test]
fn a_view_that_is_ended_tells_nothing_more() {
    let mut scenes = opened();
    scenes.step(START);
    scenes.step(into(200));
    scenes.end("s");
    assert!(!scenes.any());
    assert_eq!(told(&mut scenes), []);
    assert_eq!((scenes.ground("s"), scenes.others("s")), (1.0, 1.0));
}
