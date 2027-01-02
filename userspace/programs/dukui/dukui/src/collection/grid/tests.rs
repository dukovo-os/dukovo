// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A grid list in a window, as the person uses it: its cells in rows, a
//! click and the arrows choosing one cell, activation, sections and the
//! screen reader's view of it.

use std::cell::{Cell, RefCell};

use super::{GridColumns, grid_list};
use crate::access::Role;
use crate::layout::Length;
use crate::testing::{Direction, Modifiers, TestApp};
use crate::{
    Attributes, Commands, Component, Element, IntoElement, Keys, MarkKind, ScrollMark, Selection,
    SelectionChange, Text, Visible, button, text,
};

thread_local! {
    /// What the icons held at their last view and run.
    static HELD: RefCell<Held> = RefCell::new(Held::default());
    /// How many cells the grid's `cell` method described.
    static CELLS: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Debug, Default)]
struct Held {
    selected: Vec<u32>,
    opened: Vec<u32>,
    seen: Vec<Visible<u32>>,
}

fn held() -> Held {
    HELD.with_borrow(Held::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Icon {
    Select(SelectionChange<u32>),
    Open(u32),
    Seen(Visible<u32>),
    Hide(u32),
    Columns(usize),
}

impl Commands for Icon {
    fn id(&self) -> &'static str {
        match self {
            Icon::Select(_) => "icon.select",
            Icon::Open(_) => "icon.open",
            Icon::Seen(_) => "icon.seen",
            Icon::Hide(_) => "icon.hide",
            Icon::Columns(_) => "icon.columns",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Options {
    sections: bool,
    reports: bool,
    single: bool,
    /// Whether the grid takes the section index, the zoom and a mark.
    aids: bool,
}

struct Icons {
    ids: Keys<u32>,
    selection: Selection<u32>,
    columns: usize,
    options: Options,
}

impl Icons {
    fn new(count: u32, columns: usize, options: Options) -> Icons {
        HELD.with_borrow_mut(|held| *held = Held::default());
        Icons { ids: (1..=count).collect(), selection: Selection::default(), columns, options }
    }

    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }

    // A grid calls its marks' method with the component, read or not.
    #[allow(clippy::unused_self)]
    fn marks(&self) -> Vec<ScrollMark<Icon>> {
        vec![ScrollMark::at_key(6_u32, MarkKind::Change)]
    }

    // A grid calls its sections' method with the component, read or not.
    #[allow(clippy::unused_self)]
    fn sections(&self) -> Vec<(u8, usize)> {
        // Ten thousand icons are a hundred groups of a hundred.
        if self.ids.len() == 10_000 {
            return (0..100).map(|group| (group, 100)).collect();
        }
        vec![(0, 4), (1, 3)]
    }
}

// A grid calls its cell with the item by reference, which a number is.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn icon(_: &Icons, id: &u32) -> Element<Icon> {
    CELLS.with(|cells| cells.set(cells.get() + 1));
    text(format!("Icon {id}")).into_element()
}

impl Component for Icons {
    type Command = Icon;

    fn view(&self) -> Element<Icon> {
        HELD.with_borrow_mut(|held| held.selected = self.selection.keys().to_vec());
        let mut icons = grid_list(Icons::ids, icon)
            .columns(self.columns)
            .selection(&self.selection, Icon::Select)
            .on_activate(Icon::Open);
        if self.options.single {
            icons = icons.single();
        }
        if self.options.reports {
            icons = icons.on_visible(Icon::Seen);
        }
        if self.options.sections {
            let mut grouped = icons.sections(Icons::sections, |_: &Icons, section: &u8| {
                text(format!("Group {section}"))
            });
            if self.options.aids {
                grouped = grouped.section_index().sections_zoom().marks(Icons::marks);
            }
            return grouped.accessible_name(Text::verbatim("Icons"));
        }
        icons.accessible_name(Text::verbatim("Icons"))
    }

    fn run(&mut self, command: Icon, _cx: &mut crate::Cx<Icons>) {
        match command {
            Icon::Select(change) => self.selection.apply(change),
            Icon::Open(id) => HELD.with_borrow_mut(|held| held.opened.push(id)),
            Icon::Seen(visible) => HELD.with_borrow_mut(|held| held.seen.push(visible)),
            Icon::Hide(id) => self.ids = self.ids.iter().copied().filter(|at| *at != id).collect(),
            Icon::Columns(columns) => self.columns = columns,
        }
    }
}

fn showing(count: u32, columns: usize, options: Options) -> TestApp {
    let mut app = TestApp::showing(Icons::new(count, columns, options));
    app.resize(400, 300);
    app
}

/// The left and top edges of the cell of the icon `id`.
fn corner(app: &mut TestApp, id: u32) -> (i32, i32) {
    let place = app.find(Role::GridCell, &format!("Icon {id}")).place().expect("the cell shows");
    (place[0], place[1])
}

#[test]
fn cells_fill_a_row_from_its_start_and_the_next_row_below() {
    let mut app = showing(7, 3, Options::default());
    let (one, two, three, four) =
        (corner(&mut app, 1), corner(&mut app, 2), corner(&mut app, 3), corner(&mut app, 4));
    assert_eq!((one.1, two.1, three.1), (one.1, one.1, one.1), "three cells make a row");
    assert!(one.0 < two.0 && two.0 < three.0);
    assert!(((two.0 - one.0) - (three.0 - two.0)).abs() <= 1, "the columns are equally wide");
    assert_eq!(four.0, one.0, "the fourth cell starts the next row");
    assert!(four.1 > one.1);
}

struct Cards {
    ids: Keys<u32>,
}

impl Cards {
    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }
}

/// A card that is a button, and the second card of three lines of text.
// A grid calls its cell with the item by reference, which a number is.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn card(_: &Cards, id: &u32) -> Element<Icon> {
    if *id == 2 {
        return text(Text::verbatim("Card\nof\nthree")).into_element();
    }
    let hide = button(Icon::Hide(*id)).content(text(Text::verbatim("Hide")));
    hide.accessible_name(Text::verbatim("Hide")).height(Length::Fill)
}

