// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the marks, a sheet for each kind, in the variants of
//! every widget's sheet (see `controls::golden`).

use std::time::Duration;

use super::{
    Axis, Legend, Rows, Ticks, area_mark, band_x, bar_mark, line_mark, point_mark, rect_mark,
    rule_y, sector_mark,
};
use crate::controls::golden::{sheets_after, sheets_at_whole_scales};
use crate::controls::tests::Cmd;
use crate::element::Element;
use crate::layout::{Length, Size};
use crate::style::Token;
use crate::testing::{TestApp, Variants};
use crate::{Component, Cx, IntoElement, Text, col, row};

type E = Element<Cmd>;

/// A panel, with room about its chart.
const PANEL: Size = Size::new(310.0, 190.0);

fn show(name: &str, chart: impl IntoElement<Cmd>) {
    let view: E = col![chart.height(Length::Fixed(170.0))].padding(10.0);
    sheets_at_whole_scales(name, PANEL, &view);
}

/// A walk that is the same in every run, from 0 to 100 around `middle`.
fn walk(middle: f64, seed: u32) -> impl Iterator<Item = f64> {
    let mut state = seed;
    (0..48).map(move |step| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
        let noise = f64::from(state >> 16 & 0xff) / 255.0 - 0.5;
        middle + 8.0 * (f64::from(step) / 7.0).sin() + 7.0 * noise
    })
}

struct Reading {
    at: Duration,
    read: Option<f64>,
    written: f64,
    waiting: f64,
}

fn readings() -> Rows<Reading> {
    walk(66.0, 3)
        .zip(walk(41.0, 5))
        .zip(walk(22.0, 9))
        .enumerate()
        .map(|(step, ((read, written), waiting))| Reading {
            at: Duration::from_secs(75 * step as u64),
            read: (!(20..28).contains(&step)).then_some(read),
            written,
            waiting,
        })
        .collect()
}

