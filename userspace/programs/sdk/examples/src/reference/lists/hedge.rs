// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Steps that can be taken back one by one, by the work in a garden.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Hedge {
    put_back: Option<u32>,
}

#[derive(Commands)]
enum HedgeCommand {
    /// Takes a step back.
    PutBack(u32),
    /// Takes a step again that was taken back.
    Again(u32),
}

impl Hedge {
    fn steps(&self) -> Keys<u32> {
        (0..3).collect()
    }

    // ANCHOR: step_row
    fn step(&self, &step: &u32) -> Element<HedgeCommand> {
        let (icon, title) = match step {
            0 => ("edit-cut", t!("hedge-trimmed")),
            1 => ("go-next", t!("hedge-moved")),
            _ => ("emblem-shared", t!("hedge-sold")),
        };
        let row = step_row(icon, title).detail(t!("hedge-where"));
        let row = match (step, self.put_back == Some(step)) {
            // The row says why, where its button would be.
            (2, _) => row.kept(t!("hedge-is-sold")),
            (_, true) => row.undone(HedgeCommand::Again(step)),
            (_, false) => row.undo(HedgeCommand::PutBack(step)),
        };
        row.into_element()
    }
    // ANCHOR_END: step_row
}

impl Component for Hedge {
    type Command = HedgeCommand;

    fn view(&self) -> Element<HedgeCommand> {
        list(Self::steps, Self::step).accessible_name(t!("hedge-title")).into_element()
    }

    fn run(&mut self, command: HedgeCommand, _cx: &mut Cx<Self>) {
        self.put_back = match command {
            HedgeCommand::PutBack(step) => Some(step),
            HedgeCommand::Again(_) => None,
        };
    }
}

#[dukui::preview]
fn step_row_picture() -> App {
    shown(Hedge::default, 560.0, 170.0)
}

#[test]
fn a_step_is_taken_back_and_again() {
    let mut app = TestApp::showing(Hedge::default());
    let read = |app: &mut TestApp| app.find(Role::ListItem, "Moved the bench").description();
    assert!(!read(&mut app).contains("Undone"));
    app.run(HedgeCommand::PutBack(1));
    assert!(read(&mut app).contains("Undone"), "{}", read(&mut app));
    app.run(HedgeCommand::Again(1));
    assert!(!read(&mut app).contains("Undone"));
}