impl Component for Cards {
    type Command = Icon;

    fn view(&self) -> Element<Icon> {
        grid_list(Cards::ids, card)
            .columns(GridColumns::Fill(100.0))
            .row_name(|_: &Cards, id: &u32| Text::from(format!("Card {id}")))
            .accessible_name(Text::verbatim("Cards"))
    }

    fn run(&mut self, command: Icon, _cx: &mut crate::Cx<Cards>) {
        if let Icon::Hide(hidden) = command {
            self.ids = self.ids.iter().copied().filter(|id| *id != hidden).collect();
        }
    }
}

#[test]
fn a_card_that_fills_its_column_is_as_tall_as_the_tallest_beside_it() {
    let mut app = TestApp::showing(Cards { ids: (1..=3).collect() });
    app.resize(400, 300);
    let place = app.find(Role::GridCell, "Card 1").place();
    let [x, y, width, height] = place.expect("the cell shows");
    assert!(height > 40, "the row is three lines high: {height}");
    let foot = (f64::from(x + width / 2), f64::from(y + height - 3));
    app.press_at(foot);
    app.release_at(foot);
    app.expect_none(Role::GridCell, "Card 1");
    app.expect(Role::GridCell, "Card 3");
}

#[test]
fn a_grid_of_no_columns_has_one() {
    let mut app = showing(3, 0, Options::default());
    let (one, two) = (corner(&mut app, 1), corner(&mut app, 2));
    assert_eq!(one.0, two.0);
    assert!(two.1 > one.1);
}

#[test]
fn a_click_selects_the_cell_it_is_on_and_no_other_in_its_row() {
    let mut app = showing(7, 3, Options::default());
    app.click(Role::GridCell, "Icon 2");
    assert_eq!(held().selected, [2]);
    assert!(app.find(Role::GridCell, "Icon 2").is_selected());
    assert!(!app.find(Role::GridCell, "Icon 1").is_selected());
    assert!(!app.find(Role::GridCell, "Icon 3").is_selected());
}

