// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person did, as it counts for something that an app has them asked:
//! a permission ([`crate::permissions`]) or what to capture
//! ([`crate::capture`]).
//!
//! The app names the serial of a key or button event that it was sent in the
//! last second, or none after an act that reached it as no event, such as
//! their screen reader's. What they did before the app's last question was
//! over counts for no other: a press and its release are two events, and
//! bring up one question.

use std::collections::BTreeMap;

use smithay::reexports::wayland_server::backend::ClientId;
use sysapi::time::monotonic_ns;

use crate::clipboard::input::Inputs;

/// The serial an app names after an act of the person's that reached it as
/// no key or button event.
pub const ACT: u32 = 0;

/// How long it is remembered that a question was over: far longer than
/// anything the person did counts for one, so that a program that comes and
/// goes leaves nothing.
const KEPT_NS: u64 = 60_000_000_000;

/// When the last question of each app was over, on the monotonic clock, by
/// the app's ID, or by what stands for a program that is no app.
#[derive(Debug, Default)]
pub struct Acts(BTreeMap<String, u64>);

impl Acts {
    /// Whether `program`, which is the app `bundle`, may have the person asked
    /// at `now_ns` for what the event `serial` told it they did.
    pub fn count(
        &self,
        inputs: &Inputs,
        (bundle, program): (&str, &ClientId),
        serial: u32,
        now_ns: u64,
    ) -> bool {
        let did = match serial {
            ACT => inputs.brought_at(program, now_ns),
            serial => inputs.carried_at(program, serial, now_ns),
        };
        did.is_some_and(|did| self.is_unused(bundle, did))
    }

    /// Whether what the person did at `did_ns` is of after the last question
    /// of the app `bundle`.
    pub fn is_unused(&self, bundle: &str, did_ns: u64) -> bool {
        self.0.get(bundle).is_none_or(|over| did_ns > *over)
    }

    /// A question of the app `bundle` is over.
    pub fn over(&mut self, bundle: &str) {
        // By the clock that notes what the person does.
        let now_ns = monotonic_ns();
        self.0.retain(|_, over| now_ns.saturating_sub(*over) < KEPT_NS);
        self.0.insert(bundle.to_owned(), now_ns);
    }
}
