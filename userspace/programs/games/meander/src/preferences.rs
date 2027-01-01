// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person chose: the app's stored model [`Preferences`].
//!
//! It holds the choices of the home page, how the garden looks, the keys and
//! the help with playing. The home page and the Preferences window change it
//! with [`PreferencesCommand`], and each change acts at once. The game in a
//! terminal reads and writes the same file.

use dukui::prelude::*;

use crate::mazes;
use crate::rules::{BoardSize, Choice, Direction, Edges, Help, Player, Speed};
use crate::world::Steering;

/// The ways to play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum Mode {
    /// One garden, as long as the snake lasts.
    #[default]
    Classic,
    /// Twenty mazes in four gardens.
    Mazes,
    /// The garden everybody has today.
    Today,
    /// Two snakes at one keyboard.
    Two,
}

/// How much moves beside the snakes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum Effects {
    /// As the computer's own setting for motion says.
    #[default]
    AsComputer,
    /// All of them.
    Full,
    /// Nothing but what the game needs.
    Calm,
}

/// Where a key steers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum Steer {
    /// Up.
    Up,
    /// Down.
    Down,
    /// To the left.
    Left,
    /// To the right.
    Right,
}

impl Steer {
    /// All four, as they are listed.
    pub const ALL: [Steer; 4] = [Steer::Up, Steer::Down, Steer::Left, Steer::Right];

    /// The way a snake turns.
    #[must_use]
    pub fn way(self) -> Direction {
        match self {
            Steer::Up => Direction::Up,
            Steer::Down => Direction::Down,
            Steer::Left => Direction::Left,
            Steer::Right => Direction::Right,
        }
    }
}

/// What the person chose.
#[derive(Stored, Clone, Debug, PartialEq)]
#[stored(name = "preferences")]
pub struct Preferences {
    /// The way to play.
    pub mode: Mode,
    /// Classic's and the mazes' speed.
    pub speed: Speed,
    /// Classic's sides.
    pub edges: Edges,
    /// Classic's garden.
    pub size: BoardSize,
    /// The maze to start at, from 1.
    pub maze: u8,
    /// The help with playing.
    pub help: Help,
    /// Whether the help was offered, which happens once.
    pub help_was_offered: bool,
    /// How much moves beside the snakes.
    pub effects: Effects,
    /// Whether flowers open where the snake eats.
    pub flowers: bool,
    /// Whether a press in the garden turns the snake.
    pub presses: bool,
    /// The keys, by their place: the first of each turns River in a game for
    /// two, the second Leaf.
    pub keys: GameKeys<Steer>,
}

impl Default for Preferences {
    fn default() -> Preferences {
        Preferences {
            mode: Mode::Classic,
            speed: Speed::Normal,
            edges: Edges::Walls,
            size: BoardSize::Medium,
            maze: 1,
            help: Help::default(),
            help_was_offered: false,
            effects: Effects::AsComputer,
            flowers: true,
            presses: true,
            keys: GameKeys::new([
                (Steer::Up, [KeyCode::ArrowUp, KeyCode::KeyW]),
                (Steer::Down, [KeyCode::ArrowDown, KeyCode::KeyS]),
                (Steer::Left, [KeyCode::ArrowLeft, KeyCode::KeyA]),
                (Steer::Right, [KeyCode::ArrowRight, KeyCode::KeyD]),
            ]),
        }
    }
}

impl Preferences {
    /// The game these choose on `today`.
    #[must_use]
    pub fn choice(&self, today: Date) -> Choice {
        let Preferences { speed, edges, size, .. } = *self;
        match self.mode {
            Mode::Classic => Choice::Classic { size, edges, speed },
            Mode::Mazes => Choice::Maze { number: self.maze.clamp(1, mazes::COUNT), speed },
            Mode::Today => Choice::Today { day: today },
            Mode::Two => Choice::Two,
        }
    }

    /// Which key steers which snake where in a game for `players`. Alone,
    /// both keys of a way turn the one snake, and so does the number pad.
    pub(crate) fn steering(&self, players: usize) -> Steering {
        let chosen = Steer::ALL.into_iter().flat_map(|steer| {
            let owners =
                if players == 2 { [Player::River, Player::Leaf] } else { [Player::Leaf; 2] };
            self.keys
                .places(steer)
                .into_iter()
                .zip(owners)
                .filter_map(move |(key, player)| key.map(|key| (key, player, steer.way())))
        });
        let pad = [
            (KeyCode::Numpad8, Direction::Up),
            (KeyCode::Numpad2, Direction::Down),
            (KeyCode::Numpad4, Direction::Left),
            (KeyCode::Numpad6, Direction::Right),
        ];
        let whose = if players == 2 { Player::River } else { Player::Leaf };
        Steering::new(chosen.chain(pad.map(|(key, way)| (key, whose, way))))
    }

