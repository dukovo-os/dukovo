// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game under way: its stages, its ships and points, and what each step
//! brings.

use std::ops::Deref;

use dukui::Random;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::boss::Fight;
use super::choice::Press;
use super::drone::{Drone, Flight};
use super::powers::Powers;
use super::seen::Brought;
use super::ship::{AWAY, COVER, Ship};
use super::shot::{Bolt, Capsule, MOST_SHOTS, Shot};
use super::{Boss, Choice, Help, Input, Kind, OPENING, Part, Place, Power, STEPS};
use crate::stages::{self, MOST_SEATS, Stage, StageError};

/// The most ships there are, unless help gives more.
const MOST_SHIPS: u8 = 5;
/// The points at which the first ship is won, and how many bring the next.
const FIRST_SHIP: u32 = 15_000;
const NEXT_SHIP: u32 = 40_000;
/// The points for the whole of a stage's accuracy, by the percent, and for no
/// ship lost in it: on a figure's stage and on a boss's.
const ACCURACY: u32 = 10;
const NONE_LOST: (u32, u32) = (500, 2_000);
/// How long a cleared stage's card stands, and how much of that must go by
/// before the person can go on.
const CARD: u32 = 4 * STEPS;
const HASTY: u32 = STEPS / 2;
/// The steps from a wave's drone to the next, and from the start of a wave to
/// that of the next.
const BEHIND: u16 = 22;
const WAVES_APART: u16 = 160;
/// The most Darts without a seat there can be: every Seed of a figure split.
const MOST_LOOSE: usize = 2 * MOST_SEATS;

/// Where a game stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// A stage is played, from its card on.
    Playing,
    /// A stage is cleared. The next comes by itself after four seconds.
    Cleared,
    /// The game is over.
    Over(Ending),
}

/// How a game ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ending {
    /// The last ship is lost.
    Lost,
    /// The one stage that was played is cleared.
    Cleared,
}

/// What happened in a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A stage begins, and its card shows for two seconds.
    Began {
        /// Its number.
        stage: u8,
        /// From 1; from the second on, the stages of Endless.
        round: u32,
    },
    /// The ship fired a volley.
    Volley {
        /// Its bolts.
        bolts: u8,
    },
    /// A drone or a part of a boss fired.
    Fired {
        /// From where. For a thread, its gap.
        place: Place,
    },
    /// A drone leaves its place for a dive.
    Dives {
        /// Which kind.
        kind: Kind,
        /// From where.
        place: Place,
    },
    /// A drone took a hit and goes on.
    Cracked {
        /// Where.
        place: Place,
    },
    /// A drone is gone.
    Down {
        /// Which kind.
        kind: Kind,
        /// Where.
        place: Place,
        /// The points for it.
        points: u32,
        /// The star that is lit, by its number in [`super::seen::Seen::stars`].
        /// Drones without a place in the figure light none.
        star: Option<u8>,
        /// Whether the Zap took it.
        zapped: bool,
        /// Whether two Darts came off it.
        splits: bool,
    },
    /// A part of a boss took a hit and goes on.
    Struck {
        /// Which.
        part: Part,
        /// Where the bolt met it.
        place: Place,
    },
    /// A bolt met a ring or a part that is still shut.
    Rang {
        /// Where.
        place: Place,
    },
    /// A part of a boss is gone.
    PartDown {
        /// Which.
        part: Part,
        /// Where.
        place: Place,
        /// The points for it; those for the last are the boss's.
        points: u32,
    },
    /// A boss is beaten.
    Beaten {
        /// Which.
        boss: Boss,
        /// Where.
        place: Place,
        /// The points for it.
        points: u32,
    },
    /// A shot went by near the ship.
    Near {
        /// Where the ship was.
        place: Place,
    },
    /// The meter is full: the Zap can be sent.
    ZapReady,
    /// The Zap went off.
    Zapped {
        /// Where its bolt goes, from the ship on.
        points: Vec<Place>,
        /// The drones it took.
        drones: u8,
        /// The points for them.
        score: u32,
    },
    /// A capsule falls.
    Dropped {
        /// What it brings.
        power: Power,
        /// From where.
        place: Place,
    },
    /// The ship caught a capsule.
    Caught {
        /// What it brings.
        power: Power,
        /// Where.
        place: Place,
        /// The points for it.
        points: u32,
    },
    /// A power ran out.
    RanOut(Power),
    /// The shield took a hit and is gone.
    ShieldBroke {
        /// Where.
        place: Place,
    },
    /// A ship is lost. The shots are gone, and what dived goes home.
    LostShip {
        /// Where.
        place: Place,
        /// The ships left.
        left: u8,
    },
    /// The next ship is there, with two seconds of cover.
    ShipBack,
    /// The points brought one more ship, or a capsule did.
    WonShip {
        /// The ships there are.
        ships: u8,
    },
    /// The stage is cleared and its lines join up.
    Cleared {
        /// Its number.
        stage: u8,
        /// How many of a hundred volleys hit.
        accuracy: u8,
        /// The points for that.
        points: u32,
        /// The points for no ship lost, which puts the figure in the sky in
        /// gold; 0 when one was.
        none_lost: u32,
        /// The ends of each line of the figure, as it hangs now.
        lines: Vec<(Place, Place)>,
    },
    /// The game is over.
    Ended(Ending),
}

