// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A command kept as its ID and its encoded arguments.

use dukui::access::Role;
use dukui::dynamic::{self, DecodeError, EncodeError, SendError};
use dukui::prelude::*;
use dukui::testing::TestApp;

#[derive(Default)]
struct Timer {
    minutes: u32,
}

#[derive(Commands)]
enum TimerCommand {
    /// Sets how long the timer runs.
    Minutes(u32),
}

impl Component for Timer {
    type Command = TimerCommand;

    fn view(&self) -> Element<TimerCommand> {
        text(t!("timer-shown", value = self.minutes)).into_element()
    }

    fn run(&mut self, command: TimerCommand, _cx: &mut Cx<Self>) {
        match command {
            TimerCommand::Minutes(minutes) => self.minutes = minutes,
        }
    }
}

// ANCHOR: Command
// ANCHOR: EncodeError
fn keep(command: &TimerCommand) -> Result<dynamic::Command, EncodeError> {
    dynamic::Command::of(command)
}
// ANCHOR_END: EncodeError

// ANCHOR: DecodeError
fn minutes_of(kept: &dynamic::Command) -> Result<Option<u32>, DecodeError> {
    match kept.read::<TimerCommand>() {
        Some(Ok(TimerCommand::Minutes(minutes))) => Ok(Some(minutes)),
        Some(Err(error)) => Err(error),
        None => Ok(None),
    }
}
// ANCHOR_END: DecodeError
// ANCHOR_END: Command

// ANCHOR: SendError
fn explain(error: SendError) -> String {
    match error {
        SendError::NoSuchCommand => "There is no such command".to_owned(),
        SendError::Refused(reason) => reason,
        other => other.to_string(),
    }
}
// ANCHOR_END: SendError

#[test]
fn a_kept_command_runs_again() {
    let kept = keep(&TimerCommand::Minutes(12)).unwrap();
    assert_eq!(minutes_of(&kept), Ok(Some(12)));
    let mut app = TestApp::showing(Timer::default());
    app.send_dynamic(&kept, Origin::Person).unwrap();
    app.expect(Role::Label, "12 minutes");
    let unknown = dynamic::Command::new("timer.stop", Vec::new());
    let error = app.send_dynamic(&unknown, Origin::Person).unwrap_err();
    assert_eq!(explain(error), "There is no such command");
}
