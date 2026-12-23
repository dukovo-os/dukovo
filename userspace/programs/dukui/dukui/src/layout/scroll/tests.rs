// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A scroll in a window: the scroll layer it draws into, what fingers on a
//! touchpad do to it and what the render thread is told, and moving it to
//! an edge.

use std::time::Duration;

use dukui_render::motion::Motion;

use super::{Edge, Snap, scroll};
use crate::element::{Element, IntoElement};
use crate::layout::{Arrangement, Point, Size, Vector, arrange};
use crate::render::{Follows, ScrollLayer, Scrolled};
use crate::widget::probe::probe;
use crate::widget::{
    Event, PointerButton, PointerEvent, PointerKind, PointerPhase, ScrollDelta, ScrollPhase, wheel,
};
use crate::window_tree::WindowTree;
use crate::window_tree::env::Env;

/// Rows of 60 px, 7 px apart: 2,673 px of them for forty.
fn rows(count: usize) -> Element<()> {
    arrange(Arrangement::Col, (0..count).map(|_| probe(100.0, 60.0).into_element()))
}

const ROOM: Size = Size { width: 200.0, height: 100.0 };

fn shown(element: &Element<()>) -> WindowTree {
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&element.node);
    window.layout(ROOM);
    window
}

fn long() -> WindowTree {
    shown(&scroll(rows(40)).into_element())
}

/// The scroll layers the window's next paint makes.
fn layers(window: &mut WindowTree) -> Vec<ScrollLayer> {
    window.set_layered(true);
    drop(window.paint());
    window.take_scroll_layers()
}

fn top(window: &WindowTree) -> f64 {
    window.node(&[0]).expect("the scroll has content").place.top()
}

/// A scroll of fingers at `milliseconds`, `by` down.
fn fingers(by: f64, phase: ScrollPhase, milliseconds: u64) -> Event {
    let time = Duration::from_millis(milliseconds);
    Event::Scroll(ScrollDelta::new(Point::new(50.0, 50.0), Vector::new(0.0, by), true, phase, time))
}

/// Fingers that touch down at 0 ms and move `by` every 10 ms, `moves` times.
fn drag(window: &mut WindowTree, by: f64, moves: u64) {
    for step in 0..moves {
        let phase = if step == 0 { ScrollPhase::Begin } else { ScrollPhase::Update };
        assert!(window.event(&fingers(by, phase, step * 10)).handled);
        window.layout(ROOM);
    }
}

fn lift(window: &mut WindowTree, milliseconds: u64) {
    assert!(window.event(&fingers(0.0, ScrollPhase::End, milliseconds)).handled);
    window.layout(ROOM);
}

#[test]
fn a_scroll_draws_its_content_into_a_scroll_layer_with_a_thumb_that_follows_it() {
    let mut window = long();
    let layers = layers(&mut window);
    assert_eq!(layers.len(), 1, "one scroll, one scroll layer");
    let layer = &layers[0];
    assert_eq!(layer.size, (200, 100));
    assert_eq!(layer.length, 2_673);
    assert_eq!(layer.recorded, 0..200, "the view and a screen below it");
    assert!(layer.headers.is_empty());
    let thumb = layer.thumb.as_ref().expect("the bar shows");
    let Follows::Thumb(track) = thumb.follows else { panic!("the thumb follows the scroll") };
    assert!(track.length > 0.0 && track.length <= 100.0, "{track:?}");
}

#[test]
fn the_layer_holds_a_screen_of_content_past_each_side_of_the_view_where_it_scrolled() {
    let mut window = long();
    assert!(window.event(&wheel(Point::new(50.0, 50.0), Vector::new(0.0, 500.0), true)).handled);
    window.layout(ROOM);
    let layers = layers(&mut window);
    assert_eq!(layers[0].recorded, 400..700);
    assert_eq!(layers[0].scroll, Scrolled::Jumped(500.0));
    assert_eq!(layers[0].length, 2_673);
}

#[test]
fn the_scroll_is_told_to_the_render_thread_when_it_moves_and_not_when_it_rests() {
    let mut window = long();
    assert_eq!(layers(&mut window)[0].scroll, Scrolled::Jumped(0.0));
    assert_eq!(layers(&mut window)[0].scroll, Scrolled::Kept);
    window.event(&wheel(Point::new(50.0, 50.0), Vector::new(0.0, 30.0), true));
    window.layout(ROOM);
    assert_eq!(layers(&mut window)[0].scroll, Scrolled::Jumped(30.0));
    assert_eq!(layers(&mut window)[0].scroll, Scrolled::Kept);
}

