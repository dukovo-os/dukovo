// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The results: the sky of figures that joined up, best lists, counts and
//! the last games. A game played with help is counted apart and never enters
//! a best list, and it puts no figure in the sky in gold.

use dukui::prelude::*;
use dukui::time::Date;
use serde::{Deserialize, Serialize};

use crate::rules::seen::Seen;
use crate::rules::{Choice, Speed};
use crate::stages;

/// The entries of a best list.
const BEST_MOST: usize = 10;
/// The last games that are kept.
const LAST_MOST: usize = 20;
/// The best lists: two ways through the sky at three speeds.
const LISTS_MOST: usize = 6;
/// The stages from one boss to the next.
const BOSS_EVERY: u8 = 5;

/// The ways through the sky that have a best list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Way {
    /// The twenty stages, one after another.
    Stages,
    /// The stages again, harder each round.
    Endless,
}

/// A score in a best list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Best {
    /// The points.
    pub points: u32,
    /// The stage at which the game ended.
    pub stage: u8,
    /// Its round, from 1.
    pub round: u32,
    /// The day.
    pub day: Date,
}

/// The best list of a way at a speed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// The way.
    pub way: Way,
    /// The speed.
    pub speed: Speed,
    /// The best first.
    pub best: Vec<Best>,
}

/// A figure that joined up in the person's sky.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Figure {
    /// Its stage.
    pub stage: u8,
    /// Whether it was ever cleared without a ship lost and without help.
    pub gold: bool,
    /// The best points of the stage played by itself, without help.
    pub best: u32,
}

/// What is counted over all games.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// The games that ended.
    pub games: u32,
    /// The stages cleared.
    pub stages: u32,
    /// The time played, in milliseconds.
    pub played_ms: u64,
}

/// One of the last games.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Played {
    /// When.
    pub day: Date,
    /// What was chosen.
    pub choice: Choice,
    /// The points.
    pub points: u32,
    /// The stage at which it ended, and its round.
    pub stage: u8,
    /// The round, from 1.
    pub round: u32,
    /// Whether it was played with help.
    pub helped: bool,
}

/// What a game that ended brought that is new.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    /// The best before this game, for the same choice; 0 for none yet.
    pub before: u32,
    /// Whether this game beat it.
    pub best: bool,
    /// The place the game took in its best list, from 1.
    pub place: Option<usize>,
}

/// Everything that is kept of the games that ended.
#[derive(Stored, Clone, Debug, PartialEq, Eq)]
#[stored(name = "results", at_most = 256 << 10, yesterday, check = Results::is_sound)]
pub struct Results {
    /// The best lists that have an entry.
    pub lists: Vec<List>,
    /// The figures in the sky, by their stages.
    pub sky: Vec<Figure>,
    /// The highest stage reached; any up to it can be played by itself.
    pub reached: u8,
    /// The counts of games without help.
    pub unaided: Counts,
    /// The counts of games with help.
    pub helped: Counts,
    /// The last games, the newest first.
    pub last: Vec<Played>,
    /// The best of the earlier version at each speed that has one.
    pub earlier: Vec<(Speed, u32)>,
}

impl Default for Results {
    fn default() -> Results {
        Results {
            lists: Vec::new(),
            sky: Vec::new(),
            reached: 1,
            unaided: Counts::default(),
            helped: Counts::default(),
            last: Vec::new(),
            earlier: Vec::new(),
        }
    }
}

impl Results {
    /// The best list of `way` at `speed`, the best first.
    #[must_use]
    pub fn best_list(&self, way: Way, speed: Speed) -> &[Best] {
        let of = |list: &&List| (list.way, list.speed) == (way, speed);
        self.lists.iter().find(of).map_or(&[], |list| &list.best)
    }

    /// The figure of `stage`, if it joined up.
    #[must_use]
    pub fn figure(&self, stage: u8) -> Option<&Figure> {
        self.sky.iter().find(|figure| figure.stage == stage)
    }

    /// The figures that stand in the sky in gold.
    #[must_use]
    pub fn gold(&self) -> usize {
        self.sky.iter().filter(|figure| figure.gold).count()
    }

    /// Whether the way through the sky was gone to its end, after which
    /// Endless begins.
    #[must_use]
    pub fn has_endless(&self) -> bool {
        self.figure(stages::COUNT).is_some()
    }

    /// The stage from which the way goes on: the one after the last boss
    /// beaten.
    #[must_use]
    pub fn goes_on_from(&self) -> u8 {
        let bosses = (1..=stages::COUNT / BOSS_EVERY).map(|number| number * BOSS_EVERY);
        let beaten = bosses.filter(|stage| *stage < self.reached).max();
        beaten.map_or(1, |stage| stage + 1)
    }

