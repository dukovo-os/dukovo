// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Timers and the system's changes in an app on the test's clock: when
//! `every` and `at` send, that they pause with their window, that a clock
//! or zone that is set is heard of once, and that a model hears what no
//! view reads.

use std::time::Duration;

use dukui_platform::Event;

use super::{TestApp, TestPower};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::permission::{PermissionKind, PermissionState};
use crate::time::TimeZone;
use crate::{
    App, Attributes, Commands, Component, Cx, DateTime, Frame, FrameTime, Model, ModelCommands,
    ModelCx, Origin, Shared, Subscriptions, SystemEvent, Text, Thermal, Window, at, button, col,
    every, frames, subscriptions, system, text,
};

#[derive(Clone, Debug, PartialEq)]
enum WatchCommand {
    Toggle,
    Tick(DateTime),
    Beat(DateTime),
    Due(DateTime),
    Another,
}

impl Commands for WatchCommand {
    fn id(&self) -> &'static str {
        match self {
            WatchCommand::Toggle => "watch.toggle",
            WatchCommand::Tick(_) => "watch.tick",
            WatchCommand::Beat(_) => "watch.beat",
            WatchCommand::Due(_) => "watch.due",
            WatchCommand::Another => "watch.another",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            WatchCommand::Toggle => "Toggle",
            WatchCommand::Another => "Another",
            _ => return None,
        }))
    }
}

/// A clock: a tick a second while it runs, a beat every ten seconds that
/// goes on out of sight, and a reminder.
#[derive(Default)]
struct Watch {
    runs: bool,
    due: Option<DateTime>,
    ticks: u32,
    beats: u32,
    shown: Option<DateTime>,
    reminded: Option<DateTime>,
}

impl Component for Watch {
    type Command = WatchCommand;

    fn view(&self) -> Element<WatchCommand> {
        let or_none = |time: Option<DateTime>| match time {
            Some(time) => time.to_string(),
            None => "never".to_owned(),
        };
        col![
            text(format!("Shows {}", or_none(self.shown))),
            text(format!("Ticks {}", self.ticks)),
            text(format!("Beats {}", self.beats)),
            text(format!("Reminded {}", or_none(self.reminded))),
            button(WatchCommand::Toggle),
            button(WatchCommand::Another),
        ]
        .into_element()
    }

    fn subscriptions(&self) -> Subscriptions<WatchCommand> {
        subscriptions![
            self.runs.then(|| every(Duration::from_secs(1), WatchCommand::Tick)),
            every(Duration::from_secs(10), WatchCommand::Beat).in_background(),
            self.due.map(|due| at(due, WatchCommand::Due)),
        ]
    }

    fn run(&mut self, command: WatchCommand, cx: &mut Cx<Watch>) {
        match command {
            WatchCommand::Toggle => self.runs = !self.runs,
            WatchCommand::Tick(now) => {
                self.ticks += 1;
                self.shown = Some(now);
            }
            WatchCommand::Beat(_) => self.beats += 1,
            WatchCommand::Due(now) => self.reminded = Some(now),
            WatchCommand::Another => {
                cx.open_window(Window::new(Watch::default()));
            }
        }
    }
}

fn instant(text: &str) -> DateTime {
    text.parse().unwrap()
}

/// An app with `watch`, its clock at `now`, in UTC.
fn showing(watch: Watch, now: &str) -> TestApp {
    let mut app = TestApp::showing(watch);
    app.set_time_zone(TimeZone::UTC);
    app.set_now(instant(now));
    app
}

#[test]
fn a_timer_s_first_tick_comes_before_the_first_frame() {
    let mut app = showing(Watch { runs: true, ..Watch::default() }, "2026-12-22T10:00:00.4Z");
    app.expect(Role::Label, "Shows 2026-12-22T10:00:00.4Z");
    app.expect(Role::Label, "Ticks 1");
}

#[test]
fn advance_stops_at_each_tick_on_the_clock_s_whole_seconds() {
    let mut app = showing(Watch::default(), "2026-12-22T10:00:00.4Z");
    app.advance(Duration::from_secs(5));
    app.expect(Role::Label, "Ticks 0");
    app.click(Role::Button, "Toggle");
    app.expect(Role::Label, "Shows 2026-12-22T10:00:05.4Z");
    app.advance(Duration::from_secs(3));
    app.expect(Role::Label, "Ticks 4");
    app.expect(Role::Label, "Shows 2026-12-22T10:00:08Z");
    app.click(Role::Button, "Toggle");
    app.advance(Duration::from_secs(60));
    app.expect(Role::Label, "Ticks 4");
}

