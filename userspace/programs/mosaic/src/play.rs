// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens of Mine Mosaic and how input moves between them: playing,
//! paused, the menu, a board won and a board lost.
//!
//! [`Play`] is everything the window's loop talks to. It takes keys by
//! their place ([`Key`]) and the pointer as places in window units, and
//! hands the loop what it should do ([`Request`]): quit, change to or
//! from full screen, resize the window to a new board, save the records,
//! or tell the screen reader something. It knows where each tile, menu
//! row and button lies from the same [`Layout`] the painter draws with, so
//! a click lands on what the person sees.
//!
//! There is no running clock of steps. The game wakes for input, for the
//! short effects (tiles lifting away outward from an uncover, one band of
//! light across a won board) and once a second for the strip's time.
//! [`Play::due`] says when. The time of play counts tenths of a second
//! from the first uncover, from the steady clock the loop passes in
//! through [`Play::advance`], and stops while paused, won or lost. When a
//! click or a key does nothing, start with `Play::key_down` and
//! `Play::pointer_pressed`.

use std::time::{Duration, Instant};

use game_kit::keys::Key;
use game_kit::random::Random;
use game_kit::window::Button;

use crate::board::{Board, Kind, Shape, Shown, Size, State, Tile};
use crate::look::HUE_PAIRS;
use crate::paint::{self, Layout};
use crate::records::{Choices, Records, SizeChoice, Standing};
use crate::said;

/// How long one tile takes to lift away.
const LIFT: Duration = Duration::from_millis(140);
/// How much later each step of distance from the click lifts, and the
/// most delay a tile gets, so that every lift ends within a third of a
/// second.
const LIFT_STAGGER: Duration = Duration::from_millis(18);
const LIFT_DELAY_MOST: Duration = Duration::from_millis(160);
/// How long the band of light takes to cross a won board.
const BAND: Duration = Duration::from_millis(700);
/// How long a frame of an effect lasts.
const FRAME: Duration = Duration::from_millis(16);

/// What the window shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Screen {
    /// A board is being played.
    Playing,
    /// The board is covered and the clock stopped.
    Paused,
    /// The menu card is over the board.
    Menu,
    /// The board is cleared and its card shows.
    Won,
    /// A mine was hit and its card shows.
    Lost,
}

/// A row of the menu, from top to bottom.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuRow {
    /// Small, Medium, Large or Custom.
    Size,
    /// Custom's width.
    Wide,
    /// Custom's height.
    High,
    /// Custom's mines.
    Mines,
    /// Classic or No-guess.
    Boards,
    /// Full or Calm.
    Effects,
    /// The New board button.
    NewBoard,
    /// The Quit button.
    Quit,
}

impl MenuRow {
    /// The rows from top to bottom.
    pub const ALL: [MenuRow; 8] = [
        MenuRow::Size,
        MenuRow::Wide,
        MenuRow::High,
        MenuRow::Mines,
        MenuRow::Boards,
        MenuRow::Effects,
        MenuRow::NewBoard,
        MenuRow::Quit,
    ];

    /// Whether the row is one of Custom's numbers.
    #[must_use]
    pub const fn is_number(self) -> bool {
        matches!(self, MenuRow::Wide | MenuRow::High | MenuRow::Mines)
    }
}

/// What the menu has chosen.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Menu {
    /// The row that has the keyboard.
    pub focus: MenuRow,
    /// The choices, which are the records' last choices too.
    pub choices: Choices,
}

impl Menu {
    /// The shape the choices make: a size's own, or Custom's.
    #[must_use]
    pub fn shape(&self) -> Shape {
        match self.choices.size.size() {
            Some(size) => size.shape(),
            None => Shape {
                width: self.choices.width,
                height: self.choices.height,
                mines: self.choices.mines,
            },
        }
    }
}

/// What the window's loop should do.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    /// Close the window.
    Quit,
    /// Go to full screen, or back from it.
    ToggleFullScreen,
    /// Save the records, which changed.
    SaveRecords,
    /// Tell the screen reader this, if one is listening.
    Say(String),
    /// Ask the window for this size in units, since the board's size
    /// changed.
    Resize((i32, i32)),
}

/// What a card says.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Card {
    /// The title.
    pub title: String,
    /// The line under it.
    pub subtitle: String,
    /// The big time, if the card has one.
    pub big: Option<String>,
    /// The badge for a new best, if the card has one.
    pub badge: Option<String>,
    /// The labels of the buttons, the first the default.
    pub buttons: Vec<&'static str>,
    /// What each button is named for the screen reader.
    pub names: Vec<&'static str>,
}

/// How a game ended, for its card.
#[derive(Clone, Copy, Debug, Default)]
struct Ending {
    tenths: u32,
    new_best: bool,
}

/// The game's screens.
#[derive(Debug)]
pub struct Play {
    screen: Screen,
    menu: Menu,
    records: Records,
    random: Random,
    board: Board,
    /// The size the board was made for, which may differ from the menu's
    /// while Custom's numbers are being changed.
    board_size: SizeChoice,
    /// Which pair of neighboring hues the board's tiles take.
    pair: usize,
    cursor: Tile,
    pointed: Option<Tile>,
    /// Whether the pointer has been seen in the window since it last came
    /// in: the place it comes in at is where it already was, perhaps
    /// before the window opened under it, so only a move after that
    /// takes the cursor.
    pointer_seen: bool,
    window: (i32, i32),
    now: Instant,
    day: u32,
    /// When the clock last started running, and the time it had counted
    /// before.
    running_since: Option<Instant>,
    banked: Duration,
    /// Whether the player has made a move on this board, which starts the
    /// clock.
    begun: bool,
    /// Whether this is the board played a second time, which keeps no
    /// best time.
    replayed: bool,
    /// Whether Custom's numbers changed since the board was made.
    custom_changed: bool,
    ending: Ending,
    /// When each tile starts to lift, by tile index, while it is lifting.
    lifts: Vec<Option<Instant>>,
    lifting: usize,
    band: Option<Instant>,
    shift: bool,
    /// Which of the card's buttons has the keyboard.
    card_focus: usize,
    /// The second of play last drawn in the strip.
    shown_second: u32,
    requests: Vec<Request>,
    redraw: bool,
}

impl Play {
    /// The game on a board made from the choices in `records`. Boards are
    /// laid with `random`, so a seed gives the same boards in the same
    /// order. `window` is the window's size in units.
    ///
    /// # Panics
    ///
    /// Never in practice: the boards it makes have shapes the board accepts.
    #[must_use]
    pub fn new(
        records: Records,
        random: Random,
        window: (i32, i32),
        now: Instant,
        day: u32,
    ) -> Play {
        let mut choices = records.last;
        normalize(&mut choices);
        let menu = Menu { focus: MenuRow::Size, choices };
        let mut play = Play {
            screen: Screen::Playing,
            menu,
            records,
            random,
            board: Board::new(Size::Medium.shape(), Kind::NoGuess)
                .expect("the medium size is valid"),
            board_size: choices.size,
            pair: 0,
            cursor: Tile { x: 0, y: 0 },
            pointed: None,
            pointer_seen: false,
            window,
            now,
            day,
            running_since: None,
            banked: Duration::ZERO,
            begun: false,
            replayed: false,
            custom_changed: false,
            ending: Ending::default(),
            lifts: Vec::new(),
            lifting: 0,
            band: None,
            shift: false,
            card_focus: 0,
            shown_second: 0,
            requests: Vec::new(),
            redraw: true,
        };
        play.new_board();
        // The window opens at the board's size, so no resize is asked.
        play.requests.clear();
        play
    }

