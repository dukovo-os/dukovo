// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The results: best lists, today's gardens, counts and the last games. A
//! game played with help is counted apart and never enters a best list.

use dukui::prelude::*;
use dukui::time::Date;
use serde::{Deserialize, Serialize};

use crate::mazes;
use crate::rules::seen::Seen;
use crate::rules::{BoardSize, Choice, Edges, Ending, Speed, Status};

/// The entries of a best list.
const BEST_MOST: usize = 10;
/// The days of today's garden that are kept.
const DAYS_MOST: i64 = 60;
/// The last games that are kept.
const LAST_MOST: usize = 20;
/// The Classic choices: three sizes, two kinds of sides, three speeds.
const LISTS_MOST: usize = 18;

/// A score in a best list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Best {
    /// The points.
    pub points: u32,
    /// The snake's length, and the day, unless the score is from the earlier
    /// version, which kept neither.
    pub when: Option<(u32, Date)>,
}

/// The best list of one Classic choice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// The garden's size.
    pub size: BoardSize,
    /// Its sides.
    pub edges: Edges,
    /// The snake's speed.
    pub speed: Speed,
    /// The best first.
    pub best: Vec<Best>,
}

/// Today's garden of one day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    /// Which day's.
    pub day: Date,
    /// The points of the day's first game, which counts.
    pub first: u32,
    /// Whether the first game had help.
    pub helped: bool,
    /// The best of the later games without help.
    pub best: Option<u32>,
}

impl Day {
    /// The best of the day's games without help, 0 for none.
    #[must_use]
    pub fn best(&self) -> u32 {
        let first = if self.helped { 0 } else { self.first };
        first.max(self.best.unwrap_or(0))
    }
}

/// What is counted over all games.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// The games that ended.
    pub games: u32,
    /// The berries eaten.
    pub berries: u64,
    /// The golden berries eaten.
    pub golden: u64,
    /// The longest snake.
    pub longest: u32,
    /// The time the snakes moved, in milliseconds.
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
    /// The snake's length at the end.
    pub length: u32,
    /// Whether it was played with help.
    pub helped: bool,
}

/// What a game that ended brought that is new.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    /// The best before this game: of the Classic choice, of the mazes at
    /// this speed or of the day. 0 for none yet.
    pub before: u32,
    /// Whether this game beat it.
    pub best: bool,
    /// The place the game took in its Classic best list, from 1.
    pub place: Option<usize>,
}

/// Everything that is kept of the games that ended.
#[derive(Stored, Clone, Debug, PartialEq, Eq)]
#[stored(name = "results", at_most = 256 << 10, yesterday, check = Results::is_sound)]
pub struct Results {
    /// The Classic best lists, of the choices that have one.
    pub classic: Vec<List>,
    /// The best maze points at each speed that has some.
    pub maze_best: Vec<(Speed, u32)>,
    /// The highest maze reached, from which any lower one can be started.
    pub reached: u8,
    /// The mazes cleared, each with whether only with help.
    pub cleared: Vec<(u8, bool)>,
    /// Today's gardens, the oldest first.
    pub days: Vec<Day>,
    /// The counts of games without help.
    pub unaided: Counts,
    /// The counts of games with help.
    pub helped: Counts,
    /// The last games, the newest first.
    pub last: Vec<Played>,
}

impl Default for Results {
    fn default() -> Results {
        Results {
            classic: Vec::new(),
            maze_best: Vec::new(),
            reached: 1,
            cleared: Vec::new(),
            days: Vec::new(),
            unaided: Counts::default(),
            helped: Counts::default(),
            last: Vec::new(),
        }
    }
}

impl Results {
    /// The best list of a Classic choice, the best first.
    #[must_use]
    pub fn classic_best(&self, size: BoardSize, edges: Edges, speed: Speed) -> &[Best] {
        let of = |list: &&List| (list.size, list.edges, list.speed) == (size, edges, speed);
        self.classic.iter().find(of).map_or(&[], |list| &list.best)
    }

    /// The best maze points at `speed`, 0 for none yet.
    #[must_use]
    pub fn maze_best(&self, speed: Speed) -> u32 {
        self.maze_best.iter().find(|best| best.0 == speed).map_or(0, |best| best.1)
    }

    /// Today's garden of `day`, if it was played.
    #[must_use]
    pub fn day(&self, day: Date) -> Option<&Day> {
        self.days.iter().find(|kept| kept.day == day)
    }

    /// The best points for `choice` so far, 0 for none yet and for two.
    #[must_use]
    pub fn best(&self, choice: Choice) -> u32 {
        match choice {
            Choice::Classic { size, edges, speed } => {
                self.classic_best(size, edges, speed).first().map_or(0, |best| best.points)
            }
            Choice::Maze { speed, .. } => self.maze_best(speed),
            Choice::Today { day } => self.day(day).map_or(0, Day::best),
            Choice::Two => 0,
        }
    }

    /// The best points for `choice` while a game of it stands as `seen`: its
    /// own if they are more, unless it had help, which no best list takes.
    #[must_use]
    pub fn best_with(&self, choice: Choice, seen: &Seen) -> u32 {
        let own = if seen.helped { 0 } else { seen.score };
        self.best(choice).max(own)
    }

