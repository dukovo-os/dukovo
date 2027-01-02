// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::panic::{AssertUnwindSafe, catch_unwind};

use dukui_render::tiles::{CallingThread, Pixels, Renderer};

use super::{decorative, decorative_or, icon};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::layout::{Length, Size};
use crate::style::ControlSize;
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Direction, Env};
use crate::{Text, col};

type E = Element<()>;

fn shown(env: Env, element: &E, width: f64, height: f64) -> WindowTree {
    let mut window = WindowTree::new(env);
    window.show(&element.node);
    window.layout(Size::new(width, height));
    window
}

/// The window's pixels at scale 1, premultiplied red, green, blue and alpha.
fn pixels(window: &mut WindowTree, side: u16) -> Vec<u8> {
    let scene = window.paint();
    let mut data = vec![0_u8; usize::from(side) * usize::from(side) * 4];
    let mut target = Pixels::new(&mut data, side, side, usize::from(side) * 4).unwrap();
    Renderer::new().draw(&scene, &mut target, None, &CallingThread);
    data
}

fn right_to_left() -> Env {
    let mut env = Env::for_tests();
    env.direction = Direction::RightToLeft;
    env
}

fn flipped(data: &[u8], side: usize) -> Vec<u8> {
    (0..side)
        .flat_map(|row| {
            (0..side).rev().flat_map(move |column| {
                let at = (row * side + column) * 4;
                [at, at + 1, at + 2, at + 3]
            })
        })
        .map(|at| data[at])
        .collect()
}

#[test]
fn a_described_icon_is_an_image_and_a_decorative_one_is_not_read() {
    let view = col![icon("go-home", Text::verbatim("Home")), decorative("go-home")];
    let mut window = shown(Env::for_tests(), &view, 100.0, 100.0);
    let nodes = window.access_nodes();
    assert_eq!(nodes.len(), 1, "only the described icon has a node");
    assert_eq!(nodes[0].path, [0]);
    assert_eq!(nodes[0].node.role(), Some(Role::Image));
    assert_eq!(nodes[0].node.name(), Some(&Text::verbatim("Home")));
}

#[test]
fn an_icon_takes_its_control_size_s_icon_size_unless_its_place_says_otherwise() {
    let own = |view: E| {
        let window = shown(Env::for_tests(), &col![view], 200.0, 200.0);
        window.node(&[0]).unwrap().place.size
    };
    // go-home is drawn at 16 pixels and folder at 48: neither sets the size.
    assert_eq!(own(decorative("go-home")), Size::new(16.0, 16.0));
    assert_eq!(own(decorative("folder")), Size::new(16.0, 16.0));
    assert_eq!(own(decorative("folder").control_size(ControlSize::Small)), Size::new(16.0, 16.0));
    assert_eq!(own(decorative("folder").control_size(ControlSize::Large)), Size::new(24.0, 24.0));
    let large = col![decorative::<()>("go-home")].control_size(ControlSize::Large);
    let window = shown(Env::for_tests(), &large, 200.0, 200.0);
    assert_eq!(window.node(&[0]).unwrap().place.size, Size::new(24.0, 24.0));
    let placed = decorative::<()>("folder").width(Length::Fixed(48.0)).height(Length::Fixed(48.0));
    assert_eq!(own(placed), Size::new(48.0, 48.0));
}

#[test]
fn an_icon_is_drawn_at_each_size_a_place_gives() {
    for side in [16_u16, 24, 32, 48, 96, 128] {
        let length = Length::Fixed(f64::from(side));
        let view: E = decorative::<()>("folder").width(length).height(length).into_element();
        let mut window = shown(Env::for_tests(), &col![view], f64::from(side), f64::from(side));
        assert_eq!(
            window.node(&[0]).unwrap().place.size,
            Size::new(f64::from(side), f64::from(side))
        );
        let drawn = pixels(&mut window, side);
        let inked = drawn.chunks(4).filter(|pixel| pixel[3] > 0).count();
        assert!(inked > usize::from(side), "{side}: {inked} pixels drawn");
    }
}

#[test]
fn an_icon_that_points_is_mirrored_in_a_right_to_left_window() {
    let view: E = decorative("go-next").into_element();
    let left_to_right = pixels(&mut shown(Env::for_tests(), &view, 16.0, 16.0), 16);
    let right_to_left = pixels(&mut shown(right_to_left(), &view, 16.0, 16.0), 16);
    assert!(left_to_right.chunks(4).any(|pixel| pixel[3] > 0), "it draws");
    assert_eq!(right_to_left, flipped(&left_to_right, 16));
}

#[test]
fn an_icon_that_does_not_point_is_drawn_the_same_in_both_directions() {
    let view: E = decorative("go-home").into_element();
    let left_to_right = pixels(&mut shown(Env::for_tests(), &view, 16.0, 16.0), 16);
    let right_to_left = pixels(&mut shown(right_to_left(), &view, 16.0, 16.0), 16);
    assert_eq!(left_to_right, right_to_left);
}

#[test]
fn keep_direction_stops_the_mirroring() {
    let view: E = decorative("go-next").keep_direction();
    let left_to_right = pixels(&mut shown(Env::for_tests(), &view, 16.0, 16.0), 16);
    let right_to_left = pixels(&mut shown(right_to_left(), &view, 16.0, 16.0), 16);
    assert_eq!(left_to_right, right_to_left);
}

#[test]
fn a_later_view_with_another_name_draws_the_other_icon() {
    let mut window = shown(Env::for_tests(), &decorative("go-home"), 48.0, 48.0);
    let before = pixels(&mut window, 48);
    let other: E = decorative("folder");
    window.show(&other.node);
    window.layout(Size::new(48.0, 48.0));
    assert_ne!(pixels(&mut window, 48), before);
}

#[test]
fn a_name_from_a_file_that_the_set_lacks_draws_the_other_icon() {
    let drawn = |view: E| pixels(&mut shown(Env::for_tests(), &view, 16.0, 16.0), 16);
    assert_eq!(drawn(decorative_or("no-such-icon", "folder")), drawn(decorative("folder")));
    assert_eq!(drawn(decorative_or("go-home", "folder")), drawn(decorative("go-home")));
}

#[test]
fn an_unknown_name_panics_in_a_debug_build_and_names_the_set() {
    let env = Env::for_tests();
    let directory = env.icons.directory().display().to_string();
    let view: E = decorative("no-such-icon");
    let outcome = catch_unwind(AssertUnwindSafe(|| shown(env, &view, 100.0, 100.0)));
    let payload = outcome.err().expect("a debug build refuses the name");
    let message = payload.downcast_ref::<String>().expect("the panic carries a message");
    assert_eq!(
        message,
        &format!("there is no icon called `no-such-icon` in the icon set at {directory}")
    );
}

#[test]
fn a_tinted_icon_is_drawn_whole_in_the_color_of_the_data() {
    let red = dukui_render::color::Color::rgb8(180, 0, 0);
    let view: E = col![decorative("go-home").tint(red)];
    let mut window = shown(Env::for_tests(), &view, 32.0, 32.0);
    let data = pixels(&mut window, 32);
    // The most covered pixels are the data's color, and no pixel brings in
    // a color of the icon's own file.
    assert!(
        data.as_chunks::<4>().0.iter().any(|p| p[0] > 150 && p[1] < 80 && p[2] < 80),
        "drawn red"
    );
    assert!(data.as_chunks::<4>().0.iter().all(|p| p[1] < 90), "no other color");
}
