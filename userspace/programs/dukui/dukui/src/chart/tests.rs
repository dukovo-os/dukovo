// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The steps from an app's items to what is drawn, without a window: lanes,
//! the model, the ticks and the reduction.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::mark::{Marks, Placed};
use super::model::{Model, Scales, Series};
use super::place::{Counts, sealed::Placed as _};
use super::reduce::{self, Dot};
use super::scale::Extent;
use super::ticks::{Step, Wall, ticks};
use super::{Rows, Scale, area_mark, bar_mark, line_mark, point_mark, rule_x, rule_y, sector_mark};
use crate::Text;
use crate::inspector::read::as_read;
use crate::rng::Rng;
use crate::time::steps::TimeStep;
use crate::time::{Date, DateTime, Time, TimeZone, Weekday};

/// The marks of `chart` as a model.
fn placed<X>(marks: impl Marks<X>) -> Vec<Placed<X>> {
    let mut chart = Vec::new();
    marks.add_to(&mut chart);
    chart
}

fn model_with<X>(marks: impl Marks<X>, scales: &Scales) -> Model {
    let layers: Vec<_> = placed(marks).into_iter().map(|mark| mark.layer).collect();
    Model::new(&layers, scales)
}

pub(super) fn model<X>(marks: impl Marks<X>) -> Model {
    model_with(marks, &Scales::default())
}

fn names(model: &Model) -> Vec<String> {
    let name = |series: &Series| series.name.as_ref().map_or_else(String::new, Text::in_english);
    model.series.iter().map(name).collect()
}

fn low_high(series: &Series) -> Vec<(f64, f64)> {
    (0..series.len()).map(|step| series.low_high(step)).collect()
}

fn date(month: u8, day: u8) -> Date {
    Date::new(2026, month, day).expect("a day of 2026")
}

#[test]
fn a_list_is_another_once_it_was_changed_and_copies_only_what_is_shared() {
    let mut rows = Rows::from(vec![1, 2, 3]);
    let shown = rows.clone();
    assert_eq!(rows, shown);
    rows.make_mut().push(4);
    assert_ne!(rows, shown);
    assert_eq!((rows.len(), shown.len()), (4, 3));
    let at = rows.as_ptr();
    drop(shown);
    rows.make_mut()[0] = 9;
    assert_eq!(rows.as_ptr(), at, "no one else holds it, so nothing is copied");
}

#[test]
fn a_later_view_of_the_same_list_maps_nothing_again() {
    static READ: AtomicUsize = AtomicUsize::new(0);
    let rows: Rows<f64> = (0..10).map(f64::from).collect();
    let view = |rows: &Rows<f64>| {
        let read = |value: &f64| {
            READ.fetch_add(1, Ordering::Relaxed);
            (*value, *value)
        };
        placed(line_mark(rows, read)).remove(0).layer
    };
    let first = view(&rows);
    first.gather();
    assert_eq!(READ.load(Ordering::Relaxed), 10);
    let mut second = view(&rows);
    assert!(second.same_as(&first));
    second.gather();
    assert_eq!(READ.load(Ordering::Relaxed), 10);
    let mut changed = rows.clone();
    changed.make_mut().push(1.0);
    assert!(!view(&changed).same_as(&first));
}

#[test]
fn an_item_without_a_value_is_a_gap_and_never_a_zero() {
    let items = [(0, Some(3.0)), (1, None), (2, Some(f64::NAN)), (3, Some(5.0))];
    let model = model(area_mark(&items, |item| *item));
    let series = &model.series[0];
    assert_eq!(
        (0..4).map(|step| series.reads(step)).collect::<Vec<_>>(),
        [true, false, false, true]
    );
    let runs = reduce::line(series, &Extent::new(0.0, 3.0), &Extent::new(0.0, 1.0), 100);
    assert_eq!(runs.len(), 2);
    assert_eq!(model.up.reach, Some((0.0, 5.0)));
}

