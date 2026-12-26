// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a component waits to hear, by a timer for tea.

use dukui::Subscription;
use dukui::access::Role;
use dukui::format::DurationStyle;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Timer {
    left: u64,
    ready: DateTime,
    day: Option<Date>,
}

#[derive(Commands)]
enum StopwatchCommand {
    #[command(internal)]
    Tick(DateTime),
    #[command(internal)]
    Ready(DateTime),
    #[command(internal)]
    System(SystemEvent),
}

// ANCHOR: every
// ANCHOR: Subscription
/// A tick each second while the window can be seen. A window that comes back
/// into sight counts on from the time the tick carries.
fn ticks() -> Subscription<StopwatchCommand> {
    every(Duration::from_secs(1), StopwatchCommand::Tick)
}
// ANCHOR_END: Subscription
// ANCHOR_END: every

impl Component for Timer {
    type Command = StopwatchCommand;

    fn view(&self) -> Element<StopwatchCommand> {
        col![
            text(format::duration(Duration::from_secs(self.left), DurationStyle::Clock)).display(),
            self.day.map(|day| text(format::date(day, DateStyle::Long))),
        ]
        .padding(Space::Margin)
    }

    // ANCHOR: at
    // ANCHOR: events
    // ANCHOR: subscriptions
    // ANCHOR: Subscriptions
    fn subscriptions(&self) -> Subscriptions<StopwatchCommand> {
        subscriptions![
            (self.left > 0).then(ticks),
            (self.left > 0).then(|| at(self.ready, StopwatchCommand::Ready)),
            system::events(StopwatchCommand::System),
        ]
    }
    // ANCHOR_END: Subscriptions
    // ANCHOR_END: subscriptions
    // ANCHOR_END: events
    // ANCHOR_END: at

    fn run(&mut self, command: StopwatchCommand, _cx: &mut Cx<Self>) {
        match command {
            StopwatchCommand::Tick(now) => self.left = (self.ready - now).as_secs(),
            StopwatchCommand::Ready(_) => self.left = 0,
            StopwatchCommand::System(SystemEvent::DayChanged(day)) => self.day = Some(day),
            StopwatchCommand::System(_) => {}
        }
    }
}

fn timer() -> Timer {
    Timer { left: 180, ready: system::now() + Duration::from_secs(180), day: None }
}

#[dukui::preview]
fn every_picture() -> App {
    shown(timer, 240.0, 120.0)
}

#[test]
fn a_timer_counts_down_to_nothing() {
    let start: DateTime = "2026-06-12T09:00:00Z".parse().expect("an instant");
    let tea = Timer { left: 180, ready: start + Duration::from_secs(180), day: None };
    let mut app = TestApp::showing(tea);
    app.set_now(start);
    app.advance(Duration::from_secs(60));
    app.expect(Role::Label, "2:00");
    app.advance(Duration::from_secs(120));
    app.expect(Role::Label, "0:00");
}
