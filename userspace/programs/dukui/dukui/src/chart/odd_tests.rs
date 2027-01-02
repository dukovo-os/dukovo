// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Charts of odd data: values that are no numbers, one item or none, scales
//! that the data does not fit, and lists that change while the pool goes
//! through them.

use std::any::Any;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use dukui_platform::EventLoop;
use dukui_render::golden as pixels;
use dukui_render::tiles::CallingThread;

use super::plan::Plan;
use super::widget::ChartWidget;
use super::{
    Axis, Curve, Rows, Scale, Ticks, area_mark, band_x, band_y, bar_mark, line_mark, point_mark,
    rect_mark, rule_x, rule_y, sector_mark,
};
use crate::access::Action;
use crate::controls::tests::{Cmd, E, act, env, nodes, shown, shown_in};
use crate::element::IntoElement;
use crate::inspector::read::as_read;
use crate::layout::Size;
use crate::time::Date;
use crate::window_tree::WindowTree;
use crate::{Text, log};

/// Draws `chart` at sizes from none to a large one, sends it each key, and
/// says how long the longest of these took.
fn draw(name: &str, chart: impl IntoElement<Cmd>) {
    let view: E = chart.into_element();
    for (width, height) in [(0.0, 0.0), (90.0, 40.0), (300.0, 200.0), (900.0, 500.0)] {
        let from = Instant::now();
        let mut window = shown_in(env(), &view, width, height);
        let scene = window.paint();
        if width > 0.0 {
            let (renderer, workers) = (pixels::scalar_renderer(), CallingThread);
            drop(pixels::draw(&scene, width, height, &renderer, &workers));
        }
        for action in [Action::Increment, Action::Increment, Action::Decrement, Action::ShowTable] {
            act(&mut window, action);
        }
        window.layout(Size::new(width, height));
        drop(window.paint());
        nodes(&mut window);
        let took = from.elapsed();
        assert!(took < Duration::from_secs(8), "{name} at {width} by {height} took {took:?}");
    }
}

/// Has `look` look at the chart in `window`.
fn chart_in<T>(window: &WindowTree, look: impl FnOnce(&ChartWidget) -> T) -> T {
    window.first_wanting(|widget| {
        let widget: &dyn Any = widget;
        look(widget.downcast_ref::<ChartWidget>().expect("a chart"))
    })
}

fn plan_in<T>(window: &WindowTree, look: impl FnOnce(&Plan) -> T) -> T {
    chart_in(window, |chart| look(chart.plan.as_ref().expect("it is laid out")))
}

#[test]
fn numbers_that_are_none_and_numbers_without_measure_are_drawn_and_read() {
    let odd = [
        (0.0, f64::NAN),
        (1.0, f64::INFINITY),
        (f64::NAN, 1.0),
        (f64::NEG_INFINITY, 2.0),
        (2.0, 1e300),
        (3.0, -1e300),
        (4.0, 5e-324),
        (4.0, 0.0),
        (4.0, 3.0),
        (-1.0, 7.0),
    ];
    draw("a line", chart![line_mark(&odd, |one| *one)]);
    draw("a curve", chart![line_mark(&odd, |one| *one).curve(Curve::Monotone)]);
    draw("an area", chart![area_mark(&odd, |one| *one).stacked()]);
    draw("bars", chart![bar_mark(&odd, |one| *one).series_by(|one| one.1).stacked()]);
    draw("points", chart![point_mark(&odd, |one| *one).size_by(|one| one.1)]);
    draw("squares", chart![rect_mark(&odd, |one| *one).shade_by(|one| one.1)]);
    draw("rules", chart![line_mark(&odd, |one| *one), rule_x(f64::NAN), rule_y(f64::INFINITY)]);
    let slices = odd.map(|(at, value)| (format!("{at}"), value));
    draw("a pie", chart![sector_mark(&slices, Clone::clone).level(|one| one.1 as usize)]);
    let ends = [(f64::MIN, f64::MIN), (f64::MAX, f64::MAX)];
    draw("the ends of all numbers", chart![line_mark(&ends, |one| *one)]);
    let whole = [(0, u64::MAX), (1, 0)];
    draw("the largest whole number", chart![bar_mark(&whole, |one| *one)]);
}