#[test]
fn a_line_of_moments_breaks_where_nothing_was_read_for_too_long() {
    let items = [0_u32, 1, 2, 9, 10];
    let mark = line_mark(&items, |at| (*at, *at)).gap_after(Duration::from_secs(3));
    let model = model(mark);
    let runs = reduce::line(&model.series[0], &Extent::new(0.0, 10.0), &Extent::new(0.0, 1.0), 100);
    assert_eq!(runs.iter().map(Vec::len).collect::<Vec<_>>(), [3, 2]);
}

#[test]
fn a_line_goes_through_its_items_in_the_order_of_x() {
    let items = [(3, 1), (1, 2), (2, 3)];
    let model = model(line_mark(&items, |item| *item));
    let series = &model.series[0];
    assert_eq!((0..3).map(|step| series.along(step)).collect::<Vec<_>>(), [1.0, 2.0, 3.0]);
    assert_eq!((0..3).map(|step| series.item(step)).collect::<Vec<_>>(), [1, 2, 0]);
}

#[test]
fn a_key_splits_a_mark_into_a_series_each() {
    let items = [(0, "read", 4), (0, "written", 2), (1, "read", 5), (1, "written", 3)];
    let model = model(line_mark(&items, |item| (item.0, item.2)).series_by(|item| item.1));
    assert_eq!(names(&model), ["read", "written"]);
    let values = |series: &Series| [series.value(0), series.value(1)];
    assert_eq!(model.series.iter().map(values).collect::<Vec<_>>(), [[4.0, 5.0], [2.0, 3.0]]);
}

#[test]
fn marks_of_one_name_are_one_series_with_its_color_and_dash() {
    let items = [(0, 4), (1, 5)];
    let marks = |name: &'static str| {
        let line = line_mark(&items, |item| (item.0, item.1));
        let points = point_mark(&items, |item| (item.0, item.1));
        vec![line.series(Text::verbatim("Sales")), points.series(Text::verbatim(name))]
    };
    let numbers = |model: &Model| model.series.iter().map(|one| one.number).collect::<Vec<_>>();
    let model = super::tests::model(marks("Sales"));
    assert_eq!((numbers(&model), model.in_legend()), (vec![Some(1), Some(1)], vec![0]));
    let model = super::tests::model(marks("Costs"));
    assert_eq!((numbers(&model), model.in_legend()), (vec![Some(1), Some(2)], vec![0, 1]));
}

#[test]
fn stacked_bars_stand_on_one_another_and_those_below_zero_hang() {
    let items = [("a", 1, 3.0), ("a", 2, -1.0), ("a", 3, 2.0), ("a", 4, -4.0)];
    let bars = bar_mark(&items, |item| (item.0, item.2)).series_by(|item| item.1).stacked();
    let model = model(bars);
    let stood: Vec<_> = model.series.iter().flat_map(low_high).collect();
    assert_eq!(stood, [(0.0, 3.0), (0.0, -1.0), (3.0, 5.0), (-1.0, -5.0)]);
    assert_eq!(model.up.reach, Some((-5.0, 5.0)));
    assert!(model.series.iter().all(|series| series.slot == (0, 1)), "a stack is one bar");
}

#[test]
fn bars_of_several_series_stand_side_by_side() {
    let items = [("a", 1, 3), ("a", 2, 1)];
    let model = model(bar_mark(&items, |item| (item.0, item.2)).series_by(|item| item.1));
    assert_eq!(model.series.iter().map(|series| series.slot).collect::<Vec<_>>(), [(0, 2), (1, 2)]);
}

#[test]
fn bars_with_categories_up_the_chart_lie_flat() {
    let items = [("wide", 9.0), ("narrow", 2.0)];
    let model = model(bar_mark(&items, |item| (item.1, item.0)));
    assert!(model.flat);
    assert_eq!((model.along.counts, model.up.counts), (Counts::Categories, Counts::Numbers));
    assert_eq!(low_high(&model.series[0]), [(0.0, 9.0), (0.0, 2.0)]);
}

