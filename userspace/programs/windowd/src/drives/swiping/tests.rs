// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A swipe in each order that the fingers, a slow desktopd and what ends it
//! can come in.

use super::*;

const SPREAD: SceneKind = SceneKind::Spread;
const OVERVIEW: SceneKind = SceneKind::Overview;

const AT: u64 = 1_000_000_000;

/// How far fingers have gone at the middle of the way, and at its end.
const HALF: f64 = 1.0;
const WHOLE: f64 = 1.68;

/// A desktop with windows, with nothing open and with motion.
fn found() -> Found {
    Found { takes: true, windows: true, screen: "s".to_owned(), ..Found::default() }
}

/// The first word of a swipe of `fingers` fingers `toward` a side.
fn begun(fingers: usize, toward: Toward, found: Found) -> (Swipes, Vec<Do>) {
    let mut swipes = Swipes::default();
    let done = swipes.moved((fingers, toward), SWIPE_BEGINS_AT, || found);
    (swipes, done)
}

/// Goes on to `share` of the way that arms one.
fn goes_on(swipes: &mut Swipes, share: f64) -> Vec<Do> {
    swipes.moved((3, Toward::Up), share, || panic!("it is settled"))
}

/// Three fingers up, whose Spread is there.
fn spreading() -> Swipes {
    let (mut swipes, done) = begun(3, Toward::Up, found());
    let asks = Do::Send { key: Key::Spread, answered: false };
    assert_eq!(done, [asks, Do::Follow(SPREAD, true, 0.0)]);
    swipes.meets();
    assert!(swipes.goes_on());
    swipes
}

#[test]
fn what_a_swipe_is_for_goes_by_the_fingers_and_by_what_is_open() {
    use Toward::{Down, Left, Right, Up};
    let view = |kind, comes| Goes::View { kind, comes, follows: true, met: false };
    let desk = |back, follows| Goes::Desk { screen: "s".to_owned(), back, follows };
    let open = |kind| Found { view: Some(kind), ..found() };
    let cleared = Found { cleared: true, ..found() };
    let cases = [
        ((3, Up), found(), view(SPREAD, true)),
        ((3, Up), cleared.clone(), Goes::Uncovers),
        ((3, Up), open(SPREAD), Goes::Nowhere),
        ((3, Up), open(OVERVIEW), view(SPREAD, true)),
        ((3, Down), found(), Goes::Clears),
        ((3, Down), cleared, Goes::Clears),
        ((3, Down), open(SPREAD), view(SPREAD, false)),
        ((3, Down), open(OVERVIEW), Goes::Nowhere),
        ((3, Left), found(), Goes::Windows { began: false }),
        ((3, Right), Found { switches: true, ..found() }, Goes::Nowhere),
        ((4, Up), found(), view(OVERVIEW, true)),
        ((4, Up), open(OVERVIEW), Goes::Nowhere),
        ((4, Down), open(OVERVIEW), view(OVERVIEW, false)),
        ((4, Down), found(), Goes::Nowhere),
        ((4, Left), found(), desk(false, true)),
        ((4, Right), found(), desk(true, true)),
        ((4, Right), Found { viewed: true, ..open(OVERVIEW) }, desk(true, false)),
        ((5, Up), found(), Goes::Nowhere),
    ];
    for ((fingers, toward), found, expected) in cases {
        let said = format!("{fingers} {toward:?} {found:?}");
        assert_eq!(goes(fingers, toward, found.clone()), expected, "{said}");
        // A window that has the pointer to itself keeps all of them, and
        // without desktopd they are as ever.
        let kept = Found { kept: true, ..found.clone() };
        assert_eq!(goes(fingers, toward, kept), Goes::Nowhere, "{said}");
        let alone = Found { takes: false, ..found };
        assert_eq!(goes(fingers, toward, alone), Goes::AsEver, "{said}");
    }
}

