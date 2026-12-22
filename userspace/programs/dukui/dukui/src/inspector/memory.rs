// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Memory panel: what DukUI keeps for the app that it can make again,
//! and what giving memory back at each level would free of it (sections
//! 18.6 and 39.5 of the design).
//!
//! What the app's own models hold is known only to them, so it is not
//! here.

use super::seen::{Fact, Key, Line, Outline, message, size};
use crate::{Text, TrimLevel};

/// The levels the panel has a button for, by the end of its message's
/// name.
pub(crate) const LEVELS: [(&str, TrimLevel); 3] =
    [("hidden", TrimLevel::Hidden), ("low", TrimLevel::Low), ("critical", TrimLevel::Critical)];

/// What one cache holds, in bytes, and what each of [`LEVELS`] frees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cache {
    pub(crate) holds: usize,
    pub(crate) frees: [usize; LEVELS.len()],
}

impl Cache {
    /// One that holds `holds`, of which every level frees `frees`.
    pub(crate) fn alike(holds: usize, frees: usize) -> Cache {
        Cache { holds, frees: [frees; LEVELS.len()] }
    }

    /// A window's, that holds `holds`: every level frees `hidden` of it
    /// where the window is hidden, and low memory `low` where it shows.
    pub(crate) fn of_window(holds: usize, hidden: Option<usize>, low: usize) -> Cache {
        let shows = |level| if level >= TrimLevel::Low { low } else { 0 };
        Cache { holds, frees: LEVELS.map(|(_, level)| hidden.unwrap_or_else(|| shows(level))) }
    }
}

impl std::ops::AddAssign for Cache {
    fn add_assign(&mut self, other: Cache) {
        self.holds += other.holds;
        for (frees, others) in self.frees.iter_mut().zip(other.frees) {
            *frees += others;
        }
    }
}

/// What the render thread holds, as it last weighed it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Weights {
    /// The glyphs' coverage, which every trim drops.
    pub(crate) glyphs: usize,
    /// Each window's and each surface's of its own.
    pub(crate) windows: Vec<(dukui_platform::WindowId, Weight)>,
}

/// What a window holds on the render thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Weight {
    /// The memory it shares with the window server.
    pub(crate) buffers: Cache,
    /// The pixels of its layers.
    pub(crate) layers: Cache,
}

/// The caches in `held`, each with its name, and what is told of `chosen`:
/// a line's key is its place in `held`.
pub(crate) fn memory(
    held: &[(Text, Cache)],
    chosen: Option<Key>,
) -> (Outline, Vec<Text>, Vec<Fact>) {
    let mut outline = Outline::default();
    let mut facts = Vec::new();
    for (key, (name, cache)) in (0..).zip(held) {
        outline.add(None, key, Line::new(name.clone()).note(Some(size(cache.holds))));
        if chosen == Some(key) {
            facts = LEVELS
                .iter()
                .zip(cache.frees)
                .map(|((level, _), frees)| Fact::new(&format!("frees-{level}"), size(frees)))
                .collect();
        }
    }
    let total = |of: &dyn Fn(&Cache) -> usize| size(held.iter().map(|(_, cache)| of(cache)).sum());
    let mut summary = vec![message("memory-total").arg("size", total(&|cache| cache.holds))];
    summary.extend(LEVELS.iter().enumerate().map(|(at, (level, _))| {
        message(&format!("memory-{level}")).arg("size", total(&|cache| cache.frees[at]))
    }));
    (outline, summary, facts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_shows_gives_up_only_the_layers_that_do_not() {
        assert_eq!(Cache::of_window(100, None, 30).frees, [0, 30, 30]);
        assert_eq!(Cache::of_window(100, Some(90), 30).frees, [90; 3]);
    }

    #[test]
    fn the_summary_is_of_every_cache() {
        let held = [
            (Text::verbatim("a"), Cache { holds: 10, frees: [1, 2, 3] }),
            (Text::verbatim("b"), Cache::alike(20, 5)),
        ];
        let (outline, summary, facts) = memory(&held, Some(1));
        assert_eq!(outline.roots, [0, 1]);
        let told = |name: &str, bytes| message(name).arg("size", size(bytes));
        assert_eq!(
            summary,
            [
                told("memory-total", 30),
                told("memory-hidden", 6),
                told("memory-low", 7),
                told("memory-critical", 8),
            ]
        );
        assert_eq!(facts[0], Fact::new("frees-hidden", size(5)));
    }
}