#[test]
fn stacked_series_after_the_eighth_are_added_up_as_the_others() {
    let items: Vec<(u32, u32)> = (0..2).flat_map(|x| (0..11).map(move |key| (x, key))).collect();
    let model = model(bar_mark(&items, |item| (item.0, 1)).series_by(|item| item.1).stacked());
    assert_eq!(model.series.len(), 9);
    let others = &model.series[8];
    assert_eq!((others.number, others.layer), (None, None));
    assert_eq!(names(&model)[8], "Other");
    assert_eq!(low_high(others), [(8.0, 11.0), (8.0, 11.0)]);
    let lines = self::model(line_mark(&items, |item| (item.0, 1)).series_by(|item| item.1));
    assert_eq!(lines.series.len(), 11, "lines cannot be added up");
}

#[test]
fn categories_keep_the_order_of_the_data_or_the_one_that_is_set() {
    let items = [("b", 1), ("a", 2), ("b", 3)];
    let order = |model: &Model| {
        model.along.categories.iter().map(|one| one.words.in_english()).collect::<Vec<_>>()
    };
    assert_eq!(order(&model(point_mark(&items, |item| *item))), ["b", "a"]);
    let scales = Scales { x: Some(Scale::categories(["c", "a", "b"])), ..Scales::default() };
    let model = model_with(point_mark(&items, |item| *item), &scales);
    assert_eq!(order(&model), ["c", "a", "b"]);
    assert_eq!((0..3).map(|step| model.series[0].along(step)).collect::<Vec<_>>(), [1.0, 2.0, 2.0]);
}

#[test]
fn a_rule_is_within_the_scale_and_takes_its_category_from_the_marks() {
    let items = [("b", 1), ("a", 2)];
    let marks = |chart: &mut Vec<Placed<&'static str>>| {
        bar_mark(&items, |item| *item).add_to(chart);
        rule_y(7).add_to(chart);
        rule_x("a").add_to(chart);
    };
    let mut chart = Vec::new();
    marks(&mut chart);
    let layers: Vec<_> = chart.into_iter().map(|mark| mark.layer).collect();
    let model = Model::new(&layers, &Scales::default());
    assert_eq!(model.up.reach, Some((0.0, 7.0)));
    assert_eq!(model.rules.iter().map(|rule| rule.at).collect::<Vec<_>>(), [7.0, 1.0]);
}

#[test]
fn slices_go_round_once_and_those_after_the_eighth_are_one() {
    let items: Vec<(String, f64)> = (0..12).map(|at| (format!("{at}"), 1.0)).collect();
    let model = model(sector_mark(&items, |item| (item.0.clone(), item.1)));
    assert_eq!(model.slices.len(), 8);
    let last = model.slices.last().expect("eight slices");
    assert_eq!((last.name.in_english().as_str(), last.number, last.value), ("Other", None, 5.0));
    let whole: f64 = model.slices.iter().map(|slice| slice.sweep).sum();
    assert!((whole - 1.0).abs() < 1e-12);
    let eight = self::model(sector_mark(&items[..8], |item| (item.0.clone(), item.1)));
    assert_eq!(eight.slices[7].number, Some(8), "the eighth stays itself when it is the last");
}

#[test]
fn a_slice_of_an_outer_ring_stands_within_the_one_before_it() {
    let items = [("a", 6.0, 0), ("a1", 2.0, 1), ("a2", 3.0, 1), ("b", 4.0, 0), ("b1", 4.0, 1)];
    let model = model(sector_mark(&items, |item| (item.0, item.1)).level(|item| item.2));
    let round = |value: f64| (value * 100.0).round() / 100.0;
    let placed: Vec<_> = model
        .slices
        .iter()
        .map(|slice| (round(slice.start), round(slice.sweep), slice.level, slice.number))
        .collect();
    assert_eq!(
        placed,
        [
            (0.0, 0.6, 0, Some(1)),
            (0.0, 0.2, 1, Some(1)),
            (0.2, 0.3, 1, Some(1)),
            (0.6, 0.4, 0, Some(2)),
            (0.6, 0.4, 1, Some(2)),
        ]
    );
}

