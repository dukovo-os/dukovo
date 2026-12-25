//! A counter of glasses of water, whose goal and look the person sets in the
//! Preferences window (`prefs.rs`).

#![forbid(unsafe_code)]

mod prefs;
#[cfg(test)]
mod previews;
#[cfg(test)]
mod tests;

use dukui::prelude::*;

use prefs::{Prefs, PrefsWindow};

/// What a person can do with the count.
#[derive(Commands)]
#[commands(prefix = "water")]
enum WaterCommand {
    /// Counts one more glass.
    #[command(shortcut = "Ctrl+Up")]
    Add,
    /// Sets the count back to none.
    StartAgain,
}

struct Water {
    prefs: Shared<Prefs>,
    glasses: u32,
}

impl Water {
    fn new() -> Water {
        Water {
            prefs: Shared::of_app(),
            glasses: 0,
        }
    }
}

impl Component for Water {
    type Command = WaterCommand;

    fn view(&self) -> Element<WaterCommand> {
        let prefs = self.prefs.get();
        let goal = u32::from(prefs.goal);
        col![
            text(t!("water-count", glasses = self.glasses, goal = goal)).heading(),
            prefs
                .show_bar
                .then(|| progress(f64::from(self.glasses) / f64::from(goal))),
            (self.glasses >= goal).then(|| info_bar(InfoKind::Success, t!("water-reached"))),
            row![button(WaterCommand::Add), button(WaterCommand::StartAgain)],
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: WaterCommand, _cx: &mut Cx<Water>) {
        match command {
            WaterCommand::Add => self.glasses = self.glasses.saturating_add(1),
            WaterCommand::StartAgain => self.glasses = 0,
        }
    }

    fn command_state(&self, command: &WaterCommand) -> CommandState {
        match command {
            WaterCommand::StartAgain if self.glasses == 0 => {
                CommandState::unavailable(t!("water-none-yet"))
            }
            _ => CommandState::available(),
        }
    }
}

/// The app with its preferences and no window yet.
fn app() -> App {
    App::new("org.example.preferences").stored::<Prefs>()
}

fn water() -> App {
    app().window(Water::new).preferences(PrefsWindow::new)
}

fn main() -> dukui::Result {
    water().launch()
}
