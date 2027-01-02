// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Alt+Tab's panel and Spread in the stand-in for the window server.

use dukui::shell::{PictureOf, SceneTold};

use super::*;
use crate::desk::ViewCommand;
use crate::switcher::Switcher;
use crate::views::View;

/// The seven windows of the drawing: their app, title and size, the first
/// the one the person works in.
const WINDOWS: [(&str, &str, u32); 7] = [
    ("terminal", "Terminal", 416),
    ("paint", "Mosaic: medium", 324),
    ("notes", "Suit Yourself", 416),
    ("store", "Settings", 416),
    ("web", "Meander", 452),
    ("terminal", "Administrator: Terminal", 416),
    ("photos", "Rubble Rebound", 372),
];

/// The windows of [`WINDOWS`], each 300 high, at places of a screen that
/// Spread has something to move.
fn seven() -> Vec<ShellWindow> {
    let places = [(40, 40), (500, 30), (880, 60), (60, 420), (480, 400), (860, 420), (300, 200)];
    let mut windows: Vec<ShellWindow> = WINDOWS
        .iter()
        .zip(places)
        .enumerate()
        .map(|(at, (&(app, title, width), (x, y)))| ShellWindow {
            title: title.to_owned(),
            place: (x, y, width, 300),
            used: (WINDOWS.len() - at) as u32,
            ..window(at as u64 + 1, app)
        })
        .collect();
    windows[0].state = state::ACTIVE;
    windows[6].state = state::MINIMIZED;
    windows
}

/// A desktop with `windows`, which has asked for what it needs at first.
fn with_windows(windows: Vec<ShellWindow>) -> Stage {
    let mut stage = Stage::new(&[]);
    stage.windows(windows);
    stage.app.settle();
    stage.asked();
    stage
}

fn open_seven() -> Stage {
    with_windows(seven())
}

fn shell_key(stage: &mut Stage, kind: ShellKeyKind, phase: ShellKeyPhase, number: i32) {
    let screen = ScreenId(1);
    stage.app.tell_shell(ShellEvent::Key(ShellKey { kind, phase, number, screen }));
}

/// Alt+Tab held, `number` steps on.
fn alt_tab(stage: &mut Stage, number: i32) {
    shell_key(stage, ShellKeyKind::Switch, ShellKeyPhase::Held, number);
    stage.app.settle();
}

fn spread(stage: &mut Stage) {
    shell_key(stage, ShellKeyKind::Spread, ShellKeyPhase::Pressed, 0);
    stage.app.settle();
}

fn arrived(stage: &mut Stage) {
    stage.app.tell_shell(ShellEvent::Scene(ScreenId(1), SceneTold::Arrived));
    stage.app.settle();
}

/// What was asked of the window server since the last call, in short.
fn requests(stage: &mut Stage) -> Vec<String> {
    stage
        .asked()
        .into_iter()
        .map(|request| match request {
            ShellRequest::Scene(screen, _, step) => {
                format!("scene {} of {}", screen.0, step.targets.len())
            }
            ShellRequest::LeaveScene(screen, ms) => format!("leave {} {ms}", screen.0),
            request => format!("{request:?}"),
        })
        .collect()
}

#[test]
fn the_switcher_s_cards_are_drawn_as_in_the_drawing() {
    pictures("switcher", open_seven, |stage| {
        alt_tab(stage, 1);
        stage.app.window(2);
    });
}

#[test]
fn too_many_windows_are_drawn_as_a_list() {
    let many = || {
        let windows: Vec<ShellWindow> = (1..=30).map(|id| window(id, "notes")).collect();
        with_windows(windows)
    };
    let mut stage = many();
    alt_tab(&mut stage, 1);
    stage.app.window(2);
    stage.app.snapshot("switcher-list");
}

#[test]
fn minimized_private_and_stuck_windows_say_so() {
    let mut windows = seven();
    windows[1].state = state::PRIVATE;
    windows[2].state = state::STUCK;
    windows[4].state |= state::STUCK | state::PAUSED;
    let mut stage = with_windows(windows);
    alt_tab(&mut stage, 1);
    stage.app.window(2);
    stage.app.expect(Role::ListItem, "Mosaic: medium, Paint, contents hidden");
    stage.app.expect(Role::ListItem, "Suit Yourself, Notes, not answering");
    stage.app.expect(Role::ListItem, "Meander, Web, paused");
    stage.app.expect(Role::ListItem, "Rubble Rebound, Photos, minimized");
    let pictured: Vec<_> = stage.app.window_pictures().iter().map(|p| p.of).collect();
    let window = PictureOf::Window;
    assert_eq!(pictured, [1, 3, 4, 5, 6].map(window), "none of the private or minimized");
}

