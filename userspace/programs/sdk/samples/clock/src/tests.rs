use dukui::access::Role;
use dukui::testing::TestApp;
use dukui::time::{HourCycle, TimeZone};

use super::*;

/// The clock in Lisbon at two minutes before ten in the morning.
fn clock() -> TestApp {
    let mut app = TestApp::showing(Clock::default());
    app.set_time_zone(TimeZone::named("Europe/Lisbon").unwrap());
    app.set_hour_cycle(HourCycle::H23);
    app.set_now("2026-12-08T09:58:00Z".parse().unwrap());
    app.settle();
    app
}

#[test]
fn the_time_is_read_in_words_and_follows_the_clock() {
    let mut app = clock();
    app.expect(Role::Heading, "09:58");
    app.advance(Duration::from_secs(120));
    app.expect(Role::Heading, "10:00");
}

#[test]
fn the_timer_counts_down_pauses_and_rings() {
    let mut app = clock();
    assert!(!app.find(Role::Button, "Start").is_enabled());
    app.click(Role::Button, "Add a minute");
    app.click(Role::Button, "Start");
    app.advance(Duration::from_secs(20));
    app.expect(Role::Label, "Timer: 0:40");
    app.click(Role::Button, "Pause");
    app.advance(Duration::from_secs(120));
    app.expect(Role::Label, "Timer: 0:40");
    app.click(Role::Button, "Start");
    app.advance(Duration::from_secs(41));
    app.expect(Role::Label, "Timer: 0:00");
    app.expect(Role::Status, "Time is up.");
    app.click(Role::Button, "Reset");
    app.expect_none(Role::Status, "Time is up.");
}

#[test]
fn a_recording_brings_the_timer_back_where_it_was() {
    let mut app = clock();
    app.click(Role::Button, "Add a minute");
    app.click(Role::Button, "Start");
    app.advance(Duration::from_secs(20));
    let recording = app.recording();
    drop(app);
    let mut app = TestApp::showing(Clock::default());
    let played = app.replay(&recording);
    assert!(played.is_whole(), "{played}");
    app.expect(Role::Label, "Timer: 0:40");
    app.advance(Duration::from_secs(41));
    app.expect(Role::Status, "Time is up.");
}
