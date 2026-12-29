// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Choosing in a collection of files (`.selecting(..)`): the frame drawn
//! around items, presses on the empty part and on headers, check boxes,
//! one press that opens, and the middle button. Each in a list, a table
//! and a grid where they differ.

use std::cell::RefCell;
use std::time::Duration;

use dukui_platform::{Button, PointerKind};

use super::table::{table, table_column};
use crate::access::Role;
use crate::testing::{Direction, Modifiers, TestApp};
use crate::widget::Length;
use crate::{
    Attributes, Commands, Component, Element, GridColumns, IntoElement, Keys, Selecting, Selection,
    SelectionChange, Text, grid_list, list, text,
};

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::new(Seen::default());
}

/// What the files' app holds and was sent.
#[derive(Clone, Debug, Default)]
struct Seen {
    chosen: Vec<u32>,
    opened: Vec<u32>,
    in_tabs: Vec<u32>,
}

fn seen() -> Seen {
    SEEN.with_borrow(Seen::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Choose(SelectionChange<u32>),
    Open(u32),
    OpenInTab(u32),
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        match self {
            Act::Choose(_) => "file.choose",
            Act::Open(_) => "file.open",
            Act::OpenInTab(_) => "file.open-in-tab",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// How the files show.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    List,
    Table,
    Grid,
    /// A grid whose items fill their cells, as a name beside its icon does.
    Filled,
}

struct Files {
    ids: Keys<u32>,
    chosen: Selection<u32>,
    shape: Shape,
    selecting: Selecting,
    sections: bool,
}

impl Files {
    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }

    #[allow(clippy::unused_self)]
    fn sections(&self) -> Vec<(u8, usize)> {
        vec![(0, 2), (1, 4)]
    }
}

fn name(id: u32) -> Text {
    Text::from(format!("File {id}"))
}

impl Component for Files {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        SEEN.with_borrow_mut(|seen| seen.chosen = self.chosen.keys().to_vec());
        let to_tab = |id: u32| (id != 3).then_some(Act::OpenInTab(id));
        // The three have the same options, but no type in common.
        macro_rules! finish {
            ($files:expr) => {{
                let files = $files
                    .selection(&self.chosen, Act::Choose)
                    .on_activate(Act::Open)
                    .on_middle_press(to_tab)
                    .selecting(self.selecting);
                if self.sections {
                    files
                        .sections(Files::sections, |_: &Files, section: &u8| {
                            text(Text::from(format!("Group {section}")))
                        })
                        .collapsible()
                        .accessible_name(Text::verbatim("Files"))
                } else {
                    files.accessible_name(Text::verbatim("Files"))
                }
            }};
        }
        match self.shape {
            Shape::List => {
                finish!(list(Files::ids, |_: &Files, id: &u32| text(name(*id)).into_element()))
            }
            Shape::Table => finish!(table(
                Files::ids,
                [
                    table_column(Text::verbatim("Name"), |_: &Files, id: &u32| text(name(*id))),
                    table_column(Text::verbatim("Size"), |_: &Files, id: &u32| {
                        text(Text::from(format!("{id} KB")))
                    })
                    .width(Length::Fixed(80.0)),
                ],
            )),
            Shape::Grid => finish!(
                grid_list(Files::ids, |_: &Files, id: &u32| text(name(*id)).into_element())
                    .columns(3)
            ),
            Shape::Filled => finish!(
                grid_list(Files::ids, |_: &Files, id: &u32| text(name(*id)).into_element())
                    .columns(GridColumns::Fill(180.0))
            ),
        }
    }

    fn run(&mut self, command: Act, _cx: &mut crate::Cx<Files>) {
        match command {
            Act::Choose(change) => self.chosen.apply(change),
            Act::Open(id) => SEEN.with_borrow_mut(|seen| seen.opened.push(id)),
            Act::OpenInTab(id) => SEEN.with_borrow_mut(|seen| seen.in_tabs.push(id)),
        }
    }
}

