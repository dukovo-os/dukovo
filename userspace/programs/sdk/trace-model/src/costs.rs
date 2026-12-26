// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which calls took the most of a whole trace.

use std::cmp::Reverse;
use std::collections::HashMap;

use super::{Place, To, Trace};

/// The calls of one name that went to the same thing from the same line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost<'a> {
    /// The text of their name.
    pub name: u32,
    /// The text of what they went to.
    pub subject: u32,
    /// The line of the app's code that they are from.
    pub place: Option<Place<'a>>,
    /// How many there were.
    pub count: u64,
    /// How long they took together.
    pub took_ns: u64,
    /// How much of that their threads were off the processor.
    pub waited_ns: u64,
    /// How many bytes they moved together.
    pub amount: u64,
}

impl Trace {
    /// The `most` calls that took longest, all of one kind from one line
    /// together. What is there to wait is left out: a thread with nothing to
    /// do waits all day and costs nothing.
    #[must_use]
    pub fn costliest(&self, most: usize) -> Vec<Cost<'_>> {
        let mut costs: HashMap<_, Cost<'_>> = HashMap::new();
        for call in self.calls.iter().filter(|call| call.to != To::Wait) {
            let place = self.origin(call.stack);
            let cost = costs
                .entry((call.name, call.subject, place.map(|p| (p.file, p.line))))
                .or_insert(Cost {
                    name: call.name,
                    subject: call.subject,
                    place,
                    count: 0,
                    took_ns: 0,
                    waited_ns: 0,
                    amount: 0,
                });
            cost.count += 1;
            cost.took_ns = cost.took_ns.saturating_add(call.took_ns);
            cost.waited_ns = cost.waited_ns.saturating_add(call.waited_ns);
            cost.amount = cost.amount.saturating_add(call.amount);
        }
        let mut costs: Vec<Cost<'_>> = costs.into_values().collect();
        // The same trace gives the same list.
        costs.sort_unstable_by_key(|cost| {
            let place = cost.place.map(|place| (place.file, place.line));
            (Reverse(cost.took_ns), cost.name, cost.subject, place)
        });
        costs.truncate(most);
        costs
    }
}

#[cfg(test)]
mod tests;
