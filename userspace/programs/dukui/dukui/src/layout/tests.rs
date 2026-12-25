// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layout kinds in a window: lines and their overflow order, grids,
//! wraps, stacks, overlays, scrolls and layouts of an app's own, with
//! mirroring, snapping and transforms.

use crate::element::{Element, IntoElement};
use crate::layout::{
    Align, Anchor, Children, Constraints, Layout, Length, Point, Rect, Size, Space, Vector, grid,
    grid_auto, layout, scroll, spacer,
};
use crate::log;
use crate::widget::probe::{probe, reading};
use crate::widget::wheel;
use crate::window_tree::WindowTree;
use crate::window_tree::env::{DesktopStyle, Direction, Env};
use crate::window_tree::pass::overflow;

type E = Element<()>;

fn shown_in(env: Env, element: &E, width: f64, height: f64) -> WindowTree {
    let mut window = WindowTree::new(env);
    window.show(&element.node);
    window.layout(Size::new(width, height));
    window
}

fn shown(element: &E, width: f64, height: f64) -> WindowTree {
    shown_in(Env::for_tests(), element, width, height)
}

/// The tests' environment with `change` made to it.
fn env(change: impl FnOnce(&mut Env)) -> Env {
    let mut env = Env::for_tests();
    change(&mut env);
    env
}

fn right_to_left() -> Env {
    env(|env| env.direction = Direction::RightToLeft)
}

fn place(window: &WindowTree, path: &[usize]) -> Rect {
    window.node(path).expect("the path names a node").place
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect::new(Point::new(x, y), Size::new(width, height))
}

#[test]
fn a_column_stacks_its_children_with_the_related_gap() {
    let window = shown(&col![probe(50.0, 20.0), probe(30.0, 10.0)], 200.0, 100.0);
    assert_eq!(place(&window, &[]), rect(0.0, 0.0, 200.0, 100.0));
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 50.0, 20.0));
    assert_eq!(place(&window, &[1]), rect(0.0, 27.0, 30.0, 10.0), "7 px apart");
}

#[test]
fn an_element_left_out_takes_no_gap() {
    let column = |between: Option<E>| {
        shown(&col![probe(50.0, 20.0), between, probe(30.0, 10.0)], 200.0, 100.0)
    };
    assert_eq!(place(&column(None), &[2]), rect(0.0, 27.0, 30.0, 10.0), "7 px after the first");
    let sizeless = column(Some(probe(0.0, 0.0)));
    assert_eq!(place(&sizeless, &[2]).top(), 34.0, "an element of no size takes its gap");

    let row = row![None::<E>, probe(20.0, 10.0), None::<E>].spacing(4.0);
    assert_eq!(place(&shown(&row, 200.0, 10.0), &[1]).left(), 0.0);

    let wrapped = |view: &E| place(&shown(view, 200.0, 100.0), &[view_end(view)]);
    let with = wrap![probe(50.0, 20.0), None::<E>, probe(30.0, 20.0)];
    let without = wrap![probe(50.0, 20.0), probe(30.0, 20.0)];
    assert_eq!(wrapped(&with), wrapped(&without));
}

/// The place of the last child of `view`.
fn view_end(view: &E) -> usize {
    view.node.children.len() - 1
}

#[test]
fn buttons_of_a_row_share_it_without_the_one_left_out() {
    let window = shown(&button_row![probe(20.0, 10.0), None::<E>], 200.0, 20.0);
    let alone = shown(&button_row![probe(20.0, 10.0)], 200.0, 20.0);
    assert_eq!(place(&window, &[0]), place(&alone, &[0]));
}

#[test]
fn a_row_centers_its_children_across_its_height() {
    let window = shown(&row![probe(50.0, 20.0), probe(30.0, 10.0)], 200.0, 40.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 10.0, 50.0, 20.0));
    assert_eq!(place(&window, &[1]), rect(57.0, 15.0, 30.0, 10.0));
}

#[test]
fn spacing_takes_a_space_or_pixels() {
    let window =
        shown(&col![probe(10.0, 10.0), probe(10.0, 10.0)].spacing(Space::Section), 100.0, 100.0);
    assert_eq!(place(&window, &[1]).top(), 26.0, "a section is 16 px");
    let window = shown(
        &col![probe(10.0, 10.0), probe(10.0, 10.0)].spacing(2.0).padding(Space::Tight),
        100.0,
        100.0,
    );
    assert_eq!(place(&window, &[0]), rect(3.0, 3.0, 10.0, 10.0), "padding is inside the place");
    assert_eq!(place(&window, &[1]).top(), 15.0);
}

