// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Charts page: each kind of mark once, and what a person does with a
//! chart.

use std::ops::RangeInclusive;
use std::panic::Location;

use dukui::prelude::*;
use dukui::time::Weekday;

use crate::code::{self, LookCommand};

/// How high a chart is.
const HIGH: f64 = 190.0;

/// How wide a card is at least, before the next goes under it.
const CARD: f64 = 230.0;

/// What a disk did in a minute, in megabytes a second.
struct Reading {
    /// Since nine o'clock.
    at: Duration,
    /// None while the computer was asleep.
    read: Option<f64>,
    written: f64,
    waiting: f64,
}

/// The hours of a day, by what they went to.
struct Day {
    name: Text,
    work: f64,
    play: f64,
    talk: f64,
}

/// A folder, with its size in gigabytes, and what that was a year ago.
struct Folder {
    name: Text,
    size: f64,
    before: f64,
}

pub struct Charts {
    readings: Rows<Reading>,
    days: Rows<Day>,
    folders: Rows<Folder>,
    /// Hour by hour for each day of a week, how much was done.
    squares: Rows<(u32, Text, f64)>,
    points: Rows<(f64, f64, Text)>,
    /// Eight kinds of something at five times: when, which and how much.
    kinds: Rows<(u32, u32, f64)>,
    long: Rows<(u32, f64)>,
    at: Option<Duration>,
    span: Option<RangeInclusive<Duration>>,
    part: RangeInclusive<u32>,
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum ChartsCommand {
    /// Chooses a time of the chart of lines.
    #[command(view)]
    At(Option<Duration>),
    /// Chooses a range of the chart of lines.
    #[command(view)]
    Span(Option<RangeInclusive<Duration>>),
    /// Shows a part of the long chart.
    #[command(view)]
    Part(RangeInclusive<u32>),
}

/// Values that look measured and are the same each time: they go up and
/// down around `middle`.
fn walk(middle: f64, seed: u32) -> impl Iterator<Item = f64> {
    let mut state = seed;
    (0u32..).map(move |step| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
        let noise = f64::from(state >> 16 & 0xff) / 255.0 - 0.5;
        middle + 8.0 * (f64::from(step) / 7.0).sin() + 7.0 * noise
    })
}

impl Default for Charts {
    fn default() -> Charts {
        let minutes = (0u64..60).zip(walk(66.0, 3)).zip(walk(41.0, 5)).zip(walk(22.0, 9));
        let readings = minutes.map(|(((minute, read), written), waiting)| Reading {
            at: Duration::from_secs(60 * (9 * 60 + minute)),
            read: (!(22..33).contains(&minute)).then_some(read),
            written,
            waiting,
        });
        let hours = [
            (22.0, 18.0, 8.0),
            (30.0, 14.0, 12.0),
            (25.0, 21.0, 6.0),
            (36.0, 17.0, 13.0),
            (44.0, 23.0, 11.0),
            (32.0, 20.0, 9.0),
            (18.0, 12.0, 5.0),
        ];
        let names = weekdays();
        let days = names.iter().zip(hours).map(|(name, (work, play, talk))| Day {
            name: name.clone(),
            work,
            play,
            talk,
        });
        let folders = [
            ("Videos", 87.0, 60.0),
            ("Pictures", 56.0, 48.0),
            ("Apps", 32.0, 40.0),
            ("Music", 23.0, 21.0),
        ];
        let folders =
            folders.map(|(name, size, before)| Folder { name: Text::verbatim(name), size, before });
        let squares = names.iter().zip(1u32..).flat_map(|(name, seed)| {
            let much = walk(50.0, seed * 7);
            (0..24).zip(much).map(|(hour, much)| (hour, name.clone(), much))
        });
        let kinds = [t!("charts-read"), t!("charts-written")];
        let points = walk(4.0, 31).zip(walk(50.0, 77)).take(40).enumerate();
        let points = points.map(|(index, (x, y))| {
            (x.abs() / 2.0, 3.0 * y - 100.0, kinds[usize::from(index % 3 == 0)].clone())
        });
        Charts {
            readings: readings.collect(),
            days: days.collect(),
            folders: folders.into_iter().collect(),
            squares: squares.collect(),
            points: points.collect(),
            kinds: (1..=8)
                .flat_map(|kind| {
                    let much = walk(8.0 * f64::from(kind), kind);
                    (0..5).zip(much).map(move |(at, much)| (at, kind, much))
                })
                .collect(),
            long: (0..5_000).zip(walk(50.0, 21)).collect(),
            at: None,
            span: None,
            part: 1_800..=2_400,
        }
    }
}

/// The names of a week's days, from Sunday.
fn weekdays() -> [Text; 7] {
    [
        Weekday::Sunday,
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
    ]
    .map(|day| format::weekday(day, Width::Short))
}

/// A chart in a card, over a line about it, its title and its code. None
/// while the person looks for something else.
#[track_caller]
fn shown(
    title: Text,
    chart: impl IntoElement<ChartsCommand>,
    about: Option<Text>,
) -> Option<Element<ChartsCommand>> {
    let chart = chart.height(Length::Fixed(HIGH));
    let chart = col![chart, about.map(|about| text(about).caption())];
    Some(card(code::place(Location::caller(), title, chart)?).min_width(CARD))
}

