// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Stop as it is kept: nothing is taken of a client until the person says
//! so, whatever ends and starts meanwhile, and nobody else says it.

use actions::manage::TYPE_IT;

use super::*;

const STOPPED: &str =
    "The person stopped every AI client. Do nothing more until they say that you may.";

impl World {
    /// The person presses Stop, or lets clients go on, as the `number`th of
    /// the window server's words about it.
    fn stops(&mut self, number: u32, stopped: bool) {
        self.hears(Heard::Stopped { number, stopped });
    }

    /// What the window server is told of it since the last time.
    fn stop_told(&mut self) -> Vec<(u32, bool)> {
        self.take(|does| match does {
            Does::Stopped { heard, stopped } => Some((*heard, *stopped)),
            _ => None,
        })
    }

    /// The service ends and starts anew on what it kept.
    fn starts_again(self) -> World {
        let mut world = World::on(self.folder);
        world.is_told_of(vec![notes(), mail()]);
        world
    }

    #[track_caller]
    fn is_refused(&mut self, conn: Conn) {
        // As the result that its model reads, which the boot test's client is
        // tried with.
        let answer = self.asks(conn, "tools/call", &lists_notes());
        let recorded = include_str!("../../serve/recorded/desktop.jsonl").lines().last().unwrap();
        let recorded: Value = serde_json::from_str(recorded).unwrap();
        assert_eq!(answer["result"], recorded["result"], "{answer}");
        assert_eq!(answer["result"]["content"][0]["text"], STOPPED);
    }
}

#[test]
fn nothing_is_taken_of_a_client_after_a_stop_until_the_person_lets_it_go_on() {
    let mut world = World::new("stop-takes-nothing");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    world.lines(conn);
    world.does.clear();
    world.stops(1, true);
    assert_eq!(world.stop_told(), [(1, true)]);
    world.is_refused(conn);
    for method in ["initialize", "tools/list", "resources/list"] {
        // Nor does one that comes only now hear anything.
        let late = world.greets(agent(320), Greeting::Mcp);
        let answer = world.asks(late, method, &json!({}));
        assert_eq!(answer["error"]["message"], STOPPED);
        assert!(!world.is_closed(late), "it may ask again once it may go on");
        world.hears(Heard::Left { conn: late });
    }
    let started = |does: &Does| matches!(does, Does::Reach { .. } | Does::Card { .. });
    assert!(!world.does.iter().any(started), "no app and no person hears: {:?}", world.does);

    world.stops(2, false);
    assert_eq!(world.stop_told(), [(2, false)]);
    world.requests(conn, "tools/call", &lists_notes());
    assert!(world.does.iter().any(started), "what it was allowed holds still");
}