    /// Which screen shows.
    #[must_use]
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// What the menu has chosen.
    #[must_use]
    pub fn menu(&self) -> &Menu {
        &self.menu
    }

    /// The records, as they stand.
    #[must_use]
    pub fn records(&self) -> &Records {
        &self.records
    }

    /// The records, for a store that merges what another copy of the game
    /// saved into them.
    pub fn records_mut(&mut self) -> &mut Records {
        &mut self.records
    }

    /// The board being played.
    #[must_use]
    pub fn board(&self) -> &Board {
        &self.board
    }

    /// The size the board was made for.
    #[must_use]
    pub fn board_size(&self) -> SizeChoice {
        self.board_size
    }

    /// Which of the six pairs of neighboring hues the board's tiles take.
    #[must_use]
    pub fn pair(&self) -> usize {
        self.pair
    }

    /// The tile the keyboard's cursor is on.
    #[must_use]
    pub fn cursor(&self) -> Tile {
        self.cursor
    }

    /// The tile the pointer is over, while it is over the board.
    #[must_use]
    pub fn pointed(&self) -> Option<Tile> {
        self.pointed
    }

    /// Whether the effects are Calm.
    #[must_use]
    pub fn calm(&self) -> bool {
        self.menu.choices.calm
    }

    /// Which of the card's buttons has the keyboard. Each card shows with
    /// the first.
    #[must_use]
    pub fn card_focus(&self) -> usize {
        self.card_focus
    }

    /// The window's size in units, as the layout is made from it.
    #[must_use]
    pub fn window(&self) -> (i32, i32) {
        self.window
    }

    /// Where everything lies, for the window's size and the board.
    #[must_use]
    pub fn layout(&self) -> Layout {
        Layout::new(self.window, self.board.shape())
    }

    /// Tells the screens the window's size in units.
    pub fn resize(&mut self, width: i32, height: i32) {
        self.window = (width, height);
        self.redraw = true;
    }

    /// What is kept for the size and kind the menu has chosen, or `None`
    /// for Custom, which keeps no times.
    #[must_use]
    pub fn menu_standing(&self) -> Option<&Standing> {
        let size = self.menu.choices.size.size()?;
        Some(self.records.standing(size, self.menu.choices.kind()))
    }

