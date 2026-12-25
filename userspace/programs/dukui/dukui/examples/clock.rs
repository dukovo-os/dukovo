// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Appendix A.3's clock for a taskbar, as the design writes it, and its
//! tests (with the `testing` feature): the time ticks on each whole minute, the button shows the time
//! and the date, and a press shows the month. Its messages are in
//! `i18n/en-US/clock.ftl`, and the record of its commands in
//! `commands/clock.toml`.

#![forbid(unsafe_code)]

use dukui::prelude::*;

// ANCHOR: commands
/// What a person can do with the clock.
#[derive(Commands)]
#[commands(prefix = "clock")]
enum ClockCommand {
    /// Shows this month's calendar under the clock, or hides it.
    #[command(view)]
    ShowCalendar(bool),

    /// Moves the calendar to another day.
    #[command(view)]
    ShowDay(Date),

    /// The time, on each new minute.
    #[command(internal)]
    Tick(DateTime),
}
// ANCHOR_END: commands

// ANCHOR: component
/// The time and the date, and a calendar when pressed.
#[derive(Default)]
struct Clock {
    /// Empty only until the first tick, before the first frame.
    now: Option<DateTime>,
    calendar_open: bool,
    /// The day the calendar shows, when it is not today.
    day: Option<Date>,
}

impl Component for Clock {
    type Command = ClockCommand;

    fn view(&self) -> Element<ClockCommand> {
        let Some(now) = self.now else {
            return Element::empty();
        };
        popover_button(self.calendar_open, ClockCommand::ShowCalendar, || self.month())
            .content(col![
                text(format::time(now.time())),
                text(format::date(now.date(), DateStyle::Short)).caption(),
            ])
            .into_element()
    }

    fn run(&mut self, command: ClockCommand, _cx: &mut Cx<Self>) {
        match command {
            ClockCommand::ShowCalendar(open) => {
                self.calendar_open = open;
                self.day = None;
            }
            ClockCommand::ShowDay(day) => self.day = Some(day),
            ClockCommand::Tick(now) => self.now = Some(now),
        }
    }

    // ANCHOR: subscription
    fn subscriptions(&self) -> Subscriptions<ClockCommand> {
        subscriptions![every(Duration::from_secs(60), ClockCommand::Tick)]
    }
    // ANCHOR_END: subscription
}

impl Clock {
    /// The popover's content: the month around the day shown.
    fn month(&self) -> Element<ClockCommand> {
        col![self.now.map(|now| calendar(self.day.unwrap_or(now.date()), ClockCommand::ShowDay))]
            .padding(Space::Related)
    }
}
// ANCHOR_END: component

// ANCHOR: preview
#[dukui::preview]
fn the_calendar_is_open() -> Clock {
    Clock { calendar_open: true, ..Clock::default() }
}
// ANCHOR_END: preview

fn main() -> dukui::Result {
    App::new("org.dukovo.clock").window(Clock::default).launch()
}

// ANCHOR: test
#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use dukui::access::Role;
    use dukui::testing::TestApp;
    use dukui::time::{HourCycle, TimeZone};

    /// The clock in Denver on December 7, 2026, two minutes before ten in
    /// the evening, on a 12-hour clock.
    fn clock() -> TestApp {
        let mut app = TestApp::showing(Clock::default());
        app.set_time_zone(TimeZone::named("America/Denver").expect("a zone"));
        app.set_hour_cycle(HourCycle::H12);
        app.set_now("2026-12-08T04:58:00Z".parse().expect("a moment"));
        app.settle(); // the app starts with these settings, and the clock ticks once
        app
    }

    fn shown(app: &mut TestApp) -> String {
        app.find(Role::ToggleButton, "Calendar").value()
    }

    #[test]
    fn the_clock_follows_the_minute_and_the_hour_cycle() {
        let mut app = clock();
        assert_eq!(shown(&mut app), "9:58 PM, 12/7/26");
        app.advance(Duration::from_secs(60));
        assert_eq!(shown(&mut app), "9:59 PM, 12/7/26");
        app.set_hour_cycle(HourCycle::H23);
        assert_eq!(shown(&mut app), "21:59, 12/7/26");
    }

    #[test]
    fn a_change_of_the_zone_or_the_clock_ticks_at_once() {
        let mut app = clock();
        app.set_time_zone(TimeZone::named("Asia/Tokyo").expect("a zone"));
        assert_eq!(shown(&mut app), "1:58 PM, 12/8/26");
        app.set_now("2027-01-01T00:00:30Z".parse().expect("a moment"));
        assert_eq!(shown(&mut app), "9:00 AM, 1/1/27");
        app.advance(Duration::from_secs(30));
        assert_eq!(shown(&mut app), "9:01 AM, 1/1/27", "on the whole minute");
    }

    #[test]
    fn a_press_shows_the_month_which_is_todays_again_once_closed() {
        let mut app = clock();
        app.expect_none(Role::Grid, "December 2026");
        app.click(Role::ToggleButton, "Calendar");
        app.click(Role::GridCell, "Tuesday, December 1, 2026");
        let day = |app: &mut TestApp| app.find(Role::Grid, "December 2026").value();
        assert_eq!(day(&mut app), "Tuesday, December 1, 2026");
        app.press("Escape");
        app.expect_none(Role::Grid, "December 2026");
        app.click(Role::ToggleButton, "Calendar");
        assert_eq!(day(&mut app), "Monday, December 7, 2026");
    }
}
// ANCHOR_END: test

#[cfg(all(test, feature = "testing"))]
mod whole_tests {
    use super::*;
    use dukui::access::Role;
    use dukui::testing::{Explore, TestApp};

    // ANCHOR: recording
    #[test]
    fn a_recording_opens_the_same_day_again() {
        let mut app = TestApp::showing(Clock::default());
        app.set_now("2026-12-08T04:58:00Z".parse().expect("a moment"));
        app.click(Role::ToggleButton, "Calendar");
        app.click(Role::GridCell, "Tuesday, December 1, 2026");
        let recording = app.recording();
        drop(app); // one app runs at a time

        let mut again = TestApp::showing(Clock::default());
        let played = again.replay(&recording);
        assert!(played.is_whole(), "{played}");
        let day = again.find(Role::Grid, "December 2026").value();
        assert_eq!(day, "Tuesday, December 1, 2026");
    }
    // ANCHOR_END: recording

    // ANCHOR: random
    #[test]
    fn the_clock_survives_random_use() {
        let fresh = || App::new("org.dukovo.clock").window(Clock::default);
        TestApp::new(fresh()).explore(Explore::steps(1_000).seed(7).fresh(fresh));
    }
    // ANCHOR_END: random
}