/// The stage at hand, which is kept by its number.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub(crate) struct AtHand {
    pub(crate) number: u8,
    stage: &'static Stage,
}

impl AtHand {
    /// All of it, which lasts as long as the program.
    pub(super) fn whole(self) -> &'static Stage {
        self.stage
    }
}

impl TryFrom<u8> for AtHand {
    type Error = StageError;

    fn try_from(number: u8) -> Result<AtHand, StageError> {
        Ok(AtHand { number, stage: stages::stage(number)? })
    }
}

impl From<AtHand> for u8 {
    fn from(at_hand: AtHand) -> u8 {
        at_hand.number
    }
}

impl PartialEq for AtHand {
    fn eq(&self, other: &AtHand) -> bool {
        self.number == other.number
    }
}

impl Eq for AtHand {}

impl Deref for AtHand {
    type Target = Stage;

    fn deref(&self) -> &Stage {
        self.stage
    }
}

/// A game under way, which serde keeps whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Game {
    pub(super) choice: Choice,
    pub(super) help: Help,
    /// Whether the game ever had help.
    pub(super) helped: bool,
    pub(super) random: Random,
    pub(super) status: Status,
    pub(super) stage: AtHand,
    /// From 1, and a step harder from the second on.
    pub(super) round: u32,
    /// The steps since the stage began, or since it was cleared.
    pub(super) steps: u32,
    pub(super) ship: Ship,
    /// The ships there are, the one that flies among them.
    pub(super) ships: u8,
    pub(super) score: u32,
    /// The points that bring the next ship.
    pub(super) next_ship: u32,
    pub(super) powers: Powers,
    /// The Zap's meter, in halves of its parts.
    pub(super) meter: u8,
    pub(super) bolts: Vec<Bolt>,
    /// The volleys fired in the stage, and those that hit.
    pub(super) volleys: u32,
    pub(super) volleys_hit: u32,
    /// Whether a ship was lost in the stage.
    pub(super) lost_one: bool,
    /// How many of a hundred volleys hit, once the stage is cleared.
    pub(super) accuracy: u8,
    pub(super) drones: Vec<Drone>,
    /// The last group of waves that was called, and the last there is.
    pub(super) groups: (u8, u8),
    /// How long the figure has hung in the sky, by which it moves. It stands
    /// still once the stage is cleared.
    pub(super) hung: u32,
    /// The steps until the next dive.
    pub(super) next_dive: u32,
    /// The dives begun in the stage, for those who take turns.
    pub(super) dives: u32,
    pub(super) shots: Vec<Shot>,
    pub(super) capsules: Vec<Capsule>,
    pub(super) fight: Option<Fight>,
    /// The time the steps took, in microseconds.
    pub(super) played: u64,
}

