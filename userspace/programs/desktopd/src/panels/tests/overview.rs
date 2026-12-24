// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktops' overview, the taskbar's desktops button and their menus in
//! the stand-in for the window server.

use dukui::shell::{SceneKind, SceneTold, ShellDesktops, WindowLayout};

use super::*;

/// The settings of the drawing: three desktops with names.
const NAMED: &str =
    r#"{"desktops": {"DP-1": [{"name": "Work"}, {"name": "Server"}, {"name": "Music"}]}}"#;

/// The windows of the drawing: their app and title.
const WINDOWS: [(&str, &str); 3] = [
    ("terminal", "Terminal"),
    ("photos", "Documents - Atlas"),
    ("web", "Dukovo plan - Web browser"),
];

fn three() -> Vec<ShellWindow> {
    let places = [(20, 60), (430, 60), (840, 60)];
    let windows = WINDOWS.iter().zip(places).enumerate();
    windows
        .map(|(at, (&(app, title), (x, y)))| ShellWindow {
            title: title.to_owned(),
            place: (x, y, 400, 270),
            used: (3 - at) as u32,
            ..window(at as u64 + 1, app)
        })
        .collect()
}

/// The list of `windows` with `count` desktops on screen 1, of which
/// `shown` shows.
pub(super) fn listed(stage: &mut Stage, windows: Vec<ShellWindow>, count: u32, shown: u32) {
    let row = (0..count).map(|at| at + 1).collect();
    let layouts = vec![
        WindowLayout::Halves,
        WindowLayout::TwoThirds,
        WindowLayout::Quarters,
        WindowLayout::Stacked,
    ];
    let desktops = vec![ShellDesktops { screen: ScreenId(1), row, shown, arranged: true, layouts }];
    let list = ShellList { windows, desktops };
    stage.app.tell_shell(ShellEvent::Windows(Arc::new(list)));
    stage.app.settle();
}

/// A desktop with the windows of the drawing on the first of `count`.
fn with_desktops(settings: &str, count: u32) -> Stage {
    let mut stage = Stage::with(settings);
    listed(&mut stage, three(), count, 0);
    stage.asked();
    stage
}

fn drawing() -> Stage {
    with_desktops(NAMED, 3)
}

fn open(stage: &mut Stage) {
    stage.key(ShellKeyKind::Overview, 0);
    stage.app.settle();
    stage.app.tell_shell(ShellEvent::Scene(ScreenId(1), SceneTold::Arrived));
    stage.app.settle();
    stage.app.window(2);
}

/// What was asked of the window server since the last call, in short.
fn requests(stage: &mut Stage) -> Vec<String> {
    stage
        .asked()
        .into_iter()
        .map(|request| match request {
            ShellRequest::Scene(_, SceneKind::Overview, step) => {
                format!("overview of {}", step.targets.len())
            }
            ShellRequest::LeaveScene(..) => "leave".to_owned(),
            ShellRequest::EndScene(_) => "end".to_owned(),
            ShellRequest::ShowDesktop(_, to) => format!("show {to}"),
            ShellRequest::NameDesktop(_, at, name) => format!("name {at} {name}"),
            ShellRequest::AddDesktop(_) => "add".to_owned(),
            ShellRequest::CloseDesktop(_, at) => format!("close desktop {at}"),
            ShellRequest::MoveDesktop(_, from, to) => format!("desktop {from} to {to}"),
            ShellRequest::Arrange(_, layout) => format!("arrange {layout:?}"),
            request => format!("{request:?}"),
        })
        .collect()
}

#[test]
fn the_overview_is_drawn_as_in_the_drawing() {
    pictures("overview", drawing, open);
}

#[test]
fn the_field_that_names_a_desktop_is_drawn_in_place_of_its_name() {
    let mut stage = drawing();
    open(&mut stage);
    stage.app.press("F2");
    stage.app.settle();
    stage.app.snapshot("overview-naming");
}

