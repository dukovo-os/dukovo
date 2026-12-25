// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use settings_file::desktop::Edge;
use std::sync::LazyLock;
use std::time::Instant;

use super::*;
use crate::taskbar::measure::Free;
use crate::views::tests::{area, window};

/// A window of screen 1 as the overview shows it, at `left`.
fn entry(id: u64, left: f64) -> Entry {
    let shown = [window(id, "notes", 10 - id as u32)];
    let mut entry = crate::views::entries(&shown, &[], &crate::apps::Apps::default()).remove(0);
    entry.place = Rect::new(Point::new(left, 40.0), Size::new(400.0, 300.0));
    entry
}

fn contents(windows: u64, desktops: u32, shown: usize) -> Contents {
    Contents {
        windows: (1..=windows).map(|id| entry(id, (id - 1) as f64 * 420.0)).collect(),
        desktops: (0..desktops)
            .map(|at| Desktop { number: at + 10, name: String::new(), windows: 0 })
            .collect(),
        shown,
    }
}

fn open(windows: u64, desktops: u32) -> Overview {
    Overview::open(area(1), contents(windows, desktops, 0), 1.0)
}

fn at(millis: u64) -> Instant {
    static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
    *BEGAN + Duration::from_millis(millis)
}

/// What was asked, in short.
fn said(requests: Vec<ShellRequest>) -> Vec<String> {
    requests
        .into_iter()
        .map(|request| match request {
            ShellRequest::Scene(_, SceneKind::Overview, step) => format!(
                "scene {} front {:?} ground {} in {}",
                step.targets.len(),
                step.front,
                step.ground,
                step.duration_ms
            ),
            ShellRequest::LeaveScene(_, ms) => format!("leave {ms}"),
            ShellRequest::EndScene(_) => "end".to_owned(),
            ShellRequest::ShowDesktop(_, to) => format!("show {to}"),
            ShellRequest::MoveTo(id, _, to) => format!("move {id} to {to}"),
            ShellRequest::MoveDesktop(_, from, to) => format!("desktop {from} to {to}"),
            ShellRequest::CloseDesktop(_, at) => format!("close desktop {at}"),
            ShellRequest::AddDesktop(_) => "add".to_owned(),
            ShellRequest::Activate(id) => format!("activate {id}"),
            ShellRequest::Close(id) => format!("close {id}"),
            ShellRequest::OpenMenu(id, _, _) => format!("menu {id}"),
            other => format!("{other:?}"),
        })
        .collect()
}

fn input(overview: &mut Overview, input: Input) -> Vec<String> {
    said(overview.input(input, at(0)))
}

fn middle(rect: Rect) -> At {
    At::plain(rect.center().x, rect.center().y)
}

fn tile(overview: &Overview, at: usize) -> At {
    middle(overview.row().tile(at).unwrap())
}

fn window_at(overview: &Overview, id: u64) -> At {
    middle(overview.windows().find(|(entry, _)| entry.id == id).unwrap().1)
}

/// A press and a release of the primary button at one place.
fn press(overview: &mut Overview, place: At, when: u64) -> Vec<String> {
    let mut asked = said(overview.input(Input::Down(place, Button::Primary), at(when)));
    asked.extend(said(overview.input(Input::Up(place), at(when))));
    asked
}

fn drag(overview: &mut Overview, from: At, to: At) -> Vec<String> {
    let mut asked = input(overview, Input::Down(from, Button::Primary));
    asked.extend(input(overview, Input::Move(to)));
    asked.extend(input(overview, Input::Up(to)));
    asked
}

#[test]
fn the_windows_lie_above_the_row_and_the_ground_shows_a_third() {
    let overview = open(3, 3);
    assert_eq!(said(overview.commit()), ["scene 3 front None ground 350 in 200"]);
    assert!(overview.windows().all(|(_, place)| place.bottom() < overview.row().top()));
    assert_eq!(overview.tiles(), 4, "three desktops and the plate");
    assert_eq!(overview.choice(), Choice::Window(1));
    assert_eq!(open(0, 2).choice(), Choice::Desktop(0));
    assert_eq!(open(0, 16).tiles(), 16, "no plate once a row is full");
}

#[test]
fn a_press_on_a_desktop_goes_to_it_and_closes_and_on_the_present_one_only_closes() {
    let mut overview = open(1, 3);
    let second = tile(&overview, 1);
    assert_eq!(press(&mut overview, second, 0), ["end", "show 1"]);
    assert!(overview.over());
    let mut overview = open(1, 3);
    let first = tile(&overview, 0);
    assert_eq!(press(&mut overview, first, 0), ["leave 200"]);
    assert!(overview.closing() && !overview.over());
    overview.told(SceneTold::Left);
    assert!(overview.over());
}

