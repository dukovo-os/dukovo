//! A counter: a number, and the commands that change it.

#![forbid(unsafe_code)]

use dukui::prelude::*;

#[derive(Default)]
struct Counter {
    count: i64,
}

/// What a person can do with the counter.
#[derive(Commands)]
enum CounterCommand {
    /// Adds one to the count.
    #[command(shortcut = "Ctrl+Up")]
    Increment,
    /// Takes one from the count.
    #[command(shortcut = "Ctrl+Down")]
    Decrement,
    /// Sets the count back to zero.
    #[command(shortcut = "Ctrl+0")]
    Reset,
}

impl Component for Counter {
    type Command = CounterCommand;

    fn view(&self) -> Element<CounterCommand> {
        col![
            spacer(),
            text(t!("counter-count", count = self.count)).heading(),
            row![
                button(CounterCommand::Decrement),
                button(CounterCommand::Increment),
                button(CounterCommand::Reset),
            ],
            spacer(),
        ]
        .align(Align::Center)
    }

    fn run(&mut self, command: CounterCommand, _cx: &mut Cx<Self>) {
        match command {
            CounterCommand::Increment => self.count = self.count.saturating_add(1),
            CounterCommand::Decrement => self.count = self.count.saturating_sub(1),
            CounterCommand::Reset => self.count = 0,
        }
    }

    fn command_state(&self, command: &CounterCommand) -> CommandState {
        match command {
            CounterCommand::Reset if self.count == 0 => {
                CommandState::unavailable(t!("counter-already-zero"))
            }
            _ => CommandState::available(),
        }
    }
}

fn main() -> dukui::Result {
    App::new("org.example.counter").window(Counter::default).launch()
}

/// The counter as someone uses it, for `dukovo preview`.
#[dukui::preview]
fn counting() -> App {
    let window = || Window::new(Counter { count: 3 }).size(420.0, 240.0);
    App::new("org.example.counter").window(window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dukui::access::Role;
    use dukui::testing::TestApp;

    #[test]
    fn the_buttons_count_up_and_down() {
        let mut app = TestApp::showing(Counter::default());
        app.click(Role::Button, "Increment");
        app.click(Role::Button, "Increment");
        app.click(Role::Button, "Decrement");
        app.expect(Role::Heading, "Count: 1");
    }

    #[test]
    fn reset_clears_the_count_and_waits_until_there_is_one() {
        let mut app = TestApp::showing(Counter::default());
        assert!(!app.find(Role::Button, "Reset").is_enabled());
        app.click(Role::Button, "Decrement");
        app.click(Role::Button, "Reset");
        app.expect(Role::Heading, "Count: 0");
    }

    /// The same on a Dukovo, under its window server and in its sandbox.
    #[dukui::test(machine)]
    fn a_press_counts_on_a_dukovo(app: &mut dukui::testing::MachineApp) {
        app.click(Role::Button, "Increment");
        app.expect(Role::Heading, "Count: 1");
    }
}
