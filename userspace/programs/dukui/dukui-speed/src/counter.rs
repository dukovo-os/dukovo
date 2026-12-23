// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The smallest app a person would call one: a count, a button that adds
//! one and one that takes one away, and the two in a menu on the count.

use dukui::prelude::*;

/// The window's size: that of the design's memory rows.
const SIZE: (f64, f64) = (800.0, 600.0);

/// "Counting things", in Japanese.
const JAPANESE: &str = "ものを数える";

/// The app, with the ID `id`.
pub fn app(id: &str) -> App {
    with(id, false)
}

/// The same app with one label in Japanese, which takes a font more.
pub fn japanese_app(id: &str) -> App {
    with(id, true)
}

fn with(id: &str, japanese: bool) -> App {
    App::new(id).window(move || {
        Window::new(Counter { japanese, ..Counter::default() }).size(SIZE.0, SIZE.1)
    })
}

/// The count.
#[derive(Debug, Default)]
pub struct Counter {
    count: i64,
    japanese: bool,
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
            self.japanese.then(|| text(Text::verbatim(JAPANESE))),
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

    /// What `memory_counter` does: it opens the menu on the count.
    fn opens_the_menu(app: &mut TestApp) {
        app.right_click(Role::Heading, "Count: 0");
        app.expect(Role::MenuItem, "Increment");
    }

    #[test]
    fn the_counter_has_its_buttons_in_both_schemes_and_a_menu_on_the_count() {
        let mut app = TestApp::new(app("org.dukovo.speed.counter"));
        for scheme in [Scheme::Light, Scheme::Dark] {
            app.set_scheme(scheme);
            app.expect(Role::Button, "Decrement");
            app.expect(Role::Button, "Increment");
        }
        app.expect_none(Role::Label, JAPANESE);
        opens_the_menu(&mut app);
    }

    #[test]
    fn the_japanese_counter_is_the_counter_with_one_label_more() {
        let mut app = TestApp::new(japanese_app("org.dukovo.speed.counter"));
        app.expect(Role::Label, JAPANESE);
        opens_the_menu(&mut app);
    }
}
