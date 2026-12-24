// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A command run alone: nothing it asks for happens, and the test reads what
//! it asked for.

use dukui::testing::{Effects, OpenedLink, SpawnedTask, run, run_as, run_at, with_workers};
use dukui::{DateTime, Origin, Priority, par};

use super::chores::{Chores, HouseworkCommand};

#[test]
fn saving_is_a_task_that_replaces_one_still_waiting() {
    let mut chores = Chores::default();
    // ANCHOR: run
    // ANCHOR: Effects
    // ANCHOR: SpawnedTask
    let effects: Effects<HouseworkCommand> = run(&mut chores, HouseworkCommand::Save);
    let task: &SpawnedTask = &effects.tasks()[0];
    assert!(task.latest());
    assert_eq!(task.priority(), Priority::UserInitiated);
    // ANCHOR_END: SpawnedTask
    // ANCHOR_END: Effects
    // ANCHOR_END: run
}

#[test]
fn a_reminder_can_be_run_at_a_set_time() {
    let mut chores = Chores::default();
    let evening: DateTime = "2026-06-12T18:00:00Z".parse().expect("an instant");
    // ANCHOR: run_at
    let effects = run_at(&mut chores, HouseworkCommand::Add, evening);
    assert_eq!(effects.announcements().len(), 1);
    // ANCHOR_END: run_at
}

#[test]
fn a_client_s_command_names_the_address_it_opens() {
    let mut chores = Chores::default();
    // ANCHOR: run_as
    // ANCHOR: OpenedLink
    let effects = run_as(Origin::client("Terminal"), &mut chores, HouseworkCommand::Help);
    let link: &OpenedLink = &effects.opened_links()[0];
    assert_eq!(link.url().as_str(), "https://example.org/help");
    // ANCHOR_END: OpenedLink
    // ANCHOR_END: run_as
}

#[test]
fn a_loop_is_split_for_the_cpus_it_has() {
    // ANCHOR: with_workers
    let parts = with_workers(8, par::workers);
    assert_eq!(parts, 8);
    // ANCHOR_END: with_workers
}
