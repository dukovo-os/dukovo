// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clock standing still while the machine sleeps (ADR 1181): the
//! rounds of `radix_hal::standstill`, with the TSC clock, the local APIC's
//! timer and interprocessor interrupts.
//!
//! A CPU joins from its idle loop, with interrupts masked, its timer
//! disarmed, and halts. Whatever ends the halt ends its rest first
//! ([`percpu::rest`]), an interrupt's handler included, and there
//! [`leave`] starts the clock if it stands and arms the timer again. So
//! every handler and every thread finds a clock that runs, and one that
//! has not moved since the CPU went to rest.
//!
//! Only a non-maskable interrupt or a machine check runs with the clock
//! standing. It reads a clock that seems to run, and nothing it does
//! depends on it.

use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use radix_hal::standstill::{Left, Rounds};
use radix_hal::{InterruptController, Ipi};

use crate::percpu::{self, PerCpu};
use crate::{Arch, cpu, smp, time};

static ROUNDS: Rounds = Rounds::new();
/// The CPU that leads the round, and stops the clock.
static LEADER: AtomicUsize = AtomicUsize::new(0);
/// When the round's time to gather is up, on the clock.
static GATHER_BY_NS: AtomicU64 = AtomicU64::new(0);
/// How long the clock stands at most.
static MOST_NS: AtomicU64 = AtomicU64::new(0);
/// The TSC's value when the clock stopped.
static STOOD_AT: AtomicU64 = AtomicU64::new(0);

/// See `radix_hal::Standstill::ask_standstill`.
pub fn ask(gather_ns: u64, most_ns: u64) -> u32 {
    LEADER.store(percpu::current_index(), Ordering::Relaxed);
    GATHER_BY_NS.store(time::now_ns().saturating_add(gather_ns), Ordering::Relaxed);
    MOST_NS.store(most_ns, Ordering::Relaxed);
    let round = ROUNDS.ask();
    // Those that rest already join once they are awake.
    interrupt_others();
    round
}

/// See `radix_hal::Standstill::give_up_standstill`.
pub fn give_up(round: u32) {
    if ROUNDS.give_up(round) {
        interrupt_others();
    }
}

pub fn gathers() -> bool {
    ROUNDS.gathers().is_some()
}

pub fn leads() -> bool {
    LEADER.load(Ordering::Relaxed) == percpu::current_index()
}

pub fn is_over(round: u32) -> bool {
    ROUNDS.is_over(round)
}

/// See `radix_hal::Standstill::join_standstill`.
pub fn join(anyway: bool) -> bool {
    let Some(round) = ROUNDS.gathers() else { return false };
    let gather_by = GATHER_BY_NS.load(Ordering::Relaxed);
    let leads = leads();
    if time::now_ns() >= gather_by {
        if leads {
            give_up(round);
        }
        return false;
    }
    if !anyway && time::deadline_ns() < gather_by {
        return false;
    }
    let cpu = percpu::current();
    time::disarm();
    cpu.standstill.store(round, Ordering::Relaxed);
    let others = smp::count().saturating_sub(1) as u16;
    let joined = if leads {
        ROUNDS.stand(round, others, || STOOD_AT.store(cpu::rdtsc(), Ordering::Relaxed))
    } else {
        match ROUNDS.join(round) {
            Some(joined) => {
                if joined == others {
                    Arch::send_ipi(LEADER.load(Ordering::Relaxed), Ipi::Reschedule);
                }
                true
            }
            None => false,
        }
    };
    if !joined {
        cpu.standstill.store(0, Ordering::Relaxed);
        time::arm_again();
    } else if leads {
        let most = MOST_NS.load(Ordering::Relaxed);
        if most != u64::MAX {
            time::arm_after(most);
        }
    }
    joined
}

/// This CPU, `cpu`, which joined a round, wakes, with interrupts masked:
/// the clock runs once this returns, and this CPU's timer is armed. The
/// first to wake starts the clock and interrupts the others, whose timers
/// are disarmed.
#[cold]
pub fn leave(cpu: &PerCpu) {
    let round = cpu.standstill.swap(0, Ordering::Relaxed);
    if ROUNDS.leave(round) == Left::StartsClock {
        time::start_again(STOOD_AT.load(Ordering::Relaxed));
        ROUNDS.started(round);
        interrupt_others();
    }
    time::arm_again();
}

/// Interrupts every other CPU, so that one that rests wakes.
fn interrupt_others() {
    let me = percpu::current_index();
    for cpu in (0..smp::count()).filter(|cpu| *cpu != me) {
        Arch::send_ipi(cpu, Ipi::Reschedule);
    }
}
