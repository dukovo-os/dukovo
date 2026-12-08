// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What follows a start that returned (design 3.6.6).

use super::*;

#[test]
fn failed_start_takes_the_other_slot_then_rescue() {
    let mut plan = World::new().plan();
    let first = plan.start(action_of(&plan, "dukovo"));
    plan.wrote(&first.step.slot_write.unwrap());
    let Next::Start { title, previous, start, seconds } =
        plan.after_failure(Attempt::Slot(Slot::A))
    else {
        panic!("the previous version should start")
    };
    assert_eq!((title.as_str(), previous, seconds), ("Dukovo Server 1.2.0", true, 10));
    // A start chosen by hand, over the copy that the first write did not use.
    let write = start.step.slot_write.unwrap();
    assert_eq!(write.state, state().started().chose(Slot::B));
    assert_eq!(write.over, slots::state::Copy::First);
    assert_eq!(
        request_of(&start.step.launch).before,
        format!("root=UUID={ROOT} slot=b panic=10 quiet console=ttyS0")
    );
    // The second failure shows the menu with Rescue chosen and the usual
    // countdown.
    let Next::Menu { default, seconds } = plan.after_failure(Attempt::Fallback) else {
        panic!("the menu should show")
    };
    assert_eq!(plan.entries[default].id, "rescue");
    assert_eq!(seconds, Some(10));
}

#[test]
fn failed_start_with_no_whole_other_slot_shows_the_menu() {
    let mut world = World::new();
    world.slots[1] = SlotFiles::Unreadable(String::from("damaged"));
    let plan = world.plan();
    let Next::Menu { default, .. } = plan.after_failure(Attempt::Slot(Slot::A)) else {
        panic!("the menu should show")
    };
    assert_eq!(plan.entries[default].id, "rescue");
}

#[test]
fn the_other_slot_may_be_the_update_and_is_not_called_previous() {
    let mut world = World::new().with_state(State { previous: None, ..state() });
    world.slots[1] = slot_files("1.2.2", "2027-01-10");
    let plan = world.plan();
    let Next::Start { title, previous, .. } = plan.after_failure(Attempt::Slot(Slot::A)) else {
        panic!("the other slot should start")
    };
    assert_eq!((title.as_str(), previous), ("Dukovo Server 1.2.2", false));
}

#[test]
fn failed_trial_takes_the_usual_start() {
    let mut world = World::new();
    world.trial = Some(trial(4, Slot::B));
    let mut plan = world.plan();
    let first = plan.start(action_of(&plan, "dukovo"));
    plan.wrote(&first.trial.as_ref().unwrap().step.slot_write.unwrap());
    let Next::Start { title, start, seconds, .. } = plan.after_failure(Attempt::Trial) else {
        panic!("the usual start should follow")
    };
    assert_eq!((title.as_str(), seconds), ("Dukovo Server 1.2.1", 10));
    assert_eq!(start.trial, None);
    assert_eq!(start.step.slot_write.unwrap().state, state().chose(Slot::B).started());
    assert_eq!(
        request_of(&start.step.launch).before,
        format!("root=UUID={ROOT} slot=a panic=10 quiet console=ttyS0")
    );
}

#[test]
fn a_write_that_was_not_made_leaves_the_state_as_it_was_read() {
    let plan = World::new().plan();
    let Next::Start { start, .. } = plan.after_failure(Attempt::Slot(Slot::A)) else { panic!() };
    assert_eq!(start.step.slot_write.unwrap().state, state().chose(Slot::B));
    assert_eq!(start.step.slot_write.unwrap().over, slots::state::Copy::Second);
}

#[test]
fn rescue_that_fails_does_not_start_again_by_itself() {
    let plan = World::new().plan();
    let Next::Menu { default, seconds } = plan.after_failure(Attempt::Other { rescue: true })
    else {
        panic!("the menu should show")
    };
    assert_eq!(plan.entries[default].id, "dukovo");
    assert_eq!(seconds, Some(10));
    let Next::Menu { default, .. } = plan.after_failure(Attempt::Other { rescue: false }) else {
        panic!()
    };
    assert_eq!(plan.entries[default].id, "rescue");
}

#[test]
fn the_countdown_after_a_failure_is_the_menus_timeout_if_longer() {
    let mut world = World::new();
    world.settings.timeout = 30;
    let Next::Menu { seconds, .. } = world.plan().after_failure(Attempt::Fallback) else {
        panic!()
    };
    assert_eq!(seconds, Some(30));
    world.settings.timeout = 0;
    let Next::Menu { seconds, .. } = world.plan().after_failure(Attempt::Fallback) else {
        panic!()
    };
    assert_eq!(seconds, Some(1));
}

#[test]
fn rescue_that_fails_with_nothing_else_to_start_waits_for_a_person() {
    let mut world = World::new();
    world.slots = [
        SlotFiles::Unreadable(String::from("missing")),
        SlotFiles::Unreadable(String::from("missing")),
    ];
    world.firmware_settings = true;
    let plan = world.plan();
    // The memory test and the firmware's settings are on the menu, and
    // neither starts by itself.
    let Next::Menu { seconds, .. } = plan.after_failure(Attempt::Other { rescue: true }) else {
        panic!()
    };
    assert_eq!(seconds, None);
    world.windows = true;
    let plan = world.plan();
    let Next::Menu { default, seconds } = plan.after_failure(Attempt::Other { rescue: true })
    else {
        panic!()
    };
    assert_eq!((plan.entries[default].id, seconds), ("windows", Some(10)));
}