/// The day the clocks of New York go forward in 2026.
fn new_york() -> Wall {
    let zone = TimeZone::named("America/New_York").expect("a zone of the test's");
    Wall { zone, first_day: Weekday::Sunday }
}

fn moment(date: Date, hour: u8, minute: u8) -> f64 {
    date.at_in(Time::new(hour, minute), new_york().zone).number()
}

#[test]
fn ticks_of_time_are_what_a_person_counts_in() {
    let day = date(5, 4);
    let hour = Extent::new(moment(day, 9, 0), moment(day, 9, 59));
    let stops = ticks(&hour, Counts::Moments, 5, new_york());
    assert_eq!(stops.step, Step::Time(TimeStep::Clock(900)));
    let quarters = [0, 15, 30, 45].map(|minute| moment(day, 9, minute));
    assert_eq!(stops.at, quarters);
    let days = Extent::new(date(1, 1).number(), date(12, 31).number());
    let stops = ticks(&days, Counts::Days, 5, new_york());
    let quarters = [1, 4, 7, 10].map(|month| date(month, 1).number());
    assert_eq!(
        (stops.step, stops.at.as_slice()),
        (Step::Time(TimeStep::Months(3)), quarters.as_slice())
    );
}

#[test]
fn a_week_begins_on_the_persons_first_day() {
    let days = Extent::new(date(3, 1).number(), date(3, 31).number());
    for (first_day, days_of_march) in
        [(Weekday::Sunday, [1, 8, 15, 22, 29].as_slice()), (Weekday::Monday, &[2, 9, 16, 23, 30])]
    {
        let stops = ticks(&days, Counts::Days, 6, Wall { first_day, ..new_york() });
        let wanted: Vec<f64> = days_of_march.iter().map(|day| date(3, *day).number()).collect();
        assert_eq!(stops.at, wanted, "{first_day:?}");
    }
}

#[test]
fn the_hours_stay_the_clocks_across_a_change_of_the_clocks() {
    let day = date(3, 8);
    let whole = Extent::new(moment(day, 0, 0), moment(day.plus_days(1), 0, 0));
    assert_eq!(whole.width(), 23.0 * 3600.0, "the clocks go forward");
    let stops = ticks(&whole, Counts::Moments, 5, new_york());
    let mut wanted: Vec<f64> = [0, 6, 12, 18].iter().map(|hour| moment(day, *hour, 0)).collect();
    wanted.push(moment(day.plus_days(1), 0, 0));
    assert_eq!(stops.at, wanted);
}

#[test]
fn powers_of_ten_are_the_ticks_of_a_log_scale() {
    let extent = Extent::new(1.0, 10_000.0).by_powers();
    let stops = ticks(&extent, Counts::Numbers, 10, new_york());
    let powers: Vec<f64> = stops.at.iter().map(|power| power.round()).collect();
    assert_eq!(powers, [1.0, 10.0, 100.0, 1000.0, 10_000.0]);
}

/// The pixels a line of `runs` covers in each column: from its lowest to its
/// highest value there, with what comes from the column before.
fn columns(runs: &[Vec<Dot>], extent: &Extent, columns: usize) -> Vec<Option<(f64, f64)>> {
    let mut covered: Vec<Option<(f64, f64)>> = vec![None; columns];
    let wide = columns as f64;
    let mut cover = |column: usize, value: f64| {
        let (low, high) = covered[column].unwrap_or((value, value));
        covered[column] = Some((low.min(value), high.max(value)));
    };
    for run in runs {
        for pair in run.windows(2) {
            let place = |dot: &Dot| extent.fraction(dot.along) * wide;
            let (from, to) = (place(&pair[0]), place(&pair[1]));
            let at = |x: f64| {
                let part = if to > from { (x - from) / (to - from) } else { 1.0 };
                pair[0].high + (pair[1].high - pair[0].high) * part.clamp(0.0, 1.0)
            };
            let (first, last) = (from.floor().max(0.0), to.floor().min(wide - 1.0));
            let mut column = first;
            while column <= last {
                cover(column as usize, at(from.max(column)));
                cover(column as usize, at(to.min(column + 1.0)));
                column += 1.0;
            }
        }
    }
    covered
}

