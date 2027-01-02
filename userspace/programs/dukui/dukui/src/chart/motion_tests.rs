// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a chart goes from one state of its data to the next.

use std::sync::Arc;
use std::time::Duration;

use dukui_render::geometry::Size;

use super::model::Model;
use super::motion::Moves;
use super::reduce::{Block, Cut, Drawn};
use super::scale::Extent;
use super::tests::model;
use super::widget::Cuts;
use super::{bar_mark, line_mark, point_mark, sector_mark};
use crate::Text;

const fn ms(time: u64) -> Duration {
    Duration::from_millis(time)
}

/// `model` in a plot whose values go up to `most`.
fn cut(model: Model, most: f64) -> Cuts {
    let up = Extent::new(0.0, most);
    let (along, size) = (Extent::new(0.0, 10.0), Size::new(100.0, 100.0));
    let to = Cut { along, up, up_end: up, size, scale: 1.0, flat: false };
    let mut cuts = Cuts::default();
    (cuts.drawn, cuts.to, cuts.of) = (to.all(&model), Some(to), Arc::new(model));
    cuts
}

fn bars(values: [f64; 2], most: f64) -> Cuts {
    let days = [("Mon", values[0]), ("Tue", values[1])];
    cut(model(bar_mark(&days, |day| *day)), most)
}

/// The tops of the first series on its way; none when nothing moves.
fn tops(moves: &Moves) -> Option<Vec<f64>> {
    let (drawn, _) = moves.shown()?;
    let round = |value: f64| (value * 100.0).round() / 100.0;
    Some(match &drawn[0] {
        Drawn::Blocks(blocks) => blocks.iter().map(|block| round(block.high)).collect(),
        Drawn::Runs(runs) => runs.iter().flatten().map(|dot| round(dot.high)).collect(),
        Drawn::Density(..) => panic!("no density moves"),
    })
}

/// The window's clock reaches `now` with `to` as what the chart goes to.
fn at(moves: &mut Moves, to: &Cuts, now: Duration) {
    assert!(moves.due().is_some_and(|due| due <= now), "{:?} at {now:?}", moves.due());
    moves.tick(now);
    moves.show(to);
}

#[test]
fn bars_go_from_where_they_stood_on_the_screen_to_where_they_stand() {
    let (from, to) = (bars([5.0, 10.0], 10.0), bars([20.0, 10.0], 20.0));
    let mut moves = Moves::default();
    moves.begin(Cuts::default(), &from, false);
    assert_eq!(moves.due(), None, "a chart that rests wakes nobody");
    moves.begin(from, &to, false);
    moves.show(&to);
    // Half of the plot and all of it, by an axis that goes twice as far.
    assert_eq!(tops(&moves), Some(vec![10.0, 20.0]));
    at(&mut moves, &to, ms(1000));
    at(&mut moves, &to, ms(1080));
    let half = tops(&moves).expect("it is on the way");
    assert!(half[0] > 10.0 && half[0] < 20.0 && half[1] > 10.0 && half[1] < 20.0, "{half:?}");
    at(&mut moves, &to, ms(1160));
    assert_eq!(tops(&moves), None, "it is there");
    // Once more, for when the next state moves again.
    assert_eq!(moves.due(), Some(ms(1320)));
    at(&mut moves, &to, ms(1320));
    assert_eq!(moves.due(), None);
}

#[test]
fn a_state_soon_after_the_last_just_shows_as_a_stream_does() {
    let states: Vec<Cuts> = (1..=4).map(|top| bars([f64::from(top), 3.0], 10.0)).collect();
    let mut states = states.into_iter();
    let mut next = || states.next().expect("there are four");
    let (mut moves, first, second) = (Moves::default(), next(), next());
    moves.begin(first, &second, false);
    at(&mut moves, &second, ms(0));
    at(&mut moves, &second, ms(100));
    let third = next();
    moves.begin(second, &third, false);
    moves.show(&third);
    assert_eq!(tops(&moves), None);
    at(&mut moves, &third, ms(300));
    at(&mut moves, &third, ms(620));
    let fourth = next();
    moves.begin(third, &fourth, false);
    moves.show(&fourth);
    assert_eq!(tops(&moves), Some(vec![3.0, 3.0]), "it was quiet for long enough");
}