#[test]
fn super_tab_opens_the_overview_as_two_lists_and_closes_it_again() {
    let mut stage = drawing();
    open(&mut stage);
    assert_eq!(requests(&mut stage), ["overview of 3"]);
    stage.app.expect(Role::List, "Windows");
    stage.app.expect(Role::List, "Desktops");
    stage.app.expect(Role::ListItem, "Terminal, Terminal");
    stage.app.expect(Role::ListItem, "Work, 3 windows, present");
    stage.app.expect(Role::ListItem, "Server, 0 windows");
    stage.app.expect(Role::Button, "New desktop");
    stage.key(ShellKeyKind::Overview, 0);
    assert_eq!(requests(&mut stage), ["leave"]);
    stage.app.tell_shell(ShellEvent::Scene(ScreenId(1), SceneTold::Left));
    assert_eq!(stage.open(), 2);
}

#[test]
fn a_press_on_a_desktop_goes_there_and_closes_and_a_window_s_press_shows_it() {
    let mut stage = drawing();
    open(&mut stage);
    stage.asked();
    stage.app.click(Role::ListItem, "Music, 0 windows");
    assert_eq!(requests(&mut stage), ["end", "show 2"]);
    assert_eq!(stage.open(), 2);
    open(&mut stage);
    stage.asked();
    stage.app.click(Role::ListItem, "Documents - Atlas, Photos");
    assert_eq!(requests(&mut stage), ["Activate(2)", "leave"]);
}

#[test]
fn a_typed_name_is_told_to_the_window_server_and_kept() {
    let mut stage = drawing();
    open(&mut stage);
    stage.app.press("F2");
    stage.app.settle();
    stage.app.window(2);
    stage.app.type_text("Mail");
    stage.asked();
    stage.app.press("Enter");
    stage.app.settle();
    let told = requests(&mut stage);
    assert_eq!(told, ["name 0 Mail", "name 1 Server", "name 2 Music"]);
    let names = serde_json::json!([{"name": "Mail"}, {"name": "Server"}, {"name": "Music"}]);
    assert_eq!(stage.settings()["desktops"]["DP-1"], names);
    stage.app.window(2);
    stage.app.expect(Role::ListItem, "Mail, 3 windows, present");
}

#[test]
fn escape_in_the_field_leaves_the_name_and_the_overview_open() {
    let mut stage = drawing();
    open(&mut stage);
    stage.app.press("F2");
    stage.app.settle();
    stage.app.window(2);
    stage.app.type_text("x");
    stage.asked();
    stage.app.press("Escape");
    assert_eq!(requests(&mut stage), Vec::<String>::new());
    stage.app.window(2);
    stage.app.expect(Role::ListItem, "Work, 3 windows, present");
}

#[test]
fn a_sign_in_makes_the_named_desktops_again_and_tells_their_names() {
    let mut stage = Stage::with(NAMED);
    stage.asked();
    listed(&mut stage, Vec::new(), 1, 0);
    assert_eq!(requests(&mut stage), ["add", "add", "name 0 Work"]);
    listed(&mut stage, Vec::new(), 3, 0);
    assert_eq!(requests(&mut stage), ["name 0 Work", "name 1 Server", "name 2 Music"]);
}

#[test]
fn keys_move_the_choice_which_is_said_and_the_menu_key_opens_a_desktop_s_menu() {
    let mut stage = drawing();
    open(&mut stage);
    stage.app.press("Down");
    assert_eq!(stage.said(), "Work, 3 windows, present");
    stage.app.window(2);
    stage.app.press("Right");
    assert_eq!(stage.said(), "Server, 0 windows");
    stage.asked();
    stage.app.window(2);
    stage.app.press("Delete");
    assert_eq!(requests(&mut stage), ["close desktop 1"]);
    stage.app.window(2);
    stage.app.press("PageDown");
    assert_eq!(requests(&mut stage), ["show 1"]);
    stage.app.window(2);
    stage.app.press("Shift+F10");
    stage.app.settle();
    stage.app.expect(Role::MenuItem, "Go to it");
}

