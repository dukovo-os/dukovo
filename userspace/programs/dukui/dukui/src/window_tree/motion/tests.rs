// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The motion book: what a change of place, size, opacity and offset
//! starts, a retarget, reduce motion, the first view, a hidden window,
//! `Motion::None`, nodes that leave, and scale and rotation as they
//! arrive, leave and turn; and the nodes it lifts into layers
//! of their own, and gives back to the window's scene.

use dukui_render::golden;
use dukui_render::motion::{MEDIUM, Motion as RenderMotion, Moving, SHORT};
use dukui_render::scene::Scene;
use dukui_render::tiles::{CallingThread, Renderer};

use super::Channel;
use crate::col;
use crate::element::{Element, IntoElement};
use crate::layout::{
    Arrangement, Children, Constraints, Edge, Layout, Point, Rect, Size, arrange, layout,
};
use crate::motion::{Motion, Transition};
use crate::reconcile::Retained;
use crate::widget::probe::probe;
use crate::window_tree::WindowTree;
use crate::window_tree::env::Env;

type E = Element<()>;

const SIZE: Size = Size::new(100.0, 100.0);

/// A refresh at 60 Hz, in nanoseconds.
const REFRESH: u64 = 16_666_667;

fn nanos(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap()
}

/// A window that showed `first` and then `second`, laid out at time 0.
fn changed_in(env: Env, first: &E, second: &E) -> WindowTree {
    let mut window = WindowTree::new(env);
    window.show(&first.node);
    window.layout(SIZE);
    window.show(&second.node);
    window.layout(SIZE);
    window
}

fn changed(first: &E, second: &E) -> WindowTree {
    changed_in(Env::for_tests(), first, second)
}

/// The column's child `index`.
fn child(window: &WindowTree, index: usize) -> &Retained {
    window.node(&[index]).expect("the column has the child")
}

/// The value `channel` of the column's child `index` runs to at `now`,
/// if a motion of it runs.
fn running(window: &WindowTree, index: usize, channel: Channel) -> Option<f64> {
    let motion = child(window, index).motion.as_deref()?;
    motion.running(channel, window.motion.now).map(Moving::target)
}

/// A column of the elements `children` yields.
fn column(children: impl Iterator<Item = E>) -> E {
    arrange(Arrangement::Col, children.collect::<Vec<E>>()).spacing(0.0)
}

fn rows(keys: &[u64]) -> E {
    column(keys.iter().map(|key| probe(20.0, 10.0).key(*key).animate(Motion::Medium)))
}

#[test]
fn a_place_change_of_an_animated_row_starts_from_the_old_place_and_reaches_the_new() {
    let mut window = changed(&rows(&[1, 2]), &rows(&[2, 1]));
    // Row 1 went from the top to the second place: it is drawn where it
    // was and moves down by a row.
    assert_eq!(running(&window, 1, Channel::Y), Some(10.0));
    let row = child(&window, 1);
    let drawn = super::transform(row, 0).expect("drawn moved");
    let corner = drawn.apply(row.place.origin);
    assert!((corner.y - 0.0).abs() < 1e-9, "at the old place: {corner:?}");
    window.set_motion_time(nanos(MEDIUM) / 2);
    let row = child(&window, 1);
    let half =
        super::transform(row, window.motion.now).expect("still moving").apply(row.place.origin);
    assert!(half.y > 0.0 && half.y < 10.0, "part-way: {half:?}");
    window.set_motion_time(nanos(MEDIUM));
    assert_eq!(running(&window, 1, Channel::Y), None);
    assert!(super::transform(child(&window, 1), window.motion.now).is_none());
    assert!(window.motion.idle());
}

