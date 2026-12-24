// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The smallest app a person would call one: a count, a button that adds
//! one and one that takes one away, and the two in a menu on the count.

use dukui::prelude::*;

/// The window's size: that of the design's memory rows.
const SIZE: (f64, f64) = (800.0, 600.0);

/// The app, with the ID `id`.
pub fn app(id: &str) -> App {
    App::new(id).window(|| Window::new(Counter::default()).size(SIZE.0, SIZE.1))
}

/// The count.
#[derive(Debug, Default)]
pub struct Counter {
    count: i64,
}

/// What a person can do to the count.
#[derive(Commands)]
pub enum CounterCommand {
    /// Adds one to the count.
    Increment,
    /// Takes one from the count.
    Decrement,
}

impl Component for Counter {
    type Command = CounterCommand;

    fn view(&self) -> Element<CounterCommand> {
        let menu = context_menu![item(CounterCommand::Increment), item(CounterCommand::Decrement)];
        col![
            text(t!("counter-count", count = self.count)).heading().context_menu(menu),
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

#[cfg(test)]
mod tests {
    use dukui::testing::{Role, TestApp};

    use super::*;

    #[test]
    fn the_counter_has_its_buttons_in_both_schemes_and_a_menu_on_the_count() {
        let mut app = TestApp::new(app("org.dukovo.speed.counter"));
        for scheme in [Scheme::Light, Scheme::Dark] {
            app.set_scheme(scheme);
            app.expect(Role::Button, "Decrement");
            app.expect(Role::Button, "Increment");
        }
        app.right_click(Role::Heading, "Count: 0");
        app.expect(Role::MenuItem, "Increment");
    }
}
