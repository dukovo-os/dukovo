// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person chose: the app's stored model [`Preferences`].
//!
//! It holds the choices of the home page, how the board looks, and the keys.
//! The home page and the Preferences window change it with
//! [`PreferencesCommand`], and each change acts at once.

use dukui::prelude::*;

use crate::rules::{Kind, Size};

/// The sizes the home page offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, CommandArg)]
pub enum BoardSize {
    /// 9 by 9.
    Small,
    /// 16 by 16.
    #[default]
    Medium,
    /// 30 by 16.
    Large,
    /// A size of the person's own.
    Yours,
}

/// How much moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum Effects {
    /// As the computer's own setting for motion says.
    #[default]
    AsComputer,
    /// All of it.
    Full,
    /// Nothing: a picture is simply there.
    Calm,
}

/// What a key does on the board. The arrows, Home and End always move the
/// ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum Act {
    /// Opens the tile with the ring.
    Open,
    /// Flags it.
    Flag,
    /// Moves the ring to the next closed tile beside an open one.
    Next,
}

impl Act {
    /// All three, as they are listed.
    pub const ALL: [Act; 3] = [Act::Open, Act::Flag, Act::Next];
}

/// What the person chose.
#[derive(Stored, Clone, Debug, PartialEq)]
#[stored(name = "preferences")]
pub struct Preferences {
    /// The size of a new board.
    pub size: BoardSize,
    /// What is promised about a new board.
    pub boards: Kind,
    /// The tiles across, the tiles down and the mines of the person's own
    /// size.
    pub columns: u8,
    /// See `columns`.
    pub rows: u8,
    /// See `columns`.
    pub mines: u16,
    /// Whether the picture shows through the open tiles.
    pub picture: bool,
    /// How much moves.
    pub effects: Effects,
    /// Whether a press flags and a right press opens.
    pub flag_mode: bool,
    /// The keys, by their place.
    pub keys: GameKeys<Act>,
}

impl Default for Preferences {
    fn default() -> Preferences {
        Preferences {
            size: BoardSize::Medium,
            boards: Kind::NoGuess,
            columns: 24,
            rows: 16,
            mines: 72,
            picture: true,
            effects: Effects::AsComputer,
            flag_mode: false,
            keys: GameKeys::new([(Act::Open, [KeyCode::Space, KeyCode::Enter])])
                .and([(Act::Flag, [KeyCode::KeyF]), (Act::Next, [KeyCode::KeyN])]),
        }
    }
}

impl Preferences {
    /// The board's size as the rules have it.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size_of(self.size)
    }

    /// The size the rules have for `size`, which for one's own is the
    /// nearest there is.
    #[must_use]
    pub fn size_of(&self, size: BoardSize) -> Size {
        let Preferences { columns, rows, mines, .. } = *self;
        match size {
            BoardSize::Small => Size::Small,
            BoardSize::Medium => Size::Medium,
            BoardSize::Large => Size::Large,
            BoardSize::Yours => Size::Custom { columns, rows, mines }.within_bounds(),
        }
    }

    /// Whether nothing moves.
    #[must_use]
    pub fn is_calm(&self) -> bool {
        match self.effects {
            Effects::AsComputer => system::accessibility().reduce_motion(),
            Effects::Full => false,
            Effects::Calm => true,
        }
    }

    /// Makes one's own size `columns` by `rows`, with as large a part of it
    /// mined as before.
    fn reshape(&mut self, columns: u8, rows: u8) {
        let tiles = |columns: u8, rows: u8| u32::from(columns) * u32::from(rows);
        let before = tiles(self.columns, self.rows).max(1);
        let mines = u32::from(self.mines) * tiles(columns, rows) + before / 2;
        (self.columns, self.rows) = (columns, rows);
        self.mines = u16::try_from(mines / before).unwrap_or(u16::MAX);
        self.hold();
    }

    /// Brings one's own size to the nearest there is.
    fn hold(&mut self) {
        if let Size::Custom { columns, rows, mines } = self.size_of(BoardSize::Yours) {
            (self.columns, self.rows, self.mines) = (columns, rows, mines);
        }
    }
}