#[test]
fn a_reduced_line_covers_the_pixels_of_the_whole_one() {
    let mut rng = Rng::seeded(27);
    let random = Cell::new(0.0);
    let mut next = || {
        random.set((rng.next_u64() >> 11) as f64 / (1_u64 << 53) as f64);
        random.get()
    };
    for round in 0..40 {
        let count = 500 + round * 97;
        let mut along = 0.0;
        let mut value = 0.0;
        let items: Vec<(f64, Option<f64>)> = (0..count)
            .map(|_| {
                along += next() * next();
                value += next() - 0.5;
                (along, (next() > 0.002).then_some(value))
            })
            .collect();
        let model = model(line_mark(&items, |item| *item));
        let (low, high) = model.along.reach.expect("there are items");
        let from = low + (high - low) * next() * 0.4;
        let extent = Extent::new(from, from + (high - low) * (0.2 + next() * 0.4));
        let across = 50;
        let whole = reduce::line(&model.series[0], &extent, &Extent::new(0.0, 1.0), usize::MAX / 8);
        let reduced = reduce::line(&model.series[0], &extent, &Extent::new(0.0, 1.0), across);
        let dots: usize = reduced.iter().map(Vec::len).sum();
        assert!(dots <= 4 * (across + 2) + 4 * reduced.len(), "{dots} dots");
        let (whole, reduced) =
            (columns(&whole, &extent, across), columns(&reduced, &extent, across));
        // A step is one of the 200 pixels that a chart is high.
        let (least, most) = model.up.reach.expect("there are values");
        let step = (most - least) / 200.0;
        for (column, (whole, reduced)) in whole.iter().zip(&reduced).enumerate() {
            match (whole, reduced) {
                (Some(whole), Some(reduced)) => {
                    let apart = (whole.0 - reduced.0).abs().max((whole.1 - reduced.1).abs());
                    assert!(apart <= step, "round {round}, column {column}: {whole:?} {reduced:?}");
                }
                (whole, reduced) => assert_eq!(whole, reduced, "round {round}, column {column}"),
            }
        }
    }
}

#[test]
fn bars_narrower_than_a_pixel_are_one_from_the_lowest_to_the_highest() {
    let items: Vec<(u32, f64)> = (0..1000).map(|at| (at, f64::from(at % 10))).collect();
    let model = model(bar_mark(&items, |item| *item));
    let blocks = reduce::blocks(&model.series[0], &Extent::new(-0.5, 999.5), 100);
    assert!(blocks.len() <= 101, "{}", blocks.len());
    assert!(blocks[1..99].iter().all(|block| (block.low, block.high) == (0.0, 9.0)));
}

#[test]
fn the_nearest_item_and_the_next_are_of_any_series() {
    let one = [0, 10, 20];
    let other = [13, 20];
    let mut chart = Vec::new();
    line_mark(&one, |at| (*at, 1)).add_to(&mut chart);
    line_mark(&other, |at| (*at, 2)).add_to(&mut chart);
    let layers: Vec<_> = chart.into_iter().map(|mark| mark.layer).collect();
    let model = Model::new(&layers, &Scales::default());
    assert_eq!(model.nearest(12.0), Some(13.0));
    assert_eq!(model.next(10.0, true), Some(13.0));
    assert_eq!(model.next(13.0, false), Some(10.0));
    assert_eq!((model.next(20.0, true), model.next(0.0, false)), (None, None));
    assert_eq!(model.ends(), Some((0.0, 20.0)));
}

#[test]
fn a_moment_goes_to_its_number_and_back() {
    let moment: DateTime = "2026-12-12T11:32:00Z".parse().expect("a moment");
    assert_eq!(DateTime::of_number(moment.number()), Some(moment));
    let before: DateTime = "1969-07-20T20:17:40Z".parse().expect("a moment");
    assert_eq!(DateTime::of_number(before.number()), Some(before));
}

