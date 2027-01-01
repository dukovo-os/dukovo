// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game in the field, as the window knows it.
//!
//! While a ball flies the loop has the game, and the window hears only what
//! counts of it ([`Played::seen`]). The whole of it ([`Played::game`]) is as
//! the loop gave it last.

use std::sync::Arc;

use super::book::Kept;
use crate::rules::seen::Seen;
use crate::rules::{Game, Status};

/// The game in the field.
#[derive(Clone, Debug)]
pub(super) struct Played {
    /// Another number is another game.
    pub(super) number: u64,
    /// The game as the loop last gave it, and the person's own wall it is
    /// played with.
    pub(super) kept: Kept,
    /// The newest that was heard of it.
    pub(super) seen: Arc<Seen>,
    /// Whether a ball flies.
    pub(super) moves: bool,
    pub(super) paused: bool,
    /// Whether its wall or the game ended only now, so that a key was meant
    /// for the ball.
    pub(super) just_ended: bool,
    /// Whether it tries a wall that is being built: it is neither kept nor
    /// counted.
    pub(super) is_trial: bool,
}

impl Played {
    /// The game of `number`, whose ball the person sends.
    pub(super) fn new(number: u64, kept: Kept) -> Played {
        let seen = Arc::new(kept.game.seen());
        Played {
            number,
            kept,
            seen,
            moves: false,
            paused: false,
            just_ended: false,
            is_trial: false,
        }
    }

    /// Whether the wall can still be played.
    pub(super) fn is_on(&self) -> bool {
        matches!(self.seen.status, Status::Waiting | Status::Playing)
    }

    /// Whether the game is over for good.
    pub(super) fn is_over(&self) -> bool {
        matches!(self.seen.status, Status::Over(_))
    }

    /// Whether a plate lies over the field and says what comes next.
    pub(super) fn is_covered(&self) -> bool {
        self.paused || !self.is_on()
    }

    /// Whether it ever began, and so is worth going on with.
    pub(super) fn has_begun(&self) -> bool {
        self.seen.played_ms > 0
    }

    /// Takes the whole game as the loop has it.
    pub(super) fn take(&mut self, game: Arc<Game>) {
        self.seen = Arc::new(game.seen());
        self.kept.game = game;
    }
}
