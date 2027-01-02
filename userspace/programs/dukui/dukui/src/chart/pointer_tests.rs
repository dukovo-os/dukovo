// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Charts under the pointer, and when they are drawn again.

use std::cell::RefCell;
use std::ops::RangeInclusive;
use std::rc::Rc;

use dukui_render::geometry::Vector;

use super::use_tests::{Look, speeds};
use super::{Axis, Legend, Rows, line_mark};
use crate::access::{Action, Role};
use crate::controls::tests::{Cmd, act, shown};
use crate::element::Element;
use crate::layout::{Length, Size};
use crate::testing::TestApp;
use crate::{Component, Cx, IntoElement, Text};

/// The name of the bar chart under it, which is not described.
const BARS: &str = "Bar chart. 0 to 45. 11 to 20, highest at 0.";

/// The place at `part` of the width and in the middle of the chart that is
/// described as "Speed".
fn at(app: &mut TestApp, part: f64) -> (f64, f64) {
    let place = app.find(Role::Chart, "Speed").place().expect("the chart is on screen");
    let [left, top, width, height] = place.map(f64::from);
    (left + part * width, top + 0.4 * height)
}

#[test]
fn a_press_chooses_the_item_nearest_along() {
    let (mut app, seen) = speeds();
    let end = at(&mut app, 0.99);
    app.press_at(end);
    app.release_at(end);
    assert_eq!(seen.borrow().at, Some(45));
    let middle = at(&mut app, 0.5);
    app.press_at(middle);
    app.release_at(middle);
    assert!(matches!(seen.borrow().at, Some(20 | 25)), "{:?}", seen.borrow().at);
}

#[test]
fn the_pointer_over_the_plot_shows_the_values_and_sends_nothing() {
    let (mut app, seen) = speeds();
    assert!(app.surfaces().is_empty());
    app.hover(Role::Chart, "Speed");
    assert_eq!(app.surfaces().len(), 1, "the card of the values");
    assert_eq!(seen.borrow().said, []);
    app.hover(Role::Chart, BARS);
    assert!(app.surfaces().is_empty(), "one row of bars has its value over the bar");
}

#[test]
fn a_drag_over_the_plot_chooses_a_range_from_the_lesser_to_the_greater() {
    let (mut app, seen) = speeds();
    let (from, to) = (at(&mut app, 0.99), at(&mut app, 0.5));
    app.press_at(from);
    app.drag_to(to);
    app.release_at(to);
    let span = seen.borrow().span.clone().expect("a range is chosen");
    assert!((20..=25).contains(span.start()) && *span.end() == 45, "{span:?}");
}

#[test]
fn two_presses_on_an_item_open_it() {
    let (mut app, seen) = speeds();
    app.double_click(Role::Chart, "Speed");
    assert!(matches!(seen.borrow().said.last(), Some(Look::Open(20 | 25))));
}

fn walk(count: u32) -> Rows<(u32, f64)> {
    (0..count).map(|at| (at, f64::from(at % 100))).collect()
}

fn plain(rows: &Rows<(u32, f64)>, height: f64) -> Element<Cmd> {
    chart![line_mark(rows, |one| (one.0, one.1))]
        .x_axis(Axis::x().title(Text::verbatim("Step")))
        .legend(Legend::Hidden)
        .height(Length::Fixed(height))
        .into_element()
}

#[test]
fn the_same_view_of_the_same_rows_is_not_drawn_again() {
    let rows = walk(50);
    let mut window = shown(&plain(&rows, 180.0));
    drop(window.paint());
    drop(window.take_damage());
    window.show(&plain(&rows, 180.0).node);
    window.layout(Size::new(300.0, 200.0));
    assert!(!window.take_damage().window());

    window.show(&plain(&walk(51), 180.0).node);
    window.layout(Size::new(300.0, 200.0));
    assert!(window.take_damage().window(), "other rows are drawn");
}

#[test]
fn a_chart_with_no_items_takes_the_keys_and_the_pointer_and_sends_nothing() {
    let mut window = shown(&plain(&walk(0), 180.0));
    drop(window.paint());
    let sent = act(&mut window, Action::Increment);
    assert!(sent.sent.is_empty());
}

/// A chart of more items than the loop reads by itself.
struct Long(Rows<(u32, f64)>);

