// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The counter of the guide to commands and menus.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Counter {
    count: u32,
}

// ANCHOR: commands
#[derive(Commands)]
#[commands(prefix = "counter")]
enum CounterCommand {
    /// Adds one.
    #[command(shortcut = "Ctrl+Up")]
    Increment,
    /// Takes one away.
    #[command(shortcut = "Ctrl+Down")]
    Decrement,
    /// Sets the count to zero.
    Reset,
    /// Puts an earlier count back.
    #[command(internal)]
    SetCount(u32),
}
// ANCHOR_END: commands

impl Component for Counter {
    type Command = CounterCommand;

    // ANCHOR: view
    fn view(&self) -> Element<CounterCommand> {
        col![
            self.menus(),
            command_bar![item(CounterCommand::Reset)],
            col![
                text(t!("counter-count", count = self.count)).heading(),
                row![button(CounterCommand::Decrement), button(CounterCommand::Increment)],
            ]
            .padding(Space::Margin)
            .context_menu(Self::count_menu),
        ]
    }
    // ANCHOR_END: view

    // ANCHOR: run
    fn run(&mut self, command: CounterCommand, cx: &mut Cx<Self>) {
        let before = self.count;
        match command {
            CounterCommand::Increment => self.count += 1,
            CounterCommand::Decrement => self.count = self.count.saturating_sub(1),
            CounterCommand::Reset => {
                self.count = 0;
                cx.offer_undo(t!("counter-was-reset"));
            }
            CounterCommand::SetCount(count) => self.count = count,
        }
        cx.undo(CounterCommand::SetCount(before));
    }
    // ANCHOR_END: run

    // ANCHOR: state
    fn command_state(&self, command: &CounterCommand) -> CommandState {
        match command {
            CounterCommand::Decrement | CounterCommand::Reset if self.count == 0 => {
                CommandState::unavailable(t!("counter-at-zero"))
            }
            _ => CommandState::available(),
        }
    }
    // ANCHOR_END: state
}

impl Counter {
    // ANCHOR: menus
    fn menus(&self) -> MenuBar<CounterCommand> {
        menu_bar![
            menu::file![],
            menu::edit![],
            menu![
                t!("counter-menu"),
                item(CounterCommand::Increment),
                item(CounterCommand::Decrement),
                separator(),
                item(CounterCommand::Reset),
            ],
            menu::help![],
        ]
    }

    fn count_menu(&self) -> ContextMenu<CounterCommand> {
        context_menu![item(CounterCommand::Increment), item(CounterCommand::Reset)]
    }
    // ANCHOR_END: menus
}

// ANCHOR: global
/// How many times the key was pressed, in any program.
#[derive(Default)]
struct Laps {
    laps: u32,
}

#[derive(Commands)]
#[commands(model = Laps, prefix = "lap")]
enum LapCommand {
    /// Counts one lap.
    #[command(global_shortcut = "Super+Alt+L")]
    Mark,
}

impl Model for Laps {
    type Command = LapCommand;

    fn start(&self, cx: &mut ModelCx<Laps>) {
        cx.global_shortcut(LapCommand::Mark);
    }

    fn run(&mut self, command: LapCommand, _cx: &mut ModelCx<Laps>) {
        match command {
            LapCommand::Mark => self.laps += 1,
        }
    }
}
// ANCHOR_END: global

#[dukui::preview]
fn view_picture() -> App {
    shown(|| Counter { count: 3 }, 360.0, 240.0)
}

// ANCHOR: test
#[test]
fn a_reset_can_be_undone() {
    let mut app = TestApp::showing(Counter::default());
    assert!(!app.find(Role::Button, "Decrement").is_enabled());
    app.press("Ctrl+Up");
    app.press("Ctrl+Up");
    app.click(Role::Button, "Reset");
    app.expect(Role::Heading, "Count: 0");
    app.press("Ctrl+Z");
    app.expect(Role::Heading, "Count: 2");
}
// ANCHOR_END: test

#[test]
fn a_key_that_the_person_chose_adds_one() {
    let mut app = TestApp::showing(Counter::default());
    // ANCHOR: keys
    app.set_command_keys("counter.increment", &["Ctrl+J"]);
    app.press("Ctrl+J");
    // ANCHOR_END: keys
    app.expect(Role::Heading, "Count: 1");
}

/// A window that shows the laps.
struct Lapsed {
    laps: Shared<Laps>,
}

#[derive(Commands)]
#[commands(prefix = "lapsed")]
enum LapsedCommand {}

impl Component for Lapsed {
    type Command = LapsedCommand;

    fn view(&self) -> Element<LapsedCommand> {
        text(t!("counter-count", count = self.laps.get().laps)).into_element()
    }

    fn run(&mut self, command: LapsedCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[test]
fn the_key_counts_a_lap_while_another_program_is_in_front() {
    let app = App::new("org.example.laps")
        .model(Laps::default())
        .window(|| Lapsed { laps: Shared::of_app() });
    let mut app = TestApp::new(app);
    app.press_global("Super+Alt+L");
    app.expect(Role::Label, "Count: 1");
}