#[test]
fn a_desktop_s_menu_is_drawn_and_its_lines_do_what_they_say() {
    let mut stage = drawing();
    open(&mut stage);
    stage.app.right_click(Role::ListItem, "Server, 0 windows");
    stage.app.settle();
    stage.app.snapshot("menu-desktop");
    stage.asked();
    stage.app.click(Role::MenuItem, "Move it left");
    stage.app.settle();
    assert_eq!(requests(&mut stage), ["desktop 1 to 0"]);
}

#[test]
fn the_button_has_a_dot_for_each_desktop_once_there_are_two() {
    let mut stage = with_desktops("{}", 1);
    stage.app.expect_none(Role::Button, "Desktop 1, Super+Tab");
    listed(&mut stage, three(), 3, 0);
    stage.app.expect(Role::Button, "Desktop 1, Super+Tab");
    stage.app.snapshot("taskbar-desktops");
}

#[test]
fn many_desktops_are_counted_in_words() {
    let mut stage = with_desktops("{}", 12);
    listed(&mut stage, three(), 12, 2);
    stage.app.snapshot("taskbar-desktops-many");
}

#[test]
fn a_press_of_the_button_opens_the_overview_and_the_wheel_steps() {
    let mut stage = drawing();
    stage.app.scroll(Role::Button, "Work, Super+Tab", dukui::layout::Vector::new(0.0, 60.0));
    assert_eq!(requests(&mut stage), ["show 1"]);
    stage.app.click(Role::Button, "Work, Super+Tab");
    assert_eq!(stage.open(), 3);
    assert_eq!(requests(&mut stage), ["overview of 3"]);
}

#[test]
fn the_button_s_menu_lists_the_desktops_and_name_this_one_opens_the_field() {
    let mut stage = drawing();
    stage.app.set_screen(0, 760, 1280, 760);
    stage.app.right_click(Role::Button, "Work, Super+Tab");
    stage.app.settle();
    stage.app.expect(Role::MenuItem, "New desktop");
    stage.app.expect(Role::MenuItem, "See every desktop");
    stage.app.snapshot("menu-desktops");
    stage.app.click(Role::MenuItem, "Name this one...");
    assert_eq!(stage.open(), 3);
    stage.app.window(2);
    stage.app.expect(Role::TextField, "Name of the desktop");
}

#[test]
fn the_taskbar_s_menu_arranges_the_windows() {
    let mut stage = drawing();
    stage.app.set_screen(0, 760, 1280, 760);
    // An empty part of the taskbar.
    stage.app.right_click_at((700.0, 20.0));
    stage.app.settle();
    stage.app.expect(Role::MenuItem, "See every window");
    stage.app.snapshot("menu-taskbar");
    stage.app.click(Role::MenuItem, "Arrange the windows");
    stage.app.settle();
    stage.app.snapshot("menu-layouts");
    stage.app.click(Role::MenuItem, "Quarters");
    assert_eq!(requests(&mut stage), ["arrange Some(Quarters)"]);
}

#[test]
fn in_a_language_read_from_the_right_the_row_is_mirrored_and_presses_go_by_it() {
    let mut stage = drawing();
    stage.look((Scheme::Dark, 100, Direction::RightToLeft));
    open(&mut stage);
    stage.asked();
    stage.app.click(Role::ListItem, "Music, 0 windows");
    assert_eq!(requests(&mut stage), ["end", "show 2"]);
}

#[test]
fn a_window_dragged_onto_a_desktop_moves_there() {
    let mut stage = drawing();
    open(&mut stage);
    stage.asked();
    let mut middle = |name: &str| {
        let place = stage.app.find(Role::ListItem, name).place().unwrap();
        let [left, top, width, height] = place.map(f64::from);
        Point::new(left + width / 2.0, top + height / 2.0)
    };
    let (from, to) = (middle("Terminal, Terminal"), middle("Server, 0 windows"));
    stage.app.drag_by((from.x, from.y), to - from);
    let asked = requests(&mut stage);
    assert_eq!(asked[1], "MoveTo(1, ScreenId(1), 1)", "{asked:?}");
}

