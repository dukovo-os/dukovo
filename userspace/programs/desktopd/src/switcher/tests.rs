// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use window_protocols::client::ShellWindow;
use window_protocols::shell::state;

use super::*;
use crate::apps::Apps;
use crate::views::entries;
use crate::views::tests::window;

const SCREEN: Size = Size { width: 1280.0, height: 800.0 };

/// `count` windows of the app `a`, 400 by 300, window 1 used last and with
/// the keyboard.
fn windows(count: u64) -> Vec<ShellWindow> {
    let mut windows: Vec<ShellWindow> =
        (1..=count).map(|id| window(id, "a", (count - id + 1) as u32)).collect();
    if let Some(first) = windows.first_mut() {
        first.state = state::ACTIVE;
    }
    windows
}

fn read(windows: &[ShellWindow]) -> Vec<Entry> {
    entries(windows, &[], &Apps::default())
}

fn open(windows: &[ShellWindow], number: i32) -> Switcher {
    Switcher::open(ScreenId(1), SCREEN, read(windows), false, number).expect("there are windows")
}

fn chosen(switcher: &Switcher) -> u64 {
    switcher.chosen().expect("one is chosen").id
}

fn asked(requests: &[ShellRequest]) -> String {
    format!("{requests:?}")
}

#[test]
fn no_window_opens_nothing() {
    assert_eq!(Switcher::open(ScreenId(1), SCREEN, Vec::new(), false, 1), None);
}

#[test]
fn the_number_steps_on_from_the_present_window_around_the_ends() {
    let windows = windows(3);
    for (number, expected) in [(1, 2), (2, 3), (3, 1), (-1, 3), (-2, 2)] {
        assert_eq!(chosen(&open(&windows, number)), expected, "{number}");
    }
}

#[test]
fn without_a_present_window_the_first_step_is_the_first_or_the_last() {
    let mut windows = windows(3);
    windows[0].state = state::MINIMIZED;
    assert_eq!(chosen(&open(&windows, 1)), 2);
    assert_eq!(chosen(&open(&windows, -1)), 1, "the minimized one is last");
}

#[test]
fn one_app_s_key_lists_the_windows_of_the_present_app_alone() {
    let mut windows = windows(4);
    windows[1].launcher = Some("b".into());
    windows[3].elevated = true;
    let switcher =
        Switcher::open(ScreenId(1), SCREEN, read(&windows), true, 1).expect("app a has windows");
    let ids: Vec<u64> = switcher.entries().iter().map(|e| e.id).collect();
    assert_eq!(ids, [1, 3], "an administrator's window is another button's");
}

#[test]
fn letting_go_shows_the_chosen_window_and_a_cancel_changes_nothing() {
    let windows = windows(3);
    let mut switcher = open(&windows, 1);
    assert_eq!(asked(&switcher.let_go()), "[Activate(2)]");
    assert!(switcher.over());
    let mut switcher = open(&windows, 1);
    switcher.cancel();
    assert!(switcher.over());
}

#[test]
fn a_hold_that_goes_on_chooses_by_its_steps_from_the_present_window() {
    let mut switcher = open(&windows(4), 1);
    switcher.key(Key::Last);
    for (number, expected) in [(2, 3), (3, 4), (4, 1), (-1, 4)] {
        switcher.hold(number);
        assert_eq!(chosen(&switcher), expected, "{number}");
    }
}

#[test]
fn keys_step_and_go_to_the_ends() {
    let mut switcher = open(&windows(3), 1);
    for (key, expected) in
        [(Key::Step(1), 3), (Key::Step(1), 1), (Key::Step(-1), 3), (Key::First, 1), (Key::Last, 3)]
    {
        assert!(switcher.key(key).is_empty());
        assert_eq!(chosen(&switcher), expected, "{key:?}");
    }
}

#[test]
fn up_and_down_go_to_the_nearest_card_of_the_next_row() {
    // Four cards in the first row and three in the second.
    let mut switcher = open(&windows(7), 2);
    let arrangement = switcher.arrangement();
    assert!(arrangement.cards);
    assert_eq!(chosen(&switcher), 3);
    switcher.key(Key::Row(1));
    assert_eq!(chosen(&switcher), 6, "under the third lies the second of three");
    switcher.key(Key::Row(1));
    assert_eq!(chosen(&switcher), 6, "there is no row under the last");
    switcher.key(Key::Row(-1));
    assert_eq!(chosen(&switcher), 2);
}

