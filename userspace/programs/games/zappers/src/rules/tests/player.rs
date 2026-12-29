// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A simple player: it looks half a second ahead, goes where nothing comes
//! near, and else under what it can hit. It proves that every stage and boss
//! can be cleared, and tells how hard they are. A practiced one sees and
//! aims well; an ordinary one does what it thinks of a fifth of a second
//! late, and aims a little beside.

use std::collections::VecDeque;

use dukui::Random;

use super::super::hits::BOLT;
use super::super::ship::{CORE, Ship};
use super::{Choice, Drone, Ending, Event, Flight, Game, Help, Input, OPENING, Place, STEPS};
use super::{Shot, Speed, Status, Steer, each, one};
use crate::stages;

/// How often the player thinks again, in steps: 30 times a second.
pub(crate) const THINKS: u32 = 8;
/// How far it looks ahead, in steps, and at how many moments of that.
const LOOKS: i32 = 120;
const MOMENTS: i32 = 15;
/// The height at which it likes to be.
const HEIGHT: i32 = 560 * Place::UNIT;

/// Who plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hands {
    Practiced,
    Ordinary,
    /// It aims well and goes out of the way of nothing.
    Careless,
}

pub(crate) struct Player {
    hands: Hands,
    whim: Random,
    /// What it thought of and has not done yet.
    late: VecDeque<Input>,
    /// How far beside it aims now.
    beside: i32,
}

/// Something that must not touch the core: where it will be at each moment,
/// and how near its middle may come.
struct Danger {
    places: Vec<Place>,
    near: i32,
}

/// The eight ways and to stand still.
const WAYS: [(i8, i8); 9] =
    [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)];

fn dangers(game: &Game, overlooks: bool) -> Vec<Danger> {
    let mut dangers = Vec::new();
    // Ordinary eyes overlook one shot in eight, always the same ones.
    let is_seen = |shot: &&Shot| !overlooks || (shot.by.x + 3 * shot.by.y) % 8 != 0;
    for shot in game.shots.iter().filter(is_seen) {
        let at = |moment: i32| {
            let steps = moment * LOOKS / MOMENTS;
            Place { x: shot.place.x + shot.by.x * steps, y: shot.place.y + shot.by.y * steps }
        };
        let places = (1..=MOMENTS).map(at).collect();
        dangers.push(Danger { places, near: CORE + 4 * Place::UNIT });
    }
    for drone in &game.drones {
        let Flight::Dives { way, .. } = &drone.flight else { continue };
        let mut way = way.clone();
        let pace = drone.pace(game.press());
        let at = |_| {
            for _ in 0..LOOKS / MOMENTS {
                way.go(pace);
            }
            way.place()
        };
        let places = (1..=MOMENTS).map(at).collect();
        dangers.push(Danger { places, near: CORE + 14 * Place::UNIT });
    }
    dangers
}

impl Player {
    pub(crate) fn new(hands: Hands, seed: u64) -> Player {
        let late = if hands == Hands::Ordinary { 6 } else { 0 };
        Player {
            hands,
            whim: Random::from_seed(!seed),
            late: std::iter::repeat_n(Input::default(), late).collect(),
            beside: 0,
        }
    }

    /// What it does for the next [`THINKS`] steps.
    pub(crate) fn plays(&mut self, game: &Game) -> Input {
        if self.hands == Hands::Ordinary && self.whim.below(8) == 0 {
            self.beside = (self.whim.below(61) as i32 - 30) * Place::UNIT;
        }
        let thought = self.think(game);
        self.late.push_back(thought);
        self.late.pop_front().unwrap_or(thought)
    }

    fn think(&self, game: &Game) -> Input {
        // Where the ship will be when it does what it thinks of now.
        let mut ship = game.ship;
        for input in &self.late {
            for _ in 0..THINKS {
                ship.go(input.steer, 100);
            }
        }
        let after = self.late.len();
        let ship = ship.place;
        let dangers = match self.hands {
            Hands::Careless => Vec::new(),
            hands => dangers(game, hands == Hands::Ordinary),
        };
        let wanted = wants(game) + Place { x: self.beside, y: 0 };
        let price = |&((x, y), goes): &((i8, i8), usize)| {
            let mut price = 0;
            // It goes that way for so many moments and then stands.
            let way = if (x, y) == (0, 0) {
                Place::default()
            } else {
                Place::units(x.into(), y.into()).of_length(7 * Place::UNIT * LOOKS / MOMENTS / 4)
            };
            let mut at = ship;
            for moment in after..MOMENTS as usize {
                if moment < after + goes {
                    let next = at + way;
                    at = Place {
                        x: next.x.clamp(Ship::FROM.x, Ship::TO.x),
                        y: next.y.clamp(Ship::FROM.y, Ship::TO.y),
                    };
                }
                let left = i64::from(MOMENTS) - moment as i64;
                for danger in &dangers {
                    let free = (danger.places[moment] - at).length() - danger.near;
                    let room = 10 * Place::UNIT;
                    if free < 0 {
                        price += 1_000_000 * left;
                    } else if free < room {
                        price += 6_000 * left * i64::from(room - free) / i64::from(room);
                    }
                }
            }
            price + i64::from((at - wanted).length() / 16)
        };
        let ways = WAYS.into_iter().flat_map(|way| [(way, 8), (way, 1)]);
        let ((x, y), _) = ways.min_by_key(price).unwrap_or_default();
        Input { steer: Steer::Keys { x, y, slow: false }, fire: true, zap: true, go_on: true }
    }
}