impl Charts {
    fn lines(&self) -> Element<ChartsCommand> {
        chart![
            line_mark(&self.readings, |one| (one.at, one.written)).series(t!("charts-written")),
            line_mark(&self.readings, |one| (one.at, one.waiting)).series(t!("charts-waiting")),
        ]
        .selection(self.at, ChartsCommand::At)
        .selection_range(self.span.clone(), ChartsCommand::Span)
        .describe(t!("charts-lines"))
        .into_element()
    }

    fn gap(&self) -> Element<ChartsCommand> {
        let hour = |minute: u64| Duration::from_secs(60 * (9 * 60 + minute));
        chart![
            band_x(hour(21)..=hour(33)).label(t!("charts-asleep")),
            line_mark(&self.readings, |one| (one.at, one.read)),
        ]
        .describe(t!("charts-gap"))
        .into_element()
    }

    fn parts(&self) -> Element<ChartsCommand> {
        chart![
            bar_mark(&self.days, |day| (day.name.clone(), day.work))
                .series(t!("charts-work"))
                .stacked(),
            bar_mark(&self.days, |day| (day.name.clone(), day.play))
                .series(t!("charts-play"))
                .stacked(),
            bar_mark(&self.days, |day| (day.name.clone(), day.talk))
                .series(t!("charts-talk"))
                .stacked(),
        ]
        .describe(t!("charts-parts"))
        .into_element()
    }

    fn flat(&self) -> Element<ChartsCommand> {
        chart![
            bar_mark(&self.folders, |one| (one.size, one.name.clone()))
                .series(t!("charts-this-year")),
            bar_mark(&self.folders, |one| (one.before, one.name.clone()))
                .series(t!("charts-last-year")),
        ]
        .x_axis(Axis::x().title(t!("charts-gigabytes")))
        .describe(t!("charts-flat"))
        .into_element()
    }

    fn areas(&self) -> Element<ChartsCommand> {
        chart![
            area_mark(&self.readings, |one| (one.at, one.written))
                .series(t!("charts-written"))
                .stacked(),
            area_mark(&self.readings, |one| (one.at, one.waiting))
                .series(t!("charts-waiting"))
                .stacked(),
        ]
        .y_axis(Axis::y().title(t!("charts-megabytes")))
        .describe(t!("charts-areas"))
        .into_element()
    }
}

impl Component for Charts {
    type Command = ChartsCommand;

    fn view(&self) -> Element<ChartsCommand> {
        let bars = chart![bar_mark(&self.days, |day| (day.name.clone(), day.work))]
            .describe(t!("charts-bars"));
        let play = chart![bar_mark(&self.days, |day| (day.name.clone(), day.play))]
            .describe(t!("charts-table"));
        let colors = chart![line_mark(&self.kinds, |one| (one.0, one.2)).series_by(|one| one.1)]
            .describe(t!("charts-colors"));
        let points =
            chart![point_mark(&self.points, |one| (one.0, one.1)).series_by(|one| one.2.clone())]
                .describe(t!("charts-points"));
        let squares =
            chart![rect_mark(&self.squares, |one| (one.0, one.1.clone())).shade_by(|one| one.2)]
                .describe(t!("charts-squares"));
        let ring = chart![
            sector_mark(&self.folders, |one| (one.name.clone(), one.size)).inner_radius(0.7)
        ]
        .describe(t!("charts-ring"));
        let rule = chart![
            line_mark(&self.readings, |one| (one.at, one.written)),
            band_y(0.0..=30.0).label(t!("charts-too-cold")),
            rule_y(80.0).label(t!("charts-too-warm")),
            rule_x(Duration::from_mins(9 * 60 + 40)),
        ]
        .y_axis(Axis::y().format(|value: f64| t!("charts-degrees", value = value)))
        .describe(t!("charts-rule"));
        let much = chart![area_mark(&self.long, |one| *one)]
            .x_visible(Some(self.part.clone()), ChartsCommand::Part)
            .overview()
            .describe(t!("charts-much"));
        let cards = [
            shown(t!("charts-lines"), self.lines(), Some(t!("charts-lines-about"))),
            shown(t!("charts-gap"), self.gap(), Some(t!("charts-gap-about"))),
            shown(t!("charts-bars"), bars, Some(t!("charts-bars-about"))),
            shown(t!("charts-parts"), self.parts(), None),
            shown(t!("charts-points"), points, Some(t!("charts-points-about"))),
            shown(t!("charts-squares"), squares, Some(t!("charts-squares-about"))),
            shown(
                t!("charts-ring"),
                ring.center(Text::verbatim("198"), t!("charts-gigabytes")),
                None,
            ),
            shown(t!("charts-rule"), rule, Some(t!("charts-rule-about"))),
            shown(t!("charts-flat"), self.flat(), None),
            shown(t!("charts-areas"), self.areas(), None),
            shown(t!("charts-colors"), colors, Some(t!("charts-colors-about"))),
            shown(t!("charts-table"), play, Some(t!("charts-table-about"))),
        ];
        col![
            grid_auto(CARD, cards.into_iter().flatten()),
            shown(t!("charts-much"), much, Some(t!("charts-much-about"))),
        ]
    }

    fn run(&mut self, command: ChartsCommand, _cx: &mut Cx<Charts>) {
        match command {
            ChartsCommand::At(at) => self.at = at,
            ChartsCommand::Span(span) => self.span = span,
            ChartsCommand::Part(part) => self.part = part,
        }
    }
}