    /// Whether nothing moves but what the game needs.
    #[must_use]
    pub fn is_calm(&self) -> bool {
        match self.effects {
            Effects::AsComputer => system::accessibility().reduce_motion(),
            Effects::Full => false,
            Effects::Calm => true,
        }
    }
}

/// What changes the preferences.
#[derive(Commands)]
#[commands(model = Preferences, prefix = "preferences")]
pub enum PreferencesCommand {
    /// Sets the way to play.
    #[command(not_scriptable)]
    Mode(Mode),
    /// Sets the snake's speed.
    #[command(not_scriptable)]
    Speed(Speed),
    /// Sets what the sides of the garden are.
    #[command(not_scriptable)]
    Edges(Edges),
    /// Sets how large the garden is.
    #[command(not_scriptable)]
    Size(BoardSize),
    /// Sets the maze to start at.
    #[command(not_scriptable, range = 1..=20)]
    Maze(u8),
    /// Sets the choices that the home page shows, for the next game. What is
    /// left out stays as it is.
    SetChoices {
        /// The way to play.
        way: Option<Mode>,
        /// The snake's speed, in Classic and the mazes.
        speed: Option<Speed>,
        /// What the sides of the garden are, in Classic.
        edges: Option<Edges>,
        /// How large the garden is, in Classic.
        garden: Option<BoardSize>,
        /// The maze to start at, from 1 to the highest one reached.
        maze: Option<u8>,
    },
    /// Sets how much moves beside the snakes.
    #[command(not_scriptable)]
    Effects(Effects),
    /// Has flowers open where the snake eats, or not.
    #[command(not_scriptable)]
    Flowers(bool),
    /// Has a press in the garden turn the snake, or not.
    #[command(not_scriptable)]
    Presses(bool),
    /// Sets one key for turning.
    #[command(internal)]
    Key {
        /// The way it turns.
        way: Steer,
        /// Whether it is the second key for it.
        second: bool,
        /// The key, or none.
        #[value]
        key: Option<KeyCode>,
    },
    /// Puts the first keys back.
    #[command(not_scriptable)]
    FirstKeys,
    /// Sets how fast the game goes, in percent.
    #[command(not_scriptable, range = 60..=100)]
    GameSpeed(u8),
    /// Sets the tries each maze has.
    #[command(not_scriptable, range = 3..=9)]
    Tries(u8),
    /// Has the sides of every garden lead round, or not.
    #[command(not_scriptable)]
    NoEdges(bool),
    /// Takes note that the help was offered.
    #[command(internal)]
    HelpWasOffered,
    /// Has the snake hold for a second before a crash, or not.
    #[command(not_scriptable)]
    StopBeforeCrash(bool),
}

impl Model for Preferences {
    type Command = PreferencesCommand;

    fn run(&mut self, command: PreferencesCommand, _: &mut ModelCx<Preferences>) {
        match command {
            PreferencesCommand::Mode(mode) => self.mode = mode,
            PreferencesCommand::Speed(speed) => self.speed = speed,
            PreferencesCommand::Edges(edges) => self.edges = edges,
            PreferencesCommand::Size(size) => self.size = size,
            PreferencesCommand::Maze(maze) => self.maze = maze,
            PreferencesCommand::SetChoices { way, speed, edges, garden, maze } => {
                self.mode = way.unwrap_or(self.mode);
                self.speed = speed.unwrap_or(self.speed);
                self.edges = edges.unwrap_or(self.edges);
                self.size = garden.unwrap_or(self.size);
                self.maze = maze.unwrap_or(self.maze).clamp(1, mazes::COUNT);
            }
            PreferencesCommand::Effects(effects) => self.effects = effects,
            PreferencesCommand::Flowers(flowers) => self.flowers = flowers,
            PreferencesCommand::Presses(presses) => self.presses = presses,
            PreferencesCommand::Key { way, second, key } => {
                self.keys.set(way, usize::from(second), key);
            }
            PreferencesCommand::FirstKeys => self.keys.reset(),
            PreferencesCommand::GameSpeed(speed) => self.help.speed = speed,
            PreferencesCommand::Tries(tries) => self.help.tries = tries,
            PreferencesCommand::NoEdges(on) => self.help.no_edges = on,
            PreferencesCommand::HelpWasOffered => self.help_was_offered = true,
            PreferencesCommand::StopBeforeCrash(on) => self.help.stop_before_crash = on,
        }
    }
}