#[test]
fn ctrl_and_shift_clicks_add_cells_and_extend_through_the_rows() {
    let mut app = showing(7, 3, Options::default());
    app.click(Role::GridCell, "Icon 2");
    app.click_with(Role::GridCell, "Icon 6", Modifiers::CTRL);
    assert_eq!(held().selected, [2, 6]);
    app.click(Role::GridCell, "Icon 2");
    app.click_with(Role::GridCell, "Icon 5", Modifiers::SHIFT);
    assert_eq!(held().selected, [2, 3, 4, 5]);
}

#[test]
fn left_and_right_move_between_the_cells_of_a_row_and_stop_at_its_ends() {
    let mut app = showing(7, 3, Options::default());
    app.click(Role::GridCell, "Icon 2");
    app.press("Right");
    assert_eq!(held().selected, [3]);
    app.press("Right");
    assert_eq!(held().selected, [3], "the row ends at its third cell");
    app.press("Left");
    app.press("Left");
    app.press("Left");
    assert_eq!(held().selected, [1]);
}

#[test]
fn up_and_down_move_between_rows_in_the_same_column() {
    let mut app = showing(8, 3, Options::default());
    app.click(Role::GridCell, "Icon 2");
    app.press("Down");
    assert_eq!(held().selected, [5]);
    app.press("Down");
    assert_eq!(held().selected, [8], "the last row holds two cells");
    app.press("Up");
    assert_eq!(held().selected, [5]);
}

#[test]
fn down_into_a_shorter_last_row_lands_on_its_last_cell() {
    let mut app = showing(7, 3, Options::default());
    app.click(Role::GridCell, "Icon 3");
    app.press("Down");
    app.press("Down");
    assert_eq!(held().selected, [7]);
}

#[test]
fn shift_with_an_arrow_extends_from_the_anchor_and_ctrl_moves_without_selecting() {
    let mut app = showing(7, 3, Options::default());
    app.click(Role::GridCell, "Icon 2");
    app.press("Shift+Right");
    app.press("Shift+Down");
    assert_eq!(held().selected, [2, 3, 4, 5, 6]);
    app.press("Ctrl+Left");
    assert_eq!(held().selected, [2, 3, 4, 5, 6]);
    app.press("Space");
    assert_eq!(held().selected, [2, 3, 4, 6], "Space toggles the cell the keyboard is on");
}

#[test]
fn enter_and_a_double_click_activate_the_cell_and_not_its_row() {
    let mut app = showing(7, 3, Options::default());
    app.click(Role::GridCell, "Icon 2");
    app.press("Right");
    app.press("Enter");
    app.double_click(Role::GridCell, "Icon 5");
    assert_eq!(held().opened, [3, 5]);
}

#[test]
fn a_single_selection_grid_keeps_one_cell() {
    let mut app = showing(7, 3, Options { single: true, ..Options::default() });
    app.click(Role::GridCell, "Icon 2");
    app.press("Shift+Right");
    assert_eq!(held().selected, [3]);
}

#[test]
fn the_reader_hears_a_grid_of_cells_each_with_its_place_among_the_items() {
    let mut app = showing(7, 3, Options::default());
    app.expect(Role::Grid, "Icons");
    let mut cell = app.find(Role::GridCell, "Icon 5");
    assert_eq!(cell.position(), Some((5, 7)));
    app.click(Role::GridCell, "Icon 5");
    assert!(app.find(Role::GridCell, "Icon 5").is_selected());
}

#[test]
fn a_section_never_shares_a_row_with_the_next() {
    let mut app = showing(7, 3, Options { sections: true, ..Options::default() });
    let (four, five) = (corner(&mut app, 4), corner(&mut app, 5));
    assert!(five.1 > four.1, "the section of three starts a row of its own");
    assert_eq!(five.0, corner(&mut app, 1).0);
    let group = app.find_containing(Role::Heading, "Group 1").place().expect("the section shows");
    assert!(group[1] < five.1 && group[1] > four.1, "its header comes between the rows");
}

