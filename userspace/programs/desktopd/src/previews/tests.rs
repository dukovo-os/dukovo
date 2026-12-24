// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::time::{Duration, Instant};

use dukui::layout::Size;
use dukui::shell::{ScreenId, ShellRequest};

use settings_file::desktop::PreviewSize;

use super::*;

/// The rest of the settings as built.
const REST: Duration = Duration::from_millis(400);
use crate::taskbar::{Key, Which, Who};

const SCREEN: ScreenId = ScreenId(1);

fn key(app: &str) -> Which {
    Key { who: Who::Launcher(app.into()), elevated: false }.into()
}

fn ms(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

/// Checks what the window server is asked.
#[track_caller]
fn asked(requests: &[ShellRequest], wanted: &[ShellRequest]) {
    assert_eq!(format!("{requests:?}"), format!("{wanted:?}"));
}

/// Previews of `a` that a rest opened at `start` plus 400 ms.
fn rested(start: Instant) -> Previews {
    let mut previews = Previews::default();
    previews.enter_button(SCREEN, key("a"), start, REST);
    previews.tick(ms(start, 400));
    previews
}

#[test]
fn the_previews_open_after_the_pointer_rested_for_400_ms() {
    let start = Instant::now();
    let mut previews = Previews::default();
    previews.enter_button(SCREEN, key("a"), start, REST);
    assert_eq!(previews.due(), Some(ms(start, 400)));
    previews.tick(ms(start, 399));
    assert!(previews.open().is_none());
    previews.tick(ms(start, 400));
    assert_eq!(previews.open().map(|open| &open.which), Some(&key("a")));
    assert_eq!(previews.openings(), 1);
}

#[test]
fn a_pointer_that_leaves_before_the_rest_opens_nothing() {
    let start = Instant::now();
    let mut previews = Previews::default();
    previews.enter_button(SCREEN, key("a"), start, REST);
    previews.leave_button(ms(start, 100));
    previews.tick(ms(start, 1000));
    assert!(previews.open().is_none());
    assert_eq!(previews.due(), None);
}

#[test]
fn another_button_changes_open_previews_at_once() {
    let start = Instant::now();
    let mut previews = rested(start);
    previews.leave_button(ms(start, 500));
    previews.enter_button(SCREEN, key("b"), ms(start, 550), REST);
    assert_eq!(previews.open().map(|open| &open.which), Some(&key("b")));
    previews.tick(ms(start, 2000));
    assert!(previews.open().is_some(), "the pointer is on a button");
    assert_eq!(previews.openings(), 1, "it is the same panel");
}

#[test]
fn they_close_300_ms_after_the_pointer_left_both() {
    let start = Instant::now();
    let mut previews = rested(start);
    previews.enter_panel();
    previews.leave_button(ms(start, 500));
    previews.tick(ms(start, 5000));
    assert!(previews.open().is_some(), "the pointer is on the previews");
    previews.leave_panel(ms(start, 5000));
    previews.tick(ms(start, 5299));
    assert!(previews.open().is_some());
    previews.tick(ms(start, 5300));
    assert!(previews.open().is_none());
}

#[test]
fn a_card_chosen_for_500_ms_is_peeked_at_until_the_choice_moves_on() {
    let start = Instant::now();
    let mut previews = rested(start);
    assert!(previews.choose(Some(Card::Window(7)), ms(start, 500)).is_empty());
    assert!(previews.tick(ms(start, 999)).is_empty());
    asked(&previews.tick(ms(start, 1000)), &[ShellRequest::Peek(7, true)]);
    let moved = previews.choose(Some(Card::Window(8)), ms(start, 1100));
    asked(&moved, &[ShellRequest::Peek(7, false)]);
    asked(&previews.tick(ms(start, 1600)), &[ShellRequest::Peek(8, true)]);
    asked(&previews.close(), &[ShellRequest::Peek(8, false)]);
}

#[test]
fn a_group_card_is_not_peeked_at() {
    let start = Instant::now();
    let mut previews = rested(start);
    previews.choose(Some(Card::Group(3)), ms(start, 500));
    assert!(previews.tick(ms(start, 5000)).is_empty());
}

#[test]
fn a_press_opens_them_at_once_and_the_keyboard_chooses_the_first() {
    let start = Instant::now();
    let mut previews = Previews::default();
    previews.open_now(SCREEN, key("a"), None, start);
    assert_eq!(previews.open().map(|open| (open.chosen, open.keyboard)), Some((None, false)));
    previews.open_now(SCREEN, key("a"), Some(Card::Window(1)), start);
    let open = previews.open().expect("open");
    assert_eq!((open.chosen, open.keyboard), (Some(Card::Window(1)), true));
    asked(&previews.tick(ms(start, 500)), &[ShellRequest::Peek(1, true)]);
}

#[test]
fn they_close_with_the_last_window_and_drop_a_choice_that_went() {
    let start = Instant::now();
    let mut previews = rested(start);
    previews.choose(Some(Card::Window(7)), start);
    previews.tick(ms(start, 500));
    let gone = previews.keep(&[Card::Window(8)], ms(start, 600));
    asked(&gone, &[ShellRequest::Peek(7, false)]);
    assert_eq!(previews.open().and_then(|open| open.chosen), None);
    previews.keep(&[], ms(start, 700));
    assert!(previews.open().is_none());
}

#[test]
fn the_windows_are_looked_through_after_500_ms_on_the_strip() {
    let start = Instant::now();
    let mut strip = Strip::default();
    strip.enter(SCREEN, start);
    assert!(strip.tick(ms(start, 499)).is_empty());
    asked(&strip.tick(ms(start, 500)), &[ShellRequest::LookThrough(SCREEN, true)]);
    asked(&strip.leave(), &[ShellRequest::LookThrough(SCREEN, false)]);
    assert!(strip.leave().is_empty(), "nothing is looked through");
}

#[test]
fn three_cards_stand_side_by_side_as_in_the_drawing() {
    let cards = arrange(3, 0, Size::new(1280.0, 760.0), card_size(PreviewSize::Medium));
    assert_eq!((cards.list, cards.size), (false, Size::new(562.0, 161.0)));
    assert_eq!(cards.places[1].1.left(), 9.0 + 184.0);
}

#[test]
fn cards_that_do_not_fit_or_are_more_than_12_are_a_list() {
    assert!(arrange(4, 0, Size::new(700.0, 760.0), card_size(PreviewSize::Medium)).list);
    assert!(!arrange(12, 0, Size::new(4000.0, 760.0), card_size(PreviewSize::Medium)).list);
    assert!(arrange(13, 0, Size::new(4000.0, 760.0), card_size(PreviewSize::Medium)).list);
}

#[test]
fn a_list_longer_than_the_screen_shows_the_rows_from_where_it_is_scrolled_to() {
    let room = Size::new(800.0, 10.0 * ROW + 10.0);
    let first = |from| {
        arrange(40, from, room, card_size(PreviewSize::Medium)).places.first().map(|&(at, _)| at)
    };
    assert_eq!(arrange(40, 5, room, card_size(PreviewSize::Medium)).places.len(), 10);
    assert_eq!([first(0), first(5), first(39)], [Some(0), Some(5), Some(30)]);
}

#[test]
fn a_list_moves_only_as_far_as_the_chosen_row_needs() {
    assert_eq!(scrolled_to(5, 8, 10), 5, "it shows");
    assert_eq!(scrolled_to(5, 14, 10), 5, "the last that shows");
    assert_eq!(scrolled_to(5, 15, 10), 6);
    assert_eq!(scrolled_to(5, 3, 10), 3);
}

#[test]
fn the_pointer_on_another_screen_s_button_opens_the_previews_there() {
    let start = Instant::now();
    let mut previews = rested(start);
    previews.enter_button(ScreenId(2), key("a"), ms(start, 500), REST);
    assert_eq!(previews.open().map(|open| open.screen), Some(ScreenId(2)));
    assert_eq!(previews.openings(), 2, "that screen's taskbar opens its own panel");
    previews.enter_button(ScreenId(2), key("b"), ms(start, 600), REST);
    assert_eq!(previews.openings(), 2);
}

#[test]
fn the_panel_is_centered_on_its_button_and_keeps_from_the_sides_of_the_screen() {
    assert_eq!(start_of(600.0, 200.0, 1280.0), 500.0);
    assert_eq!(start_of(30.0, 200.0, 1280.0), 8.0);
    assert_eq!(start_of(1270.0, 200.0, 1280.0), 1072.0);
    assert_eq!(start_of(50.0, 200.0, 100.0), 8.0);
}