impl Game {
    /// A new game of `choice` whose chances follow from `seed`.
    ///
    /// # Errors
    ///
    /// A stage that is not there or can't be read.
    pub fn new(choice: Choice, help: Help, seed: u64) -> Result<Game, StageError> {
        let (stage, round) = choice.begins();
        let help = help.within_bounds();
        let mut game = Game {
            choice,
            help,
            helped: help.is_help(),
            random: Random::from_seed(seed),
            status: Status::Playing,
            stage: AtHand::try_from(stage)?,
            round,
            steps: 0,
            ship: Ship::new(),
            ships: help.ships,
            score: 0,
            next_ship: FIRST_SHIP,
            powers: Powers::default(),
            meter: 0,
            bolts: Vec::new(),
            volleys: 0,
            volleys_hit: 0,
            lost_one: false,
            accuracy: 0,
            drones: Vec::new(),
            groups: (0, 0),
            hung: 0,
            next_dive: 0,
            dives: 0,
            shots: Vec::new(),
            capsules: Vec::new(),
            fight: None,
            played: 0,
        };
        game.begin();
        Ok(game)
    }

    /// The way to play that was chosen.
    #[must_use]
    pub fn choice(&self) -> Choice {
        self.choice
    }

    /// Where the game stands.
    #[must_use]
    pub fn status(&self) -> Status {
        self.status
    }

    /// The help the game is played with now.
    #[must_use]
    pub fn help(&self) -> Help {
        self.help
    }

    /// Changes the help of a game under way. Ships that are added or taken
    /// away count at once. A game that had help once stays marked, and one
    /// that is over takes none.
    pub fn set_help(&mut self, help: Help) {
        if matches!(self.status, Status::Over(_)) {
            return;
        }
        let help = help.within_bounds();
        let ships = (self.ships + help.ships).saturating_sub(self.help.ships);
        self.help = help;
        self.ships = ships.clamp(1, self.most_ships());
        self.helped |= help.is_help();
    }

    /// How many steps the game goes on by in a second.
    #[must_use]
    pub fn steps_a_second(&self) -> u32 {
        STEPS * u32::from(self.help.speed) / 100
    }

    /// Goes on by a step in which the person does `input`, and says what
    /// happened, in this order. Nothing happens once the game is over.
    pub fn step(&mut self, input: Input) -> impl Iterator<Item = Event> + use<> {
        let mut events = Vec::new();
        match self.status {
            Status::Playing => self.play(input, &mut events),
            Status::Cleared => self.wait(input, &mut events),
            Status::Over(_) => {}
        }
        events.into_iter()
    }

    /// How hard the stage presses.
    pub(super) fn press(&self) -> Press {
        Press::new(self.choice.speed(), self.stage.number, self.round)
    }

    /// Sets up the stage at hand.
    fn begin(&mut self) {
        (self.steps, self.hung) = (0, 0);
        self.bolts.clear();
        self.shots.clear();
        (self.volleys, self.volleys_hit) = (0, 0);
        (self.lost_one, self.accuracy) = (false, 0);
        self.next_dive = STEPS;
        self.dives = 0;
        self.fight = self.stage.boss.map(|boss| Fight::new(boss, self.press()));
        self.drones.clear();
        let (mut group, mut first) = (0, 1);
        for wave in &self.stage.waves {
            if wave.later {
                (group, first) = (group + 1, 1);
            }
            for (steps, &seat) in (first..).step_by(BEHIND.into()).zip(&wave.seats) {
                let kind = self.stage.seats[usize::from(seat)].kind;
                self.drones.push(Drone::of_seat(kind, seat, Flight::Waits { group, steps }));
            }
            first += WAVES_APART;
        }
        self.groups = (0, group);
    }

    /// A step of play.
    fn play(&mut self, input: Input, events: &mut Vec<Event>) {
        if self.steps == 0 {
            events.push(Event::Began { stage: self.stage.number, round: self.round });
        }
        self.pass();
        self.go(input, events);
        for power in self.powers.wear() {
            events.push(Event::RanOut(power));
        }
        if self.steps <= OPENING {
            if let Some(fight) = &mut self.fight {
                fight.come();
            }
            return;
        }
        self.hung = self.steps - OPENING;
        self.fire(input, events);
        if input.zap {
            self.zap(events);
        }
        self.fly(events);
        self.bolts_go(events);
        self.shots_go(events);
        self.meet_drones(events);
        if self.status == Status::Playing && self.drones.is_empty() && self.fight.is_none() {
            self.clear(events);
        }
    }