    /// Takes note that the maze of `number` was cleared, so that the next
    /// can be started even if the game is never finished.
    pub fn maze_cleared(&mut self, number: u8, helped: bool) {
        if !(1..=mazes::COUNT).contains(&number) {
            return;
        }
        self.reached = self.reached.max(number.saturating_add(1).min(mazes::COUNT));
        match self.cleared.iter_mut().find(|cleared| cleared.0 == number) {
            Some(cleared) => cleared.1 &= helped,
            None => self.cleared.push((number, helped)),
        }
    }

    /// Takes a game that ended on `day` and was chosen as `choice`. A game
    /// for two is not kept.
    pub fn record(&mut self, seen: &Seen, choice: Choice, day: Date) -> Recorded {
        if choice == Choice::Two {
            return Recorded::default();
        }
        let points = seen.score;
        let length = seen.snakes.first().map_or(0, |snake| snake.parts.len() as u32);
        let counts = if seen.helped { &mut self.helped } else { &mut self.unaided };
        counts.games = counts.games.saturating_add(1);
        counts.berries = counts.berries.saturating_add(u64::from(seen.berries));
        counts.golden = counts.golden.saturating_add(u64::from(seen.golden_eaten));
        counts.longest = counts.longest.max(length);
        counts.played_ms = counts.played_ms.saturating_add(seen.played_ms);
        self.last.insert(0, Played { day, choice, points, length, helped: seen.helped });
        self.last.truncate(LAST_MOST);
        match choice {
            Choice::Classic { size, edges, speed } => {
                let score = Best { points, when: Some((length, day)) };
                self.record_classic(score, (size, edges, speed), seen.helped)
            }
            Choice::Maze { number, speed } => self.record_maze(seen, number, speed),
            Choice::Today { day } => self.record_day(day, points, seen.helped),
            Choice::Two => Recorded::default(),
        }
    }

    fn record_classic(
        &mut self,
        score: Best,
        (size, edges, speed): (BoardSize, Edges, Speed),
        helped: bool,
    ) -> Recorded {
        let before = self.classic_best(size, edges, speed).first().map_or(0, |best| best.points);
        if helped || score.points == 0 {
            return Recorded { before, ..Recorded::default() };
        }
        let of = |list: &List| (list.size, list.edges, list.speed) == (size, edges, speed);
        let at = self.classic.iter().position(of).unwrap_or_else(|| {
            self.classic.push(List { size, edges, speed, best: Vec::new() });
            self.classic.len() - 1
        });
        let list = &mut self.classic[at].best;
        // Of equal scores the earlier stays ahead.
        let place = list.partition_point(|best| best.points >= score.points);
        list.insert(place, score);
        list.truncate(BEST_MOST);
        Recorded {
            before,
            best: score.points > before,
            place: (place < BEST_MOST).then_some(place + 1),
        }
    }

    fn record_maze(&mut self, seen: &Seen, from: u8, speed: Speed) -> Recorded {
        let at = seen.maze.map_or(from, |maze| maze.number);
        self.reached = self.reached.max(at.min(mazes::COUNT));
        let all = matches!(seen.status, Status::Over(Ending::AllMazes));
        for number in from..at.saturating_add(u8::from(all)) {
            self.maze_cleared(number, seen.helped);
        }
        let before = self.maze_best(speed);
        let best = !seen.helped && seen.score > before;
        if best {
            self.maze_best.retain(|kept| kept.0 != speed);
            self.maze_best.push((speed, seen.score));
        }
        Recorded { before, best, place: None }
    }

    fn record_day(&mut self, day: Date, points: u32, helped: bool) -> Recorded {
        let Some(at) = self.days.iter().position(|kept| kept.day == day) else {
            let at = self.days.partition_point(|kept| kept.day < day);
            self.days.insert(at, Day { day, first: points, helped, best: None });
            if let Some(newest) = self.days.last().map(|kept| kept.day) {
                self.days.retain(|kept| kept.day.days_until(newest) < DAYS_MOST);
            }
            return Recorded::default();
        };
        let kept = &mut self.days[at];
        let before = kept.best();
        let best = !helped && points > before;
        if best {
            kept.best = Some(points);
        }
        Recorded { before, best, place: None }
    }

    /// Whether the lists are within their bounds and hold what games bring:
    /// the file may have been edited.
    fn is_sound(&self) -> bool {
        let is_maze = |number: u8| (1..=mazes::COUNT).contains(&number);
        let cleared_once = |(at, maze): (usize, &(u8, bool))| {
            is_maze(maze.0) && self.cleared[..at].iter().all(|other| other.0 != maze.0)
        };
        let can_be_chosen = |played: &Played| match played.choice {
            Choice::Maze { number, .. } => is_maze(number),
            choice => choice != Choice::Two,
        };
        is_maze(self.reached)
            && self.classic.len() <= LISTS_MOST
            && self.classic.iter().all(|list| list.best.len() <= BEST_MOST)
            && self.maze_best.len() <= 3
            && self.cleared.iter().enumerate().all(cleared_once)
            && self.days.len() <= DAYS_MOST as usize
            && self.days.is_sorted_by(|one, next| one.day < next.day)
            && self.last.len() <= LAST_MOST
            && self.last.iter().all(can_be_chosen)
    }
}
