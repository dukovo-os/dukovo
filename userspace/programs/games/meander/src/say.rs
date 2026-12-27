// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From what is [`Seen`] to words: where the berry is, what is ahead, how a
//! game ended, and how it stands. The window hands the [`Text`] to DukUI, and
//! the terminal prints it as [`sentences`]. The messages are in
//! `i18n/en-US/main.ftl`.

use dukui::i18n::Translations;
use dukui::stored::SetAside;
use dukui::{Text, t};

use crate::kept::Results;
use crate::preferences::Preferences;
use crate::rules::seen::{self, Seen};
use crate::rules::{Cell, Crash, Direction, Ending, Hit, MOVES_KEPT, Player, Status, Tile, Way};

/// The sentences, one after another, as they read in a terminal.
#[must_use]
pub fn sentences(words: &Translations, texts: &[Text]) -> String {
    texts.iter().map(|text| words.format_plain(text)).collect::<Vec<_>>().join(" ")
}

/// How far `to` is from `from` along one side of `size` cells: the shorter
/// way round where the sides lead round.
fn offset(from: u8, to: u8, size: u8, wraps: bool) -> i16 {
    let (straight, size) = (i16::from(to) - i16::from(from), i16::from(size));
    if wraps && straight.abs() * 2 > size { straight - straight.signum() * size } else { straight }
}

/// Where `cell` is from Leaf's head, such as "9 to the right, 4 up".
fn place(seen: &Seen, cell: Cell) -> Text {
    let head = seen.snakes[0].parts[0].cell;
    let across = offset(head.x, cell.x, seen.columns, seen.wraps);
    let along = offset(head.y, cell.y, seen.rows, seen.wraps);
    let count = |offset: i16| offset.unsigned_abs();
    let across_words = match across {
        0 => None,
        1.. => Some(t!("say-right", count = count(across))),
        _ => Some(t!("say-left", count = count(across))),
    };
    let along_words = match along {
        0 => None,
        1.. => Some(t!("say-down", count = count(along))),
        _ => Some(t!("say-up", count = count(along))),
    };
    match (across_words, along_words) {
        (Some(across), Some(along)) => t!("say-both-ways", across = across, along = along),
        (Some(words), None) | (None, Some(words)) => words,
        // Nothing lies on the head's own cell for longer than a move.
        (None, None) => t!("say-right", count = 0),
    }
}

/// Where the berry is, if one lies.
#[must_use]
pub fn berry(seen: &Seen) -> Option<Text> {
    seen.berry.map(|cell| t!("say-berry", place = place(seen, cell)))
}

/// Where the golden berry is, if one lies.
#[must_use]
pub fn golden(seen: &Seen) -> Option<Text> {
    seen.golden.map(|golden| t!("say-golden", place = place(seen, golden.cell)))
}

/// Where the berries are and what is ahead, for whoever can't see it.
#[must_use]
pub fn places(seen: &Seen) -> Vec<Text> {
    [berry(seen), golden(seen), ahead(seen)].into_iter().flatten().collect()
}

/// The next cell from `from` in `way`, or none beyond a wall.
fn next(seen: &Seen, from: Cell, way: Direction) -> Option<Cell> {
    let step = |at: u8, by: i16, size: u8| {
        let to = i16::from(at) + by;
        let to = if seen.wraps { to.rem_euclid(i16::from(size)) } else { to };
        u8::try_from(to).ok().filter(|&to| to < size)
    };
    Some(match way {
        Direction::Up => Cell { y: step(from.y, -1, seen.rows)?, ..from },
        Direction::Down => Cell { y: step(from.y, 1, seen.rows)?, ..from },
        Direction::Left => Cell { x: step(from.x, -1, seen.columns)?, ..from },
        Direction::Right => Cell { x: step(from.x, 1, seen.columns)?, ..from },
    })
}

/// What stops Leaf's head at `cell`, `moves` moves from now, going `way`.
fn stops(seen: &Seen, cell: Cell, way: Direction, moves: usize) -> Option<&'static str> {
    let index = usize::from(cell.y) * usize::from(seen.columns) + usize::from(cell.x);
    let Some(tile) = seen.tiles[index] else { return Some("dark") };
    let thing = match tile {
        Tile::Hedge => Some("hedge"),
        Tile::Stone => Some("stone"),
        Tile::Water => Some("water"),
        Tile::Lamp => Some("lamp"),
        Tile::Gate(_) => (!seen.gates.contains(&(cell, 0))).then_some("gate"),
        Tile::Turnstile(only) => (only != way).then_some("turnstile"),
        Tile::Ground | Tile::Bridge(_) => None,
    };
    if thing.is_some() {
        return thing;
    }
    let under = tile.under(way);
    seen.snakes.iter().find_map(|snake| {
        // A part has moved on once the snake went as far as the part is
        // from the tail's end.
        let stays = |(at, part): (usize, &seen::Part)| {
            snake.parts.len() - at > moves && part.cell == cell && part.under == under
        };
        let own = snake.player == Player::Leaf;
        snake.parts.iter().enumerate().any(stays).then_some(if own { "itself" } else { "other" })
    })
}

