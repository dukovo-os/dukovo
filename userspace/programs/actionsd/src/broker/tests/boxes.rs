// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A box is what the person started by a line they typed, and what they
//! allow in it is kept for the box as it is.

use actions::boxes::Folder;

use super::*;

fn code() -> Boxed {
    Boxed {
        name: "Code".into(),
        folders: vec![Folder { path: "/home/ada/Code".into(), write: true }],
        program: vec!["agent".into()],
        internet: false,
    }
}

/// `actions`, run by the program `agent` in the box that `runner` runs.
fn in_box(runner: u64, agent: u64) -> Lineage {
    let mut above = vec![
        process(agent, "/home/ada/bin/agent", OTHER),
        process(runner, "/system/commands/bundle", BUNDLE),
    ];
    above.extend(shell());
    actions(agent + 1000, above)
}

impl World {
    /// The person types `actions box`: the process that runs the box.
    fn starts_box(&mut self, boxed: Boxed) -> u64 {
        let conn = self.typed(Greeting::Box(Box::new(boxed)));
        assert_eq!(self.lines(conn), [json!(actions::BOX_KNOWN)]);
        assert!(self.is_closed(conn));
        5000 + self.asked
    }

    /// How many clients there is something to take back of.
    fn listed(&mut self) -> Vec<String> {
        let listed = self.managed(&json!({"ask": "list"}));
        listed.iter().filter_map(|line| Some(line["client"].as_str()?.to_owned())).collect()
    }
}

#[test]
fn what_is_allowed_in_a_box_holds_the_next_time_it_starts() {
    let mut world = World::new("box-kept");
    let runner = world.starts_box(code());
    let conn = world.client(in_box(runner, 410));
    world.is_granted(conn, "notes");
    world.hears(Heard::Left { conn });
    world.hears(Heard::Ended { process: runner });
    assert_eq!(world.listed(), ["agent in the box Code"]);
    let runner = world.starts_box(code());
    let conn = world.client(in_box(runner, 420));
    let tools = world.asks(conn, "tools/list", &json!({}));
    assert!(tools.to_string().contains("notes_note_list"), "{tools}");
}

#[test]
fn a_box_that_changed_is_allowed_nothing_yet() {
    let mut world = World::new("box-changed");
    let runner = world.starts_box(code());
    let conn = world.client(in_box(runner, 410));
    world.is_granted(conn, "notes");
    let folders = vec![Folder { path: "/home/ada/Mail".into(), write: true }];
    let changes = [
        Boxed { internet: true, ..code() },
        Boxed { folders, ..code() },
        Boxed { program: vec!["other".into()], ..code() },
    ];
    for (at, changed) in changes.into_iter().enumerate() {
        let runner = world.starts_box(changed);
        let conn = world.client(in_box(runner, 500 + at as u64));
        let tools = world.asks(conn, "tools/list", &json!({}));
        assert!(!tools.to_string().contains("notes_note_list"), "{tools}");
    }
}

#[test]
fn a_program_that_starts_a_box_by_itself_gives_it_no_name() {
    let mut world = World::new("box-untyped");
    // The second is the command of a terminal, as a launcher starts one.
    for by in [agent(310), actions(6000, shell().split_off(1))] {
        let conn = world.greets(by, Greeting::Box(Box::new(code())));
        assert_eq!(world.lines(conn), [json!(NOT_TYPED)]);
        assert!(world.is_closed(conn));
        assert!(world.broker.boxes.is_empty());
    }
}

#[test]
fn a_box_ends_with_its_runner() {
    let mut world = World::new("box-ended");
    let runner = world.starts_box(code());
    world.hears(Heard::Ended { process: runner });
    assert!(world.broker.boxes.is_empty());
}
