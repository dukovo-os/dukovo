// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the hand holds: that it is over all else, in layers of its own that
//! a move of the hand moves alone; which landing it covers; and what flies
//! home, glides between containers and starts one after another.

use dukui_render::geometry::{Point, Rect, Size, Vector};

use crate::controls::golden::sheets_after;
use crate::controls::{card, text};
use crate::element::{Element, IntoElement};
use crate::layout::{Align, Inset, Length, scroll, stack};
use crate::motion::Motion;
use crate::style::{Elevation, Outline};
use crate::widget::probe::probe;
use crate::window_tree::WindowTree;
use crate::window_tree::env::Env;
use crate::{Text, row};

type E = Element<()>;

const SIZE: Size = Size::new(400.0, 300.0);

/// A window that lifts what moves into layers, as one on a screen does.
fn window(view: &E) -> WindowTree {
    let mut window = WindowTree::new(Env::for_tests());
    window.set_layered(true);
    window.set_lifting(true);
    shown(&mut window, view);
    window
}

fn shown(window: &mut WindowTree, view: &E) {
    window.show(&view.node);
    window.layout(SIZE);
    drop(window.paint());
    window.take_damage();
}

/// Two piles of cards 40 by 60, of which `held` are in the hand.
fn piles(cards: [&[u8]; 2], held: &[u8]) -> E {
    let pile = |nth: usize| {
        let cards = cards[nth].iter().enumerate().map(|(at, card)| {
            probe::<()>(40.0, 60.0)
                .lifted(held.contains(card))
                .transition_id(*card)
                .offset_y(10.0 * at as f64)
        });
        stack(cards).landing(nth).clip(Outline::Rect).key(nth)
    };
    row![pile(0), pile(1)].spacing(0.0)
}

/// The X and Y of each element's layer, in the order they are drawn.
fn layers(window: &mut WindowTree) -> Vec<(f64, f64)> {
    let layers = window.take_element_layers();
    layers.iter().map(|layer| (layer.lifts[0].rest, layer.lifts[1].rest)).collect()
}

#[test]
fn a_flat_element_in_the_hand_has_no_shadow_of_the_windows() {
    let far = |elevation: Option<Elevation>| {
        let held = probe::<()>(40.0, 60.0).lifted(true);
        let held = match elevation {
            Some(elevation) => held.shadow(elevation),
            None => held,
        };
        let mut window = window(&row![held.align_self(Align::Start)]);
        window.hold(Vector::default());
        window.layout(SIZE);
        drop(window.paint());
        -layers(&mut window)[0].0
    };
    let (flat, floats) = (far(Some(Elevation::Flat)), far(None));
    assert!(flat < 6.0, "its layer reaches {flat} beyond it");
    assert!(floats > 2.0 * flat, "the shadow of one that floats reaches {floats}");
}

#[test]
fn a_move_of_the_hand_paints_nothing_and_moves_each_held_layer() {
    let mut window = window(&piles([&[1, 2, 3], &[4]], &[]));
    assert!(window.take_element_layers().is_empty());
    window.hold(Vector::default());
    shown(&mut window, &piles([&[1, 2, 3], &[4]], &[2, 3]));
    let at_rest = layers(&mut window);
    assert_eq!(at_rest.len(), 2, "each held card is a layer");
    window.hold(Vector::new(70.0, 5.0));
    assert!(window.hand_moved() && !window.needs_paint() && !window.needs_layout());
    let moves = window.take_hand_moves().unwrap();
    let to: Vec<_> = moves.iter().map(|(_, [x, y])| (*x, *y)).collect();
    let moved: Vec<_> = at_rest.iter().map(|(x, y)| (x + 70.0, y + 5.0)).collect();
    assert_eq!(to, moved);
    window.hold(Vector::new(70.0, 5.0));
    assert!(!window.hand_moved(), "the hand is where it was");
    // Another view while the hand holds them has them where the hand is.
    shown(&mut window, &piles([&[1, 2, 3], &[4, 5]], &[2, 3]));
    assert_eq!(layers(&mut window), moved);
}

