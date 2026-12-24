// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's choices about time and units, by the weather of a trip.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::system;
use dukui::testing::TestApp;
use dukui::time::{HourCycle, Measurement, Temperature};

use crate::shown;

struct Forecast {
    celsius: f64,
    kilometers: f64,
}

#[derive(Commands)]
enum ForecastCommand {}

impl Component for Forecast {
    type Command = ForecastCommand;

    fn view(&self) -> Element<ForecastCommand> {
        // ANCHOR: time_settings
        let settings = system::time_settings();
        // ANCHOR_END: time_settings
        // ANCHOR: Temperature
        let degrees = match settings.temperature() {
            Temperature::Fahrenheit => self.celsius * 9.0 / 5.0 + 32.0,
            _ => self.celsius,
        };
        // ANCHOR_END: Temperature
        // ANCHOR: Measurement
        let wind = match settings.measurement() {
            Measurement::Metric => t!("forecast-kilometers", speed = self.kilometers),
            _ => t!("forecast-miles", speed = (self.kilometers / 1.609).round()),
        };
        // ANCHOR_END: Measurement
        // ANCHOR: HourCycle
        let noon = match settings.hour_cycle() {
            HourCycle::H12 => t!("forecast-noon-12"),
            HourCycle::H23 => t!("forecast-noon-23"),
        };
        // ANCHOR_END: HourCycle
        col![text(t!("forecast-degrees", degrees = degrees)).heading(), text(wind), text(noon),]
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn run(&mut self, command: ForecastCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn forecast() -> Forecast {
    Forecast { celsius: 20.0, kilometers: 16.0 }
}

#[dukui::preview]
fn time_settings_picture() -> App {
    shown(forecast, 280.0, 140.0)
}

#[test]
fn a_forecast_starts_in_metric_units_and_follows_the_clock() {
    let mut app = TestApp::showing(forecast());
    app.expect(Role::Heading, "20 degrees");
    app.expect(Role::Label, "Wind 16 km/h");
    app.set_hour_cycle(HourCycle::H12);
    app.expect(Role::Label, "Warmest at 12 PM");
}