    /// A step while the card of a cleared stage stands.
    fn wait(&mut self, input: Input, events: &mut Vec<Event>) {
        self.pass();
        self.go(input, events);
        if self.steps >= CARD || (input.go_on && self.steps >= HASTY) {
            // The stages were read when the first of them came up.
            let next = if self.stage.number == stages::COUNT { 1 } else { self.stage.number + 1 };
            let Ok(stage) = AtHand::try_from(next) else { return };
            self.round = self.round.saturating_add(u32::from(next == 1));
            self.stage = stage;
            self.status = Status::Playing;
            self.begin();
        }
    }

    fn pass(&mut self) {
        self.steps = self.steps.saturating_add(1);
        self.played = self.played.saturating_add(1_000_000 / u64::from(self.steps_a_second()));
    }

    /// The part of a step that is the same with a card and without: the ship
    /// goes where it is steered, and capsules fall.
    fn go(&mut self, input: Input, events: &mut Vec<Event>) {
        if self.ship.is_there() {
            self.ship.go(input.steer, self.help.speed);
            self.ship.cover = self.ship.cover.saturating_sub(1);
        } else {
            self.ship.away -= 1;
            if self.ship.is_there() {
                self.ship = Ship::new();
                self.ship.cover = COVER;
                events.push(Event::ShipBack);
            }
        }
        self.capsules_fall(events);
    }

    /// The stage is cleared.
    fn clear(&mut self, events: &mut Vec<Event>) {
        // What is still in the air has neither hit nor missed.
        let mut waiting: Vec<u32> =
            self.bolts.iter().filter(|bolt| !bolt.hit).map(|bolt| bolt.volley).collect();
        waiting.dedup();
        let fired = u64::from(self.volleys).saturating_sub(waiting.len() as u64);
        let accuracy = (u64::from(self.volleys_hit) * 100).checked_div(fired).unwrap_or(0);
        // Only a kept game that was edited has more hits than volleys.
        self.accuracy = accuracy.min(100) as u8;
        let Brought { accuracy, points, none_lost } = self.brought();
        self.bolts.clear();
        self.shots.clear();
        // The next stage begins without it. One caught while the card stands
        // is there in it.
        self.powers.shield = false;
        let star =
            |star: u8| self.stage.moves.place(self.stage.stars[usize::from(star)], self.hung);
        events.push(Event::Cleared {
            stage: self.stage.number,
            accuracy,
            points,
            none_lost,
            lines: self.stage.lines.iter().map(|&(a, b)| (star(a), star(b))).collect(),
        });
        self.earn(points + none_lost, events);
        self.status = Status::Cleared;
        self.steps = 0;
        if matches!(self.choice, Choice::One { .. }) {
            self.over(Ending::Cleared, events);
        }
    }

    /// What the stage brings beside its drones, once it is cleared.
    pub(super) fn brought(&self) -> Brought {
        let none_lost = match (self.lost_one, self.stage.boss) {
            (true, _) => 0,
            (false, None) => NONE_LOST.0,
            (false, Some(_)) => NONE_LOST.1,
        };
        Brought { accuracy: self.accuracy, points: u32::from(self.accuracy) * ACCURACY, none_lost }
    }

    pub(super) fn over(&mut self, ending: Ending, events: &mut Vec<Event>) {
        self.status = Status::Over(ending);
        events.push(Event::Ended(ending));
    }

    /// The most ships there can be.
    pub(super) fn most_ships(&self) -> u8 {
        MOST_SHIPS.max(self.help.ships)
    }

    /// Adds points, and the ships they bring.
    pub(super) fn earn(&mut self, points: u32, events: &mut Vec<Event>) {
        self.score = self.score.saturating_add(points);
        while self.score >= self.next_ship && self.next_ship < u32::MAX {
            self.next_ship = self.next_ship.saturating_add(NEXT_SHIP);
            self.win_ship(events);
        }
    }

