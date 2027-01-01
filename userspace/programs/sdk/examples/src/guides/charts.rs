// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rain gauge of the guide to charts.

use std::ops::RangeInclusive;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Clone)]
struct Day {
    date: Date,
    /// In millimeters; none when no one looked.
    rain: Option<f64>,
    sun: f64,
}

struct Gauge {
    days: Rows<Day>,
    chosen: Option<Date>,
    visible: RangeInclusive<Date>,
}

#[derive(Commands)]
#[commands(prefix = "gauge")]
enum GaugeCommand {
    #[command(internal)]
    Choose(Option<Date>),
    #[command(internal)]
    Show(RangeInclusive<Date>),
}

fn march(day: u8) -> Date {
    Date::new(2026, 3, day).expect("March has 31 days")
}

fn gauge() -> Gauge {
    let days = (1..=31).map(|day| Day {
        date: march(day),
        rain: (day != 9).then_some(f64::from(day % 7) * 2.5),
        sun: f64::from(12 - day % 5),
    });
    Gauge { days: days.collect(), chosen: None, visible: march(5)..=march(18) }
}

impl Gauge {
    // ANCHOR: chart
    fn rain(&self) -> Element<GaugeCommand> {
        chart![
            line_mark(&self.days, |day| (day.date, day.rain)).series(t!("gauge-rain")),
            line_mark(&self.days, |day| (day.date, day.sun)).series(t!("gauge-sun")),
            rule_y(12.5).label(t!("gauge-flood")),
        ]
        .selection(self.chosen, GaugeCommand::Choose)
        .describe(t!("gauge-name"))
        .height(Length::Fixed(200.0))
    }
    // ANCHOR_END: chart

    // ANCHOR: part
    fn part(&self) -> Element<GaugeCommand> {
        chart![bar_mark(&self.days, |day| (day.date, day.rain))]
            .x_visible(Some(self.visible.clone()), GaugeCommand::Show)
            .overview()
            .height(Length::Fixed(200.0))
    }
    // ANCHOR_END: part

    // ANCHOR: change
    /// The chart maps the days again after this, and only then.
    fn read(&mut self, day: Day) {
        self.days.make_mut().push(day);
    }
    // ANCHOR_END: change
}

impl Component for Gauge {
    type Command = GaugeCommand;

    fn view(&self) -> Element<GaugeCommand> {
        col![self.rain(), self.part()]
    }

    fn run(&mut self, command: GaugeCommand, _cx: &mut Cx<Gauge>) {
        match command {
            GaugeCommand::Choose(date) => self.chosen = date,
            GaugeCommand::Show(part) => self.visible = part,
        }
    }
}

#[dukui::preview]
fn rain() -> App {
    shown(gauge, 480.0, 440.0)
}

#[test]
fn the_arrows_read_the_rain_day_by_day_and_say_where_there_is_no_reading() {
    let mut gauge = gauge();
    gauge.read(Day { date: march(31), rain: Some(1.0), sun: 3.0 });
    gauge.chosen = Some(march(8));
    let mut app = TestApp::showing(gauge);
    let name = "Rain and sun in March";
    app.find(Role::Chart, name).perform(dukui::access::Action::Focus);
    app.press("Right");
    let said = app.find(Role::Chart, name).value();
    assert!(said.ends_with("no reading"), "{said}");
}