#[test]
fn a_retarget_part_way_keeps_the_value_and_the_velocity() {
    let spring = Motion::spring(0.4, 0.9);
    let at = |x: f64| col![probe::<()>(20.0, 10.0).offset_x(x).animate(spring)];
    let mut window = changed(&at(0.0), &at(100.0));
    let later = 100_000_000;
    window.set_motion_time(later);
    let before = child(&window, 0).motion.as_deref().unwrap().running(Channel::OffsetX, later);
    let before = before.expect("the spring runs").sample(later);
    window.show(&at(-50.0).node);
    window.layout(SIZE);
    let after = child(&window, 0).motion.as_deref().unwrap().running(Channel::OffsetX, later);
    let after = after.expect("the spring runs on").sample(later);
    assert_eq!(after.value, before.value);
    assert_eq!(after.velocity, before.velocity);
    assert!(before.velocity > 0.0, "it was moving toward 100");
    assert_eq!(running(&window, 0, Channel::OffsetX), Some(-50.0));
}

#[test]
fn reduce_motion_changes_at_once_and_fades_a_transition_over_short() {
    let mut env = Env::for_tests();
    env.reduce_motion = true;
    let moved = |x: f64, arriving: bool| {
        let row = probe::<()>(20.0, 10.0).offset_x(x).animate(Motion::Long);
        let new = probe::<()>(20.0, 10.0)
            .key(9_u64)
            .transition(Transition::SlideFrom(Edge::End).and(Transition::Fade));
        if arriving { col![row, new] } else { col![row] }
    };
    let mut window = changed_in(env, &moved(0.0, false), &moved(40.0, true));
    assert_eq!(running(&window, 0, Channel::OffsetX), None, "an offset changes at once");
    assert_eq!(running(&window, 1, Channel::OffsetX), None, "a slide does not move");
    assert_eq!(running(&window, 1, Channel::Opacity), Some(1.0), "a fade runs");
    window.set_motion_time(nanos(SHORT) - 1);
    assert_eq!(running(&window, 1, Channel::Opacity), Some(1.0));
    window.set_motion_time(nanos(SHORT));
    assert_eq!(running(&window, 1, Channel::Opacity), None, "the fade takes Motion::Short");
}

#[test]
fn the_window_s_first_view_never_moves() {
    let mut window = WindowTree::new(Env::for_tests());
    let view: E = col![probe(20.0, 10.0).transition(Transition::Fade).animate(Motion::Long)];
    window.show(&view.node);
    window.layout(SIZE);
    assert_eq!(running(&window, 0, Channel::Opacity), None);
    assert!(window.motion.idle());
}

#[test]
fn an_element_that_arrives_later_fades_in_with_its_motion() {
    let one: E = col![probe(20.0, 10.0)];
    let two: E = col![probe(20.0, 10.0), probe(20.0, 10.0).key(2_u64).transition(Transition::Fade)];
    let mut window = changed(&one, &two);
    assert_eq!(running(&window, 1, Channel::Opacity), Some(1.0));
    assert_eq!(super::opacity(child(&window, 1), 0), Some(0.0), "it starts unseen");
    window.set_motion_time(nanos(MEDIUM));
    assert_eq!(super::opacity(child(&window, 1), window.motion.now), None);
}

#[test]
fn motion_none_and_a_hidden_window_change_at_once() {
    let at = |x: f64, motion: Motion| col![probe::<()>(20.0, 10.0).offset_x(x).animate(motion)];
    let window = changed(&at(0.0, Motion::None), &at(30.0, Motion::None));
    assert_eq!(running(&window, 0, Channel::OffsetX), None);
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&at(0.0, Motion::Medium).node);
    window.layout(SIZE);
    window.set_hidden(true);
    window.show(&at(30.0, Motion::Medium).node);
    window.layout(SIZE);
    assert_eq!(running(&window, 0, Channel::OffsetX), None);
    window.set_hidden(false);
    window.show(&at(0.0, Motion::Medium).node);
    window.layout(SIZE);
    assert_eq!(running(&window, 0, Channel::OffsetX), None, "the first layout seen shows at once");
    window.show(&at(30.0, Motion::Medium).node);
    window.layout(SIZE);
    assert_eq!(running(&window, 0, Channel::OffsetX), Some(30.0), "seen again, it moves");
}

