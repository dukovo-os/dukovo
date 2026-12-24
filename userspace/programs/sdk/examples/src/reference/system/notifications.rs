// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notifications, by the watering of plants.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::time::Weekday;
use dukui::{LockScreen, NotificationKey, NotifyAt, Recurrence, Urgency};

use crate::shown;

#[derive(Default)]
struct Plants {
    watered: bool,
}

#[derive(Commands)]
enum PlantCommand {
    /// Reminds the person to water the plants.
    Remind,
    /// Takes the reminder back.
    Forget,
    /// Says the plants are watered.
    Watered,
}

impl Component for Plants {
    type Command = PlantCommand;

    fn view(&self) -> Element<PlantCommand> {
        col![
            row![button(PlantCommand::Remind), button(PlantCommand::Forget)],
            self.watered.then(|| text(t!("plant-thanks"))),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    // ANCHOR: Notification
    // ANCHOR: NotificationKey
    fn run(&mut self, command: PlantCommand, cx: &mut Cx<Self>) {
        match command {
            PlantCommand::Remind => cx.notify(reminder(cx.today())),
            PlantCommand::Forget => cx.withdraw(key()),
            PlantCommand::Watered => self.watered = true,
        }
    }
    // ANCHOR_END: NotificationKey
    // ANCHOR_END: Notification
}

/// The one key of the reminder, so that a new one replaces it.
fn key() -> NotificationKey {
    "water".into()
}

// ANCHOR: NotifyAt
// ANCHOR: Recurrence
// ANCHOR: Urgency
// ANCHOR: LockScreen
fn reminder(today: Date) -> Notification<PlantCommand> {
    let notification = Notification::new(t!("plant-title"))
        .id(key())
        .repeat(Recurrence::Weekly(vec![Weekday::Saturday]))
        .urgency(Urgency::Low)
        .lock_screen(LockScreen::TitleOnly)
        .action(PlantCommand::Watered);
    schedule(notification, NotifyAt::Local(today, Time::new(18, 0)))
}
// ANCHOR_END: LockScreen
// ANCHOR_END: Urgency
// ANCHOR_END: Recurrence

fn schedule<C: Commands>(notification: Notification<C>, when: NotifyAt) -> Notification<C> {
    match when {
        NotifyAt::Now => notification,
        NotifyAt::Instant(instant) => notification.at(instant),
        NotifyAt::Local(date, time) => notification.at_local(date, time),
    }
}
// ANCHOR_END: NotifyAt

#[dukui::preview]
fn notification_picture() -> App {
    shown(Plants::default, 320.0, 140.0)
}

#[test]
fn the_reminder_s_button_says_the_plants_are_watered() {
    let mut app = TestApp::showing(Plants::default());
    app.click(Role::Button, "Remind me");
    let posted = app.notifications();
    assert_eq!(posted[0].title(), "Water the plants");
    // The reminder is for a Saturday evening, within a week.
    app.advance(Duration::from_secs(8 * 24 * 60 * 60));
    app.press_notification("water", Some("Watered"));
    app.expect(Role::Label, "The plants are happy");
}
