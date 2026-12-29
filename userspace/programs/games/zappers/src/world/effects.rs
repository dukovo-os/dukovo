// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What has just happened and is still seen for a moment: the bursts, the
//! Zap, the points where they were won, and the lines that join up. They
//! change nothing in the game, and run by a clock that stands while the game
//! is paused, so that a burst stands still with the drones around it.

use std::time::Duration;

use dukui::gpu::RenderFrame;
use dukui::prelude::*;
use dukui::style::Color;

use crate::app::AppCommand;
use crate::draw::{Glimpse, PALETTE, burst_color, power_color};
use crate::rules::{Event, Kind, Place, Power};

/// The most that is seen at once; the oldest goes for the next.
const MOST: usize = 40;
/// How long each is seen.
const BURST: Duration = Duration::from_millis(450);
const GREAT: Duration = Duration::from_millis(1100);
const RANG: Duration = Duration::from_millis(160);
const CIRCLE: Duration = Duration::from_millis(400);
const ZAP: Duration = Duration::from_millis(420);
const POINTS: Duration = Duration::from_millis(900);
/// How long the lines of a figure take to join up.
const JOINS: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug)]
enum What {
    Burst { color: Color, large: f64 },
    Rang,
    Circle { color: Color },
}

#[derive(Clone, Copy, Debug)]
struct Happened {
    what: What,
    place: Place,
    from: Duration,
    lasts: Duration,
}

/// Points that rise from where they were won.
#[derive(Clone, Debug)]
struct Won {
    words: String,
    place: Place,
    from: Duration,
}

/// All that is still seen.
#[derive(Debug, Default)]
pub(super) struct Effects {
    /// For how long the game went on.
    now: Duration,
    happened: Vec<Happened>,
    won: Vec<Won>,
    zap: Option<(Vec<Place>, Duration)>,
    joins: Option<Duration>,
    /// Whether the lines join up in gold.
    pub(super) gold: bool,
}

/// How far something that began at `from` and `lasts` so long is at `now`,
/// from 0 to 1.
fn part(from: Duration, lasts: Duration, now: Duration) -> f64 {
    (now.saturating_sub(from).as_secs_f64() / lasts.as_secs_f64()).clamp(0.0, 1.0)
}

/// Adds `one` and lets go of the oldest beyond [`MOST`].
fn add<T>(all: &mut Vec<T>, one: T) {
    if all.len() >= MOST {
        all.remove(0);
    }
    all.push(one);
}

impl Effects {
    /// Takes note of what happened in a step that `frame` shows.
    pub(super) fn hear(&mut self, event: &Event, frame: &RenderFrame<AppCommand>) {
        let now = self.now;
        let won = |points: u32| frame.words(&t!("points-won", points = format::number(points)));
        let mut happens = |what: What, place: Place, lasts: Duration| {
            add(&mut self.happened, Happened { what, place, from: now, lasts });
        };
        let fire = PALETTE.bosses.orrery[3];
        match *event {
            Event::Down { kind, place, points, zapped, .. } => {
                let large = if kind == Kind::Prism { 24.0 } else { 18.0 };
                happens(What::Burst { color: burst_color(kind), large }, place, BURST);
                if !zapped {
                    self.win(won(points), place);
                }
            }
            Event::Cracked { place }
            | Event::Struck { place, .. }
            | Event::Rang { place }
            | Event::Near { place } => happens(What::Rang, place, RANG),
            Event::PartDown { place, points, .. } => {
                happens(What::Burst { color: fire, large: 34.0 }, place, BURST);
                self.win(won(points), place);
            }
            Event::Beaten { place, points, .. } => {
                happens(What::Burst { color: fire, large: 90.0 }, place, GREAT);
                self.win(won(points), place);
            }
            Event::Zapped { ref points, drones, score } => {
                if let Some(&last) = points.last() {
                    let words = if drones > 1 {
                        let points = format::number(score);
                        frame.words(&t!("points-zapped", drones = drones, points = points))
                    } else {
                        won(score)
                    };
                    self.win(words, last);
                }
                self.zap = Some((points.clone(), now));
            }
            Event::Caught { power, place, points } => {
                happens(What::Circle { color: power_color(power) }, place, CIRCLE);
                self.win(won(points), place);
            }
            Event::ShieldBroke { place } => {
                let color = power_color(Power::Shield);
                happens(What::Circle { color }, place, CIRCLE);
            }
            Event::LostShip { place, .. } => {
                let color = PALETTE.ship.light;
                happens(What::Burst { color, large: 44.0 }, place, GREAT);
            }
            Event::Cleared { none_lost, .. } => {
                (self.joins, self.gold) = (Some(now), none_lost > 0);
            }
            Event::Began { .. } => self.joins = None,
            _ => {}
        }
    }

    fn win(&mut self, words: String, place: Place) {
        add(&mut self.won, Won { words, place, from: self.now });
    }

    /// The figure of a game that is taken up with its stage cleared has
    /// joined up already.
    pub(super) fn joined(&mut self, gold: bool) {
        (self.joins, self.gold) = (Some(self.now), gold);
    }

    /// Lets `time` go by, and lets go of what is over then.
    pub(super) fn pass(&mut self, time: Duration) {
        self.now += time;
        let now = self.now;
        self.happened.retain(|own| part(own.from, own.lasts, now) < 1.0);
        self.won.retain(|own| part(own.from, POINTS, now) < 1.0);
        self.zap.take_if(|(_, from)| part(*from, ZAP, now) >= 1.0);
    }

    /// Whether something still moves.
    pub(super) fn goes_on(&self) -> bool {
        let joining = self.joins.is_some_and(|from| part(from, JOINS, self.now) < 1.0);
        !self.happened.is_empty() || !self.won.is_empty() || self.zap.is_some() || joining
    }

    /// How far the figure's lines have joined up.
    pub(super) fn joined_at(&self, calm: bool) -> f64 {
        match self.joins {
            Some(_) if calm => 1.0,
            Some(from) => part(from, JOINS, self.now),
            None => 0.0,
        }
    }

    pub(super) fn glimpses(&self) -> Vec<Glimpse<'_>> {
        let now = self.now;
        let zap = self.zap.iter();
        let zap = zap.map(|(places, from)| Glimpse::Zap { places, part: part(*from, ZAP, now) });
        let others = self.happened.iter().map(|&Happened { what, place, from, lasts }| {
            let part = part(from, lasts, now);
            match what {
                What::Burst { color, large } => Glimpse::Burst { place, color, large, part },
                What::Rang => Glimpse::Rang { place, part },
                What::Circle { color } => Glimpse::Circle { place, color, part },
            }
        });
        others.chain(zap).collect()
    }

    /// The points that rise: what they say, where from, and how far they are.
    pub(super) fn points(&self) -> impl Iterator<Item = (&str, Place, f64)> {
        let now = self.now;
        self.won.iter().map(move |own| (own.words.as_str(), own.place, part(own.from, POINTS, now)))
    }
}