#[test]
fn a_leaving_row_is_out_of_the_tree_at_once_and_kept_until_its_motion_ends() {
    let rows = |keys: &[u64]| {
        column(keys.iter().map(|key| probe(20.0, 10.0).key(*key).transition(Transition::Fade)))
    };
    let mut window = changed(&rows(&[1, 2]), &rows(&[1]));
    // The first frame that draws its fade starts it.
    window.paint();
    assert!(window.node(&[1]).is_none(), "the tree has one row");
    let column = window.node(&[]).unwrap().serial;
    let leaving: Vec<&Retained> = window.motion.leaving_from(column).collect();
    assert_eq!(leaving.len(), 1);
    assert_eq!(super::opacity(leaving[0], 0), None, "it starts as it showed");
    assert!(window.motion.moving(window.node(&[]).unwrap()), "its parent counts it as moving");
    window.set_motion_time(nanos(MEDIUM) / 2);
    let half =
        super::opacity(window.motion.leaving_from(column).next().unwrap(), nanos(MEDIUM) / 2);
    assert!(half.is_some_and(|opacity| opacity > 0.0 && opacity < 1.0), "{half:?}");
    window.set_motion_time(nanos(MEDIUM));
    assert_eq!(window.motion.leaving_from(column).count(), 0, "gone once it faded out");
}

#[test]
fn a_growing_element_pushes_the_one_after_it_at_each_frame() {
    let tall = |height: f64| {
        col![probe::<()>(20.0, height).animate(Motion::Medium), probe::<()>(20.0, 10.0)]
            .spacing(0.0)
    };
    let mut window = changed(&tall(10.0), &tall(30.0));
    assert_eq!(running(&window, 0, Channel::Height), Some(30.0));
    assert_eq!(child(&window, 1).place.top(), 10.0, "the first frame shows the old height");
    let mut tops = Vec::new();
    for frame in 1..=10 {
        window.set_motion_time(nanos(MEDIUM) * frame / 10);
        assert!(window.needs_layout(), "a size motion lays out at each frame");
        window.layout(SIZE);
        tops.push(child(&window, 1).place.top());
    }
    assert!(tops.windows(2).all(|pair| pair[0] <= pair[1]), "{tops:?}");
    assert!(tops[2] > 10.0 && tops[2] < 30.0, "{tops:?}");
    assert_eq!(tops.last(), Some(&30.0));
    assert!(window.motion.idle());
}

/// A window that lifts elements moving at its top level into layers of
/// their own, as a window on a screen does.
fn lifting() -> WindowTree {
    let mut window = WindowTree::new(Env::for_tests());
    window.set_layered(true);
    window.set_lifting(true);
    window
}

/// Shows `view` in `window`, lays it out and paints it: the window's scene.
fn painted(window: &mut WindowTree, view: &E) -> Scene {
    window.show(&view.node);
    window.layout(SIZE);
    window.paint()
}

/// The color of the pixel at (`x`, `y`) of `scene`, a window of `SIZE`.
fn pixel(scene: &Scene, x: usize, y: usize) -> [u8; 4] {
    let picture = golden::draw(scene, SIZE.width, SIZE.height, &Renderer::new(), &CallingThread);
    let at = (y * usize::from(picture.width) + x) * 4;
    picture.data[at..at + 4].try_into().unwrap()
}

/// A row moved `x` across, which animates, above a row that stays.
fn shifted(x: f64) -> E {
    col![probe::<()>(20.0, 10.0).offset_x(x).animate(Motion::Medium), probe::<()>(20.0, 10.0)]
        .spacing(0.0)
}