#[test]
fn a_scroll_that_fits_its_room_draws_into_the_window_s_scene() {
    let mut window = shown(&scroll(rows(1)).into_element());
    assert!(layers(&mut window).is_empty());
}

#[test]
fn a_scroll_across_and_a_scroll_both_ways_draw_into_the_window_s_scene() {
    let wide = || arrange(Arrangement::Row, (0..10).map(|_| probe(60.0, 20.0).into_element()));
    let mut across = shown(&scroll(wide()).horizontal().into_element());
    assert!(layers(&mut across).is_empty());
    let mut both = shown(&scroll(probe(500.0, 500.0)).both().into_element());
    assert!(layers(&mut both).is_empty());
}

#[test]
fn a_scroll_with_something_drawn_over_it_is_under_that_until_it_goes() {
    let view = |over: Option<Element<()>>| {
        let page = scroll(rows(100)).into_element();
        arrange(Arrangement::Stack, std::iter::once(page).chain(over))
    };
    let mut window = shown(&view(None));
    assert_eq!(layers(&mut window).len(), 1);

    // A bar along the foot of the view.
    window.show(&view(Some(probe(200.0, 20.0).into_element())).node);
    window.layout(ROOM);
    assert!(layers(&mut window).is_empty(), "its layer would hide the bar");
    assert!(layers(&mut window).is_empty(), "in the next frame too");

    window.show(&view(None).node);
    window.layout(ROOM);
    assert_eq!(layers(&mut window).len(), 1);
}

#[test]
fn a_scroll_under_a_layout_keeps_its_layer_where_nothing_in_that_is_drawn() {
    let over = |child: Element<()>| {
        let page = scroll(rows(100)).into_element();
        arrange(Arrangement::Stack, [page, arrange(Arrangement::Col, [child])])
    };
    let mut empty = shown(&over(Element::empty()));
    assert_eq!(layers(&mut empty).len(), 1, "a layout draws nothing");
    let mut covered = shown(&over(probe(10.0, 10.0).into_element()));
    assert!(layers(&mut covered).is_empty(), "its layer would hide the probe");
}

#[test]
fn a_scroll_in_a_split_keeps_its_layer_under_the_grip_beside_it() {
    let page = scroll(rows(100)).into_element();
    let panes = crate::layout::split([page, probe(50.0, 50.0).into_element()]);
    let mut window = shown(&panes.into_element());
    assert_eq!(layers(&mut window).len(), 1, "the grip is over the page, its line is not");
}

#[test]
fn a_scroll_beside_what_is_drawn_after_it_keeps_its_layer() {
    let page = scroll(rows(100)).max_height(60.0).into_element();
    let foot = probe(200.0, 20.0).into_element();
    let mut window = shown(&arrange(Arrangement::Col, [page, foot]));
    assert_eq!(layers(&mut window).len(), 1);
}

#[test]
fn a_scroll_in_an_element_drawn_fainter_or_moved_draws_into_the_window_s_scene() {
    let mut faint = shown(&scroll(rows(100)).opacity(0.5).into_element());
    assert!(layers(&mut faint).is_empty(), "a layer has all of its opacity");
    let mut aside = shown(&scroll(rows(100)).offset_x(10.0).into_element());
    assert!(layers(&mut aside).is_empty(), "a layer is where the scroll was laid out");
}

#[test]
fn a_scroll_inside_a_scroll_draws_into_the_content_of_the_one_around_it() {
    let inner = scroll(rows(10)).into_element();
    let outer = scroll(arrange(Arrangement::Col, [probe(100.0, 150.0).into_element(), inner]));
    let mut window = shown(&outer.into_element());
    assert_eq!(layers(&mut window).len(), 1, "the inner scroll has no layer of its own");
}

#[test]
fn a_window_that_draws_flat_has_no_scroll_layer_and_draws_the_bar_whole() {
    let mut window = long();
    drop(window.paint());
    assert!(window.take_scroll_layers().is_empty());
}

#[test]
fn fingers_move_the_content_with_them_and_a_flick_coasts_on_when_they_lift() {
    let mut window = long();
    layers(&mut window);
    // 20 px every 10 ms: 2,000 px a second.
    drag(&mut window, 20.0, 5);
    assert_eq!(top(&window), -100.0);
    assert_eq!(layers(&mut window)[0].scroll, Scrolled::Jumped(100.0));
    lift(&mut window, 50);
    let layer = &layers(&mut window)[0];
    let Scrolled::Released { motion, target, velocity, .. } = layer.scroll else {
        panic!("a flick's lift starts a coast: {:?}", layer.scroll);
    };
    assert!(matches!(motion, Motion::Coast(_)));
    assert_eq!(velocity, 2_000.0);
    assert!((target - (100.0 + 2_000.0 * super::kinetic::TIME_CONSTANT)).abs() < 1e-6, "{target}");
    assert_eq!(layers(&mut window)[0].scroll, Scrolled::Kept, "the render thread carries on");
}