/// `count` files in a window of 400 by 300.
fn files(count: u32, shape: Shape, selecting: Selecting) -> TestApp {
    files_in(count, shape, selecting, false)
}

fn files_in(count: u32, shape: Shape, selecting: Selecting, sections: bool) -> TestApp {
    SEEN.with_borrow_mut(|seen| *seen = Seen::default());
    let ids = (1..=count).collect();
    let chosen = Selection::default();
    let mut app = TestApp::showing(Files { ids, chosen, shape, selecting, sections });
    app.resize(400, 300);
    app
}

fn framed() -> Selecting {
    Selecting::new().by_frame()
}

/// The role of what holds a file in `shape`.
fn role_in(shape: Shape) -> Role {
    match shape {
        Shape::List => Role::ListItem,
        Shape::Table => Role::RowHeader,
        Shape::Grid | Shape::Filled => Role::GridCell,
    }
}

/// The edges of the file `id` as `[left, top, right, bottom]`, in points.
fn place(app: &mut TestApp, shape: Shape, id: u32) -> [f64; 4] {
    let found = app.find(role_in(shape), &format!("File {id}")).place();
    let [x, y, width, height] = found.expect("the file shows").map(f64::from);
    [x, y, x + width, y + height]
}

/// Draws a frame from `from` to `to` with `held`, and lets it go.
fn draw(app: &mut TestApp, from: (f64, f64), to: (f64, f64), held: Modifiers) {
    drag(app, from, to, held);
    app.pointer(PointerKind::Button { button: Button::Primary, pressed: false }, to, held);
    app.settle();
}

/// Presses at `from` with `held` and moves to `to` in two steps.
fn drag(app: &mut TestApp, from: (f64, f64), to: (f64, f64), held: Modifiers) {
    app.pointer(PointerKind::Move, from, held);
    app.pointer(PointerKind::Button { button: Button::Primary, pressed: true }, from, held);
    let between = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    app.pointer(PointerKind::Move, between, held);
    app.pointer(PointerKind::Move, to, held);
    app.settle();
}

#[test]
fn a_frame_from_past_a_name_chooses_the_rows_it_touches() {
    for shape in [Shape::List, Shape::Table] {
        let mut app = files(8, shape, framed());
        let [_, top, _, bottom] = place(&mut app, shape, 2);
        let [_, last, _, _] = place(&mut app, shape, 4);
        draw(&mut app, (280.0, f64::midpoint(top, bottom)), (200.0, last + 3.0), Modifiers::NONE);
        assert_eq!(seen().chosen, [2, 3, 4], "{shape:?}");
    }
}

#[test]
fn a_frame_drawn_back_lets_go_of_what_it_left() {
    let mut app = files(8, Shape::List, framed());
    let [_, top, ..] = place(&mut app, Shape::List, 2);
    let [_, far, ..] = place(&mut app, Shape::List, 5);
    let from = (280.0, top + 3.0);
    drag(&mut app, from, (200.0, far + 3.0), Modifiers::NONE);
    assert_eq!(seen().chosen, [2, 3, 4, 5]);
    app.drag_to((200.0, top + 6.0));
    assert_eq!(seen().chosen, [2]);
    app.release_at((200.0, top + 6.0));
    assert_eq!(seen().chosen, [2]);
}

#[test]
fn a_frame_in_a_grid_chooses_the_cells_it_touches_and_no_others() {
    let mut app = files(9, Shape::Grid, framed());
    let [_, _, _, bottom] = place(&mut app, Shape::Grid, 9);
    let [left, ..] = place(&mut app, Shape::Grid, 2);
    let [_, top, _, _] = place(&mut app, Shape::Grid, 5);
    // From the empty part under the last column up to the second row.
    draw(&mut app, (390.0, bottom + 20.0), (left + 5.0, top + 5.0), Modifiers::NONE);
    assert_eq!(seen().chosen, [5, 6, 8, 9]);
}