impl Component for Long {
    type Command = Look;

    fn view(&self) -> Element<Look> {
        chart![line_mark(&self.0, |one| (one.0, one.1))].height(Length::Fixed(180.0)).into_element()
    }

    fn run(&mut self, _command: Look, _cx: &mut Cx<Long>) {}
}

#[test]
fn a_long_list_is_read_beside_the_loop_and_shown_when_it_is_ready() {
    let mut app = TestApp::showing(Long(walk(30_000)));
    app.settle();
    let said = "Line chart. 0 to 29,999. 0 to 99, highest at 99.";
    app.find(Role::Chart, said).perform(Action::Focus);
    app.press("End");
    assert_eq!(app.find(Role::Chart, said).value(), "29,999, 99");
}

/// A chart of a hundred items that shows a part of them.
struct Part {
    rows: Rows<(u32, f64)>,
    part: Rc<RefCell<Option<RangeInclusive<u32>>>>,
}

impl Component for Part {
    type Command = Look;

    fn view(&self) -> Element<Look> {
        chart![line_mark(&self.rows, |one| (one.0, one.1))]
            .x_visible(self.part.borrow().clone(), Look::Part)
            .overview()
            .describe(Text::verbatim("Speed"))
            .height(Length::Fixed(200.0))
            .into_element()
    }

    fn run(&mut self, command: Look, _cx: &mut Cx<Part>) {
        if let Look::Part(part) = command {
            *self.part.borrow_mut() = Some(part);
        }
    }
}

fn part(of: Option<RangeInclusive<u32>>) -> (TestApp, impl Fn() -> (u32, u32)) {
    let part = Rc::new(RefCell::new(of));
    let app = TestApp::showing(Part { rows: walk(101), part: Rc::clone(&part) });
    let now = move || part.borrow().clone().map_or((0, 100), RangeInclusive::into_inner);
    (app, now)
}

#[test]
fn plus_and_minus_size_the_part_that_shows_and_stop_at_all_of_it() {
    let (mut app, now) = part(Some(40..=60));
    app.find(Role::Chart, "Speed").perform(Action::Focus);
    app.press("=");
    assert_eq!(now(), (42, 58));
    app.press("-");
    assert_eq!(now(), (40, 60));
    for _ in 0..12 {
        app.press("-");
    }
    assert_eq!(now(), (0, 100));
}

#[test]
fn an_arrow_to_an_item_that_does_not_show_moves_the_part() {
    let (mut app, now) = part(Some(40..=60));
    app.find(Role::Chart, "Speed").perform(Action::Focus);
    app.press("End");
    assert_eq!(now(), (80, 100));
    app.press("Home");
    assert_eq!(now(), (0, 20));
}

#[test]
fn a_drag_moves_the_part_with_the_pointer_and_a_sideways_wheel_the_other_way() {
    let (mut app, now) = part(Some(40..=60));
    let (from, to) = (at(&mut app, 0.5), at(&mut app, 0.8));
    app.press_at(from);
    app.drag_to(to);
    app.release_at(to);
    let (first, last) = now();
    assert!(first < 40 && last - first == 20, "{first} to {last}");
    app.scroll(Role::Chart, "Speed", Vector::new(60.0, 0.0));
    assert!(now().0 > first && now().1 - now().0 == 20, "{:?}", now());
    let before = now();
    app.scroll(Role::Chart, "Speed", Vector::new(0.0, 60.0));
    assert_eq!(now(), before, "up and down is for the page");
}

#[test]
fn the_frame_in_the_strip_is_moved_and_sized_by_its_ends() {
    let (mut app, now) = part(Some(40..=60));
    let place = app.find(Role::Chart, "Speed").place().expect("the chart is on screen");
    let [left, top, width, height] = place.map(f64::from);
    // The strip is the last thing in a chart without a legend, and the
    // plot begins after the words of the values.
    let y = top + height - 20.0;
    let plot = left + 0.05 * width;
    let at = |part: f64| (plot + part * (left + width - plot), y);
    app.press_at(at(0.5));
    app.drag_to(at(0.7));
    app.release_at(at(0.7));
    let (first, last) = now();
    assert!((55..=65).contains(&first) && last - first == 20, "{first} to {last}");
}