#[test]
fn the_switcher_opens_in_the_middle_of_the_screen_as_a_list_of_windows() {
    let mut stage = open_seven();
    alt_tab(&mut stage, 1);
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.expect(Role::List, "Windows");
    assert!(stage.app.find(Role::ListItem, "Mosaic: medium, Paint").is_selected());
    stage.app.window(2);
    let area = stage.app.panel_area();
    assert_eq!(area.center().x.round(), 640.0);
    assert_eq!(area.center().y.round(), 400.0);
    assert!(stage.said().contains("Mosaic: medium, Paint"));
}

#[test]
fn letting_go_shows_the_chosen_window_and_escape_or_a_cancel_changes_nothing() {
    let mut stage = open_seven();
    alt_tab(&mut stage, 1);
    shell_key(&mut stage, ShellKeyKind::Switch, ShellKeyPhase::LetGo, 1);
    assert_eq!(requests(&mut stage), ["Activate(2)"]);
    assert_eq!(stage.open(), 2);
    alt_tab(&mut stage, 1);
    shell_key(&mut stage, ShellKeyKind::Switch, ShellKeyPhase::Canceled, 1);
    assert_eq!(stage.open(), 2);
    alt_tab(&mut stage, 1);
    stage.app.window(2);
    stage.app.press("Escape");
    assert_eq!(stage.open(), 2);
    assert_eq!(requests(&mut stage), Vec::<String>::new());
}

#[test]
fn no_window_opens_no_panel() {
    let mut stage = with_windows(Vec::new());
    alt_tab(&mut stage, 1);
    assert_eq!(stage.open(), 2);
}

#[test]
fn keys_and_the_wheel_move_the_choice_which_is_said() {
    let mut stage = open_seven();
    alt_tab(&mut stage, 1);
    stage.app.window(2);
    stage.app.press("Tab");
    assert!(stage.said().contains("Suit Yourself, Notes"));
    stage.app.window(2);
    stage.app.press("Shift+Tab Shift+Tab");
    assert!(stage.said().contains("Terminal, Terminal"));
    stage.app.window(2);
    stage.app.press("End");
    assert!(stage.said().contains("Rubble Rebound, Photos, minimized"));
    stage.app.window(2);
    stage.app.press("Home Right Down");
    assert!(stage.said().contains("Meander, Web"), "the card under the second of the first row");
    stage.app.window(2);
    stage.app.press("Delete");
    assert_eq!(requests(&mut stage), ["Close(5)"]);
    assert!(stage.said().contains("Administrator: Terminal"));
    stage.app.window(2);
    stage.app.scroll(Role::List, "Windows", dukui::layout::Vector::new(0.0, 60.0));
    assert!(stage.said().contains("Rubble Rebound"), "a step of the wheel goes on");
}

#[test]
fn the_key_above_tab_steps_as_tab_does() {
    let mut stage = open_seven();
    alt_tab(&mut stage, 1);
    stage.app.window(2);
    stage.app.press("`");
    assert!(stage.said().contains("Suit Yourself, Notes"));
    stage.app.window(2);
    stage.app.press("Shift+` Shift+`");
    assert!(stage.said().contains("Terminal, Terminal"));
}

#[test]
fn a_hold_told_again_moves_the_choice_of_the_panel_that_is_open() {
    let mut stage = open_seven();
    alt_tab(&mut stage, 1);
    alt_tab(&mut stage, 3);
    assert_eq!(stage.open(), 3, "it is the same panel");
    stage.app.window(2);
    assert!(stage.said().contains("Settings, Store"));
    shell_key(&mut stage, ShellKeyKind::Switch, ShellKeyPhase::LetGo, 0);
    assert_eq!(requests(&mut stage), ["Activate(4)"]);
}

#[test]
fn a_panel_that_is_made_after_its_hold_is_over_does_not_open() {
    let mut stage = open_seven();
    // The window server says that the key is held and then that it is not
    // before the desk hears of the panel that the first of them made.
    shell_key(&mut stage, ShellKeyKind::Switch, ShellKeyPhase::Canceled, 0);
    let entries = crate::views::entries(&seven(), &[], &crate::apps::Apps::default());
    let size = dukui::layout::Size::new(1280.0, 800.0);
    let late = Switcher::open(ScreenId(1), size, entries, false, 1).unwrap();
    let late = ViewCommand::Open(Box::new(View::Switcher(late)));
    stage.app.run(DeskCommand::View(late));
    shell_key(&mut stage, ShellKeyKind::Switch, ShellKeyPhase::LetGo, 0);
    assert_eq!(requests(&mut stage), Vec::<String>::new());
    // The next one is as any.
    alt_tab(&mut stage, 1);
    assert_eq!(stage.open(), 3);
}