#[test]
fn a_move_with_a_change_of_the_view_is_painted() {
    let mut window = window(&piles([&[1], &[4]], &[1]));
    window.hold(Vector::default());
    window.layout(SIZE);
    drop(window.paint());
    window.hold(Vector::new(9.0, 0.0));
    window.show(&piles([&[1], &[4, 5]], &[1]).node);
    assert_eq!(window.take_hand_moves(), None);
}

#[test]
fn the_landing_covered_most_is_the_one_and_what_is_held_is_none() {
    let mut window = window(&piles([&[1, 2], &[4]], &[2]));
    window.hold(Vector::default());
    window.layout(SIZE);
    let under = |x: f64| {
        let held = Rect::new(Point::new(x, 100.0), Size::new(40.0, 60.0));
        window.landing_under(held).and_then(|key| key.downcast::<usize>().copied())
    };
    assert_eq!((under(0.0), under(19.0)), (Some(0), Some(0)));
    assert_eq!((under(21.0), under(70.0), under(80.0)), (Some(1), Some(1), None));
}

/// A scroll 40 high over what is 200 high, `held` or not.
fn scrolled(held: bool) -> E {
    let row = probe::<()>(40.0, 20.0).lifted(held).align_self(Align::Start);
    let far = probe::<()>(40.0, 100.0).landing(7_usize);
    let content = crate::col![row, probe::<()>(40.0, 80.0), far].spacing(0.0);
    crate::col![scroll(content).height(Length::Fixed(40.0))]
}

#[test]
fn what_is_held_in_a_scroll_is_painted_where_the_hand_moves_it() {
    let mut window = window(&scrolled(false));
    window.hold(Vector::default());
    shown(&mut window, &scrolled(true));
    let mut drawn = |to: f64| {
        window.hold(Vector::new(to, 0.0));
        assert_eq!(window.take_hand_moves(), None, "it has no layer to move");
        assert!(window.needs_paint());
        window.layout(SIZE);
        drop(window.paint());
        assert!(window.take_damage().window());
        format!("{:?}", window.take_scroll_layers()[0].content)
    };
    assert_ne!(drawn(8.0), drawn(16.0));
}

#[test]
fn a_landing_is_covered_only_where_it_shows() {
    let mut window = window(&scrolled(false));
    window.layout(SIZE);
    let held = Rect::new(Point::new(0.0, 110.0), Size::new(40.0, 20.0));
    assert!(window.landing_under(held).is_none(), "the scroll hides that part of it");
}

#[test]
fn a_click_reaches_a_lifted_element_before_what_lies_over_its_place() {
    let under = |lifted| {
        let low = probe::<()>(40.0, 60.0).lifted(lifted);
        crate::stack![low, probe::<()>(40.0, 60.0)]
    };
    let mut window = window(&under(false));
    let at = Point::new(10.0, 10.0);
    assert_eq!(window.hit(at)[0], [1]);
    shown(&mut window, &under(true));
    assert_eq!(window.hit(at), [vec![0], vec![]]);
}

#[test]
fn an_element_in_another_container_glides_from_where_it_was_above_all_else() {
    let mut window = window(&piles([&[1, 2], &[4]], &[]));
    let place = |window: &WindowTree, path: &[usize]| window.window_place(path).unwrap().origin;
    let (was, serial) = (place(&window, &[0, 1]), window.serial_at(&[0, 1]));
    shown(&mut window, &piles([&[1], &[4, 2]], &[]));
    assert_eq!(window.serial_at(&[1, 1]), serial, "it is the same element");
    let to = place(&window, &[1, 1]);
    let layers = window.take_element_layers();
    let [layer] = layers.as_slice() else { panic!("one card moves: {layers:?}") };
    let (motion, from, _) = layer.lifts[0].moving.expect("it moves across");
    assert_eq!(motion, dukui_render::motion::Motion::Medium);
    assert_eq!(layer.lifts[0].rest - from, to.x - was.x);
    // Arrived, it is in its pile as any other card.
    window.element_arrived(serial.unwrap());
    drop(window.paint());
    assert!(window.take_element_layers().is_empty());
}

