// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A preview whose rows are in a file, by a week of rain.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

// ANCHOR: sample_rows
#[derive(serde::Deserialize)]
struct Day {
    date: Date,
    /// None where nobody looked: its cell is empty.
    rain: Option<f64>,
}

struct Rain {
    days: Rows<Day>,
}

#[dukui::preview]
fn sample_rows_picture() -> App {
    shown(|| Rain { days: Rows::from(sample_rows!("previews/week.csv")) }, 360.0, 200.0)
}
// ANCHOR_END: sample_rows

#[derive(Commands)]
#[commands(component = Rain)]
enum RainCommand {}

impl Component for Rain {
    type Command = RainCommand;

    fn view(&self) -> Element<RainCommand> {
        chart![bar_mark(&self.days, |day| (day.date, day.rain))]
            .describe(t!("rain-week"))
            .padding(Space::Margin)
    }

    fn run(&mut self, command: RainCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[test]
fn the_rows_of_the_file_are_in_the_chart() {
    let mut app = TestApp::new(sample_rows_picture());
    app.find(Role::Chart, "Rain in a week").perform(dukui::access::Action::Focus);
    app.press("Home");
    app.press("Right");
    app.press("Right");
    let said = app.find(Role::Chart, "Rain in a week").value();
    assert!(said.ends_with("11"), "{said}");
}
