// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What moves in the garden besides the snakes' way: berries that grow,
//! flowers and gates that open, points that rise, a head that bumps, the
//! dusk. None of it touches a game, and with calm effects each thing is at
//! its end at once.

use std::time::Duration;

use dukui::time::FrameTime;

use super::BUMP;
use crate::draw::{Gate, Golden};
use crate::rules::seen::{Part, Seen};
use crate::rules::{Cell, Event, GLIMPSE, Player, Tile};

/// How long a berry takes to grow, a flower and a gate to open, dusk to
/// fall, and points to rise.
const GROW: Duration = Duration::from_millis(260);
const OPEN: Duration = Duration::from_millis(420);
const DUSK: Duration = Duration::from_millis(500);
const RISE: Duration = Duration::from_millis(900);
/// How much of a move a head has done when it is at the berry in its way.
const AT_BERRY: f64 = 0.55;
/// How long the tongue is out, and how long until it is out again.
const TONGUE_OUT: Duration = Duration::from_millis(900);
const TONGUE: Duration = Duration::from_millis(1500);

/// What is on its way to somewhere.
#[derive(Debug, Default)]
pub(super) struct Motion {
    /// When the first frame showed.
    began: Option<FrameTime>,
    /// The places the tails left with the last move; none for a snake that
    /// grew or that has not moved.
    tails: [Option<Part>; 2],
    /// The berry eaten with the last move, which shows until the head is
    /// there.
    eaten: Option<(Cell, bool)>,
    berry_came: Option<FrameTime>,
    golden_came: Option<FrameTime>,
    flower_opened: Option<FrameTime>,
    /// The gates that opened, by the berries they waited for.
    gates_opened: Option<(u8, FrameTime)>,
    points: Vec<(Cell, u32, FrameTime)>,
    /// Which snake ran into something, and when.
    bumped: Option<(usize, FrameTime)>,
    /// Whether the crash cost a try, after which the snake comes back.
    comes_back: bool,
    night: Night,
}

/// How far a night has fallen.
#[derive(Debug, Default)]
enum Night {
    /// It is day, or was dark from the start.
    #[default]
    Never,
    /// Everything still shows.
    Glimpse,
    /// It falls, or did, from a time on; none before the next frame.
    Falls(Option<FrameTime>),
    /// It was dark at the first frame already.
    Dark,
}

/// What a frame shows of it.
#[derive(Debug, Default)]
pub(super) struct Show {
    pub(super) tails: [Option<Part>; 2],
    /// The eaten berry in place of the next one, and how far that one grew.
    pub(super) berry: Option<(Cell, f64)>,
    pub(super) golden: Option<Golden>,
    pub(super) berry_grown: f64,
    pub(super) golden_grown: f64,
    /// How many of the last flowers don't show yet, and how far the last
    /// that does is open.
    pub(super) shut: usize,
    pub(super) opened: f64,
    /// The snake that ran into something, and how far on it was carried.
    pub(super) bumped: usize,
    pub(super) nudge: f64,
    pub(super) tongue: f64,
    pub(super) dark: f64,
}

/// How much of `long` has gone by at `now` since `from`: 1 for what never
/// began.
fn part(from: Option<FrameTime>, now: FrameTime, long: Duration) -> f64 {
    from.map_or(1.0, |from| ((now - from).as_secs_f64() / long.as_secs_f64()).min(1.0))
}

/// The snake that ran into something, in a move that ended in nothing else.
fn loser(events: &[Event]) -> usize {
    let river = events.contains(&Event::RoundOver(Some(Player::Leaf)));
    if river { Player::River as usize } else { Player::Leaf as usize }
}

/// From 0 to 1 and a little over it on the way.
fn spring(part: f64) -> f64 {
    let left = part - 1.0;
    1.0 + 2.4 * left.powi(3) + 1.4 * left.powi(2)
}

impl Motion {
    /// That of a game that is about to be seen: `glimpse` for a night that
    /// has still to fall.
    pub(super) fn begin(seen: &Seen, glimpse: bool) -> Motion {
        let dark = seen.tiles.iter().any(Option::is_none);
        let night = match (glimpse, dark) {
            (true, _) => Night::Glimpse,
            (false, true) => Night::Dark,
            (false, false) => Night::Never,
        };
        Motion { night, ..Motion::default() }
    }

    /// Notes the time of a first frame.
    pub(super) fn look_at(&mut self, now: FrameTime) {
        self.began.get_or_insert(now);
        if let Night::Falls(from) = &mut self.night {
            from.get_or_insert(now);
        }
    }

    /// Lets the night fall now.
    pub(super) fn darken(&mut self) {
        if matches!(self.night, Night::Glimpse) {
            self.night = Night::Falls(None);
        }
    }

    /// Whether the look at a night maze is over, once.
    pub(super) fn glimpse_over(&mut self, now: FrameTime) -> bool {
        let over = matches!(self.night, Night::Glimpse) && part(self.began, now, GLIMPSE) >= 1.0;
        if over {
            self.night = Night::Falls(Some(now));
        }
        over
    }

    /// Notes the `events` of the move that starts `now` and after which the
    /// game is `after`. Before it the snakes' last parts were `tails`.
    pub(super) fn hear(
        &mut self,
        events: &[Event],
        now: FrameTime,
        tails: [Option<Part>; 2],
        after: &Seen,
    ) {
        // A snake that is held bumps once, not at each move held back.
        let bumped = !events.is_empty() && !events.contains(&Event::Moved);
        for event in events {
            self.hear_one(*event, now, tails, after);
        }
        if bumped {
            self.bumped = Some((loser(events), now));
        }
    }