#[test]
fn a_slow_lift_leaves_the_content_where_the_fingers_left_it() {
    let mut window = long();
    layers(&mut window);
    drag(&mut window, 0.2, 5);
    lift(&mut window, 50);
    assert_eq!(top(&window), -1.0);
    assert!(matches!(layers(&mut window)[0].scroll, Scrolled::Jumped(_)));
}

#[test]
fn past_its_start_the_content_stretches_and_springs_back_when_the_fingers_lift() {
    let mut window = long();
    layers(&mut window);
    drag(&mut window, -30.0, 3);
    let stretch = top(&window);
    assert!(stretch > 0.0 && stretch < 90.0, "the content hangs below its top: {stretch}");
    lift(&mut window, 30);
    let layer = &layers(&mut window)[0];
    let Scrolled::Released { motion, target, .. } = layer.scroll else {
        panic!("a stretch lifted springs back: {:?}", layer.scroll);
    };
    assert!(matches!(motion, Motion::Spring(_)));
    assert_eq!(target, 0.0);
}

#[test]
fn with_reduced_motion_the_content_does_not_stretch_and_the_scroll_around_it_gets_the_pull() {
    let mut env = Env::for_tests();
    env.reduce_motion = true;
    let mut window = WindowTree::new(env);
    window.show(&scroll(rows(40)).into_element().node);
    window.layout(ROOM);
    assert!(!window.event(&fingers(-30.0, ScrollPhase::Begin, 0)).handled);
    window.layout(ROOM);
    assert_eq!(top(&window), 0.0);
}

#[test]
fn a_press_stops_a_coast_where_the_render_thread_has_it() {
    let mut window = long();
    layers(&mut window);
    drag(&mut window, 20.0, 5);
    lift(&mut window, 50);
    layers(&mut window);
    // Between two rows, where no control takes the press.
    let press = PointerEvent::builder(
        PointerKind::Mouse,
        PointerPhase::Down,
        Point::new(50.0, 30.0),
        Duration::from_millis(150),
    )
    .of_button(PointerButton::Primary, &[PointerButton::Primary]);
    assert!(window.event(&Event::Pointer(press.clone())).handled);
    window.layout(ROOM);
    assert!(
        top(&window) < -100.0,
        "it stopped on from where the fingers left it: {}",
        top(&window)
    );
    assert_eq!(layers(&mut window)[0].scroll, Scrolled::Stopped);
}

#[test]
fn a_press_with_no_coast_to_stop_is_left_to_the_widgets_around() {
    let mut window = long();
    let press = PointerEvent::builder(
        PointerKind::Mouse,
        PointerPhase::Down,
        Point::new(50.0, 63.0),
        Duration::from_millis(150),
    )
    .of_button(PointerButton::Primary, &[PointerButton::Primary]);
    assert!(!window.event(&Event::Pointer(press)).handled);
}

#[test]
fn the_first_move_of_new_fingers_stops_a_coast_and_goes_on_from_there() {
    let mut window = long();
    layers(&mut window);
    drag(&mut window, 20.0, 5);
    lift(&mut window, 50);
    layers(&mut window);
    assert!(window.event(&fingers(10.0, ScrollPhase::Begin, 150)).handled);
    window.layout(ROOM);
    assert_eq!(layers(&mut window)[0].scroll, Scrolled::Stopped);
    assert!(top(&window) < -110.0, "{}", top(&window));
}

#[test]
fn the_scroll_follows_the_coast_the_render_thread_runs_and_rests_where_it_stops() {
    let mut window = long();
    layers(&mut window);
    drag(&mut window, 20.0, 5);
    lift(&mut window, 50);
    layers(&mut window);
    assert!(window.follow_scrolls(150_000_000));
    window.layout(ROOM);
    let early = top(&window);
    assert!(early < -100.0 && early > -750.0, "{early}");
    assert!(window.follow_scrolls(60_000_000_000), "its last sample is at its stop");
    window.layout(ROOM);
    assert_eq!(top(&window), -750.0);
    assert!(!window.follow_scrolls(61_000_000_000), "it rests");
}

