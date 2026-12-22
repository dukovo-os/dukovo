// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `time` mode: one whole DukUI app that tells what it hears of the
//! machine around it, which the `dukui-time` boot test sets the clock, the
//! time zone and the network of.
//!
//! The app (`org.dukovo.DukuiTime`, window title the same) shows one
//! window with a label that counts the seconds while somebody can see it,
//! and follows the file it was started with. It says on the standard
//! output:
//!
//! - `tick N frames F`: another second, and the frames of the display that
//!   came since the one before; nothing while nobody can see the window;
//! - `heard EVENT`: each change of the system, as `system::events` names
//!   it, and after it the line it changed:
//!   `clock ZONE DATE`, `network STATE metered BOOL` or `power SOURCE
//!   saving BOOL CHARGE`, each said once at the start too;
//! - `file changed`, `file renamed NAME` or `file removed`: what became of
//!   the file.
//!
//! Like the other whole apps it is run through `App::launch` and reads no
//! socket.

use std::time::Duration;

use dukui::{
    App, Attributes, Commands, Component, Cx, Element, FileChange, FileRef, IntoElement, Model,
    ModelCommands, ModelCx, Opened, Subscriptions, SystemEvent, Text, col, every, frames,
    subscriptions, system, text, watch,
};

use crate::input::{Say, printing};

/// The app ID, which is also the window's title.
pub const ID: &str = "org.dukovo.DukuiTime";

/// Runs the app until its last window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run() -> Result<(), String> {
    App::new(ID)
        .model(Machine { say: printing() })
        .window(|| Seconds::saying(printing()))
        .on_open(SecondsCommand::Opened)
        .launch()
        .map_err(|error| error.to_string())
}

/// What the app hears of the machine, shown or not.
pub struct Machine {
    say: Say,
}

/// What the machine tells.
#[derive(Clone, Debug, PartialEq)]
pub enum MachineCommand {
    /// A change of the system.
    Heard(SystemEvent),
}

impl Commands for MachineCommand {
    fn id(&self) -> &'static str {
        "machine.heard"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

impl ModelCommands for MachineCommand {
    type Model = Machine;
}

impl Machine {
    fn clock(&self) {
        let (zone, today) = (system::time_settings().zone(), system::today());
        (self.say)(&format!("clock {zone} {today}"));
    }

    fn network(&self) {
        let network = system::network();
        let (reaches, metered) = (network.connectivity(), network.metered());
        (self.say)(&format!("network {reaches:?} metered {metered}"));
    }

    fn power(&self) {
        let power = system::power();
        let charge = power.charge().map_or("no battery".to_owned(), |charge| charge.to_string());
        (self.say)(&format!("power {:?} saving {} {charge}", power.source(), power.saving()));
    }
}

impl Model for Machine {
    type Command = MachineCommand;

    fn start(&self, _cx: &mut ModelCx<Machine>) {
        self.clock();
        self.network();
        self.power();
    }

    fn subscriptions(&self) -> Subscriptions<MachineCommand> {
        subscriptions![system::events(MachineCommand::Heard)]
    }

