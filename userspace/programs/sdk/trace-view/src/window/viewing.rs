// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the window shows a trace, which it remembers for the next one: what
//! is below the lanes, and which lanes there are, in which order.

use dukui::prelude::*;
use trace_model::Trace;
use trace_model::lanes::{Role, What};

/// How many lanes of other traces are remembered at the most.
const REMEMBERED_MOST: usize = 200;

/// What is below the lanes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, CommandArg)]
pub enum View {
    /// What lay in what, over time.
    #[default]
    Flame,
    /// The same in rows, to read and to sort.
    Table,
    /// What one thing was, where there is no room for that beside the lanes.
    Details,
}

/// How a trace is shown.
#[derive(Clone, Debug, Default, PartialEq, Stored, Settings)]
#[stored(name = "viewing")]
#[settings(prefix = "viewing")]
pub struct Viewing {
    /// What is below the lanes.
    #[setting(bind("Ctrl+1", View::Flame), bind("Ctrl+2", View::Table))]
    pub view: View,
    /// The lanes that are hidden, by their keys.
    #[setting(internal)]
    pub hidden: Vec<String>,
    /// The keys of the lanes in the person's own order. Those it does not
    /// name come after them, as built.
    #[setting(internal)]
    pub order: Vec<String>,
}

/// The lanes that are shown and hidden together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// The one with the commands.
    Commands,
    /// The one with the frames.
    Frames,
    /// Those of the threads.
    Threads,
    /// Those of the calls to files, services and other computers.
    Calls,
}

impl Group {
    fn has(self, what: What) -> bool {
        let of = match what {
            What::Commands => Group::Commands,
            What::Frames => Group::Frames,
            What::Thread(_) => Group::Threads,
            What::Files | What::Services | What::Network => Group::Calls,
        };
        self == of
    }
}

/// What the lane `what` of `trace` is remembered by: a thread by its name,
/// as its number is another in the next trace.
fn key(trace: &Trace, what: What) -> String {
    let of_thread = |thread: u32| {
        let role = trace.lanes().nest(thread).map(|nest| nest.role);
        match role {
            Some(Role::Windows) => "windows".to_owned(),
            Some(Role::Drawing) => "drawing".to_owned(),
            Some(Role::Other) | None => format!("thread {}", trace.thread_name(thread).0),
        }
    };
    match what {
        What::Commands => "commands".into(),
        What::Frames => "frames".into(),
        What::Files => "files".into(),
        What::Services => "services".into(),
        What::Network => "network".into(),
        What::Thread(thread) => of_thread(thread),
    }
}

impl Viewing {
    /// All lanes of `trace` in the person's order.
    fn ordered(&self, trace: &Trace) -> Vec<(What, String)> {
        let lanes = trace.lanes().lanes.iter().map(|lane| lane.what);
        let mut lanes: Vec<(What, String)> = lanes.map(|what| (what, key(trace, what))).collect();
        let place = |key: &String| self.order.iter().position(|known| known == key);
        lanes.sort_by_key(|(_, key)| place(key).unwrap_or(usize::MAX));
        lanes
    }

    /// The lanes of `trace` that are shown, in the person's order.
    pub fn lanes(&self, trace: &Trace) -> Vec<What> {
        let lanes = self.ordered(trace).into_iter();
        lanes.filter(|(_, key)| !self.hidden.contains(key)).map(|(what, _)| what).collect()
    }

    /// Whether any lane of `group` is shown; none if `trace` has none.
    pub fn shows(&self, trace: &Trace, group: Group) -> Option<bool> {
        let mut lanes = self.ordered(trace);
        lanes.retain(|(what, _)| group.has(*what));
        (!lanes.is_empty()).then(|| lanes.iter().any(|(_, key)| !self.hidden.contains(key)))
    }

    /// What is hidden once the lanes of `trace` that `of` holds for are shown,
    /// or not.
    pub fn hiding(&self, trace: &Trace, of: impl Fn(What) -> bool, shows: bool) -> Vec<String> {
        let mut hidden = self.hidden.clone();
        for (what, key) in self.ordered(trace) {
            if of(what) {
                hidden.retain(|known| *known != key);
                if !shows {
                    hidden.push(key);
                }
            }
        }
        remembered(hidden)
    }