/// Where the ship should be to hit something, or to catch what falls.
fn wants(game: &Game) -> Place {
    let ship = game.ship.place;
    let low = game.capsules.iter().map(|capsule| capsule.place).max_by_key(|place| place.y);
    if let Some(capsule) = low.filter(|place| place.y > 250 * Place::UNIT) {
        return Place { x: capsule.x, y: HEIGHT };
    }
    if let Some(x) = way_through(game) {
        return Place { x, y: HEIGHT };
    }
    // The steps a bolt takes to a height.
    let takes = |y: i32| ((HEIGHT - y) / BOLT).max(0);
    let x = if let Some(fight) = &game.fight {
        let aims = fight.pieces.iter().filter(|piece| fight.is_open(piece)).map(|piece| {
            let steps = takes(piece.place.y);
            let middle = fight.middle();
            // A core is reached through the gaps, if there is a way now.
            let behind = piece.place == middle && !fight.rings.is_empty();
            let way = (-5..=5).map(|at| at * 4 * Place::UNIT);
            let through = way.filter(|&aside| behind && fight.lets_in(aside, steps as u32));
            through
                .map(|aside| middle.x + aside)
                .min_by_key(|x| (x - ship.x).abs())
                .unwrap_or(piece.place.x + (piece.place.x - piece.before.x) * steps)
        });
        aims.min_by_key(|x| (x - ship.x).abs())
    } else {
        None
    };
    let aim = |drone: &Drone| {
        let by = drone.place.x - drone.before.x;
        drone.place.x + by * takes(drone.place.y).min(120)
    };
    let above = |drone: &&Drone| {
        drone.is_there() && (0..ship.y - 40 * Place::UNIT).contains(&drone.place.y)
    };
    let drone = game.drones.iter().filter(above).min_by_key(|drone| {
        let dives = if drone.is_diving() { 0 } else { 40 * Place::UNIT };
        (aim(drone) - ship.x).abs() + dives - drone.place.y / 8
    });
    Place { x: x.or(drone.map(aim)).unwrap_or(ship.x), y: HEIGHT }
}

/// Where the ship comes through a thread that is nearly there.
fn way_through(game: &Game) -> Option<i32> {
    let ship = game.ship.place;
    let near = |shot: &&Shot| shot.by.x == 0 && shot.place.y < ship.y + 10 * Place::UNIT;
    let row = game.shots.iter().filter(near).map(|shot| shot.place.y).max()?;
    let mut xs: Vec<i32> =
        game.shots.iter().filter(|shot| shot.place.y == row).map(|shot| shot.place.x).collect();
    if xs.len() < 12 || (ship.y - row) / 128 > STEPS as i32 {
        return None;
    }
    xs.extend([-10 * Place::UNIT, 490 * Place::UNIT]);
    xs.sort_unstable();
    let gap = xs.windows(2).max_by_key(|pair| pair[1] - pair[0])?;
    Some((gap[0] + gap[1]) / 2)
}

/// How a game of the player went.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Went {
    pub(super) cleared: bool,
    pub(super) ships: u8,
    pub(super) seconds: u32,
    pub(super) score: u32,
    /// The stages it cleared.
    pub(super) stages: u32,
    pub(super) lost: u32,
    pub(super) rush: Rush,
}

/// How much came at the player once the stage's card was gone, in steps.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Rush {
    all: u32,
    /// Those in which a drone dived or a shot was in the air.
    busy: u32,
    /// Those since the last such one, and the most that there were.
    calm: u32,
    calmest: u32,
}

impl Rush {
    fn step(&mut self, game: &Game) {
        if game.status != Status::Playing || game.steps <= OPENING {
            return;
        }
        let is_busy = !game.shots.is_empty() || game.drones.iter().any(Drone::is_diving);
        self.all += 1;
        self.busy += u32::from(is_busy);
        self.calm = if is_busy { 0 } else { self.calm + 1 };
        self.calmest = self.calmest.max(self.calm);
    }
}

/// Plays a game of `choice` for at most so many steps.
pub(super) fn play(choice: Choice, hands: Hands, seed: u64, most: u32) -> Went {
    let mut game = Game::new(choice, Help::default(), seed).expect("a stage");
    let mut player = Player::new(hands, seed);
    let mut went = Went::default();
    let mut input = Input::default();
    for step in 0..most {
        if step.is_multiple_of(THINKS) {
            input = player.plays(&game);
        }
        for event in game.step(input) {
            went.lost += u32::from(matches!(event, Event::LostShip { .. }));
            went.stages += u32::from(matches!(event, Event::Cleared { .. }));
        }
        went.rush.step(&game);
        if matches!(game.status, Status::Over(_)) {
            break;
        }
    }
    Went {
        cleared: game.status == Status::Over(Ending::Cleared),
        ships: game.ships,
        seconds: (game.played / 1_000_000) as u32,
        score: game.score,
        ..went
    }
}

