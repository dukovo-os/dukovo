// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use settings_file::desktop::Edge;
use window_protocols::client::ShellWindow;
use window_protocols::shell::state;

use super::*;
use crate::apps::Apps;
use crate::taskbar::measure::Free;
use crate::views::entries;
use crate::views::tests::{area, window};

/// Two windows of `a` and one of `b` on the first screen, window 1 with the
/// keyboard, and one of `a` on the second.
fn windows() -> Vec<ShellWindow> {
    let mut windows =
        vec![window(1, "a", 9), window(2, "b", 8), window(3, "a", 7), window(4, "a", 6)];
    windows[0].state = state::ACTIVE;
    for (window, x) in windows.iter_mut().zip([0, 500, 900, 0]) {
        window.place = (x, 100, 300, 200);
    }
    windows[3].screen = Some(ScreenId(2));
    windows
}

fn read(windows: &[ShellWindow]) -> Vec<Entry> {
    entries(windows, &[], &Apps::default())
}

fn open(windows: &[ShellWindow], only_app: bool) -> Spread {
    let areas = [area(1), area(2)];
    let mut spread = Spread::open(ScreenId(1), &areas, &read(windows), only_app, 1.0);
    spread.begin();
    spread
}

fn asked(requests: &[ShellRequest]) -> Vec<String> {
    requests
        .iter()
        .map(|request| match request {
            ShellRequest::Scene(screen, _, step) => {
                let targets: Vec<_> = step.targets.iter().map(|t| (t.window, t.strength)).collect();
                format!("scene {} {} {} {targets:?}", screen.0, step.ground, step.duration_ms)
            }
            ShellRequest::LeaveScene(screen, ms) => format!("leave {} {ms}", screen.0),
            request => format!("{request:?}"),
        })
        .collect()
}

fn chosen(spread: &Spread) -> u64 {
    spread.chosen().expect("one is chosen").id
}

fn found(ids: &[u64]) -> HashSet<u64> {
    ids.iter().copied().collect()
}

#[test]
fn opening_moves_each_screen_s_windows_as_a_scene_of_its_own() {
    let areas = [area(1), area(2)];
    let mut spread = Spread::open(ScreenId(1), &areas, &read(&windows()), false, 1.0);
    assert_eq!(
        asked(&spread.begin()),
        ["scene 1 350 200 [(1, 1000), (2, 1000), (3, 1000)]", "scene 2 350 200 [(4, 1000)]"]
    );
    assert_eq!(chosen(&spread), 1);
}

#[test]
fn a_screen_without_a_window_has_no_scene() {
    let mut windows = windows();
    windows.truncate(3);
    let areas = [area(1), area(2)];
    let mut spread = Spread::open(ScreenId(1), &areas, &read(&windows), false, 1.0);
    assert_eq!(spread.begin().len(), 1);
    let requests = spread.close();
    assert_eq!(asked(&requests), ["leave 1 200"]);
    assert!(spread.board(ScreenId(2)).is_none(), "it closes at once");
}

#[test]
fn one_app_s_key_spreads_the_windows_of_the_present_app() {
    let spread = open(&windows(), true);
    let ids: Vec<u64> = spread.windows().map(|e| e.id).collect();
    assert_eq!(ids, [1, 3, 4]);
}

#[test]
fn a_minimized_window_is_not_in_it() {
    let mut windows = windows();
    windows[1].state = state::MINIMIZED;
    let spread = open(&windows, false);
    assert_eq!(spread.count(), (3, 3));
}

#[test]
fn windows_keep_to_the_room_under_the_field_and_over_the_taskbar() {
    let spread = open(&windows(), false);
    let board = spread.board(ScreenId(1)).unwrap();
    for (_, place) in board.windows() {
        assert!(place.top() >= FIELD_ROW + EDGE && place.left() >= EDGE);
        assert!(place.bottom() + places::LABEL <= 800.0 - 40.0 - EDGE);
        assert!(place.right() <= 1280.0 - EDGE);
    }
}

#[test]
fn windows_keep_clear_of_a_taskbar_at_any_edge() {
    for edge in Edge::WORDS.map(|(_, edge)| edge) {
        let area = Area { free: Free::of((1280, 800), edge, 100), ..area(1) };
        let mut spread = Spread::open(ScreenId(1), &[area], &read(&windows()), false, 1.0);
        let ShellRequest::Scene(_, _, step) = &spread.begin()[0] else { panic!("a scene") };
        let (gap, row) = (EDGE as i32, FIELD_ROW as i32);
        for (x, y, width, height) in step.targets.iter().map(|target| target.place) {
            let (right, bottom) = (x + width as i32, y + height as i32);
            assert!(x >= area.free.left + gap && right <= area.free.right - gap, "{edge:?}");
            assert!(y >= area.free.top + row + gap && bottom <= area.free.bottom - gap, "{edge:?}");
        }
    }
}

