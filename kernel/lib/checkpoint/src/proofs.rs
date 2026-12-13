// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Kani proof harnesses: whatever a record holds, no address at or above
//! `USER_TOP` passes the restore checks ([`crate::check`]) as an
//! instruction pointer, a thread pointer, a signal handler or a part of
//! an alternate signal stack, and no stack pointer above it does.
//! `ob test kani` runs them.

use radix_abi::address_space::USER_TOP;
use radix_abi::signal::SIGNALS;

use crate::check::{self, FS_BASE, REGISTERS, RIP, RSP};

/// No registers with an instruction or thread pointer at or above
/// `USER_TOP`, or a stack pointer above it, pass.
#[kani::proof]
fn registers_stay_below_user_top() {
    let registers: [u64; REGISTERS] = kani::any();
    if check::registers(&registers) {
        assert!(registers[RIP] < USER_TOP);
        assert!(registers[FS_BASE] < USER_TOP);
        assert!(registers[RSP] <= USER_TOP);
    }
}

/// No handler at or above `USER_TOP` passes for any signal.
#[kani::proof]
fn handlers_stay_below_user_top() {
    let signal: u32 = kani::any_where(|&signal| (1..=SIGNALS).contains(&signal));
    let handler: u64 = kani::any();
    if check::action(signal, handler) {
        assert!(handler < USER_TOP);
    }
}

/// No alternate signal stack that is on reaches `USER_TOP`, or wraps.
#[kani::proof]
fn signal_stacks_stay_below_user_top() {
    let (base, size, flags): (u64, u64, u64) = (kani::any(), kani::any(), kani::any());
    if check::signal_stack(base, size, flags) && size > 0 {
        assert!(base < USER_TOP);
        assert!(base.checked_add(size).is_some_and(|end| end <= USER_TOP));
    }
}

/// No break passes whose end is above `USER_TOP`, or before its start.
#[kani::proof]
fn breaks_stay_below_user_top() {
    let (start, end): (u64, u64) = (kani::any(), kani::any());
    if check::program_break(start, end) {
        assert!(start <= end && end <= USER_TOP);
    }
}