#[test]
fn no_item_and_one_item_are_charts_too() {
    let day = Date::new(2026, 12, 24).expect("a day");
    for items in [vec![], vec![(day, 5.0)]] {
        draw("a line", chart![line_mark(&items, |one| *one)]);
        draw("bars", chart![bar_mark(&items, |one| *one)]);
        draw("squares", chart![rect_mark(&items, |one| *one).shade_by(|one| one.1)]);
        let slices: Vec<(&str, f64)> = items.iter().map(|one| ("one", one.1)).collect();
        draw("a ring", chart![sector_mark(&slices, |one| *one).inner_radius(0.9)]);
    }
    draw("no mark at all", chart![None::<super::Rule<f64>>]);
}

#[test]
fn data_that_its_scales_do_not_fit_is_drawn_as_far_as_it_goes() {
    let rows: Vec<(f64, f64)> = (0..200).map(|at| (f64::from(at), 1e12 * f64::from(at))).collect();
    let small = || Scale::linear(0.0..=1.0);
    for series in 1..=3 {
        // The second and the third have dashes, of which a line as long as
        // this one has a great many.
        let marks = || (0..series).map(|_| line_mark(&rows, |one| *one)).collect::<Vec<_>>();
        draw("lines", chart![marks()].y_scale(small()).x_scale(small()));
    }
    draw("bars", chart![bar_mark(&rows, |one| *one)].y_scale(small()));
    draw(
        "the wrong way round",
        chart![line_mark(&rows, |one| *one)].y_scale(Scale::linear(9.0..=1.0)),
    );
    draw("no powers", chart![area_mark(&rows, |one| *one)].y_scale(Scale::log(0.0..=10.0)));
    draw(
        "a window beside the data",
        chart![line_mark(&rows, |one| *one)].x_visible(Some(900.0..=1e9), |_| Cmd::Save).overview(),
    );
    draw(
        "a window the wrong way round",
        chart![line_mark(&rows, |one| *one)].x_visible(Some(90.0..=10.0), |_| Cmd::Save).overview(),
    );
}

#[test]
fn ten_thousand_categories_and_a_hundred_series_are_drawn_in_time() {
    let items: Rows<(String, f64)> = (0..10_000).map(|at| (format!("item {at}"), 1.0)).collect();
    draw("bars", chart![bar_mark(&items, |one| (one.0.clone(), one.1))]);
    draw("flat bars", chart![bar_mark(&items, |one| (one.1, one.0.clone()))]);
    draw("slices", chart![sector_mark(&items, |one| (one.0.clone(), one.1))]);
    let many: Rows<(u32, u32)> = (0..1_000).map(|at| (at / 100, at % 100)).collect();
    draw("lines", chart![line_mark(&many, |one| *one).series_by(|one| one.1)]);
}

#[test]
fn the_values_end_at_a_tick_at_both_ends_whatever_the_height() {
    for most in [3.0, 7.0, 61.0, 82.0, 99.0, 101.0, 1234.5, 0.007] {
        let rows = [(0.0, most / 3.0), (1.0, most)];
        for height in [70.0, 110.0, 180.0, 300.0, 700.0] {
            for flat in [false, true] {
                let up: E = if flat {
                    let named = [("one", most / 3.0), ("two", most)];
                    chart![bar_mark(&named, |one| (one.1, one.0))].into_element()
                } else {
                    chart![line_mark(&rows, |one| *one)].into_element()
                };
                let window = shown_in(env(), &up, 320.0, height);
                plan_in(&window, |plan| {
                    let lines = if flat { &plan.downward } else { &plan.across };
                    let has = |place: f64| lines.iter().any(|line| (line - place).abs() < 1e-6);
                    let (one, other) = if flat {
                        (plan.plot.left(), plan.plot.right())
                    } else {
                        (plan.plot.top(), plan.plot.bottom())
                    };
                    assert!(has(one) && has(other), "to {most}, {height} high: {lines:?}");
                });
            }
        }
    }
}