/// What changes the preferences.
#[derive(Commands)]
#[commands(model = Preferences, prefix = "preferences")]
pub enum PreferencesCommand {
    /// Sets the size of a new board.
    #[command(not_scriptable)]
    Size(BoardSize),
    /// Sets what is promised about a new board.
    #[command(not_scriptable)]
    Boards(Kind),
    /// Sets the tiles across of a size of one's own.
    #[command(not_scriptable, range = 5..=40)]
    Columns(u8),
    /// Sets the tiles down of a size of one's own.
    #[command(not_scriptable, range = 5..=24)]
    Rows(u8),
    /// Sets the mines of a size of one's own: a tenth to a quarter of its
    /// tiles.
    #[command(not_scriptable, range = 3..=240)]
    Mines(u16),
    /// Sets the choices that the home page shows, for the next board. What
    /// is left out stays as it is.
    SetChoices {
        /// The size.
        size: Option<BoardSize>,
        /// What is promised about the board.
        boards: Option<Kind>,
        /// The tiles across of the size "yours", 5 to 40.
        columns: Option<u8>,
        /// The tiles down of the size "yours", 5 to 24.
        rows: Option<u8>,
        /// The mines of the size "yours", a tenth to a quarter of its tiles.
        mines: Option<u16>,
    },
    /// Has the picture show through the open tiles, or not.
    #[command(not_scriptable)]
    Picture(bool),
    /// Sets how much moves.
    #[command(not_scriptable)]
    Effects(Effects),
    /// Has a press flag and a right press open, or the other way round.
    #[command(not_scriptable)]
    FlagMode(bool),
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
}

impl Model for Preferences {
    type Command = PreferencesCommand;

    fn run(&mut self, command: PreferencesCommand, _: &mut ModelCx<Preferences>) {
        match command {
            PreferencesCommand::Size(size) => self.size = size,
            PreferencesCommand::Boards(boards) => self.boards = boards,
            PreferencesCommand::Columns(columns) => self.reshape(columns, self.rows),
            PreferencesCommand::Rows(rows) => self.reshape(self.columns, rows),
            PreferencesCommand::Mines(mines) => {
                self.mines = mines;
                self.hold();
            }
            PreferencesCommand::SetChoices { size, boards, columns, rows, mines } => {
                self.size = size.unwrap_or(self.size);
                self.boards = boards.unwrap_or(self.boards);
                if columns.is_some() || rows.is_some() {
                    self.reshape(columns.unwrap_or(self.columns), rows.unwrap_or(self.rows));
                }
                self.mines = mines.unwrap_or(self.mines);
                self.hold();
            }
            PreferencesCommand::Picture(picture) => self.picture = picture,
            PreferencesCommand::Effects(effects) => self.effects = effects,
            PreferencesCommand::FlagMode(on) => self.flag_mode = on,
            PreferencesCommand::Key { act, second, key } => {
                self.keys.set(act, usize::from(second), key);
            }
            PreferencesCommand::FirstKeys => self.keys.reset(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wider_board_keeps_its_share_of_mines() {
        let mut preferences = Preferences::default();
        preferences.reshape(12, 16);
        assert_eq!(preferences.mines, 36);
        preferences.reshape(40, 24);
        assert_eq!((preferences.columns, preferences.rows, preferences.mines), (40, 24, 180));
    }

    #[test]
    fn a_size_that_cannot_be_is_the_nearest_there_is() {
        let far = Preferences {
            size: BoardSize::Yours,
            columns: 200,
            rows: 1,
            mines: 9_999,
            ..Preferences::default()
        };
        assert_eq!(far.size(), Size::Custom { columns: 40, rows: 5, mines: 50 });
    }
}