    /// The best points for `choice` so far, 0 for none yet.
    #[must_use]
    pub fn best(&self, choice: Choice) -> u32 {
        let first = |way, speed| self.best_list(way, speed).first().map_or(0, |best| best.points);
        match choice {
            Choice::Stages { speed, .. } => first(Way::Stages, speed),
            Choice::Endless { speed } => first(Way::Endless, speed),
            Choice::One { stage, .. } => self.figure(stage).map_or(0, |figure| figure.best),
        }
    }

    /// The best points for `choice` while a game of it stands as `points`:
    /// its own if they are more, unless it had help, which no best list
    /// takes.
    #[must_use]
    pub fn best_with(&self, choice: Choice, points: u32, helped: bool) -> u32 {
        self.best(choice).max(if helped { 0 } else { points })
    }

    /// Puts the figure of the stage that `seen` has cleared in the sky, so
    /// that it stands there even if the game is never finished.
    pub fn stage_cleared(&mut self, seen: &Seen) {
        let Some(brought) = seen.brought else { return };
        let stage = seen.stage;
        if !(1..=stages::COUNT).contains(&stage) {
            return;
        }
        let counts = if seen.helped { &mut self.helped } else { &mut self.unaided };
        counts.stages = counts.stages.saturating_add(1);
        self.reached = self.reached.max((stage + 1).min(stages::COUNT));
        let gold = brought.none_lost > 0 && !seen.helped;
        let at = self.sky.partition_point(|figure| figure.stage < stage);
        match self.sky.get_mut(at).filter(|figure| figure.stage == stage) {
            Some(figure) => figure.gold |= gold,
            None => self.sky.insert(at, Figure { stage, gold, best: 0 }),
        }
    }

    /// Takes a game that ended on `day` and was chosen as `choice`. The
    /// stage it may have ended with is taken by [`Results::stage_cleared`].
    pub fn record(&mut self, seen: &Seen, choice: Choice, day: Date) -> Recorded {
        let Seen { score: points, stage, round, helped, .. } = *seen;
        self.reached = self.reached.max(stage.min(stages::COUNT));
        let counts = if helped { &mut self.helped } else { &mut self.unaided };
        counts.games = counts.games.saturating_add(1);
        counts.played_ms = counts.played_ms.saturating_add(seen.played_ms);
        self.last.insert(0, Played { day, choice, points, stage, round, helped });
        self.last.truncate(LAST_MOST);
        let score = Best { points, stage, round, day };
        let before = self.best(choice);
        // A stage alone is won only by its end.
        let is_won = !matches!(choice, Choice::One { .. }) || seen.brought.is_some();
        if helped || points == 0 || !is_won {
            return Recorded { before, ..Recorded::default() };
        }
        let place = match choice {
            Choice::Stages { speed, .. } => self.enter(Way::Stages, speed, score),
            Choice::Endless { speed } => self.enter(Way::Endless, speed, score),
            Choice::One { stage, .. } => {
                // Only a stage that was cleared has points of its own.
                let Some(figure) = self.sky.iter_mut().find(|figure| figure.stage == stage) else {
                    return Recorded { before, ..Recorded::default() };
                };
                figure.best = figure.best.max(points);
                None
            }
        };
        Recorded { before, best: points > before, place }
    }

    /// Enters `score` in the best list of `way` at `speed`, and answers which
    /// place it took.
    fn enter(&mut self, way: Way, speed: Speed, score: Best) -> Option<usize> {
        let of = |list: &List| (list.way, list.speed) == (way, speed);
        let at = self.lists.iter().position(of).unwrap_or_else(|| {
            self.lists.push(List { way, speed, best: Vec::new() });
            self.lists.len() - 1
        });
        let list = &mut self.lists[at].best;
        // Of equal scores the earlier stays ahead.
        let place = list.partition_point(|best| best.points >= score.points);
        list.insert(place, score);
        list.truncate(BEST_MOST);
        (place < BEST_MOST).then_some(place + 1)
    }

    /// Whether the lists are within their bounds and hold what games bring:
    /// the file may have been edited.
    fn is_sound(&self) -> bool {
        let is_stage = |number: u8| (1..=stages::COUNT).contains(&number);
        let best_is_one = |best: &Best| is_stage(best.stage) && best.round > 0;
        let can_be_chosen = |played: &Played| {
            is_stage(played.stage)
                && played.round > 0
                && match played.choice {
                    Choice::Stages { from, .. } => is_stage(from),
                    Choice::One { stage, .. } => is_stage(stage),
                    Choice::Endless { .. } => true,
                }
        };
        is_stage(self.reached)
            && self.lists.len() <= LISTS_MOST
            && self.lists.iter().all(|list| list.best.len() <= BEST_MOST)
            && self.lists.iter().flat_map(|list| &list.best).all(best_is_one)
            && self.sky.iter().all(|figure| is_stage(figure.stage))
            && self.sky.is_sorted_by(|one, next| one.stage < next.stage)
            && self.last.len() <= LAST_MOST
            && self.last.iter().all(can_be_chosen)
            && self.earlier.len() <= 3
    }
}