/// The words of the axes of `chart` in English.
fn labels(chart: impl IntoElement<Cmd>) -> Vec<String> {
    let window = shown_in(env(), &chart.into_element(), 360.0, 200.0);
    let read = |label: &super::plan::Label| as_read(label.laid.text());
    plan_in(&window, |plan| plan.labels.iter().map(read).collect())
}

#[test]
fn lengths_of_time_read_as_close_as_their_ticks_stand() {
    let seconds = |most: f64| {
        let rows = [(0.0, 0.0), (1.0, most)];
        labels(chart![line_mark(&rows, |one| (one.0, Duration::from_secs_f64(one.1)))])
    };
    assert!(seconds(0.016).contains(&"20 ms".to_owned()), "{:?}", seconds(0.016));
    assert!(seconds(1.2).contains(&"0.5 s".to_owned()), "{:?}", seconds(1.2));
    assert!(seconds(50.0).contains(&"0:30".to_owned()), "{:?}", seconds(50.0));
    assert!(seconds(7000.0).contains(&"1:00:00".to_owned()), "{:?}", seconds(7000.0));
}

#[test]
fn whole_things_have_no_ticks_between_them() {
    let rows = [(0_u32, 1_u32), (1, 2), (2, 3)];
    let labels = labels(chart![line_mark(&rows, |one| *one)]);
    assert!(labels.iter().all(|label| !label.contains('.')), "{labels:?}");
}

#[test]
fn one_day_alone_stands_among_the_days_beside_it() {
    let rows = [(Date::new(2026, 12, 24).expect("a day"), 5)];
    let labels = labels(chart![line_mark(&rows, |one| *one)]);
    assert!(labels.contains(&"Thu".to_owned()), "{labels:?}");
}

#[test]
fn steps_that_an_app_asks_for_are_counted_from_the_first_of_its_days() {
    let day = |day| Date::new(2026, 12, day).expect("a day");
    let rows: Vec<(Date, u8)> = (1..=29).map(|at| (day(at), at)).collect();
    let axis = || Axis::x().ticks(Ticks::every(7));
    let labels = labels(chart![line_mark(&rows, |one| *one)].x_axis(axis()));
    for first in ["Dec 1", "Dec 8", "Dec 29"] {
        assert!(labels.contains(&first.to_owned()), "{first}: {labels:?}");
    }
}

#[test]
fn the_words_of_a_rule_lie_beside_the_data_where_there_is_room() {
    // The line lies under the rule at the end and far from it at the start.
    let rows: Vec<(f64, f64)> =
        (0..50).map(|at| (f64::from(at), if at < 25 { 10.0 } else { 88.0 })).collect();
    let chart = chart![
        line_mark(&rows, |one| *one),
        rule_y(95.0).label(Text::verbatim("too warm")),
        band_x(2.0..=20.0).label(Text::verbatim("night")),
        band_y(500.0..=600.0).label(Text::verbatim("out of view")),
    ];
    let window = shown_in(env(), &chart.into_element(), 360.0, 200.0);
    plan_in(&window, |plan| {
        let [Some(warm), Some(night), None] = plan.rules.as_slice() else {
            panic!("two of the three have words");
        };
        assert!(!warm.covers && warm.label.at.x < plan.plot.center().x);
        assert!(!night.covers);
    });
}

#[test]
fn a_legend_leaves_the_plot_most_of_the_chart_and_counts_what_it_leaves_out() {
    let rows: Vec<(u32, u32)> = (0..160).map(|at| (at / 40, at % 40)).collect();
    let chart = chart![line_mark(&rows, |one| *one).series_by(|one| one.1)];
    let window = shown_in(env(), &chart.into_element(), 300.0, 200.0);
    plan_in(&window, |plan| {
        assert!(plan.plot.height() > 70.0, "{}", plan.plot.height());
        let entries = plan.legend.len() - 1;
        let last = plan.legend.last().expect("a legend");
        assert_eq!(as_read(last.name.laid.text()), format!("and {} more", 40 - entries));
        assert!(last.name.at.x + last.name.laid.size().width <= 300.0);
    });
    drop(log::take());
}