#[test]
fn escape_super_tab_and_a_press_on_the_ground_close() {
    for close in [Input::Escape, Input::Leave] {
        assert_eq!(input(&mut open(1, 2), close), ["leave 200"]);
    }
    let mut overview = open(1, 2);
    assert_eq!(press(&mut overview, At::plain(4.0, 4.0), 0), ["leave 200"]);
    assert_eq!(input(&mut overview, Input::Enter), Vec::<String>::new(), "it is closing");
}

#[test]
fn pages_and_the_wheel_step_through_the_desktops_without_closing() {
    let mut overview = open(1, 3);
    assert_eq!(input(&mut overview, Input::Step(-1)), Vec::<String>::new());
    assert_eq!(input(&mut overview, Input::Step(1)), ["show 1"]);
    assert!(!overview.closing());
    assert_eq!(said(overview.refresh(contents(2, 3, 1))), ["scene 2 front None ground 350 in 200"]);
    assert_eq!(input(&mut overview, Input::Step(5)), ["show 2"]);
}

#[test]
fn a_dragged_window_follows_the_pointer_in_front_and_moves_to_the_desktop_it_is_dropped_on() {
    let mut overview = open(2, 3);
    let (from, to) = (window_at(&overview, 1), tile(&overview, 2));
    let asked = drag(&mut overview, from, to);
    assert_eq!(
        asked,
        [
            "scene 2 front Some(1) ground 350 in 0",
            "move 1 to 2",
            "scene 2 front None ground 350 in 200",
        ]
    );
    assert!(!overview.closing());
}

#[test]
fn a_dragged_window_is_half_its_size_under_the_pointer() {
    let mut overview = open(1, 2);
    let (from, to) = (window_at(&overview, 1), At::plain(100.0, 100.0));
    let size = overview.windows().next().unwrap().1.size;
    let _ = overview.input(Input::Down(from, Button::Primary), at(0));
    let asked = overview.input(Input::Move(to), at(0));
    let ShellRequest::Scene(_, _, step) = &asked[0] else { panic!("{asked:?}") };
    let (x, y, width, height) = step.targets[0].place;
    assert_eq!(width, (size.width / 2.0).round() as u32);
    assert_eq!(x + width as i32 / 2, 100);
    assert!((y + height as i32 / 2 - 100).abs() <= 1);
}

#[test]
fn a_window_dropped_on_the_plate_gets_a_desktop_of_its_own_and_elsewhere_goes_back() {
    let mut overview = open(1, 2);
    let (from, plate) = (window_at(&overview, 1), tile(&overview, 2));
    let asked = drag(&mut overview, from, plate);
    assert_eq!(asked[1..3], ["add", "move 1 to 2"]);
    let from = window_at(&overview, 1);
    let present = tile(&overview, 0);
    let asked = drag(&mut overview, from, present);
    assert_eq!(asked.last().unwrap(), "scene 1 front None ground 350 in 200");
    assert_eq!(asked.len(), 2, "nothing moves");
}

#[test]
fn a_small_movement_is_a_press_and_not_a_drag() {
    let mut overview = open(1, 2);
    let from = window_at(&overview, 1);
    let near = At::plain(from.screen.x + 5.0, from.screen.y);
    assert_eq!(drag(&mut overview, from, near), ["activate 1", "leave 200"]);
}

#[test]
fn a_desktop_dragged_along_the_row_takes_another_place() {
    let mut overview = open(1, 3);
    let (from, to) = (tile(&overview, 0), tile(&overview, 2));
    assert_eq!(drag(&mut overview, from, to), ["desktop 0 to 2"]);
    let (from, plate) = (tile(&overview, 1), tile(&overview, 3));
    assert_eq!(drag(&mut overview, from, plate), ["desktop 1 to 2"], "never past the plate");
}

#[test]
fn the_dragged_desktop_s_tile_goes_with_the_pointer() {
    let mut overview = open(1, 3);
    let from = tile(&overview, 0);
    let _ = overview.input(Input::Down(from, Button::Primary), at(0));
    let _ = overview.input(Input::Move(At::plain(from.row.x + 50.0, from.row.y)), at(0));
    assert_eq!(overview.dragged_desktop(), Some((0, 50.0)));
}

