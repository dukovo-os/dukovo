// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The plan's writes against the slots crate's model of GRUB's.

use slots::state::{Copy as WhichCopy, TRIES};

use super::*;

/// Every state a copy can hold, as the slots crate's own proofs enumerate
/// them: its `every_state` is private to that crate.
fn every_state() -> Vec<State> {
    let maybe = [None, Some(Slot::A), Some(Slot::B)];
    let mut all = Vec::new();
    for generation in 0..3 {
        for default in [Slot::A, Slot::B] {
            for previous in maybe {
                for trying in maybe {
                    for tries in 0..=TRIES {
                        for boot in maybe {
                            all.push(State { generation, default, previous, trying, tries, boot });
                        }
                    }
                }
            }
        }
    }
    all
}

fn run_of(plan: &Plan) -> SlotRun {
    match action_of(plan, "dukovo") {
        Action::Dukovo { run, .. } => *run,
        other => panic!("{other:?}"),
    }
}

#[test]
fn plan_matches_the_slots_model() {
    let states = every_state();
    assert_eq!(states.len(), 648);
    for state in states {
        let older = State { generation: (state.generation + 2) % 3, ..state };
        let layouts = [
            ([Some(state), Some(older)], WhichCopy::Second),
            ([Some(older), Some(state)], WhichCopy::First),
            ([Some(state), None], WhichCopy::Second),
            ([None, Some(state)], WhichCopy::First),
        ];
        for (copies, over) in layouts {
            let mut world = World::new();
            world.copies = copies;
            let plan = world.plan();
            let usual = plan.start(action_of(&plan, "dukovo"));
            let write = usual.step.slot_write.unwrap();
            assert_eq!(write.state, state.started(), "{state:?}");
            assert_eq!(write.over, over, "{state:?}");
            // The slot and the word are State::starts'.
            let (slot, fallback) = state.starts();
            let run = run_of(&plan);
            assert_eq!(run.slot, slot, "{state:?}");
            assert_eq!(run.word, fallback.map_or(Word::Usual, Word::Fallback), "{state:?}");
            // A try that cannot be counted starts the default.
            assert_eq!(usual.step.if_unwritten.is_some(), slot != state.default, "{state:?}");
            // Each entry chosen by hand writes State::chose of its slot.
            for (id, slot) in
                [("dukovo-previous", state.previous), ("dukovo-current", state.trying)]
            {
                let Some(entry) = plan.entries.iter().find(|entry| entry.id == id) else {
                    continue;
                };
                let Item::Start(action) = &entry.item else { panic!() };
                let slot = if id == "dukovo-current" { Some(state.default) } else { slot };
                let write = plan.start(action).step.slot_write.unwrap();
                assert_eq!(write.state, state.chose(slot.unwrap()), "{id} {state:?}");
            }
            let Item::Submenu(list) =
                &plan.entries.iter().find(|e| e.id == "troubleshooting").unwrap().item
            else {
                panic!()
            };
            for entry in list {
                let Item::Start(Action::Slot(run)) = &entry.item else { continue };
                let write = plan.start(&Action::Slot(*run)).step.slot_write.unwrap();
                assert_eq!(write.state, state.chose(run.slot), "{} {state:?}", entry.id);
            }
        }
    }
}

#[test]
fn the_dukovo_entry_never_writes_with_neither_copy_whole() {
    let mut world = World::new();
    world.copies = [None, None];
    let plan = world.plan();
    for entry in &plan.entries {
        if let Item::Start(action) = &entry.item {
            assert_eq!(plan.start(action).step.slot_write, None, "{}", entry.id);
        }
    }
}
