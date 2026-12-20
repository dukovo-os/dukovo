// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list's index of its sections and zooming out to them, in a window.

use super::super::list;
use super::strip::INDEX_WIDTH;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::render::{Follows, ScrollLayer};
use crate::testing::{Direction, TestApp};
use crate::{Attributes, Commands, Component, Cx, Keys, Text, text};

#[derive(Clone, Debug, PartialEq)]
enum Pick {
    /// Keeps the first so many sections.
    Keep(usize),
}

impl Commands for Pick {
    fn id(&self) -> &'static str {
        "pick.keep"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// Names in sections: five to each of the section names given.
struct Contacts {
    sections: Vec<&'static str>,
    index: bool,
    zoom: bool,
}

impl Contacts {
    fn names(&self) -> Keys<u32> {
        (0..self.sections.len() as u32 * 5).collect()
    }

    fn sections(&self) -> Vec<(usize, usize)> {
        (0..self.sections.len()).map(|section| (section, 5)).collect()
    }

    fn section_name(&self, section: usize) -> &'static str {
        self.sections[section]
    }
}

impl Component for Contacts {
    type Command = Pick;

    fn view(&self) -> Element<Pick> {
        let names = self.sections.clone();
        let mut grouped = list(Contacts::names, move |_: &Contacts, name: &u32| {
            text(format!("{} {}", names[*name as usize / 5], *name % 5 + 1))
        })
        .sections(Contacts::sections, |this: &Contacts, section: &usize| {
            text(this.section_name(*section).to_owned())
        });
        if self.index {
            grouped = grouped.section_index();
        }
        if self.zoom {
            grouped = grouped.sections_zoom();
        }
        grouped.accessible_name(Text::verbatim("Contacts")).id("contacts").into_element()
    }

    fn run(&mut self, command: Pick, _cx: &mut Cx<Contacts>) {
        match command {
            Pick::Keep(sections) => self.sections = LETTERS[..sections].to_vec(),
        }
    }
}

const LETTERS: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z",
];

