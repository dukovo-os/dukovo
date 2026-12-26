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
        .padding(Space::Margin)
    }

    fn run(&mut self, command: PlantCommand, cx: &mut Cx<Self>) {
        match command {
            PlantCommand::Remind => cx.notify(reminder(cx.today())),
            PlantCommand::Forget => cx.withdraw(key()),
            PlantCommand::Watered => self.watered = true,
        }
    }
}

// ANCHOR: NotificationKey
/// The one key of the reminder: a new reminder replaces the one before, and
/// `cx.withdraw(key())` takes it back.
fn key() -> NotificationKey {
    "water".into()
}
// ANCHOR_END: NotificationKey

// ANCHOR: Notification
// ANCHOR: Recurrence
// ANCHOR: LockScreen
fn reminder(today: Date) -> Notification<PlantCommand> {
    Notification::new(t!("plant-title"))
        .id(key())
        .at_local(today, Time::new(18, 0))
        .repeat(Recurrence::Weekly(vec![Weekday::Saturday]))
        .urgency(Urgency::Low)
        .lock_screen(LockScreen::TitleOnly)
        .action(PlantCommand::Watered)
}
// ANCHOR_END: LockScreen
// ANCHOR_END: Recurrence
// ANCHOR_END: Notification

#[dukui::preview]
fn notification_picture() -> App {
    shown(Plants::default, 320.0, 140.0)
}

#[test]
fn the_reminder_s_button_says_the_plants_are_watered() {
    let mut app = TestApp::showing(Plants::default());
    app.set_now("2026-06-12T09:00:00Z".parse().expect("an instant"));
    app.click(Role::Button, "Remind me");
    let posted = app.notifications();
    assert_eq!(posted[0].title(), "Water the plants");
    // ANCHOR: NotifyAt
    let day = Date::new(2026, 6, 12).expect("June has a 12th");
    assert_eq!(posted[0].at(), NotifyAt::Local(day, Time::new(18, 0)));
    // ANCHOR_END: NotifyAt
    // The reminder is for a Saturday evening, within a week.
    app.advance(Duration::from_hours(8 * 24));
    app.press_notification("water", Some("Watered"));
    app.expect(Role::Label, "The plants are happy");
}