    pub(super) fn win_ship(&mut self, events: &mut Vec<Event>) {
        if self.ships < self.most_ships() {
            self.ships += 1;
            events.push(Event::WonShip { ships: self.ships });
        }
    }

    /// Whether a kept game is one that can be played: a file may have been
    /// edited.
    fn sound(&self) -> bool {
        let choice_fits = match self.choice {
            Choice::One { stage, .. } => stage == self.stage.number && self.round == 1,
            Choice::Stages { from, .. } => (1..=stages::COUNT).contains(&from) && self.round >= 1,
            Choice::Endless { .. } => self.round >= 2,
        };
        let status_fits = match self.status {
            Status::Playing => self.fight.is_some() || !self.drones.is_empty(),
            Status::Cleared => self.drones.is_empty() && self.fight.is_none(),
            Status::Over(_) => true,
        };
        choice_fits
            && status_fits
            && self.help == self.help.within_bounds()
            && (self.helped || !self.help.is_help())
            && self.ships <= self.most_ships()
            && (self.ships > 0) == (self.status != Status::Over(Ending::Lost))
            && self.ship.sound()
            && self.powers.sound()
            && self.meter <= super::zap::FULL
            && self.accuracy <= 100
            && self.what_flies_straight_is_sound()
            && self.drones_are_sound()
            && match (&self.fight, self.stage.boss) {
                (None, None) => true,
                (None, Some(_)) => self.status != Status::Playing,
                (Some(fight), boss) => boss == Some(fight.boss) && fight.sound(self.press()),
            }
    }

    fn what_flies_straight_is_sound(&self) -> bool {
        self.volleys_hit <= self.volleys
            && self.bolts.len() <= super::hits::MOST_BOLTS
            && self.bolts.iter().all(|bolt| {
                let places = [bolt.before, bolt.place, bolt.by];
                places.into_iter().all(Place::is_near) && (1..=self.volleys).contains(&bolt.volley)
            })
            && self.shots.len() <= MOST_SHOTS
            && self
                .shots
                .iter()
                .all(|shot| [shot.before, shot.place, shot.by].into_iter().all(Place::is_near))
            && self.capsules.len() <= super::hits::MOST_CAPSULES
            && self
                .capsules
                .iter()
                .all(|capsule| [capsule.before, capsule.place].into_iter().all(Place::is_near))
    }

    fn drones_are_sound(&self) -> bool {
        let mut seats: Vec<u8> = self.drones.iter().filter_map(|drone| drone.seat).collect();
        let seated = seats.len();
        seats.sort_unstable();
        seats.dedup();
        self.groups.0 <= self.groups.1
            && seats.len() == seated
            && seats.iter().all(|&seat| usize::from(seat) < self.stage.seats.len())
            && self.drones.len() - seated <= MOST_LOOSE
            && self.drones.iter().all(|drone| drone.sound(self.groups.1))
    }

    /// The ship is lost, or its shield.
    pub(super) fn hit_ship(&mut self, events: &mut Vec<Event>) {
        let place = self.ship.place;
        if self.powers.shield {
            self.powers.shield = false;
            self.ship.cover = (STEPS / 2) as u16;
            events.push(Event::ShieldBroke { place });
            return;
        }
        self.ships -= 1;
        self.lost_one = true;
        self.shots.clear();
        self.powers = Powers::default();
        self.meter /= 2;
        self.ship.away = AWAY;
        self.next_dive = self.next_dive.max(STEPS);
        for drone in &mut self.drones {
            drone.go_home(&self.stage);
        }
        if let Some(fight) = &mut self.fight {
            fight.hold();
        }
        events.push(Event::LostShip { place, left: self.ships });
        if self.ships == 0 {
            self.over(Ending::Lost, events);
        }
    }
}

impl Serialize for Game {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Game::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Game {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Game, D::Error> {
        let game = Game::deserialize(deserializer)?;
        if game.sound() { Ok(game) } else { Err(D::Error::custom("not a game of Zenith Zappers")) }
    }
}