/// How long a million readings take, in a release build: to be read and cut
/// to the pixels, which the pool does, and to be drawn, which the loop does.
/// Run it with `--release --ignored --nocapture`.
#[test]
#[ignore = "it measures times, which a release build alone has"]
fn the_times() {
    use std::time::Instant;

    let rows: Rows<(f64, f64)> = {
        let mut rng = Rng::seeded(11);
        (0..1_000_000).map(|at| (f64::from(at), (rng.next_u64() % 1_000) as f64)).collect()
    };
    let least = |what: &str, most: f64, run: &mut dyn FnMut()| {
        let took = (0..9).map(|_| {
            let from = Instant::now();
            run();
            from.elapsed()
        });
        let took = took.min().expect("nine runs").as_secs_f64() * 1e3;
        println!("{what}: {took:.2} ms of {most} ms");
        assert!(took <= most, "{what} took {took:.2} ms");
    };
    let cut = reduce::Cut {
        along: Extent::new(0.0, 999_999.0),
        up: Extent::new(0.0, 1_000.0),
        up_end: Extent::new(0.0, 1.0),
        size: crate::layout::Size::new(1_200.0, 400.0),
        scale: 2.0,
        flat: false,
    };
    least("a million readings read and cut", 20.0, &mut || {
        let model = model(line_mark(&rows, |one| *one));
        std::hint::black_box(cut.all(&model));
    });
    let chart: crate::Element<crate::controls::tests::Cmd> =
        crate::IntoElement::into_element(chart![line_mark(&rows, |one| *one)]);
    let mut window =
        crate::controls::tests::shown_in(crate::controls::tests::env(), &chart, 1_200.0, 400.0);
    least("the same drawn", 2.0, &mut || drop(std::hint::black_box(window.paint())));
}

/// The table of `chart`'s data in English.
fn table_of(marks: impl Marks<f64>) -> Vec<Vec<String>> {
    let chart: crate::chart::Chart<(), f64> = chart![marks];
    let kind = chart.kind();
    let model = Model::new(&kind.layers, &kind.scales);
    let lines = super::table::lines(&model, &kind, Wall::of_person());
    let words = |cell: &Text| as_read(&cell.in_english());
    lines.iter().map(|line| line.iter().map(words).collect()).collect()
}

#[test]
fn a_table_of_few_items_has_a_row_for_each() {
    let rows = [(1.0, Some(4.0)), (2.0, None), (3.0, Some(6.5))];
    assert_eq!(
        table_of(line_mark(&rows, |one| *one)),
        [["Where", "Value"], ["1", "4"], ["2", "no reading"], ["3", "6.5"]]
    );
}

#[test]
fn a_table_of_many_items_takes_them_together_by_a_round_step() {
    let rows: Rows<(f64, f64)> = (0..5_000).map(|at| (f64::from(at), f64::from(at % 10))).collect();
    let table = table_of(line_mark(&rows, |one| *one));
    assert_eq!(table.len(), 201, "a row for each 25, and the titles");
    assert_eq!(table[1], ["0 to 25", "0 to 9"]);
}

#[test]
fn a_part_of_a_long_series_reaches_as_far_as_its_items() {
    let mut rng = Rng::seeded(5);
    let rows: Rows<(f64, f64)> =
        (0..9_000).map(|at| (f64::from(at), (rng.next_u64() % 10_000) as f64)).collect();
    let model = model(line_mark(&rows, |one| *one));
    for (from, to) in [(0, 8_999), (10, 20), (1_000, 1_030), (1_023, 5_000), (4_096, 8_192)] {
        let items = rows[from..=to].iter().map(|one| one.1);
        let low = items.clone().fold(f64::INFINITY, f64::min);
        let high = items.fold(f64::NEG_INFINITY, f64::max);
        let reach = model.reach_between(from as f64, to as f64, false);
        assert_eq!(reach, Some((low, high)), "{from} to {to}");
    }
}