#[test]
fn the_render_thread_s_arrival_leaves_the_scroll_where_the_render_thread_stopped_it() {
    let mut window = long();
    let serial = window.node(&[]).expect("the scroll").serial;
    layers(&mut window);
    drag(&mut window, 20.0, 5);
    lift(&mut window, 50);
    layers(&mut window);
    let (path, scroll) = window.scroll_by_serial(serial).expect("the scroll is found by its node");
    assert!(path.is_empty());
    scroll.settled(748.0);
    window.relayout_at(&path);
    window.layout(ROOM);
    assert_eq!(top(&window), -748.0);
    assert_eq!(layers(&mut window)[0].scroll, Scrolled::Kept, "the render thread is there");
    assert!(window.scroll_by_serial(serial + 1_000).is_none());
}

#[test]
fn a_scroll_moves_to_its_edges_at_its_next_layout() {
    let mut window = long();
    assert_eq!(window.scroll_to(&[], Edge::Bottom), Some(true));
    window.layout(ROOM);
    assert_eq!(top(&window), -2_573.0, "its last row ends at the view's bottom");
    assert_eq!(window.scroll_to(&[], Edge::Top), Some(true));
    window.layout(ROOM);
    assert_eq!(top(&window), 0.0);
}

#[test]
fn a_scroll_to_an_edge_ends_a_coast_that_runs() {
    let mut window = long();
    layers(&mut window);
    drag(&mut window, 20.0, 5);
    lift(&mut window, 50);
    window.scroll_to(&[], Edge::Top);
    window.layout(ROOM);
    assert_eq!(top(&window), 0.0);
    assert!(!window.follow_scrolls(150_000_000));
}

#[test]
fn an_edge_along_an_axis_a_scroll_lacks_moves_nothing() {
    let mut window = long();
    assert_eq!(window.scroll_to(&[], Edge::Start), Some(false));
    assert_eq!(window.scroll_to(&[], Edge::End), Some(false));
    assert_eq!(window.scroll_to(&[0], Edge::Top), None, "a row is no scroll");
    window.layout(ROOM);
    assert_eq!(top(&window), 0.0);
}

#[test]
fn a_scroll_across_moves_to_its_start_and_its_end() {
    let wide = arrange(Arrangement::Row, (0..10).map(|_| probe(60.0, 20.0).into_element()));
    let mut window = shown(&scroll(wide).horizontal().into_element());
    let left = |window: &WindowTree| -> f64 { window.node(&[0]).expect("content").place.left() };
    assert_eq!(window.scroll_to(&[], Edge::End), Some(true));
    window.layout(ROOM);
    assert!(left(&window) < -400.0, "{}", left(&window));
    assert_eq!(window.scroll_to(&[], Edge::Top), Some(false));
    assert_eq!(window.scroll_to(&[], Edge::Start), Some(true));
    window.layout(ROOM);
    assert_eq!(left(&window), 0.0);
}

/// The motion a flick of 2,000 px a second from the top, lifted at 50 ms,
/// hands the render thread from a scroll of forty rows built by `build`.
fn flicked(build: impl Fn(Element<()>) -> Element<()>) -> Scrolled {
    let mut window = shown(&build(rows(40)));
    layers(&mut window);
    drag(&mut window, 20.0, 5);
    lift(&mut window, 50);
    layers(&mut window)[0].scroll
}

#[test]
fn a_coast_snapping_to_items_comes_to_rest_where_a_row_starts() {
    let free = flicked(|rows| scroll(rows).into_element());
    let Scrolled::Released { target, .. } = free else { panic!("a coast: {free:?}") };
    assert_eq!(target, 750.0, "where its speed takes it");
    let snapped = flicked(|rows| scroll(rows).snap(Snap::Items).into_element());
    let Scrolled::Released { target, .. } = snapped else { panic!("a coast: {snapped:?}") };
    assert_eq!(target, 737.0, "the eleventh row's start, 67 px a row");
}

#[test]
fn a_coast_snapping_to_pages_moves_one_page_however_hard_the_flick() {
    let snapped = flicked(|rows| scroll(rows).snap(Snap::Pages).into_element());
    let Scrolled::Released { target, .. } = snapped else { panic!("a coast: {snapped:?}") };
    assert_eq!(target, 200.0, "the fingers leave it a page down and it coasts one more");
}

#[test]
fn a_scroll_anchored_at_its_bottom_stays_there_as_its_content_grows() {
    for (anchored, expected) in [(true, -2_908.0), (false, -2_573.0)] {
        let build = |count: usize| {
            let scroll = scroll(rows(count));
            if anchored { scroll.anchor(Edge::Bottom) } else { scroll }.into_element()
        };
        let mut window = shown(&build(40));
        assert_eq!(window.scroll_to(&[], Edge::Bottom), Some(true));
        window.layout(ROOM);
        assert_eq!(top(&window), -2_573.0);
        window.show(&build(45).node);
        window.layout(ROOM);
        assert_eq!(top(&window), expected, "anchored: {anchored}");
    }
}