#[test]
fn the_middle_button_and_the_close_button_close_a_window_and_the_right_one_has_its_menu() {
    let mut overview = open(2, 2);
    let second = window_at(&overview, 2);
    assert_eq!(input(&mut overview, Input::Down(second, Button::Secondary)), ["menu 2"]);
    let _ = overview.input(Input::Down(second, Button::Middle), at(0));
    assert_eq!(input(&mut overview, Input::Up(second)), ["close 2"]);
    let (id, dot) = overview.shut_shown().unwrap();
    assert_eq!(press(&mut overview, middle(dot), 0), [format!("close {id}")]);
}

#[test]
fn the_pointer_chooses_a_window_once_it_moved_and_shows_a_desktop_s_close_button() {
    let mut overview = open(2, 2);
    let second = window_at(&overview, 2);
    assert!(input(&mut overview, Input::Move(second)).is_empty());
    assert_eq!(overview.choice(), Choice::Window(1), "it lay there as the overview came");
    let _ = overview.input(Input::Move(At::plain(second.screen.x + 1.0, second.screen.y)), at(0));
    assert_eq!(overview.choice(), Choice::Window(2));
    assert_eq!(overview.cross_shown(), None);
    let on = tile(&overview, 1);
    let _ = overview.input(Input::Move(on), at(0));
    assert_eq!(overview.cross_shown(), Some(1));
    let close = middle(cross(overview.row().tile(1).unwrap()));
    let _ = overview.input(Input::Move(close), at(0));
    assert_eq!(press(&mut overview, close, 0), ["close desktop 1"]);
    let _ = overview.input(Input::Canceled, at(0));
    assert_eq!(overview.cross_shown(), None);
}

#[test]
fn the_only_desktop_has_no_close_button_and_is_not_closed() {
    let mut overview = open(0, 1);
    let on = tile(&overview, 0);
    let _ = overview.input(Input::Move(on), at(0));
    assert_eq!(overview.cross_shown(), None);
    assert!(input(&mut overview, Input::Delete).is_empty());
}

#[test]
fn a_press_on_the_plate_makes_a_desktop_and_stays_open() {
    let mut overview = open(1, 2);
    let plate = tile(&overview, 2);
    assert_eq!(press(&mut overview, plate, 0), ["add"]);
    assert!(!overview.closing());
}

#[test]
fn arrows_go_through_the_windows_down_to_the_row_and_up_again() {
    let mut overview = open(2, 2);
    input(&mut overview, Input::Arrow(Direction::Right));
    assert_eq!(overview.choice(), Choice::Window(2));
    input(&mut overview, Input::Arrow(Direction::Down));
    assert_eq!(overview.choice(), Choice::Desktop(0));
    for (direction, choice) in [
        (Direction::Right, Choice::Desktop(1)),
        (Direction::Right, Choice::New),
        (Direction::Right, Choice::New),
        (Direction::Left, Choice::Desktop(1)),
        (Direction::Up, Choice::Window(1)),
    ] {
        input(&mut overview, Input::Arrow(direction));
        assert_eq!(overview.choice(), choice, "{direction:?}");
    }
}

#[test]
fn enter_and_delete_do_to_the_choice_what_a_press_and_the_close_button_do() {
    let mut overview = open(2, 3);
    assert_eq!(input(&mut overview, Input::Delete), ["close 1"]);
    assert_eq!(overview.choice(), Choice::Window(2));
    assert_eq!(input(&mut overview, Input::Enter), ["activate 2", "leave 200"]);
    let mut overview = open(0, 3);
    input(&mut overview, Input::Arrow(Direction::Right));
    assert_eq!(input(&mut overview, Input::Delete), ["close desktop 1"]);
    assert_eq!(input(&mut overview, Input::Enter), ["end", "show 1"]);
}