#[test]
fn an_element_moving_at_the_top_level_is_lifted_and_the_window_is_not_painted_for_it() {
    let mut window = lifting();
    drop(painted(&mut window, &shifted(0.0)));
    assert!(window.take_element_layers().is_empty(), "the first view does not move");
    let scene = painted(&mut window, &shifted(40.0));
    let layers = window.take_element_layers();
    let [layer] = layers.as_slice() else { panic!("one layer: {layers:?}") };
    assert_eq!(layer.serial, child(&window, 0).serial);
    let across = layer.lifts[0];
    let from = across.moving.map(|(motion, from, _)| (motion, from));
    assert_eq!(from, Some((RenderMotion::Medium, across.rest - 40.0)), "from where it showed");
    assert!(layer.lifts[1..].iter().all(|lift| lift.moving.is_none()), "only its X moves");
    let ground = pixel(&scene, 90, 90);
    assert_eq!(pixel(&scene, 5, 5), ground, "the moving row left the window's scene");
    assert_ne!(pixel(&scene, 5, 15), ground, "the still row stays in it");
    assert!(!window.moving(), "the window wants no frame of its own for it");
    assert!(window.motion.moving(child(&window, 0)), "a parent still reads it as moving");
    window.set_motion_time(nanos(MEDIUM) / 2);
    assert!(!window.needs_paint(), "the render thread moves it");
}

/// A timeline: its child is as tall as the app's data makes it, however
/// tall the window is.
struct Timeline;

impl Layout for Timeline {
    fn size(&self, room: Constraints, _children: &mut Children<'_>) -> Size {
        room.max
    }

    fn place(&self, _bounds: Rect, children: &mut Children<'_>) {
        let size = children.measure(0, Constraints::width(100.0));
        children.place(0, Point::default(), size);
    }
}

#[test]
fn an_element_far_larger_than_the_window_moves_with_no_layer_of_its_own() {
    let tall = |x: f64| {
        let row = probe::<()>(100.0, 1_000_000.0).offset_x(x);
        layout(Timeline, [row.animate(Motion::Medium)])
    };
    let mut window = lifting();
    drop(painted(&mut window, &tall(0.0)));
    let scene = painted(&mut window, &tall(40.0));
    assert_eq!(child(&window, 0).place.size.height, 1_000_000.0);
    assert!(window.take_element_layers().is_empty(), "a layer of 100 megapixels");
    assert!(window.moving(), "the window draws a frame for each refresh instead");
    let before = pixel(&scene, 60, 50);
    window.set_motion_time(nanos(MEDIUM));
    assert_ne!(pixel(&window.paint(), 5, 50), before, "it moved on");
}

#[test]
fn an_element_stays_lifted_until_its_layer_arrives_and_is_then_painted_flat_where_it_rests() {
    let mut window = lifting();
    drop(painted(&mut window, &shifted(0.0)));
    drop(painted(&mut window, &shifted(40.0)));
    let serial = child(&window, 0).serial;
    window.set_motion_time(nanos(MEDIUM));
    drop(window.paint());
    let layers = window.take_element_layers();
    assert_eq!(layers.len(), 1, "lifted while the render thread may still move it");
    assert!(layers[0].lifts.iter().all(|lift| lift.moving.is_none()), "at rest here");
    window.element_arrived(serial);
    assert!(window.needs_paint(), "painted again in the frame that removes the layer");
    let scene = window.paint();
    assert!(window.take_element_layers().is_empty(), "no layer: the frame removes it");
    let ground = pixel(&scene, 90, 90);
    assert_ne!(pixel(&scene, 45, 5), ground, "drawn flat where it rests");
    assert_eq!(pixel(&scene, 5, 5), ground);
    assert!(!window.motion.moving(child(&window, 0)));
    assert!(window.motion.idle());
}

#[test]
fn an_element_under_a_faded_parent_or_in_a_test_s_clock_is_painted_flat_at_each_frame() {
    let faded = |x: f64| {
        col![col![probe::<()>(20.0, 10.0).offset_x(x).animate(Motion::Medium)].opacity(0.5)]
    };
    let mut window = lifting();
    drop(painted(&mut window, &faded(0.0)));
    drop(painted(&mut window, &faded(40.0)));
    assert!(window.take_element_layers().is_empty(), "a layer would lose its parent's fade");
    assert!(window.moving(), "the window paints it at each frame");
    let mut flat = WindowTree::new(Env::for_tests());
    flat.set_layered(true);
    drop(painted(&mut flat, &shifted(0.0)));
    drop(painted(&mut flat, &shifted(40.0)));
    assert!(flat.take_element_layers().is_empty());
    assert!(flat.moving());
}

