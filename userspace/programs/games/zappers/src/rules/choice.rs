// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person chooses before a game, and how hard the drones press,
//! which follows from it, from the stage and from the round.

use dukui::CommandArg;
use serde::{Deserialize, Serialize};

use super::STEPS;
use super::place::Place;
use crate::stages;

/// The last round that is harder than the one before it.
const HARDEST_ROUND: u32 = 4;

/// How hard the drones press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum Speed {
    /// For a first game or slower hands.
    Relaxed,
    /// As it is meant.
    Normal,
    /// For practiced players.
    Fast,
}

impl Speed {
    /// How far a drone's shot goes in a second, in units.
    fn shots(self) -> i32 {
        match self {
            Speed::Relaxed => 200,
            Speed::Normal => 260,
            Speed::Fast => 320,
        }
    }

    /// The time between dives at the first stage and at the last, in tenths
    /// of a second.
    fn between_dives(self) -> (u32, u32) {
        match self {
            Speed::Relaxed => (34, 18),
            Speed::Normal => (24, 12),
            Speed::Fast => (18, 9),
        }
    }

    /// The most drones that dive at once.
    pub(crate) fn most_divers(self) -> u32 {
        match self {
            Speed::Relaxed => 3,
            Speed::Normal => 4,
            Speed::Fast => 5,
        }
    }
}

/// A way to play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    /// Stage after stage from this one on, and after the last the rounds of
    /// Endless.
    Stages {
        /// From 1 to [`stages::COUNT`].
        from: u8,
        /// How hard the drones press.
        speed: Speed,
    },
    /// One stage alone.
    One {
        /// From 1 to [`stages::COUNT`].
        stage: u8,
        /// How hard the drones press.
        speed: Speed,
    },
    /// The stages over and over, a step harder with each round.
    Endless {
        /// How hard the drones press.
        speed: Speed,
    },
}

impl Choice {
    /// How hard the drones press.
    #[must_use]
    pub fn speed(self) -> Speed {
        match self {
            Choice::Stages { speed, .. }
            | Choice::One { speed, .. }
            | Choice::Endless { speed } => speed,
        }
    }

    /// The first stage and its round: those of Endless come after the first.
    pub(crate) fn begins(self) -> (u8, u32) {
        match self {
            Choice::Stages { from, .. } => (from, 1),
            Choice::One { stage, .. } => (stage, 1),
            Choice::Endless { .. } => (1, 2),
        }
    }
}

/// How hard a stage presses.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Press {
    pub(crate) speed: Speed,
    pub(crate) stage: u8,
    /// How many steps harder than the first round, 0 to 3.
    pub(crate) harder: u32,
}

impl Press {
    pub(crate) fn new(speed: Speed, stage: u8, round: u32) -> Press {
        Press { speed, stage, harder: round.min(HARDEST_ROUND).saturating_sub(1) }
    }

    /// What goes `units` a second at Normal, as it goes in a step now. What
    /// drones and bosses do is as much faster or slower as their shots are.
    pub(crate) fn pace(self, units: i32) -> i32 {
        let percent = i64::from(100 + 8 * self.harder);
        let much = i64::from(units * Place::UNIT) * i64::from(self.speed.shots()) * percent;
        // Slower than a thousand units a second, so a small number again.
        (much / (i64::from(Speed::Normal.shots()) * 100 * i64::from(STEPS))) as i32
    }

    /// How far a shot goes in a step.
    pub(crate) fn shots(self) -> i32 {
        self.pace(Speed::Normal.shots())
    }

    /// The steps from one dive to the next with `left` of `all` drones there:
    /// the fewer they are, the sooner.
    pub(crate) fn between_dives(self, left: usize, all: usize) -> u32 {
        let (first, last) = self.speed.between_dives();
        let stages = u32::from(stages::COUNT) - 1;
        let steps = first * STEPS / 10
            - (first - last) * (u32::from(self.stage) - 1) * STEPS / (10 * stages);
        let here = 40 + 60 * left as u32 / (all as u32).max(1);
        self.pause(steps) * here / 100
    }

    /// `steps` of waiting, shorter with each round.
    fn pause(self, steps: u32) -> u32 {
        steps * (100 - 10 * self.harder) / 100
    }

    /// How many drones may dive at once: one at first, and all that the speed
    /// allows about halfway through the stages.
    pub(crate) fn divers(self) -> u32 {
        let most = self.speed.most_divers();
        if self.harder > 0 { most } else { most.min(1 + u32::from(self.stage) * most / 13) }
    }

    /// The steps between a boss's attacks that come `tenths` of a second
    /// apart at Normal. The speeds differ as the times between dives do.
    pub(crate) fn between_attacks(self, tenths: u32) -> u32 {
        let (of, normal) = (self.speed.between_dives().1, Speed::Normal.between_dives().1);
        self.pause(tenths * STEPS * of / (10 * normal))
    }

    /// The hits a boss's part takes that takes `hits` in the first round.
    pub(crate) fn strength(self, hits: u32) -> u16 {
        // At most 45 of them, and three quarters more.
        (hits + hits * self.harder / 4) as u16
    }
}
