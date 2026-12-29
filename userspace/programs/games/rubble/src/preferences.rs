// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person chose: the app's stored model [`Preferences`].
//!
//! It holds the choices of the home page, how the mouse steers, how much
//! moves, the keys and the help with playing. The home page and the
//! Preferences window change it with [`PreferencesCommand`], and each change
//! acts at once.

use dukui::prelude::*;

use crate::app::Book;
use crate::levels;
use crate::rules::{Help, Speed};
use crate::world::Controls;

/// The slowest and the fastest the mouse moves the paddle, in percent of its
/// own motion.
pub(crate) const MOUSE_SPEEDS: std::ops::RangeInclusive<u16> = 40..=300;

/// What is played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum Mode {
    /// The 24 levels in four places.
    #[default]
    Journey,
    /// The walls that the person built, opened or was given.
    Walls,
}

/// How much moves beside the ball.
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

/// What a key does while the ball flies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum Act {
    /// Moves the paddle to the left.
    Left,
    /// Moves the paddle to the right.
    Right,
    /// Sends the ball.
    Send,
    /// Makes the steps of the other two small while it is held.
    SmallSteps,
}

impl Act {
    /// All of them, as they are listed.
    pub const ALL: [Act; 4] = [Act::Left, Act::Right, Act::Send, Act::SmallSteps];
}

/// What the person chose.
#[derive(Stored, Clone, Debug, PartialEq)]
#[stored(name = "preferences", check = Preferences::is_sound)]
pub struct Preferences {
    /// What is played.
    pub mode: Mode,
    /// The ball's speed.
    pub speed: Speed,
    /// The level to start at, from 1.
    pub level: u8,
    /// How far the paddle goes for the mouse's own motion, in percent.
    pub mouse_speed: u16,
    /// Whether the pointer is held while the person plays.
    pub holds_pointer: bool,
    /// Whether the paddle sends a ball toward the last bricks after a while.
    pub finds_last: bool,
    /// The help with playing.
    pub help: Help,
    /// Whether the help was offered, which happens once.
    pub help_was_offered: bool,
    /// How much moves beside the ball.
    pub effects: Effects,
    /// The keys, by their place.
    pub keys: GameKeys<Act>,
}

impl Default for Preferences {
    fn default() -> Preferences {
        Preferences {
            mode: Mode::Journey,
            speed: Speed::Normal,
            level: 1,
            mouse_speed: 100,
            holds_pointer: true,
            finds_last: true,
            help: Help::default(),
            help_was_offered: false,
            effects: Effects::AsComputer,
            keys: GameKeys::new([
                (Act::Left, [KeyCode::ArrowLeft, KeyCode::KeyA]),
                (Act::Right, [KeyCode::ArrowRight, KeyCode::KeyD]),
                (Act::Send, [KeyCode::Space, KeyCode::ArrowUp]),
                (Act::SmallSteps, [KeyCode::ShiftLeft, KeyCode::ShiftRight]),
            ]),
        }
    }
}

impl Preferences {
    /// Which keys do what, and how the mouse steers.
    pub(crate) fn controls(&self) -> Controls {
        let keys = |act| self.keys.places(act).into_iter().flatten().collect();
        Controls {
            left: keys(Act::Left),
            right: keys(Act::Right),
            send: keys(Act::Send),
            small_steps: keys(Act::SmallSteps),
            mouse_speed: f64::from(self.mouse_speed) / 100.0,
        }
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

    /// Whether what is chosen is on offer: the file may have been edited.
    fn is_sound(&self) -> bool {
        (1..=levels::COUNT).contains(&self.level)
            && MOUSE_SPEEDS.contains(&self.mouse_speed)
            && self.help == self.help.within_bounds()
    }
}

/// What changes the preferences.
#[derive(Commands)]
#[commands(model = Preferences, prefix = "preferences")]
pub enum PreferencesCommand {
    /// Sets what is played.
    #[command(not_scriptable)]
    Mode(Mode),
    /// Sets the ball's speed.
    #[command(not_scriptable)]
    Speed(Speed),
    /// Sets the level to start at.
    #[command(not_scriptable, range = 1..=24)]
    Level(u8),
    /// Sets the choices that the home page shows, for the next game. What is
    /// left out stays as it is.
    SetChoices {
        /// What is played.
        way: Option<Mode>,
        /// The ball's speed.
        speed: Option<Speed>,
        /// The level to start at, from 1 to the highest one reached.
        level: Option<u8>,
    },
    /// Sets how far the paddle goes for the mouse's own motion, in percent.
    #[command(not_scriptable, range = 40..=300)]
    MouseSpeed(u16),
    /// Holds the pointer while the person plays, or not.
    #[command(not_scriptable)]
    HoldsPointer(bool),
    /// Has the paddle send a ball toward the last bricks after a while, or
    /// not.
    #[command(not_scriptable)]
    FindsLast(bool),
    /// Sets how much moves beside the ball.
    #[command(not_scriptable)]
    Effects(Effects),
    /// Sets one key.
    #[command(internal)]
    Key {
        /// What it does.
        act: Act,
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
    /// Sets the lives a game begins with.
    #[command(not_scriptable, range = 3..=9)]
    Lives(u8),
    /// Has the ball bounce off the ground, or not.
    #[command(not_scriptable)]
    SolidGround(bool),
    /// Makes the paddle half again as wide, or not.
    #[command(not_scriptable)]
    WidePaddle(bool),
    /// Takes note that the help was offered.
    #[command(internal)]
    HelpWasOffered,
}

impl Model for Preferences {
    type Command = PreferencesCommand;

    fn command_state(&self, command: &PreferencesCommand) -> CommandState {
        let PreferencesCommand::SetChoices { level: Some(level), .. } = command else {
            return CommandState::available();
        };
        let book: Shared<Book> = Shared::of_app();
        if (1..=book.get().results.reached).contains(level) {
            CommandState::available()
        } else {
            CommandState::unavailable(t!("level-not-reached"))
        }
    }

    fn run(&mut self, command: PreferencesCommand, _: &mut ModelCx<Preferences>) {
        match command {
            PreferencesCommand::Mode(mode) => self.mode = mode,
            PreferencesCommand::Speed(speed) => self.speed = speed,
            PreferencesCommand::Level(level) => self.level = level,
            PreferencesCommand::SetChoices { way, speed, level } => {
                self.mode = way.unwrap_or(self.mode);
                self.speed = speed.unwrap_or(self.speed);
                self.level = level.unwrap_or(self.level);
            }
            PreferencesCommand::MouseSpeed(percent) => self.mouse_speed = percent,
            PreferencesCommand::HoldsPointer(on) => self.holds_pointer = on,
            PreferencesCommand::FindsLast(on) => self.finds_last = on,
            PreferencesCommand::Effects(effects) => self.effects = effects,
            PreferencesCommand::Key { act, second, key } => {
                self.keys.set(act, usize::from(second), key);
            }
            PreferencesCommand::FirstKeys => self.keys.reset(),
            PreferencesCommand::GameSpeed(speed) => self.help.speed = speed,
            PreferencesCommand::Lives(lives) => self.help.lives = lives,
            PreferencesCommand::SolidGround(on) => self.help.solid_ground = on,
            PreferencesCommand::WidePaddle(on) => self.help.wide_paddle = on,
            PreferencesCommand::HelpWasOffered => self.help_was_offered = true,
        }
    }
}