#[test]
fn a_leaving_element_is_lifted_and_goes_when_its_layer_arrives() {
    let rows = |keys: &[u64]| {
        column(keys.iter().map(|key| probe(20.0, 10.0).key(*key).transition(Transition::Fade)))
    };
    let mut window = lifting();
    drop(painted(&mut window, &rows(&[1, 2])));
    let leaving = child(&window, 1).serial;
    drop(painted(&mut window, &rows(&[1])));
    let layers = window.take_element_layers();
    assert_eq!(layers.iter().map(|layer| layer.serial).collect::<Vec<_>>(), [leaving]);
    let fade = layers[0].lifts[2];
    assert_eq!(fade.rest, 0.0, "it fades out");
    assert!(!window.moving());
    window.set_motion_time(nanos(MEDIUM));
    let column = window.node(&[]).unwrap().serial;
    assert_eq!(window.motion.leaving_from(column).count(), 1, "kept until its layer arrives");
    window.element_arrived(leaving);
    assert_eq!(window.motion.leaving_from(column).count(), 0);
    drop(window.paint());
    assert!(window.take_element_layers().is_empty());
}

#[test]
fn a_window_hidden_while_an_element_is_lifted_shows_it_at_rest() {
    let mut window = lifting();
    drop(painted(&mut window, &shifted(0.0)));
    drop(painted(&mut window, &shifted(40.0)));
    window.set_hidden(true);
    assert!(window.motion.lifted.is_empty());
    assert!(!window.motion.moving(child(&window, 0)), "its motion ended with the layer");
    assert!(window.needs_paint());
    drop(window.paint());
    assert!(window.take_element_layers().is_empty());
}

/// Runs `window`'s motions a refresh at a time for two seconds, laying it
/// out at `size` as they ask: whether they came to rest.
fn rests(window: &mut WindowTree, size: Size) -> bool {
    for _ in 0..120 {
        if window.motion.idle() && !window.needs_layout() {
            return true;
        }
        window.set_motion_time(window.motion.now + REFRESH);
        if window.needs_layout() {
            window.layout(size);
        }
    }
    false
}

#[test]
fn an_animated_child_a_row_shortens_comes_to_rest() {
    // The row is 30 wide: its second child, 20 wide at rest, is shortened.
    let narrow = |first: f64| -> E {
        arrange(
            Arrangement::Row,
            [probe(first, 10.0), probe(20.0, 10.0).key(2_u64).animate(Motion::Medium)],
        )
        .spacing(0.0)
    };
    let size = Size::new(30.0, 100.0);
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&narrow(20.0).node);
    window.layout(size);
    window.show(&narrow(18.0).node);
    window.layout(size);
    assert!(rests(&mut window, size), "its two rooms in a pass do not chase each other");
}

#[test]
fn an_animated_cell_narrower_than_its_grid_column_comes_to_rest() {
    let table = |last: f64| -> E {
        crate::layout::grid::<()>([crate::widget::Length::Shrink])
            .rows([
                vec![probe::<()>(80.0, 10.0)],
                vec![probe::<()>(50.0, 10.0).key(2_u64).animate(Motion::Medium)],
                vec![probe::<()>(last, 10.0)],
            ])
            .into_element()
    };
    let mut window = changed(&table(10.0), &table(12.0));
    assert!(rests(&mut window, SIZE), "the loose measure and the column's do not chase");
}

#[test]
fn a_value_that_is_not_a_number_changes_at_once() {
    let at = |x: f64| col![probe::<()>(20.0, 10.0).offset_x(x).animate(Motion::Medium)];
    let window = changed(&at(0.0), &at(f64::NAN));
    assert!(window.motion.idle(), "no motion could arrive at it");
}

