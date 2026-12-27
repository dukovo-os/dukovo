// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A grid list whose sections have columns of their own: large cards over
//! small icons, with presses, arrows, a frame and check boxes that find the
//! cells of each.

use std::time::Duration;

use super::{GridColumns, grid_list};
use crate::access::Role;
use crate::testing::TestApp;
use crate::{
    Attributes, Commands, Component, Element, IntoElement, Keys, Selecting, Selection,
    SelectionChange, Text, text,
};

#[derive(Clone, Debug, PartialEq)]
struct Select(SelectionChange<u32>);

impl Commands for Select {
    fn id(&self) -> &'static str {
        "shelf.select"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Group {
    Cards,
    Icons,
}

#[derive(Clone, Copy, Debug, Default)]
struct Options {
    /// Whether the arrows stop at the headers, which then fold.
    folds: bool,
    /// Whether the cells are as wide as they need rather than so many.
    fits: bool,
    checks: bool,
}

/// Four cards, 1 to 4, over the icons 5 to 10.
struct Shelf {
    selection: Selection<u32>,
    options: Options,
}

// A grid calls its methods with the component and the item by reference,
// whether they read them or not.
#[allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]
impl Shelf {
    fn ids(&self) -> Keys<u32> {
        (1..=10).collect()
    }

    fn cell(&self, id: &u32) -> Element<Select> {
        text(format!("Thing {id}")).into_element()
    }

    fn groups(&self) -> Vec<(Group, usize)> {
        vec![(Group::Cards, 4), (Group::Icons, 6)]
    }
}

impl Component for Shelf {
    type Command = Select;

    fn view(&self) -> Element<Select> {
        let options = self.options;
        let shelf = grid_list(Shelf::ids, Shelf::cell)
            .columns(GridColumns::Fill(200.0))
            .selection(&self.selection, Select)
            .selecting(Selecting::new().by_frame().check_boxes(options.checks))
            .sections(Shelf::groups, |_: &Shelf, group: &Group| text(format!("{group:?}")))
            .section_columns(move |group| match group {
                Group::Cards if options.fits => GridColumns::Fill(200.0),
                Group::Cards => GridColumns::Count(2),
                Group::Icons if options.fits => GridColumns::Spread(100.0),
                Group::Icons => GridColumns::Count(4),
            });
        let shelf = if options.folds { shelf.collapsible() } else { shelf };
        shelf.accessible_name(Text::verbatim("Shelf"))
    }