#[test]
fn fill_and_share_split_what_is_left() {
    let window = shown(
        &row![
            probe(40.0, 10.0),
            probe(0.0, 10.0).width(Length::Fill),
            probe(0.0, 10.0).width(Length::Share(2)),
        ]
        .spacing(0.0),
        160.0,
        10.0,
    );
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 40.0, 10.0));
    assert_eq!(place(&window, &[1]), rect(40.0, 0.0, 40.0, 10.0));
    assert_eq!(place(&window, &[2]), rect(80.0, 0.0, 80.0, 10.0));
}

#[test]
fn the_largest_shares_split_a_row_without_passing_u32() {
    let most = || probe(0.0, 10.0).width(Length::Share(u32::MAX));
    let window = shown(&row![most(), most()].spacing(0.0), 200.0, 10.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 100.0, 10.0));
    assert_eq!(place(&window, &[1]), rect(100.0, 0.0, 100.0, 10.0));
}

#[test]
fn a_smallest_width_holds_while_the_others_share() {
    let window = shown(
        &row![
            probe(0.0, 10.0).width(Length::Fill).min_width(70.0),
            probe(0.0, 10.0).width(Length::Fill)
        ]
        .spacing(0.0),
        100.0,
        10.0,
    );
    assert_eq!(place(&window, &[0]).width(), 70.0);
    assert_eq!(place(&window, &[1]), rect(70.0, 0.0, 30.0, 10.0));
}

#[test]
fn a_spacer_takes_the_room_left_over() {
    let window =
        shown(&row![probe(20.0, 10.0), spacer(), probe(30.0, 10.0)].spacing(0.0), 200.0, 10.0);
    assert_eq!(place(&window, &[1]).width(), 150.0);
    assert_eq!(place(&window, &[2]), rect(170.0, 0.0, 30.0, 10.0));
}

#[test]
fn text_shortens_before_anything_is_clipped() {
    // "aaaa bbbb" is 63 px on one line; wrapped it is 28 by 30.
    let window = shown(&row![reading("aaaa bbbb"), probe(60.0, 16.0)].spacing(0.0), 100.0, 40.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 5.0, 28.0, 30.0));
    assert_eq!(place(&window, &[1]), rect(28.0, 12.0, 60.0, 16.0));
    assert!(log::take().is_empty(), "nothing is clipped");
}

/// Expects one line in the log: that a `kind` does not fit, as `how` says,
/// with the place in the code that made it.
#[track_caller]
fn expect_clipped(kind: &str, how: &str) {
    let lines = log::take();
    let [line] = &lines[..] else { panic!("one line, not {lines:?}") };
    assert!(line.starts_with(&format!("{kind}, made at dukui/")), "{line}");
    assert!(line.ends_with(how), "{line}");
}

#[test]
fn shrink_children_are_clipped_from_the_end_and_logged_once() {
    let view = || row![probe(60.0, 10.0), probe(60.0, 10.0)].spacing(0.0);
    let mut window = shown(&view(), 100.0, 10.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 60.0, 10.0));
    assert_eq!(place(&window, &[1]), rect(60.0, 0.0, 40.0, 10.0));
    let end = window.node(&[1]).unwrap();
    assert_eq!(overflow(end), Some(Size::new(60.0, 10.0)), "the end is clipped");
    expect_clipped("probe", "needs 60.0 by 10.0 px and has 40.0 by 10.0; it is clipped");
    window.layout(Size::new(90.0, 10.0));
    assert_eq!(place(&window, &[1]).width(), 30.0);
    assert!(log::take().is_empty(), "an element is logged once");
}

#[test]
fn a_higher_shrink_priority_keeps_its_length_longer() {
    let window = shown(
        &row![probe(60.0, 10.0), probe(60.0, 10.0).shrink_priority(1)].spacing(0.0),
        100.0,
        10.0,
    );
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 40.0, 10.0));
    assert_eq!(place(&window, &[1]), rect(40.0, 0.0, 60.0, 10.0));
    assert_eq!(log::take().len(), 1, "the clipped child is logged");
}

#[test]
fn fixed_lengths_are_never_clipped_so_the_line_overflows() {
    let fixed = || probe(60.0, 10.0).width(Length::Fixed(60.0));
    let window = shown(&row![fixed(), fixed()].spacing(0.0), 100.0, 10.0);
    assert_eq!(place(&window, &[1]), rect(60.0, 0.0, 60.0, 10.0));
    assert_eq!(overflow(window.node(&[]).unwrap()), Some(Size::new(120.0, 10.0)));
    expect_clipped("row", "needs 120.0 by 10.0 px and has 100.0 by 10.0; it is clipped");
}