#[test]
fn a_popup_closed_while_it_fades_in_goes_at_once() {
    let one: E = col![probe(20.0, 10.0)];
    let two: E =
        col![probe(20.0, 10.0), probe(20.0, 10.0).key(2_u64).transition(Transition::fade_in())];
    let mut window = changed(&one, &two);
    assert_eq!(running(&window, 1, Channel::Opacity), Some(1.0), "it fades in");
    window.show(&one.node);
    window.layout(SIZE);
    assert!(window.motion.leaving.is_empty(), "its leaving changes nothing");
}

#[test]
fn a_slide_from_the_start_comes_from_the_right_in_a_right_to_left_window() {
    let one: E = col![probe(20.0, 10.0)];
    let two: E = col![
        probe(20.0, 10.0),
        probe(20.0, 10.0).key(2_u64).transition(Transition::SlideFrom(Edge::Start))
    ];
    let mut env = Env::for_tests();
    env.direction = crate::window_tree::env::Direction::RightToLeft;
    let window = changed_in(env, &one, &two);
    let motion = child(&window, 1).motion.as_deref().unwrap();
    assert_eq!(motion.sample(Channel::OffsetX, 0), 20.0, "from its own width to the right");
    let window = changed(&one, &two);
    let motion = child(&window, 1).motion.as_deref().unwrap();
    assert_eq!(motion.sample(Channel::OffsetX, 0), -20.0, "from the left, left to right");
}

#[test]
fn a_growing_column_is_cut_to_the_height_it_has_so_far() {
    let one: E = col![probe(20.0, 10.0)];
    let two: E = col![
        probe(20.0, 10.0),
        col![probe::<()>(20.0, 40.0)].key(2_u64).transition(Transition::Grow)
    ];
    let mut window = changed(&one, &two);
    window.set_motion_time(nanos(MEDIUM) / 5);
    window.layout(SIZE);
    let height = child(&window, 1).place.height();
    assert!(height > 2.0 && height < 34.0, "part-way: {height}");
    // Its content, laid out at the height it has so far, is drawn and hit
    // only within it, not over what it pushes.
    let clip = crate::window_tree::paint::clip_of(child(&window, 1));
    assert_eq!(clip, Some(crate::style::Outline::Rect));
    window.set_motion_time(nanos(MEDIUM));
    window.layout(SIZE);
    assert_eq!(crate::window_tree::paint::clip_of(child(&window, 1)), None, "grown, it is not cut");
}

#[test]
fn a_resize_moves_an_animated_element_at_once() {
    let end = probe::<()>(20.0, 10.0).key(2_u64).animate(Motion::Medium);
    let row = arrange(Arrangement::Row, [crate::layout::spacer(), end]);
    let view: E = col![row.width(crate::widget::Length::Fill)];
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(SIZE);
    let before = window.node(&[0, 1]).unwrap().place.left();
    window.layout(Size::new(200.0, 100.0));
    let after = window.node(&[0, 1]).unwrap().place.left();
    assert!(after > before, "it keeps to the window's end edge: {before} then {after}");
    assert!(window.motion.idle(), "a resize is no change of view");
}

#[test]
fn a_flat_motion_changes_only_the_pixels_it_moves_over() {
    let mut window = changed(&shifted(0.0), &shifted(40.0));
    drop(window.paint());
    drop(window.take_damage());
    window.set_motion_time(nanos(MEDIUM) / 2);
    let damaged = window.take_damage();
    let places = damaged.window().expect("not the whole window");
    let moved = places.iter().copied().reduce(|one, other| one.union(&other)).unwrap();
    // The row runs from 0 to 40 across the top 10 pixels; the row below
    // stays, and a little past each edge counts for a focus ring.
    assert!(moved.top() >= -8.0 && moved.bottom() <= 18.0, "{moved:?}");
    assert!(moved.left() >= -8.0 && moved.right() <= 68.0, "{moved:?}");
}