#[test]
fn f2_or_a_double_press_on_a_name_types_it_and_enter_keeps_it() {
    let mut overview = open(0, 2);
    input(&mut overview, Input::Rename);
    assert_eq!(overview.naming().map(|(at, _)| at), Some(0));
    input(&mut overview, Input::Typed("Work".into()));
    input(&mut overview, Input::Named);
    assert_eq!(overview.take_named(), Some((10, "Work".into())));
    assert_eq!(overview.naming(), None);
    input(&mut overview, Input::Rename);
    input(&mut overview, Input::Named);
    assert_eq!(overview.take_named(), None, "nothing typed keeps the name");
    input(&mut overview, Input::Rename);
    input(&mut overview, Input::Typed(String::new()));
    input(&mut overview, Input::Named);
    assert_eq!(overview.take_named(), Some((10, String::new())), "erased is no name");

    let name = middle(overview.row().name(1).unwrap());
    assert!(press(&mut overview, name, 0).is_empty(), "one press only chooses");
    assert_eq!((overview.choice(), overview.naming()), (Choice::Desktop(1), None));
    press(&mut overview, name, 300);
    assert_eq!(overview.naming().map(|(at, _)| at), Some(1));
    input(&mut overview, Input::Escape);
    assert_eq!((overview.naming(), overview.closing()), (None, false), "Escape leaves it");
    assert_eq!(overview.take_named(), None);
    press(&mut overview, name, 1000);
    press(&mut overview, name, 1500);
    assert_eq!(overview.naming(), None, "too slow for a double press");
}

#[test]
fn a_typed_name_holds_at_most_64_bytes_and_no_control_character() {
    let mut overview = open(0, 2);
    overview.name(0);
    input(&mut overview, Input::Typed(format!("a\n{}", "é".repeat(40))));
    let text = &overview.naming().unwrap().1.text;
    assert_eq!((text.len(), text.chars().count()), (63, 32));
}

#[test]
fn a_menu_s_lines_go_name_move_and_close() {
    let mut overview = open(0, 3);
    assert_eq!(input(&mut overview, Input::Do(RowAct::Move(1, 0))), ["desktop 1 to 0"]);
    assert_eq!(input(&mut overview, Input::Do(RowAct::Close(2))), ["close desktop 2"]);
    input(&mut overview, Input::Do(RowAct::Name(2)));
    assert_eq!(overview.naming().map(|(at, _)| at), Some(2));
    assert_eq!(input(&mut overview, Input::Do(RowAct::Go(2))), ["end", "show 2"]);
}

#[test]
fn the_choice_and_the_typed_name_stay_with_their_desktop_as_the_row_changes() {
    let mut overview = open(0, 3);
    overview.name(2);
    let mut moved = contents(0, 3, 0);
    moved.desktops.swap(0, 2);
    let _ = overview.refresh(moved);
    assert_eq!(overview.choice(), Choice::Desktop(0));
    assert_eq!(overview.naming().map(|(at, _)| at), Some(0));
    let _ = overview.refresh(contents(0, 2, 0));
    assert_eq!(overview.naming(), None, "its desktop closed");
}

#[test]
fn a_held_desktop_stays_the_same_one_when_the_row_changes_under_the_press() {
    let mut overview = open(1, 4);
    let held = tile(&overview, 2);
    said(overview.input(Input::Down(held, Button::Primary), at(0)));
    let mut without_first = contents(1, 4, 0);
    without_first.desktops.remove(0);
    let _ = overview.refresh(without_first.clone());
    let to = tile(&overview, 0);
    said(overview.input(Input::Move(to), at(10)));
    assert_eq!(said(overview.input(Input::Up(to), at(20))), ["desktop 1 to 0"]);
    // A press whose desktop left the pointer closes and shows no other.
    let held = tile(&overview, 1);
    said(overview.input(Input::Down(held, Button::Primary), at(30)));
    without_first.desktops.remove(0);
    let _ = overview.refresh(without_first);
    assert_eq!(said(overview.input(Input::Up(held), at(40))), Vec::<String>::new());
}

#[test]
fn a_screen_of_another_size_has_the_overview_laid_out_again() {
    let mut overview = open(2, 3);
    let top = overview.row().top();
    let free = Free::of((1280, 600), Edge::Bottom, 40);
    let smaller = Area { size: (1280, 600), free, ..area(1) };
    assert_eq!(overview.resize(smaller).len(), 1);
    assert!(overview.row().top() < top);
    assert!(overview.resize(smaller).is_empty());
}

#[test]
fn windows_keep_clear_of_a_taskbar_at_any_edge() {
    for edge in Edge::WORDS.map(|(_, edge)| edge) {
        let free = Free::of((1280, 800), edge, 100);
        let overview = Overview::open(Area { free, ..area(1) }, contents(3, 3, 0), 1.0);
        let (width, height) = free.size();
        assert_eq!(overview.room(), Size::new(f64::from(width), f64::from(height)));
        for (x, y, width, height) in overview.step().targets.iter().map(|target| target.place) {
            assert!(x >= free.left && x + width as i32 <= free.right, "{edge:?}");
            assert!(y >= free.top && y + height as i32 <= free.bottom, "{edge:?}");
        }
    }
}