    fn hear_one(&mut self, event: Event, now: FrameTime, tails: [Option<Part>; 2], after: &Seen) {
        match event {
            Event::Moved => {
                self.tails = tails;
                self.eaten = None;
                self.points.retain(|(.., from)| part(Some(*from), now, RISE) < 1.0);
            }
            Event::Ate { cell, golden, points, .. } => {
                self.eaten = Some((cell, golden));
                // None opens where one stands already.
                if after.flowers.last() == Some(&cell) {
                    self.flower_opened = Some(now);
                }
                if points > 0 {
                    self.points.push((cell, points, now));
                }
            }
            Event::Grew { player, .. } => self.tails[player as usize] = None,
            Event::BerryCame(_) => self.berry_came = Some(now),
            Event::GoldenCame { .. } => self.golden_came = Some(now),
            Event::Opened(after) => self.gates_opened = Some((after, now)),
            Event::LostLife { .. } => self.comes_back = true,
            Event::Held
            | Event::GoldenWent
            | Event::Cleared { .. }
            | Event::RoundOver(_)
            | Event::Ended(_) => {}
        }
    }

    /// Whether the crash that cost a try has been seen, once.
    pub(super) fn crash_seen(&mut self, now: FrameTime) -> bool {
        let seen = self.comes_back && part(self.bumped.map(|(_, at)| at), now, BUMP) >= 1.0;
        self.comes_back &= !seen;
        seen
    }

    /// Whether anything of it still moves.
    pub(super) fn goes_on(&self, now: FrameTime) -> bool {
        let since = |from, long| part(from, now, long) < 1.0;
        since(self.berry_came, GROW)
            || since(self.golden_came, GROW)
            || since(self.flower_opened, OPEN)
            || since(self.gates_opened.map(|(_, at)| at), OPEN)
            || since(self.bumped.map(|(_, at)| at), BUMP)
            || self.points.iter().any(|(.., from)| since(Some(*from), RISE))
            || match self.night {
                Night::Never | Night::Dark => false,
                Night::Glimpse => true,
                Night::Falls(from) => from.is_none() || since(from, DUSK),
            }
    }

    /// What shows `now`, with `done` of the move done.
    pub(super) fn show(&self, seen: &Seen, now: FrameTime, done: f64, calm: bool) -> Show {
        let sprung = |from, long| if calm { 1.0 } else { spring(part(from, now, long)) };
        let before = self.eaten.filter(|_| done < AT_BERRY);
        // A flower opens once the head is past the berry it comes from.
        let shut = before.is_some_and(|(cell, _)| seen.flowers.last() == Some(&cell));
        let night = match self.night {
            Night::Never | Night::Glimpse => 0.0,
            Night::Dark => 1.0,
            Night::Falls(_) if calm => 1.0,
            Night::Falls(from) => part(from.or(Some(now)), now, DUSK),
        };
        let (bumped, nudge) = self.bumped.map_or((0, 0.0), |(snake, at)| {
            // Out and back again.
            let way = part(Some(at), now, BUMP / 3);
            (snake, if calm { 0.0 } else { 0.22 * (way * std::f64::consts::PI).sin() })
        });
        let tongue = self.began.map_or(1.0, |began| {
            let into = (now - began).as_nanos() % TONGUE.as_nanos();
            if calm || into < TONGUE_OUT.as_nanos() { 1.0 } else { 0.0 }
        });
        Show {
            tails: self.tails,
            berry: before.filter(|(_, golden)| !golden).map(|(cell, _)| (cell, 1.0)),
            golden: before.filter(|(_, golden)| *golden).map(|(cell, _)| Golden {
                cell,
                left: 0.0,
                grown: 1.0,
            }),
            berry_grown: sprung(self.berry_came, GROW).max(0.0),
            golden_grown: sprung(self.golden_came, GROW).max(0.0),
            shut: usize::from(shut),
            opened: if shut { 1.0 } else { sprung(self.flower_opened, OPEN).max(0.0) },
            bumped,
            nudge,
            tongue,
            dark: night,
        }
    }

    /// The gates as they show.
    pub(super) fn gates(&self, seen: &Seen, now: FrameTime, calm: bool) -> Vec<Gate> {
        let after_of = |cell: Cell| {
            let at = usize::from(cell.y) * usize::from(seen.columns) + usize::from(cell.x);
            match seen.tiles.get(at) {
                Some(Some(Tile::Gate(after))) => *after,
                _ => 0,
            }
        };
        let gate = |&(cell, left): &(Cell, u32)| {
            let after = after_of(cell);
            let opens = self.gates_opened.filter(|(opened, _)| *opened == after && !calm);
            let open = match (left, opens) {
                (0, Some((_, at))) => part(Some(at), now, OPEN),
                (0, None) => 1.0,
                _ => 0.0,
            };
            Gate { cell, after: after.into(), left, open }
        };
        seen.gates.iter().map(gate).collect()
    }

    /// Where points rise, how many, and how much of their way they made.
    pub(super) fn points(&self, now: FrameTime) -> impl Iterator<Item = (Cell, u32, f64)> {
        self.points
            .iter()
            .map(move |&(cell, points, from)| (cell, points, part(Some(from), now, RISE)))
            .filter(|(.., part)| *part < 1.0)
    }
}