#[test]
fn an_element_moving_under_content_painted_after_it_is_painted_flat_in_its_place() {
    // The first row slides down over the second, which is painted after it.
    let rows = |down: f64| -> E {
        col![
            probe::<()>(20.0, 10.0).offset_y(down).animate(Motion::Medium),
            probe::<()>(20.0, 10.0)
        ]
        .spacing(0.0)
    };
    let mut window = lifting();
    drop(painted(&mut window, &rows(0.0)));
    drop(painted(&mut window, &rows(10.0)));
    assert!(window.take_element_layers().is_empty(), "it stays under the second row");
    assert!(window.moving(), "the window paints it at each frame");
    let mut window = lifting();
    drop(painted(&mut window, &shifted(0.0)));
    drop(painted(&mut window, &shifted(40.0)));
    assert_eq!(window.take_element_layers().len(), 1, "moving clear of the second row, it lifts");
}

#[test]
fn a_drag_s_preview_and_drop_place_are_drawn_over_every_layer() {
    let mut window = lifting();
    drop(painted(&mut window, &shifted(0.0)));
    window.set_drop_highlight(Some(crate::layout::Rect::new(
        crate::layout::Point::new(0.0, 0.0),
        Size::new(40.0, 20.0),
    )));
    drop(painted(&mut window, &shifted(40.0)));
    let layers = window.take_element_layers();
    let serials: Vec<u64> = layers.iter().map(|layer| layer.serial).collect();
    assert_eq!(serials, [child(&window, 0).serial, super::super::OVERLAY], "the overlay is last");
    assert!(!window.motion.lifted.contains(&super::super::OVERLAY), "no node of the tree");
}

#[test]
fn a_lifted_element_painted_again_with_nothing_in_it_changed_keeps_its_pixels() {
    let mut window = lifting();
    drop(painted(&mut window, &shifted(0.0)));
    drop(painted(&mut window, &shifted(40.0)));
    let first = window.take_element_layers();
    // The row below it changes, and the window is painted again.
    window.repaint_serial(child(&window, 1).serial);
    drop(window.paint());
    let again = window.take_element_layers();
    assert!(std::sync::Arc::ptr_eq(&first[0].scene, &again[0].scene), "the same pixels");
}

/// How far the drawn `node` puts its corner from its center at `now`,
/// and the angle of that line in degrees, clockwise on the screen.
fn corner_from_center(node: &Retained, now: u64) -> (f64, f64) {
    let drawn = super::transform(node, now).expect("drawn scaled and turned");
    let (center, corner) = (drawn.apply(node.place.center()), drawn.apply(node.place.origin));
    let (dx, dy) = (corner.x - center.x, corner.y - center.y);
    (dx.hypot(dy), dy.atan2(dx).to_degrees())
}

/// The angle of the line from a 20 by 10 element's center to its corner,
/// unturned, in degrees.
fn unturned() -> f64 {
    (-5.0_f64).atan2(-10.0).to_degrees()
}

/// Whether `angle` is `expected`, in degrees, a whole turn aside.
fn near_angle(angle: f64, expected: f64) -> bool {
    ((angle - expected + 180.0).rem_euclid(360.0) - 180.0).abs() < 1e-6
}

#[test]
fn a_scale_transition_arrives_from_its_part_of_the_element_s_scale_and_keeps_its_turn() {
    let one: E = col![probe(20.0, 10.0)];
    let arriving = probe(20.0, 10.0).key(2_u64).scale(2.0).rotate(30.0);
    let two: E = col![probe(20.0, 10.0), arriving.transition(Transition::Scale(0.5))];
    let mut window = changed(&one, &two);
    assert_eq!(running(&window, 1, Channel::Scale), Some(2.0), "it grows to its own scale");
    assert_eq!(running(&window, 1, Channel::Rotation), None, "its turn does not move");
    let half_diagonal = 5.0_f64.hypot(10.0);
    let (distance, angle) = corner_from_center(child(&window, 1), 0);
    assert!((distance - half_diagonal).abs() < 1e-6, "from half of 2: {distance}");
    assert!(near_angle(angle, unturned() + 30.0), "turned already: {angle}");
    window.set_motion_time(nanos(MEDIUM));
    let (distance, angle) = corner_from_center(child(&window, 1), window.motion.now);
    assert!((distance - 2.0 * half_diagonal).abs() < 1e-6, "at its scale: {distance}");
    assert!(near_angle(angle, unturned() + 30.0), "{angle}");
}