#[test]
fn a_press_shows_a_card_and_its_button_and_the_middle_button_close_it() {
    let mut stage = open_seven();
    alt_tab(&mut stage, 1);
    stage.app.window(2);
    stage.app.click(Role::Button, "Close window");
    assert_eq!(requests(&mut stage), ["Close(2)"]);
    stage.app.window(2);
    stage.app.middle_click(Role::ListItem, "Suit Yourself, Notes");
    assert_eq!(requests(&mut stage), ["Close(3)"]);
    stage.app.window(2);
    stage.app.click(Role::ListItem, "Settings, Store");
    assert_eq!(requests(&mut stage), ["Activate(4)"]);
    assert_eq!(stage.open(), 2);
}

#[test]
fn a_right_press_asks_for_the_window_s_menu_at_that_place_of_the_screen() {
    let mut stage = open_seven();
    alt_tab(&mut stage, 1);
    stage.app.window(2);
    stage.app.right_click(Role::ListItem, "Suit Yourself, Notes");
    stage.app.settle();
    stage.app.window(2);
    let area = stage.app.panel_area();
    let asked = stage.asked();
    let [ShellRequest::OpenMenu(3, screen, (x, y))] = asked.as_slice() else { panic!("{asked:?}") };
    assert_eq!(*screen, ScreenId(1));
    assert!(area.contains(dukui::layout::Point::new(f64::from(*x), f64::from(*y))));
}

#[test]
fn the_pointer_chooses_a_card_once_it_has_moved() {
    let mut stage = open_seven();
    alt_tab(&mut stage, 1);
    stage.app.window(2);
    stage.app.hover(Role::ListItem, "Suit Yourself, Notes");
    assert!(stage.said().contains("Mosaic: medium"), "it lay there as the panel came");
    stage.app.window(2);
    stage.app.hover(Role::ListItem, "Settings, Store");
    assert!(stage.said().contains("Settings, Store"));
}

#[test]
fn the_app_s_key_lists_the_windows_of_the_present_app() {
    let mut stage = open_seven();
    shell_key(&mut stage, ShellKeyKind::SwitchApp, ShellKeyPhase::Held, 1);
    stage.app.window(2);
    stage.app.expect(Role::ListItem, "Administrator: Terminal, Terminal");
    stage.app.expect_none(Role::ListItem, "Suit Yourself, Notes");
}

#[test]
fn a_switcher_that_the_person_is_done_with_closes() {
    let mut stage = open_seven();
    alt_tab(&mut stage, 1);
    stage.app.window(2);
    assert!(stage.app.dismiss_panel());
    assert_eq!(stage.open(), 2);
}

#[test]
fn spread_s_field_and_labels_are_drawn() {
    pictures("spread", open_seven, |stage| {
        spread(stage);
        arrived(stage);
        stage.app.window(2);
    });
}

#[test]
fn spread_with_a_filter_typed_is_drawn() {
    let mut stage = open_seven();
    spread(&mut stage);
    arrived(&mut stage);
    stage.app.window(2);
    stage.app.type_text("Me");
    stage.app.settle();
    stage.app.window(2);
    stage.app.snapshot("spread-typed");
}

#[test]
fn spread_with_no_window_says_so_and_any_key_closes_it() {
    let mut stage = with_windows(Vec::new());
    spread(&mut stage);
    assert!(requests(&mut stage).is_empty(), "there is no scene");
    stage.app.window(2);
    stage.app.expect(Role::Label, "No windows are open");
    stage.app.snapshot("spread-none");
    stage.app.press("a");
    assert_eq!(stage.open(), 2);
}

#[test]
fn spread_opens_a_scene_and_a_panel_on_every_screen_and_its_key_closes_it() {
    let mut stage = Stage::new(&[]);
    stage.app.set_screens(vec![screen(1), screen(2)]);
    let mut windows = seven();
    windows[2].screen = Some(ScreenId(2));
    stage.windows(windows);
    stage.app.settle();
    stage.asked();
    spread(&mut stage);
    // A taskbar, a desktop and a panel on each of the two screens.
    assert_eq!(stage.open(), 6);
    assert_eq!(requests(&mut stage), ["scene 1 of 5", "scene 2 of 1"]);
    spread(&mut stage);
    assert_eq!(requests(&mut stage), ["leave 1 200", "leave 2 200"]);
    assert_eq!(stage.open(), 6, "the panels stay until the windows are back");
    for id in [1, 2] {
        stage.app.tell_shell(ShellEvent::Scene(ScreenId(id), SceneTold::Left));
    }
    assert_eq!(stage.open(), 4);
}

