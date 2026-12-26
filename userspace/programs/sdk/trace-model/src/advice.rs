// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a developer can do better, by a few rules that are right wherever
//! they speak. Each holds for one thing that was chosen, and says nothing
//! where it could be wrong: a trace is a picture, not a judge.
//!
//! What is said of them, and which page of the guide says more, is with
//! those that show it: `dukovo trace` and its window.

use std::collections::HashMap;

use super::lanes::Role;
use super::{Call, Doing, Thing, To, Trace};

/// How long a window may be held up without anybody seeing it: an eighth
/// of the time a screen shows one picture at 60 a second.
pub const HOLD_NS: u64 = 2_000_000;

/// From how many reads on, and how many bytes each at most, a file is read
/// in too small pieces. `BufReader` reads 8,192 bytes at once.
const READS_LEAST: u64 = 64;
const READ_MOST: u64 = 512;

/// How often one file is opened in one go before it is worth holding open.
const OPENS_LEAST: u64 = 8;

/// The function of the app's that held up the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Held {
    /// `run`, which runs a command.
    Run,
    /// `view`, which runs for each change.
    View,
}

/// What can be better.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Advice {
    /// A file was read, or written, where it holds up the window.
    File {
        /// In which function.
        held: Held,
        /// Whether it was written.
        wrote: bool,
    },
    /// A service or another computer was asked, and waited for, there.
    Asked {
        /// In which function.
        held: Held,
        /// The text of whom.
        whom: u32,
    },
    /// The thread waited there for something else: another thread, or the
    /// time.
    Waited {
        /// In which function.
        held: Held,
        /// The text of the call's name.
        call: u32,
    },
    /// The function itself worked longer than a picture is on the screen.
    Worked {
        /// Which function.
        held: Held,
        /// How long.
        took_ns: u64,
    },
    /// A file was read in many small pieces.
    SmallReads {
        /// The text of its path.
        file: u32,
        /// In how many.
        count: u64,
        /// How many bytes each had.
        each: u64,
    },
    /// The same file was opened again and again.
    Opened {
        /// The text of its path.
        file: u32,
        /// How often.
        count: u64,
    },
}

/// The names of the calls that the rules know.
const READ: &str = "file.read";
const WRITES: [&str; 3] = ["file.write", "file.sync", "file.set_size"];
const OPEN: &str = "directory.open";

impl Trace {
    /// What can be better in `thing`: the worst first.
    #[must_use]
    pub fn advice(&self, thing: Thing) -> Vec<Advice> {
        // A frame, and all that one event led to, is what its command did.
        let thing = self.command_of(thing).unwrap_or(thing);
        let calls: Vec<&Call> = self.calls_of(thing).map(|at| &self.calls[at as usize]).collect();
        let mut advice: Vec<Advice> = self
            .held(thing)
            .and_then(|held| self.held_up(thing, held, &calls))
            .into_iter()
            .collect();
        advice.extend(self.small_reads(&calls));
        advice.extend(self.opened(&calls));
        advice
    }

    /// The function whose work `thing` is or lay in, if the window waited
    /// for it.
    fn held(&self, thing: Thing) -> Option<Held> {
        let nest = self.lanes().nest(self.thread_of(thing)?)?;
        if nest.role != Role::Windows {
            return None;
        }
        let around = self.around(thing);
        let innermost = [&thing].into_iter().chain(around.iter().rev());
        let mut innermost = innermost.filter_map(|&at| self.span(at));
        let of = |doing| match doing {
            Doing::Command => Some(Held::Run),
            Doing::View => Some(Held::View),
            Doing::Own | Doing::Turn | Doing::Layout | Doing::Paint | Doing::Draw => None,
        };
        innermost.find_map(|span| of(span.doing))
    }

    /// What held up the window in `thing`, which made `calls` in `held`.
    fn held_up(&self, thing: Thing, held: Held, calls: &[&Call]) -> Option<Advice> {
        let took = |to: To| -> u64 {
            calls.iter().filter(|call| call.to == to).map(|call| call.took_ns).sum()
        };
        let longest = |to: To| {
            calls.iter().filter(|call| call.to == to).max_by_key(|call| call.took_ns).copied()
        };
        let (_, to) = [To::File, To::Service, To::Network, To::Wait]
            .map(|to| (took(to), to))
            .into_iter()
            .filter(|(took, _)| *took >= HOLD_NS)
            .max_by_key(|(took, _)| *took)
            .unzip();
        match (to, to.and_then(longest)) {
            (Some(To::File), Some(call)) => {
                Some(Advice::File { held, wrote: WRITES.contains(&self.text(call.name)) })
            }
            (Some(To::Wait), Some(call)) => Some(Advice::Waited { held, call: call.name }),
            (Some(_), Some(call)) => Some(Advice::Asked { held, whom: call.subject }),
            _ => {
                let waited: u64 = calls.iter().map(|call| call.waited_ns).sum();
                let worked = self.span(thing)?.took_ns.saturating_sub(waited);
                (worked >= self.refresh_ns).then_some(Advice::Worked { held, took_ns: worked })
            }
        }
    }

    fn small_reads(&self, calls: &[&Call]) -> Option<Advice> {
        let mut reads: HashMap<u32, (u64, u64)> = HashMap::new();
        for call in calls.iter().filter(|call| call.to == To::File && call.subject != 0) {
            // The last read of a file gives nothing: it says that the file
            // ended.
            if call.amount > 0 && self.text(call.name) == READ {
                let (count, amount) = reads.entry(call.subject).or_default();
                *count += 1;
                *amount = amount.saturating_add(call.amount);
            }
        }
        reads
            .into_iter()
            .map(|(file, (count, amount))| Advice::SmallReads { file, count, each: amount / count })
            .filter(|read| {
                matches!(read, Advice::SmallReads { count, each, .. }
                    if *count >= READS_LEAST && *each <= READ_MOST)
            })
            .max_by_key(|read| match read {
                Advice::SmallReads { file, count, .. } => (*count, *file),
                _ => (0, 0),
            })
    }

    fn opened(&self, calls: &[&Call]) -> Option<Advice> {
        let mut opens: HashMap<u32, u64> = HashMap::new();
        for call in calls.iter().filter(|call| call.to == To::File && call.subject != 0) {
            // One that is not there may be looked for as often as it takes.
            if call.error == 0 && self.text(call.name) == OPEN {
                *opens.entry(call.subject).or_default() += 1;
            }
        }
        let most = opens.into_iter().max_by_key(|&(file, count)| (count, file));
        most.filter(|&(_, count)| count >= OPENS_LEAST)
            .map(|(file, count)| Advice::Opened { file, count })
    }
}

#[cfg(test)]
mod tests;
