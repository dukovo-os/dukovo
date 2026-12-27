// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Suit Yourself keeps on the disk: the person's
//! [`preferences`](crate::preferences), the [`Results`] and the games
//! [under way](UnderWay), one of each solitaire. All of it lies in the app's
//! data folder, and [`dukui::stored`] reads and writes it: a file is always
//! whole, and a damaged one gets a name that says so.
//!
//! | File | Holds | Limit |
//! |---|---|---|
//! | `preferences.toml` | The choices and the look | |
//! | `results.toml` | Counts, days and the last games | 256 KiB |
//! | `results.yesterday.toml` | The same before the day's first change | 256 KiB |
//! | `under-way.toml` | The games under way | 2 MiB |
//! | `turn.lock` | Held locked while the game is open | |
//! | `stats.json` | The earlier version's counts, read once | 64 KiB |

mod old;
mod results;
mod under_way;

#[cfg(test)]
mod tests;

use std::path::Path;

use dukui::stored::Folder;

pub use results::{Day, Ended, Helped, Last, Recorded, Results, Streak, Tally};
pub use under_way::{Game, UnderWay};

/// The app's ID, by which DukUI finds its data folder.
pub const APP_ID: &str = "org.dukovo.suits";

/// What a program finds in the folder.
#[derive(Debug, Default)]
pub struct Opened {
    /// The folder, which says whether this program may write there and what
    /// was wrong.
    pub folder: Folder,
    /// The results.
    pub results: Results,
    /// The games under way.
    pub under_way: UnderWay,
}

/// Takes the turn to keep games in the folder at `path` and reads what is
/// there.
#[must_use]
pub fn open(path: &Path) -> Opened {
    let mut folder = Folder::open(path, "window");
    let results = folder.read().or_else(|| old::read(path)).unwrap_or_default();
    let under_way = folder.read().unwrap_or_default();
    Opened { folder, results, under_way }
}