#[test]
fn a_scale_transition_leaves_to_its_part_of_the_scale_with_the_turn_kept() {
    let rows = |keys: &[u64]| {
        column(keys.iter().map(|key| {
            probe(20.0, 10.0).key(*key).rotate(45.0).transition(Transition::Scale(0.25))
        }))
    };
    let mut window = changed(&rows(&[1, 2]), &rows(&[1]));
    window.paint();
    let column = window.node(&[]).unwrap().serial;
    let leaving = window.motion.leaving_from(column).next().expect("the row leaves");
    let motion = leaving.motion.as_deref().unwrap();
    assert_eq!(motion.running(Channel::Scale, 0).map(Moving::target), Some(0.25));
    assert!(motion.running(Channel::Rotation, 0).is_none(), "its turn does not move");
    let (distance, angle) = corner_from_center(leaving, 0);
    assert!((distance - 5.0_f64.hypot(10.0)).abs() < 1e-6, "it starts as it showed");
    assert!(near_angle(angle, unturned() + 45.0), "{angle}");
    let half = nanos(MEDIUM) / 2;
    let (distance, angle) = corner_from_center(leaving, half);
    assert!(distance < 5.0_f64.hypot(10.0) && distance > 0.25 * 5.0_f64.hypot(10.0));
    assert!(near_angle(angle, unturned() + 45.0), "{angle}");
    window.set_motion_time(nanos(MEDIUM));
    assert_eq!(window.motion.leaving_from(column).count(), 0, "gone once it shrank");
}

#[test]
fn an_animated_turn_moves_from_the_old_angle_to_the_new() {
    let turned =
        |degrees: f64| col![probe::<()>(20.0, 10.0).rotate(degrees).animate(Motion::Medium)];
    let mut window = changed(&turned(0.0), &turned(90.0));
    assert_eq!(running(&window, 0, Channel::Rotation), Some(90.0));
    assert_eq!(super::transform(child(&window, 0), 0), None, "it starts unturned");
    window.set_motion_time(nanos(MEDIUM) / 2);
    let (_, angle) = corner_from_center(child(&window, 0), window.motion.now);
    let turn = (angle - unturned()).rem_euclid(360.0);
    assert!(turn > 0.0 && turn < 90.0, "part of the way: {turn}");
    window.set_motion_time(nanos(MEDIUM));
    assert_eq!(running(&window, 0, Channel::Rotation), None);
}

#[test]
fn a_lifted_element_arriving_with_scale_hands_its_layer_the_scale_and_the_turn() {
    let one: E = col![probe(20.0, 10.0)];
    let arriving = probe(20.0, 10.0).key(2_u64).rotate(30.0).transition(Transition::Scale(0.5));
    let two: E = col![probe(20.0, 10.0), arriving];
    let mut window = lifting();
    drop(painted(&mut window, &one));
    drop(painted(&mut window, &two));
    let layers = window.take_element_layers();
    assert_eq!(layers.len(), 1, "the arriving element is lifted");
    let [_, _, opacity, scale, rotation] = layers[0].lifts;
    assert_eq!((opacity.rest, opacity.moving), (1.0, None));
    assert_eq!(scale.rest, 1.0);
    let (_, from, _) = scale.moving.expect("the render thread scales it");
    assert!((from - 0.5).abs() < 1e-9, "from half: {from}");
    assert!((rotation.rest - 30.0_f64.to_radians()).abs() < 1e-9, "turned, in radians");
    assert_eq!(rotation.moving, None, "and not turning");
}
