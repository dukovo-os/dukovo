// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Data drawn as marks, by a program that keeps the weather of a garden.

use dukui::access::Role;
use dukui::chart::{Curve, Scale};
use dukui::prelude::*;
use dukui::testing::TestApp;

struct Day {
    date: Date,
    /// In millimeters; none when no one looked.
    rain: Option<f64>,
    /// In hours.
    sun: f64,
    /// Which bed was watered, and with how many liters.
    bed: String,
    water: f64,
}

struct Weather {
    days: Rows<Day>,
}

#[derive(Commands)]
enum BedsCommand {
    /// Reads the gauge again.
    #[command(internal)]
    Look,
}

/// A chart of the weather.
type Drawn = Element<BedsCommand>;

fn april(day: u8) -> Date {
    Date::new(2026, 4, day).expect("April has 30 days")
}

impl Default for Weather {
    fn default() -> Weather {
        // ANCHOR: Rows
        let days: Rows<Day> = (1..=30)
            .map(|day| Day {
                date: april(day),
                rain: (day != 9).then_some(f64::from(day % 7) * 2.5),
                sun: f64::from(12 - day % 5),
                bed: ["Roses", "Beans", "Herbs"][usize::from(day % 3)].to_owned(),
                water: f64::from(5 + day % 4),
            })
            .collect();
        // ANCHOR_END: Rows
        Weather { days }
    }
}

impl Weather {
    fn marks(&self) -> [Drawn; 7] {
        // ANCHOR: chart
        let rain = chart![bar_mark(&self.days, |day| (day.date, day.rain))];
        // ANCHOR_END: chart
        // ANCHOR: line_mark
        let sun = chart![line_mark(&self.days, |day| (day.date, day.sun))];
        // ANCHOR_END: line_mark
        // ANCHOR: Curve
        let steps = line_mark(&self.days, |day| (day.date, day.sun)).curve(Curve::Step);
        // ANCHOR_END: Curve
        // ANCHOR: area_mark
        let both = chart![
            area_mark(&self.days, |day| (day.date, day.sun)).series(t!("gauge-sun")).stacked(),
            area_mark(&self.days, |day| (day.date, day.rain)).series(t!("gauge-rain")).stacked(),
        ];
        // ANCHOR_END: area_mark
        // ANCHOR: bar_mark
        let flat = chart![bar_mark(&self.days, |day| (day.water, day.bed.clone())).stacked()];
        // ANCHOR_END: bar_mark
        // ANCHOR: point_mark
        let points = chart![
            point_mark(&self.days, |day| (day.sun, day.rain)).series_by(|day| day.bed.clone())
        ];
        // ANCHOR_END: point_mark
        // ANCHOR: rect_mark
        let squares = chart![
            rect_mark(&self.days, |day| (day.date, day.bed.clone())).shade_by(|day| day.water)
        ];
        // ANCHOR_END: rect_mark
        [
            rain.into_element(),
            sun.into_element(),
            chart![steps].into_element(),
            both.into_element(),
            flat.into_element(),
            points.into_element(),
            squares.into_element(),
        ]
    }

    fn at_values(&self) -> [Drawn; 5] {
        let rain = || bar_mark(&self.days, |day| (day.date, day.rain));
        // ANCHOR: sector_mark
        let beds = [("Roses", 62.0), ("Beans", 58.0), ("Herbs", 71.0)];
        let ring = chart![sector_mark(&beds, |bed| *bed).inner_radius(0.7)];
        // ANCHOR_END: sector_mark
        // ANCHOR: rule_x
        let sown = chart![rain(), rule_x(april(12)).label(t!("gauge-sun"))];
        // ANCHOR_END: rule_x
        // ANCHOR: rule_y
        let flood = chart![rain(), rule_y(12.5).label(t!("gauge-flood"))];
        // ANCHOR_END: rule_y
        // ANCHOR: band_x
        let away = chart![band_x(april(9)..=april(14)), rain()];
        // ANCHOR_END: band_x
        // ANCHOR: band_y
        let enough = chart![band_y(4.0..=9.0).label(t!("gauge-rain")), rain()];
        // ANCHOR_END: band_y
        [
            ring.into_element(),
            sown.into_element(),
            flood.into_element(),
            away.into_element(),
            enough.into_element(),
        ]
    }

    fn axes(&self) -> [Drawn; 4] {
        let sun = || line_mark(&self.days, |day| (day.date, day.sun));
        // ANCHOR: Axis
        let named = chart![sun()].y_axis(Axis::y().title(t!("gauge-sun")));
        // ANCHOR_END: Axis
        // ANCHOR: Ticks
        let weekly = chart![sun()].x_axis(Axis::x().ticks(Ticks::every(7)));
        // ANCHOR_END: Ticks
        // ANCHOR: Scale
        let whole = chart![sun()].y_scale(Scale::linear(0.0..=24.0));
        // ANCHOR_END: Scale
        // ANCHOR: Legend
        let plain = chart![sun().series(t!("gauge-sun"))].legend(Legend::Hidden);
        // ANCHOR_END: Legend
        [named.into_element(), weekly.into_element(), whole.into_element(), plain.into_element()]
    }
}

impl Component for Weather {
    type Command = BedsCommand;

    fn view(&self) -> Element<BedsCommand> {
        let charts = self.marks().into_iter().chain(self.at_values()).chain(self.axes());
        let charts = charts.map(|chart| chart.height(Length::Fixed(140.0)));
        col(charts.enumerate().map(|(at, chart)| chart.key(at)))
    }

    fn run(&mut self, command: BedsCommand, _cx: &mut Cx<Self>) {
        let BedsCommand::Look = command;
    }
}

#[test]
fn a_ring_is_told_to_the_reader_as_one() {
    let mut app = TestApp::showing(Weather::default());
    app.settle();
    app.find_containing(Role::Chart, "Ring chart");
}
