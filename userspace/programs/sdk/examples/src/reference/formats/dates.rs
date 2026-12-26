// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Days, times and lengths of time, by a flight.

use dukui::access::Role;
use dukui::clipboard::ClipboardData;
use dukui::format::DurationStyle;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Flight {
    day: Date,
    leaves: Time,
    /// What `cx.now()` said last.
    now: DateTime,
}

#[derive(Commands)]
enum FlightCommand {
    /// Copies when the flight leaves.
    CopyTime,
}

impl Flight {
    // ANCHOR: in_words
    /// The clipboard takes a `String`: the time as the person's language
    /// writes it.
    fn copy_time(&self, cx: &mut Cx<Self>) {
        cx.copy(ClipboardData::text(format::in_words(&format::time(self.leaves))));
    }
    // ANCHOR_END: in_words
}

impl Component for Flight {
    type Command = FlightCommand;

    fn view(&self) -> Element<FlightCommand> {
        col![
            // ANCHOR: month_year
            text(format::month_year(self.day)).heading(),
            // ANCHOR_END: month_year
            // ANCHOR: month
            text(format::month(self.day)),
            // ANCHOR_END: month
            // ANCHOR: date
            // ANCHOR: DateStyle
            text(format::date(self.day, DateStyle::Long)),
            // ANCHOR_END: DateStyle
            // ANCHOR_END: date
            // ANCHOR: month_day
            text(format::month_day(self.day)),
            // ANCHOR_END: month_day
            // ANCHOR: long_month_day
            text(format::long_month_day(self.day)),
            // ANCHOR_END: long_month_day
            // ANCHOR: weekday
            // ANCHOR: Width
            text(format::weekday(self.day.weekday(), Width::Long)),
            // ANCHOR_END: Width
            // ANCHOR_END: weekday
            // ANCHOR: time
            text(format::time(self.leaves)),
            // ANCHOR_END: time
            // ANCHOR: time_with_seconds
            text(format::time_with_seconds(self.leaves)),
            // ANCHOR_END: time_with_seconds
            // ANCHOR: duration
            // ANCHOR: DurationStyle
            text(format::duration(Duration::from_mins(135), DurationStyle::Spoken)),
            // ANCHOR_END: DurationStyle
            // ANCHOR_END: duration
            // ANCHOR: relative
            text(format::relative(self.day.at(self.leaves), self.now)),
            // ANCHOR_END: relative
            button(FlightCommand::CopyTime),
        ]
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
    Flight { day, leaves: Time::new(15, 30), now: day.at(Time::new(18, 30)) }
}

#[dukui::preview]
fn date_picture() -> App {
    shown(flight, 280.0, 330.0)
}

#[test]
fn a_flight_says_when_in_the_person_s_words() {
    let mut app = TestApp::showing(flight());
    app.expect(Role::Label, "June 12, 2026");
    app.expect(Role::Label, "June");
    app.expect(Role::Label, "Jun 12");
    app.expect(Role::Label, "June 12");
    app.expect(Role::Label, "Friday");
    app.expect(Role::Label, "15:30:00");
    app.expect(Role::Label, "2 hours 15 minutes");
    app.expect(Role::Label, "3 hours ago");
}
