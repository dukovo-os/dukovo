// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A notification that cannot wait, and what becomes of it, by an egg timer.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{NotificationEvent, Urgency};

use crate::shown;

#[derive(Default)]
struct Eggs {
    ate: bool,
}

#[derive(Commands)]
enum EggCommand {
    /// Starts the timer.
    Boil,
    /// Hears what became of the alarm.
    #[command(internal)]
    Notified(NotificationEvent),
}

impl Component for Eggs {
    type Command = EggCommand;

    fn view(&self) -> Element<EggCommand> {
        col![button(EggCommand::Boil), self.ate.then(|| text(t!("egg-enjoy")))]
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn run(&mut self, command: EggCommand, cx: &mut Cx<Self>) {
        match command {
            // ANCHOR: Urgency
            EggCommand::Boil => cx.notify(
                Notification::new(t!("egg-ready"))
                    .id("eggs")
                    .urgency(Urgency::TimeSensitive)
                    .at(cx.now().plus(Duration::from_mins(6))),
            ),
            // ANCHOR_END: Urgency
            EggCommand::Notified(event) => self.heard(&event),
        }
    }
}

// ANCHOR: NotificationEvent
/// The app hears of its notifications with `App::on_notification`.
fn app() -> App {
    shown(Eggs::default, 260.0, 120.0).on_notification(EggCommand::Notified)
}

impl Eggs {
    fn heard(&mut self, event: &NotificationEvent) {
        if let NotificationEvent::Pressed { .. } | NotificationEvent::Closed { .. } = event {
            self.ate = true;
        }
    }
}
// ANCHOR_END: NotificationEvent

#[dukui::preview]
fn notification_event_picture() -> App {
    app()
}

#[test]
fn pressing_the_alarm_ends_it() {
    let mut app = TestApp::new(app());
    app.click(Role::Button, "Start timer");
    app.advance(Duration::from_mins(7));
    app.press_notification("eggs", None);
    app.expect(Role::Label, "Enjoy your egg");
}
