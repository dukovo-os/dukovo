// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a controller saves power while it has nothing to do: Autonomous Power
//! State Transitions (NVM Express Base Specification 2.0, 8.15.2). The host
//! gives it a table once, which says for each of its power states how long
//! it is to be idle there and which state it goes to then; it goes and comes
//! back by itself, and the next command only waits for it to wake.
//!
//! Only the states in which it carries out no commands are worth going to.
//! The table takes the controller to the ones quick to leave after
//! [`SOON_MS`], and to the slower and deeper ones after [`LATER_MS`], so that
//! a pause between two reads does not cost the second one much.

use crate::identify::trimmed;

/// How many power states a controller may have, and entries the table has.
pub const STATES: usize = 32;
/// The bytes of the table.
pub const TABLE_SIZE: usize = STATES * 8;
/// Where the power states' descriptors start in the Identify Controller data,
/// and the bytes of each.
pub const DESCRIPTORS: usize = 2048;
/// See [`DESCRIPTORS`].
pub const DESCRIPTOR_SIZE: usize = 32;

/// How long the controller is idle before it goes to a state that takes at
/// most [`SOON_US`] to enter and leave.
const SOON_MS: u64 = 100;
const SOON_US: u64 = 15_000;
/// How long before it goes to one that takes at most [`LATER_US`]; one that
/// takes longer is left out.
const LATER_MS: u64 = 2_000;
const LATER_US: u64 = 100_000;

/// The models, by how their names start, that stop answering when they rest
/// by themselves, as users of Linux found.
const NEVER: [&str; 1] = ["THNSF5256GPUK TOSHIBA"];

/// The models, by how their names start, that do not come back from their
/// deepest state on every machine, as users of Linux found.
const NOT_THE_DEEPEST: [&str; 4] =
    ["KINGSTON SA2000", "KINGSTON SKC2000", "PM951 NVMe", "SM951 NVMe"];

/// A power state's descriptor, as much of it as the table needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// Whether the controller carries out no commands in it (NOPS).
    pub idle: bool,
    /// The most microseconds that entering it takes (ENLAT), and leaving it
    /// (EXLAT).
    pub entry_us: u32,
    /// See `entry_us`.
    pub exit_us: u32,
}

impl State {
    /// Reads a descriptor from its first three dwords.
    pub fn read(dwords: [u32; 3]) -> State {
        State { idle: dwords[0] & 1 << 25 != 0, entry_us: dwords[1], exit_us: dwords[2] }
    }

    /// How long the controller is to be idle before it goes to this state;
    /// `None` if it is not to go there.
    fn after_ms(self) -> Option<u64> {
        if !self.idle {
            return None;
        }
        let us = u64::from(self.entry_us) + u64::from(self.exit_us);
        if us <= SOON_US {
            Some(SOON_MS)
        } else if us <= LATER_US {
            Some(LATER_MS)
        } else {
            None
        }
    }
}

/// The table for the controller named `model` with the power states
/// `states`, at most [`STATES`]: `None` when it has none to go to, or is
/// not to go to any.
pub fn table(model: &[u8], states: &[State]) -> Option<[u64; STATES]> {
    let model = trimmed(model);
    let named = |list: &[&str]| list.iter().any(|start| model.starts_with(start));
    if named(&NEVER) {
        return None;
    }
    let not_the_deepest = named(&NOT_THE_DEEPEST);
    let deepest = states.len().checked_sub(1 + usize::from(not_the_deepest))?;
    let mut table = [0u64; STATES];
    // From the deepest up, each state goes to the nearest one below it that
    // the controller is to rest in.
    let mut next = 0;
    for (number, (state, entry)) in states.iter().zip(&mut table).enumerate().rev() {
        *entry = next;
        if number <= deepest
            && let Some(ms) = state.after_ms()
        {
            next = (number as u64) << 3 | ms << 8;
        }
    }
    (next != 0).then_some(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn state(idle: bool, entry_us: u32, exit_us: u32) -> State {
        State { idle, entry_us, exit_us }
    }

    /// A solid-state drive's five states: three in which it works, and two in
    /// which it rests.
    const DRIVE: [State; 5] = [
        state(false, 0, 0),
        state(false, 0, 0),
        state(false, 0, 0),
        state(true, 2_000, 1_200),
        state(true, 4_000, 60_000),
    ];

    #[test]
    fn each_state_goes_to_the_next_that_rests() {
        let table = table(b"Simulated SSD   ", &DRIVE).unwrap();
        let soon = 3 << 3 | 100 << 8;
        let later = 4 << 3 | 2_000 << 8;
        assert_eq!(table[..5], [soon, soon, soon, later, 0]);
        assert!(table[5..].iter().all(|&entry| entry == 0));
    }

    #[test]
    fn a_state_too_slow_or_known_to_fail_is_left_out() {
        let mut slow = DRIVE;
        slow[4].exit_us = 200_000;
        assert_eq!(table(b"Simulated SSD", &slow).unwrap()[3], 0);
        let kingston = table(b"KINGSTON SA2000M8500G  ", &DRIVE).unwrap();
        assert_eq!(kingston[..5], [3 << 3 | 100 << 8, 3 << 3 | 100 << 8, 3 << 3 | 100 << 8, 0, 0]);
    }

    #[test]
    fn a_controller_with_nowhere_to_rest_gets_no_table() {
        assert_eq!(table(b"Simulated SSD", &DRIVE[..3]), None);
        assert_eq!(table(b"Simulated SSD", &[]), None);
        assert_eq!(table(b"KINGSTON SA2000", &DRIVE[..1]), None);
        assert_eq!(table(b"THNSF5256GPUK TOSHIBA   ", &DRIVE), None);
    }

    #[test]
    fn a_descriptor_is_read_from_its_dwords() {
        assert_eq!(State::read([0x0200_0032, 5_000, 10_000]), state(true, 5_000, 10_000));
        assert_eq!(State::read([0x0000_0350, 0, 0]), state(false, 0, 0));
    }
}