#[test]
fn arrows_stop_at_the_end_of_a_section_s_row() {
    let mut app = showing(7, 3, Options { sections: true, ..Options::default() });
    app.click(Role::GridCell, "Icon 4");
    app.press("Right");
    assert_eq!(held().selected, [4], "the section's row holds one cell");
    app.press("Down");
    assert_eq!(held().selected, [5], "the next section's first row follows");
}

#[test]
fn a_grid_describes_only_the_cells_around_its_view() {
    CELLS.with(Cell::take);
    let mut app = showing(100_000, 4, Options::default());
    app.expect(Role::GridCell, "Icon 1");
    app.expect_none(Role::GridCell, "Icon 50000");
    let described = CELLS.with(Cell::take);
    assert!((1..400).contains(&described), "a screen around the view is described: {described}");
}

#[test]
fn what_is_in_view_is_told_as_the_items_of_the_rows_that_show() {
    let mut app = showing(100, 4, Options { reports: true, ..Options::default() });
    app.settle();
    let seen = held().seen;
    let last = seen.last().expect("the view was reported");
    let shown: Vec<u32> = last.keys().iter().copied().collect();
    assert_eq!(shown.first(), Some(&1));
    assert_eq!(shown.len() % 4, 0, "whole rows of four cells are in view: {shown:?}");
}

/// Seven icons in two sections, with the options of a list's scroll aids.
fn with_aids() -> TestApp {
    showing(7, 3, Options { sections: true, aids: true, ..Options::default() })
}

#[test]
fn a_grid_takes_the_section_index_and_a_press_on_a_link_scrolls_to_its_section() {
    let mut app = with_aids();
    app.expect(Role::List, "Sections");
    app.expect(Role::Link, "Group 0");
    app.click(Role::Link, "Group 1");
    app.expect(Role::GridCell, "Icon 5");
}

#[test]
fn a_grid_takes_marks_and_draws_a_tick_for_each() {
    let mut app = with_aids();
    // Short enough that the grid scrolls, which marks are for.
    app.resize(400, 90);
    let layer = app.scroll_layers().remove(0);
    assert_eq!(layer.marks.len(), 1);
}

#[test]
fn a_grid_zooms_out_to_its_sections() {
    let mut app = with_aids();
    app.press("Ctrl+-");
    app.expect_none(Role::GridCell, "Icon 1");
    app.expect(Role::Heading, "Group 1");
}

/// Presses and lets go the primary button at `x` points across the cell
/// of the icon `id`, at its middle height.
fn click_across(app: &mut TestApp, id: u32, across: i32) {
    let place = app.find(Role::GridCell, &format!("Icon {id}")).place().expect("the cell shows");
    let at = (f64::from(place[0] + across), f64::from(place[1] + place[3] / 2));
    app.press_at(at);
    app.release_at(at);
}

#[test]
fn a_press_at_the_start_of_the_last_cell_selects_it_when_the_index_takes_room() {
    let mut app = with_aids();
    click_across(&mut app, 3, 2);
    assert_eq!(held().selected, [3]);
}

#[test]
fn a_press_at_either_edge_of_a_cell_selects_it_where_text_runs_right_to_left() {
    let mut app = TestApp::showing(Icons::new(60, 3, Options::default()));
    app.set_direction(Direction::RightToLeft);
    app.resize(400, 300);
    let place = app.find(Role::GridCell, "Icon 2").place().expect("the cell shows");
    click_across(&mut app, 2, 2);
    assert_eq!(held().selected, [2], "the cell's end edge");
    click_across(&mut app, 2, place[2] - 2);
    assert_eq!(held().selected, [2], "the cell's start edge");
    click_across(&mut app, 1, 2);
    assert_eq!(held().selected, [1]);
}

