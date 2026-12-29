// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From what is [`Seen`] to words: how a game stands, how it ended and what
//! just happened, as the screen reader and an AI client hear it. The play
//! itself is told by its numbers, since a ball is faster than any words. The
//! messages are in `i18n/en-US/main.ftl`.

use dukui::Choices;
use dukui::prelude::*;
use dukui::stored::SetAside;

use crate::kept::Results;
use crate::preferences::Preferences;
use crate::rules::seen::Seen;
use crate::rules::{Ending, Status};

/// What a person is told of a damaged file: what could not be read, and
/// what became of it.
#[must_use]
pub fn aside(aside: &SetAside) -> [Text; 2] {
    let what = if aside.holds::<Preferences>() {
        t!("say-aside-preferences")
    } else if aside.holds::<Results>() {
        t!("say-aside-results")
    } else {
        t!("say-aside-game")
    };
    let file = aside.name.as_str();
    let about = if aside.yesterday {
        t!("say-aside-yesterday", file = file)
    } else {
        t!("say-aside-file", file = file)
    };
    [what, about]
}

/// How the game stands, sentence by sentence. It says nothing that [`Seen`]
/// does not hold.
#[must_use]
pub fn status(seen: &Seen) -> Vec<Text> {
    let mut said = vec![match seen.status {
        Status::Waiting => t!("say-waiting"),
        Status::Playing => t!("say-playing"),
        Status::Cleared => t!("say-cleared"),
        Status::Over(ending) => end(ending),
    }];
    said.push(t!("say-score", score = seen.score, lives = seen.lives));
    if matches!(seen.status, Status::Waiting | Status::Playing) {
        said.push(t!("say-left", left = seen.left));
        said.extend(seen.powers.iter().map(|lasts| t!("say-power", power = lasts.power.label())));
    }
    if seen.largest_fall > 0 {
        said.push(t!("say-largest-fall", bricks = seen.largest_fall));
    }
    if seen.helped {
        said.push(t!("say-helped"));
    }
    said
}

/// The line that says how a game ended.
#[must_use]
pub fn end(ending: Ending) -> Text {
    match ending {
        Ending::NoLives => t!("say-no-lives"),
        Ending::WallCleared => t!("say-wall-cleared"),
        Ending::JourneyDone => t!("say-journey-done"),
    }
}

/// What the reader says after the game went from `before` to `seen`: the
/// greatest thing of all that happened, and nothing of a single brick.
#[must_use]
pub fn news(before: &Seen, seen: &Seen, loose: Option<u32>) -> Option<Text> {
    if let Status::Over(ending) = seen.status {
        return Some(end(ending));
    }
    if seen.status == Status::Cleared {
        return Some(t!("say-cleared"));
    }
    if seen.lives < before.lives {
        return Some(t!("say-lost-life", lives = seen.lives));
    }
    if seen.lives > before.lives {
        return Some(t!("say-won-life", lives = seen.lives));
    }
    let is_new = |power| before.powers.iter().all(|lasts| lasts.power != power);
    let power = seen.powers.iter().map(|lasts| lasts.power).find(|&power| is_new(power));
    match (loose, power) {
        (Some(bricks), _) => Some(t!("loose", bricks = bricks)),
        (None, Some(power)) => Some(t!("say-power", power = power.label())),
        (None, None) => None,
    }
}
