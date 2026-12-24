// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A held switch in each order that a hand, a slow desktopd and what ends it
//! can come in.

use input::abi::{KEY_A, KEY_DOWN};

use super::*;

const MS: u64 = 1_000_000;

/// When the first press is.
const AT: u64 = 1_000 * MS;

const KEY: Key = Key::Switch;

/// Alt+Tab over the windows `a` to `d`, in the first of which the person
/// works.
fn pressed(steps: i32) -> Switch<char> {
    let mut switch = Switch::default();
    switch.begin((KEY, By::Alt), (vec!['a', 'b', 'c', 'd'], Some(0)), steps, AT);
    switch
}

/// One whose panel was asked for after its time.
fn asked() -> Switch<char> {
    let mut switch = pressed(1);
    assert_eq!(switch.tick(AT + SHOWS_AFTER_NS), [Do::Hold(KEY, 1)]);
    assert!(switch.waits_for_panel() && switch.is_for_panel());
    switch
}

/// One whose panel has the keyboard.
fn shown() -> Switch<char> {
    let mut switch = asked();
    assert_eq!(switch.shows(), []);
    assert!(!switch.waits_for_panel() && switch.is_for_panel());
    switch
}

#[test]
fn a_quick_switch_shows_the_chosen_window_and_asks_for_no_panel() {
    for (steps, chosen) in [(1, 'b'), (-1, 'd')] {
        let mut switch = pressed(steps);
        assert_eq!(switch.chosen(), Some(&chosen));
        assert_eq!(switch.tick(AT + SHOWS_AFTER_NS - 1), []);
        assert_eq!(switch.let_go(), [Do::Show(chosen)]);
        assert!(!switch.is_held() && switch.due().is_none());
        assert_eq!(switch.let_go(), [], "it is done once");
    }
}

#[test]
fn the_panel_is_asked_for_after_its_time_or_at_the_next_tab_with_both_steps_made() {
    let mut switch = pressed(1);
    assert_eq!(switch.due(), Some(AT + SHOWS_AFTER_NS));
    assert_eq!(switch.key(KEY_TAB, false, AT + 40 * MS), (false, vec![Do::Hold(KEY, 2)]));
    assert_eq!(switch.tick(AT + SHOWS_AFTER_NS), [], "it is asked for once");
    let mut switch = pressed(-1);
    assert_eq!(switch.key(KEY_TAB, true, AT), (false, vec![Do::Hold(KEY, -2)]));
    assert_eq!(switch.chosen(), Some(&'c'));
    let mut switch = asked();
    assert_eq!(switch.ask(AT + SHOWS_AFTER_NS), []);
}

#[test]
fn another_key_asks_for_the_panel_which_has_the_key_and_makes_its_step_itself() {
    let mut switch = pressed(1);
    assert_eq!(switch.key(KEY_RIGHT, false, AT), (true, vec![Do::Hold(KEY, 1)]));
    assert_eq!(switch.chosen(), Some(&'c'));
    assert_eq!(switch.shows(), [], "the panel has the key and needs no word");
    let mut switch = pressed(1);
    assert_eq!(switch.key(KEY_A, false, AT), (true, vec![Do::Hold(KEY, 1)]));
    assert_eq!(switch.chosen(), Some(&'b'));
}

#[test]
fn let_go_before_the_panel_is_there_it_shows_what_the_keys_came_to() {
    let mut switch = asked();
    for code in [KEY_TAB, KEY_GRAVE, KEY_DOWN] {
        assert_eq!(switch.key(code, false, AT + SHOWS_AFTER_NS), (true, Vec::new()));
    }
    assert_eq!(switch.let_go(), [Do::Cancel(KEY), Do::Show('d')]);
    // The panel that comes after all is nobody's.
    assert_eq!(switch.shows(), []);
}

#[test]
fn let_go_with_the_panel_there_desktopd_shows_what_is_chosen() {
    let mut switch = shown();
    assert_eq!(switch.key(KEY_TAB, false, AT + 500 * MS), (true, Vec::new()));
    assert_eq!(switch.let_go(), [Do::LetGo(KEY, 'c')]);
}

#[test]
fn every_key_that_moves_the_choice_is_counted_with_the_panel_there_or_not() {
    let codes = [
        ((KEY_TAB, true), 'a'),
        ((KEY_LEFT, false), 'd'),
        ((KEY_RIGHT, false), 'a'),
        ((KEY_END, false), 'd'),
        ((KEY_TAB, false), 'a'),
        ((KEY_GRAVE, true), 'd'),
        ((KEY_HOME, false), 'a'),
        ((KEY_GRAVE, false), 'b'),
    ];
    for mut switch in [asked(), shown()] {
        for ((code, shift), chosen) in codes {
            let _ = switch.key(code, shift, AT + 500 * MS);
            assert_eq!(switch.chosen(), Some(&chosen), "{code} {shift}");
        }
    }
}

#[test]
fn left_and_right_go_the_other_way_where_the_panel_is_read_from_the_right_and_tab_does_not() {
    for mut switch in [asked(), shown()] {
        switch.reads_from_the_right(true);
        for (code, chosen) in [(KEY_LEFT, 'c'), (KEY_TAB, 'd'), (KEY_RIGHT, 'c')] {
            let _ = switch.key(code, false, AT + 500 * MS);
            assert_eq!(switch.chosen(), Some(&chosen), "{code}");
        }
    }
}