    /// Whether anything changed since the last call that needs a new
    /// picture, and forgets it.
    pub fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.redraw)
    }

    /// What the loop should do next. The list is emptied.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// The window is closing: asks for the records to be saved and the
    /// program to end.
    pub fn close(&mut self) {
        self.requests.push(Request::SaveRecords);
        self.requests.push(Request::Quit);
    }

    /// The time on the steady clock `now` and the day, counted since
    /// 1 January 1970, as the loop reads them. Ends the effects that are
    /// over and notes when the strip's second changes.
    pub fn advance(&mut self, now: Instant, day: u32) {
        self.now = now;
        self.day = day;
        for start in &mut self.lifts {
            if start.is_some_and(|start| now.saturating_duration_since(start) >= LIFT) {
                *start = None;
                self.lifting -= 1;
                self.redraw = true;
            }
        }
        if self.band.is_some_and(|start| now.saturating_duration_since(start) >= BAND) {
            self.band = None;
            self.redraw = true;
        }
        if self.animating() {
            self.redraw = true;
        }
        let second = self.tenths() / 10;
        if second != self.shown_second {
            self.shown_second = second;
            self.redraw = true;
        }
    }

    /// Whether an effect moves, so that the window draws on each frame.
    #[must_use]
    pub fn animating(&self) -> bool {
        self.lifting > 0 || self.band.is_some()
    }

    /// When the loop must next call [`Play::advance`] without input: the
    /// next frame of an effect, or the next second of the clock.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        if self.animating() {
            return Some(self.now + FRAME);
        }
        self.running_since?;
        let into = self.elapsed().subsec_millis();
        Some(self.now + Duration::from_millis(u64::from(1000 - into)))
    }

    fn elapsed(&self) -> Duration {
        self.banked
            + self
                .running_since
                .map_or(Duration::ZERO, |since| self.now.saturating_duration_since(since))
    }

    /// The time of play so far in tenths of a second.
    #[must_use]
    pub fn tenths(&self) -> u32 {
        u32::try_from(self.elapsed().as_millis() / 100).unwrap_or(u32::MAX)
    }

    /// How far, from 0 to 1, the tile at `index` has lifted, while it is
    /// lifting.
    #[must_use]
    pub fn lift_of(&self, index: usize) -> Option<f32> {
        let start = (*self.lifts.get(index)?)?;
        let into = self.now.checked_duration_since(start).unwrap_or(Duration::ZERO);
        Some((into.as_secs_f32() / LIFT.as_secs_f32()).min(1.0))
    }

    /// How much of the band of light lies on column `column`, in sixths.
    #[must_use]
    pub fn band_on(&self, column: usize) -> u8 {
        let Some(start) = self.band else { return 0 };
        let Some(into) = self.now.checked_duration_since(start) else { return 0 };
        let columns = self.board.shape().width as f32;
        let share = into.as_secs_f32() / BAND.as_secs_f32();
        let center = -2.0 + share * (columns + 4.0);
        let near = 1.0 - ((column as f32 + 0.5 - center).abs() / 2.5);
        (near.max(0.0) * 6.0).round() as u8
    }

    /// Whether the clock should be running now.
    fn clock_runs(&self) -> bool {
        self.begun
            && self.board.state() == State::Playing
            && matches!(self.screen, Screen::Playing | Screen::Menu)
    }

    /// Starts or stops the clock to match the screen.
    fn sync_clock(&mut self) {
        match (self.clock_runs(), self.running_since) {
            (true, None) => self.running_since = Some(self.now),
            (false, Some(_)) => {
                self.banked = self.elapsed();
                self.running_since = None;
            }
            _ => {}
        }
    }

    /// Makes a fresh board of what the menu has chosen and goes to it.
    fn new_board(&mut self) {
        let shape = self.menu.shape();
        let old = self.board.shape();
        // The menu keeps its numbers within the limits, so the shape is
        // always one a board can have.
        self.board =
            Board::new(shape, self.menu.choices.kind()).expect("the menu keeps a valid shape");
        self.board_size = self.menu.choices.size;
        self.pair =
            self.random.below(std::num::NonZeroU32::new(HUE_PAIRS as u32).expect("six pairs"))
                as usize;
        self.cursor = Tile { x: shape.width / 2, y: shape.height / 2 };
        self.pointed = None;
        self.running_since = None;
        self.banked = Duration::ZERO;
        self.begun = false;
        self.replayed = false;
        self.custom_changed = false;
        self.ending = Ending::default();
        self.lifts = vec![None; shape.tiles()];
        self.lifting = 0;
        self.band = None;
        self.card_focus = 0;
        self.shown_second = 0;
        self.screen = Screen::Playing;
        self.redraw = true;
        if shape != old {
            self.requests.push(Request::Resize(paint::window_size(shape)));
        }
        let name = said::board_name(self.board_size.name(), self.board.kind());
        self.requests.push(Request::Say(format!("New board, {name}, {} mines", shape.mines)));
    }

    /// Makes a fresh board and keeps the menu open over it, so that
    /// several choices can be made at once.
    fn new_board_under_menu(&mut self) {
        let in_menu = self.screen == Screen::Menu;
        self.new_board();
        if in_menu {
            self.screen = Screen::Menu;
            self.sync_clock();
        }
    }

    /// Plays the same board again from its first region.
    fn try_again(&mut self) {
        self.board = self.board.again();
        self.replayed = true;
        self.running_since = None;
        self.banked = Duration::ZERO;
        self.begun = false;
        self.ending = Ending::default();
        self.lifts = vec![None; self.board.shape().tiles()];
        self.lifting = 0;
        self.band = None;
        self.card_focus = 0;
        self.shown_second = 0;
        self.screen = Screen::Playing;
        self.redraw = true;
        if self.board.state() == State::Won {
            self.finish_win();
        }
    }

    /// Notes the first move of a game: the clock starts, and the game is
    /// counted as played unless it is a replay or a Custom board.
    fn begin(&mut self) {
        if self.begun {
            return;
        }
        self.begun = true;
        if let (Some(size), false) = (self.board_size.size(), self.replayed) {
            self.records.note_played(size, self.board.kind());
        }
        self.sync_clock();
    }

    /// Uncovers `at`, or clears around it if it is an open number.
    fn activate(&mut self, at: Tile) {
        if matches!(self.board.shown(at), Shown::Number(_)) {
            self.clear_around(at);
        } else {
            self.uncover(at);
        }
    }

    fn uncover(&mut self, at: Tile) {
        if self.board.state() != State::Playing || self.board.shown(at) != Shown::Hidden {
            return;
        }
        self.begin();
        let opened = self.board.uncover(at, &mut self.random);
        self.after_opening(at, &opened);
    }

    fn clear_around(&mut self, at: Tile) {
        if self.board.state() != State::Playing {
            return;
        }
        let opened = self.board.clear_around(at);
        if opened.is_empty() && self.board.state() == State::Playing {
            return;
        }
        self.begin();
        self.after_opening(at, &opened);
    }

    /// What follows an uncover or a clearing that opened `opened` from
    /// `origin`: the lifts, the words, and the end of the game if it is
    /// over.
    fn after_opening(&mut self, origin: Tile, opened: &[Tile]) {
        self.redraw = true;
        let width = self.board.shape().width;
        if !opened.is_empty() {
            if !self.calm() {
                for tile in opened {
                    let distance = tile.x.abs_diff(origin.x).max(tile.y.abs_diff(origin.y)) as u32;
                    let delay = (LIFT_STAGGER * distance).min(LIFT_DELAY_MOST);
                    let slot = &mut self.lifts[tile.index(width)];
                    self.lifting += usize::from(slot.is_none());
                    *slot = Some(self.now + delay);
                }
            }
            self.requests.push(Request::Say(said::opened(opened.len())));
        }
        match self.board.state() {
            State::Playing => {}
            State::Won => self.finish_win(),
            State::Lost { .. } => self.finish_loss(),
        }
    }

    fn finish_win(&mut self) {
        self.screen = Screen::Won;
        self.sync_clock();
        let tenths = self.tenths();
        let mut new_best = false;
        if let (Some(size), false) = (self.board_size.size(), self.replayed) {
            new_best = self.records.note_won(size, self.board.kind(), tenths, self.day);
        }
        self.ending = Ending { tenths, new_best };
        if !self.calm() {
            self.band = Some(self.now + LIFT_DELAY_MOST + LIFT);
        }
        self.card_focus = 0;
        self.requests.push(Request::SaveRecords);
        self.requests.push(Request::Say(said::won(tenths, new_best)));
    }

    fn finish_loss(&mut self) {
        self.screen = Screen::Lost;
        self.sync_clock();
        self.ending = Ending { tenths: self.tenths(), new_best: false };
        self.card_focus = 0;
        self.requests.push(Request::SaveRecords);
        self.requests.push(Request::Say(said::lost(self.ending.tenths)));
    }

    /// The card that shows, if one does.
    #[must_use]
    pub fn card(&self) -> Option<Card> {
        let name = said::board_name(self.board_size.name(), self.board.kind());
        match self.screen {
            Screen::Paused => Some(Card {
                title: "Paused".to_owned(),
                subtitle: name,
                big: None,
                badge: None,
                buttons: vec!["Go on", "Menu"],
                names: vec!["Go on", "Menu"],
            }),
            Screen::Won => Some(Card {
                title: "Cleared".to_owned(),
                subtitle: name,
                big: Some(said::clock(self.ending.tenths)),
                badge: self
                    .ending
                    .new_best
                    .then(|| format!("New best for {}", self.board_size.name())),
                buttons: vec!["New board", "Menu"],
                names: vec!["New board", "Menu"],
            }),
            Screen::Lost => Some(Card {
                title: "Mine hit".to_owned(),
                subtitle: format!("{name}, at {}", said::strip_clock(self.ending.tenths)),
                big: None,
                badge: None,
                buttons: vec!["Try again", "New board", "Menu"],
                names: vec!["Try this board again", "New board", "Menu"],
            }),
            Screen::Playing | Screen::Menu => None,
        }
    }

    /// Does what pressing the card's button `index` does.
    pub fn press_card_button(&mut self, index: usize) {
        match (self.screen, index) {
            (Screen::Paused, 0) => self.resume(),
            (Screen::Won, 0) | (Screen::Lost, 1) => self.new_board(),
            (Screen::Lost, 0) => self.try_again(),
            (Screen::Paused | Screen::Won, 1) | (Screen::Lost, 2) => self.open_menu(),
            _ => {}
        }
    }

    fn pause(&mut self) {
        if self.screen != Screen::Playing {
            return;
        }
        self.screen = Screen::Paused;
        self.card_focus = 0;
        self.sync_clock();
        self.redraw = true;
        self.requests.push(Request::Say(said::paused().to_owned()));
    }

    fn resume(&mut self) {
        if self.screen == Screen::Paused {
            self.screen = Screen::Playing;
            self.sync_clock();
            self.redraw = true;
        }
    }

    /// The window lost the keyboard, was minimized or lost its server:
    /// a board in play is paused.
    pub fn keyboard_lost(&mut self) {
        self.shift = false;
        self.pause();
    }

    /// Opens the menu card over the board.
    pub fn open_menu(&mut self) {
        self.screen = Screen::Menu;
        self.menu.focus = MenuRow::Size;
        self.pointed = None;
        self.sync_clock();
        self.redraw = true;
    }

    /// Leaves the menu for the board, starting a new board if Custom's
    /// numbers were changed.
    fn close_menu(&mut self) {
        if self.custom_changed {
            self.new_board();
            return;
        }
        self.screen = match self.board.state() {
            State::Playing => Screen::Playing,
            State::Won => Screen::Won,
            State::Lost { .. } => Screen::Lost,
        };
        self.sync_clock();
        self.redraw = true;
    }

    /// A key went down.
    pub fn key_down(&mut self, key: Key) {
        if key == Key::LEFT_SHIFT || key == Key::RIGHT_SHIFT {
            self.shift = true;
            return;
        }
        if key == Key::F11 {
            self.requests.push(Request::ToggleFullScreen);
            return;
        }
        match self.screen {
            Screen::Playing => self.playing_key(key),
            Screen::Menu => self.menu_key(key),
            Screen::Paused | Screen::Won | Screen::Lost => self.card_key(key),
        }
    }

    /// A key came up.
    pub fn key_up(&mut self, key: Key) {
        if key == Key::LEFT_SHIFT || key == Key::RIGHT_SHIFT {
            self.shift = false;
        }
    }

    fn playing_key(&mut self, key: Key) {
        let shape = self.board.shape();
        let (mut x, mut y) = (self.cursor.x, self.cursor.y);
        match key {
            Key::LEFT | Key::A => x = x.saturating_sub(1),
            Key::RIGHT | Key::D => x = (x + 1).min(shape.width - 1),
            Key::UP | Key::W => y = y.saturating_sub(1),
            Key::DOWN | Key::S => y = (y + 1).min(shape.height - 1),
            Key::HOME => x = 0,
            Key::END => x = shape.width - 1,
            Key::SPACE | Key::ENTER | Key::KEYPAD_ENTER => {
                self.activate(self.cursor);
                return;
            }
            Key::F => {
                self.flag(self.cursor);
                return;
            }
            Key::N => {
                self.new_board();
                return;
            }
            Key::P => {
                self.pause();
                return;
            }
            Key::ESCAPE => {
                self.open_menu();
                return;
            }
            _ => return,
        }
        self.move_cursor(Tile { x, y });
    }

    /// Moves the cursor to `to`. Nothing is said here: the reader's tree
    /// names the cursor's tile, and the reader says it as it changes.
    fn move_cursor(&mut self, to: Tile) {
        if to != self.cursor {
            self.cursor = to;
            self.redraw = true;
        }
    }

    fn flag(&mut self, at: Tile) {
        if self.board.toggle_flag(at) {
            self.redraw = true;
            self.requests.push(Request::Say(said::mines_left(self.board.mines_left())));
        }
    }

    /// A key on a card. The arrows and Tab move the keyboard between its
    /// buttons, and Enter or Space presses the one that has it. P and Esc
    /// go on from a pause; Esc on the other cards opens the menu.
    fn card_key(&mut self, key: Key) {
        let count = self.card().map_or(1, |card| card.buttons.len());
        match key {
            Key::RIGHT | Key::DOWN | Key::TAB => {
                self.card_focus = (self.card_focus + 1) % count;
                self.redraw = true;
            }
            Key::LEFT | Key::UP => {
                self.card_focus = (self.card_focus + count - 1) % count;
                self.redraw = true;
            }
            Key::ENTER | Key::KEYPAD_ENTER | Key::SPACE => self.press_card_button(self.card_focus),
            Key::P if self.screen == Screen::Paused => self.resume(),
            Key::ESCAPE if self.screen == Screen::Paused => self.resume(),
            Key::ESCAPE => self.open_menu(),
            Key::N => self.new_board(),
            _ => {}
        }
    }

    fn menu_key(&mut self, key: Key) {
        match key {
            Key::UP | Key::W => self.move_menu_focus(false),
            Key::DOWN | Key::S | Key::TAB => self.move_menu_focus(true),
            Key::LEFT | Key::A => self.change(self.menu.focus, -1),
            Key::RIGHT | Key::D => self.change(self.menu.focus, 1),
            Key::HOME if self.menu.focus.is_number() => {
                self.set_number(self.menu.focus, None, false);
            }
            Key::END if self.menu.focus.is_number() => self.set_number(self.menu.focus, None, true),
            Key::ENTER | Key::KEYPAD_ENTER | Key::SPACE => self.press_row(self.menu.focus),
            Key::ESCAPE => self.close_menu(),
            _ => {}
        }
    }

    /// Moves the keyboard to the next or previous row, skipping Custom's
    /// numbers while Custom is not chosen.
    fn move_menu_focus(&mut self, forward: bool) {
        let custom = self.menu.choices.size == SizeChoice::Custom;
        let count = MenuRow::ALL.len();
        let mut place = MenuRow::ALL
            .iter()
            .position(|&row| row == self.menu.focus)
            .expect("every row is in the list");
        loop {
            place = if forward { (place + 1) % count } else { (place + count - 1) % count };
            if custom || !MenuRow::ALL[place].is_number() {
                break;
            }
        }
        self.menu.focus = MenuRow::ALL[place];
        self.redraw = true;
    }

    /// Presses a button row, or does nothing on the others.
    pub fn press_row(&mut self, row: MenuRow) {
        match row {
            MenuRow::NewBoard => self.new_board(),
            MenuRow::Quit => self.close(),
            _ => {}
        }
    }

    /// Chooses the `index`th choice of a row of choices, as a click on it
    /// does.
    pub fn pick(&mut self, row: MenuRow, index: usize) {
        match row {
            MenuRow::Size => {
                if let Some(&size) = SizeChoice::ALL.get(index) {
                    self.choose_size(size);
                }
            }
            MenuRow::Boards => self.choose_kind(index == 1),
            MenuRow::Effects => self.choose_effects(index == 1),
            _ => {}
        }
    }

    /// Changes one of Custom's numbers a step down (`false`) or up.
    pub fn step(&mut self, row: MenuRow, up: bool) {
        self.set_number(row, Some(if up { 1 } else { -1 }), false);
    }

    /// Changes `row` a step in the direction of `direction`, ten steps
    /// with Shift held on Custom's numbers.
    fn change(&mut self, row: MenuRow, direction: i32) {
        let choices = &mut self.menu.choices;
        match row {
            MenuRow::Size => {
                let place =
                    SizeChoice::ALL.iter().position(|&size| size == choices.size).unwrap_or(1);
                let count = SizeChoice::ALL.len() as i32;
                let next = (place as i32 + direction).rem_euclid(count) as usize;
                self.choose_size(SizeChoice::ALL[next]);
            }
            MenuRow::Boards => self.choose_kind(direction > 0),
            MenuRow::Effects => self.choose_effects(direction > 0),
            MenuRow::Wide | MenuRow::High | MenuRow::Mines => {
                let step = if self.shift { 10 } else { 1 };
                self.set_number(row, Some(direction * step), false);
            }
            MenuRow::NewBoard | MenuRow::Quit => {}
        }
    }

    /// Chooses `size`, which starts a new board.
    fn choose_size(&mut self, size: SizeChoice) {
        if self.menu.choices.size != size {
            self.menu.choices.size = size;
            self.remember(MenuRow::Size);
            self.new_board_under_menu();
        }
    }

    /// Chooses No-guess (`true`) or Classic, which starts a new board.
    fn choose_kind(&mut self, no_guess: bool) {
        if self.menu.choices.no_guess != no_guess {
            self.menu.choices.no_guess = no_guess;
            normalize(&mut self.menu.choices);
            self.remember(MenuRow::Boards);
            self.new_board_under_menu();
        }
    }

    fn choose_effects(&mut self, calm: bool) {
        if self.menu.choices.calm != calm {
            self.menu.choices.calm = calm;
            self.remember(MenuRow::Effects);
        }
    }

    /// Changes one of Custom's numbers by `by`, or sets it to its least or
    /// most when `by` is `None`. The board changes when the menu closes.
    fn set_number(&mut self, row: MenuRow, by: Option<i32>, most: bool) {
        if self.menu.choices.size != SizeChoice::Custom {
            return;
        }
        let kind = self.menu.choices.kind();
        let choices = &mut self.menu.choices;
        let (value, least, top) = match row {
            MenuRow::Wide => (&mut choices.width, crate::board::MIN_WIDTH, crate::board::MAX_WIDTH),
            MenuRow::High => {
                (&mut choices.height, crate::board::MIN_HEIGHT, crate::board::MAX_HEIGHT)
            }
            _ => {
                let width_and_height =
                    Shape { width: choices.width, height: choices.height, mines: 1 };
                (&mut choices.mines, 1, width_and_height.most_mines(kind))
            }
        };
        *value = match by {
            Some(by) => value.saturating_add_signed(by as isize).clamp(least, top),
            None if most => top,
            None => least,
        };
        normalize(&mut self.menu.choices);
        self.custom_changed = true;
        self.remember(row);
    }

    /// Notes that the menu's choices changed: they are kept and saved.
    /// The reader hears the change in the tree, from the row's group.
    fn remember(&mut self, row: MenuRow) {
        self.records.last = self.menu.choices;
        self.menu.focus = row;
        self.redraw = true;
        self.requests.push(Request::SaveRecords);
    }

    /// A menu row as the screen reader says it.
    #[must_use]
    pub fn row_words(&self, row: MenuRow) -> String {
        let choices = &self.menu.choices;
        match row {
            MenuRow::Size => said::size_row(choices.size),
            MenuRow::Wide => said::number_row("Wide", choices.width),
            MenuRow::High => said::number_row("High", choices.height),
            MenuRow::Mines => said::number_row("Mines", choices.mines),
            MenuRow::Boards => said::boards_row(choices.kind()),
            MenuRow::Effects => said::effects_row(choices.calm),
            MenuRow::NewBoard => "New board".to_owned(),
            MenuRow::Quit => "Quit".to_owned(),
        }
    }

    /// The pointer is at (`x`, `y`) in window units. Its first place
    /// after it comes in only marks the tile under it; a move from there
    /// takes the cursor too.
    pub fn pointer_moved(&mut self, x: f64, y: f64) {
        let moved = std::mem::replace(&mut self.pointer_seen, true);
        if self.screen != Screen::Playing {
            return;
        }
        let over = self.layout().tile_at(x, y);
        if over != self.pointed {
            self.pointed = over;
            self.redraw = true;
        }
        if let Some(tile) = over.filter(|_| moved) {
            self.move_cursor(tile);
        }
    }

    /// The pointer left the window.
    pub fn pointer_left(&mut self) {
        self.pointer_seen = false;
        if self.pointed.take().is_some() {
            self.redraw = true;
        }
    }

    /// A button went down with the pointer at (`x`, `y`) in window units.
    pub fn pointer_pressed(&mut self, button: Button, x: f64, y: f64) {
        match self.screen {
            Screen::Playing => self.board_click(button, x, y),
            Screen::Menu => {
                if button == Button::LEFT {
                    self.menu_click(x, y);
                }
            }
            Screen::Paused | Screen::Won | Screen::Lost => {
                if button == Button::LEFT {
                    self.card_click(x, y);
                }
            }
        }
    }

    fn board_click(&mut self, button: Button, x: f64, y: f64) {
        let layout = self.layout();
        if button == Button::LEFT && layout.menu_button.contains(x, y) {
            self.open_menu();
            return;
        }
        let Some(tile) = layout.tile_at(x, y) else { return };
        self.pointed = Some(tile);
        self.move_cursor(tile);
        match button {
            Button::LEFT => self.activate(tile),
            Button::RIGHT => self.flag(tile),
            Button::MIDDLE => self.clear_around(tile),
            _ => {}
        }
    }

    fn card_click(&mut self, x: f64, y: f64) {
        let Some(card) = self.card() else { return };
        let places = self.layout().card(card.big.is_some(), card.buttons.len());
        if let Some(index) = places.buttons.iter().position(|area| area.contains(x, y)) {
            self.press_card_button(index);
        }
    }

    fn menu_click(&mut self, x: f64, y: f64) {
        let places = self.layout().menu();
        for (area, size) in places.size.iter().zip(SizeChoice::ALL) {
            if area.contains(x, y) {
                self.choose_size(size);
                self.menu.focus = MenuRow::Size;
                return;
            }
        }
        for (area, no_guess) in places.boards.iter().zip([false, true]) {
            if area.contains(x, y) {
                self.choose_kind(no_guess);
                self.menu.focus = MenuRow::Boards;
                return;
            }
        }
        for (area, calm) in places.effects.iter().zip([false, true]) {
            if area.contains(x, y) {
                self.choose_effects(calm);
                return;
            }
        }
        let step = if self.shift { 10 } else { 1 };
        for (spinner, row) in
            places.spinners.iter().zip([MenuRow::Wide, MenuRow::High, MenuRow::Mines])
        {
            if spinner.minus.contains(x, y) {
                self.set_number(row, Some(-step), false);
                return;
            }
            if spinner.plus.contains(x, y) {
                self.set_number(row, Some(step), false);
                return;
            }
        }
        if places.new_board.contains(x, y) {
            self.new_board();
        } else if places.quit.contains(x, y) {
            self.close();
        }
    }
}