#[test]
fn what_is_let_go_onto_another_container_flies_there_from_the_hand() {
    let mut window = window(&piles([&[1, 2], &[4]], &[]));
    window.hold(Vector::default());
    shown(&mut window, &piles([&[1, 2], &[4]], &[2]));
    window.hold(Vector::new(30.0, 90.0));
    let held = window.take_hand_moves().unwrap()[0].1;
    window.let_go(Vector::new(120.0, -40.0));
    shown(&mut window, &piles([&[1], &[4, 2]], &[]));
    let layers = window.take_element_layers();
    let [x, y, ..] = layers[0].lifts.map(|lift| lift.moving);
    let ((_, x, across), (_, y, down)) = (x.unwrap(), y.unwrap());
    assert_eq!([x, y], held, "from where the hand had it");
    assert_eq!((across, down), (120.0, -40.0), "at the hand's speed");
}

#[test]
fn the_motions_of_a_stagger_start_in_turn_and_the_last_within_300_milliseconds() {
    let rows = |cards: u64, across: f64| {
        let card = |card| probe::<()>(4.0, 2.0).key(card).offset_x(across);
        let each = (0..cards).map(|nth| card(nth).animate(Motion::Medium));
        crate::layout::col(each).spacing(0.0).stagger(std::time::Duration::from_millis(30))
    };
    let delays = |cards| {
        let mut window = window(&rows(cards, 0.0));
        shown(&mut window, &rows(cards, 50.0));
        let layers = window.take_element_layers();
        layers.iter().map(|layer| layer.delay / 1_000_000).collect::<Vec<_>>()
    };
    assert_eq!(delays(3), [0, 30, 60]);
    let many = delays(104);
    assert_eq!((many.len(), many[0], many[103]), (104, 0, 299), "closer together");
}

#[test]
fn what_flies_when_a_stagger_begins_flies_on_at_once() {
    let rows = |across: [f64; 3]| {
        let row = |nth: usize| probe::<()>(4.0, 2.0).key(nth).offset_x(across[nth]);
        let each = (0..3).map(|nth| row(nth).animate(Motion::Medium));
        crate::layout::col(each).spacing(0.0).stagger(std::time::Duration::from_millis(30))
    };
    let mut window = window(&rows([0.0; 3]));
    shown(&mut window, &rows([0.0, 50.0, 0.0]));
    window.set_motion_time(100_000_000);
    shown(&mut window, &rows([20.0, 80.0, 20.0]));
    let layers = window.take_element_layers();
    let delays: Vec<_> = layers.iter().map(|layer| layer.delay / 1_000_000).collect();
    assert_eq!(delays, [0, 0, 30], "only what is at rest waits");
}

#[test]
fn an_element_at_rest_costs_no_layer_and_a_flat_window_none_at_all() {
    let mut window = WindowTree::new(Env::for_tests());
    shown(&mut window, &piles([&[1, 2], &[4]], &[2]));
    window.hold(Vector::new(30.0, 0.0));
    assert!(!window.hand_moved() && window.needs_paint(), "a flat window paints each move");
    drop(window.paint());
    assert!(window.take_element_layers().is_empty());
}

#[test]
fn held_cards_in_their_variants() {
    let face = |card: &'static str, at: u8, held: bool| {
        let shown = card_of(card).lifted(held).transition_id(card);
        shown.offset_y(22.0 * f64::from(at))
    };
    let view: E = row![
        stack([face("9", 0, false), face("8", 1, true), face("7", 2, true)]),
        stack([face("Q", 0, false), face("J", 1, false)]),
    ]
    .spacing(12.0)
    .align(Align::Start)
    .padding(Inset::vertical(10.0).horizontal(45.0));
    sheets_after("held-cards", Size::new(202.0, 150.0), &view, &|window| {
        window.hold(Vector::new(36.0, 16.0));
    });
}

fn card_of(name: &'static str) -> E {
    card(text(Text::verbatim(name)))
        .width(Length::Fixed(50.0))
        .height(Length::Fixed(66.0))
        .into_element()
}
