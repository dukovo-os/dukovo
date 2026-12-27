// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The month of a task list, with a dot under the days that have work.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

struct Agenda {
    day: Date,
    busy: Vec<Date>,
}

impl Default for Agenda {
    fn default() -> Agenda {
        let june = |day| Date::new(2026, 6, day).expect("a day of June");
        Agenda { day: june(12), busy: vec![june(9), june(18), june(23)] }
    }
}

#[derive(Commands)]
enum AgendaCommand {
    /// Shows the tasks of a day.
    Show(Date),
}

impl Component for Agenda {
    type Command = AgendaCommand;

    fn view(&self) -> Element<AgendaCommand> {
        // ANCHOR: calendar
        calendar(self.day, AgendaCommand::Show)
            .marked(self.busy.iter().copied())
            // ANCHOR_END: calendar
            .padding(Space::Margin)
    }

    fn run(&mut self, command: AgendaCommand, _cx: &mut Cx<Self>) {
        match command {
            AgendaCommand::Show(day) => self.day = day,
        }
    }
}

#[dukui::preview]
fn calendar_picture() -> App {
    shown(Agenda::default, 260.0, 260.0)
}

#[test]
fn the_screen_reader_finds_the_month() {
    let mut app = TestApp::showing(Agenda::default());
    app.expect(Role::Grid, "June 2026");
}

#[test]
fn a_month_is_read_as_a_grid() {
    let mut app = TestApp::new(calendar_picture());
    roles::hold(&mut app, &[("calendar", Role::Grid, "June 2026")]);
}
