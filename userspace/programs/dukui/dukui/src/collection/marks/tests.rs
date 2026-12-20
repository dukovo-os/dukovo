// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list's marks in a window: where their ticks are put, what a click on
//! one and a drag of the thumb do, and what the reader is told.

use std::cell::RefCell;

use super::super::list;
use super::{MarkKind, ScrollMark};
use crate::access::{Action, Role};
use crate::element::{Element, IntoElement};
use crate::render::{Follower, Follows, ScrollLayer};
use crate::testing::{Direction, TestApp};
use crate::{Attributes, Commands, Component, Cx, Keys, Text, text};

thread_local! {
    /// The commands the marks' clicks sent.
    static PICKED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

fn picked() -> Vec<u32> {
    PICKED.with_borrow(Clone::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Entry {
    Pick(u32),
    Hide(u32),
}

impl Commands for Entry {
    fn id(&self) -> &'static str {
        match self {
            Entry::Pick(_) => "entry.pick",
            Entry::Hide(_) => "entry.hide",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// Lines numbered from 1, in a list, with the marks a test gives it.
struct Log {
    lines: Keys<u32>,
    marks: Vec<ScrollMark<Entry>>,
}

impl Log {
    fn lines(&self) -> Keys<u32> {
        self.lines.clone()
    }

    fn scroll_marks(&self) -> Vec<ScrollMark<Entry>> {
        self.marks.clone()
    }
}

impl Component for Log {
    type Command = Entry;

    fn view(&self) -> Element<Entry> {
        list(Log::lines, |_: &Log, line: &u32| text(format!("Line {line}")))
            .marks(Log::scroll_marks)
            .accessible_name(Text::verbatim("Log"))
            .id("log")
            .into_element()
    }

    fn run(&mut self, command: Entry, _cx: &mut Cx<Log>) {
        match command {
            Entry::Pick(line) => PICKED.with_borrow_mut(|picked| picked.push(line)),
            Entry::Hide(line) => {
                self.lines = self.lines.iter().copied().filter(|at| *at != line).collect();
            }
        }
    }
}

fn showing(count: u32, marks: Vec<ScrollMark<Entry>>) -> TestApp {
    PICKED.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Log { lines: (1..=count).collect(), marks });
    app.resize(400, 300);
    app
}

/// The list's layer, as the render thread is given it.
fn layer(app: &mut TestApp) -> ScrollLayer {
    app.scroll_layers().remove(0)
}

/// Where a tick sits along the track as a share of it, `0.0` to `1.0`.
fn share(tick: &Follower, content: u32) -> f64 {
    let Follows::Mark { row, .. } = &tick.follows else { panic!("a mark's tick follows a mark") };
    row / f64::from(content)
}

/// The middle of the layer `follower` is, in points, as it stands when the
/// list is scrolled to its start.
fn middle(follower: &Follower, content: u32, scale: f64) -> (f64, f64) {
    let (x, y) = match &follower.follows {
        Follows::Mark { track, row } => {
            let center = track.start + track.length * row / f64::from(content);
            (follower.x, center)
        }
        Follows::Thumb(track) => (follower.x, track.start + f64::from(follower.size.1) / 2.0),
        _ => panic!("only a tick and a thumb have a middle"),
    };
    ((x + f64::from(follower.size.0) / 2.0) / scale, y / scale)
}

fn scale_of(app: &mut TestApp, layer: &ScrollLayer) -> f64 {
    let place = app.find(Role::List, "Log").place().expect("the list shows");
    f64::from(layer.size.0) / f64::from(place[2])
}

#[test]
fn a_mark_is_placed_by_a_fraction_a_key_or_a_line() {
    let marks = vec![
        ScrollMark::at_line(100, MarkKind::Error),
        ScrollMark::at_key(500_u32, MarkKind::Warning),
        ScrollMark::at_fraction(0.9, MarkKind::Change),
    ];
    let mut app = showing(1_000, marks);
    let layer = layer(&mut app);
    let shares: Vec<f64> = layer.marks.iter().map(|tick| share(tick, layer.length)).collect();
    assert_eq!(shares.len(), 3);
    // Every row is as tall as the first measured, so an item's row is its
    // position's share of the length.
    assert!((shares[0] - 0.1).abs() < 1e-6, "line 100 of 1,000: {shares:?}");
    assert!((shares[1] - 0.499).abs() < 1e-6, "the key 500 is the 500th item: {shares:?}");
    assert!((shares[2] - 0.9).abs() < 1e-6, "{shares:?}");
}

#[test]
fn a_mark_with_no_place_in_the_list_draws_no_tick() {
    let marks = vec![
        ScrollMark::at_key(5_000_u32, MarkKind::Match),
        ScrollMark::at_line(1_000, MarkKind::Match),
        ScrollMark::at_fraction(f64::NAN, MarkKind::Match),
        ScrollMark::at_fraction(2.0, MarkKind::Match),
    ];
    let mut app = showing(1_000, marks);
    let layer = layer(&mut app);
    assert_eq!(layer.marks.len(), 1, "only the fraction past the end is held to it");
    assert!((share(&layer.marks[0], layer.length) - 1.0).abs() < 1e-6);
}

#[test]
fn a_mark_follows_its_item_when_the_items_before_it_go() {
    let marks = vec![ScrollMark::at_key(500_u32, MarkKind::Match)];
    let mut app = showing(1_000, marks);
    let before = share(&layer(&mut app).marks[0], layer(&mut app).length);
    app.run(Entry::Hide(10));
    let after = layer(&mut app);
    assert!(share(&after.marks[0], after.length) < before, "the item moved up a row");
    app.run(Entry::Hide(500));
    assert!(layer(&mut app).marks.is_empty(), "an item that left takes its mark");
}

#[test]
fn a_thousand_matches_draw_no_more_ticks_than_the_track_has_places() {
    let marks = (0..1_000).map(|line| ScrollMark::at_line(line, MarkKind::Match)).collect();
    let mut app = showing(1_000, marks);
    let layer = layer(&mut app);
    let ticks = layer.marks.len();
    assert!(ticks > 10 && ticks <= 75, "a 300 px track has room for 75 ticks: {ticks}");
}

#[test]
fn a_tick_looks_like_the_kind_of_mark_that_matters_most_in_its_place() {
    let marks = vec![
        ScrollMark::at_line(10, MarkKind::Match),
        ScrollMark::at_line(11, MarkKind::Error),
        ScrollMark::at_line(600, MarkKind::Match),
    ];
    let mut app = showing(1_000, marks);
    let layer = layer(&mut app);
    assert_eq!(layer.marks.len(), 2, "lines 10 and 11 share a place");
    assert!(
        !std::sync::Arc::ptr_eq(&layer.marks[0].scene, &layer.marks[1].scene),
        "the shared tick is drawn as the error, the other as a match"
    );
}

#[test]
fn a_repaint_with_the_same_marks_gives_the_ticks_the_scenes_they_had() {
    let marks = vec![ScrollMark::at_line(10, MarkKind::Error)];
    let mut app = showing(1_000, marks);
    let first = layer(&mut app).marks[0].scene.clone();
    let again = layer(&mut app).marks[0].scene.clone();
    assert!(std::sync::Arc::ptr_eq(&first, &again), "the render thread is sent nothing new");
}

#[test]
fn a_click_on_a_tick_scrolls_to_its_mark_and_sends_its_command() {
    let marks = vec![ScrollMark::at_line(699, MarkKind::Error).command(Entry::Pick(700))];
    let mut app = showing(1_000, marks);
    app.expect_none(Role::ListItem, "Line 700");
    let layer = layer(&mut app);
    let scale = scale_of(&mut app, &layer);
    let at = middle(&layer.marks[0], layer.length, scale);
    app.press_at(at);
    app.release_at(at);
    app.expect(Role::ListItem, "Line 700");
    assert_eq!(picked(), [700]);
    let list = app.find(Role::List, "Log").place().expect("the list shows");
    let row = app.find(Role::ListItem, "Line 700").place().expect("the row shows");
    let (row_middle, list_middle) = (row[1] + row[3] / 2, list[1] + list[3] / 2);
    assert!((row_middle - list_middle).abs() <= row[3], "the mark is in the middle of the view");
}

#[test]
fn a_press_on_the_bare_track_moves_a_page_toward_it() {
    let mut app = showing(1_000, vec![ScrollMark::at_line(0, MarkKind::Match)]);
    let layer = layer(&mut app);
    let scale = scale_of(&mut app, &layer);
    let thumb = layer.thumb.as_ref().expect("the bar shows");
    let (x, _) = middle(thumb, layer.length, scale);
    let list = app.find(Role::List, "Log").place().expect("the list shows");
    let low = (x, f64::from(list[1] + list[3]) - 10.0);
    app.press_at(low);
    app.release_at(low);
    let first = app.find(Role::ListItem, "Line 1").place().expect("the row is described");
    assert!(first[1] + first[3] <= list[1], "the first row is above the view: {first:?}");
    // A page of 300 px shows rows 0 to 15, so the next page starts at row 16.
    let page = app.find(Role::ListItem, "Line 17").place().expect("the row shows");
    assert!(page[1] >= list[1] && page[1] < list[1] + first[3], "a page on: {page:?}");
}

#[test]
fn dragging_the_thumb_scrolls_in_step_and_shows_the_label_of_the_place() {
    let marks = vec![
        ScrollMark::at_line(0, MarkKind::Label(Text::verbatim("January"))),
        ScrollMark::at_line(400, MarkKind::Label(Text::verbatim("February"))),
        ScrollMark::at_line(800, MarkKind::Label(Text::verbatim("March"))),
    ];
    let mut app = showing(1_000, marks);
    let layer = layer(&mut app);
    let scale = scale_of(&mut app, &layer);
    let thumb = layer.thumb.as_ref().expect("the bar shows");
    let (x, y) = middle(thumb, layer.length, scale);
    app.expect_none(Role::Label, "January");
    app.press_at((x, y));
    app.drag_to((x, y + 100.0));
    app.expect(Role::Label, "January");
    app.drag_to((x, y + 200.0));
    app.expect(Role::Label, "February");
    app.expect_none(Role::Label, "January");
    app.drag_to((x, y + 260.0));
    app.expect(Role::Label, "March");
    app.release_at((x, y + 260.0));
    app.expect_none(Role::Label, "March");
    app.expect_none(Role::ListItem, "Line 1");
}

/// A thousand lines with a mark at each line named `January` and on,
/// shown from `direction`.
fn showing_in(direction: Direction) -> TestApp {
    PICKED.with_borrow_mut(Vec::clear);
    let marks = vec![ScrollMark::at_line(400, MarkKind::Label(Text::verbatim("February")))];
    let mut app = TestApp::showing(Log { lines: (1..=1_000).collect(), marks });
    app.set_direction(direction);
    app.resize(400, 300);
    app
}

/// The label while the thumb is dragged a way down: its place as
/// `[x, y, width, height]`, and the thumb's middle.
fn dragged_label(app: &mut TestApp) -> ([i32; 4], (f64, f64)) {
    let layer = layer(app);
    let scale = scale_of(app, &layer);
    let thumb = layer.thumb.as_ref().expect("the bar shows");
    let (x, y) = middle(thumb, layer.length, scale);
    app.press_at((x, y));
    app.drag_to((x, y + 200.0));
    let label = app.find(Role::Label, "February").place().expect("the label shows");
    (label, (x, y + 200.0))
}

#[test]
fn the_label_of_the_dragged_thumb_is_as_big_as_its_words_and_beside_the_thumb_toward_the_rows() {
    let mut app = showing_in(Direction::LeftToRight);
    let list = app.find(Role::List, "Log").place().expect("the list shows");
    let (label, (thumb_x, _)) = dragged_label(&mut app);
    assert!(label[2] < list[2] / 2, "the words' width, not the list's: {label:?} in {list:?}");
    assert!(label[3] < list[3] / 4, "the words' height, not the list's: {label:?} in {list:?}");
    assert!(
        f64::from(label[0] + label[2]) <= thumb_x,
        "the label ends before the thumb: {label:?}"
    );
    assert!(label[0] >= list[0], "the label is inside the list: {label:?}");
}

#[test]
fn in_a_right_to_left_list_the_thumb_s_label_is_beside_the_thumb_toward_the_rows() {
    let mut app = showing_in(Direction::RightToLeft);
    let list = app.find(Role::List, "Log").place().expect("the list shows");
    let (label, (thumb_x, _)) = dragged_label(&mut app);
    assert!(thumb_x < f64::from(list[0] + list[2]) / 2.0, "the bar is at the start edge");
    assert!(f64::from(label[0]) >= thumb_x, "the label begins after the thumb: {label:?}");
    assert!(label[0] + label[2] <= list[0] + list[2], "the label is inside the list: {label:?}");
    assert!(label[2] < list[2] / 2, "the words' width, not the list's: {label:?}");
}

#[test]
fn only_the_primary_button_presses_the_bar() {
    let mut app = showing(1_000, Vec::new());
    let layer = layer(&mut app);
    let scale = scale_of(&mut app, &layer);
    let thumb = layer.thumb.as_ref().expect("the bar shows");
    let (x, y) = middle(thumb, layer.length, scale);
    let first = app.find(Role::ListItem, "Line 1").place();
    app.right_click_at((x, y + 100.0));
    assert_eq!(app.find(Role::ListItem, "Line 1").place(), first, "a right press pages nothing");
    app.press_at((x, y + 100.0));
    app.release_at((x, y + 100.0));
    assert_ne!(app.find(Role::ListItem, "Line 1").place(), first, "a primary press pages");
}

#[test]
fn the_reader_gets_a_menu_of_the_scroll_bar_that_counts_the_marks_by_kind() {
    let mut marks: Vec<ScrollMark<Entry>> =
        (0..12).map(|line| ScrollMark::at_line(line * 10, MarkKind::Match)).collect();
    marks.extend((0..3).map(|line| ScrollMark::at_line(500 + line, MarkKind::Error)));
    let mut app = showing(1_000, marks);
    app.expect(Role::Menu, "Marks on the scroll bar");
    app.expect(Role::MenuItem, "3 errors");
    app.expect(Role::MenuItem, "12 matches");
    app.expect_none(Role::MenuItem, "1 warning");
}

#[test]
fn a_menu_item_scrolls_to_the_first_mark_of_its_kind_and_sends_its_command() {
    let marks = vec![
        ScrollMark::at_line(300, MarkKind::Error).command(Entry::Pick(301)),
        ScrollMark::at_line(700, MarkKind::Error).command(Entry::Pick(701)),
    ];
    let mut app = showing(1_000, marks);
    app.find(Role::MenuItem, "2 errors").perform(Action::Default);
    app.expect(Role::ListItem, "Line 301");
    assert_eq!(picked(), [301]);
}

#[test]
fn each_named_place_is_an_item_of_the_menu() {
    let marks = vec![
        ScrollMark::at_line(0, MarkKind::Label(Text::verbatim("January"))),
        ScrollMark::at_line(600, MarkKind::Label(Text::verbatim("February"))),
    ];
    let mut app = showing(1_000, marks);
    app.find(Role::MenuItem, "February").perform(Action::Default);
    app.expect(Role::ListItem, "Line 601");
    app.expect(Role::MenuItem, "January");
}

#[test]
fn a_list_with_no_marks_has_no_menu() {
    let mut app = showing(1_000, Vec::new());
    app.expect_none(Role::Menu, "Marks on the scroll bar");
}
