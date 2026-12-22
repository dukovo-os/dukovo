// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Section 5's first app, the counter, and its test, as the design writes
//! them: the test finds the buttons and the heading as the screen reader
//! does and drives the window headless. Its messages are in
//! `i18n/en-US/counter.ftl`, some of them in German in
//! `i18n/de/counter.ftl`, and the record of its commands in
//! `commands/counter.toml`. Each command carries the doc comment the
//! derive takes as its description.

#![forbid(unsafe_code)]

use dukui::prelude::*;

#[derive(Default)]
struct Counter {
    count: i64,
}

#[derive(Commands)]
enum CounterCommand {
    /// Adds one to the count.
    #[command(shortcut = "Ctrl+Up")]
    Increment,
    /// Takes one from the count.
    #[command(shortcut = "Ctrl+Down")]
    Decrement,
}

impl Component for Counter {
    type Command = CounterCommand;

    fn view(&self) -> Element<CounterCommand> {
        col![
            text(t!("counter-count", count = self.count)).heading(),
            row![button(CounterCommand::Decrement), button(CounterCommand::Increment)],
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: CounterCommand, _cx: &mut Cx<Self>) {
        match command {
            CounterCommand::Increment => self.count += 1,
            CounterCommand::Decrement => self.count -= 1,
        }
    }
}

fn main() -> dukui::Result {
    App::new("org.example.counter").window(Counter::default).launch()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dukui::access::Role;
    use dukui::testing::TestApp;

    #[test]
    fn the_buttons_and_the_shortcuts_count() {
        let mut app = TestApp::showing(Counter::default());
        app.click(Role::Button, "Increment");
        app.press("Ctrl+Up");
        app.press("Ctrl+Down");
        app.expect(Role::Heading, "Count: 1");
    }

    #[test]
    fn a_person_who_reads_german_reads_the_app_in_german() {
        let mut app = TestApp::showing(Counter::default());
        app.set_languages(&["de"], "de");
        app.click(Role::Button, "Erhöhen");
        app.expect(Role::Heading, "Stand: 1");
        app.expect(Role::Button, "Decrement");
    }
}
