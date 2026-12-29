// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The results: best lists, what each level and each wall of one's own
//! brought, counts and the last games. A game played with help is counted
//! apart and never enters a best list.

use dukui::prelude::*;
use dukui::time::Date;
use serde::{Deserialize, Serialize};

use super::shelf;
use crate::levels;
use crate::rules::seen::Seen;
use crate::rules::{Choice, Ending, Speed, Status};
use crate::walls::NAME_LETTERS;

/// The entries of a best list.
const BEST_MOST: usize = 10;
/// The last games that are kept.
const LAST_MOST: usize = 20;
/// The bytes of a name at most: 40 letters, some of which are long.
const NAME_BYTES: usize = NAME_LETTERS * 64;
/// The bytes that are kept of an AI client's name.
const MAKER_BYTES: usize = 160;

/// A score in the best list of a speed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Best {
    /// The ball's speed.
    pub speed: Speed,
    /// The points.
    pub points: u32,
    /// The level at which the game ended.
    pub level: u8,
    /// The day.
    pub day: Date,
}

/// The best score of the earlier version at a speed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Earlier {
    /// The ball's speed.
    pub speed: Speed,
    /// The points.
    pub points: u32,
    /// The furthest level.
    pub level: u32,
}

/// The best that a level brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Level {
    /// Its number.
    pub number: u8,
    /// The points of the time it brought most, 0 if only with help.
    pub points: u32,
    /// The most bricks that fell at once.
    pub fall: u32,
}

/// What is kept of one of the person's own walls.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnWall {
    /// The name of its file, without the ending.
    pub id: String,
    /// The most points it brought, 0 for none yet.
    pub points: u32,
    /// Whether it was ever cleared.
    pub cleared: bool,
    /// The AI client that made it, if one did.
    pub maker: Option<String>,
}

/// What is counted over all games.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counts {
    /// The games that ended.
    pub games: u32,
    /// The bricks that balls broke.
    pub broken: u64,
    /// The bricks that fell.
    pub fallen: u64,
    /// The most that fell at once.
    pub largest_fall: u32,
    /// The time in which a ball flew, in milliseconds.
    pub played_ms: u64,
}

/// What was played.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    /// The journey, up to this level.
    Journey(u8),
    /// This level alone.
    Level(u8),
    /// A wall of this name.
    Wall(String),
}

/// One of the last games.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Played {
    /// When.
    pub day: Date,
    /// What was chosen.
    pub what: What,
    /// The ball's speed.
    pub speed: Speed,
    /// The points.
    pub points: u32,
    /// Whether everything there was to clear is cleared.
    pub cleared: bool,
    /// Whether it was played with help.
    pub helped: bool,
}

/// What a game that ended brought that is new.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    /// The best before this game: of the journey at its speed, of the level
    /// or of the wall. 0 for none yet.
    pub before: u32,
    /// Whether this game beat it.
    pub best: bool,
}

/// Everything that is kept of the games that ended.
#[derive(Stored, Clone, Debug, PartialEq, Eq)]
#[stored(name = "results", at_most = 512 << 10, yesterday, check = Results::is_sound)]
pub struct Results {
    /// The best games of the journey, 10 of each speed, the best first.
    pub journey: Vec<Best>,
    /// The levels that brought something.
    pub levels: Vec<Level>,
    /// The highest level reached, from which any lower one can be started.
    pub reached: u8,
    /// The person's own walls that were played or that a client made.
    pub walls: Vec<OwnWall>,
    /// The counts of games without help.
    pub unaided: Counts,
    /// The counts of games with help.
    pub helped: Counts,
    /// The last games, the newest first.
    pub last: Vec<Played>,
    /// The best scores of the earlier version.
    pub earlier: Vec<Earlier>,
    /// Whether the person is still to be told that those are here.
    pub tells_of_earlier: bool,
}

impl Default for Results {
    fn default() -> Results {
        Results {
            journey: Vec::new(),
            levels: Vec::new(),
            reached: 1,
            walls: Vec::new(),
            unaided: Counts::default(),
            helped: Counts::default(),
            last: Vec::new(),
            earlier: Vec::new(),
            tells_of_earlier: false,
        }
    }
}

impl Results {
    /// The best games of the journey at `speed`, the best first.
    pub fn journey_at(&self, speed: Speed) -> impl Iterator<Item = &Best> {
        self.journey.iter().filter(move |best| best.speed == speed)
    }

    /// What the level of `number` brought, if it brought something.
    #[must_use]
    pub fn level(&self, number: u8) -> Option<&Level> {
        self.levels.iter().find(|level| level.number == number)
    }

    /// What is kept of the person's own wall `id`.
    #[must_use]
    pub fn wall(&self, id: &str) -> Option<&OwnWall> {
        self.walls.iter().find(|wall| wall.id == id)
    }

    /// The same to write to, as the last of all: where there are too many,
    /// the one goes that was played or made longest ago.
    fn wall_mut(&mut self, id: &str) -> &mut OwnWall {
        let at = self.walls.iter().position(|wall| wall.id == id);
        let wall = at.map(|at| self.walls.remove(at));
        if self.walls.len() >= shelf::MOST {
            self.walls.remove(0);
        }
        self.walls
            .push(wall.unwrap_or_else(|| OwnWall { id: id.to_owned(), ..OwnWall::default() }));
        let last = self.walls.len() - 1;
        &mut self.walls[last]
    }