/// A layout that measures its first child under three widths.
struct Restless;

impl Layout for Restless {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        for width in [10.0, 20.0, 30.0] {
            children.measure(0, Constraints::width(width));
        }
        room.min
    }

    fn place(&self, _bounds: Rect, _children: &mut Children<'_>) {}
}

#[test]
#[should_panic(
    expected = "probe was asked its size under a third set of constraints in one layout"
)]
fn a_third_set_of_constraints_fails_a_debug_build() {
    shown(&layout(Restless, [probe(5.0, 5.0)]), 100.0, 100.0);
}

/// Children in a diagonal, each at its own data's offset when it has one.
struct Diagonal {
    mirrors: bool,
}

impl Layout for Diagonal {
    fn size(&self, room: Constraints, _children: &mut Children<'_>) -> Size {
        room.max
    }

    fn place(&self, _bounds: Rect, children: &mut Children<'_>) {
        let step = children.space(Space::Related);
        for index in 0..children.len() {
            let along = children.data::<f64>(index).copied().unwrap_or(index as f64 * step);
            let size = children.measure(index, Constraints::loose(Size::new(50.0, 50.0)));
            children.place(index, Point::new(along, along), size);
        }
    }

    fn mirrors(&self) -> bool {
        self.mirrors
    }
}

#[test]
fn a_layout_of_its_own_places_by_data_and_mirrors_unless_it_says_not() {
    let view = |mirrors| {
        layout(
            Diagonal { mirrors },
            [
                probe(10.0, 10.0).key(0),
                probe(10.0, 10.0).key(1),
                probe(10.0, 10.0).key(2).layout_data(40.0_f64),
            ],
        )
    };
    let window = shown(&view(true), 100.0, 100.0);
    assert_eq!(place(&window, &[1]), rect(7.0, 7.0, 10.0, 10.0), "a step of the related space");
    assert_eq!(place(&window, &[2]), rect(40.0, 40.0, 10.0, 10.0), "at its data");
    let window = shown_in(right_to_left(), &view(true), 100.0, 100.0);
    assert_eq!(place(&window, &[1]), rect(83.0, 7.0, 10.0, 10.0));
    let window = shown_in(right_to_left(), &view(false), 100.0, 100.0);
    assert_eq!(place(&window, &[1]), rect(7.0, 7.0, 10.0, 10.0));
}

#[test]
fn a_button_row_orders_its_buttons_by_the_desktop_style() {
    let view = || button_row![probe(40.0, 10.0), probe(30.0, 10.0)];
    let window = shown(&view(), 200.0, 10.0);
    assert_eq!(place(&window, &[0]), rect(123.0, 0.0, 40.0, 10.0), "Horizon: the default first");
    assert_eq!(place(&window, &[1]), rect(170.0, 0.0, 30.0, 10.0));
    let meridian = env(|env| env.style = DesktopStyle::Meridian);
    let window = shown_in(meridian, &view(), 200.0, 10.0);
    assert_eq!(place(&window, &[1]), rect(123.0, 0.0, 30.0, 10.0), "Meridian: the default last");
    assert_eq!(place(&window, &[0]), rect(160.0, 0.0, 40.0, 10.0));
}

#[test]
fn right_to_left_mirrors_and_keep_direction_holds() {
    let view = || row![probe(50.0, 10.0), probe(30.0, 10.0)].spacing(0.0);
    let window = shown_in(right_to_left(), &view(), 200.0, 10.0);
    assert_eq!(place(&window, &[0]), rect(150.0, 0.0, 50.0, 10.0));
    assert_eq!(place(&window, &[1]), rect(120.0, 0.0, 30.0, 10.0));
    let window = shown_in(right_to_left(), &view().keep_direction(), 200.0, 10.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 50.0, 10.0));
    assert_eq!(place(&window, &[1]), rect(50.0, 0.0, 30.0, 10.0));
}

#[test]
fn places_snap_to_device_pixels_at_every_scale() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let env = env(|env| env.scale = scale);
        let thirds = row![
            probe(0.0, 10.0).width(Length::Fill),
            probe(0.0, 10.0).width(Length::Fill),
            probe(0.0, 10.0).width(Length::Fill),
        ]
        .spacing(0.0)
        .padding(0.3);
        let window = shown_in(env, &thirds, 100.0, 10.6);
        let places: Vec<Rect> = (0..3).map(|index| place(&window, &[index])).collect();
        for place in &places {
            for edge in [place.left(), place.top(), place.right(), place.bottom()] {
                let device = edge * scale;
                assert!((device - device.round()).abs() < 1e-9, "{edge} at {scale}");
            }
        }
        for pair in places.windows(2) {
            assert!((pair[0].right() - pair[1].left()).abs() < 1e-9, "neighbors meet at {scale}");
        }
    }
}