#[test]
fn a_ninth_series_and_a_density_are_told_to_the_developer() {
    drop(log::take());
    let rows: Vec<(u32, u32)> = (0..18).map(|at| (at / 9, at % 9)).collect();
    drop(shown(&chart![line_mark(&rows, |one| *one).series_by(|one| one.1)].into_element()));
    assert!(log::take().iter().any(|line| line.contains("9 series")));
    drop(shown(
        &chart![bar_mark(&rows, |one| *one).series_by(|one| one.1).stacked()].into_element(),
    ));
    assert_eq!(log::take(), Vec::<String>::new(), "the ninth of a stack is one of the others");
    let points: Rows<(u32, u32)> = (0..100_001).map(|at| (at, at)).collect();
    drop(shown(&chart![point_mark(&points, |one| *one)].into_element()));
    assert!(log::take().iter().any(|line| line.contains("density")));
}

#[test]
fn a_scale_by_powers_has_no_place_for_zero_so_the_line_has_a_gap_there() {
    let rows = [(0.0, 10.0), (1.0, 100.0), (2.0, 0.0), (3.0, 100.0), (4.0, 10.0)];
    let chart = chart![area_mark(&rows, |one| *one)].y_scale(Scale::log(1.0..=1000.0));
    let window = shown_in(env(), &chart.into_element(), 300.0, 200.0);
    chart_in(&window, |chart| {
        let super::reduce::Drawn::Runs(runs) = &chart.drawn_series()[0] else {
            panic!("an area is runs");
        };
        assert_eq!(runs.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
        assert!(runs.iter().flatten().all(|dot| dot.low == 1.0), "it stands on the least power");
    });
}

/// A window whose long lists go to the pool, and the loop that this wakes.
fn with_pool(view: &E) -> (WindowTree, EventLoop) {
    let events = EventLoop::new().expect("an event loop");
    let env = env();
    env.pictures.attach(events.waker());
    (shown_in(env, view, 300.0, 200.0), events)
}

/// Has `window` take what the pool has made until it asks for nothing more,
/// and draws it each time, as the loop does.
fn settle(window: &mut WindowTree) -> usize {
    let (until, mut turns) = (Instant::now() + Duration::from_secs(30), 0);
    while crate::pool::ask::waiting() > 0 {
        assert!(Instant::now() < until, "the pool never answers");
        if window.widgets_due().is_some() {
            window.tick_widgets(Duration::ZERO);
            window.layout(Size::new(300.0, 200.0));
            drop(window.paint());
            turns += 1;
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    turns
}

/// Bars in the colors of the data and points over them with words, all of
/// which are read by an item's place.
fn long(count: u32, points: bool) -> E {
    let rows: Rows<(u32, f64)> = (0..count).map(|at| (at, f64::from(at % 50))).collect();
    let few: Rows<(u32, f64)> = (0..40).map(|at| (at * 500, 20.0)).collect();
    chart![
        bar_mark(&rows, |one| *one).shade_by(|one| one.1),
        points.then(|| {
            point_mark(&few, |one| *one)
                .annotate(|one| crate::format::number(one.0))
                .item_name(|_| Text::verbatim("a point"))
        }),
    ]
    .into_element()
}

#[test]
fn a_long_list_that_shrinks_while_the_pool_goes_through_it_shows_what_it_was() {
    let (mut window, _events) = with_pool(&long(60_000, true));
    settle(&mut window);
    chart_in(&window, |chart| assert_eq!(chart.model.series[0].len(), 60_000));
    // Fewer items, and a mark less: what is drawn still names the old ones.
    window.show(&long(21_000, false).node);
    window.layout(Size::new(300.0, 200.0));
    drop(window.paint());
    nodes(&mut window);
    act(&mut window, Action::Increment);
    settle(&mut window);
    chart_in(&window, |chart| {
        assert_eq!((chart.model.series.len(), chart.model.series[0].len()), (1, 21_000));
    });
    // A short one is there at once, and nothing of the long comes after it.
    window.show(&long(61_000, true).node);
    window.show(&long(10, false).node);
    window.layout(Size::new(300.0, 200.0));
    drop(window.paint());
    settle(&mut window);
    chart_in(&window, |chart| assert_eq!(chart.model.series[0].len(), 10));
}

#[test]
fn data_that_changes_faster_than_the_pool_goes_through_it_still_shows() {
    let (mut window, _events) = with_pool(&long(60_000, false));
    let mut shown = std::collections::BTreeSet::new();
    let until = Instant::now() + Duration::from_secs(30);
    // A view each turn, whether or not the last one's data has come.
    for count in 0.. {
        window.show(&long(60_001 + count, false).node);
        window.tick_widgets(Duration::ZERO);
        window.layout(Size::new(300.0, 200.0));
        drop(window.paint());
        shown.insert(chart_in(&window, ChartWidget::drawn_items));
        if shown.len() > 4 {
            break;
        }
        assert!(Instant::now() < until, "only {shown:?} were ever drawn");
    }
}

#[test]
fn a_chart_that_is_taken_away_asks_for_nothing_more() {
    static GONE: AtomicBool = AtomicBool::new(false);
    let rows: Rows<(f64, f64)> = (0..60_000).map(|at| (f64::from(at), 1.0)).collect();
    // The pool is held at the first item until the chart is gone.
    let held = chart![line_mark(&rows, |one| {
        while !GONE.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
        *one
    })];
    let (mut window, _events) = with_pool(&held.into_element());
    let before = crate::pool::ask::waiting();
    let gone: E = crate::text(Text::verbatim("gone")).into_element();
    window.show(&gone.node);
    let after = crate::pool::ask::waiting();
    GONE.store(true, Ordering::Release);
    assert!(before > 0 && after == 0, "{before} asked, {after} left");
}

#[test]
fn one_more_reading_maps_its_own_mark_and_nothing_on_the_loop() {
    static HERE: AtomicUsize = AtomicUsize::new(0);
    static AWAY: AtomicUsize = AtomicUsize::new(0);
    static OTHER: AtomicUsize = AtomicUsize::new(0);
    thread_local! {
        static IS_LOOP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    IS_LOOP.set(true);
    let view = |fed: &Rows<f64>, still: &Rows<f64>| -> E {
        chart![
            line_mark(fed, |value| {
                (if IS_LOOP.get() { &HERE } else { &AWAY }).fetch_add(1, Ordering::Relaxed);
                (*value, *value)
            }),
            line_mark(still, |value| {
                OTHER.fetch_add(1, Ordering::Relaxed);
                (*value, *value)
            }),
        ]
        .into_element()
    };
    let mut fed: Rows<f64> = (0..30_000).map(f64::from).collect();
    let still = fed.clone();
    let (mut window, _events) = with_pool(&view(&fed, &still));
    settle(&mut window);
    let counts = || [&HERE, &AWAY, &OTHER].map(|count| count.swap(0, Ordering::Relaxed));
    assert_eq!(counts(), [0, 30_000, 30_000]);
    fed.make_mut().push(30_000.0);
    window.show(&view(&fed, &still).node);
    window.layout(Size::new(300.0, 200.0));
    // The model once, and the cut of it. Either may be there as soon as it is
    // asked for, which needs no turn.
    let turns = settle(&mut window);
    assert!(turns <= 2, "{turns} turns");
    assert_eq!(counts(), [0, 30_001, 0]);
}

#[test]
fn an_axis_reaches_down_to_what_hangs_below_zero_in_a_long_chart() {
    let rows: Rows<(f64, f64)> =
        (0..5_000).map(|at| (f64::from(at), -f64::from(at % 700) - 1.0)).collect();
    let chart = chart![bar_mark(&rows, |one| *one)];
    let kind = crate::IntoElement::<Cmd>::into_element(chart);
    let window = shown_in(env(), &kind, 360.0, 200.0);
    plan_in(&window, |plan| {
        assert!(plan.up.low <= -700.0 && plan.up.high >= 0.0, "{:?}", (plan.up.low, plan.up.high));
    });
}
