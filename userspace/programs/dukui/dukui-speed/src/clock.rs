// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A clock with seconds. It wakes as each second of the clock begins, so
//! that two of them wake the machine once a second (`rows/many.rs`).

use dukui::prelude::*;

/// The window's size, as the counter's.
const SIZE: (f64, f64) = (800.0, 600.0);

/// The app, with the ID `id`.
pub fn app(id: &str) -> App {
    App::new(id).window(|| Window::new(Clock::default()).size(SIZE.0, SIZE.1))
}

/// The time last heard.
#[derive(Debug, Default)]
pub struct Clock {
    time: Option<Time>,
}

/// What the clock hears.
#[derive(Commands)]
pub enum ClockCommand {
    /// A second began.
    #[command(internal)]
    Second(DateTime),
}

/// `time` as hours, minutes and seconds, which `Display` leaves out when
/// they are 0.
fn shown(time: Time) -> String {
    format!("{:02}:{:02}:{:02}", time.hour(), time.minute(), time.second())
}

impl Component for Clock {
    type Command = ClockCommand;

    fn view(&self) -> Element<ClockCommand> {
        let time = self.time.map_or_else(String::new, shown);
        col![text(time).heading()].padding(Space::Margin)
    }

    fn subscriptions(&self) -> Subscriptions<ClockCommand> {
        subscriptions![every(Duration::from_secs(1), ClockCommand::Second)]
    }

    fn run(&mut self, command: ClockCommand, _cx: &mut Cx<Self>) {
        match command {
            ClockCommand::Second(now) => {
                self.time = Some(now.time_in(system::time_settings().zone()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::access::Role;
    use dukui::testing::TestApp;

    use super::*;

    #[test]
    fn the_clock_shows_its_seconds_and_moves_with_them() {
        let mut app = TestApp::new(app("org.dukovo.speed.clock"));
        app.set_time_zone(dukui::time::TimeZone::UTC);
        app.set_now("2026-12-01T08:00:00Z".parse().expect("a test instant is RFC 3339"));
        app.advance(Duration::from_secs(1));
        app.expect(Role::Heading, "08:00:01");
        app.advance(Duration::from_secs(9));
        app.expect(Role::Heading, "08:00:10");
    }
}