    fn run(&mut self, Select(change): Select, _cx: &mut crate::Cx<Shelf>) {
        self.selection.apply(change);
    }
}

fn showing(options: Options) -> TestApp {
    let mut app = TestApp::showing(Shelf { selection: Selection::default(), options });
    app.resize(400, 300);
    app
}

/// The left, top, right and bottom edges of the cell of the thing `id`.
fn place(app: &mut TestApp, id: u32) -> [i32; 4] {
    let found = app.find(Role::GridCell, &format!("Thing {id}")).place();
    let [left, top, width, height] = found.expect("the cell shows");
    [left, top, left + width, top + height]
}

/// The things that are chosen.
fn chosen(app: &mut TestApp) -> Vec<u32> {
    let is =
        |app: &mut TestApp, id: u32| app.find(Role::GridCell, &format!("Thing {id}")).is_selected();
    (1..=10).filter(|id| is(app, *id)).collect()
}

/// Presses `key` and says which one thing is chosen after it.
fn after(app: &mut TestApp, key: &str) -> u32 {
    app.press(key);
    let chosen = chosen(app);
    assert_eq!(chosen.len(), 1, "one is chosen after {key}: {chosen:?}");
    chosen[0]
}

/// Presses the primary button at `at` and lets it go.
fn click_at(app: &mut TestApp, at: (i32, i32)) {
    let at = (f64::from(at.0), f64::from(at.1));
    app.press_at(at);
    app.release_at(at);
}

/// The left and right edges of the cells of the things `ids`.
fn sides(app: &mut TestApp, ids: std::ops::RangeInclusive<u32>) -> Vec<(i32, i32)> {
    ids.map(|id| place(app, id)).map(|[left, _, right, _]| (left, right)).collect()
}

#[test]
fn each_section_has_its_columns() {
    let mut app = showing(Options::default());
    assert_eq!(sides(&mut app, 1..=4), [(0, 200), (200, 400), (0, 200), (200, 400)]);
    let icons = [(0, 100), (100, 200), (200, 300), (300, 400), (0, 100), (100, 200)];
    assert_eq!(sides(&mut app, 5..=10), icons);
    assert_eq!(place(&mut app, 5)[1], place(&mut app, 8)[1], "four icons stand in a row");
    assert!(place(&mut app, 9)[1] > place(&mut app, 8)[1], "and the others in the next");
    assert_eq!(app.find(Role::GridCell, "Thing 9").position(), Some((9, 10)));
}

#[test]
fn a_press_chooses_the_thing_under_it() {
    let mut app = showing(Options::default());
    for id in [2, 3, 6, 8, 10] {
        app.click(Role::GridCell, &format!("Thing {id}"));
        assert_eq!(chosen(&mut app), [id]);
    }
}

#[test]
fn the_arrows_keep_their_place_across_from_one_section_to_the_next() {
    for folds in [false, true] {
        let mut app = showing(Options { folds, ..Options::default() });
        // A header that folds is a stop between the two sections.
        let over = |app: &mut TestApp, key: &str| {
            if folds {
                app.press(key);
            }
            after(app, key)
        };
        app.click(Role::GridCell, "Thing 2");
        assert_eq!(after(&mut app, "Down"), 4);
        assert_eq!(over(&mut app, "Down"), 8, "under the second card");
        assert_eq!(over(&mut app, "Up"), 4);
        app.click(Role::GridCell, "Thing 3");
        assert_eq!(over(&mut app, "Down"), 6, "under the middle of the first card");
        assert_eq!(after(&mut app, "Down"), 10);
        assert_eq!(after(&mut app, "Up"), 6);
        assert_eq!(over(&mut app, "Up"), 3);
        assert_eq!(after(&mut app, "Up"), 1);
        assert_eq!(after(&mut app, "End"), 10);
        assert_eq!(after(&mut app, "Home"), 1);
    }
}

#[test]
fn a_header_that_is_pressed_keeps_the_place_too() {
    let mut app = showing(Options { folds: true, ..Options::default() });
    app.click(Role::GridCell, "Thing 4");
    let header = app.find_containing(Role::Heading, "Icons").place().expect("the header shows");
    // The first folds the section, and the second unfolds it.
    for _ in 0..2 {
        click_at(&mut app, (header[0] + 10, header[1] + header[3] / 2));
        app.advance(Duration::from_secs(1));
    }
    assert_eq!(after(&mut app, "Down"), 8);
}

#[test]
fn a_frame_chooses_the_cells_of_each_section_it_touches() {
    let mut app = showing(Options::default());
    let [_, top, _, _] = place(&mut app, 3);
    let [_, _, _, bottom] = place(&mut app, 10);
    app.press_at((390.0, f64::from(bottom + 20)));
    let to = (250.0, f64::from(top + 5));
    app.drag_to(to);
    app.release_at(to);
    assert_eq!(chosen(&mut app), [4, 7, 8]);
}

#[test]
fn another_width_changes_the_columns_of_each_section() {
    let mut app = showing(Options { fits: true, ..Options::default() });
    assert_eq!(sides(&mut app, 1..=2), [(0, 200), (200, 400)]);
    assert_eq!(sides(&mut app, 8..=9), [(300, 400), (0, 100)]);
    app.click(Role::GridCell, "Thing 8");
    app.resize(300, 300);
    assert_eq!(sides(&mut app, 1..=2), [(0, 300), (0, 300)]);
    assert_eq!(sides(&mut app, 7..=8), [(200, 300), (0, 100)]);
    assert_eq!(chosen(&mut app), [8]);
    assert_eq!(after(&mut app, "Right"), 9, "the keyboard stays on the thing it was on");
    app.resize(500, 300);
    assert_eq!(sides(&mut app, 1..=2), [(0, 250), (250, 500)]);
    assert_eq!(sides(&mut app, 9..=10), [(400, 500), (0, 100)]);
}

/// Cards make room for their check boxes, and icons have them at a corner.
#[test]
fn golden_check_boxes_in_cards_over_icons() {
    let mut app = showing(Options { fits: true, checks: true, ..Options::default() });
    app.click(Role::GridCell, "Thing 1");
    let [left, top, _, bottom] = place(&mut app, 2);
    click_at(&mut app, (left + 14, i32::midpoint(top, bottom)));
    let [left, top, ..] = place(&mut app, 6);
    click_at(&mut app, (left + 10, top + 10));
    assert_eq!(chosen(&mut app), [1, 2, 6]);
    app.snapshot("check-boxes-in-cards-over-icons");
}

#[test]
#[should_panic(expected = "has `.section_columns` but no `.sections` before it")]
fn columns_by_section_come_after_the_sections() {
    let _: Element<Select> = {
        let things = grid_list(Shelf::ids, Shelf::cell).section_columns(|()| 2);
        things.into_element()
    };
}
