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
            spacer(),
            text(t!("counter-count", count = self.count)).heading(),
            row![button(CounterCommand::Decrement), button(CounterCommand::Increment)],
            spacer(),
        ]
        .align(Align::Center)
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
}
