// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A column browser in a window, as the person uses it: its widths and
//! scroll, its handles, Left and Right between lists, and what the screen
//! reader is told.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use reading::tree::{Node, Role as Reader, Tree};

use super::{browser_column, column_browser};
use crate::access::{Action, Role};
use crate::layout::Length;
use crate::testing::{Direction, Modifiers, TestApp};
use crate::{
    Attributes, Commands, Component, Element, IntoElement, Keys, Selection, SelectionChange, Text,
    col, list, text,
};

thread_local! {
    /// The widths the app was told, in order.
    static TOLD: RefCell<Vec<(&'static str, f64)>> = const { RefCell::new(Vec::new()) };
}

fn told() -> Vec<(&'static str, f64)> {
    TOLD.with_borrow(Clone::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Files {
    Show(Vec<&'static str>),
    Select(&'static str, SelectionChange<u32>),
    Width(&'static str, f64),
}

impl Commands for Files {
    fn id(&self) -> &'static str {
        match self {
            Files::Show(_) => "files.show",
            Files::Select(..) => "files.select",
            Files::Width(..) => "files.width",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

struct Folders {
    shown: Vec<&'static str>,
    ids: Keys<u32>,
    /// Each list's own, by its name.
    selections: HashMap<&'static str, Selection<u32>>,
}

impl Folders {
    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }

    /// The column of `key`: `beach` is a preview with nothing to focus,
    /// `tools` has two lists, and the others have one.
    fn column(&self, key: &'static str) -> Element<Files> {
        match key {
            "beach" => text(Text::verbatim("A picture of the beach")).into_element(),
            "tools" => col![self.list("copy"), self.list("move")].into_element(),
            _ => self.list(key),
        }
    }

    fn list(&self, name: &'static str) -> Element<Files> {
        list(Folders::ids, move |_: &Folders, id: &u32| text(format!("{name} {id}")))
            .selection(&self.selections[name], move |change| Files::Select(name, change))
            .accessible_name(Text::data(name))
            .height(Length::Fixed(120.0))
            .into_element()
    }
}

impl Component for Folders {
    type Command = Files;

    fn view(&self) -> Element<Files> {
        let columns = self.shown.iter().map(|&key| {
            let column = browser_column(key, self.column(key)).label(Text::data(key));
            if key == "home" { column.width(200.0) } else { column }
        });
        column_browser(columns).on_resize(Files::Width).into_element()
    }

    fn run(&mut self, command: Files, _cx: &mut crate::Cx<Folders>) {
        match command {
            Files::Show(shown) => self.shown = shown,
            Files::Select(name, change) => {
                self.selections.entry(name).or_default().apply(change);
            }
            Files::Width(key, width) => TOLD.with_borrow_mut(|told| told.push((key, width))),
        }
    }
}

const THREE: [&str; 3] = ["home", "photos", "beach"];

fn showing(shown: &[&'static str], width: u32) -> TestApp {
    TOLD.with_borrow_mut(Vec::clear);
    let folders = Folders {
        shown: shown.to_vec(),
        ids: (1..=4).collect(),
        selections: ["home", "photos", "music", "copy", "move"]
            .map(|name| (name, Selection::default()))
            .into(),
    };
    let mut app = TestApp::showing(folders);
    app.resize(width, 300);
    app
}

/// Lets a glide run its course.
fn glide(app: &mut TestApp) {
    for _ in 0..30 {
        app.advance(Duration::from_millis(16));
    }
}

/// The left edge and width of the column `name`.
fn across(app: &mut TestApp, name: &str) -> (i32, i32) {
    let place = app.find(Role::Group, name).place().expect("the column shows");
    (place[0], place[2])
}

fn handle(name: &str) -> String {
    format!("Resize the {name} column")
}

fn focus_handle(app: &mut TestApp, name: &str) {
    app.find(Role::Separator, &handle(name)).perform(Action::Focus);
}

/// The name of what has the focus: a list whose keyboard has no row yet
/// by the list's own.
fn focused(app: &mut TestApp) -> String {
    app.focused().map_or_default(|found| found.text())
}

/// Whether the row `name` of a list has the focus.
fn on_row(app: &mut TestApp, name: &str) -> bool {
    app.find(Role::ListItem, name).has_focus()
}

#[test]
fn columns_keep_their_widths_and_the_last_fills_the_room() {
    let mut app = showing(&THREE, 800);
    assert_eq!(across(&mut app, "home"), (0, 200));
    assert_eq!(across(&mut app, "photos"), (201, 220));
    assert_eq!(across(&mut app, "beach"), (422, 377));
}

#[test]
fn a_column_added_at_the_end_scrolls_into_sight_and_the_scroll_comes_back() {
    let mut app = showing(&["home"], 400);
    app.run(Files::Show(THREE.to_vec()));
    glide(&mut app);
    let (at, width) = across(&mut app, "beach");
    assert_eq!(at + width + 1, 400, "the new column is at the end of the room");
    assert!(across(&mut app, "home").0 < 0);

    app.run(Files::Show(vec!["home"]));
    glide(&mut app);
    assert_eq!(across(&mut app, "home"), (0, 399));
}

#[test]
fn the_scroll_glides_to_a_new_column() {
    let mut app = showing(&["home", "photos"], 400);
    app.run(Files::Show(THREE.to_vec()));
    app.advance(Duration::from_millis(16));
    app.advance(Duration::from_millis(48));
    let under_way = across(&mut app, "beach").0;
    glide(&mut app);
    let arrived = across(&mut app, "beach").0;
    assert!(under_way > arrived, "{under_way} is still short of {arrived}");
}

#[test]
fn with_reduced_motion_the_scroll_is_there_at_once() {
    let mut app = showing(&["home", "photos"], 400);
    app.set_reduce_motion(true);
    app.run(Files::Show(THREE.to_vec()));
    let (at, width) = across(&mut app, "beach");
    assert_eq!(at + width + 1, 400);
}

#[test]
fn shift_turns_the_wheel_sideways_and_the_wheel_alone_does_not() {
    let mut app = showing(&THREE, 400);
    let at = app.middle_of(Role::Group, "home");
    let wheel = dukui_platform::PointerKind::Scroll {
        x: 0.0,
        y: 2.0,
        precise: false,
        phase: dukui_platform::ScrollPhase::Update,
    };
    app.pointer(wheel, at, Modifiers::NONE);
    app.settle();
    assert_eq!(across(&mut app, "home").0, 0);
    app.pointer(wheel, at, Modifiers::SHIFT);
    app.settle();
    assert!(across(&mut app, "home").0 < 0);
}

#[test]
fn a_handle_that_gets_the_focus_brings_its_own_column_into_sight() {
    let mut app = showing(&["home", "photos", "music"], 400);
    app.set_reduce_motion(true);
    focus_handle(&mut app, "home");
    assert_eq!(across(&mut app, "home").0, 0);
}

#[test]
fn a_press_that_drags_nothing_tells_nothing() {
    let mut app = showing(&["home", "photos"], 800);
    focus_handle(&mut app, "photos");
    app.run(Files::Show(vec!["home", "photos", "music"]));
    app.run(Files::Show(vec!["home", "photos"]));
    let from = app.middle_of(Role::Separator, &handle("home"));
    app.press_at(from);
    app.release_at(from);
    assert_eq!(told(), []);
}

#[test]
fn a_column_wider_than_the_room_leaves_the_handle_in_sight() {
    let mut app = showing(&["home", "photos"], 160);
    app.set_reduce_motion(true);
    focus_handle(&mut app, "home");
    let handle = app.find(Role::Separator, &handle("home")).place().expect("the handle shows");
    assert!(handle[0] >= 0 && handle[0] + handle[2] <= 160, "{handle:?}");
}

#[test]
fn a_drag_moves_a_column_and_tells_the_app_once() {
    let mut app = showing(&THREE, 800);
    let from = app.middle_of(Role::Separator, &handle("home"));
    app.press_at(from);
    app.drag_to((from.0 + 30.0, from.1));
    assert_eq!(across(&mut app, "home").1, 230, "the drag moves the column live");
    app.drag_to((from.0 + 50.0, from.1));
    assert_eq!(told(), [], "nothing is told while the drag goes on");
    app.release_at((from.0 + 50.0, from.1));
    assert_eq!(across(&mut app, "home").1, 250);
    assert_eq!(across(&mut app, "photos").0, 251);
    assert_eq!(told(), [("home", 250.0)]);
}

#[test]
fn a_column_stops_at_its_least_width() {
    let mut app = showing(&THREE, 800);
    let from = app.middle_of(Role::Separator, &handle("home"));
    app.drag_by(from, crate::layout::Vector::new(-500.0, 0.0));
    assert_eq!(across(&mut app, "home").1, 96);
    assert_eq!(told(), [("home", 96.0)]);
}

#[test]
fn a_column_narrowed_at_the_scrolls_end_stays_under_the_pointer() {
    let mut app = showing(&["home", "photos", "music"], 400);
    app.set_reduce_motion(true);
    focus_handle(&mut app, "music");
    let from = app.middle_of(Role::Separator, &handle("photos"));
    app.press_at(from);
    app.drag_to((from.0 - 20.0, from.1));
    app.drag_to((from.0 - 40.0, from.1));
    app.release_at((from.0 - 40.0, from.1));
    assert_eq!(told(), [("photos", 180.0)]);
}

#[test]
fn a_double_press_puts_the_width_back() {
    let mut app = showing(&THREE, 800);
    let from = app.middle_of(Role::Separator, &handle("home"));
    app.drag_by(from, crate::layout::Vector::new(50.0, 0.0));
    app.advance(Duration::from_secs(1));
    app.double_click(Role::Separator, &handle("home"));
    assert_eq!(across(&mut app, "home").1, 200);
    assert_eq!(told(), [("home", 250.0), ("home", 200.0)]);
}

#[test]
fn the_arrows_move_a_handle_by_16() {
    let mut app = showing(&THREE, 800);
    focus_handle(&mut app, "home");
    app.press("Right");
    assert_eq!(across(&mut app, "home").1, 216);
    app.press("Left");
    app.press("Left");
    assert_eq!(across(&mut app, "home").1, 184);
    assert_eq!(told(), [("home", 216.0), ("home", 200.0), ("home", 184.0)]);
}

#[test]
fn a_handle_takes_the_focus_with_tab() {
    let mut app = showing(&["home"], 800);
    app.press("Tab");
    assert!(app.find(Role::Separator, &handle("home")).has_focus());
}

#[test]
fn the_last_handle_goes_no_narrower_than_the_room_and_shows_where_it_went() {
    let mut app = showing(&["home", "photos"], 800);
    app.set_reduce_motion(true);
    focus_handle(&mut app, "photos");
    app.press("Left");
    assert_eq!(told(), [], "the column fills the room, so nothing changes");
    app.press("Right");
    let (at, width) = across(&mut app, "photos");
    assert_eq!((width, at + width + 1), (614, 800), "its end stays in sight");
}

#[test]
fn a_width_is_kept_while_its_column_is_away() {
    let mut app = showing(&THREE, 800);
    focus_handle(&mut app, "photos");
    app.press("Right");
    app.run(Files::Show(vec!["home"]));
    app.run(Files::Show(THREE.to_vec()));
    glide(&mut app);
    assert_eq!(across(&mut app, "photos").1, 236);
}

#[test]
fn left_and_right_move_between_columns_and_stop_at_the_ends() {
    let mut app = showing(&["home", "photos", "beach"], 800);
    app.click(Role::ListItem, "home 2");
    app.press("Left");
    assert!(on_row(&mut app, "home 2"), "there is no column before the first");
    app.press("Right");
    assert_eq!(focused(&mut app), "photos");
    app.press("Down");
    app.press("Down");
    app.press("Down");
    app.press("Left");
    assert!(on_row(&mut app, "home 2"));
    app.press("Right");
    assert!(on_row(&mut app, "photos 3"), "the list keeps its place");
    app.press("Right");
    assert!(on_row(&mut app, "photos 3"), "a preview takes no focus");
}

#[test]
fn a_column_gives_the_focus_back_to_the_widget_that_had_it() {
    let mut app = showing(&["home", "tools"], 800);
    app.click(Role::ListItem, "home 1");
    app.press("Right");
    assert_eq!(focused(&mut app), "copy", "the first that takes it");
    app.press("Tab");
    app.press("Left");
    assert!(on_row(&mut app, "home 1"));
    app.press("Right");
    assert_eq!(focused(&mut app), "move", "the one that had it last");
}

#[test]
fn right_to_left_the_columns_and_the_arrows_are_mirrored() {
    let mut app = showing(&["home", "photos"], 800);
    app.set_direction(Direction::RightToLeft);
    assert_eq!(across(&mut app, "home"), (600, 200));
    app.click(Role::ListItem, "home 1");
    app.press("Right");
    assert!(on_row(&mut app, "home 1"));
    app.press("Left");
    assert_eq!(focused(&mut app), "photos");
    focus_handle(&mut app, "home");
    app.press("Left");
    assert_eq!(across(&mut app, "home"), (584, 216));
}

#[test]
fn right_to_left_a_column_that_gets_the_focus_scrolls_into_sight() {
    let mut app = showing(&["home", "photos", "music"], 400);
    app.set_direction(Direction::RightToLeft);
    app.set_reduce_motion(true);
    app.click(Role::ListItem, "home 1");
    app.press("Left");
    app.press("Left");
    assert_eq!(focused(&mut app), "music");
    assert_eq!(across(&mut app, "music").0, 1);
    app.press("Right");
    app.press("Right");
    assert_eq!(across(&mut app, "home"), (200, 200));
}

/// The group under `node` whose first child is named `first`.
fn group_holding<'t>(tree: &'t Tree, node: &'t Node, first: &str) -> Option<&'t Node> {
    let child = |id: &u32| tree.node(*id);
    let holds = node.role == Reader::Group
        && node.children.first().and_then(child).is_some_and(|child| child.name == first);
    if holds {
        return Some(node);
    }
    node.children.iter().filter_map(child).find_map(|child| group_holding(tree, child, first))
}

#[test]
fn the_screen_reader_hears_a_group_of_labeled_columns_in_order() {
    let mut app = showing(&THREE, 800);
    app.settle();
    let tree = app.tree();
    let labels = |id: u32| {
        let node = tree.node(id).expect("a child is in the tree");
        (node.role, node.name.clone())
    };
    let browser = group_holding(tree, tree.root().expect("the window is read"), "home")
        .expect("the browser is a group");
    let children: Vec<(Reader, String)> =
        browser.children.iter().take(3).map(|child| labels(*child)).collect();
    assert_eq!(children, THREE.map(|name| (Reader::Group, name.to_owned())));
    assert_eq!(app.find(Role::Separator, &handle("home")).value(), "200");
}

#[test]
fn at_200_percent_in_a_small_window_the_columns_scroll_within_it() {
    let mut app = showing(&THREE, 640);
    app.resize(640, 480);
    app.set_text_size(200);
    app.set_reduce_motion(true);
    assert_eq!(across(&mut app, "home"), (0, 400), "widths grow with the text");
    app.click(Role::ListItem, "home 1");
    app.press("Right");
    let (at, width) = across(&mut app, "photos");
    assert!(at >= 0 && at + width <= 640, "{at} and {width} are in the window");
}

#[test]
fn golden_three_columns() {
    let mut app = showing(&["home", "photos", "music"], 700);
    app.click(Role::ListItem, "home 2");
    app.press("Right");
    app.press("Down");
    app.settle();
    app.snapshot("column-browser");
}
