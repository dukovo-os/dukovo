// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list kept in order as its items change, by the tasks of a day.

use std::collections::BTreeMap;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

// ANCHOR: Sorted
struct Tasks {
    due: BTreeMap<u32, u8>,
    order: Sorted<u32, (u8, u32)>,
}

impl Tasks {
    fn postpone(&mut self, task: u32) {
        if let Some(hour) = self.due.get_mut(&task) {
            *hour = (*hour + 1).min(23);
        }
        // Moves this task alone; `rebuild` sorts them all again.
        self.order.update([task], |id| self.due.get(id).map(|hour| (*hour, *id)));
    }

    fn ids(&self) -> Keys<u32> {
        self.order.keys()
    }
}
// ANCHOR_END: Sorted

impl Default for Tasks {
    fn default() -> Tasks {
        let due = BTreeMap::from([(1, 14), (2, 9), (3, 11)]);
        let mut order = Sorted::new();
        order.rebuild(due.keys(), |id| due.get(id).map(|hour| (*hour, *id)));
        Tasks { due, order }
    }
}

#[derive(Commands)]
enum AlarmCommand {
    /// Puts a task off by an hour.
    Postpone(u32),
}

impl Tasks {
    fn row(&self, id: &u32) -> Element<AlarmCommand> {
        let hour = self.due.get(id).copied().unwrap_or_default();
        let time = format::time(Time::new(hour, 0));
        row![text(t!("alarm-at", task = *id, time = time))].padding(Space::Related)
    }
}

impl Component for Tasks {
    type Command = AlarmCommand;

    fn view(&self) -> Element<AlarmCommand> {
        list(Self::ids, Self::row)
            .on_activate(AlarmCommand::Postpone)
            .accessible_name(t!("alarm-title"))
    }

    fn run(&mut self, command: AlarmCommand, _cx: &mut Cx<Self>) {
        match command {
            AlarmCommand::Postpone(task) => self.postpone(task),
        }
    }
}

#[dukui::preview]
fn sorted_picture() -> App {
    shown(Tasks::default, 240.0, 130.0)
}

#[test]
fn a_task_put_off_moves_down() {
    let mut app = TestApp::showing(Tasks::default());
    app.expect(Role::ListItem, "Task 2 at 09:00");
    app.double_click(Role::ListItem, "Task 2 at 09:00");
    app.expect(Role::ListItem, "Task 2 at 10:00");
}