#[test]
fn half_of_the_way_is_where_the_touchpad_arms_a_swipe() {
    let ways = [(0.0, 0.0), (SWIPE_BEGINS_AT, 0.0), (HALF, 0.5), (WHOLE, 1.0), (9.0, 1.0)];
    for (share, at) in ways {
        assert!((on_its_way(share) - at).abs() < 1e-9, "{share}");
    }
    assert_eq!(on_its_way(f64::NAN), 0.0);
}

#[test]
fn a_view_follows_the_fingers_and_goes_on_past_half_of_the_way_or_with_a_flick() {
    let cases = [
        (1.1, 0.0, true),
        (0.9, 0.0, false),
        (0.5, FLICK, true),
        (0.5, FLICK / 2.0, false),
        (1.6, -FLICK / 2.0, true),
        (1.6, -FLICK, false),
    ];
    for (share, speed, on) in cases {
        let mut swipes = spreading();
        assert_eq!(goes_on(&mut swipes, HALF), [Do::Follow(SPREAD, true, 0.5)]);
        assert_eq!(swipes.follows(), Some((SPREAD, true, 0.5)));
        let done = swipes.ended(share, Some(speed), AT);
        assert_eq!(done, [Do::LetGo(SPREAD, on)], "{share} {speed}");
        assert!(swipes.goes().is_none() && swipes.follows().is_none());
        assert_eq!(swipes.ended(share, Some(speed), AT), [], "it ends once");
    }
}

#[test]
fn a_view_that_is_not_there_as_the_fingers_lift_comes_by_itself_or_is_taken_back() {
    let (mut swipes, _) = begun(3, Toward::Up, found());
    assert_eq!(swipes.ended(WHOLE, Some(0.0), AT), [Do::Await(Key::Spread)]);
    assert_eq!(swipes.late(AT), None);
    let (mut swipes, _) = begun(3, Toward::Up, found());
    assert_eq!(swipes.ended(0.4, Some(0.0), AT), []);
    assert_eq!(swipes.late(AT + 1), Some((SPREAD, true)));
    assert_eq!(swipes.late(AT + HUNG_NS), None, "not for ever");
    // It comes on one screen and then on the other.
    for _ in 0..2 {
        assert_eq!(swipes.takes_back(), [Do::LetGo(SPREAD, false)]);
    }
    // What the person asks for otherwise is theirs.
    swipes.asked_otherwise();
    assert_eq!((swipes.late(AT + 1), swipes.takes_back()), (None, Vec::new()));
    let (mut swipes, _) = begun(3, Toward::Up, found());
    swipes.ended(0.4, Some(0.0), AT);
    swipes.moved((3, Toward::Up), 0.4, found);
    assert_eq!(swipes.late(AT + 1), None, "the next swipe asks for it");
}

#[test]
fn a_view_that_goes_is_open_again_once_the_fingers_take_it_back() {
    let begins = || {
        let open = Found { view: Some(OVERVIEW), ..found() };
        let (swipes, done) = begun(4, Toward::Down, open);
        let closes = Do::Send { key: Key::Overview, answered: false };
        assert_eq!(done, [closes, Do::Follow(OVERVIEW, false, 0.0)]);
        assert_eq!(swipes.follows(), Some((OVERVIEW, false, 0.0)));
        swipes
    };
    let again = [Do::LetGo(OVERVIEW, false), Do::Send { key: Key::Overview, answered: false }];
    let mut swipes = begins();
    swipes.meets();
    assert_eq!(swipes.ended(0.5, Some(0.0), AT), again);
    assert_eq!(swipes.late(AT), None);
    // Before its windows set off: as they do, and once.
    let mut swipes = begins();
    assert_eq!(swipes.ended(0.5, Some(0.0), AT), []);
    assert_eq!(swipes.late(AT), Some((OVERVIEW, false)));
    assert_eq!(swipes.takes_back(), again);
    assert_eq!(swipes.takes_back(), []);
    // Finished, it goes on by itself.
    assert_eq!(begins().ended(WHOLE, Some(0.0), AT), []);
    let mut swipes = begins();
    swipes.meets();
    assert_eq!(swipes.ended(WHOLE, Some(0.0), AT), [Do::LetGo(OVERVIEW, true)]);
}