/// Keeps Custom's numbers within the board limits and the mines within
/// what the kind of board allows.
fn normalize(choices: &mut Choices) {
    choices.width = choices.width.clamp(crate::board::MIN_WIDTH, crate::board::MAX_WIDTH);
    choices.height = choices.height.clamp(crate::board::MIN_HEIGHT, crate::board::MAX_HEIGHT);
    let most =
        Shape { width: choices.width, height: choices.height, mines: 1 }.most_mines(choices.kind());
    choices.mines = choices.mines.clamp(1, most);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver;

    fn start(size: SizeChoice, no_guess: bool, calm: bool, seed: u64) -> Play {
        let mut records = Records::default();
        records.last.size = size;
        records.last.no_guess = no_guess;
        records.last.calm = calm;
        let shape = records.last.size.size().map_or(Size::Medium.shape(), Size::shape);
        Play::new(records, Random::seeded(seed), paint::window_size(shape), Instant::now(), 20_000)
    }

    fn small(seed: u64) -> Play {
        start(SizeChoice::Small, true, true, seed)
    }

    fn center(play: &Play, at: Tile) -> (f64, f64) {
        let area = play.layout().tile_area(at);
        (f64::from(area.x) + f64::from(area.w) / 2.0, f64::from(area.y) + f64::from(area.h) / 2.0)
    }

    fn click(play: &mut Play, button: Button, at: Tile) {
        let (x, y) = center(play, at);
        play.pointer_pressed(button, x, y);
    }

    fn tap(play: &mut Play, key: Key) {
        play.key_down(key);
        play.key_up(key);
    }

    fn said(play: &mut Play) -> Vec<String> {
        play.take_requests()
            .into_iter()
            .filter_map(
                |request| if let Request::Say(words) = request { Some(words) } else { None },
            )
            .collect()
    }

    /// Plays on with what the solver proves until the game is over.
    fn solve_out(play: &mut Play) {
        if play.board().opened() == 0 {
            let middle = play.cursor();
            click(play, Button::LEFT, middle);
        }
        while play.board().state() == State::Playing {
            let proof = solver::solve(&play.board().position());
            assert!(!proof.safe.is_empty(), "a No-guess board always has a move");
            for at in proof.safe {
                click(play, Button::LEFT, at);
            }
        }
    }

    /// Uncovers tiles in order until a mine is hit.
    fn hit_a_mine(play: &mut Play) {
        let shape = play.board().shape();
        for index in 0..shape.tiles() {
            let at = Tile::at(index, shape.width);
            if play.board().shown(at) == Shown::Hidden {
                click(play, Button::LEFT, at);
            }
            if play.board().state() != State::Playing {
                return;
            }
        }
    }

    #[test]
    fn the_game_opens_on_a_fresh_board_of_the_last_size_and_kind_with_the_cursor_in_the_middle() {
        let play = start(SizeChoice::Large, false, false, 1);
        assert_eq!(play.screen(), Screen::Playing);
        assert_eq!(play.board().shape(), Size::Large.shape());
        assert_eq!(play.board().kind(), Kind::Classic);
        assert_eq!(play.cursor(), Tile { x: 15, y: 8 });
        assert_eq!(play.board().opened(), 0);
        assert_eq!(play.tenths(), 0);
        assert!(play.due().is_none(), "nothing is due before the first move");
    }

    #[test]
    fn the_arrows_and_wasd_move_the_cursor_and_stop_at_the_edges() {
        let mut play = small(1);
        assert_eq!(play.cursor(), Tile { x: 4, y: 4 });
        for (key, expected) in [
            (Key::LEFT, Tile { x: 3, y: 4 }),
            (Key::D, Tile { x: 4, y: 4 }),
            (Key::UP, Tile { x: 4, y: 3 }),
            (Key::S, Tile { x: 4, y: 4 }),
            (Key::HOME, Tile { x: 0, y: 4 }),
            (Key::A, Tile { x: 0, y: 4 }),
            (Key::END, Tile { x: 8, y: 4 }),
            (Key::RIGHT, Tile { x: 8, y: 4 }),
        ] {
            tap(&mut play, key);
            assert_eq!(play.cursor(), expected, "{key:?}");
        }
    }

    /// The reader hears the cursor's tile from the tree, which names it
    /// (the desktop module's tests), so a move says nothing of its own.
    #[test]
    fn a_cursor_move_says_nothing_of_its_own() {
        let mut play = small(1);
        play.take_requests();
        tap(&mut play, Key::LEFT);
        assert_eq!(play.cursor(), Tile { x: 3, y: 4 });
        assert!(said(&mut play).is_empty());
    }

    #[test]
    fn the_pointer_where_the_window_opens_only_marks_its_tile() {
        let mut play = small(1);
        let start = play.cursor();
        let (x, y) = center(&play, Tile { x: 1, y: 7 });
        play.pointer_moved(x, y);
        assert_eq!(play.pointed(), Some(Tile { x: 1, y: 7 }));
        assert_eq!(play.cursor(), start, "a pointer that has not moved leaves the cursor");
        play.pointer_left();
        play.pointer_moved(x, y);
        assert_eq!(play.cursor(), start, "nor does one that just came back in");
    }

    #[test]
    fn the_mouse_moves_the_cursor_and_the_keys_carry_on_from_there() {
        let mut play = small(1);
        play.pointer_moved(1.0, 1.0);
        let (x, y) = center(&play, Tile { x: 1, y: 7 });
        play.pointer_moved(x, y);
        assert_eq!(play.cursor(), Tile { x: 1, y: 7 });
        assert_eq!(play.pointed(), Some(Tile { x: 1, y: 7 }));
        tap(&mut play, Key::RIGHT);
        assert_eq!(play.cursor(), Tile { x: 2, y: 7 });
        play.pointer_moved(1.0, 1.0);
        assert_eq!(play.pointed(), None);
        assert_eq!(play.cursor(), Tile { x: 2, y: 7 }, "leaving the board leaves the cursor");
        play.pointer_left();
        assert_eq!(play.pointed(), None);
    }

    #[test]
    fn space_and_enter_uncover_the_cursor_tile_and_start_the_clock() {
        let mut play = small(2);
        tap(&mut play, Key::SPACE);
        assert!(play.board().opened() > 0);
        assert_eq!(play.records().standing(Size::Small, Kind::NoGuess).played, 1);
        let later = Instant::now() + Duration::from_millis(2_500);
        play.advance(later, 20_000);
        assert!((24..=25).contains(&play.tenths()), "{}", play.tenths());
        assert!(play.due().is_some());
    }

    #[test]
    fn a_left_click_uncovers_and_the_opened_count_is_said() {
        let mut play = small(2);
        play.take_requests();
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        let opened = play.board().opened();
        assert_eq!(said(&mut play), [said::opened(opened)]);
    }

    #[test]
    fn a_right_click_and_f_flag_and_unflag_and_the_mines_left_is_said() {
        let mut play = small(2);
        play.take_requests();
        click(&mut play, Button::RIGHT, Tile { x: 0, y: 0 });
        assert_eq!(play.board().shown(Tile { x: 0, y: 0 }), Shown::Flag);
        assert_eq!(play.board().mines_left(), 9);
        assert_eq!(said(&mut play), ["9 mines left"]);
        click(&mut play, Button::RIGHT, Tile { x: 0, y: 0 });
        assert_eq!(play.board().shown(Tile { x: 0, y: 0 }), Shown::Hidden);
        tap(&mut play, Key::F);
        assert_eq!(play.board().shown(play.cursor()), Shown::Flag);
        assert_eq!(play.tenths(), 0, "a flag does not start the clock");
    }

    #[test]
    fn a_middle_click_clears_around_a_number_whose_mines_are_all_flagged() {
        let mut worked = false;
        for seed in 1..40 {
            let mut play = small(seed);
            click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
            for at in solver::solve(&play.board().position()).mines {
                click(&mut play, Button::RIGHT, at);
            }
            let shape = play.board().shape();
            for index in 0..shape.tiles() {
                let at = Tile::at(index, shape.width);
                let Shown::Number(n) = play.board().shown(at) else { continue };
                let around: Vec<Tile> =
                    crate::board::around(shape.width, shape.height, at.index(shape.width))
                        .map(|index| Tile::at(index, shape.width))
                        .collect();
                let flags =
                    around.iter().filter(|&&t| play.board().shown(t) == Shown::Flag).count();
                let hidden =
                    around.iter().filter(|&&t| play.board().shown(t) == Shown::Hidden).count();
                if n > 0 && usize::from(n) == flags && hidden > 0 {
                    let before = play.board().opened();
                    click(&mut play, Button::MIDDLE, at);
                    assert!(play.board().opened() > before);
                    worked = true;
                    break;
                }
            }
            if worked {
                break;
            }
        }
        assert!(worked, "some board has a number to clear around");
    }

    #[test]
    fn a_middle_click_on_a_number_with_too_few_flags_does_nothing() {
        let mut play = small(3);
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        let shape = play.board().shape();
        let at = (0..shape.tiles())
            .map(|index| Tile::at(index, shape.width))
            .find(|&at| matches!(play.board().shown(at), Shown::Number(n) if n > 0));
        if let Some(at) = at {
            let before = play.board().opened();
            click(&mut play, Button::MIDDLE, at);
            assert_eq!(play.board().opened(), before);
            assert_eq!(play.board().state(), State::Playing);
        }
    }

    #[test]
    fn n_starts_a_new_board_and_p_pauses_and_goes_on() {
        let mut play = small(4);
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        tap(&mut play, Key::N);
        assert_eq!(play.board().opened(), 0);
        assert_eq!(play.tenths(), 0);
        tap(&mut play, Key::P);
        assert_eq!(play.screen(), Screen::Paused);
        tap(&mut play, Key::P);
        assert_eq!(play.screen(), Screen::Playing);
    }

    #[test]
    fn a_pause_stops_the_clock_and_goes_on_from_the_same_time() {
        let mut play = small(4);
        let start = Instant::now();
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        play.advance(start + Duration::from_secs(3), 20_000);
        let before = play.tenths();
        tap(&mut play, Key::P);
        play.advance(start + Duration::from_secs(60), 20_000);
        assert_eq!(play.tenths(), before, "the clock waits");
        assert!(play.due().is_none(), "a paused game costs nothing");
        assert!(play.card().is_some());
        tap(&mut play, Key::P);
        play.advance(start + Duration::from_secs(61), 20_000);
        assert!(play.tenths() >= before + 9 && play.tenths() <= before + 11, "{}", play.tenths());
    }

    #[test]
    fn losing_the_keyboard_pauses_a_game_and_the_board_does_not_take_clicks_while_paused() {
        let mut play = small(4);
        play.keyboard_lost();
        assert_eq!(play.screen(), Screen::Paused);
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        assert_eq!(play.board().opened(), 0);
        tap(&mut play, Key::SPACE);
        assert_eq!(play.board().opened(), 0, "Space presses the card's button instead");
        assert_eq!(play.screen(), Screen::Playing);
    }

    #[test]
    fn f11_asks_for_full_screen_from_every_screen() {
        let mut play = small(1);
        tap(&mut play, Key::F11);
        tap(&mut play, Key::ESCAPE);
        tap(&mut play, Key::F11);
        let asked =
            play.take_requests().iter().filter(|r| **r == Request::ToggleFullScreen).count();
        assert_eq!(asked, 2);
    }

    #[test]
    fn escape_opens_and_closes_the_menu_and_the_clock_runs_on_behind_it() {
        let mut play = small(5);
        let start = Instant::now();
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        tap(&mut play, Key::ESCAPE);
        assert_eq!(play.screen(), Screen::Menu);
        play.advance(start + Duration::from_secs(2), 20_000);
        assert!(play.tenths() >= 19);
        tap(&mut play, Key::ESCAPE);
        assert_eq!(play.screen(), Screen::Playing);
    }

    #[test]
    fn the_menu_button_in_the_strip_opens_the_menu() {
        let mut play = small(1);
        let button = play.layout().menu_button;
        play.pointer_pressed(Button::LEFT, f64::from(button.x + 5), f64::from(button.y + 5));
        assert_eq!(play.screen(), Screen::Menu);
    }

    #[test]
    fn the_keyboard_moves_down_the_menus_rows_and_skips_custom_numbers_unless_custom_is_chosen() {
        let mut play = small(1);
        tap(&mut play, Key::ESCAPE);
        let mut seen = Vec::new();
        for _ in 0..MenuRow::ALL.len() {
            tap(&mut play, Key::DOWN);
            seen.push(play.menu().focus);
        }
        assert_eq!(
            seen,
            [
                MenuRow::Boards,
                MenuRow::Effects,
                MenuRow::NewBoard,
                MenuRow::Quit,
                MenuRow::Size,
                MenuRow::Boards,
                MenuRow::Effects,
                MenuRow::NewBoard
            ]
        );
        for _ in 0..3 {
            tap(&mut play, Key::UP);
        }
        assert_eq!(play.menu().focus, MenuRow::Size);
        for _ in 0..3 {
            tap(&mut play, Key::RIGHT);
        }
        assert_eq!(play.menu().choices.size, SizeChoice::Custom);
        tap(&mut play, Key::DOWN);
        assert_eq!(play.menu().focus, MenuRow::Wide);
    }

    #[test]
    fn changing_the_size_starts_a_new_board_and_asks_for_a_window_to_fit() {
        let mut play = small(1);
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        tap(&mut play, Key::ESCAPE);
        play.take_requests();
        tap(&mut play, Key::RIGHT);
        assert_eq!(play.board().shape(), Size::Medium.shape());
        assert_eq!(play.board().opened(), 0);
        assert_eq!(play.screen(), Screen::Menu);
        let requests = play.take_requests();
        assert!(requests.contains(&Request::Resize(paint::window_size(Size::Medium.shape()))));
        assert!(requests.contains(&Request::SaveRecords));
        assert_eq!(play.records().last.size, SizeChoice::Medium);
    }

    #[test]
    fn changing_the_kind_starts_a_new_board_and_the_effects_do_not() {
        let mut play = small(1);
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        tap(&mut play, Key::ESCAPE);
        tap(&mut play, Key::DOWN);
        tap(&mut play, Key::LEFT);
        assert_eq!(play.board().kind(), Kind::Classic);
        assert_eq!(play.board().opened(), 0);
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        tap(&mut play, Key::DOWN);
        tap(&mut play, Key::LEFT);
        assert!(!play.menu().choices.calm);
        tap(&mut play, Key::RIGHT);
        assert!(play.menu().choices.calm);
        assert_eq!(play.board().kind(), Kind::Classic);
    }

    #[test]
    fn the_choices_are_kept_in_the_records_for_the_next_game() {
        let mut play = small(1);
        tap(&mut play, Key::ESCAPE);
        tap(&mut play, Key::DOWN);
        tap(&mut play, Key::LEFT);
        tap(&mut play, Key::DOWN);
        tap(&mut play, Key::LEFT);
        let last = play.records().last;
        assert_eq!(last.size, SizeChoice::Small);
        assert!(!last.no_guess);
        assert!(!last.calm);
    }

    #[test]
    fn customs_numbers_stay_within_the_board_limits_and_what_the_kind_allows() {
        let mut play = small(1);
        tap(&mut play, Key::ESCAPE);
        tap(&mut play, Key::LEFT);
        assert_eq!(play.menu().choices.size, SizeChoice::Custom);
        tap(&mut play, Key::DOWN);
        for _ in 0..80 {
            tap(&mut play, Key::LEFT);
        }
        assert_eq!(play.menu().choices.width, crate::board::MIN_WIDTH);
        play.key_down(Key::LEFT_SHIFT);
        for _ in 0..10 {
            tap(&mut play, Key::RIGHT);
        }
        play.key_up(Key::LEFT_SHIFT);
        assert_eq!(play.menu().choices.width, crate::board::MAX_WIDTH);
        tap(&mut play, Key::HOME);
        assert_eq!(play.menu().choices.width, crate::board::MIN_WIDTH);
        tap(&mut play, Key::END);
        assert_eq!(play.menu().choices.width, crate::board::MAX_WIDTH);
        tap(&mut play, Key::DOWN);
        tap(&mut play, Key::DOWN);
        tap(&mut play, Key::END);
        let choices = play.menu().choices;
        let most = Shape { width: choices.width, height: choices.height, mines: 1 }
            .most_mines(choices.kind());
        assert_eq!(choices.mines, most);
        tap(&mut play, Key::HOME);
        assert_eq!(play.menu().choices.mines, 1);
    }

    #[test]
    fn custom_numbers_make_a_new_board_when_the_menu_closes_and_the_numbers_keep_no_times() {
        let mut play = small(1);
        tap(&mut play, Key::ESCAPE);
        tap(&mut play, Key::LEFT);
        tap(&mut play, Key::DOWN);
        tap(&mut play, Key::RIGHT);
        tap(&mut play, Key::ESCAPE);
        assert_eq!(play.screen(), Screen::Playing);
        assert_eq!(play.board().shape().width, 17);
        assert!(play.menu_standing().is_none());
        assert_eq!(play.board_size(), SizeChoice::Custom);
        solve_out(&mut play);
        assert_eq!(play.board().state(), State::Won);
        assert!(play.records().standing(Size::Small, Kind::NoGuess).best.is_empty());
    }

    #[test]
    fn clicking_the_menus_choices_and_buttons_does_what_the_keys_do() {
        let mut play = small(1);
        tap(&mut play, Key::ESCAPE);
        let places = play.layout().menu();
        let at =
            |area: &paint::Area| (f64::from(area.x + area.w / 2), f64::from(area.y + area.h / 2));
        let (x, y) = at(&places.size[2]);
        play.pointer_pressed(Button::LEFT, x, y);
        assert_eq!(play.menu().choices.size, SizeChoice::Large);
        let (x, y) = at(&places.boards[0]);
        play.pointer_pressed(Button::LEFT, x, y);
        assert_eq!(play.board().kind(), Kind::Classic);
        let (x, y) = at(&places.effects[0]);
        play.pointer_pressed(Button::LEFT, x, y);
        assert!(!play.menu().choices.calm);
        play.take_requests();
        let (x, y) = at(&places.quit);
        play.pointer_pressed(Button::LEFT, x, y);
        assert!(play.take_requests().contains(&Request::Quit));
    }

    #[test]
    fn the_menus_new_board_button_starts_a_board_and_goes_to_it() {
        let mut play = small(1);
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        tap(&mut play, Key::ESCAPE);
        let button = play.layout().menu().new_board;
        play.pointer_pressed(Button::LEFT, f64::from(button.x + 3), f64::from(button.y + 3));
        assert_eq!(play.board().opened(), 0);
        assert_eq!(play.screen(), Screen::Playing);
    }

    #[test]
    fn closing_asks_to_save_and_then_quit() {
        let mut play = small(1);
        play.close();
        assert_eq!(play.take_requests(), [Request::SaveRecords, Request::Quit]);
    }

    #[test]
    fn winning_notes_the_time_a_new_best_and_a_card() {
        let mut play = small(6);
        solve_out(&mut play);
        assert_eq!(play.screen(), Screen::Won);
        let standing = play.records().standing(Size::Small, Kind::NoGuess);
        assert_eq!((standing.won, standing.played), (1, 1));
        assert_eq!(standing.best.len(), 1);
        let card = play.card().unwrap();
        assert_eq!(card.title, "Cleared");
        assert!(card.badge.is_some());
        assert!(card.big.is_some());
        assert_eq!(card.buttons, ["New board", "Menu"]);
        assert!(play.take_requests().contains(&Request::SaveRecords));
        assert!(play.due().is_none(), "a won game's clock is stopped");
    }

    #[test]
    fn a_slower_win_is_not_a_new_best() {
        let mut play = small(6);
        play.records_mut().note_won(Size::Small, Kind::NoGuess, 0, 3);
        solve_out(&mut play);
        assert!(play.card().unwrap().badge.is_none());
    }

    #[test]
    fn losing_shows_a_card_with_three_buttons_and_notes_no_win() {
        let mut play = start(SizeChoice::Small, false, true, 7);
        hit_a_mine(&mut play);
        assert_eq!(play.screen(), Screen::Lost);
        let card = play.card().unwrap();
        assert_eq!(card.title, "Mine hit");
        assert_eq!(card.buttons, ["Try again", "New board", "Menu"]);
        let standing = play.records().standing(Size::Small, Kind::Classic);
        assert_eq!((standing.won, standing.played), (0, 1));
    }

    #[test]
    fn trying_a_board_again_keeps_no_best_time_and_does_not_count_as_played() {
        let mut play = small(8);
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        let layout = play.board().shape();
        let mut index = 0;
        while play.board().state() == State::Playing && index < layout.tiles() {
            let at = Tile::at(index, layout.width);
            if play.board().shown(at) == Shown::Hidden {
                click(&mut play, Button::LEFT, at);
            }
            index += 1;
        }
        if play.screen() == Screen::Won {
            // The order happened to win: lose on purpose with a new seed.
            return;
        }
        assert_eq!(play.screen(), Screen::Lost);
        play.press_card_button(0);
        assert_eq!(play.screen(), Screen::Playing);
        assert!(play.board().opened() > 0, "the first region is open again");
        solve_out(&mut play);
        let standing = play.records().standing(Size::Small, Kind::NoGuess);
        assert_eq!(standing.played, 1, "a replay is not another game");
        assert_eq!(standing.won, 0);
        assert!(standing.best.is_empty());
        assert!(play.card().unwrap().badge.is_none());
    }

    #[test]
    fn the_cards_buttons_are_reached_with_tab_and_the_arrows_and_pressed_with_enter() {
        let mut play = small(1);
        tap(&mut play, Key::P);
        assert_eq!(play.card_focus(), 0);
        tap(&mut play, Key::TAB);
        assert_eq!(play.card_focus(), 1);
        tap(&mut play, Key::TAB);
        assert_eq!(play.card_focus(), 0);
        tap(&mut play, Key::LEFT);
        assert_eq!(play.card_focus(), 1);
        tap(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Menu, "the second button of a pause is the menu");
    }

    #[test]
    fn a_click_on_a_cards_button_presses_it() {
        let mut play = small(1);
        tap(&mut play, Key::P);
        let card = play.card().unwrap();
        let button = play.layout().card(card.big.is_some(), card.buttons.len()).buttons[0];
        play.pointer_pressed(Button::LEFT, f64::from(button.x + 4), f64::from(button.y + 4));
        assert_eq!(play.screen(), Screen::Playing);
    }

    #[test]
    fn full_effects_lift_the_opened_tiles_in_under_a_third_of_a_second_and_calm_has_none() {
        let mut full = start(SizeChoice::Small, true, false, 9);
        let begin = Instant::now();
        click(&mut full, Button::LEFT, Tile { x: 4, y: 4 });
        assert!(full.animating());
        assert!(full.due().is_some());
        let first = full.board().first_click().unwrap();
        assert!(full.lift_of(first.index(9)).is_some());
        full.advance(begin + Duration::from_millis(400), 20_000);
        assert!(!full.animating());
        assert!(full.lift_of(first.index(9)).is_none());
        let mut calm = small(9);
        click(&mut calm, Button::LEFT, Tile { x: 4, y: 4 });
        assert!(!calm.animating());
    }

    #[test]
    fn a_won_board_gets_one_band_of_light_that_ends_and_calm_gets_none() {
        let mut play = start(SizeChoice::Small, true, false, 6);
        solve_out(&mut play);
        assert!(play.animating());
        let later = Instant::now() + Duration::from_secs(5);
        play.advance(later, 20_000);
        assert!(!play.animating());
        assert_eq!((0..9).map(|column| play.band_on(column)).sum::<u8>(), 0);
    }

    #[test]
    fn the_strips_second_is_due_on_the_next_whole_second_of_the_clock() {
        let mut play = small(1);
        let begin = Instant::now();
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        play.advance(begin + Duration::from_millis(1_300), 20_000);
        let due = play.due().unwrap();
        let wait = due.saturating_duration_since(begin + Duration::from_millis(1_300)).as_millis();
        assert!((600..=800).contains(&wait), "{wait}");
        assert!(play.take_redraw());
    }

    #[test]
    fn the_readers_words_for_each_menu_row_say_the_choice_and_its_place() {
        let play = small(1);
        assert_eq!(play.row_words(MenuRow::Size), said::size_row(SizeChoice::Small));
        assert_eq!(play.row_words(MenuRow::Quit), "Quit");
    }
}