#[test]
fn spread_takes_keys_and_presses() {
    let mut stage = open_seven();
    spread(&mut stage);
    arrived(&mut stage);
    requests(&mut stage);
    let panel_text = "Type to find a window";
    stage.app.window(2);
    stage.app.find(Role::SearchField, panel_text);
    stage.app.window(2);
    stage.app.press("Delete");
    assert_eq!(requests(&mut stage), ["Close(1)"]);
    stage.app.window(2);
    stage.app.click(Role::Button, "Close window");
    assert_eq!(requests(&mut stage).len(), 1);
    stage.app.window(2);
    stage.app.type_text("meander");
    assert_eq!(requests(&mut stage).pop().as_deref(), Some("scene 1 of 6"));
    let heard = stage.heard();
    assert!(heard.iter().any(|said| said.contains("1 window")), "{heard:?}");
    stage.app.window(2);
    stage.app.press("Enter");
    assert_eq!(requests(&mut stage), ["Activate(5)", "leave 1 200"]);
    stage.app.tell_shell(ShellEvent::Scene(ScreenId(1), SceneTold::Left));
    assert_eq!(stage.open(), 2);
}

#[test]
fn escape_clears_the_field_first_and_then_closes() {
    let mut stage = open_seven();
    spread(&mut stage);
    stage.app.window(2);
    stage.app.type_text("me");
    requests(&mut stage);
    stage.app.window(2);
    stage.app.press("Escape");
    assert_eq!(requests(&mut stage), ["scene 1 of 6"]);
    stage.app.window(2);
    assert_eq!(stage.app.find(Role::SearchField, "Type to find a window").value(), "");
    stage.app.window(2);
    stage.app.press("Escape");
    assert_eq!(requests(&mut stage), ["leave 1 200"]);
}

#[test]
fn a_press_on_a_window_of_spread_shows_it_and_one_on_the_ground_closes() {
    let mut stage = open_seven();
    spread(&mut stage);
    arrived(&mut stage);
    requests(&mut stage);
    stage.app.window(2);
    stage.app.middle_click(Role::ListItem, "Meander, Web");
    assert_eq!(requests(&mut stage), ["Close(5)"]);
    stage.app.window(2);
    stage.app.click(Role::ListItem, "Meander, Web");
    assert_eq!(requests(&mut stage), ["Activate(5)", "leave 1 200"]);
    stage.app.tell_shell(ShellEvent::Scene(ScreenId(1), SceneTold::Closed));
    spread(&mut stage);
    requests(&mut stage);
    stage.app.window(2);
    stage.app.tap_at((4.0, 700.0));
    assert_eq!(requests(&mut stage), ["leave 1 200"]);
}

#[test]
fn a_right_press_in_spread_asks_for_the_window_s_menu() {
    let mut stage = open_seven();
    spread(&mut stage);
    requests(&mut stage);
    stage.app.window(2);
    stage.app.right_click(Role::ListItem, "Meander, Web");
    stage.app.settle();
    let asked = stage.asked();
    assert!(matches!(asked.as_slice(), [ShellRequest::OpenMenu(5, ScreenId(1), _)]), "{asked:?}");
}

#[test]
fn a_window_that_closes_in_spread_moves_the_others() {
    let mut stage = open_seven();
    spread(&mut stage);
    requests(&mut stage);
    let mut windows = seven();
    windows.remove(4);
    stage.windows(windows);
    assert_eq!(requests(&mut stage), ["scene 1 of 5"]);
}

#[test]
fn a_long_title_leaves_its_label_no_wider_than_its_window() {
    let mut windows = seven();
    windows.truncate(1);
    windows[0].title = "A very long title ".repeat(12);
    let title = windows[0].title.clone();
    let mut stage = with_windows(windows);
    spread(&mut stage);
    arrived(&mut stage);
    stage.app.window(2);
    let [_, _, label, _] = stage.app.find(Role::Label, &title).place().expect("a label");
    assert!(label > 120 && label <= 416, "{label}");
}

