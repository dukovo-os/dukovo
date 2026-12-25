//! The preferences and their window. DukUI keeps the model in `prefs.toml`
//! in the app's data folder and makes a command for each field.

use dukui::prelude::*;

/// The daily goal before the person picks one.
const USUAL_GOAL: u8 = 8;

/// What the person chose, shared by every window.
#[derive(Stored, Settings, Clone)]
#[stored(name = "prefs")]
#[settings(prefix = "prefs")]
pub struct Prefs {
    /// How many glasses make a day.
    #[setting(range = 1..=20)]
    pub goal: u8,

    /// Whether the window shows a bar of the way to the goal.
    pub show_bar: bool,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            goal: USUAL_GOAL,
            show_bar: true,
        }
    }
}

/// What a person can do in the Preferences window besides setting a field.
#[derive(Commands)]
#[commands(prefix = "prefs-window", uses(PrefsCommand))]
pub enum PrefsWindowCommand {
    /// Puts every preference back as it came.
    UseUsual,
}

/// The Preferences window.
pub struct PrefsWindow {
    prefs: Shared<Prefs>,
}

impl PrefsWindow {
    pub fn new() -> PrefsWindow {
        PrefsWindow {
            prefs: Shared::of_app(),
        }
    }
}

impl Component for PrefsWindow {
    type Command = PrefsWindowCommand;

    fn view(&self) -> Element<PrefsWindowCommand> {
        let prefs = self.prefs.get();
        col![
            form![
                stepper(prefs.goal, PrefsCommand::Goal),
                toggle(prefs.show_bar, PrefsCommand::ShowBar),
            ],
            button(PrefsWindowCommand::UseUsual),
        ]
        .padding(Space::Margin)
        .window_title(t!("prefs-title"))
    }

    fn run(&mut self, command: PrefsWindowCommand, cx: &mut Cx<PrefsWindow>) {
        match command {
            PrefsWindowCommand::UseUsual => {
                let usual = Prefs::default();
                cx.send(&self.prefs, PrefsCommand::Goal(usual.goal));
                cx.send(&self.prefs, PrefsCommand::ShowBar(usual.show_bar));
            }
        }
    }
}