#[test]
fn ctrl_and_shift_join_a_frame_to_what_was_chosen() {
    let mut app = files(8, Shape::List, framed());
    let [_, two, ..] = place(&mut app, Shape::List, 2);
    let [_, three, ..] = place(&mut app, Shape::List, 3);
    let [_, five, ..] = place(&mut app, Shape::List, 5);
    draw(&mut app, (280.0, two + 3.0), (200.0, three + 3.0), Modifiers::NONE);
    assert_eq!(seen().chosen, [2, 3]);
    // Past the last row, where there is nothing: up over the fifth to the
    // third.
    let below = (280.0, 290.0);
    draw(&mut app, below, (200.0, three + 3.0), Modifiers::CTRL);
    assert_eq!(seen().chosen, [2, 4, 5, 6, 7, 8], "Ctrl takes out what was in");
    draw(&mut app, below, (200.0, five + 3.0), Modifiers::SHIFT);
    assert_eq!(seen().chosen, [2, 4, 5, 6, 7, 8], "Shift only adds");
}

#[test]
fn a_press_on_the_empty_part_lets_go_of_what_is_chosen() {
    for shape in [Shape::List, Shape::Table, Shape::Grid] {
        let mut app = files(3, shape, framed());
        app.click(role_in(shape), "File 2");
        assert_eq!(seen().chosen, [2], "{shape:?}");
        app.right_click_at((200.0, 280.0));
        assert_eq!(seen().chosen, [2], "a menu there keeps it: {shape:?}");
        app.pointer(
            PointerKind::Button { button: Button::Primary, pressed: true },
            (200.0, 280.0),
            Modifiers::CTRL,
        );
        app.release_at((200.0, 280.0));
        assert_eq!(seen().chosen, [2], "so does Ctrl: {shape:?}");
        app.press_at((200.0, 280.0));
        app.release_at((200.0, 280.0));
        assert!(seen().chosen.is_empty(), "{shape:?}");
    }
}

#[test]
fn without_a_frame_the_empty_part_keeps_what_is_chosen() {
    let mut app = files(3, Shape::List, Selecting::new());
    app.click(Role::ListItem, "File 2");
    app.press_at((200.0, 280.0));
    app.drag_to((100.0, 5.0));
    app.release_at((100.0, 5.0));
    assert_eq!(seen().chosen, [2]);
}

#[test]
fn escape_lets_go_of_a_frame_and_then_of_what_is_chosen() {
    let mut app = files(8, Shape::List, framed());
    app.click(Role::ListItem, "File 8");
    let [_, two, ..] = place(&mut app, Shape::List, 2);
    drag(&mut app, (280.0, 290.0), (200.0, two + 3.0), Modifiers::SHIFT);
    assert_eq!(seen().chosen.len(), 7);
    app.press("Escape");
    assert_eq!(seen().chosen, [8], "the frame is gone, and what it added");
    app.drag_to((200.0, two + 30.0));
    app.release_at((200.0, two + 30.0));
    assert_eq!(seen().chosen, [8]);
    app.press("Escape");
    assert!(seen().chosen.is_empty());
}

#[test]
fn space_is_the_windows_where_the_collection_leaves_it() {
    for shape in [Shape::List, Shape::Table, Shape::Grid] {
        let mut app = files(8, shape, framed().leaves_space(true));
        app.click(role_in(shape), "File 2");
        app.press("Space");
        assert_eq!(seen().chosen, [2], "{shape:?}");
        app.press("Ctrl+Space");
        assert!(seen().chosen.is_empty(), "{shape:?}");
        drop(app);
        let mut app = files(8, shape, framed());
        app.click(role_in(shape), "File 2");
        app.press("Space");
        assert!(seen().chosen.is_empty(), "{shape:?}");
    }
}

