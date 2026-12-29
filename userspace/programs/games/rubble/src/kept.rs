// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Rubble Rebound keeps on the disk: the person's
//! [`preferences`](crate::preferences), the [`Results`], the game
//! [under way](UnderWay) and the walls of the person's own ([`shelf`]). All of
//! it lies in the app's data folder. [`dukui::stored`] reads and writes the
//! first three: a file is always whole, a damaged one gets a name that says
//! so, and one window of the game plays at a time.
//!
//! | File | Holds | Limit |
//! |---|---|---|
//! | `preferences.toml` | The choices, the keys and the help | |
//! | `results.toml` | Best lists, levels, counts and the last games | 256 KiB |
//! | `results.yesterday.toml` | The same before the day's first change | 256 KiB |
//! | `under-way.toml` | The game under way | 1 MiB |
//! | `walls/*.rubble` | A wall each | 500 of 8 KiB |
//! | `turn.lock` | Who plays, held locked while they do | |
//! | `turn.asked` | A request that the holder of the lock let go | |
//! | `scores.json` | The earlier version's best scores, read once | 64 KiB |

mod old;
mod results;
pub mod shelf;
mod under_way;

#[cfg(test)]
mod tests;

use std::path::Path;

use dukui::stored::Folder;

pub use results::{Best, Counts, Earlier, Level, OwnWall, Played, Recorded, Results, What};
pub use under_way::UnderWay;

/// The app's ID, by which DukUI finds its data folder.
pub const APP_ID: &str = "org.dukovo.rubble";

/// The word by which the window takes its turn. Only another window of the
/// game, as one of a second session of the same person, can have it.
pub const WINDOW: &str = "window";

/// What the window finds in the folder.
#[derive(Debug, Default)]
pub struct Opened {
    /// The folder, which says whether the games are here and what was wrong.
    /// Nothing else was read when they aren't.
    pub folder: Folder,
    /// The results.
    pub results: Results,
    /// The game under way.
    pub under_way: UnderWay,
}

/// Takes the turn to play the games of the folder at `path` and reads them.
/// Another window that has it is asked for it where `wanted`; call this again
/// a while later, for it to have let go.
#[must_use]
pub fn open(path: &Path, wanted: bool) -> Opened {
    let mut folder = Folder::open(path, WINDOW);
    if !folder.is_here() {
        if wanted {
            folder.ask();
        }
        return Opened { folder, ..Opened::default() };
    }
    let results = folder.read().or_else(|| old::read(path)).unwrap_or_default();
    let under_way = folder.read().unwrap_or_default();
    Opened { folder, results, under_way }
}