/// Plays `seeds` games of each choice.
fn play_all(choices: &[Choice], hands: Hands, seeds: usize, most: u32) -> Vec<Vec<Went>> {
    let play = |number: usize| play(choices[number / seeds], hands, (number % seeds) as u64, most);
    let all = each(choices.len() * seeds, play);
    all.chunks(seeds).map(<[Went]>::to_vec).collect()
}

/// The seeds each stage is played with.
const SEEDS: usize = if cfg!(debug_assertions) { 1 } else { 50 };

#[test]
fn a_practiced_player_clears_every_stage_with_ships_to_spare_and_in_time() {
    let relaxed = (1..=stages::COUNT).map(|stage| one(stage, Speed::Relaxed));
    let faster = [Speed::Normal, Speed::Fast]
        .into_iter()
        .flat_map(|speed| (1..=stages::COUNT).map(move |stage| one(stage, speed)))
        .filter(|_| !cfg!(debug_assertions));
    let choices: Vec<Choice> = relaxed.chain(faster).collect();
    let games = play_all(&choices, Hands::Practiced, SEEDS, 300 * STEPS);
    for (choice, games) in choices.iter().zip(games) {
        let Choice::One { stage, .. } = *choice else { continue };
        let is_boss = stages::stage(stage).is_ok_and(|stage| stage.boss.is_some());
        let most = if is_boss { 120 } else { 90 };
        for (seed, went) in games.iter().enumerate() {
            assert!(went.cleared && went.ships >= 2, "{choice:?} with seed {seed}: {went:?}");
            assert!(went.seconds <= most, "{choice:?} with seed {seed}: {went:?}");
        }
    }
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn how_hard_each_stage_is() {
    println!("stage: of 50 games cleared, ships lost in each, seconds in the middle and at most");
    let kinds = [Hands::Practiced, Hands::Ordinary, Hands::Careless]
        .into_iter()
        .flat_map(|hands| [Speed::Relaxed, Speed::Normal, Speed::Fast].map(|speed| (hands, speed)));
    let mut rows = vec![String::new(); 20];
    for (hands, speed) in kinds {
        print!("| {hands:?} {speed:?} ");
        let choices: Vec<Choice> = (1..=20).map(|stage| one(stage, speed)).collect();
        for (row, games) in rows.iter_mut().zip(play_all(&choices, hands, 50, 300 * STEPS)) {
            let cleared = games.iter().filter(|went| went.cleared).count();
            let lost: u32 = games.iter().map(|went| went.lost).sum();
            let mut times: Vec<u32> = games.iter().map(|went| went.seconds).collect();
            times.sort_unstable();
            let lost = f64::from(lost) / 50.0;
            *row += &format!("| {cleared:2} {lost:4.2} {:3} {:3} ", times[25], times[49]);
        }
    }
    println!();
    for (stage, row) in (1..).zip(rows) {
        println!("{stage:2} {row}");
    }
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn how_busy_each_stage_is() {
    println!("stage: in the mean of 50 games, seconds after the card, the most in a row with no");
    println!("dive and no shot, and how many of a hundred have one");
    for hands in [Hands::Practiced, Hands::Ordinary] {
        for speed in [Speed::Relaxed, Speed::Normal, Speed::Fast] {
            println!("{hands:?} {speed:?}");
            let choices: Vec<Choice> = (1..=20).map(|stage| one(stage, speed)).collect();
            for (stage, games) in (1..).zip(play_all(&choices, hands, 50, 300 * STEPS)) {
                let sum = |what: fn(&Rush) -> u32| -> f64 {
                    games.iter().map(|went| f64::from(what(&went.rush))).sum()
                };
                let (all, busy) = (sum(|rush| rush.all), sum(|rush| rush.busy));
                let seconds = |steps: f64| steps / 50.0 / f64::from(STEPS);
                let calmest = seconds(sum(|rush| rush.calmest));
                println!("{stage:2} {:5.1} {calmest:4.1} {:3.0}", seconds(all), 100.0 * busy / all);
            }
        }
    }
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn how_far_it_comes() {
    println!("50 games from the first stage on: stages cleared by the least, the middle, the most");
    // A practiced one never comes to an end.
    for hands in [Hands::Ordinary, Hands::Careless] {
        for speed in [Speed::Relaxed, Speed::Normal, Speed::Fast] {
            let games = play_all(&[Choice::Stages { from: 1, speed }], hands, 50, 3600 * STEPS);
            let mut stages: Vec<u32> = games[0].iter().map(|went| went.stages).collect();
            let mut scores: Vec<u32> = games[0].iter().map(|went| went.score).collect();
            stages.sort_unstable();
            scores.sort_unstable();
            let (least, middle, most) = (stages[0], stages[25], stages[49]);
            println!("{hands:?} {speed:?}: {least} {middle} {most}, middle score {}", scores[25]);
        }
    }
}