#[test]
fn a_grid_spans_columns_and_aligns_its_cells() {
    let view = grid([Length::Fixed(50.0), Length::Fill])
        .rows(vec![
            vec![probe(20.0, 10.0).span(2, 1)],
            vec![probe(20.0, 10.0).cell_align(Align::End), probe(30.0, 10.0)],
        ])
        .spacing(0.0)
        .line_spacing(0.0);
    let window = shown(&view, 200.0, 100.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 200.0, 10.0));
    assert_eq!(place(&window, &[1]), rect(30.0, 10.0, 20.0, 10.0));
    assert_eq!(place(&window, &[2]), rect(50.0, 10.0, 150.0, 10.0));
}

#[test]
fn an_automatic_grid_fits_as_many_columns_as_it_can() {
    let tiles = (0..5).map(|index| probe(10.0, 10.0 + f64::from(index)).key(index));
    let window = shown(&grid_auto(60.0, tiles).spacing(0.0).line_spacing(0.0), 200.0, 100.0);
    let lefts: Vec<f64> = (0..5).map(|index| place(&window, &[index]).left()).collect();
    let tops: Vec<f64> = (0..5).map(|index| place(&window, &[index]).top()).collect();
    assert_eq!(lefts, [0.0, 67.0, 133.0, 0.0, 67.0], "three columns of 66.7");
    assert_eq!(tops, [0.0, 0.0, 0.0, 12.0, 12.0], "a row is as tall as its tallest tile");
}

#[test]
fn a_wrap_starts_a_new_line_when_the_next_child_does_not_fit() {
    let view = wrap![probe(60.0, 10.0), probe(60.0, 20.0), probe(60.0, 10.0)]
        .spacing(0.0)
        .line_spacing(0.0);
    let window = shown(&view, 150.0, 100.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 5.0, 60.0, 10.0), "centered in its line");
    assert_eq!(place(&window, &[1]), rect(60.0, 0.0, 60.0, 20.0));
    assert_eq!(place(&window, &[2]), rect(0.0, 20.0, 60.0, 10.0));
}

#[test]
fn a_stack_stretches_its_children_unless_they_align() {
    let window =
        shown(&stack![probe(50.0, 20.0), probe(30.0, 10.0).align_self(Align::Center)], 100.0, 40.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 100.0, 40.0));
    assert_eq!(place(&window, &[1]), rect(35.0, 15.0, 30.0, 10.0));
}

#[test]
fn an_overlay_pins_to_its_corner_and_mirrors() {
    let view = || col![probe(100.0, 40.0).overlay(probe(10.0, 10.0), Anchor::TopEnd)];
    let window = shown(&view(), 200.0, 100.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 100.0, 40.0));
    assert_eq!(place(&window, &[0, 1]), rect(90.0, 0.0, 10.0, 10.0));
    let window = shown_in(right_to_left(), &view(), 200.0, 100.0);
    assert_eq!(place(&window, &[0, 1]), rect(100.0, 0.0, 10.0, 10.0));
}

#[test]
fn a_split_shares_its_width_between_panes_with_a_divider() {
    let window = shown(&split![probe(10.0, 10.0), probe(10.0, 10.0)].into_element(), 201.0, 50.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 100.0, 50.0));
    assert_eq!(place(&window, &[1]), rect(101.0, 0.0, 100.0, 50.0));
}

#[test]
fn a_scroll_moves_by_the_wheel_to_its_end_and_then_passes_it_on() {
    let view = scroll(col![probe(100.0, 60.0), probe(100.0, 60.0)]);
    let mut window = shown(&view.into_element(), 200.0, 100.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 190.0, 127.0), "the bar's track takes 10 px");
    let down = |by| wheel(Point::new(50.0, 50.0), Vector::new(0.0, by), true);
    assert!(window.event(&down(20.0)).handled);
    window.layout(Size::new(200.0, 100.0));
    assert_eq!(place(&window, &[0]).top(), -20.0);
    assert!(window.event(&down(20.0)).handled);
    window.layout(Size::new(200.0, 100.0));
    assert_eq!(place(&window, &[0]).top(), -27.0, "no further than its end");
    assert!(
        !window.event(&down(20.0)).handled,
        "at its end it leaves the wheel to the scroll around it"
    );
}