#[test]
fn delete_closes_the_chosen_window_and_the_choice_goes_to_the_next() {
    let mut windows = windows(3);
    let mut switcher = open(&windows, 1);
    assert_eq!(asked(&switcher.key(Key::Delete)), "[Close(2)]");
    assert_eq!(chosen(&switcher), 3);
    windows.remove(1);
    switcher.refresh(read(&windows));
    assert_eq!(chosen(&switcher), 3);
    assert_eq!(switcher.entries().len(), 2);
}

#[test]
fn closing_another_window_leaves_the_choice() {
    let mut switcher = open(&windows(3), 1);
    assert_eq!(asked(&switcher.close(3)), "[Close(3)]");
    assert_eq!(chosen(&switcher), 2);
}

#[test]
fn a_chosen_window_that_goes_gives_its_place_to_the_one_after_it() {
    let mut windows = windows(3);
    let mut switcher = open(&windows, 1);
    windows.remove(1);
    switcher.refresh(read(&windows));
    assert_eq!(chosen(&switcher), 3);
    switcher.refresh(Vec::new());
    assert!(switcher.over(), "with no window left it closes");
}

#[test]
fn the_pointer_chooses_only_once_it_has_moved() {
    let mut switcher = open(&windows(3), 1);
    switcher.hover(3, (5, 5));
    switcher.hover(3, (5, 5));
    assert_eq!(chosen(&switcher), 2, "it only lies there");
    switcher.hover(3, (6, 5));
    assert_eq!(chosen(&switcher), 3);
    switcher.hover(1, (6, 5));
    assert_eq!(chosen(&switcher), 1);
}

#[test]
fn each_card_is_as_wide_as_its_window_s_shape_within_bounds() {
    let mut windows = windows(4);
    for (window, size) in windows.iter_mut().zip([(400, 300), (100, 1000), (3000, 300), (0, 0)]) {
        window.place = (0, 0, size.0, size.1);
    }
    let arrangement = open(&windows, 0).arrangement();
    let widths: Vec<f64> = arrangement.windows.iter().map(|(_, card)| card.width()).collect();
    assert_eq!(widths, [214.0, 134.0, 338.0, 239.0]);
    assert!(arrangement.windows.iter().all(|(_, card)| card.height() == CARD));
}

#[test]
fn cards_lie_in_centered_rows_within_eight_tenths_of_the_screen() {
    let arrangement = open(&windows(7), 0).arrangement();
    assert!(arrangement.cards);
    assert!(arrangement.size.width <= 1024.0 && arrangement.size.height <= 640.0);
    let cards = &arrangement.windows;
    let rows: Vec<usize> = [cards[0].1.top(), cards[4].1.top()]
        .iter()
        .map(|&top| cards.iter().filter(|(_, card)| card.top() == top).count())
        .collect();
    assert_eq!(rows, [4, 3]);
    let middle = |a: usize, b: usize| (cards[a].1.left() + cards[b].1.right()) / 2.0;
    assert!((middle(0, 3) - middle(4, 6)).abs() <= 1.0);
    assert_eq!(cards[1].1.left() - cards[0].1.right(), GAP);
}

#[test]
fn too_many_windows_or_too_little_room_make_a_list() {
    let large = Size::new(3840.0, 2160.0);
    let arrangement = |count| {
        let entries = read(&windows(count));
        Switcher::open(ScreenId(1), large, entries, false, 0).unwrap().arrangement()
    };
    assert!(arrangement(24).cards, "24 windows are cards where they fit");
    assert!(!arrangement(25).cards, "more than 24 are a list even where they would fit");
    let narrow = Size::new(640.0, 400.0);
    let switcher = Switcher::open(ScreenId(1), narrow, read(&windows(7)), false, 0).unwrap();
    let arrangement = switcher.arrangement();
    assert!(!arrangement.cards);
    assert!(arrangement.size.width <= 512.0 && arrangement.size.height <= 320.0);
}

#[test]
fn the_list_scrolls_to_show_the_chosen_line() {
    let room = Size::new(640.0, 400.0);
    let mut switcher = Switcher::open(ScreenId(1), room, read(&windows(30)), false, 0).unwrap();
    let shown = |s: &Switcher| s.arrangement().windows.iter().map(|w| w.0).collect::<Vec<_>>();
    assert_eq!(shown(&switcher), (0..10).collect::<Vec<_>>());
    switcher.key(Key::Last);
    assert_eq!(shown(&switcher), (20..30).collect::<Vec<_>>());
    switcher.key(Key::Step(-1));
    assert_eq!(shown(&switcher), (20..30).collect::<Vec<_>>());
    switcher.key(Key::First);
    assert_eq!(shown(&switcher), (0..10).collect::<Vec<_>>());
    switcher.key(Key::Row(1));
    assert_eq!(switcher.chosen_at(), 1, "Down is the next line");
}
