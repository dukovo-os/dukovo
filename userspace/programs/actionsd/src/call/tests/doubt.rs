// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Calls that name an item while nobody knows what a command changed.

use super::*;
use crate::log::{End as Ended, Known, Said};
use crate::samples::plugin;
use crate::who::Owner;

const OPEN: &str = "message.open";
const WRITE: &str = "draft.set-subject";

/// Two clients of the terminal's that read in Mail and were handed the IDs
/// 7 and 8, and Mail, which runs a command of the first that the person
/// said yes to.
fn writing(name: &str) -> (World, [ClientNumber; 2], Link, CallNumber, Asker) {
    let mut world = World::new(name);
    let clients = [1, 2].map(|process| {
        world.wait(HOUR);
        let client = world.client_with(program(process), &[&mail()]);
        world.reads_mail(&program(process));
        client
    });
    let asker = world.call(clients[0], &mail(), WRITE, &json!({"to": "Hi"}));
    let link = world.app_runs(&mail());
    let call = world.app_words(link, &words("Set the subject"));
    world.person(Answer::Allowed);
    world.app_hears(link);
    (world, clients, link, call, asker)
}

fn changed(id: &str) -> Vec<Touched> {
    let (before, after) = (Some("Bo".into()), Some("Bo".into()));
    vec![Touched { kind: "note-id".into(), id: id.into(), before, after, changed: true }]
}

impl World {
    /// The client `who` read in Mail, which handed it two IDs.
    fn reads_mail(&mut self, who: &Named) {
        self.state.grants.read(&who.identity, &mail(), self.now);
        for id in ["7", "8"] {
            self.state.carried.handed(&who.identity, &mail().key, "note-id", id);
        }
    }

    /// Whether the client's call for the item `id` in Mail asks the person,
    /// which it does if the ID carries data. The app answers it if not.
    #[track_caller]
    fn asks_for(&mut self, client: ClientNumber, link: Link, id: &str) -> bool {
        let asker = self.call(client, &mail(), OPEN, &note(id));
        let call = self.app_gets(link);
        match call.go {
            Go::Run => self.app_ends(link, call.call, done()),
            Go::Ask => self.cancel(asker, client),
        }
        self.app_hears(link);
        call.go == Go::Ask
    }

    fn is_in_doubt(&self, now: Now) -> bool {
        self.state.log.items().is_in_doubt(&mail().key, &Owner::Terminal, now)
    }

    fn said(&self) -> Vec<Said> {
        let said = self.log().into_iter().filter_map(|record| match record.what {
            What::Call { action, said, .. } if action == WRITE => Some(said),
            _ => None,
        });
        said.collect()
    }

    /// The log as the next start of the service reads it.
    fn starts_anew(&mut self) {
        self.state.log = Log::open(&Store::new(self.scratch.dir())).unwrap();
    }
}

#[test]
fn an_id_carries_data_while_a_command_that_may_have_changed_it_runs() {
    let (mut world, [client, sibling], link, call, _) = writing("doubt-runs");
    let other = world.client_with(plugin("search", 3), &[&mail()]);
    world.reads_mail(&plugin("search", 3));
    assert!(world.asks_for(client, link, "7"));
    assert!(world.asks_for(sibling, link, "7"), "it may have had this one call it");
    assert!(!world.asks_for(other, link, "7"), "one client cannot hold up all others");

    world.app_says(link, FromApp::Ended { call, end: done(), touched: changed("8") });
    assert!(!world.asks_for(client, link, "7"));
    assert!(world.asks_for(client, link, "8"), "that one it changed");
    assert_eq!(world.said(), [Said::AtEnd]);
}

#[test]
fn a_command_that_only_shows_something_leaves_no_doubt() {
    let mut world = World::new("doubt-view");
    let client = world.client_with(program(1), &[&mail()]);
    world.reads_mail(&program(1));
    world.call(client, &mail(), OPEN, &note("7"));
    let link = world.app_runs(&mail());
    world.app_runs_call(link);
    assert!(!world.asks_for(client, link, "8"));
    world.calls.app_gone(&mut world.state, link, world.now);
    assert!(!world.is_in_doubt(world.now));
}

#[test]
fn an_app_that_stopped_before_it_said_what_it_touched_leaves_each_id_in_doubt() {
    let (mut world, [client, _], link, ..) = writing("doubt-stopped");
    world.calls.app_gone(&mut world.state, link, world.now);
    assert_eq!(world.said(), [Said::Nothing]);
    world.starts_anew();
    world.call(client, &mail(), OPEN, &note("7"));
    let link = world.app_runs(&mail());
    assert_eq!(world.app_gets(link).go, Go::Ask);
    // No longer than a change that is known counts.
    assert!(world.is_in_doubt(world.now.after(Duration::from_hours(24 * 29))));
    assert!(!world.is_in_doubt(world.now.after(Duration::from_hours(24 * 31))));
}

#[test]
fn what_an_app_says_of_a_command_after_its_end_was_logged_ends_the_doubt() {
    let (mut world, [client, _], link, call, asker) = writing("doubt-late");
    world.cancel(asker, client);
    world.wait(11 * SECOND);
    world.app_hears(link);
    assert!(world.asks_for(client, link, "7"));
    for _ in 0..2 {
        world.app_says(link, FromApp::Ended { call, end: done(), touched: changed("8") });
    }
    assert_eq!(world.said(), [Said::Nothing, Said::Later], "it is said once");
    let last = world.log().pop().unwrap();
    assert!(matches!(last.what, What::Call { end: Ended::Done { .. }, .. }));
    assert!(matches!(last.by, By::Client { .. }));
    assert!(!world.asks_for(client, link, "7"));
    world.starts_anew();
    assert!(!world.is_in_doubt(world.now));
    let known = world.state.log.items().known(&mail().key, "note-id", "8", world.now);
    assert!(matches!(known, Known::Changed(_)));
}

#[test]
fn a_command_whose_words_changed_after_the_yes_did_not_run() {
    let (mut world, _, link, call, _) = writing("doubt-words");
    world.app_says(link, FromApp::Ready { call, shown: words("Set another subject") });
    world.person(Answer::Refused);
    assert_eq!(world.said(), [Said::AtEnd]);
    assert!(!world.is_in_doubt(world.now));
}
