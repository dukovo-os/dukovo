// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Days, times and lengths of time, by a flight.

use dukui::access::Role;
use dukui::clipboard::ClipboardData;
use dukui::format::{
    DurationStyle, date, duration, in_words, month_day, month_year, relative, time,
    time_with_seconds, weekday,
};
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Flight {
    day: Date,
    leaves: Time,
}

#[derive(Commands)]
enum FlightCommand {
    /// Copies when the flight leaves.
    CopyTime,
}

impl Flight {
    // ANCHOR: in_words
    /// The clipboard takes words, in the language of now.
    fn copy_time(&self, cx: &mut Cx<Self>) {
        cx.copy(ClipboardData::text(in_words(&time(self.leaves))));
    }
    // ANCHOR_END: in_words
}

impl Component for Flight {
    type Command = FlightCommand;

    fn view(&self) -> Element<FlightCommand> {
        let landed = self.day.at(self.leaves);
        col![
            // ANCHOR: month_year
            text(month_year(self.day)).heading(),
            // ANCHOR_END: month_year
            // ANCHOR: date
            // ANCHOR: DateStyle
            text(date(self.day, DateStyle::Long)),
            // ANCHOR_END: DateStyle
            // ANCHOR_END: date
            // ANCHOR: month_day
            text(month_day(self.day)),
            // ANCHOR_END: month_day
            // ANCHOR: weekday
            // ANCHOR: Width
            text(weekday(self.day.weekday(), Width::Long)),
            // ANCHOR_END: Width
            // ANCHOR_END: weekday
            // ANCHOR: time
            text(time(self.leaves)),
            // ANCHOR_END: time
            // ANCHOR: time_with_seconds
            text(time_with_seconds(self.leaves)),
            // ANCHOR_END: time_with_seconds
            // ANCHOR: duration
            // ANCHOR: DurationStyle
            text(duration(Duration::from_mins(135), DurationStyle::Spoken)),
            // ANCHOR_END: DurationStyle
            // ANCHOR_END: duration
            // ANCHOR: relative
            text(relative(landed, landed.plus(Duration::from_hours(3)))),
            // ANCHOR_END: relative
            button(FlightCommand::CopyTime),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: FlightCommand, cx: &mut Cx<Self>) {
        match command {
            FlightCommand::CopyTime => self.copy_time(cx),
        }
    }
}

fn flight() -> Flight {
    let day = Date::new(2026, 6, 12).expect("June has a 12th");
    Flight { day, leaves: Time::new(15, 30) }
}

#[dukui::preview]
fn date_picture() -> App {
    shown(flight, 280.0, 320.0)
}

#[test]
fn a_flight_says_when_in_the_person_s_words() {
    let mut app = TestApp::showing(flight());
    app.expect(Role::Label, "June 12, 2026");
    app.expect(Role::Label, "Jun 12");
    app.expect(Role::Label, "Friday");
    app.expect(Role::Label, "15:30:00");
    app.expect(Role::Label, "2 hours 15 minutes");
    app.expect(Role::Label, "3 hours ago");
}