#[test]
fn a_frame_past_the_edge_scrolls_and_chooses_what_comes() {
    let mut app = files(1_000, Shape::List, framed());
    let [_, two, ..] = place(&mut app, Shape::List, 2);
    drag(&mut app, (280.0, two + 3.0), (200.0, 340.0), Modifiers::NONE);
    let before = seen().chosen.len();
    for _ in 0..40 {
        app.advance(Duration::from_millis(16));
    }
    let after = seen().chosen;
    assert!(after.len() > before + 3, "{before} rows, then {}", after.len());
    assert_eq!(after[0], 2, "the frame stays where it began");
    app.drag_to((200.0, 150.0));
    let still = seen().chosen.len();
    app.advance(Duration::from_millis(200));
    assert_eq!(seen().chosen.len(), still, "and rests with the pointer inside");
}

#[test]
fn a_frame_reads_from_the_other_side_in_a_window_read_from_the_right() {
    let mut app = files(9, Shape::Grid, framed());
    app.set_direction(Direction::RightToLeft);
    let [_, top, right, _] = place(&mut app, Shape::Grid, 2);
    let [.., bottom] = place(&mut app, Shape::Grid, 9);
    // The columns run from the right, so the left edge is past the third.
    draw(&mut app, (4.0, bottom + 20.0), (right - 5.0, top + 5.0), Modifiers::NONE);
    assert_eq!(seen().chosen, [2, 3, 5, 6, 8, 9]);
}

#[test]
fn a_header_chooses_its_section_and_its_arrow_folds_it() {
    let choosing = framed().by_header();
    for shape in [Shape::List, Shape::Table, Shape::Grid] {
        let mut app = files_in(6, shape, choosing, true);
        app.click(Role::Heading, "Group 1");
        assert_eq!(seen().chosen, [3, 4, 5, 6], "{shape:?}");
        app.click_with(Role::Heading, "Group 0", Modifiers::CTRL);
        assert_eq!(seen().chosen.len(), 6, "{shape:?}");
        let place = app.find(Role::Heading, "Group 1").place().expect("the header shows");
        let arrow = (f64::from(place[0]) + 9.0, f64::from(place[1] + place[3] / 2));
        app.press_at(arrow);
        app.release_at(arrow);
        app.expect_none(role_in(shape), "File 4");
        assert_eq!(seen().chosen.len(), 6, "folding chooses nothing: {shape:?}");
    }
}

#[test]
fn ctrl_shift_i_chooses_the_others() {
    let mut app = files(4, Shape::Grid, framed());
    app.click(Role::GridCell, "File 2");
    app.press("Ctrl+Shift+I");
    assert_eq!(seen().chosen, [1, 3, 4]);
}

#[test]
fn a_check_box_puts_a_row_in_the_selection_with_no_key_held() {
    for shape in [Shape::List, Shape::Table] {
        let bare = place(&mut files(4, shape, framed()), shape, 1)[0];
        let mut app = files(4, shape, framed().check_boxes(true));
        let [left, top, _, bottom] = place(&mut app, shape, 1);
        if shape == Shape::Table {
            assert!(left > bare + 10.0, "the first column makes room: {left} after {bare}");
        }
        let middle = f64::midpoint(top, bottom);
        let next = place(&mut app, shape, 3);
        app.press_at((14.0, middle));
        app.release_at((14.0, middle));
        let beside = (14.0, f64::midpoint(next[1], next[3]));
        app.press_at(beside);
        app.release_at(beside);
        assert_eq!(seen().chosen, [1, 3], "{shape:?}");
        app.press_at((14.0, middle));
        app.release_at((14.0, middle));
        assert_eq!(seen().chosen, [3], "{shape:?}");
    }
}

