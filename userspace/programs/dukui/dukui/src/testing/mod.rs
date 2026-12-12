// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Running a component's or a model's command alone, and reading what it
//! asked for (section 23.1 of the design).
//!
//! [`run`] gives the owner's `run` a `Cx` or `ModelCx` that records its
//! calls instead of doing them, and returns them as [`Effects`]. Nothing
//! else happens: a task is recorded and never started, a command sent or
//! queued is recorded and never delivered, and the owner's own
//! `command_state` is asked first, as the runtime asks it.
//!
//! The clock is fixed ([`run_at`] sets it) and the generator is seeded the
//! same way on every run, so `cx.now()`, `cx.new_id()` and `cx.random()`
//! give the same values in every run of a test. [`run_as`] sets the chain's
//! origin, so a test reads what `cx.origin()` changes.
//!
//! When a test misbehaves, start with the panic message: a refused command
//! names its ID and the reason `command_state` gave. A reply of another
//! type than the one read, and a `Cx` call that DukUI itself refuses, are
//! reported where the call is made and are not part of [`Effects`].
//! `effects.rs` reads the recorded calls back by type, and `owner.rs` runs
//! a component or a model.

mod effects;
pub mod frames;
mod owner;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub use effects::{Effects, SpawnedTask};
use owner::{Owner, Recording};

use crate::chain::Chain;
use crate::cx::{CxCore, TaskSeam};
use crate::rng::Rng;
use crate::task::Inbox;
use crate::task::tasks::chain_priority;
use crate::{Commands, DateTime, Origin};

/// The instant `cx.now()` gives when a test sets none.
const CLOCK: &str = "2026-12-12T12:00:00Z";

/// The seed of the generator behind `cx.new_id()` and `cx.random()`.
const SEED: u64 = 0x6475_6b75_6921;

/// Runs `command` in `owner`, a component or a model, as the person would
/// send it, and returns what it asked for. The clock reads
/// `2026-12-12T12:00:00Z`.
///
/// # Panics
///
/// If the owner's `command_state` refuses the command and the command is
/// not `internal`: `run` itself would never be called. The message names
/// the command and the reason.
pub fn run<K, T: Owner<K>>(owner: &mut T, command: T::Command) -> Effects<T::Command> {
    run_with(Origin::Person, owner, command, fixed_clock())
}

/// As [`run`], with `cx.now()` giving `when`.
///
/// # Panics
///
/// As [`run`].
pub fn run_at<K, T: Owner<K>>(
    owner: &mut T,
    command: T::Command,
    when: DateTime,
) -> Effects<T::Command> {
    run_with(Origin::Person, owner, command, when)
}

/// As [`run`], with `cx.origin()` giving `origin`: `Origin::client("Terminal")`
/// for a client the actions service names, or `Origin::page(&url)` for a
/// web page's origin.
///
/// # Panics
///
/// As [`run`].
pub fn run_as<K, T: Owner<K>>(
    origin: Origin,
    owner: &mut T,
    command: T::Command,
) -> Effects<T::Command> {
    run_with(origin, owner, command, fixed_clock())
}

/// Runs `work` with the loops of `dukui::par` on this thread taking the CPU
/// pool's size as `workers`, so a test of a parallel split gives the same
/// result on a machine of any size.
pub fn with_workers<T>(workers: usize, work: impl FnOnce() -> T) -> T {
    crate::pool::with_workers(workers, work)
}

/// Runs the rest of this test, on this thread, as an app built against
/// DukUI `version` (`"0.2"`) would run, so a test shows the behavior before
/// a gated change (section 40.3).
///
/// # Panics
///
/// If `version` is not `major.minor`.
pub fn set_built_against(version: &str) {
    let version = version.parse().unwrap_or_else(|why| panic!("{why}"));
    crate::gates::BUILT_AGAINST.with(|slot| slot.set(Some(version)));
}

/// Makes `system::supports(feature)` answer `value` for the rest of this
/// test, on this thread, so a test shows both answers.
pub fn set_supports(feature: crate::system::Feature, value: bool) {
    crate::system::TEST_ANSWERS.with(|answers| answers.borrow_mut().set(feature, value));
}

fn fixed_clock() -> DateTime {
    CLOCK.parse().expect("the test clock is an RFC 3339 instant")
}

fn run_with<K, T: Owner<K>>(
    origin: Origin,
    owner: &mut T,
    command: T::Command,
    now: DateTime,
) -> Effects<T::Command> {
    let attributes = command.attributes();
    if !attributes.internal {
        let state = owner.state_of(&command);
        assert!(
            state.is_available(),
            "{} is refused by command_state, so `run` is never called with it: {:?}",
            command.id(),
            state.reason()
        );
    }
    let chain = Arc::new(Chain::new(origin, command.id(), &attributes));
    let seam = TaskSeam {
        priority: chain_priority(&chain),
        inbox: Arc::new(Inbox::default()),
        life: Arc::new(AtomicBool::new(true)),
    };
    let core = CxCore::new(Recording::address::<K, T>(), chain, now, Rng::seeded(SEED), seam)
        .running(&command);
    let priority = core.priority;
    Effects::of(owner.run_in(command, Recording(core)).0, priority)
}