#[test]
fn each_tick_begins_a_chain_of_the_app_s_own_that_is_no_undo_step() {
    let mut app = showing(Watch { runs: true, ..Watch::default() }, "2026-12-22T10:00:00Z");
    app.expect(Role::Label, "Ticks 1");
    let before = app.chains().len();
    app.advance(Duration::from_secs(2));
    let chains = app.chains();
    assert_eq!(chains.len(), before + 2);
    for chain in &chains[before..] {
        assert_eq!(chain.origin, Origin::App);
    }
    assert!(app.undo_names().is_empty());
}

#[test]
fn a_reminder_comes_once_and_one_that_has_passed_comes_at_once() {
    let due = Some(instant("2026-12-22T10:00:30.25Z"));
    let mut app = showing(Watch { due, ..Watch::default() }, "2026-12-22T10:00:00Z");
    app.advance(Duration::from_secs(30));
    app.expect(Role::Label, "Reminded never");
    app.advance(Duration::from_secs(1));
    app.expect(Role::Label, "Reminded 2026-12-22T10:00:30.25Z");
    drop(app);
    let mut app = showing(Watch { due, ..Watch::default() }, "2026-12-23T08:00:00Z");
    app.expect(Role::Label, "Reminded 2026-12-23T08:00:00Z");
}

#[test]
fn a_hidden_window_s_timers_wait_and_send_once_as_it_shows() {
    let mut app = showing(Watch { runs: true, ..Watch::default() }, "2026-12-22T10:00:00Z");
    app.expect(Role::Label, "Ticks 1");
    app.expect(Role::Label, "Beats 1");
    app.window(0).hide();
    app.advance(Duration::from_secs(30));
    app.window(0).show();
    app.expect(Role::Label, "Ticks 2");
    app.expect(Role::Label, "Shows 2026-12-22T10:00:30Z");
    // The one that goes on in the background came as ever.
    app.expect(Role::Label, "Beats 4");
}

#[test]
fn a_window_out_of_sight_does_not_hold_another_s_timers() {
    let mut app = showing(Watch { runs: true, ..Watch::default() }, "2026-12-22T10:00:00Z");
    app.click(Role::Button, "Another");
    app.window(1).hide();
    let _ = app.window(0);
    app.advance(Duration::from_secs(3));
    app.expect(Role::Label, "Ticks 4");
}

#[test]
fn setting_the_clock_sends_every_once_and_counts_on_from_there() {
    let mut app = showing(Watch { runs: true, ..Watch::default() }, "2026-12-22T10:00:00Z");
    app.expect(Role::Label, "Ticks 1");
    app.set_now(instant("2026-12-22T18:30:00.5Z"));
    app.expect(Role::Label, "Ticks 2");
    app.expect(Role::Label, "Shows 2026-12-22T18:30:00.5Z");
    app.set_now(instant("2026-12-20T07:00:00.5Z"));
    app.expect(Role::Label, "Ticks 3");
    app.advance(Duration::from_secs(1));
    app.expect(Role::Label, "Shows 2026-12-20T07:00:01Z");
}

#[derive(Clone, Debug, PartialEq)]
enum AgendaCommand {
    Heard(SystemEvent),
}

impl Commands for AgendaCommand {
    fn id(&self) -> &'static str {
        "agenda.heard"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for AgendaCommand {
    type Model = Agenda;
}

/// A model that writes down each change of the system.
#[derive(Default)]
struct Agenda {
    heard: Vec<String>,
}

impl Model for Agenda {
    type Command = AgendaCommand;

    fn subscriptions(&self) -> Subscriptions<AgendaCommand> {
        subscriptions![system::events(AgendaCommand::Heard)]
    }

    fn run(&mut self, AgendaCommand::Heard(event): AgendaCommand, cx: &mut ModelCx<Agenda>) {
        self.heard.push(match event {
            SystemEvent::DayChanged(day) => format!("day {day}"),
            SystemEvent::ClockChanged => "clock".to_owned(),
            SystemEvent::Permission(kind) => format!("permission {kind:?}"),
            SystemEvent::Updated(version) => format!("updated {version}"),
            SystemEvent::Power => format!("power {:?}", system::power().source()),
            SystemEvent::Network => format!("network {:?}", system::network().connectivity()),
            SystemEvent::Sleep => "sleep".to_owned(),
            SystemEvent::Wake => format!("wake at {}", cx.now()),
            SystemEvent::Left => "left".to_owned(),
            SystemEvent::Returned => "returned".to_owned(),
            SystemEvent::ScreensChanged => "screens".to_owned(),
        });
    }
}

struct AgendaView {
    agenda: Shared<Agenda>,
}

impl Component for AgendaView {
    type Command = AgendaCommand;