fn showing(sections: &[&'static str], index: bool, zoom: bool) -> TestApp {
    let mut app = TestApp::showing(Contacts { sections: sections.to_vec(), index, zoom });
    app.resize(400, 600);
    app
}

/// The letters' list in a window laid out from `direction`.
fn letters_in(direction: Direction) -> TestApp {
    let mut app =
        TestApp::showing(Contacts { sections: LETTERS.to_vec(), index: true, zoom: true });
    app.set_direction(direction);
    app.resize(400, 600);
    app
}

fn letters() -> TestApp {
    showing(&LETTERS, true, true)
}

/// Whether the heading `name` is the first thing in the list's view.
fn heads_the_view(app: &mut TestApp, name: &str) -> bool {
    let list = app.find(Role::List, "Contacts").place().expect("the list shows");
    app.find(Role::Heading, name).place().is_some_and(|header| header[1] == list[1])
}

fn layer(app: &mut TestApp) -> ScrollLayer {
    app.scroll_layers().remove(0)
}

#[test]
fn the_strip_is_a_list_of_links_one_for_each_section() {
    let mut app = letters();
    app.expect(Role::List, "Sections");
    for letter in LETTERS {
        app.expect(Role::Link, letter);
    }
}

#[test]
fn the_strip_shows_a_long_name_by_its_first_letter_and_the_link_keeps_the_whole_name() {
    let mut app = showing(&["Today", "Yesterday", "2024"], true, false);
    app.expect(Role::Link, "Yesterday");
    app.expect(Role::Label, "T");
    app.expect(Role::Label, "Y");
    app.expect(Role::Label, "2024");
}

#[test]
fn a_list_without_an_index_has_no_strip_and_its_rows_keep_the_room() {
    let mut app = showing(&LETTERS, false, false);
    app.expect_none(Role::List, "Sections");
    let plain = app.find(Role::ListItem, "A 1").place().expect("the row shows")[2];
    drop(app);
    let mut app = letters();
    let indexed = app.find(Role::ListItem, "A 1").place().expect("the row shows")[2];
    assert_eq!(plain - indexed, INDEX_WIDTH as i32, "the strip takes its width from the rows");
}

#[test]
fn in_a_right_to_left_list_the_strip_is_at_the_start_edge_and_a_press_on_a_link_scrolls() {
    let mut app = letters_in(Direction::RightToLeft);
    let list = app.find(Role::List, "Contacts").place().expect("the list shows");
    let link = app.find(Role::Link, "M").place().expect("the link shows");
    assert!(link[0] < list[0] + list[2] / 4, "the names are at the left edge: {link:?}");
    assert!(link[0] >= list[0], "inside the list: {link:?}");
    app.click(Role::Link, "M");
    assert!(heads_the_view(&mut app, "M"), "a press where the name is picks it");
}

#[test]
fn a_press_on_a_link_scrolls_to_its_section() {
    let mut app = letters();
    app.click(Role::Link, "M");
    assert!(heads_the_view(&mut app, "M"), "the section is at the list's top");
    app.expect(Role::ListItem, "M 1");
    app.expect_none(Role::ListItem, "A 1");
}

#[test]
fn dragging_along_the_strip_scrolls_to_the_section_under_the_pointer() {
    let mut app = letters();
    let middle = |app: &mut TestApp, name: &str| {
        let [x, y, width, height] = app.find(Role::Link, name).place().expect("the link shows");
        (f64::from(x + width / 2), f64::from(y + height / 2))
    };
    let (from, to) = (middle(&mut app, "C"), middle(&mut app, "Q"));
    app.press_at(from);
    assert!(heads_the_view(&mut app, "C"));
    app.drag_to(to);
    assert!(heads_the_view(&mut app, "Q"));
    app.release_at(to);
    app.drag_to(from);
    assert!(heads_the_view(&mut app, "Q"), "the pointer let go, and the strip lets go of it");
}

#[test]
fn with_less_room_each_slot_stands_for_a_run_of_sections_named_by_the_first() {
    let mut app = letters();
    app.resize(400, 200);
    // 200 px holds eleven slots of the 26 sections: A, D, F, ...
    app.expect(Role::Link, "A");
    app.expect(Role::Link, "D");
    app.expect(Role::Link, "F");
    app.expect_none(Role::Link, "B");
    app.expect_none(Role::Link, "C");
    app.click(Role::Link, "F");
    assert!(heads_the_view(&mut app, "F"));
}

#[test]
fn the_keyboard_reaches_the_links_after_the_list_and_enter_scrolls_to_one() {
    let mut app = letters();
    app.click(Role::ListItem, "A 1");
    app.press("Tab");
    assert_eq!(app.focused().map(|focused| focused.text()), Some("A".into()));
    app.press("Tab");
    app.press("Tab");
    assert_eq!(app.focused().map(|focused| focused.text()), Some("C".into()));
    app.press("Enter");
    assert!(heads_the_view(&mut app, "C"));
}

#[test]
fn the_highlight_is_a_layer_that_names_where_each_section_starts_and_its_slot() {
    let mut app = letters();
    let layer = layer(&mut app);
    let highlight = layer.index.expect("the strip has a highlight");
    let Follows::Index(sections) = &highlight.follows else { panic!("the index follows sections") };
    assert_eq!(sections.len(), 26);
    assert!(sections.windows(2).all(|pair| pair[0].start < pair[1].start));
    let step = sections[1].at - sections[0].at;
    assert!(sections.windows(2).all(|pair| (pair[1].at - pair[0].at - step).abs() < 1e-9));
    assert_eq!(sections[0].start, 0.0);
    let overlap = f64::from(highlight.size.1) - step;
    assert!((0.0..1.0).contains(&overlap), "a slot's height, to a whole pixel: {overlap}");
}

#[test]
fn zoom_out_shows_only_the_headers_and_picking_one_zooms_back_in_there() {
    let mut app = letters();
    app.press("Ctrl+-");
    app.expect_none(Role::ListItem, "A 1");
    app.expect(Role::Heading, "A");
    app.expect(Role::Heading, "Z");
    app.expect_none(Role::Link, "A");
    app.click(Role::Heading, "N");
    app.expect(Role::ListItem, "N 1");
    assert!(heads_the_view(&mut app, "N"));
    app.expect(Role::Link, "A");
}

#[test]
fn zoom_out_is_a_grid_the_arrows_move_over_and_enter_picks_from() {
    let mut app = letters();
    app.press("Ctrl+-");
    app.press("Left");
    for _ in 0..3 {
        app.press("Right");
    }
    app.press("Enter");
    assert!(
        heads_the_view(&mut app, "D"),
        "three cells along from the first, which Left did not leave"
    );
    app.press("Ctrl+-");
    app.press("Down");
    app.press("Enter");
    // A 400 px wide grid has five columns of 80 px.
    assert!(heads_the_view(&mut app, "I"), "a row down from the section in view, D");
}

#[test]
fn escape_zooms_back_in_where_the_list_was() {
    let mut app = letters();
    app.click(Role::Link, "M");
    app.press("Ctrl+-");
    app.press("Escape");
    assert!(heads_the_view(&mut app, "M"));
    app.expect(Role::ListItem, "M 1");
}

#[test]
fn a_list_that_does_not_zoom_ignores_zoom_out() {
    let mut app = showing(&LETTERS, true, false);
    app.press("Ctrl+-");
    app.expect(Role::ListItem, "A 1");
}

#[test]
fn a_zoomed_out_list_has_no_scroll_layer_for_the_render_thread() {
    let mut app = letters();
    app.click(Role::Link, "M");
    assert_eq!(app.scroll_layers().len(), 1);
    app.press("Ctrl+-");
    assert!(app.scroll_layers().is_empty(), "the grid is drawn into the window's scene");
    app.press("Escape");
    assert_eq!(app.scroll_layers().len(), 1, "the rows scroll on the render thread again");
}

/// The reader's focus: where its place is, if it is on a widget that shows.
fn focus(app: &mut TestApp) -> Option<[i32; 4]> {
    app.focused().and_then(|found| found.place())
}

#[test]
fn a_zoomed_out_list_that_loses_all_its_items_shows_its_rows_when_they_return() {
    let mut app = letters();
    app.press("Ctrl+-");
    app.run(Pick::Keep(0));
    app.press("End");
    app.run(Pick::Keep(4));
    app.expect(Role::ListItem, "A 1");
}

#[test]
fn the_reader_is_on_the_section_the_keyboard_is_on_in_the_zoomed_out_grid() {
    let mut app = letters();
    app.press("Ctrl+-");
    assert_eq!(focus(&mut app), app.find(Role::Heading, "A").place());
    app.press("Right");
    assert_eq!(focus(&mut app), app.find(Role::Heading, "B").place());
}

#[test]
fn the_keyboard_stays_on_a_section_when_the_sections_drop_away_beneath_it() {
    let mut app = letters();
    app.press("Ctrl+-");
    app.press("End");
    app.run(Pick::Keep(3));
    assert_eq!(focus(&mut app), app.find(Role::Heading, "C").place());
    app.press("Right");
    assert_eq!(focus(&mut app), app.find(Role::Heading, "C").place(), "the last section");
}

#[test]
fn in_a_right_to_left_list_the_zoomed_out_grid_starts_at_the_right_and_the_arrows_follow_it() {
    let mut app = letters_in(Direction::RightToLeft);
    app.press("Ctrl+-");
    let (a, b) = (
        app.find(Role::Heading, "A").place().expect("A shows"),
        app.find(Role::Heading, "B").place().expect("B shows"),
    );
    assert!(a[0] > b[0], "the first section is at the right");
    for _ in 0..3 {
        app.press("Left");
    }
    app.press("Enter");
    assert!(heads_the_view(&mut app, "D"), "Left goes to the next section where text runs left");
    app.press("Ctrl+-");
    app.click(Role::Heading, "N");
    assert!(heads_the_view(&mut app, "N"), "a press on a cell picks the section drawn there");
}