/// [`seven`] with the windows of Paint and of Web private.
fn open_private() -> Stage {
    let mut windows = seven();
    windows[1].state = state::PRIVATE;
    windows[4].state = state::PRIVATE;
    with_windows(windows)
}

#[test]
fn a_private_window_in_spread_says_that_its_contents_are_hidden() {
    let mut stage = open_private();
    spread(&mut stage);
    arrived(&mut stage);
    stage.app.window(2);
    stage.app.expect(Role::ListItem, "Meander, Web, contents hidden");
    stage.app.expect(Role::ListItem, "Suit Yourself, Notes");
    stage.app.advance(std::time::Duration::from_secs(1));
    stage.app.settle();
    stage.app.snapshot("spread-private");
    stage.app.click(Role::ListItem, "Meander, Web, contents hidden");
    assert!(requests(&mut stage).contains(&"Activate(5)".to_owned()));
}

#[test]
fn shift_f10_opens_the_menu_of_the_chosen_window() {
    let mut stage = open_seven();
    spread(&mut stage);
    requests(&mut stage);
    stage.app.window(2);
    stage.app.press("Shift+F10");
    stage.app.settle();
    let asked = stage.asked();
    assert!(matches!(asked[..], [ShellRequest::OpenMenu(1, ScreenId(1), _)]), "{asked:?}");
    drop(stage);
    let mut stage = open_seven();
    alt_tab(&mut stage, 1);
    stage.app.window(2);
    stage.app.press("Shift+F10");
    stage.app.settle();
    stage.app.window(2);
    let area = stage.app.panel_area();
    let asked = stage.asked();
    let [ShellRequest::OpenMenu(2, ScreenId(1), (x, y))] = asked[..] else { panic!("{asked:?}") };
    assert!(area.contains(dukui::layout::Point::new(f64::from(x), f64::from(y))));
}

#[test]
fn typing_in_spread_says_how_many_match_and_which_enter_shows() {
    let mut stage = open_seven();
    spread(&mut stage);
    stage.app.window(2);
    stage.app.type_text("meander");
    let said = stage.said();
    assert!(said.contains("1 window") && said.contains("Meander, Web"), "{said}");
    assert!(said.contains("Enter shows"), "{said}");
}

#[test]
fn a_window_that_changes_while_something_is_typed_is_searched_again() {
    let mut stage = open_seven();
    spread(&mut stage);
    arrived(&mut stage);
    stage.app.window(2);
    stage.app.type_text("meander");
    stage.app.settle();
    requests(&mut stage);
    let mut windows = seven();
    windows[2].title = "Meander notes".to_owned();
    stage.windows(windows.clone());
    stage.app.settle();
    assert_eq!(requests(&mut stage), ["scene 1 of 6"]);
    stage.app.window(2);
    stage.app.click(Role::ListItem, "Meander notes, Notes");
    assert!(requests(&mut stage).contains(&"Activate(3)".to_owned()), "it is not faded");
}

#[test]
fn a_label_of_spread_gains_not_answering_while_it_is_open() {
    let mut stage = open_seven();
    spread(&mut stage);
    arrived(&mut stage);
    let mut windows = seven();
    windows[2].state = state::STUCK;
    stage.windows(windows);
    stage.app.settle();
    stage.app.window(2);
    stage.app.expect(Role::ListItem, "Suit Yourself, Notes, not answering");
}

/// The screens 1 and 2, with one of the seven windows on the second.
fn on_two_screens() -> Stage {
    let mut stage = Stage::new(&[]);
    stage.app.set_screens(vec![screen(1), screen(2)]);
    let mut windows = seven();
    windows[2].screen = Some(ScreenId(2));
    stage.windows(windows);
    stage.app.settle();
    stage
}

#[test]
fn spread_closes_when_the_screen_with_the_field_goes() {
    let mut stage = on_two_screens();
    spread(&mut stage);
    requests(&mut stage);
    stage.app.set_screens(vec![screen(2)]);
    stage.app.tell_shell(ShellEvent::Screens(vec![screen(2)]));
    stage.app.settle();
    assert_eq!(requests(&mut stage), ["leave 2 200"]);
}

#[test]
fn spread_lays_out_a_screen_that_changes_its_size_again() {
    let mut stage = on_two_screens();
    spread(&mut stage);
    requests(&mut stage);
    let mut smaller = screen(2);
    smaller.size.width = 800;
    smaller.size.height = 600;
    stage.app.tell_shell(ShellEvent::Screens(vec![screen(1), smaller]));
    stage.app.settle();
    assert_eq!(requests(&mut stage), ["scene 2 of 1"]);
}