#[test]
fn a_chart_halfway_to_other_data() {
    let state = |hours: [f64; 4], sizes: [f64; 3]| -> E {
        let days: Rows<_> = DAYS.into_iter().zip(hours).collect();
        let sizes: Rows<_> = ["Photos", "Music", "Mail"].into_iter().zip(sizes).collect();
        let line = line_mark(&days, |day| (day.0, day.1));
        row![
            chart![bar_mark(&days, |day| (day.0, day.1))].width(Length::Fixed(140.0)),
            chart![line, point_mark(&days, |day| (day.0, day.1))].width(Length::Fixed(140.0)),
            chart![sector_mark(&sizes, |size| *size).inner_radius(0.5)].width(Length::Fixed(140.0)),
        ]
        .height(Length::Fixed(130.0))
        .padding(10.0)
    };
    let from = state([10.0, 40.0, 20.0, 30.0], [60.0, 25.0, 15.0]);
    let to = state([60.0, 20.0, 80.0, 10.0], [20.0, 30.0, 50.0]);
    sheets_after("chart-moves", Size::new(480.0, 150.0), &from, &|window| {
        window.show(&to.node);
        window.layout(Size::new(480.0, 150.0));
        for now in [0, 60] {
            window.tick_widgets(Duration::from_millis(now));
        }
    });
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const HOURS: [(f64, f64, f64); 7] = [
    (22.0, 18.0, 8.0),
    (30.0, 14.0, 12.0),
    (25.0, 21.0, 6.0),
    (36.0, 17.0, 13.0),
    (44.0, 23.0, 11.0),
    (32.0, 20.0, 9.0),
    (18.0, 12.0, 5.0),
];

#[test]
fn lines_with_a_gap_and_a_goal_in_their_variants() {
    let readings = readings();
    show(
        "chart_line",
        chart![
            band_x(Duration::from_secs(1425)..=Duration::from_mins(35))
                .label(Text::verbatim("asleep")),
            line_mark(&readings, |one| (one.at, one.read)).series(Text::verbatim("Read")),
            line_mark(&readings, |one| (one.at, one.written)).series(Text::verbatim("Written")),
            line_mark(&readings, |one| (one.at, one.waiting)).series(Text::verbatim("Waiting")),
            rule_y(90.0).label(Text::verbatim("too much from here")),
        ],
    );
}

#[test]
fn small_charts_in_a_field_in_their_variants() {
    let readings = readings();
    let small = |chart: crate::chart::Chart<Cmd, Duration>| {
        chart.compact().sunken().height(Length::Fixed(38.0)).width(Length::Fixed(122.0))
    };
    let view: E = row![
        small(chart![area_mark(&readings, |r| (r.at, r.read))]),
        small(chart![line_mark(&readings, |r| (r.at, r.written)).color(Token::Warn)]),
    ]
    .spacing(10.0)
    .padding(10.0);
    sheets_at_whole_scales("chart-sunken", Size::new(274.0, 58.0), &view);
}

#[test]
fn areas_on_one_another_in_their_variants() {
    let readings = readings();
    show(
        "chart_area",
        chart![
            area_mark(&readings, |one| (one.at, one.written))
                .series(Text::verbatim("Written"))
                .stacked(),
            area_mark(&readings, |one| (one.at, one.waiting))
                .series(Text::verbatim("Waiting"))
                .stacked(),
        ]
        .y_axis(Axis::y().title(Text::verbatim("Megabytes a second"))),
    );
}

#[test]
fn bars_in_their_variants() {
    let days: Vec<_> = DAYS.into_iter().zip(HOURS).collect();
    show(
        "chart_bar",
        chart![
            bar_mark(&days, |day| (day.0, day.1.0)).annotate(|day| crate::format::number(day.1.0))
        ],
    );
}

#[test]
fn bars_in_parts_in_their_variants() {
    let days: Vec<_> = DAYS.into_iter().zip(HOURS).collect();
    show(
        "chart_bar_parts",
        chart![
            bar_mark(&days, |day| (day.0, day.1.0)).series(Text::verbatim("Work")).stacked(),
            bar_mark(&days, |day| (day.0, day.1.1)).series(Text::verbatim("Play")).stacked(),
            bar_mark(&days, |day| (day.0, day.1.2)).series(Text::verbatim("Talk")).stacked(),
        ],
    );
}

#[test]
fn bars_that_lie_flat_side_by_side_in_their_variants() {
    let folders = [("Videos", 87.0, 60.0), ("Pictures", 56.0, 48.0), ("Apps", 32.0, 40.0)];
    show(
        "chart_bar_flat",
        chart![
            bar_mark(&folders, |one| (one.1, one.0)).series(Text::verbatim("This year")),
            bar_mark(&folders, |one| (one.2, one.0)).series(Text::verbatim("Last year")),
        ]
        .x_axis(Axis::x().title(Text::verbatim("GB"))),
    );
}

/// Five points of each of eight series.
fn eight() -> Rows<(f64, f64, u32)> {
    (0..8)
        .flat_map(|key| {
            let up = walk(f64::from(key) * 11.0 + 10.0, key + 1);
            up.step_by(9).enumerate().map(move |(step, y)| (step as f64 + 0.3, y, key + 1))
        })
        .collect()
}

#[test]
fn points_of_eight_series_in_their_variants() {
    let points = eight();
    show("chart_point", chart![point_mark(&points, |one| (one.0, one.1)).series_by(|one| one.2)]);
}

#[test]
fn squares_from_little_to_much_in_their_variants() {
    let squares: Vec<(u32, usize, f64)> = (0..7)
        .flat_map(|day| {
            let much = walk(50.0, day as u32 * 7 + 1);
            much.take(24).enumerate().map(move |(hour, much)| (hour as u32, day, much))
        })
        .collect();
    show(
        "chart_square",
        chart![rect_mark(&squares, |one| (one.0, DAYS[one.1])).shade_by(|one| one.2)]
            .x_axis(Axis::x().ticks(Ticks::every(6))),
    );
}

#[test]
fn a_ring_in_its_variants() {
    let folders = [("Videos", 87.0), ("Pictures", 56.0), ("Apps", 32.0), ("Music", 23.0)];
    show(
        "chart_ring",
        chart![sector_mark(&folders, |one| *one).inner_radius(0.7)]
            .center(Text::verbatim("198"), Text::verbatim("GB")),
    );
}

#[test]
fn rings_of_folders_in_folders_in_their_variants() {
    let folders = [
        ("Videos", 87.0, 0),
        ("Films", 50.0, 1),
        ("Holidays", 30.0, 1),
        ("Pictures", 56.0, 0),
        ("Phone", 40.0, 1),
        ("Apps", 32.0, 0),
    ];
    show(
        "chart_rings",
        chart![sector_mark(&folders, |one| (one.0, one.1)).inner_radius(0.35).level(|one| one.2)]
            .legend(Legend::Automatic),
    );
}

#[test]
fn a_part_of_the_data_over_the_strip_of_it_all_in_their_variants() {
    let days: Vec<(u32, f64)> = (0..).zip(walk(50.0, 21)).collect();
    show(
        "chart_part",
        chart![line_mark(&days, |one| *one)].x_visible(Some(12..=26), |_| Cmd::Save).overview(),
    );
}

/// The points of eight series, which a person who sees fewer colors tells
/// apart by their shapes.
struct Points(Rows<(f64, f64, u32)>);

impl Component for Points {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        chart![point_mark(&self.0, |one| (one.0, one.1)).series_by(|one| one.2)]
            .height(Length::Fixed(230.0))
            .into_element()
    }

    fn run(&mut self, _command: Cmd, _cx: &mut Cx<Points>) {}
}

#[test]
fn eight_series_through_the_screens_color_filters() {
    let mut app = TestApp::showing(Points(eight()));
    app.snapshot_in("chart", Variants::COLOR_FILTERS);
}