/// What lies straight ahead of Leaf's head, while a game goes on.
#[must_use]
pub fn ahead(seen: &Seen) -> Option<Text> {
    if !matches!(seen.status, Status::Waiting | Status::Playing) {
        return None;
    }
    let head = seen.snakes[0].parts[0];
    let mut at = head.cell;
    for moves in 1..=usize::from(seen.columns.max(seen.rows)) {
        let thing = match next(seen, at, head.heading) {
            Some(cell) => {
                at = cell;
                stops(seen, cell, head.heading, moves)
            }
            None => Some("wall"),
        };
        if let Some(thing) = thing {
            let thing = thing.to_owned();
            return Some(match moves - 1 {
                0 => t!("say-next", thing = thing),
                free => t!("say-ahead", thing = thing, free = free),
            });
        }
    }
    Some(t!("say-ahead-open"))
}

/// What the snake ran into.
#[must_use]
pub fn hit(hit: Hit) -> Text {
    match hit {
        Hit::Edge => t!("say-hit-edge"),
        Hit::Hedge => t!("say-hit-hedge"),
        Hit::Stone => t!("say-hit-stone"),
        Hit::Water => t!("say-hit-water"),
        Hit::Gate => t!("say-hit-gate"),
        Hit::Turnstile => t!("say-hit-turnstile"),
        Hit::Lamp => t!("say-hit-lamp"),
        Hit::Itself => t!("say-hit-itself"),
        Hit::Other => t!("say-hit-other"),
    }
}

/// What the snake could have done.
fn way(way: Way) -> Text {
    match way {
        Way::Free(Direction::Up) => t!("say-free-up"),
        Way::Free(Direction::Down) => t!("say-free-down"),
        Way::Free(Direction::Left) => t!("say-free-left"),
        Way::Free(Direction::Right) => t!("say-free-right"),
        Way::Shut(Some(moves)) => t!("say-no-way", moves = moves),
        Way::Shut(None) => t!("say-no-way-long", moves = MOVES_KEPT),
    }
}

/// The line that says how a game or a round ended, if it has.
#[must_use]
pub fn end_line(seen: &Seen) -> Option<Text> {
    Some(match seen.status {
        Status::Over(Ending::Crashed(Crash { hit: what, way: could })) => {
            t!("say-two-sentences", first = hit(what), second = way(could))
        }
        Status::Over(Ending::Filled) => t!("say-filled"),
        Status::Over(Ending::AllMazes) => t!("say-all-mazes"),
        Status::Over(Ending::Won(Player::Leaf)) => t!("say-won-leaf"),
        Status::Over(Ending::Won(Player::River)) => t!("say-won-river"),
        Status::RoundOver(Some(Player::Leaf)) => t!("say-round-leaf"),
        Status::RoundOver(Some(Player::River)) => t!("say-round-river"),
        Status::RoundOver(None) => t!("say-round-none"),
        Status::Waiting | Status::Playing | Status::Cleared => return None,
    })
}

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

/// How the game stands, sentence by sentence, as an AI client and a person
/// who asks hear it. It says nothing that [`Seen`] does not hold.
#[must_use]
pub fn status(seen: &Seen) -> Vec<Text> {
    let mut said = standing(seen);
    if matches!(seen.status, Status::Waiting | Status::Playing) {
        said.extend(places(seen));
    }
    said
}

/// The same without the places, which are others with every move.
#[must_use]
pub fn standing(seen: &Seen) -> Vec<Text> {
    let mut said = Vec::new();
    said.extend(match seen.status {
        Status::Waiting => Some(t!("say-waiting")),
        Status::Playing => Some(t!("say-playing")),
        Status::Cleared => Some(t!("say-cleared")),
        Status::RoundOver(_) | Status::Over(_) => end_line(seen),
    });
    if let [leaf, river] = &seen.snakes[..] {
        said.push(t!(
            "say-two",
            leaf = leaf.eaten,
            river = river.eaten,
            wanted = seen.wanted.unwrap_or_default(),
            leaf_rounds = leaf.rounds,
            river_rounds = river.rounds
        ));
    } else {
        let length = seen.snakes[0].parts.len();
        said.push(t!("say-score", score = seen.score, length = length));
        if let Some(maze) = seen.maze {
            said.push(t!("say-maze", maze = maze.number, tries = maze.tries));
        }
        if let Some(wanted) = seen.wanted {
            said.push(t!("say-eaten", eaten = seen.snakes[0].eaten, wanted = wanted));
        }
    }
    if seen.helped {
        said.push(t!("say-helped"));
    }
    said
}

#[cfg(test)]
mod tests;