#[test]
fn text_at_200_percent_lays_out_in_half_the_room_and_in_points() {
    let areas = [area(1)];
    let mut spread = Spread::open(ScreenId(1), &areas, &read(&windows()), false, 2.0);
    let ShellRequest::Scene(_, _, step) = &spread.begin()[0] else { panic!("a scene") };
    for target in &step.targets {
        assert!(target.place.1 >= 2 * (FIELD_ROW + EDGE) as i32);
        assert!(target.place.1 + target.place.3 as i32 <= 800 - 40 - 2 * (EDGE as i32));
    }
}

#[test]
fn typing_fades_what_does_not_match_and_chooses_what_does() {
    let mut spread = open(&windows(), false);
    let requests = spread.typed("b", found(&[2]));
    assert_eq!(asked(&requests)[0], "scene 1 350 200 [(1, 120), (2, 1000), (3, 120)]");
    assert_eq!((chosen(&spread), spread.count()), (2, (1, 4)));
    assert!(spread.show(1).is_empty(), "a faded window takes no press");
    assert!(spread.close_window(1).is_empty());
    let requests = spread.typed(" ", found(&[]));
    assert_eq!(asked(&requests)[0], "scene 1 350 200 [(1, 1000), (2, 1000), (3, 1000)]");
}

#[test]
fn with_nothing_found_nothing_is_chosen() {
    let mut spread = open(&windows(), false);
    spread.typed("zz", found(&[]));
    assert!(spread.chosen().is_none() && spread.enter().is_empty());
}

#[test]
fn arrows_go_to_the_window_that_way_across_the_screens() {
    let mut spread = open(&windows(), false);
    spread.arrow(Direction::Right);
    assert_eq!(chosen(&spread), 2);
    spread.arrow(Direction::Right);
    spread.arrow(Direction::Right);
    assert_eq!(chosen(&spread), 4, "the second screen lies to the right");
    spread.arrow(Direction::Left);
    assert_eq!(chosen(&spread), 3);
}

#[test]
fn showing_a_window_activates_it_and_then_leaves_the_scenes() {
    let mut spread = open(&windows(), false);
    let requests = spread.show(2);
    assert_eq!(asked(&requests), ["Activate(2)", "leave 1 200", "leave 2 200"]);
    assert!(spread.closing() && !spread.over());
    spread.told(ScreenId(1), SceneTold::Left);
    spread.told(ScreenId(2), SceneTold::Closed);
    assert!(spread.over());
}

#[test]
fn a_view_that_fingers_took_back_is_over_with_the_screens_that_have_no_window() {
    let mut windows = windows();
    windows.truncate(3);
    windows[2].screen = Some(ScreenId(2));
    let areas = [area(1), area(2), area(3)];
    let mut spread = Spread::open(ScreenId(3), &areas, &read(&windows), false, 1.0);
    spread.begin();
    spread.told(ScreenId(1), SceneTold::Closed);
    assert!(!spread.over(), "the second screen's windows are on their way");
    spread.told(ScreenId(2), SceneTold::Closed);
    assert!(spread.over());
}

#[test]
fn delete_closes_the_chosen_window_only_with_an_empty_field() {
    let mut spread = open(&windows(), false);
    spread.typed("a", found(&[1, 3, 4]));
    assert!(spread.delete().is_empty());
    spread.typed("", found(&[]));
    assert_eq!(asked(&spread.delete()), ["Close(1)"]);
    assert_eq!(chosen(&spread), 2, "the choice goes to the next");
}

#[test]
fn labels_show_once_the_windows_arrived() {
    let mut spread = open(&windows(), false);
    assert!(!spread.board(ScreenId(1)).unwrap().arrived());
    spread.told(ScreenId(1), SceneTold::Arrived);
    assert!(spread.board(ScreenId(1)).unwrap().arrived());
    assert!(!spread.board(ScreenId(2)).unwrap().arrived());
    spread.told(ScreenId(1), SceneTold::Left);
    assert!(spread.board(ScreenId(1)).is_some(), "it did not ask to leave");
}

#[test]
fn a_change_of_the_windows_moves_the_screens_that_it_touches() {
    let mut windows = windows();
    let mut spread = open(&windows, false);
    windows[2].used = 99;
    assert!(
        spread.refresh(&read(&windows), HashSet::new()).is_empty(),
        "nothing that shows changed"
    );
    windows[1].title = "other".into();
    assert_eq!(spread.refresh(&read(&windows), HashSet::new()).len(), 1);
    windows.remove(3);
    let requests = spread.refresh(&read(&windows), HashSet::new());
    assert_eq!(asked(&requests), ["scene 2 350 200 []"]);
    spread.close();
    windows.clear();
    assert!(spread.refresh(&read(&windows), HashSet::new()).is_empty());
}

#[test]
fn a_screen_that_goes_is_done() {
    let mut spread = open(&windows(), false);
    spread.screens(&[area(1)]);
    assert!(spread.board(ScreenId(2)).is_none());
    assert_eq!(asked(&spread.end()), ["EndScene(ScreenId(1))"]);
}

#[test]
fn the_pointer_chooses_only_once_it_has_moved() {
    let mut spread = open(&windows(), false);
    spread.hover(2, (1, 1));
    assert_eq!(chosen(&spread), 1);
    spread.hover(2, (2, 1));
    assert_eq!(chosen(&spread), 2);
}