    fn view(&self) -> Element<AgendaCommand> {
        text(format!("Heard {}", self.agenda.get().heard.join(", "))).into_element()
    }

    fn run(&mut self, _command: AgendaCommand, _cx: &mut Cx<AgendaView>) {}
}

/// An app whose model hears the system's changes, the clock at `now` in
/// Denver.
fn agenda(now: &str) -> TestApp {
    let mut app = TestApp::new(
        App::new("org.dukovo.agenda")
            .model(Agenda::default())
            .window(|| Window::new(AgendaView { agenda: Shared::of_app() })),
    );
    app.set_time_zone(zone("America/Denver"));
    app.set_now(instant(now));
    app.expect(Role::Label, "Heard ");
    app
}

fn zone(name: &str) -> TimeZone {
    TimeZone::named(name).expect("a zone the machine has the data of")
}

#[test]
fn a_model_hears_of_each_midnight_with_the_new_day() {
    // 23:00 on the 21st there.
    let mut app = agenda("2026-12-22T06:00:00Z");
    app.advance(Duration::from_secs(3599));
    app.expect(Role::Label, "Heard ");
    app.advance(Duration::from_secs(1));
    app.expect(Role::Label, "Heard day 2026-12-22");
    app.advance(Duration::from_hours(48));
    app.expect(Role::Label, "Heard day 2026-12-22, day 2026-12-23, day 2026-12-24");
}

#[test]
fn a_clock_set_past_midnights_tells_of_the_clock_and_then_of_the_day_once() {
    let mut app = agenda("2026-12-22T06:00:00Z");
    app.set_now(instant("2026-12-22T06:30:00Z"));
    app.expect(Role::Label, "Heard clock");
    app.set_now(instant("2026-12-27T19:00:00Z"));
    app.expect(Role::Label, "Heard clock, clock, day 2026-12-27");
}

#[test]
fn a_change_of_zone_tells_of_the_clock_and_of_the_day_only_if_it_changed() {
    let mut app = agenda("2026-12-22T18:00:00Z");
    app.set_time_zone(zone("Europe/Paris"));
    app.expect(Role::Label, "Heard clock");
    app.set_time_zone(zone("Asia/Tokyo"));
    app.expect(Role::Label, "Heard clock, clock, day 2026-12-23");
}

#[test]
fn leaving_the_app_and_coming_back_are_heard_and_the_first_keyboard_is_not() {
    let mut app = agenda("2026-12-22T18:00:00Z");
    for focused in [true, true] {
        app.window(0).set_focused(focused);
        app.settle();
    }
    app.expect(Role::Label, "Heard ");
    app.window(0).set_focused(false);
    app.window(0).set_focused(false);
    app.settle();
    app.expect(Role::Label, "Heard left");
    app.window(0).set_focused(true);
    app.settle();
    app.expect(Role::Label, "Heard left, returned");
}

#[test]
fn a_permission_and_an_update_are_heard_once_each() {
    let mut app = agenda("2026-12-22T18:00:00Z");
    app.set_permission(PermissionKind::Camera, PermissionState::Granted);
    app.set_permission(PermissionKind::Camera, PermissionState::Granted);
    app.expect(Role::Label, "Heard permission Camera");
    app.set_installed_version("2.1.0");
    app.set_installed_version("2.1.0");
    app.expect(Role::Label, "Heard permission Camera, updated 2.1.0");
}

#[test]
fn an_app_is_told_when_the_person_comes_back_from_another_program() {
    let mut app = agenda("2026-12-22T18:00:00Z");
    let window = app.engine().window();
    app.engine_mut().host.platform_mut().push(Event::Focus { window, focused: true });
    app.expect(Role::Label, "Heard ");
    app.go_and_come_back();
    app.expect(Role::Label, "Heard left, returned");
    app.go_and_come_back();
    app.expect(Role::Label, "Heard left, returned, left, returned");
}

#[derive(Clone, Debug, PartialEq)]
struct Grow;

impl Commands for Grow {
    fn id(&self) -> &'static str {
        "tower.grow"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

/// Each tick makes another part with a timer of its own, until there are
/// `most`.
struct Tower {
    timers: u32,
    most: u32,
}

impl Component for Tower {
    type Command = Grow;

    fn view(&self) -> Element<Grow> {
        text(format!("{} timers", self.timers)).into_element()
    }

    fn subscriptions(&self) -> Subscriptions<Grow> {
        let mut subscriptions = Subscriptions::none();
        for timer in 0..self.timers {
            subscriptions = subscriptions.add(every(Duration::from_secs(60), |_| Grow).key(timer));
        }
        subscriptions
    }

