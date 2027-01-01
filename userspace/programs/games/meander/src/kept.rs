// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Meander keeps on the disk, for the window and the terminal alike:
//! the person's [`preferences`](crate::preferences), the [`Results`] and the
//! game [under way](UnderWay). All of it lies in the app's data folder, and
//! [`dukui::stored`] reads and writes it: a file is always whole, a damaged
//! one gets a name that says so, and one of the two plays at a time.
//!
//! | File | Holds | Limit |
//! |---|---|---|
//! | `preferences.toml` | The choices and the help | |
//! | `results.toml` | Best lists, days, counts and the last games | 256 KiB |
//! | `results.yesterday.toml` | The same before the day's first change | 256 KiB |
//! | `under-way.toml` | The game under way | 1 MiB |
//! | `turn.lock` | Who plays, held locked while they do | |
//! | `turn.asked` | A request that the holder of the lock let go | |
//! | `scores.json` | The earlier version's best scores, read once | 64 KiB |

mod old;
mod results;
mod under_way;

#[cfg(test)]
mod tests;

use std::path::Path;

use dukui::stored::Folder;

use crate::rules::Game;

pub use results::{Best, Counts, Day, List, Played, Recorded, Results};
pub use under_way::UnderWay;

/// The app's ID, by which DukUI finds its data folder.
pub const APP_ID: &str = "org.dukovo.meander";

/// Where a game is played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In Meander's window.
    Window,
    /// In a terminal.
    Terminal,
}

impl Place {
    /// The word by which a program that plays here takes its turn.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Place::Window => "window",
            Place::Terminal => "terminal",
        }
    }

    /// The place that another program's `word` names, for one that plays
    /// here. A word that names none was cut short by a full disk or written
    /// by hand; it is taken for the other place's.
    #[must_use]
    pub fn beside(self, word: &str) -> Place {
        let other = match self {
            Place::Window => Place::Terminal,
            Place::Terminal => Place::Window,
        };
        if word == self.word() { self } else { other }
    }

    /// Where the games of `folder` are when a program that plays here can't
    /// have them, and whether they were asked for.
    #[must_use]
    pub fn elsewhere(self, folder: &Folder) -> Option<(Place, bool)> {
        folder.elsewhere().map(|word| (self.beside(word), folder.is_asked_for()))
    }
}

/// What a program that wants to play finds in the folder.
#[derive(Debug, Default)]
pub struct Opened {
    /// The folder, which says where the games are and what was wrong.
    /// Nothing else was read when they aren't here.
    pub folder: Folder,
    /// The results.
    pub results: Results,
    /// The game under way.
    pub under_way: Option<Game>,
}

/// Takes the turn to play the games of the folder at `path` in `place` and
/// reads them. Another program that has it is asked for it where `wanted`;
/// call this again a while later, for it to have let go.
#[must_use]
pub fn open(path: &Path, place: Place, wanted: bool) -> Opened {
    let mut folder = Folder::open(path, place.word());
    if !folder.is_here() {
        if wanted {
            folder.ask();
        }
        return Opened { folder, ..Opened::default() };
    }
    let results = folder.read().or_else(|| old::read(path)).unwrap_or_default();
    let under_way = folder.read::<UnderWay>().and_then(|kept| kept.game);
    Opened { folder, results, under_way }
}