#[test]
fn a_stop_is_on_the_disk_before_anything_is_done_and_outlasts_the_service() {
    let mut world = World::new("stop-outlasts");
    world.stops(1, true);
    let kept = std::fs::read_to_string(world.folder.path.join("stopped.json")).unwrap();
    assert_eq!(kept, r#"{"version":1,"stopped":true}"#);
    let mut world = world.starts_again();
    assert_eq!(world.stop_told(), [(0, true)]);
    let conn = world.greets(agent(310), Greeting::Mcp);
    world.is_refused(conn);

    world.stops(1, false);
    let mut world = world.starts_again();
    assert_eq!(world.stop_told(), [(0, false)]);
    world.client(agent(310));
}

#[test]
fn a_state_that_does_not_read_is_a_stop() {
    let folder = Scratch::new("broker-stop-unread");
    std::fs::write(folder.path.join("stopped.json"), "{\"cut").unwrap();
    let mut world = World::on(folder);
    world.is_told_of(vec![notes()]);
    assert_eq!(world.stop_told(), [(0, true)]);
    let conn = world.greets(agent(310), Greeting::Mcp);
    world.is_refused(conn);
}

#[test]
fn a_disk_that_takes_nothing_stops_clients_all_the_same_and_lets_none_go_on() {
    let mut world = World::new("stop-no-disk");
    let conn = world.greets(agent(310), Greeting::Mcp);
    let folder = world.folder.path.clone();
    std::fs::create_dir(folder.join("stopped.json")).unwrap();
    world.stops(1, true);
    assert_eq!(world.stop_told(), [(1, true)]);
    world.is_refused(conn);
    world.stops(2, false);
    assert_eq!(world.stop_told(), [(2, true)], "it says how it is");
    world.is_refused(conn);
    // It is tried again with whatever comes next.
    std::fs::remove_dir(folder.join("stopped.json")).unwrap();
    world.hears(Heard::Ticked);
    assert_eq!(world.starts_again().stop_told(), [(0, true)]);
}

#[test]
fn any_program_stops_clients_and_only_the_person_lets_them_go_on() {
    let mut world = World::new("stop-who");
    let asks = |world: &mut World, on: Option<bool>| {
        let conn = world.greets(agent(310), Greeting::Manage);
        world.says(conn, &json!({"ask": "stop", "on": on}));
        world.lines(conn).remove(0)
    };
    assert_eq!(asks(&mut world, Some(true)), json!({"say": "stopped", "on": true}));
    for on in [Some(false), None] {
        assert_eq!(asks(&mut world, on)["why"], TYPE_IT);
    }
    let conn = world.greets(agent(320), Greeting::Mcp);
    world.is_refused(conn);
    let said = world.managed(&json!({"ask": "stop"}));
    assert_eq!(said[0], json!({"say": "stopped", "on": true}));
    world.does.clear();
    let said = world.managed(&json!({"ask": "stop", "on": false}));
    assert_eq!(said[0], json!({"say": "stopped", "on": false}));
    assert_eq!(world.stop_told(), [(0, false)], "the window server hears of it");
    world.client(agent(330));
}

#[test]
fn a_terminal_started_with_a_command_shows_the_log_and_lets_nothing_go_on() {
    let mut world = World::new("stop-launcher");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    let listed = world.managed(&json!({"ask": "list"}));
    // As a launcher and a startup app start one, with no line typed.
    let asks = |world: &mut World, ask: &Value| {
        let terminal = shell().split_off(1);
        let conn = world.greets(actions(6000, terminal), Greeting::Manage);
        world.answers(conn, ask)
    };
    let log = asks(&mut world, &json!({"ask": "log"}));
    assert_eq!(log, world.managed(&json!({"ask": "log"})));
    assert!(log.len() > 1, "{log:?}");
    world.stops(1, true);
    for ask in [
        json!({"ask": "stop", "on": false}),
        json!({"ask": "remote", "on": true}),
        json!({"ask": "list"}),
    ] {
        assert_eq!(asks(&mut world, &ask)[0]["why"], TYPE_IT, "{ask}");
    }
    assert_eq!(world.managed(&json!({"ask": "stop"}))[0]["on"], true);
    // What it takes back it hears nothing of, as any other program.
    let taken = asks(&mut world, &json!({"ask": "remove", "client": "nobody"}));
    assert_eq!(taken[0]["say"], "done", "{taken:?}");
    assert_eq!(world.managed(&json!({"ask": "list"})), listed);
}

#[test]
fn a_card_of_the_persons_own_request_closes_with_a_stop() {
    let mut world = World::new("stop-remote-card");
    let conn = world.typed(Greeting::Manage);
    world.says(conn, &json!({"ask": "remote", "on": true}));
    let (card, _) = world.card();
    world.stops(1, true);
    assert!(world.does.contains(&Does::Withdraw { card }));
    assert_eq!(world.lines(conn).last().unwrap()["why"], STOPPED);
    world.hears(Heard::Answered { card, answer: Answer::Allowed, choice: 0 });
    assert_eq!(world.managed(&json!({"ask": "remote"}))[0]["on"], false);
}
