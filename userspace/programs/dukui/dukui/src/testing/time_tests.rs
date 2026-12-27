// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test app's zone and clock: the views that read `system::today()` are
//! built again when the day or the zone changes and not before, and
//! `cx.today()` follows the zone.

use std::cell::Cell;
use std::time::Duration;

use super::TestApp;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::system;
use crate::time::TimeZone;
use crate::{Attributes, Commands, Component, Cx, Text, button, col, meter, text};

#[derive(Clone, Debug, PartialEq)]
enum DayCommand {
    Note,
}

impl Commands for DayCommand {
    fn id(&self) -> &'static str {
        "day.note"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Note"))
    }
}

/// Shows today, how many times it was described, and the day a command
/// noted.
#[derive(Default)]
struct Diary {
    noted: Option<String>,
    described: Cell<u32>,
}

impl Component for Diary {
    type Command = DayCommand;

    fn view(&self) -> Element<DayCommand> {
        self.described.set(self.described.get() + 1);
        col![
            text(format!("Today {}", system::today())),
            text(format!("Described {}", self.described.get())),
            text(format!("Noted {}", self.noted.as_deref().unwrap_or("nothing"))),
            button(DayCommand::Note),
        ]
        .into_element()
    }

    fn run(&mut self, DayCommand::Note: DayCommand, cx: &mut Cx<Diary>) {
        self.noted = Some(cx.today().to_string());
    }
}

fn zone(name: &str) -> TimeZone {
    TimeZone::named(name).expect("a zone the machine has the data of")
}

fn instant(text: &str) -> crate::DateTime {
    text.parse().expect("an instant")
}

#[test]
fn a_view_that_reads_today_is_described_again_at_midnight_and_not_before() {
    let mut app = TestApp::showing(Diary::default());
    app.set_time_zone(TimeZone::UTC);
    app.set_now(instant("2026-12-12T23:50:00Z"));
    app.expect(Role::Label, "Today 2026-12-12");
    app.expect(Role::Label, "Described 1");
    app.advance(Duration::from_mins(5));
    app.expect(Role::Label, "Today 2026-12-12");
    app.expect(Role::Label, "Described 1");
    app.advance(Duration::from_mins(5));
    app.expect(Role::Label, "Today 2026-12-13");
    app.expect(Role::Label, "Described 2");
}

#[test]
fn midnight_is_the_midnight_of_the_persons_zone() {
    let mut app = TestApp::showing(Diary::default());
    app.set_time_zone(zone("America/Denver"));
    // 23:59 on the 12th in Denver, the 13th in UTC.
    app.set_now(instant("2026-12-13T06:59:00Z"));
    app.expect(Role::Label, "Today 2026-12-12");
    app.advance(Duration::from_secs(60));
    app.expect(Role::Label, "Today 2026-12-13");
}

#[test]
fn a_change_of_zone_describes_the_views_again_with_the_new_day() {
    let mut app = TestApp::showing(Diary::default());
    app.set_time_zone(zone("America/Denver"));
    app.set_now(instant("2026-12-12T20:00:00Z"));
    app.expect(Role::Label, "Today 2026-12-12");
    app.set_time_zone(zone("Asia/Tokyo"));
    app.expect(Role::Label, "Today 2026-12-13");
    app.expect(Role::Label, "Described 2");
}

#[test]
fn a_change_of_hour_cycle_describes_the_views_again() {
    let mut app = TestApp::showing(Diary::default());
    app.expect(Role::Label, "Described 1");
    app.set_hour_cycle(crate::time::HourCycle::H12);
    app.expect(Role::Label, "Described 2");
}

#[test]
fn a_command_reads_the_persons_day_through_cx_today() {
    let mut app = TestApp::showing(Diary::default());
    app.set_time_zone(zone("Asia/Tokyo"));
    app.set_now(instant("2026-12-12T20:00:00Z"));
    app.run(DayCommand::Note);
    app.expect(Role::Label, "Noted 2026-12-13");
    app.set_time_zone(zone("America/Denver"));
    app.run(DayCommand::Note);
    app.expect(Role::Label, "Noted 2026-12-12");
}

#[test]
fn an_idle_window_asks_to_be_woken_at_the_end_of_the_persons_day() {
    let mut app = TestApp::showing(Diary::default());
    app.set_time_zone(TimeZone::UTC);
    app.set_now(instant("2026-12-12T23:50:00Z"));
    app.expect(Role::Label, "Today 2026-12-12");
    let wake = app.engine_mut().host.wake_in();
    assert_eq!(wake, Duration::from_mins(10));
    // What the loop does when its timer ends: a turn with no event.
    app.advance(wake);
    app.expect(Role::Label, "Today 2026-12-13");
    assert_eq!(app.engine_mut().host.wake_in(), Duration::from_hours(24));
}

/// A power that lasts eight seconds.
struct Shield;

impl Component for Shield {
    type Command = DayCommand;

    fn view(&self) -> Element<DayCommand> {
        meter(1.0, 0.0..=1.0)
            .runs_out(Duration::from_secs(8))
            .accessible_name(Text::verbatim("Shield"))
            .into_element()
    }

    fn run(&mut self, _: DayCommand, _: &mut Cx<Shield>) {}
}

#[test]
fn a_hidden_window_is_woken_once_a_second_for_what_moves_in_it() {
    let mut app = TestApp::showing(Shield);
    assert_eq!(app.find(Role::Meter, "Shield").value(), "8 seconds left");
    app.advance(Duration::from_millis(10));
    assert!(app.engine_mut().host.wake_in() < Duration::from_millis(100));
    app.window(0).hide();
    app.advance(Duration::from_millis(20));
    let wake = app.engine_mut().host.wake_in();
    assert!(wake > Duration::from_millis(900) && wake <= Duration::from_secs(1), "{wake:?}");
    app.advance(Duration::from_secs(3));
    app.window(0).show();
    assert_eq!(app.find(Role::Meter, "Shield").value(), "5 seconds left");
}

#[test]
fn the_wake_for_midnight_follows_the_persons_zone() {
    let mut app = TestApp::showing(Diary::default());
    app.set_time_zone(zone("America/Denver"));
    app.set_now(instant("2026-12-13T06:59:00Z"));
    app.expect(Role::Label, "Today 2026-12-12");
    assert_eq!(app.engine_mut().host.wake_in(), Duration::from_secs(60));
}

#[test]
fn the_advanced_clock_goes_with_advance_and_not_with_set_now() {
    let mut app = TestApp::showing(Idle);
    app.set_now(instant("2030-01-01T00:00:00Z"));
    assert_eq!(super::advanced(), 0);
    app.advance(Duration::from_secs(2));
    assert_eq!(super::advanced(), 2_000_000_000);
}

struct Idle;

impl Component for Idle {
    type Command = DayCommand;

    fn view(&self) -> Element<DayCommand> {
        text(Text::data("Idle")).into_element()
    }

    fn run(&mut self, _: DayCommand, _: &mut Cx<Idle>) {}
}