    /// Takes note of the AI client that made the wall `id`.
    pub fn made_by(&mut self, id: &str, maker: Option<String>) {
        if maker.is_some() || self.wall(id).is_some() {
            // 40 letters can have 2,560 bytes, of which 500 walls would make
            // a file that is not written any more.
            let maker = maker.map(|mut name| {
                name.truncate(name.floor_char_boundary(MAKER_BYTES));
                name
            });
            self.wall_mut(id).maker = maker;
        }
    }

    /// The best points for `choice` so far, of the wall `id` if it is one of
    /// the person's own; 0 for none yet.
    #[must_use]
    pub fn best(&self, choice: &Choice, id: Option<&str>) -> u32 {
        match choice {
            Choice::Journey { speed, .. } => {
                self.journey_at(*speed).next().map_or(0, |best| best.points)
            }
            Choice::Level { number, .. } => self.level(*number).map_or(0, |level| level.points),
            Choice::Wall { .. } => id.and_then(|id| self.wall(id)).map_or(0, |wall| wall.points),
        }
    }

    /// Takes note that the level of a game that is `seen` was cleared, so
    /// that the next can be started even if the game is never finished.
    pub fn level_cleared(&mut self, seen: &Seen) {
        let Some(number) = seen.level.filter(|number| (1..=levels::COUNT).contains(number)) else {
            return;
        };
        self.reached = self.reached.max(number.saturating_add(1).min(levels::COUNT));
        let new = Level { number, points: 0, fall: 0 };
        let at = self.levels.iter().position(|level| level.number == number);
        let at = at.unwrap_or_else(|| {
            self.levels.push(new);
            self.levels.len() - 1
        });
        if !seen.helped {
            let level = &mut self.levels[at];
            level.points = level.points.max(seen.score_here);
            level.fall = level.fall.max(seen.largest_fall);
        }
    }

    /// Takes a game that ended on `day` and was chosen as `choice`, with the
    /// wall `id` if it is one of the person's own.
    pub fn record(
        &mut self,
        seen: &Seen,
        choice: &Choice,
        id: Option<&str>,
        day: Date,
    ) -> Recorded {
        self.count(seen);
        let before = self.best(choice, id);
        let cleared =
            matches!(seen.status, Status::Over(Ending::WallCleared | Ending::JourneyDone));
        let level = seen.level.unwrap_or(1);
        let what = match choice {
            Choice::Journey { .. } => What::Journey(level),
            Choice::Level { number, .. } => What::Level(*number),
            Choice::Wall { wall, .. } => What::Wall(wall.name().to_owned()),
        };
        let (points, speed) = (seen.score, choice.speed());
        self.last.insert(0, Played { day, what, speed, points, cleared, helped: seen.helped });
        self.last.truncate(LAST_MOST);
        if cleared {
            self.level_cleared(seen);
        }
        if let Some(number) = seen.level {
            self.reached = self.reached.max(number.min(levels::COUNT));
        }
        let best = !seen.helped && points > before;
        match (choice, id) {
            (Choice::Journey { .. }, _) if !seen.helped && points > 0 => {
                self.enter(Best { speed, points, level, day });
            }
            (Choice::Wall { .. }, Some(id)) => {
                let wall = self.wall_mut(id);
                wall.cleared |= cleared;
                if best {
                    wall.points = points;
                }
            }
            _ => {}
        }
        // A level counts by what it brought when it was cleared.
        let best = best && (cleared || !matches!(choice, Choice::Level { .. }));
        Recorded { before, best }
    }

    fn count(&mut self, seen: &Seen) {
        let counts = if seen.helped { &mut self.helped } else { &mut self.unaided };
        counts.games = counts.games.saturating_add(1);
        counts.broken = counts.broken.saturating_add(u64::from(seen.broken));
        counts.fallen = counts.fallen.saturating_add(u64::from(seen.fallen));
        counts.largest_fall = counts.largest_fall.max(seen.largest_fall);
        counts.played_ms = counts.played_ms.saturating_add(seen.played_ms);
    }

    /// Puts `new` into the best list of its speed.
    fn enter(&mut self, new: Best) {
        // Of equal scores the earlier stays ahead.
        let at = self.journey.partition_point(|best| best.points >= new.points);
        self.journey.insert(at, new);
        let last = self.journey.iter().enumerate().filter(|(_, best)| best.speed == new.speed);
        if let Some((beyond, _)) = last.skip(BEST_MOST).last() {
            self.journey.remove(beyond);
        }
    }

    /// Whether the lists are within their bounds and hold what games bring:
    /// the file may have been edited.
    fn is_sound(&self) -> bool {
        let is_level = |number: u8| (1..=levels::COUNT).contains(&number);
        let is_name = |name: &str| (1..=NAME_BYTES).contains(&name.len());
        let level_once = |(at, level): (usize, &Level)| {
            is_level(level.number)
                && self.levels[..at].iter().all(|other| other.number != level.number)
        };
        let is_played = |played: &Played| match &played.what {
            What::Journey(level) | What::Level(level) => is_level(*level),
            What::Wall(name) => is_name(name),
        };
        is_level(self.reached)
            && self.journey.len() <= 3 * BEST_MOST
            && self.journey.is_sorted_by(|one, next| one.points >= next.points)
            && self.journey.iter().all(|best| is_level(best.level))
            && self.levels.iter().enumerate().all(level_once)
            && self.walls.len() <= shelf::MOST
            && self
                .walls
                .iter()
                .all(|wall| shelf::is_id(&wall.id) && wall.maker.as_deref().is_none_or(is_name))
            && self.last.len() <= LAST_MOST
            && self.last.iter().all(is_played)
            && self.earlier.len() <= 3
    }
}