#[test]
fn check_boxes_for_fingers_come_with_the_first_touch() {
    let mut app = files(4, Shape::Table, framed().check_boxes_for_fingers());
    let [bare, top, _, bottom] = place(&mut app, Shape::Table, 1);
    let middle = f64::midpoint(top, bottom);
    app.press_at((14.0, middle));
    app.release_at((14.0, middle));
    assert_eq!(place(&mut app, Shape::Table, 1)[0], bare, "a mouse needs none");
    app.tap_at((60.0, middle));
    let left = place(&mut app, Shape::Table, 1)[0];
    assert!(left > bare + 10.0, "the first column makes room: {left} after {bare}");
    let next = place(&mut app, Shape::Table, 3);
    app.tap_at((14.0, f64::midpoint(next[1], next[3])));
    assert_eq!(seen().chosen, [1, 3]);
}

#[test]
fn a_check_box_is_at_the_corner_of_a_cell() {
    let mut app = files(4, Shape::Grid, framed().check_boxes(true));
    app.click(Role::GridCell, "File 1");
    let [left, top, ..] = place(&mut app, Shape::Grid, 2);
    app.press_at((left + 10.0, top + 10.0));
    app.release_at((left + 10.0, top + 10.0));
    assert_eq!(seen().chosen, [1, 2]);
}

/// Its picture shows each name beside its box, not under it.
#[test]
fn a_cell_that_its_item_fills_makes_room_for_its_check_box() {
    let mut app = files(4, Shape::Filled, framed().check_boxes_for_fingers());
    app.resize(400, 60);
    let [_, top, right, bottom] = place(&mut app, Shape::Filled, 2);
    app.tap_at((right - 4.0, f64::midpoint(top, bottom)));
    let [left, top, _, bottom] = place(&mut app, Shape::Filled, 1);
    app.tap_at((left + 14.0, f64::midpoint(top, bottom)));
    assert_eq!(seen().chosen, [1, 2]);
    app.snapshot("check-boxes-in-filled-cells");
}

/// Presses the file `id` with `held`, away from its check box.
fn press_with(app: &mut TestApp, shape: Shape, id: u32, held: Modifiers) {
    let [_, top, right, bottom] = place(app, shape, id);
    let at = (right - 6.0, f64::midpoint(top, bottom));
    for pressed in [true, false] {
        app.pointer(PointerKind::Button { button: Button::Primary, pressed }, at, held);
    }
    app.settle();
}

#[test]
fn check_boxes_alone_are_pressed_anywhere_on_an_item() {
    for shape in [Shape::List, Shape::Table, Shape::Grid] {
        let mut app = files_in(6, shape, framed().by_header().by_check_boxes(), true);
        let mut press = |id, held| {
            press_with(&mut app, shape, id, held);
            seen().chosen
        };
        assert_eq!(press(1, Modifiers::NONE), [1], "{shape:?}");
        assert_eq!(press(3, Modifiers::NONE), [1, 3], "{shape:?}: the first stays");
        assert_eq!(press(5, Modifiers::SHIFT), [1, 3, 4, 5], "{shape:?}: as the last one");
        assert_eq!(press(4, Modifiers::CTRL), [1, 3, 5], "{shape:?}");
        assert_eq!(press(6, Modifiers::SHIFT), [1, 3], "{shape:?}: out as the last one");
        // Two quick presses are two, and open nothing.
        press(2, Modifiers::NONE);
        assert_eq!(press(2, Modifiers::NONE), [1, 3], "{shape:?}");
        assert_eq!(seen().opened, [0; 0]);
        // The header takes all in, and then all out.
        app.click(Role::Heading, "Group 0");
        assert_eq!(seen().chosen, [1, 2, 3], "{shape:?}");
        app.click(Role::Heading, "Group 0");
        assert_eq!(seen().chosen, [3], "{shape:?}");
        // Neither a press on nothing nor one for a menu changes it.
        app.press_at((200.0, 290.0));
        app.release_at((200.0, 290.0));
        let [left, top, ..] = place(&mut app, shape, 6);
        let at = (left + 4.0, top + 4.0);
        app.pointer(
            PointerKind::Button { button: Button::Secondary, pressed: true },
            at,
            Modifiers::NONE,
        );
        app.settle();
        assert_eq!(seen().chosen, [3], "{shape:?}");
    }
}