#[test]
fn where_nothing_moves_the_act_comes_at_the_end_alone() {
    let still = Found { still: true, ..found() };
    let empty = Found { windows: false, ..found() };
    let asks = |key| vec![Do::Send { key, answered: true }];
    let cases = [
        ((3, Toward::Up), still.clone(), asks(Key::Spread)),
        ((3, Toward::Up), empty, asks(Key::Spread)),
        ((4, Toward::Up), still.clone(), asks(Key::Overview)),
        ((4, Toward::Left), still, vec![Do::StepDesk { back: false }]),
    ];
    for ((fingers, toward), found, expected) in cases {
        let (mut swipes, done) = begun(fingers, toward, found.clone());
        assert_eq!((done, goes_on(&mut swipes, HALF)), (Vec::new(), Vec::new()));
        assert_eq!(swipes.ended(WHOLE, Some(0.0), AT), expected);
        let (mut swipes, _) = begun(fingers, toward, found);
        assert_eq!((swipes.ended(0.5, Some(0.0), AT), swipes.late(AT)), (Vec::new(), None));
    }
}

#[test]
fn down_clears_and_up_uncovers_at_the_end_and_neither_does_when_taken_back() {
    let cleared = Found { cleared: true, ..found() };
    for (toward, found, act) in
        [(Toward::Down, found(), Do::Clear), (Toward::Up, cleared, Do::Uncover)]
    {
        let (mut swipes, done) = begun(3, toward, found.clone());
        assert_eq!((done, goes_on(&mut swipes, WHOLE)), (Vec::new(), Vec::new()));
        assert_eq!(swipes.ended(WHOLE, Some(0.0), AT), [act]);
        let (mut swipes, _) = begun(3, toward, found);
        assert_eq!(swipes.ended(WHOLE, None, AT), [], "more fingers landed");
    }
}

#[test]
fn the_desktops_follow_to_the_side_the_fingers_go() {
    for (toward, side) in [(Toward::Left, 1.0), (Toward::Right, -1.0)] {
        let (mut swipes, _) = begun(4, toward, found());
        let follows = |at: f64| vec![Do::FollowDesks("s".to_owned(), at)];
        assert_eq!(goes_on(&mut swipes, HALF), follows(0.5 * side));
        // Back past where they began they are in their place.
        assert_eq!(goes_on(&mut swipes, -3.0), follows(0.0 * side));
        let done = swipes.ended(WHOLE, Some(0.0), AT);
        assert_eq!(done, [Do::LetGoOfDesks("s".to_owned(), true)]);
    }
}

#[test]
fn a_swipe_that_is_stopped_goes_back_and_does_nothing_more_until_the_fingers_lift() {
    let (mut desks, _) = begun(4, Toward::Left, found());
    assert_eq!(goes_on(&mut desks, WHOLE).len(), 1);
    assert_eq!(desks.stop(AT), [Do::LetGoOfDesks("s".to_owned(), false)]);
    let mut view = spreading();
    assert_eq!(view.stop(AT), [Do::LetGo(SPREAD, false)]);
    let (mut windows, _) = begun(3, Toward::Left, found());
    windows.chose();
    assert_eq!(windows.goes(), Some(&Goes::Windows { began: true }));
    assert_eq!(windows.stop(AT), []);
    for mut swipes in [desks, view, windows] {
        assert!(!swipes.goes_on());
        assert_eq!((swipes.stop(AT), goes_on(&mut swipes, WHOLE)), (Vec::new(), Vec::new()));
        assert_eq!(swipes.goes(), Some(&Goes::Nowhere));
        assert_eq!(swipes.ended(WHOLE, Some(FLICK), AT), []);
        assert_eq!(swipes.goes(), None);
    }
    // Fingers that nobody knows of any more begin anew.
    let mut swipes = spreading();
    assert_eq!(swipes.forget(AT), [Do::LetGo(SPREAD, false)]);
    assert_eq!(swipes.goes(), None);
}
