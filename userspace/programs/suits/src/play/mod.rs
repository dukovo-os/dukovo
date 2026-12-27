// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game's state machine: the menu, the table, and what leads from one
//! to the other.
//!
//! [`Play`] holds the statistics and the choices, the game under way (a
//! [`Board`]) and the deal being found on a thread of its own. Everything
//! reaches it as a method call: a key, the pointer, the passing of time
//! ([`Play::advance`]). What it asks of the window it queues as
//! [`Request`]s, and whether the picture changed as a flag, for
//! [`crate::desktop`] to answer. Time is the game's own clock, a
//! [`Duration`] the caller moves forward, so the tests need no waiting.

pub mod menu;
pub mod table;

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use game_kit::keys::Key;
use game_kit::random::Random;

use crate::klondike::Options;
use crate::layout::{Frame, MenuPlan, Row, StripButton};
use crate::records::{Choices, Game, Records, Saved};
use crate::rules::PileId;
use crate::said;
use crate::session::{Deal, Kind, Session};
use crate::solver;

pub use menu::MenuRow;
pub use table::{Board, CardKind, Ctx, EndCard, Exit, Held, Phase};

/// How often the deal being found is looked at.
const POLL: Duration = Duration::from_millis(30);

/// What is on the screen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Screen {
    /// The menu.
    Menu,
    /// The table, or the empty table of a deal being found.
    Table,
}

/// What the game asks of the window.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    /// Leave the program.
    Quit,
    /// Fill the screen, or go back to a window.
    ToggleFullScreen,
    /// Save the statistics.
    SaveRecords,
    /// Save the game under way.
    SaveGame,
    /// Tell the screen reader.
    Say(String),
}

/// A Klondike deal being found on a thread of its own.
#[derive(Debug)]
pub struct Dealing {
    found: Receiver<u64>,
    options: Options,
    /// When the search began.
    pub since: Duration,
}

/// The game.
#[derive(Debug)]
pub struct Play {
    records: Records,
    random: Random,
    seed: Option<u64>,
    size: (f32, f32),
    time: Duration,
    screen: Screen,
    focus: usize,
    board: Option<Board>,
    dealing: Option<Dealing>,
    requests: Vec<Request>,
    redraw: bool,
    ctrl: bool,
    away: bool,
}

impl Play {
    /// The game with `records`, resuming `saved` if the rules take it, in
    /// a window of `size` units. The first deal uses `seed`, when there is
    /// one.
    #[must_use]
    pub fn new(
        records: Records,
        saved: Option<Game>,
        random: Random,
        seed: Option<u64>,
        size: (f32, f32),
    ) -> Play {
        let mut play = Play {
            records,
            random,
            seed,
            size,
            time: Duration::ZERO,
            screen: Screen::Menu,
            focus: 0,
            board: None,
            dealing: None,
            requests: Vec::new(),
            redraw: true,
            ctrl: false,
            away: false,
        };
        if let Some(game) = saved {
            play.restore(&game);
        }
        play.focus = play.rows().iter().position(|row| *row == MenuRow::Resume).unwrap_or(0);
        play
    }

    /// Brings back the game `game` keeps, if the rules take its moves.
    fn restore(&mut self, game: &Game) {
        let Some(session) = Session::replay(game.deal, &game.done, &game.undone) else { return };
        let ctx = Ctx {
            records: &mut self.records,
            requests: &mut self.requests,
            redraw: &mut self.redraw,
            size: self.size,
            now: self.time,
        };
        self.board =
            Some(Board::new(session, Duration::from_secs(u64::from(game.seconds)), false, &ctx));
    }

    /// Starts the game `session`, which a test set up by hand.
    #[cfg(test)]
    pub(crate) fn start_with(&mut self, session: Session) {
        let ctx = Ctx {
            records: &mut self.records,
            requests: &mut self.requests,
            redraw: &mut self.redraw,
            size: self.size,
            now: self.time,
        };
        self.board = Some(Board::new(session, Duration::ZERO, false, &ctx));
        self.screen = Screen::Table;
    }

