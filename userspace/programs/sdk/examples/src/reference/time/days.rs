// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Days of a calendar, by the countdown to a trip.

use dukui::access::Role;
use dukui::format::date;
use dukui::prelude::*;
use dukui::system;
use dukui::testing::TestApp;
use dukui::time::Weekday;

use crate::shown;

struct Countdown {
    start: Date,
}

#[derive(Commands)]
enum CountdownCommand {}

impl Component for Countdown {
    type Command = CountdownCommand;

    fn view(&self) -> Element<CountdownCommand> {
        // ANCHOR: today
        let nights_left = system::today().days_until(self.start);
        // ANCHOR_END: today
        // ANCHOR: Weekday
        let weekend = matches!(self.start.weekday(), Weekday::Saturday | Weekday::Sunday);
        // ANCHOR_END: Weekday
        col![
            text(date(self.start, DateStyle::Full)).heading(),
            text(t!("countdown-days", days = nights_left)),
            weekend.then(|| text(t!("countdown-weekend"))),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: CountdownCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn countdown() -> Countdown {
    Countdown { start: system::today().plus_days(12) }
}

#[dukui::preview]
fn today_picture() -> App {
    shown(countdown, 320.0, 140.0)
}

#[test]
fn the_days_to_a_trip_are_counted_from_today() {
    let start = Date::new(2027, 1, 9).expect("January has a 9th");
    let mut app = TestApp::showing(Countdown { start });
    app.set_now("2027-01-02T12:00:00Z".parse().expect("an instant"));
    app.expect(Role::Label, "7 days to go");
}

#[test]
fn a_month_later_is_the_same_day_of_the_month() {
    let Some(start) = Date::new(2026, 1, 31) else { panic!("January has 31 days") };
    // ANCHOR: Date
    let next_month = start.plus_months(1);
    let week_of = start.start_of_week(Weekday::Monday);
    // ANCHOR_END: Date
    assert_eq!(next_month, start.plus_days(28));
    assert_eq!(week_of.weekday(), Weekday::Monday);
}

#[test]
fn a_time_of_day_is_read_from_text() {
    // ANCHOR: Time
    let opens = Time::new(9, 30);
    let closes: Option<Time> = "17:00".parse().ok();
    // ANCHOR_END: Time
    assert!(closes.is_some_and(|closes| closes > opens));
}