#[test]
fn less_motion_shows_everything_at_once_and_waits_for_nothing() {
    let (from, to) = (bars([5.0, 10.0], 10.0), bars([10.0, 5.0], 10.0));
    let mut moves = Moves::default();
    moves.begin(from, &to, true);
    moves.show(&to);
    assert_eq!((tops(&moves), moves.due()), (None, None));
}

#[test]
fn the_same_data_again_leaves_the_way_as_it_is() {
    let to = bars([10.0, 5.0], 10.0);
    let mut moves = Moves::default();
    moves.begin(bars([5.0, 10.0], 10.0), &to, false);
    at(&mut moves, &to, ms(0));
    at(&mut moves, &to, ms(80));
    let half = tops(&moves);
    let again = bars([10.0, 5.0], 10.0);
    moves.begin(to, &again, false);
    moves.show(&again);
    assert_eq!(tops(&moves), half);
}

#[test]
fn what_has_nothing_to_go_to_shows_at_once() {
    let line = |items: &[(f64, f64)]| cut(model(line_mark(items, |item| *item)), 10.0);
    let of = |name: &'static str, high: f64| {
        cut(model(line_mark(&[(1.0, high)], |item| *item).series(Text::verbatim(name))), 10.0)
    };
    let gap = [(1.0, 1.0), (2.0, f64::NAN), (3.0, 3.0)];
    let cases = [
        ("one more", line(&[(1.0, 1.0)]), line(&[(1.0, 2.0), (2.0, 3.0)])),
        ("other places", line(&[(1.0, 1.0), (2.0, 2.0)]), line(&[(2.0, 2.0), (3.0, 3.0)])),
        ("a gap", line(&[(1.0, 1.0), (2.0, 2.0), (3.0, 3.0)]), line(&gap)),
        ("another mark", bars([1.0, 2.0], 10.0), line(&[(0.0, 1.0), (1.0, 2.0)])),
        ("another series", of("Rain", 2.0), of("Snow", 3.0)),
        ("other days", bars([1.0, 2.0], 10.0), {
            cut(model(bar_mark(&[("Wed", 1.0), ("Thu", 5.0)], |day| *day)), 10.0)
        }),
    ];
    for (what, from, to) in cases {
        let mut moves = Moves::default();
        moves.begin(from, &to, false);
        moves.show(&to);
        assert_eq!(tops(&moves), None, "{what}");
    }
}

#[test]
fn a_line_bends_and_a_point_goes_both_ways() {
    let (from, to) = ([(1.0, 2.0), (3.0, 4.0)], [(1.0, 6.0), (3.0, 8.0)]);
    let mut moves = Moves::default();
    let line = cut(model(line_mark(&to, |item| *item)), 10.0);
    moves.begin(cut(model(line_mark(&from, |item| *item)), 10.0), &line, false);
    at(&mut moves, &line, ms(0));
    assert_eq!(tops(&moves), Some(vec![2.0, 4.0]));
    let point = |along: f64| cut(model(point_mark(&[(along, 5.0)], |item| *item)), 10.0);
    let (mut moves, to) = (Moves::default(), point(9.0));
    moves.begin(point(1.0), &to, false);
    at(&mut moves, &to, ms(0));
    at(&mut moves, &to, ms(80));
    let Some(([Drawn::Blocks(blocks)], _)) = moves.shown() else { panic!("it moves") };
    let [Block { along, .. }] = blocks[..] else { panic!("one point") };
    assert!(along > 1.0 && along < 9.0, "{along}");
}

#[test]
fn slices_turn_and_together_are_always_a_whole() {
    let pie = |parts: [f64; 3]| {
        let parts: Vec<_> = ["Photos", "Music", "Mail"].into_iter().zip(parts).collect();
        cut(model(sector_mark(&parts, |part| *part)), 10.0)
    };
    let (mut moves, to) = (Moves::default(), pie([4.0, 2.0, 2.0]));
    moves.begin(pie([2.0, 2.0, 4.0]), &to, false);
    at(&mut moves, &to, ms(0));
    at(&mut moves, &to, ms(48));
    let (_, slices) = moves.shown().expect("it moves");
    assert!(slices[0].sweep > 0.25 && slices[0].sweep < 0.5, "{}", slices[0].sweep);
    let whole: f64 = slices.iter().map(|slice| slice.sweep).sum();
    assert!((whole - 1.0).abs() < 1e-9);
    assert!((slices[1].start - slices[0].sweep).abs() < 1e-9);
}