#[test]
fn ctrl_and_right_move_the_ring_and_the_reader_s_focus_to_the_next_cell() {
    let mut app = showing(7, 3, Options::default());
    app.click(Role::GridCell, "Icon 1");
    let cell = |app: &mut TestApp, id: u32| {
        app.find(Role::GridCell, &format!("Icon {id}")).place().expect("the cell shows")
    };
    let focus = |app: &mut TestApp| app.focused().and_then(|found| found.place());
    assert_eq!(focus(&mut app), Some(cell(&mut app, 1)), "the reader is on the clicked cell");
    // The ring shows after the keyboard moves the focus and not after a click.
    app.press("Tab Shift+Tab");
    let drawn = |app: &mut TestApp| format!("{:?}", app.scroll_layers().remove(0).content);
    let ring = drawn(&mut app);
    assert!(ring.contains("geometry: Path"), "the ring is drawn");
    app.press("Ctrl+Right");
    assert!(drawn(&mut app) != ring, "the ring moved to the next cell");
    assert_eq!(focus(&mut app), Some(cell(&mut app, 2)), "the reader follows the cell");
    app.press("Ctrl+Left");
    assert_eq!(focus(&mut app), Some(cell(&mut app, 1)), "the reader follows the cell");
    assert_eq!(held().selected, [1], "Ctrl moves without selecting");
}

#[test]
fn the_ring_and_the_reader_follow_the_cell_in_a_right_to_left_grid() {
    let mut app = TestApp::showing(Icons::new(7, 3, Options::default()));
    app.set_direction(Direction::RightToLeft);
    app.resize(400, 300);
    app.click(Role::GridCell, "Icon 1");
    app.press("Ctrl+Left");
    let second = app.find(Role::GridCell, "Icon 2").place();
    assert_eq!(app.focused().and_then(|found| found.place()), second);
}

#[test]
fn an_arrow_after_a_click_shows_the_ring_on_the_cell_it_moves_to() {
    let mut app = showing(7, 3, Options::default());
    app.click(Role::GridCell, "Icon 1");
    // The chosen cell's look is drawn the same on any cell: the ring is
    // what an arrow adds to it.
    let paths = |app: &mut TestApp| {
        format!("{:?}", app.scroll_layers().remove(0).content).matches("geometry: Path").count()
    };
    let clicked = paths(&mut app);
    app.press("Right");
    assert_eq!(paths(&mut app), clicked + 1, "the arrow shows the ring, and the click did not");
}

#[test]
fn the_keyboard_s_cell_follows_its_item_as_others_come_and_go_before_it() {
    let mut app = showing(9, 3, Options::default());
    app.click(Role::GridCell, "Icon 5");
    app.run(Icon::Hide(1));
    app.press("Right");
    assert_eq!(held().selected, [6]);
    // Icon 7 takes the place of the one that goes.
    app.run(Icon::Hide(6));
    app.press("Right");
    assert_eq!(held().selected, [8]);
}

#[test]
fn a_grid_that_gets_other_columns_shows_every_item_in_them() {
    let mut app = showing(7, 3, Options::default());
    app.click(Role::GridCell, "Icon 5");
    for columns in [1_usize, 2, 3] {
        app.run(Icon::Columns(columns));
        let first = corner(&mut app, 1);
        for id in 2..=7_u32 {
            let at = corner(&mut app, id);
            let starts_a_row = (id as usize - 1).is_multiple_of(columns);
            assert_eq!(at.0 == first.0, starts_a_row, "{id} of {columns} columns");
        }
    }
    app.press("Down");
    assert_eq!(held().selected, [7], "the last row has only that one");
}

#[test]
fn a_grid_of_ten_thousand_cards_in_sections_describes_what_is_seen() {
    CELLS.with(Cell::take);
    let mut app = showing(10_000, 4, Options { sections: true, ..Options::default() });
    app.expect(Role::GridCell, "Icon 1");
    app.expect_none(Role::GridCell, "Icon 9000");
    let described = CELLS.with(Cell::take);
    assert!((1..400).contains(&described), "a screen around the view is described: {described}");
}
