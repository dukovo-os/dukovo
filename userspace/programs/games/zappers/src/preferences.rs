// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person chose: the app's stored model [`Preferences`].
//!
//! It holds the speed, how the sky looks, the keys and the help with playing.
//! The home page and the Preferences window change it with
//! [`PreferencesCommand`], and each change acts at once, also in a game that
//! is under way.

use dukui::prelude::*;

use crate::rules::{Help, Speed};

/// How much moves beside the game.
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

/// What a key does while a game goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum Action {
    /// Flies to the left.
    Left,
    /// Flies to the right.
    Right,
    /// Flies up.
    Up,
    /// Flies down.
    Down,
    /// Flies slowly while it is held.
    Slowly,
    /// Fires while it is held.
    Fire,
    /// Sends the Zap.
    Zap,
    /// Pauses the game.
    Pause,
}

impl Action {
    /// All of them, as they are listed.
    pub const ALL: [Action; 8] = [
        Action::Left,
        Action::Right,
        Action::Up,
        Action::Down,
        Action::Slowly,
        Action::Fire,
        Action::Zap,
        Action::Pause,
    ];
}

/// The slowest and the fastest that the ship follows the mouse, in percent.
pub const MOUSE_SPEEDS: std::ops::RangeInclusive<u8> = 50..=200;

/// What the person chose.
#[derive(Stored, Clone, Debug, PartialEq)]
#[stored(name = "preferences", check = Preferences::is_sound)]
pub struct Preferences {
    /// The speed of the next game.
    pub speed: Speed,
    /// The help with playing.
    pub help: Help,
    /// Whether the help was offered, which happens once.
    pub help_was_offered: bool,
    /// Whether what is dangerous has a white edge.
    pub outlines: bool,
    /// How much moves beside the game.
    pub effects: Effects,
    /// Whether the game shows 30 frames a second, for a computer that is to
    /// use little power.
    pub few_frames: bool,
    /// How far the ship goes with the mouse, in percent.
    pub mouse_speed: u8,
    /// Whether the ship fires while the key or the button is held; else one
    /// press starts it and the next stops it.
    pub hold_to_fire: bool,
    /// The keys, by their place.
    pub keys: GameKeys<Action>,
}

impl Default for Preferences {
    fn default() -> Preferences {
        Preferences {
            speed: Speed::Normal,
            help: Help::default(),
            help_was_offered: false,
            outlines: false,
            effects: Effects::AsComputer,
            few_frames: false,
            mouse_speed: 100,
            hold_to_fire: true,
            keys: GameKeys::new([
                (Action::Left, [KeyCode::ArrowLeft, KeyCode::KeyA]),
                (Action::Right, [KeyCode::ArrowRight, KeyCode::KeyD]),
                (Action::Up, [KeyCode::ArrowUp, KeyCode::KeyW]),
                (Action::Down, [KeyCode::ArrowDown, KeyCode::KeyS]),
            ])
            .and([
                (Action::Slowly, [KeyCode::ShiftLeft]),
                (Action::Fire, [KeyCode::Space]),
                (Action::Zap, [KeyCode::KeyX]),
                (Action::Pause, [KeyCode::KeyP]),
            ]),
        }
    }
}

impl Preferences {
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
        MOUSE_SPEEDS.contains(&self.mouse_speed)
            && Help::SPEEDS.contains(&self.help.speed)
            && Help::SHIPS.contains(&self.help.ships)
    }
}

/// What changes the preferences.
#[derive(Commands)]
#[commands(model = Preferences, prefix = "preferences")]
pub enum PreferencesCommand {
    /// Sets the speed of the next game.
    #[command(not_scriptable)]
    Speed(Speed),
    /// Sets the choices that the home page shows, for the next game. What is
    /// left out stays as it is.
    SetChoices {
        /// The speed of the drones and their shots.
        speed: Option<Speed>,
    },
    /// Sets how much moves beside the game.
    #[command(not_scriptable)]
    Effects(Effects),
    /// Gives what is dangerous a white edge, or not.
    #[command(not_scriptable)]
    Outlines(bool),
    /// Shows 30 frames a second, or as many as the display does.
    #[command(not_scriptable)]
    FewFrames(bool),
    /// Sets how far the ship goes with the mouse, in percent.
    #[command(not_scriptable, range = 50..=200)]
    MouseSpeed(u8),
    /// Has the ship fire while the key is held, or from one press to the
    /// next.
    #[command(not_scriptable)]
    HoldToFire(bool),
    /// Sets one key.
    #[command(internal)]
    Key {
        /// What it does.
        action: Action,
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
    /// Sets the ships a game begins with.
    #[command(not_scriptable, range = 3..=9)]
    Ships(u8),
    /// Has the ship fire by itself whenever something is ahead, or not.
    #[command(not_scriptable)]
    FireByItself(bool),
    /// Has nothing hit the ship, or not.
    #[command(not_scriptable)]
    NothingHits(bool),
    /// Takes note that the help was offered.
    #[command(internal)]
    HelpWasOffered,
}

impl Model for Preferences {
    type Command = PreferencesCommand;

    fn run(&mut self, command: PreferencesCommand, _: &mut ModelCx<Preferences>) {
        match command {
            PreferencesCommand::Speed(speed) => self.speed = speed,
            PreferencesCommand::SetChoices { speed } => self.speed = speed.unwrap_or(self.speed),
            PreferencesCommand::Effects(effects) => self.effects = effects,
            PreferencesCommand::Outlines(on) => self.outlines = on,
            PreferencesCommand::FewFrames(on) => self.few_frames = on,
            PreferencesCommand::MouseSpeed(percent) => self.mouse_speed = percent,
            PreferencesCommand::HoldToFire(on) => self.hold_to_fire = on,
            PreferencesCommand::Key { action, second, key } => {
                self.keys.set(action, usize::from(second), key);
            }
            PreferencesCommand::FirstKeys => self.keys.reset(),
            PreferencesCommand::GameSpeed(speed) => self.help.speed = speed,
            PreferencesCommand::Ships(ships) => self.help.ships = ships,
            PreferencesCommand::FireByItself(on) => self.help.fire_by_itself = on,
            PreferencesCommand::NothingHits(on) => self.help.nothing_hits = on,
            PreferencesCommand::HelpWasOffered => self.help_was_offered = true,
        }
    }
}