    fn run(&mut self, Grow: Grow, _cx: &mut Cx<Tower>) {
        self.timers = (self.timers + 1).min(self.most);
    }
}

#[test]
fn timers_that_start_timers_do_not_hold_a_batch() {
    let mut app = TestApp::showing(Tower { timers: 1, most: 40 });
    app.expect(Role::Label, "40 timers");
}

#[derive(Clone, Debug, PartialEq)]
enum GlobeCommand {
    Turn(Frame),
    Stop,
}

impl Commands for GlobeCommand {
    fn id(&self) -> &'static str {
        match self {
            GlobeCommand::Turn(_) => "globe.turn",
            GlobeCommand::Stop => "globe.stop",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        (*self == GlobeCommand::Stop).then(|| Text::verbatim("Stop"))
    }
}

/// What turns a degree a millisecond.
#[derive(Default)]
struct Globe {
    still: bool,
    follows_input: bool,
    frames: u32,
    turned: Duration,
    first: Option<FrameTime>,
    last: Option<FrameTime>,
}

impl Component for Globe {
    type Command = GlobeCommand;

    fn view(&self) -> Element<GlobeCommand> {
        let shown = self.first.zip(self.last).map(|(first, last)| last - first);
        col![
            text(format!("Frames {}", self.frames)),
            text(format!("Turned {}", self.turned.as_millis())),
            text(format!("Shown for {}", shown.unwrap_or_default().as_millis())),
            button(GlobeCommand::Stop),
        ]
        .into_element()
    }

    fn subscriptions(&self) -> Subscriptions<GlobeCommand> {
        subscriptions![(!self.still).then(|| {
            let turning = frames(GlobeCommand::Turn);
            if self.follows_input { turning.follows_input() } else { turning }
        })]
    }

    fn run(&mut self, command: GlobeCommand, _cx: &mut Cx<Globe>) {
        match command {
            GlobeCommand::Stop => self.still = true,
            GlobeCommand::Turn(frame) => {
                self.frames += 1;
                self.turned += frame.since_last();
                self.first = self.first.or(Some(frame.shown_at()));
                self.last = Some(frame.shown_at());
            }
        }
    }
}

#[test]
fn an_animation_gets_a_frame_at_each_refresh_until_it_stops() {
    let mut app = TestApp::showing(Globe::default());
    app.expect(Role::Label, "Frames 0");
    app.advance(Duration::from_secs(1));
    app.expect(Role::Label, "Frames 59");
    // The first moves nothing: 58 refreshes later it has turned for as
    // long as it was shown.
    app.expect(Role::Label, "Turned 966");
    app.expect(Role::Label, "Shown for 966");
    app.click(Role::Button, "Stop");
    app.advance(Duration::from_secs(1));
    app.expect(Role::Label, "Frames 59");
}

#[test]
fn an_animation_nobody_can_see_rests_and_goes_on_from_where_it_was() {
    let mut app = TestApp::showing(Globe::default());
    app.settle();
    app.advance(Duration::from_millis(100));
    app.expect(Role::Label, "Turned 66");
    app.window(0).hide();
    app.advance(Duration::from_secs(10));
    // The frame it goes on with moves nothing.
    app.window(0).show();
    app.expect(Role::Label, "Turned 66");
    app.advance(Duration::from_millis(20));
    app.expect(Role::Label, "Turned 83");
}

#[test]
fn reduced_motion_stills_an_animation_unless_it_follows_the_person() {
    for follows_input in [false, true] {
        let mut app = TestApp::showing(Globe { follows_input, ..Globe::default() });
        app.set_reduce_motion(true);
        app.settle();
        app.advance(Duration::from_millis(100));
        app.expect(Role::Label, if follows_input { "Frames 5" } else { "Frames 0" });
        app.set_reduce_motion(false);
        app.advance(Duration::from_millis(100));
        app.expect(Role::Label, if follows_input { "Frames 11" } else { "Frames 6" });
    }
}

#[test]
fn a_machine_that_saves_power_shows_fewer_frames_but_where_the_person_steers() {
    for (follows_input, power, frames) in [
        (false, TestPower::battery(0.8), 59),
        (false, TestPower::battery(0.8).saving(true), 29),
        (false, TestPower::mains().thermal(Thermal::Serious), 29),
        (true, TestPower::battery(0.8).saving(true), 59),
    ] {
        let mut app = TestApp::showing(Globe { follows_input, ..Globe::default() });
        app.set_power(power);
        app.advance(Duration::from_secs(1));
        app.expect(Role::Label, &format!("Frames {frames}"));
    }
}