#[test]
fn escape_ends_a_switch_and_reaches_the_panel_alone_that_has_the_keyboard() {
    assert_eq!(pressed(1).key(KEY_ESC, false, AT), (false, Vec::new()));
    assert_eq!(asked().key(KEY_ESC, false, AT), (false, vec![Do::Cancel(KEY)]));
    let mut switch = shown();
    assert_eq!(switch.key(KEY_ESC, false, AT), (true, Vec::new()));
    assert_eq!(switch.let_go(), []);
}

#[test]
fn what_ends_it_from_outside_chooses_nothing_and_tells_desktopd_of_a_panel_alone() {
    assert_eq!(pressed(1).cancel(), None);
    for mut switch in [asked(), shown()] {
        assert_eq!(switch.cancel(), Some(KEY));
        assert_eq!((switch.cancel(), switch.let_go()), (None, Vec::new()));
    }
    let mut switch = shown();
    switch.over();
    assert_eq!((switch.cancel(), switch.let_go()), (None, Vec::new()));
}

#[test]
fn a_desktopd_that_does_not_answer_leaves_the_choice_to_windowd_s_list() {
    let list = |at| vec![Do::Cancel(KEY), Do::List(vec!['a', 'b', 'c', 'd'], at)];
    // Its panel does not come in time.
    let mut switch = asked();
    let _ = switch.key(KEY_TAB, false, AT + 300 * MS);
    assert_eq!(switch.due(), Some(AT + SHOWS_AFTER_NS + HANGS_NS));
    assert_eq!(switch.tick(AT + SHOWS_AFTER_NS + HANGS_NS - 1), []);
    assert_eq!(switch.tick(AT + SHOWS_AFTER_NS + HANGS_NS), list(2));
    // It hangs or ends with the panel there.
    assert_eq!(shown().lost(), list(1));
    // It does so before it was asked for one: that is found then.
    let mut switch = pressed(1);
    assert_eq!(switch.lost(), []);
    assert!(switch.is_held());
}

#[test]
fn the_fingers_steps_are_told_once_the_panel_is_there() {
    let mut switch = Switch::default();
    switch.begin((KEY, By::Fingers), (vec!['a', 'b', 'c'], Some(0)), 1, AT);
    assert!(switch.is_held_by(By::Fingers) && !switch.is_held_by(By::Alt));
    assert_eq!(switch.ask(AT), [Do::Hold(KEY, 1)]);
    assert_eq!((switch.step(1, AT), switch.step(1, AT)), (Vec::new(), Vec::new()));
    // A key that is kept for the panel meanwhile is not told of twice.
    assert_eq!(switch.key(KEY_TAB, false, AT), (true, Vec::new()));
    assert_eq!(switch.shows(), [Do::Hold(KEY, 4)]);
    assert_eq!(switch.step(-1, AT), [Do::Hold(KEY, 3)]);
    assert_eq!(switch.let_go(), [Do::LetGo(KEY, 'a')]);
}

#[test]
fn a_switch_with_one_window_shows_nothing_and_takes_no_key_and_with_none_is_none() {
    let mut switch = Switch::default();
    switch.begin((KEY, By::Alt), (vec!['a'], None), 1, AT);
    assert!(switch.is_held() && !switch.takes_keys() && switch.due().is_none());
    assert_eq!((switch.ask(AT), switch.step(1, AT)), (Vec::new(), Vec::new()));
    assert_eq!(switch.let_go(), [Do::Show('a')]);
    switch.begin((KEY, By::Alt), (Vec::new(), None), 1, AT);
    assert!(!switch.is_held());
}

#[test]
fn with_no_present_window_the_steps_are_from_before_the_first_and_after_the_last() {
    for (steps, chosen, back) in [(1, 'a', 'c'), (-1, 'c', 'b'), (2, 'b', 'a')] {
        let mut switch = Switch::default();
        switch.begin((KEY, By::Alt), (vec!['a', 'b', 'c'], None), steps, AT);
        assert_eq!(switch.chosen(), Some(&chosen), "{steps}");
        let _ = switch.key(KEY_TAB, true, AT);
        assert_eq!(switch.chosen(), Some(&back), "{steps}");
    }
}

#[test]
fn a_window_that_ends_leaves_its_place_to_the_one_after_it() {
    let without = |gone: &'static str| move |window: &char| !gone.contains(*window);
    let mut switch = asked();
    assert_eq!(switch.keep(|_| true), None);
    assert_eq!((switch.keep(without("b")), switch.chosen()), (None, Some(&'c')));
    // The one before the choice, which is the present one.
    assert_eq!((switch.keep(without("ab")), switch.chosen()), (None, Some(&'c')));
    let mut switch = pressed(-1);
    assert_eq!(switch.keep(without("d")), None);
    assert_eq!(switch.chosen(), Some(&'c'), "the last has none after it");
    assert_eq!(switch.key(KEY_TAB, false, AT), (false, vec![Do::Hold(KEY, 3)]));
    assert_eq!(switch.chosen(), Some(&'a'));
    assert_eq!(switch.keep(|_| false), Some(KEY));
    assert!(!switch.is_held());
}