#[test]
fn a_touchpad_scroll_takes_no_room_for_its_bar() {
    let mut window =
        shown(&scroll(col![probe(100.0, 60.0), probe(100.0, 60.0)]).into_element(), 200.0, 100.0);
    window.event(&wheel(Point::new(50.0, 50.0), Vector::new(0.0, 5.0), false));
    window.layout(Size::new(200.0, 100.0));
    assert_eq!(place(&window, &[0]), rect(0.0, -5.0, 200.0, 127.0));
}

#[test]
fn a_wheel_moves_a_scroll_that_runs_across() {
    let view = scroll(row![probe(150.0, 10.0), probe(150.0, 10.0)].spacing(0.0)).horizontal();
    let mut window = shown(&view.into_element(), 200.0, 50.0);
    assert!(window.event(&wheel(Point::new(50.0, 5.0), Vector::new(0.0, 30.0), true)).handled);
    window.layout(Size::new(200.0, 50.0));
    assert_eq!(place(&window, &[0]).left(), -30.0);
}

#[test]
fn a_scroll_both_ways_takes_each_axis_of_the_wheel() {
    let content = probe(300.0, 300.0);
    let mut window = shown(&scroll(content).both().into_element(), 100.0, 100.0);
    assert!(window.event(&wheel(Point::new(50.0, 50.0), Vector::new(15.0, 25.0), false)).handled);
    window.layout(Size::new(100.0, 100.0));
    assert_eq!(place(&window, &[0]), rect(-15.0, -25.0, 300.0, 300.0));
}

#[test]
fn a_scroll_that_runs_across_keeps_room_below_for_its_bar() {
    let view = scroll(row![probe(150.0, 10.0), probe(150.0, 10.0)].spacing(0.0)).horizontal();
    let window = shown(&view.into_element(), 200.0, 50.0);
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 300.0, 40.0), "the bar's track takes 10 px");
}

#[test]
fn a_scroll_both_ways_keeps_room_for_each_bar_that_shows() {
    let mut window = shown(&scroll(probe(300.0, 300.0)).both().into_element(), 100.0, 100.0);
    assert!(window.event(&wheel(Point::new(50.0, 50.0), Vector::new(500.0, 500.0), true)).handled);
    window.layout(Size::new(100.0, 100.0));
    assert_eq!(
        place(&window, &[0]),
        rect(-210.0, -210.0, 300.0, 300.0),
        "its end shows beside each bar's track"
    );
}

#[test]
fn quarter_turns_swap_the_room_a_child_takes() {
    let window = shown(
        &col![probe(40.0, 10.0).quarter_turns(1), probe(10.0, 10.0)].spacing(0.0),
        100.0,
        100.0,
    );
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 10.0, 40.0));
    assert_eq!(place(&window, &[1]).top(), 40.0);
    let turned = window.node(&[0]).unwrap();
    assert_eq!(turned.content, rect(-15.0, 15.0, 40.0, 10.0), "the content is laid out unturned");
    assert!(turned.turn.is_some());
}

#[test]
fn a_transform_moves_what_is_drawn_and_leaves_the_layout() {
    let window = shown(
        &col![probe(20.0, 20.0).offset(Vector::new(10.0, 5.0)).scale(2.0), probe(10.0, 10.0)]
            .spacing(0.0),
        100.0,
        100.0,
    );
    assert_eq!(place(&window, &[0]), rect(0.0, 0.0, 20.0, 20.0));
    assert_eq!(place(&window, &[1]).top(), 20.0, "the next child is placed as if nothing moved");
    let transform = window.node(&[0]).unwrap().transform.expect("it moves");
    assert_eq!(transform.apply(Point::new(10.0, 10.0)), Point::new(20.0, 15.0), "about its center");
    assert_eq!(transform.apply(Point::new(0.0, 0.0)), Point::new(0.0, -5.0));
}

#[test]
fn a_row_and_a_column_of_an_iterator_lie_as_those_written_out() {
    let sizes = [(50.0, 20.0), (30.0, 10.0)];
    let keyed = || sizes.iter().enumerate().map(|(at, &(wide, high))| probe(wide, high).key(at));
    let written =
        [col![probe(50.0, 20.0), probe(30.0, 10.0)], row![probe(50.0, 20.0), probe(30.0, 10.0)]];
    let yielded = [crate::col(keyed()), crate::row(keyed())];
    for (written, yielded) in written.iter().zip(&yielded) {
        let (written, yielded) = (shown(written, 200.0, 100.0), shown(yielded, 200.0, 100.0));
        for child in 0..sizes.len() {
            assert_eq!(place(&yielded, &[child]), place(&written, &[child]));
        }
    }
}
