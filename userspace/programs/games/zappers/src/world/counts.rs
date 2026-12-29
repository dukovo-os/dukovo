// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands on the strip and beside the field, and so what the loop tells
//! the component when it changes: at most once in a frame, and nothing that
//! changes in every one.

use crate::rules::seen::{Brought, Seen};
use crate::rules::{Boss, Power, Status};

/// A power that runs out. Its bar runs by itself, so the loop tells only
/// where it began.
#[derive(Clone, Copy, Debug, Eq)]
pub(crate) struct Runs {
    pub(crate) power: Power,
    /// The steps that were left when it began, or when the game was taken
    /// up, of `of`.
    pub(crate) left: u16,
    pub(crate) of: u16,
    /// How often it began.
    pub(crate) again: u32,
    /// The steps left as the loop saw them last, which nothing shows.
    last: u16,
}

/// A boss: the hits each part still takes, and those it took at first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fight {
    pub(crate) boss: Boss,
    pub(crate) parts: Vec<(u16, u16)>,
}

/// A game as the strip and the sides show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) status: Status,
    /// Whether the world moves, so that the bars do.
    pub(crate) goes: bool,
    pub(crate) stage: u8,
    pub(crate) name: &'static str,
    pub(crate) round: u32,
    /// Whether the stage's card shows.
    pub(crate) opening: bool,
    pub(crate) score: u32,
    /// The ships there are, the one that flies among them.
    pub(crate) ships: u8,
    pub(crate) zap: u8,
    pub(crate) zap_full: u8,
    pub(crate) powers: Vec<Runs>,
    pub(crate) shield: bool,
    /// For each place of the figure whether it is lit.
    pub(crate) lit: Vec<bool>,
    pub(crate) boss: Option<Fight>,
    pub(crate) brought: Option<Brought>,
    pub(crate) helped: bool,
}

impl PartialEq for Runs {
    fn eq(&self, other: &Runs) -> bool {
        (self.power, self.left, self.of, self.again)
            == (other.power, other.left, other.of, other.again)
    }
}

impl Counts {
    /// Those of `seen`, after `before`.
    pub(crate) fn of(seen: &Seen, goes: bool, before: Option<&Counts>) -> Counts {
        let powers = seen.powers.iter().map(|own| {
            let last = own.left;
            let mut known = before.iter().flat_map(|before| &before.powers);
            match known.find(|known| known.power == own.power) {
                Some(known) if own.left <= known.last => Runs { last, ..*known },
                known => Runs {
                    power: own.power,
                    left: own.left,
                    of: own.of,
                    again: known.map_or(0, |known| known.again + 1),
                    last,
                },
            }
        });
        let fight = |boss: &crate::rules::seen::SeenBoss| Fight {
            boss: boss.boss,
            parts: boss.parts.iter().map(|part| (part.left, part.of)).collect(),
        };
        Counts {
            status: seen.status,
            goes: goes && seen.status == Status::Playing,
            stage: seen.stage,
            name: seen.name,
            round: seen.round,
            opening: seen.opening,
            score: seen.score,
            ships: seen.ships,
            zap: seen.zap,
            zap_full: seen.zap_full,
            powers: powers.collect(),
            shield: seen.ship.is_some_and(|ship| ship.shield),
            lit: seen.stars.iter().map(|star| star.lit).collect(),
            boss: seen.boss.as_ref().map(fight),
            brought: seen.brought,
            helped: seen.helped,
        }
    }
}
