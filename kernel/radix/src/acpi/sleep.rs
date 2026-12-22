// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Telling the firmware that the machine sleeps while its CPUs only idle
//! (ADR 1180).
//!
//! `\_SI._SST` sets the machine's sleep indicator (ACPI 6.5, 9.1.1): a
//! light on a laptop's lid or power button that blinks or dims.
//!
//! A machine whose FADT says that idling in S0 costs it no more than S3
//! would (LOW_POWER_S0_IDLE_CAPABLE) has a power engine, `PNP0D80`, whose
//! `_DSM` hears about it, as Intel's "Low Power S0 Idle" document of the
//! interface has it: that the screen is off, and that the machine is about
//! to idle, upon which the embedded controller stops the fan and quiets
//! its events, and rails go off. Only then does the chipset reach its
//! deepest state (S0ix). Waking says the opposite, in reverse. AMD's
//! firmware has the same calls under another UUID and other numbers, and
//! is not told yet (docs/deferred.md).
//!
//! `sleep.firmware=off` at boot leaves the power engine alone, for a
//! machine that does not wake. The log's `Sleep:` line at the first sleep
//! says what the machine has.

use core::sync::atomic::{AtomicBool, Ordering};

use radix_hal::Aml;
use radix_klog::{info, warn};
use radix_sync::Once;
use radix_uacpi::Node;

use crate::Arch;

/// The power engine's interface: c4eb40a0-6cd2-11e2-bcfd-0800200c9a66.
const UUID: [u8; 16] = [
    0xa0, 0x40, 0xeb, 0xc4, 0xd2, 0x6c, 0xe2, 0x11, 0xbc, 0xfd, 0x08, 0x00, 0x20, 0x0c, 0x9a, 0x66,
];
const REVISION: u64 = 0;
/// Its functions.
const SCREEN_OFF: u64 = 3;
const SCREEN_ON: u64 = 4;
const IDLE_ENTRY: u64 = 5;
const IDLE_EXIT: u64 = 6;

/// `_SST`'s values.
const WORKING: u64 = 1;
const SLEEPING: u64 = 3;

/// The power engine, and the functions its firmware has, a bit for each.
#[derive(Clone, Copy)]
struct Engine {
    node: Node,
    functions: u64,
}

/// What the machine has, looked for once.
static ENGINE: Once<Option<Engine>> = Once::new();
/// Whether `sleep.firmware=off` was given.
static OFF: AtomicBool = AtomicBool::new(false);

/// Leaves the power engine alone: `sleep.firmware=off`.
pub fn leave_alone() {
    OFF.store(true, Ordering::Release);
}

/// Tells the firmware that the machine sleeps. The last thing before the
/// CPUs rest.
pub fn rest() {
    if !super::running() {
        return;
    }
    if let Some(engine) = engine() {
        engine.tell(SCREEN_OFF);
        engine.tell(IDLE_ENTRY);
    }
    indicate(SLEEPING);
}

/// Tells the firmware that the machine is awake: the first thing.
pub fn wake() {
    if !super::running() {
        return;
    }
    indicate(WORKING);
    if let Some(engine) = engine() {
        engine.tell(IDLE_EXIT);
        engine.tell(SCREEN_ON);
    }
}

/// Sets the machine's sleep indicator, if it has one.
fn indicate(state: u64) {
    if let Some(indicators) = radix_uacpi::find_node("\\_SI") {
        // Most machines have no `_SST`.
        let _ = indicators.run_with(c"_SST", state);
    }
}

fn engine() -> Option<&'static Engine> {
    ENGINE.call_once(find).as_ref()
}

fn find() -> Option<Engine> {
    if !<Arch as Aml>::idles_in_s0() {
        info!("Sleep: the firmware does not say that this machine idles as deeply as it sleeps");
        return None;
    }
    if OFF.load(Ordering::Acquire) {
        info!("Sleep: the power engine is not told (`sleep.firmware=off`)");
        return None;
    }
    let mut found = None;
    radix_uacpi::find_devices(c"PNP0D80", &mut |node| found = found.or(Some(node)));
    let Some(node) = found else {
        info!("Sleep: the firmware names no power engine");
        return None;
    };
    match node.dsm_functions(&UUID, REVISION) {
        Ok(functions) if functions & 1 != 0 => {
            info!("Sleep: {} is told, which has the functions {functions:#x}", node.path());
            Some(Engine { node, functions })
        }
        _ => {
            info!("Sleep: {} has no interface the kernel knows", node.path());
            None
        }
    }
}

impl Engine {
    /// Calls `function`, if the firmware has it.
    fn tell(&self, function: u64) {
        if self.functions & 1 << function == 0 {
            return;
        }
        if let Err(err) = self.node.dsm_run(&UUID, REVISION, function) {
            warn!("Sleep: {}'s function {function} failed: {err}", self.node.path());
        }
    }
}