    /// The same for a whole group.
    pub fn hiding_group(&self, trace: &Trace, group: Group, shows: bool) -> Vec<String> {
        self.hiding(trace, |what| group.has(what), shows)
    }

    /// The order in which the lane `what` of `trace` has changed places with
    /// the shown one above it, or below. None where there is none.
    pub fn moving(&self, trace: &Trace, what: What, up: bool) -> Option<Vec<String>> {
        let shown = self.lanes(trace);
        let place = shown.iter().position(|&other| other == what)?;
        let to = if up { place.checked_sub(1)? } else { place + 1 };
        let (from, to) = (key(trace, what), key(trace, *shown.get(to)?));
        let mut order: Vec<String> = Vec::new();
        for (_, key) in self.ordered(trace) {
            if !order.contains(&key) {
                order.push(key);
            }
        }
        let [from, to] = [from, to].map(|key| order.iter().position(|known| *known == key));
        let moved = order.remove(from?);
        order.insert(to?, moved);
        // The lanes of other traces stay where the person has put them.
        let others = self.order.iter().filter(|key| !order.contains(key)).cloned();
        let others: Vec<String> = others.collect();
        order.extend(others);
        Some(remembered(order))
    }

    /// Whether the lanes are the way they are without the person.
    pub fn has_lanes_as_built(&self) -> bool {
        self.hidden.is_empty() && self.order.is_empty()
    }
}

/// `keys`, no more than are remembered: the names of threads come from a
/// file.
fn remembered(mut keys: Vec<String>) -> Vec<String> {
    let from = keys.len().saturating_sub(REMEMBERED_MOST);
    keys.drain(..from);
    keys
}

#[cfg(test)]
mod tests {
    use trace_model::sample::notes;

    use super::*;

    const FIRST: [&str; 4] = ["commands", "frames", "windows", "drawing"];

    fn keys(viewing: &Viewing, trace: &Trace) -> Vec<String> {
        viewing.lanes(trace).into_iter().map(|what| key(trace, what)).collect()
    }

    #[test]
    fn a_hidden_lane_is_gone_until_its_group_is_shown_again() {
        let trace = notes();
        let mut viewing = Viewing::default();
        assert_eq!(keys(&viewing, &trace)[..4], FIRST);
        viewing.hidden = viewing.hiding(&trace, |what| what == What::Files, false);
        assert!(!keys(&viewing, &trace).contains(&"files".to_owned()));
        assert_eq!(viewing.shows(&trace, Group::Calls), Some(true), "two others show");
        viewing.hidden = viewing.hiding_group(&trace, Group::Calls, false);
        assert_eq!(viewing.shows(&trace, Group::Calls), Some(false));
        viewing.hidden = viewing.hiding_group(&trace, Group::Calls, true);
        assert!(viewing.has_lanes_as_built());
    }

    #[test]
    fn a_lane_moves_past_the_next_one_that_shows() {
        let trace = notes();
        let mut viewing = Viewing::default();
        viewing.hidden = viewing.hiding(&trace, |what| what == What::Frames, false);
        assert_eq!(viewing.moving(&trace, What::Commands, true), None, "it is the first");
        viewing.order = viewing.moving(&trace, What::Commands, false).unwrap();
        assert_eq!(keys(&viewing, &trace)[..2], ["windows", "commands"]);
        assert_eq!(viewing.order[..3], ["frames", "windows", "commands"]);
        viewing.order = viewing.moving(&trace, What::Commands, true).unwrap();
        assert_eq!(keys(&viewing, &trace)[..2], ["commands", "windows"]);
    }

    #[test]
    fn what_is_remembered_has_an_end() {
        let many: Vec<String> = (0..1000).map(|number| format!("thread {number}")).collect();
        let kept = remembered(many);
        assert_eq!(kept.len(), REMEMBERED_MOST);
        assert_eq!(kept.last().unwrap(), "thread 999", "the last ones stay");
    }
}