    /// Runs `act` on the board, if there is one.
    fn on_board<R>(&mut self, act: impl FnOnce(&mut Board, &mut Ctx<'_>) -> R) -> Option<R> {
        let board = self.board.as_mut()?;
        let mut ctx = Ctx {
            records: &mut self.records,
            requests: &mut self.requests,
            redraw: &mut self.redraw,
            size: self.size,
            now: self.time,
        };
        Some(act(board, &mut ctx))
    }

    fn say(&mut self, words: impl Into<String>) {
        self.requests.push(Request::Say(words.into()));
    }

    /// What is on the screen.
    #[must_use]
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// The statistics and choices.
    #[must_use]
    pub fn records(&self) -> &Records {
        &self.records
    }

    /// The statistics and choices, for saving.
    pub fn records_mut(&mut self) -> &mut Records {
        &mut self.records
    }

    /// The menu's choices.
    #[must_use]
    pub fn choices(&self) -> &Choices {
        &self.records.last
    }

    /// The game under way.
    #[must_use]
    pub fn board(&self) -> Option<&Board> {
        self.board.as_ref()
    }

    /// The deal being found, if one is.
    #[must_use]
    pub fn dealing(&self) -> Option<&Dealing> {
        self.dealing.as_ref()
    }

    /// The window's size in units.
    #[must_use]
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// The game's own clock.
    #[must_use]
    pub fn time(&self) -> Duration {
        self.time
    }

    /// The menu's rows as they are now.
    #[must_use]
    pub fn rows(&self) -> Vec<MenuRow> {
        menu::rows(self.records.last.game, self.board.is_some())
    }

    /// The number of the row that has the keyboard.
    #[must_use]
    pub fn focus(&self) -> usize {
        self.focus.min(self.rows().len().saturating_sub(1))
    }

    /// Where the menu's parts stand.
    #[must_use]
    pub fn menu_plan(&self) -> MenuPlan {
        let shapes: Vec<Row> =
            self.rows().iter().map(|row| row.shape(&self.records.last)).collect();
        MenuPlan::new(self.size, &shapes)
    }

    /// What the menu says of `row`: its name, its choice and its place.
    #[must_use]
    pub fn row_words(&self, row: MenuRow) -> String {
        let choices = &self.records.last;
        if row.is_button() {
            return row.label().to_owned();
        }
        let chips = row.chips(choices);
        let at = row.selected(choices);
        let name = chips.get(at).cloned().unwrap_or_default();
        let mut said = said::row(row.label(), &name, at + 1, chips.len());
        if row == MenuRow::Games {
            let stat = self.records.stat(&choices.stat_key());
            said.push_str(&format!(", {}", said::tile_stats(&stat)));
        }
        said
    }

    /// Whether the picture changed since last asked; clears the flag.
    pub fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.redraw)
    }

    /// What the game asked of the window since last asked.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// The game under way as `game.json` keeps it: empty when none is.
    #[must_use]
    pub fn saved_game(&self) -> Saved {
        Saved::now(self.board.as_ref().and_then(Board::saved))
    }

    /// The time the game next has something to do on its own.
    #[must_use]
    pub fn due(&self) -> Option<Duration> {
        let board = self.board.as_ref().filter(|_| self.screen == Screen::Table);
        let looking = self.dealing.as_ref().map(|_| self.time + POLL);
        [board.and_then(|board| board.due(self.time)), looking].into_iter().flatten().min()
    }

    /// Whether cards move on the screen.
    #[must_use]
    pub fn animating(&self) -> bool {
        self.screen == Screen::Table
            && self.board.as_ref().is_some_and(|board| board.animating(self.time))
    }

    /// Moves the game's clock to `to` and does what is due.
    pub fn advance(&mut self, to: Duration) {
        self.time = self.time.max(to);
        if let Some(dealing) = &self.dealing {
            match dealing.found.try_recv() {
                Ok(seed) => {
                    let options = dealing.options;
                    self.dealing = None;
                    self.start(Deal::Klondike { seed, options });
                }
                Err(TryRecvError::Disconnected) => {
                    let options = dealing.options;
                    self.dealing = None;
                    let seed = self.next_seed();
                    self.start(Deal::Klondike { seed, options });
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let now = self.time;
        self.on_board(|board, ctx| board.advance(now, ctx));
        if self.animating() {
            self.redraw = true;
        }
    }

    /// The window is `width` by `height` units now.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.size = (width, height);
        self.redraw = true;
    }

    fn next_seed(&mut self) -> u64 {
        self.seed.take().unwrap_or_else(|| {
            let high = u64::from(self.random.next_u32());
            (high << 32) | u64::from(self.random.next_u32())
        })
    }

    /// Deals a new game of the chosen kind.
    pub fn new_deal(&mut self) {
        if let Some(board) = self.board.take() {
            board.abandon(&mut self.records);
        }
        self.dealing = None;
        let seed = self.next_seed();
        let choices = self.records.last;
        let deal = choices.deal(seed);
        self.requests.push(Request::SaveRecords);
        match deal {
            Deal::Klondike { options, .. } if choices.winnable => {
                let (send, found) = mpsc::channel();
                let draw = options.draw;
                std::thread::spawn(move || {
                    let _ = send.send(solver::deal_winnable(seed, draw));
                });
                self.dealing = Some(Dealing { found, options, since: self.time });
                self.screen = Screen::Table;
                self.redraw = true;
            }
            _ => self.start(deal),
        }
    }

    /// Starts a game of `deal`.
    fn start(&mut self, deal: Deal) {
        let session = Session::new(deal).or_else(|| {
            let kind = match deal {
                Deal::FreeCell { cells, .. } => Deal::FreeCell { number: 1, cells },
                other => other,
            };
            Session::new(kind)
        });
        let Some(session) = session else {
            self.go_menu();
            return;
        };
        let title = said::game_title(session.deal());
        let ctx = Ctx {
            records: &mut self.records,
            requests: &mut self.requests,
            redraw: &mut self.redraw,
            size: self.size,
            now: self.time,
        };
        let mut board = Board::new(session, Duration::ZERO, true, &ctx);
        board.away = self.away;
        self.board = Some(board);
        self.screen = Screen::Table;
        self.redraw = true;
        self.say(format!("{title}, dealt"));
        self.requests.push(Request::SaveGame);
    }

    /// Deals the game under way again from its start.
    fn restart(&mut self) {
        let Some(board) = self.board.take() else { return };
        board.abandon(&mut self.records);
        self.start(*board.session.deal());
    }

    /// Goes to the menu.
    pub fn go_menu(&mut self) {
        self.screen = Screen::Menu;
        self.dealing = None;
        self.redraw = true;
        self.focus = self.rows().iter().position(|row| *row == MenuRow::Resume).unwrap_or(0);
        self.requests.push(Request::SaveGame);
        self.requests.push(Request::SaveRecords);
    }

    /// Goes back to the game under way.
    fn resume(&mut self) {
        if self.board.is_some() {
            self.screen = Screen::Table;
            self.redraw = true;
        }
    }

    /// The window asked to close: save and quit.
    pub fn close(&mut self) {
        self.requests.push(Request::SaveGame);
        self.requests.push(Request::SaveRecords);
        self.requests.push(Request::Quit);
    }

    /// Does what the board's answer says.
    fn exit(&mut self, exit: Option<Exit>) {
        match exit {
            Some(Exit::Menu) => self.go_menu(),
            Some(Exit::New) => self.new_deal(),
            Some(Exit::Restart) => self.restart(),
            None => {}
        }
    }

    /// The window lost the keyboard or is out of sight, or is back.
    pub fn set_away(&mut self, away: bool) {
        self.away = away;
        if away {
            self.ctrl = false;
        }
        self.on_board(|board, ctx| board.set_away(away, ctx));
    }

    /// A key went down.
    pub fn key_down(&mut self, key: Key) {
        if key == Key::LEFT_CTRL || key == Key::RIGHT_CTRL {
            self.ctrl = true;
            return;
        }
        if key == Key::F11 {
            self.requests.push(Request::ToggleFullScreen);
            return;
        }
        match self.screen {
            Screen::Menu => self.menu_key(key),
            Screen::Table => {
                if self.board.is_none() {
                    if key == Key::ESCAPE {
                        self.go_menu();
                    }
                    return;
                }
                let ctrl = self.ctrl;
                let exit = self.on_board(|board, ctx| board.key_down(key, ctrl, ctx)).flatten();
                self.exit(exit);
            }
        }
    }

    /// A key came up.
    pub fn key_up(&mut self, key: Key) {
        if key == Key::LEFT_CTRL || key == Key::RIGHT_CTRL {
            self.ctrl = false;
        }
    }

    fn menu_key(&mut self, key: Key) {
        let rows = self.rows();
        let at = self.focus();
        let row = rows[at];
        match key {
            Key::UP | Key::DOWN => {
                let count = rows.len();
                self.focus =
                    if key == Key::UP { (at + count - 1) % count } else { (at + 1) % count };
            }
            Key::LEFT | Key::RIGHT if !row.is_button() => {
                let step = if key == Key::LEFT { -1 } else { 1 };
                let far = self.ctrl;
                row.step(&mut self.records.last, step, far);
                self.after_choice(row);
            }
            Key::SPACE if !row.is_button() => {
                let choices = &mut self.records.last;
                let count = row.chips(choices).len();
                let next = (row.selected(choices) + 1) % count.max(1);
                row.pick(choices, next);
                self.after_choice(row);
            }
            Key::ENTER | Key::KEYPAD_ENTER | Key::SPACE => self.activate(row),
            Key::ESCAPE => self.resume(),
            _ => {}
        }
        self.redraw = true;
    }

    /// Notes a choice made. Nothing is said here: the reader hears the
    /// choice from the tree, whose focus moves to it.
    fn after_choice(&mut self, row: MenuRow) {
        self.redraw = true;
        if row == MenuRow::Games {
            self.focus = 0;
        }
    }

    /// Makes choice `index` of `row`, as a click or the reader's press does.
    pub fn pick(&mut self, row: MenuRow, index: usize) {
        if self.screen != Screen::Menu {
            return;
        }
        if let Some(at) = self.rows().iter().position(|one| *one == row) {
            self.focus = at;
        }
        row.pick(&mut self.records.last, index);
        self.after_choice(row);
    }

    /// Does what Enter does on `row`.
    pub fn activate(&mut self, row: MenuRow) {
        match row {
            MenuRow::Resume => self.resume(),
            MenuRow::Quit => self.close(),
            _ => self.new_deal(),
        }
    }

    /// The left button went down at (`x`, `y`).
    pub fn pointer_pressed(&mut self, x: f32, y: f32) {
        match self.screen {
            Screen::Menu => self.menu_press(x, y),
            Screen::Table => {
                let exit = self.on_board(|board, ctx| board.pressed(x, y, ctx)).flatten();
                self.exit(exit);
            }
        }
    }

    fn menu_press(&mut self, x: f32, y: f32) {
        let rows = self.rows();
        let plan = self.menu_plan();
        if let Some(index) = plan.tiles.iter().position(|tile| tile.contains(x, y)) {
            self.pick(MenuRow::Games, index);
            return;
        }
        for (row, (_, frames)) in rows.iter().zip(&plan.rows) {
            let Some(index) = frames.iter().position(|frame: &Frame| frame.contains(x, y)) else {
                continue;
            };
            if row.is_button() {
                self.activate(*row);
            } else {
                self.pick(*row, index);
            }
            return;
        }
    }

    /// The pointer moved to (`x`, `y`).
    pub fn pointer_moved(&mut self, x: f32, y: f32) {
        if self.screen == Screen::Table {
            self.on_board(|board, ctx| board.moved(x, y, ctx));
        }
    }

    /// The left button came up at (`x`, `y`).
    pub fn pointer_released(&mut self, x: f32, y: f32) {
        if self.screen == Screen::Table {
            self.on_board(|board, ctx| board.released(x, y, ctx));
        }
    }

    /// The right button went down at (`x`, `y`).
    pub fn pointer_secondary(&mut self, x: f32, y: f32) {
        if self.screen == Screen::Table {
            self.on_board(|board, ctx| board.secondary(x, y, ctx));
        }
    }

    /// Presses the strip's button `button`.
    pub fn press_strip(&mut self, button: StripButton) {
        if self.screen == Screen::Table {
            let exit = self.on_board(|board, ctx| board.strip_press(button, ctx)).flatten();
            self.exit(exit);
        }
    }

    /// Presses a pile as the reader does, taking `depth` cards.
    pub fn press_pile(&mut self, pile: PileId, depth: usize) {
        if self.screen == Screen::Table {
            self.on_board(|board, ctx| board.press_pile(pile, depth, ctx));
        }
    }

    /// Presses button number `index` of the card over the table.
    pub fn press_card_button(&mut self, index: usize) {
        if self.screen == Screen::Table {
            let exit = self.on_board(|board, ctx| board.press_card(index, ctx)).flatten();
            self.exit(exit);
        }
    }

    /// The kind of game of the menu's choice.
    #[must_use]
    pub fn chosen(&self) -> Kind {
        self.records.last.game
    }
}

#[cfg(test)]
mod tests;