#[test]
fn check_boxes_alone_take_the_keys_and_a_frame() {
    let mut app = files(6, Shape::Grid, framed().by_check_boxes());
    press_with(&mut app, Shape::Grid, 2, Modifiers::NONE);
    app.press("Right");
    assert_eq!(seen().chosen, [2], "an arrow selects nothing");
    app.press("Space");
    assert_eq!(seen().chosen, [2, 3]);
    app.press("Escape");
    assert_eq!(seen().chosen, [2, 3]);
    let [_, _, _, bottom] = place(&mut app, Shape::Grid, 6);
    let [left, top, ..] = place(&mut app, Shape::Grid, 6);
    draw(&mut app, (390.0, bottom + 20.0), (left + 5.0, top + 5.0), Modifiers::NONE);
    assert_eq!(seen().chosen, [2, 3, 6], "a frame adds");
    app.snapshot("check-boxes-alone");
}

#[test]
fn one_press_opens_when_the_button_lifts_over_the_file() {
    let mut app = files(4, Shape::List, framed().one_press(true));
    app.click(Role::ListItem, "File 2");
    assert_eq!(seen().opened, [2]);
    app.click(Role::ListItem, "File 2");
    assert_eq!(seen().opened, [2], "the second of two presses is not meant for it");
    app.advance(Duration::from_secs(1));
    let (one, three) =
        (app.middle_of(Role::ListItem, "File 1"), app.middle_of(Role::ListItem, "File 3"));
    app.press_at(one);
    app.release_at(three);
    assert_eq!(seen().opened, [2], "the button lifted elsewhere");
    app.advance(Duration::from_secs(1));
    app.click_with(Role::ListItem, "File 3", Modifiers::CTRL);
    app.click_with(Role::ListItem, "File 4", Modifiers::CTRL);
    assert_eq!(seen().opened, [2]);
    assert!(seen().chosen.ends_with(&[3, 4]), "Ctrl chooses");
}

#[test]
fn the_resting_pointer_chooses_where_one_press_opens() {
    let mut app = files(4, Shape::List, framed().one_press(true));
    app.hover(Role::ListItem, "File 2");
    app.advance(Duration::from_millis(300));
    assert!(seen().chosen.is_empty());
    app.advance(Duration::from_millis(300));
    assert_eq!(seen().chosen, [2]);
    app.hover(Role::ListItem, "File 3");
    app.hover(Role::ListItem, "File 4");
    app.advance(Duration::from_millis(600));
    assert_eq!(seen().chosen, [4], "a file passed over is left");
}

#[test]
fn the_middle_button_sends_its_own_command() {
    for shape in [Shape::List, Shape::Table, Shape::Grid] {
        let mut app = files(4, shape, framed());
        app.middle_click(role_in(shape), "File 2");
        app.middle_click(role_in(shape), "File 3");
        assert_eq!(seen().in_tabs, [2], "the third sends none: {shape:?}");
        assert!(seen().chosen.is_empty() && seen().opened.is_empty(), "{shape:?}");
    }
}

/// The picture of a table with sections: a row chosen by its check box,
/// the pointer on another, and headers that choose their section.
#[test]
fn golden_checked_rows_under_their_headers() {
    let mut app = files_in(6, Shape::Table, framed().by_header().check_boxes(true), true);
    app.resize(400, 260);
    app.click(Role::RowHeader, "File 1");
    app.hover(Role::RowHeader, "File 4");
    app.snapshot("choosing-table");
}

#[test]
fn golden_a_frame_over_cells() {
    let mut app = files(6, Shape::Grid, framed().check_boxes(true));
    app.resize(400, 160);
    let [_, top, right, bottom] = place(&mut app, Shape::Grid, 2);
    let to = (right - 20.0, f64::midpoint(top, bottom));
    drag(&mut app, (380.0, 140.0), to, Modifiers::NONE);
    app.snapshot("choosing-frame");
}