#[test]
fn the_first_choice_is_said_and_so_is_a_desktop_that_takes_its_place_or_is_new() {
    let mut stage = drawing();
    open(&mut stage);
    assert_eq!(stage.said(), "Terminal, Terminal");
    stage.app.press("Down Right");
    assert_eq!(stage.said(), "Server, 0 windows");
    // Server is closed: the next has its place.
    let rest = |stage: &mut Stage, row: Vec<u32>| {
        let desktops = vec![ShellDesktops {
            screen: ScreenId(1),
            row,
            shown: 0,
            arranged: false,
            layouts: Vec::new(),
        }];
        let list = ShellList { windows: three(), desktops };
        stage.app.tell_shell(ShellEvent::Windows(Arc::new(list)));
        stage.app.settle();
    };
    rest(&mut stage, vec![1, 3]);
    assert_eq!(stage.said(), "Music, 0 windows");
    rest(&mut stage, vec![1, 3, 4]);
    assert_eq!(stage.said(), "Desktop 3, 0 windows");
}

#[test]
fn a_private_window_in_the_overview_says_that_its_contents_are_hidden() {
    let mut stage = drawing();
    let mut windows = three();
    windows[1].state = state::PRIVATE;
    listed(&mut stage, windows, 3, 0);
    open(&mut stage);
    stage.app.expect(Role::ListItem, "Documents - Atlas, Photos, contents hidden");
    stage.app.advance(std::time::Duration::from_secs(1));
    stage.app.settle();
    stage.app.snapshot("overview-private");
}

#[test]
fn an_overview_that_takes_the_place_of_spread_ends_its_scenes_on_the_other_screens() {
    let mut stage = drawing();
    stage.app.set_screens(vec![screen(1), screen(2)]);
    let mut windows = three();
    windows[2].screen = Some(ScreenId(2));
    listed(&mut stage, windows, 3, 0);
    stage.key(ShellKeyKind::Spread, 0);
    stage.app.settle();
    stage.asked();
    stage.key(ShellKeyKind::Overview, 0);
    stage.app.settle();
    let asked = stage.asked();
    let ended = asked.iter().filter_map(|request| match request {
        ShellRequest::EndScene(screen) => Some(screen.0),
        _ => None,
    });
    assert_eq!(ended.collect::<Vec<_>>(), [2], "{asked:?}");
}

#[test]
fn spread_of_an_empty_desktop_ends_the_scene_of_the_overview_before_it() {
    let mut stage = drawing();
    listed(&mut stage, Vec::new(), 3, 0);
    open(&mut stage);
    stage.asked();
    stage.key(ShellKeyKind::Spread, 0);
    stage.app.settle();
    assert_eq!(requests(&mut stage), ["end"]);
}

#[test]
fn two_steps_of_the_wheel_in_one_event_go_two_desktops_on_with_one_request() {
    let mut stage = drawing();
    let down = dukui::layout::Vector::new(0.0, 90.0);
    stage.app.scroll(Role::Button, "Work, Super+Tab", down);
    assert_eq!(requests(&mut stage), ["show 2"]);
}

#[test]
fn a_desktop_s_menu_in_a_row_read_from_the_right_moves_it_the_way_it_says() {
    let mut stage = drawing();
    stage.look((Scheme::Dark, 100, Direction::RightToLeft));
    open(&mut stage);
    stage.app.right_click(Role::ListItem, "Server, 0 windows");
    stage.app.settle();
    stage.asked();
    stage.app.click(Role::MenuItem, "Move it left");
    stage.app.settle();
    assert_eq!(requests(&mut stage), ["desktop 1 to 2"]);
}
