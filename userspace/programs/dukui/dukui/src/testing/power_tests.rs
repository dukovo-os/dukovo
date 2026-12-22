// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app hears of the machine's power, and what DukUI spares by
//! itself.

use std::time::Duration;

use super::{TestApp, TestPower};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::{
    Attributes, Commands, Component, Cx, Priority, Subscriptions, SystemEvent, Text, Thermal,
    button, col, every, subscriptions, system, text,
};

#[derive(Clone, Debug, PartialEq)]
enum GaugeCommand {
    Index(u32),
    Indexed(u32),
    Save,
    Saved(u32),
    Poll,
    Heard(SystemEvent),
}

impl Commands for GaugeCommand {
    fn id(&self) -> &'static str {
        match self {
            GaugeCommand::Index(_) => "gauge.index",
            GaugeCommand::Indexed(_) => "gauge.indexed",
            GaugeCommand::Save => "gauge.save",
            GaugeCommand::Saved(_) => "gauge.saved",
            GaugeCommand::Poll => "gauge.poll",
            GaugeCommand::Heard(_) => "gauge.heard",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            GaugeCommand::Index(1) => Some(Text::verbatim("Index 1")),
            GaugeCommand::Index(_) => Some(Text::verbatim("Index 3")),
            GaugeCommand::Save => Some(Text::verbatim("Save")),
            _ => None,
        }
    }
}

/// Shows the power, and polls less often while it is saved.
#[derive(Default)]
struct Gauge {
    indexed: Vec<u32>,
    saved: u32,
    polls: u32,
    heard: Vec<String>,
}

impl Component for Gauge {
    type Command = GaugeCommand;

    fn view(&self) -> Element<GaugeCommand> {
        let power = system::power();
        let charge = power.charge().map_or("no battery".to_owned(), |charge| charge.to_string());
        col![
            text(format!("{:?}, {charge}, {:?}", power.source(), power.thermal())),
            text(format!("Saving {}", power.saving())),
            text(format!("Indexed {:?}", self.indexed)),
            text(format!("Saved {}", self.saved)),
            text(format!("Polls {}", self.polls)),
            text(format!("Heard {}", self.heard.join(", "))),
            button(GaugeCommand::Index(1)),
            button(GaugeCommand::Index(3)),
            button(GaugeCommand::Save),
        ]
        .into_element()
    }

    fn subscriptions(&self) -> Subscriptions<GaugeCommand> {
        let minutes = if system::power().saving() { 15 } else { 1 };
        subscriptions![
            every(Duration::from_mins(minutes), |_| GaugeCommand::Poll),
            system::events(GaugeCommand::Heard),
        ]
    }

    fn run(&mut self, command: GaugeCommand, cx: &mut Cx<Gauge>) {
        match command {
            GaugeCommand::Index(count) => {
                for number in 1..=count {
                    cx.spawn_compute(move || number, GaugeCommand::Indexed)
                        .priority(Priority::Background);
                }
            }
            GaugeCommand::Indexed(number) => self.indexed.push(number),
            GaugeCommand::Save => {
                cx.spawn_blocking(|| 1_u32, GaugeCommand::Saved)
                    .latest("save")
                    .priority(Priority::Background);
            }
            GaugeCommand::Saved(files) => self.saved += files,
            GaugeCommand::Poll => self.polls += 1,
            GaugeCommand::Heard(event) => self.heard.push(format!("{event:?}")),
        }
    }
}

#[test]
fn a_view_and_a_subscription_follow_the_power() {
    let mut app = TestApp::showing(Gauge::default());
    app.expect(Role::Label, "Mains, no battery, Nominal");
    app.expect(Role::Label, "Heard ");
    app.set_power(TestPower::battery(0.83));
    app.expect(Role::Label, "Battery, 0.8, Nominal");
    app.expect(Role::Label, "Heard Power");
    // The same power again is no news.
    app.set_power(TestPower::battery(0.8));
    app.expect(Role::Label, "Heard Power");
    app.set_power(TestPower::battery(0.2).saving(true).thermal(Thermal::Fair));
    app.expect(Role::Label, "Battery, 0.2, Fair");
    app.expect(Role::Label, "Saving true");
    app.expect(Role::Label, "Polls 2");
    app.advance(Duration::from_mins(14));
    app.expect(Role::Label, "Polls 2");
    app.advance(Duration::from_mins(1));
    app.expect(Role::Label, "Polls 3");
}

#[test]
fn background_tasks_wait_while_the_machine_saves_power_but_not_for_ever() {
    let mut app = TestApp::showing(Gauge::default());
    app.set_power(TestPower::battery(0.8).saving(true));
    app.click(Role::Button, "Index 3");
    app.settle();
    app.expect(Role::Label, "Indexed []");
    app.advance(Duration::from_mins(14));
    app.expect(Role::Label, "Indexed []");
    app.advance(Duration::from_mins(1));
    app.expect(Role::Label, "Indexed [1, 2, 3]");
}

#[test]
fn held_tasks_start_once_the_power_is_back_or_the_battery_has_charge() {
    for back in [TestPower::mains(), TestPower::battery(0.5)] {
        let mut app = TestApp::showing(Gauge::default());
        app.set_power(TestPower::battery(0.1));
        app.click(Role::Button, "Index 1");
        app.settle();
        app.expect(Role::Label, "Indexed []");
        app.set_power(back);
        app.expect(Role::Label, "Indexed [1]");
    }
}

#[test]
fn on_battery_background_tasks_run_in_turn() {
    let mut app = TestApp::showing(Gauge::default());
    app.set_power(TestPower::battery(0.8));
    app.click(Role::Button, "Index 3");
    app.settle();
    app.expect(Role::Label, "Indexed [1, 2, 3]");
}

#[test]
fn what_the_person_made_is_saved_whatever_the_power() {
    let mut app = TestApp::showing(Gauge::default());
    app.set_power(TestPower::battery(0.05).saving(true));
    app.click(Role::Button, "Save");
    app.settle();
    app.expect(Role::Label, "Saved 1");
}

#[test]
fn a_timer_that_came_due_while_the_machine_slept_fires_once_as_it_wakes() {
    let mut app = TestApp::showing(Gauge::default());
    app.expect(Role::Label, "Polls 1");
    app.sleep(Duration::from_hours(3));
    app.expect(Role::Label, "Heard Sleep, Wake");
    app.expect(Role::Label, "Polls 2");
}