    fn run(&mut self, MachineCommand::Heard(event): MachineCommand, _cx: &mut ModelCx<Machine>) {
        (self.say)(&format!("heard {event:?}"));
        match event {
            SystemEvent::ClockChanged | SystemEvent::DayChanged(_) => self.clock(),
            SystemEvent::Network => self.network(),
            SystemEvent::Power => self.power(),
            _ => {}
        }
    }
}

/// What the window hears.
#[derive(Clone, Debug, PartialEq)]
pub enum SecondsCommand {
    /// What the program was started with.
    Opened(Opened),
    /// A second passed.
    Tick,
    /// The display is about to show another frame.
    Frame,
    /// Something became of the file.
    File(FileChange),
}

impl Commands for SecondsCommand {
    fn id(&self) -> &'static str {
        match self {
            SecondsCommand::Opened(_) => "seconds.opened",
            SecondsCommand::Tick => "seconds.tick",
            SecondsCommand::Frame => "seconds.frame",
            SecondsCommand::File(_) => "seconds.file",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// The app's window.
struct Seconds {
    say: Say,
    file: Option<FileRef>,
    seconds: u32,
    /// The display's frames since the last second.
    frames: u32,
}

impl Seconds {
    fn saying(say: Say) -> Seconds {
        Seconds { say, file: None, seconds: 0, frames: 0 }
    }
}

impl Component for Seconds {
    type Command = SecondsCommand;

    fn view(&self) -> Element<SecondsCommand> {
        col![text(Text::data(&format!("{} seconds", self.seconds)))].into_element()
    }

    fn subscriptions(&self) -> Subscriptions<SecondsCommand> {
        subscriptions![
            every(Duration::from_secs(1), |_| SecondsCommand::Tick),
            frames(|_| SecondsCommand::Frame),
            self.file.clone().map(|file| watch(file, SecondsCommand::File)),
        ]
    }

    fn run(&mut self, command: SecondsCommand, _cx: &mut Cx<Seconds>) {
        match command {
            // The mode's own name on the command line reads as a file to
            // the app, so the last is the one it was given.
            SecondsCommand::Opened(opened) => self.file = opened.files().last().cloned(),
            SecondsCommand::Tick => {
                self.seconds += 1;
                let frames = std::mem::take(&mut self.frames);
                (self.say)(&format!("tick {} frames {frames}", self.seconds));
            }
            SecondsCommand::Frame => self.frames += 1,
            SecondsCommand::File(change) => (self.say)(&match change {
                FileChange::Changed => "file changed".to_owned(),
                FileChange::Renamed(file) => format!("file renamed {}", file.name()),
                FileChange::Removed => "file removed".to_owned(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use dukui::testing::{TestApp, TestNetwork, TestPower};

    use super::*;

    #[test]
    fn it_tells_the_seconds_only_while_somebody_can_see_the_window() {
        let said = Rc::new(RefCell::new(Vec::new()));
        let mut app = TestApp::showing(Seconds::saying(listing(&said)));
        app.settle();
        app.advance(Duration::from_secs(2));
        let shown = said.borrow().len();
        assert!(shown >= 2, "{said:?}");
        app.window(0).hide();
        app.advance(Duration::from_secs(10));
        assert_eq!(said.borrow().len(), shown);
        app.window(0).show();
        assert_eq!(said.borrow().len(), shown + 1);
    }

    #[test]
    fn it_tells_what_becomes_of_the_file_it_was_started_with() {
        let said = Rc::new(RefCell::new(Vec::new()));
        let shown = Rc::clone(&said);
        let app = App::new(ID).window(move || Seconds::saying(listing(&shown)));
        let mut app = TestApp::new(app.on_open(SecondsCommand::Opened));
        let folder = app.test_folder();
        let mut file = folder.file("plans.txt", "one");
        app.open_files([&file]);
        file.write("two, longer");
        app.settle();
        file.rename("notes.txt");
        app.settle();
        file.remove();
        app.settle();
        let told: Vec<String> =
            said.borrow().iter().filter(|line| line.starts_with("file")).cloned().collect();
        assert_eq!(told, ["file changed", "file renamed notes.txt", "file removed"]);
    }

    #[test]
    fn it_tells_the_machines_state_at_the_start_and_as_it_changes() {
        let said = Rc::new(RefCell::new(Vec::new()));
        let app = App::new(ID).model(Machine { say: listing(&said) });
        let mut app = TestApp::new(app.window(|| Seconds::saying(Rc::new(|_| {}))));
        app.set_network(TestNetwork::offline());
        app.set_power(TestPower::battery(0.5));
        let said = said.borrow();
        assert!(said[0].starts_with("clock "), "{said:?}");
        assert_eq!(
            said[1..],
            [
                "network Online metered false",
                "power Mains saving false no battery",
                "heard Network",
                "network Offline metered false",
                "heard Power",
                "power Battery saving false 0.5",
            ]
        );
    }

    /// A way to say lines that adds them to `said`.
    fn listing(said: &Rc<RefCell<Vec<String>>>) -> Say {
        let said = Rc::clone(said);
        Rc::new(move |line| said.borrow_mut().push(line.to_owned()))
    }
}
