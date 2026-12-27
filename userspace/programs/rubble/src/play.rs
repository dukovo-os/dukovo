// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens of Rubble Rebound and how input moves between them: the
//! menu, playing, paused, a level cleared and the game over.
//!
//! [`Play`] is everything the window's loop talks to. It takes keys by
//! their place ([`Key`]) and the pointer as positions while it is free
//! and as the mouse's own motion while it is held, runs the rules one
//! step at a time in [`Play::tick`], and hands the loop what it should do
//! ([`Request`]): quit, change to or from full screen, save the records,
//! or tell the screen reader something. It knows where each menu row and
//! button lies from the same [`Layout`] the painter draws with, so a click
//! lands on what the person sees. When a click or a key does nothing,
//! start with `Play::key_down` and `Play::pointer_pressed`.

use std::num::NonZeroU32;

use game_kit::keys::Key;
use game_kit::random::Random;

use crate::game::{Event, Game, Speed};
use crate::levels;
use crate::paint::Layout;
use crate::physics::{BRICK_HEIGHT, BRICK_WIDTH, FIELD_HEIGHT, FIELD_WIDTH, UNIT, WALL_TOP};
use crate::records::Records;
use crate::said;

/// How long a shard lives, in steps: about half a second.
const SHARD_STEPS: u16 = 120;
/// How far a shard's speed down grows in each step, in 256ths of a unit.
const SHARD_GRAVITY: i32 = 3;

/// What the window shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Screen {
    /// The menu.
    Menu,
    /// A game is running.
    Playing,
    /// A game waits behind the Paused card.
    Paused,
    /// A level is cleared and its card shows.
    Cleared,
    /// The game ended and its card shows.
    Over,
}

/// A row of the menu, from top to bottom.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuRow {
    /// The level to start at.
    StartAt,
    /// The ball's speed.
    Speed,
    /// Whether broken bricks burst into shards.
    Shards,
    /// The Play button.
    Play,
    /// The Quit button.
    Quit,
}

impl MenuRow {
    /// The rows from top to bottom.
    pub const ALL: [MenuRow; 5] =
        [MenuRow::StartAt, MenuRow::Speed, MenuRow::Shards, MenuRow::Play, MenuRow::Quit];

    fn moved(self, by: isize) -> MenuRow {
        let place = MenuRow::ALL.iter().position(|&row| row == self).unwrap_or(0) as isize;
        MenuRow::ALL[(place + by).rem_euclid(MenuRow::ALL.len() as isize) as usize]
    }
}

/// What the menu has chosen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Menu {
    /// The row that has the keyboard.
    pub focus: MenuRow,
    /// The level to start at, from 0.
    pub start_level: usize,
    /// The speed.
    pub speed: Speed,
    /// Whether broken bricks burst into shards.
    pub shards: bool,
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
}

/// A piece of a broken brick, falling and fading. Places are in 256ths of
/// a unit of the field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shard {
    /// Where its middle is across.
    pub x: i32,
    /// Where its middle is down.
    pub y: i32,
    /// Where its middle was before the last step.
    pub prev_x: i32,
    /// Where its middle was before the last step.
    pub prev_y: i32,
    vx: i32,
    vy: i32,
    /// How far it is turned, in degrees.
    pub angle: i32,
    spin: i32,
    /// Its size, in half units: the distance from its middle to a corner.
    pub size: i32,
    /// How many steps it has lived.
    pub age: u16,
    /// The column of the brick it came from, which gives its color.
    pub column: usize,
}

impl Shard {
    /// How much of it still shows, from 255 when it falls to 0 when it
    /// has lived [`SHARD_STEPS`].
    pub fn cover(&self) -> u8 {
        (255 * u32::from(SHARD_STEPS.saturating_sub(self.age)) / u32::from(SHARD_STEPS)) as u8
    }
}

/// What a card says.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Card {
    /// The title.
    pub title: String,
    /// The line under it.
    pub subtitle: String,
    /// The big number, if the card has one.
    pub big: Option<String>,
    /// Pairs of a quiet label and the bold words after it, on one line.
    pub line: Vec<(String, String)>,
    /// Whether it carries the badge for a new best.
    pub badge: bool,
    /// The default button's label.
    pub primary: &'static str,
    /// The other button's label.
    pub secondary: &'static str,
}

/// Which of the keys that steer are down.
#[derive(Clone, Copy, Debug, Default)]
struct Pressed {
    left: bool,
    right: bool,
    arrow_left: bool,
    arrow_right: bool,
    left_shift: bool,
    right_shift: bool,
}

/// How a game ended, for its card.
#[derive(Clone, Copy, Debug, Default)]
struct Ending {
    won: bool,
    new_best: bool,
}

/// The game's screens.
#[derive(Debug)]
pub struct Play {
    screen: Screen,
    menu: Menu,
    records: Records,
    random: Random,
    game: Option<Game>,
    shards: Vec<Shard>,
    shard_random: Random,
    window: (f32, f32),
    pressed: Pressed,
    requests: Vec<Request>,
    redraw: bool,
    /// Which of the card's two buttons has the keyboard: 0 the first, 1
    /// the second.
    card_focus: usize,
    cleared_bonus: u32,
    ending: Ending,
}

impl Play {
    /// The menu, set to the choices in `records`. Every game starts from
    /// a copy of `random`, so a seed gives the same capsules in each.
    /// `window` is the window's size in units.
    pub fn new(records: Records, random: Random, window: (f32, f32)) -> Play {
        let last = records.last;
        let speed = last.speed;
        let reached = records.reached(speed) as usize;
        let menu = Menu {
            focus: MenuRow::Speed,
            start_level: (last.start_level.max(1) as usize - 1).min(reached - 1),
            speed,
            shards: last.shards,
        };
        Play {
            screen: Screen::Menu,
            menu,
            records,
            random,
            game: None,
            shards: Vec::new(),
            shard_random: Random::seeded(0x5348_4152_4453),
            window,
            pressed: Pressed::default(),
            requests: Vec::new(),
            redraw: true,
            card_focus: 0,
            cleared_bonus: 0,
            ending: Ending::default(),
        }
    }

    /// Which screen shows.
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// What the menu has chosen.
    pub fn menu(&self) -> &Menu {
        &self.menu
    }

    /// The records, as they stand.
    pub fn records(&self) -> &Records {
        &self.records
    }

    /// The records, for a store that merges what another copy of the game
    /// saved into them.
    pub fn records_mut(&mut self) -> &mut Records {
        &mut self.records
    }

    /// The window is closing: notes the score of a game under way and asks
    /// for the records to be saved and the program to end.
    pub fn close(&mut self) {
        if let Some(game) = &self.game {
            self.records.note_score(game.speed(), game.score());
        }
        self.requests.push(Request::SaveRecords);
        self.requests.push(Request::Quit);
    }

    /// The game, if one has been started and not left.
    pub fn game(&self) -> Option<&Game> {
        self.game.as_ref()
    }

    /// The shards in the air.
    pub fn shards(&self) -> &[Shard] {
        &self.shards
    }

    /// Whether bursts of shards are on.
    pub fn shards_on(&self) -> bool {
        self.menu.shards
    }

    /// The window's size in units, as the layout is made from it.
    pub fn window(&self) -> (f32, f32) {
        self.window
    }

    /// Tells the screens the window's size in units.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.window = (width, height);
        self.redraw = true;
    }

    fn layout(&self) -> Layout {
        Layout::new(self.window.0, self.window.1)
    }

    /// Whether the pointer should be held in the window and hidden: only
    /// while a ball is in play.
    pub fn holds_pointer(&self) -> bool {
        self.screen == Screen::Playing && self.game.as_ref().is_some_and(Game::has_a_ball_in_play)
    }

    /// Whether the window should draw on every frame callback: while a
    /// game runs, and while shards still fall behind a card. Otherwise
    /// it draws only when [`Play::take_redraw`] says something changed.
    pub fn animating(&self) -> bool {
        self.screen == Screen::Playing
            || (matches!(self.screen, Screen::Cleared | Screen::Over) && !self.shards.is_empty())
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

    /// The card that shows, if one does.
    pub fn card(&self) -> Option<Card> {
        let game = self.game.as_ref()?;
        let level = game.level();
        let name = said::level_name(game.level_index() + 1, &level.name);
        let score = said::grouped(game.score());
        let best = self.records.best(game.speed());
        match self.screen {
            Screen::Paused => Some(Card {
                title: "Paused".to_owned(),
                subtitle: name,
                big: None,
                line: Vec::new(),
                badge: false,
                primary: "Go on",
                secondary: "Menu",
            }),
            Screen::Cleared if game.is_last_level() => Some(Card {
                title: "Every level cleared".to_owned(),
                subtitle: name,
                big: Some(format!("+{}", said::grouped(self.cleared_bonus))),
                line: vec![("Score".to_owned(), score)],
                badge: false,
                primary: "Finish",
                secondary: "Menu",
            }),
            Screen::Cleared => {
                let next = &levels::all()[game.level_index() + 1];
                Some(Card {
                    title: format!("Level {} cleared", game.level_index() + 1),
                    subtitle: level.name.clone(),
                    big: Some(format!("+{}", said::grouped(self.cleared_bonus))),
                    line: vec![
                        ("Score".to_owned(), score),
                        ("Next".to_owned(), said::level_name(game.level_index() + 2, &next.name)),
                    ],
                    badge: false,
                    primary: "Next level",
                    secondary: "Menu",
                })
            }
            Screen::Over => Some(Card {
                title: if self.ending.won { "You won" } else { "Game over" }.to_owned(),
                subtitle: name,
                big: Some(score),
                line: vec![(format!("Best at {}", game.speed().name()), said::grouped(best.score))],
                badge: self.ending.new_best,
                primary: "Play again",
                secondary: "Menu",
            }),
            Screen::Menu | Screen::Playing => None,
        }
    }

    /// Starts a game with what the menu chose.
    fn start_game(&mut self) {
        let menu = self.menu;
        self.records.last = crate::records::Choices {
            speed: menu.speed,
            start_level: menu.start_level as u32 + 1,
            shards: menu.shards,
        };
        self.shards.clear();
        self.ending = Ending::default();
        self.begin(Game::new(menu.speed, menu.start_level, self.random.clone()));
        self.requests.push(Request::SaveRecords);
    }

    /// Shows `game` as the one being played and tells the reader its level.
    fn begin(&mut self, game: Game) {
        let level = game.level_index() + 1;
        self.records.note_level(game.speed(), level as u32);
        self.requests.push(Request::Say(said::level_start(level, &game.level().name)));
        self.game = Some(game);
        self.screen = Screen::Playing;
        self.sync_keys();
        self.redraw = true;
    }

    /// Goes back to the menu, noting the score of a game left unfinished.
    fn leave_to_menu(&mut self) {
        if let Some(game) = self.game.take() {
            self.records.note_score(game.speed(), game.score());
            let reached = self.records.reached(self.menu.speed) as usize;
            self.menu.start_level = self.menu.start_level.min(reached - 1);
        }
        self.shards.clear();
        self.screen = Screen::Menu;
        self.requests.push(Request::SaveRecords);
        self.redraw = true;
    }

    fn pause(&mut self) {
        if self.screen == Screen::Playing {
            self.screen = Screen::Paused;
            self.card_focus = 0;
            self.sync_keys();
            self.requests.push(Request::Say(said::paused().to_owned()));
            self.redraw = true;
        }
    }

    fn resume(&mut self) {
        if self.screen == Screen::Paused {
            self.screen = Screen::Playing;
            self.sync_keys();
            self.redraw = true;
        }
    }

    /// Pauses a game when the window loses the keyboard, and lets go of
    /// every key, since the releases will not come.
    pub fn keyboard_lost(&mut self) {
        self.pressed = Pressed::default();
        self.pause();
    }

    /// Pauses a game when the window is minimized.
    pub fn minimized(&mut self) {
        self.pause();
    }

    /// Passes the held steering keys to the game, or none while it does
    /// not run.
    fn sync_keys(&mut self) {
        let held = self.pressed;
        let running = self.screen == Screen::Playing;
        if let Some(game) = &mut self.game {
            game.set_keys(
                running && (held.left || held.arrow_left),
                running && (held.right || held.arrow_right),
                held.left_shift || held.right_shift,
            );
        }
    }

    /// A key went down.
    pub fn key_down(&mut self, key: Key) {
        self.note_key(key, true);
        if key == Key::F11 {
            self.requests.push(Request::ToggleFullScreen);
            return;
        }
        match self.screen {
            Screen::Menu => self.menu_key(key),
            Screen::Playing => match key {
                Key::SPACE => {
                    if let Some(game) = &mut self.game {
                        game.launch();
                    }
                }
                Key::P | Key::ESCAPE => self.pause(),
                _ => {}
            },
            Screen::Paused | Screen::Cleared | Screen::Over => self.card_key(key),
        }
    }

    /// A key on a card. The arrows and Tab move the keyboard between its
    /// two buttons, and Enter or Space presses the one that has it. P and
    /// Esc go on from a pause; Esc on the other cards goes to the menu.
    fn card_key(&mut self, key: Key) {
        match key {
            Key::LEFT | Key::RIGHT | Key::UP | Key::DOWN | Key::TAB => {
                self.card_focus = 1 - self.card_focus;
                self.redraw = true;
            }
            Key::ENTER | Key::KEYPAD_ENTER | Key::SPACE => self.press_card_button(self.card_focus),
            Key::P | Key::ESCAPE if self.screen == Screen::Paused => self.resume(),
            Key::ESCAPE => self.leave_to_menu(),
            _ => {}
        }
    }

    /// Which of the card's two buttons has the keyboard: 0 the first, 1
    /// the second. Each card shows with the first.
    pub fn card_focus(&self) -> usize {
        self.card_focus
    }

    /// A key came up.
    pub fn key_up(&mut self, key: Key) {
        self.note_key(key, false);
    }

    fn note_key(&mut self, key: Key, down: bool) {
        match key {
            Key::A => self.pressed.left = down,
            Key::D => self.pressed.right = down,
            Key::LEFT => self.pressed.arrow_left = down,
            Key::RIGHT => self.pressed.arrow_right = down,
            Key::LEFT_SHIFT => self.pressed.left_shift = down,
            Key::RIGHT_SHIFT => self.pressed.right_shift = down,
            _ => return,
        }
        self.sync_keys();
    }

    fn menu_key(&mut self, key: Key) {
        self.redraw = true;
        match key {
            Key::UP => self.menu.focus = self.menu.focus.moved(-1),
            Key::DOWN => self.menu.focus = self.menu.focus.moved(1),
            Key::LEFT | Key::A => self.change(-1),
            Key::RIGHT | Key::D => self.change(1),
            Key::ENTER | Key::KEYPAD_ENTER | Key::SPACE => self.activate(self.menu.focus),
            _ => {}
        }
    }

    /// Changes the choice of the row that has the keyboard by one place.
    fn change(&mut self, by: isize) {
        match self.menu.focus {
            MenuRow::StartAt => {
                let reached = self.records.reached(self.menu.speed) as isize;
                self.menu.start_level =
                    (self.menu.start_level as isize + by).clamp(0, reached - 1) as usize;
            }
            MenuRow::Speed => {
                let place =
                    Speed::ALL.iter().position(|&speed| speed == self.menu.speed).unwrap_or(1)
                        as isize;
                let speed = Speed::ALL[(place + by).clamp(0, 2) as usize];
                self.choose_speed(speed);
            }
            MenuRow::Shards => self.menu.shards = by < 0,
            MenuRow::Play | MenuRow::Quit => {
                self.menu.focus = if by > 0 { MenuRow::Quit } else { MenuRow::Play };
            }
        }
    }

    /// Picks a speed and keeps the level to start at among those that
    /// speed has reached.
    fn choose_speed(&mut self, speed: Speed) {
        self.menu.speed = speed;
        let reached = self.records.reached(speed) as usize;
        self.menu.start_level = self.menu.start_level.min(reached - 1);
    }

    fn activate(&mut self, row: MenuRow) {
        match row {
            MenuRow::Quit => {
                self.requests.push(Request::SaveRecords);
                self.requests.push(Request::Quit);
            }
            _ => self.start_game(),
        }
    }

    /// What the default button of the card that shows does.
    fn press_primary(&mut self) {
        match self.screen {
            Screen::Paused => self.resume(),
            Screen::Cleared => self.finish_level(),
            Screen::Over => self.start_game(),
            Screen::Menu | Screen::Playing => {}
        }
    }

    /// Goes on from a cleared level: to the next, or to the end card
    /// after the last.
    fn finish_level(&mut self) {
        let Some(game) = &mut self.game else { return };
        if game.is_last_level() {
            self.ending =
                Ending { won: true, new_best: self.records.note_score(game.speed(), game.score()) };
            self.screen = Screen::Over;
            self.card_focus = 0;
            self.requests.push(Request::SaveRecords);
            self.requests.push(Request::Say(said::game_over(game.score(), self.ending.new_best)));
        } else {
            game.next_level();
            let level = game.level_index() + 1;
            let speed = game.speed();
            let name = game.level().name.clone();
            self.records.note_level(speed, level as u32);
            self.requests.push(Request::SaveRecords);
            self.requests.push(Request::Say(said::level_start(level, &name)));
            self.screen = Screen::Playing;
            self.sync_keys();
        }
        self.redraw = true;
    }

    /// The free pointer moved to (`x`, `y`) in window units. While a game
    /// runs the paddle follows it across the field.
    pub fn pointer_moved(&mut self, x: f32, _y: f32) {
        if self.screen != Screen::Playing {
            return;
        }
        let center = (self.layout().field_x(x) * UNIT as f32).round() as i32;
        if let Some(game) = &mut self.game {
            game.move_paddle_to(center);
        }
    }

    /// The mouse moved by (`dx`, `dy`) window units while the pointer is
    /// held: the paddle goes by that much across the field.
    pub fn pointer_motion(&mut self, dx: f32, _dy: f32) {
        if self.screen != Screen::Playing {
            return;
        }
        let by = (dx / self.layout().field_scale() * UNIT as f32).round() as i32;
        if let Some(game) = &mut self.game {
            game.move_paddle_by(by);
        }
    }

    /// The main button went down at (`x`, `y`) in window units.
    pub fn pointer_pressed(&mut self, x: f32, y: f32) {
        match self.screen {
            Screen::Menu => self.click_menu(x, y),
            Screen::Playing => {
                if let Some(game) = &mut self.game {
                    game.launch();
                }
            }
            Screen::Paused | Screen::Cleared | Screen::Over => self.click_card(x, y),
        }
    }

    fn click_menu(&mut self, x: f32, y: f32) {
        let layout = self.layout().menu();
        self.redraw = true;
        if layout.play.contains(x, y) {
            self.pick(MenuRow::Play, 0);
        } else if layout.quit.contains(x, y) {
            self.pick(MenuRow::Quit, 0);
        } else if layout.start_at.contains(x, y) {
            self.menu.focus = MenuRow::StartAt;
            let reached = self.records.reached(self.menu.speed) as usize;
            self.menu.start_level = (self.menu.start_level + 1) % reached;
        } else if layout.start_row.contains(x, y) {
            self.menu.focus = MenuRow::StartAt;
        } else if let Some(index) = layout.speed.iter().position(|chip| chip.contains(x, y)) {
            self.pick(MenuRow::Speed, index);
        } else if layout.speed_row.contains(x, y) {
            self.menu.focus = MenuRow::Speed;
        } else if let Some(index) = layout.shards.iter().position(|chip| chip.contains(x, y)) {
            self.pick(MenuRow::Shards, index);
        } else if layout.shards_row.contains(x, y) {
            self.menu.focus = MenuRow::Shards;
        }
    }

    /// Chooses the `choice`th choice of `row`, counted from 0 in the order
    /// the menu shows them (levels from the first, speeds, shards On then
    /// Off), or presses a button, as a click on it does. A choice the row
    /// does not have is ignored. Only the menu takes it.
    pub fn pick(&mut self, row: MenuRow, choice: usize) {
        if self.screen != Screen::Menu {
            return;
        }
        self.menu.focus = row;
        self.redraw = true;
        match row {
            MenuRow::StartAt => {
                if choice < self.records.reached(self.menu.speed) as usize {
                    self.menu.start_level = choice;
                }
            }
            MenuRow::Speed => {
                if let Some(&speed) = Speed::ALL.get(choice) {
                    self.choose_speed(speed);
                }
            }
            MenuRow::Shards => {
                if choice < 2 {
                    self.menu.shards = choice == 0;
                }
            }
            MenuRow::Play | MenuRow::Quit => self.activate(row),
        }
    }

    /// Presses the `index`th button of the card that shows, counted from 0
    /// as [`Card`] gives them: the primary one, then the other. Nothing
    /// happens when no card shows or it has no such button.
    pub fn press_card_button(&mut self, index: usize) {
        if !matches!(self.screen, Screen::Paused | Screen::Cleared | Screen::Over) {
            return;
        }
        match index {
            0 => self.press_primary(),
            1 => self.leave_to_menu(),
            _ => {}
        }
    }

    fn click_card(&mut self, x: f32, y: f32) {
        let card = self.layout().card(self.screen != Screen::Paused);
        if card.primary.contains(x, y) {
            self.press_card_button(0);
        } else if card.secondary.contains(x, y) {
            self.press_card_button(1);
        }
    }

    /// Runs one step of the rules, which the loop calls 240 times for
    /// each second of game time, and returns what happened in it.
    pub fn tick(&mut self) -> Vec<Event> {
        self.step_shards();
        if self.screen != Screen::Playing {
            return Vec::new();
        }
        let Some(game) = &mut self.game else { return Vec::new() };
        let events = game.step();
        for event in &events {
            self.react(*event);
        }
        events
    }

    /// Does what an event asks of the screens: bursts, words for the
    /// reader and the change to a card.
    fn react(&mut self, event: Event) {
        let Some(game) = &self.game else { return };
        match event {
            Event::Broke { column, row } => {
                if self.menu.shards {
                    self.burst(column, row);
                }
            }
            Event::Caught(power) => {
                self.requests.push(Request::Say(said::capsule(power).to_owned()));
            }
            Event::ExtraLife => self.requests.push(Request::Say(said::extra_life().to_owned())),
            Event::LostLife { lives } => self.requests.push(Request::Say(said::life_lost(lives))),
            Event::Cleared { bonus, .. } => {
                let (speed, score, number) = (game.speed(), game.score(), game.level_index() + 1);
                self.records.note_score(speed, score);
                self.cleared_bonus = bonus;
                self.screen = Screen::Cleared;
                self.card_focus = 0;
                self.requests.push(Request::SaveRecords);
                self.requests.push(Request::Say(said::cleared(number, bonus)));
                self.sync_keys();
                self.redraw = true;
            }
            Event::Over => {
                let (speed, score) = (game.speed(), game.score());
                let new_best = self.records.note_score(speed, score);
                self.ending = Ending { won: false, new_best };
                self.screen = Screen::Over;
                self.card_focus = 0;
                self.requests.push(Request::SaveRecords);
                self.requests.push(Request::Say(said::game_over(score, new_best)));
                self.sync_keys();
                self.redraw = true;
            }
            Event::Hit { .. } | Event::LostBall => {}
        }
    }

    /// Throws 6 to 10 shards from the brick at `column` and `row`.
    fn burst(&mut self, column: usize, row: usize) {
        let x = (column as i32 * BRICK_WIDTH + BRICK_WIDTH / 2) * UNIT;
        let y = (WALL_TOP + row as i32 * BRICK_HEIGHT + BRICK_HEIGHT / 2) * UNIT;
        let count = 6 + draw(&mut self.shard_random, 5);
        for _ in 0..count {
            let random = &mut self.shard_random;
            let (vx, vy) = ((draw(random, 201) - 100) * UNIT / 240, -draw(random, 90) * UNIT / 240);
            let (angle, spin, size) =
                (draw(random, 360), draw(random, 13) - 6, 7 + draw(random, 9));
            self.shards.push(Shard {
                x: x + (draw(random, 41) - 20) * UNIT,
                y: y + (draw(random, 17) - 8) * UNIT,
                prev_x: x,
                prev_y: y,
                vx,
                vy,
                angle,
                spin,
                size,
                age: 0,
                column,
            });
        }
    }

    fn step_shards(&mut self) {
        if self.shards.is_empty() {
            return;
        }
        let (right, bottom) = (FIELD_WIDTH * UNIT, FIELD_HEIGHT * UNIT);
        for shard in &mut self.shards {
            shard.prev_x = shard.x;
            shard.prev_y = shard.y;
            shard.x = (shard.x + shard.vx).clamp(0, right);
            shard.y = (shard.y + shard.vy).clamp(0, bottom);
            shard.vy += SHARD_GRAVITY;
            shard.angle += shard.spin;
            shard.age += 1;
        }
        self.shards.retain(|shard| shard.age < SHARD_STEPS);
    }
}

/// A number from 0 up to but not including `bound`, which is not 0.
fn draw(random: &mut Random, bound: u32) -> i32 {
    random.below(NonZeroU32::new(bound).unwrap_or(NonZeroU32::MIN)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::START_LIVES;
    use crate::paint::Area;
    use crate::records::Choices;

    const WINDOW: (f32, f32) = (776.0, 680.0);

    fn menu_play() -> Play {
        Play::new(Records::default(), Random::seeded(7), WINDOW)
    }

    fn menu_play_reaching(speed: Speed, level: u32) -> Play {
        let mut records = Records::default();
        records.note_level(speed, level);
        Play::new(records, Random::seeded(7), WINDOW)
    }

    fn press(play: &mut Play, key: Key) {
        play.key_down(key);
        play.key_up(key);
    }

    fn click(play: &mut Play, area: Area) {
        play.pointer_pressed(area.x + area.w / 2.0, area.y + area.h / 2.0);
    }

    fn started() -> Play {
        let mut play = menu_play();
        press(&mut play, Key::ENTER);
        play.take_requests();
        play
    }

    /// Plays with a paddle that follows the lowest ball until the screen
    /// changes, and returns how many steps that took.
    fn follow_the_ball(play: &mut Play, limit: u32) -> u32 {
        let aims = [-30.0_f32, 24.0, -12.0, 36.0, 0.0, -36.0, 12.0, 30.0];
        let layout = Layout::new(play.window().0, play.window().1);
        for step in 0..limit {
            if play.screen() != Screen::Playing {
                return step;
            }
            let game = play.game().unwrap();
            if game.is_holding_a_ball() {
                press(play, Key::SPACE);
            }
            let game = play.game().unwrap();
            let lowest = game
                .field()
                .balls
                .iter()
                .filter(|ball| ball.held.is_none())
                .max_by_key(|ball| ball.y);
            if let Some(ball) = lowest {
                let aim = aims[step as usize / 200 % aims.len()];
                let across = ball.x as f32 / UNIT as f32 - aim;
                play.pointer_moved(layout.field().x + across * layout.field_scale(), 0.0);
            }
            play.tick();
        }
        limit
    }

    /// Plays with the paddle kept as far from the lowest ball as the
    /// field allows until the game is over.
    fn lose_every_life(play: &mut Play) {
        let layout = Layout::new(play.window().0, play.window().1);
        for _ in 0..600_000 {
            if play.screen() != Screen::Playing {
                return;
            }
            if play.game().unwrap().is_holding_a_ball() {
                press(play, Key::SPACE);
            }
            let lowest = play
                .game()
                .unwrap()
                .field()
                .balls
                .iter()
                .filter(|ball| ball.held.is_none())
                .map(|ball| ball.x)
                .next();
            if let Some(x) = lowest {
                let away = if x < 364 * UNIT { FIELD_WIDTH } else { 0 };
                play.pointer_moved(layout.field().x + away as f32 * layout.field_scale(), 0.0);
            }
            play.tick();
        }
        panic!("the game did not end");
    }

    #[test]
    fn the_menu_opens_with_normal_speed_shards_on_and_the_keyboard_on_speed() {
        let play = menu_play();
        assert_eq!(play.screen(), Screen::Menu);
        assert_eq!(
            *play.menu(),
            Menu { focus: MenuRow::Speed, start_level: 0, speed: Speed::Normal, shards: true }
        );
        assert!(play.game().is_none());
    }

    #[test]
    fn up_and_down_choose_a_row_and_go_round() {
        let mut play = menu_play();
        let mut rows = vec![play.menu().focus];
        for _ in 0..5 {
            press(&mut play, Key::DOWN);
            rows.push(play.menu().focus);
        }
        assert_eq!(
            rows,
            [
                MenuRow::Speed,
                MenuRow::Shards,
                MenuRow::Play,
                MenuRow::Quit,
                MenuRow::StartAt,
                MenuRow::Speed
            ]
        );
        press(&mut play, Key::UP);
        assert_eq!(play.menu().focus, MenuRow::StartAt);
        press(&mut play, Key::UP);
        assert_eq!(play.menu().focus, MenuRow::Quit);
    }

    #[test]
    fn left_and_right_change_the_speed_and_stop_at_its_ends() {
        let mut play = menu_play();
        press(&mut play, Key::LEFT);
        assert_eq!(play.menu().speed, Speed::Relaxed);
        press(&mut play, Key::LEFT);
        assert_eq!(play.menu().speed, Speed::Relaxed);
        press(&mut play, Key::D);
        press(&mut play, Key::RIGHT);
        press(&mut play, Key::RIGHT);
        assert_eq!(play.menu().speed, Speed::Fast);
    }

    #[test]
    fn left_and_right_turn_shards_on_and_off() {
        let mut play = menu_play();
        press(&mut play, Key::DOWN);
        press(&mut play, Key::LEFT);
        assert!(play.menu().shards, "Left on a two-choice row stays at the first choice");
        press(&mut play, Key::RIGHT);
        assert!(!play.menu().shards);
        press(&mut play, Key::LEFT);
        assert!(play.menu().shards);
        assert!(play.shards_on());
    }

    #[test]
    fn start_at_offers_only_the_levels_reached_at_the_chosen_speed() {
        let mut play = menu_play_reaching(Speed::Normal, 7);
        press(&mut play, Key::UP);
        assert_eq!(play.menu().focus, MenuRow::StartAt);
        for _ in 0..20 {
            press(&mut play, Key::RIGHT);
        }
        assert_eq!(play.menu().start_level, 6, "level 7, Keystone, is the last reached");
        press(&mut play, Key::LEFT);
        assert_eq!(play.menu().start_level, 5);
        for _ in 0..20 {
            press(&mut play, Key::LEFT);
        }
        assert_eq!(play.menu().start_level, 0);
    }

    #[test]
    fn the_levels_reached_belong_to_each_speed() {
        let mut play = menu_play_reaching(Speed::Normal, 7);
        press(&mut play, Key::UP);
        for _ in 0..20 {
            press(&mut play, Key::RIGHT);
        }
        assert_eq!(play.menu().start_level, 6);
        press(&mut play, Key::DOWN);
        press(&mut play, Key::RIGHT);
        assert_eq!(play.menu().speed, Speed::Fast);
        assert_eq!(play.menu().start_level, 0, "Fast has reached only level 1");
        press(&mut play, Key::UP);
        press(&mut play, Key::RIGHT);
        assert_eq!(play.menu().start_level, 0);
    }

    #[test]
    fn the_last_choices_come_back_the_next_time() {
        let mut records = Records::default();
        records.note_level(Speed::Fast, 9);
        records.last = Choices { speed: Speed::Fast, start_level: 9, shards: false };
        let play = Play::new(records, Random::seeded(1), WINDOW);
        assert_eq!(play.menu().speed, Speed::Fast);
        assert_eq!(play.menu().start_level, 8);
        assert!(!play.menu().shards);
    }

    #[test]
    fn choices_for_a_level_not_reached_are_pulled_back() {
        let mut records = Records::default();
        records.last = Choices { speed: Speed::Normal, start_level: 15, shards: true };
        let play = Play::new(records, Random::seeded(1), WINDOW);
        assert_eq!(play.menu().start_level, 0);
    }

    #[test]
    fn enter_starts_a_game_at_the_chosen_level_and_speed() {
        let mut play = menu_play_reaching(Speed::Fast, 4);
        press(&mut play, Key::RIGHT);
        press(&mut play, Key::UP);
        for _ in 0..3 {
            press(&mut play, Key::RIGHT);
        }
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Playing);
        let game = play.game().unwrap();
        assert_eq!((game.level_index(), game.speed()), (3, Speed::Fast));
        assert_eq!((game.lives(), game.score()), (START_LIVES, 0));
        let requests = play.take_requests();
        assert!(requests.contains(&Request::Say("Level 4, Wave".to_owned())));
        assert!(requests.contains(&Request::SaveRecords));
        assert_eq!(
            play.records().last,
            Choices { speed: Speed::Fast, start_level: 4, shards: true }
        );
    }

    #[test]
    fn the_play_button_and_a_click_on_it_start_a_game() {
        let mut play = menu_play();
        press(&mut play, Key::DOWN);
        press(&mut play, Key::DOWN);
        assert_eq!(play.menu().focus, MenuRow::Play);
        press(&mut play, Key::SPACE);
        assert_eq!(play.screen(), Screen::Playing);
        let mut play = menu_play();
        click(&mut play, Layout::new(776.0, 680.0).menu().play);
        assert_eq!(play.screen(), Screen::Playing);
    }

    #[test]
    fn quit_asks_the_loop_to_save_and_close() {
        let mut play = menu_play();
        press(&mut play, Key::UP);
        press(&mut play, Key::UP);
        assert_eq!(play.menu().focus, MenuRow::Quit);
        press(&mut play, Key::ENTER);
        assert_eq!(play.take_requests(), [Request::SaveRecords, Request::Quit]);
        let mut play = menu_play();
        click(&mut play, Layout::new(776.0, 680.0).menu().quit);
        assert_eq!(play.take_requests(), [Request::SaveRecords, Request::Quit]);
    }

    #[test]
    fn clicks_choose_a_speed_a_shards_setting_and_cycle_the_level() {
        let mut play = menu_play_reaching(Speed::Normal, 3);
        let menu = Layout::new(776.0, 680.0).menu();
        click(&mut play, menu.speed[0]);
        assert_eq!(play.menu().speed, Speed::Relaxed);
        click(&mut play, menu.speed[1]);
        assert_eq!(play.menu().speed, Speed::Normal);
        click(&mut play, menu.shards[1]);
        assert!(!play.menu().shards);
        assert_eq!(play.menu().focus, MenuRow::Shards);
        click(&mut play, menu.shards[0]);
        assert!(play.menu().shards);
        let starts: Vec<usize> = (0..4)
            .map(|_| {
                click(&mut play, menu.start_at);
                play.menu().start_level
            })
            .collect();
        assert_eq!(starts, [1, 2, 0, 1]);
        assert_eq!(play.menu().focus, MenuRow::StartAt);
    }

    #[test]
    fn a_click_on_a_row_but_not_a_choice_moves_the_keyboard_there() {
        let mut play = menu_play();
        let menu = Layout::new(776.0, 680.0).menu();
        click(&mut play, menu.shards_row);
        assert_eq!(play.menu().focus, MenuRow::Shards);
        play.pointer_pressed(5.0, 5.0);
        assert_eq!(play.menu().focus, MenuRow::Shards);
    }

    #[test]
    fn picking_a_choice_does_what_a_click_on_it_does() {
        let mut play = menu_play_reaching(Speed::Normal, 5);
        play.pick(MenuRow::Speed, 2);
        assert_eq!((play.menu().speed, play.menu().focus), (Speed::Fast, MenuRow::Speed));
        play.pick(MenuRow::Speed, 1);
        assert_eq!(play.menu().speed, Speed::Normal);
        play.pick(MenuRow::Shards, 1);
        assert!(!play.menu().shards);
        play.pick(MenuRow::Shards, 0);
        assert!(play.menu().shards);
        play.pick(MenuRow::StartAt, 3);
        assert_eq!(play.menu().start_level, 3);
        play.pick(MenuRow::StartAt, 5);
        assert_eq!(play.menu().start_level, 3, "a level not reached is not chosen");
        play.pick(MenuRow::Speed, 9);
        assert_eq!(play.menu().speed, Speed::Normal);
        play.pick(MenuRow::Play, 0);
        assert_eq!(play.screen(), Screen::Playing);
        assert_eq!(play.game().unwrap().level_index(), 3);
        play.pick(MenuRow::Quit, 0);
        assert_eq!(play.screen(), Screen::Playing, "only the menu takes a pick");
    }

    #[test]
    fn picking_quit_saves_and_quits() {
        let mut play = menu_play();
        play.pick(MenuRow::Quit, 0);
        assert_eq!(play.take_requests(), [Request::SaveRecords, Request::Quit]);
    }

    #[test]
    fn a_card_button_pressed_by_number_does_what_its_click_does() {
        let mut play = started();
        press(&mut play, Key::P);
        play.press_card_button(2);
        assert_eq!(play.screen(), Screen::Paused);
        play.press_card_button(0);
        assert_eq!(play.screen(), Screen::Playing);
        press(&mut play, Key::P);
        play.press_card_button(1);
        assert_eq!(play.screen(), Screen::Menu);
        play.press_card_button(0);
        assert_eq!(play.screen(), Screen::Menu, "with no card there is no button");
    }

    #[test]
    fn the_keys_move_between_a_cards_buttons_and_press_the_one_with_the_keyboard() {
        let mut play = started();
        press(&mut play, Key::P);
        assert_eq!(play.card_focus(), 0);
        for key in [Key::RIGHT, Key::LEFT, Key::DOWN, Key::UP, Key::TAB] {
            press(&mut play, key);
            assert_eq!(play.screen(), Screen::Paused, "{key:?} only moves the keyboard");
        }
        assert_eq!(play.card_focus(), 1, "five moves between two buttons end on the second");
        press(&mut play, Key::SPACE);
        assert_eq!(play.screen(), Screen::Menu, "Space presses Menu");
        press(&mut play, Key::ENTER);
        press(&mut play, Key::P);
        assert_eq!(play.card_focus(), 0, "each card shows with its first button");
        press(&mut play, Key::TAB);
        press(&mut play, Key::ESCAPE);
        assert_eq!(
            play.screen(),
            Screen::Playing,
            "Esc goes on from a pause wherever the keyboard is"
        );
        press(&mut play, Key::P);
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Playing, "Enter presses Go on");
    }

    #[test]
    fn closing_notes_the_score_of_a_game_under_way_and_saves() {
        let mut play = started();
        play.close();
        assert_eq!(play.take_requests(), [Request::SaveRecords, Request::Quit]);
        let mut menu = menu_play();
        menu.close();
        assert_eq!(menu.take_requests(), [Request::SaveRecords, Request::Quit]);
    }

    #[test]
    fn f11_asks_for_full_screen_on_every_screen() {
        let mut play = menu_play();
        press(&mut play, Key::F11);
        assert_eq!(play.take_requests(), [Request::ToggleFullScreen]);
        press(&mut play, Key::ENTER);
        play.take_requests();
        press(&mut play, Key::F11);
        assert_eq!(play.take_requests(), [Request::ToggleFullScreen]);
        press(&mut play, Key::P);
        play.take_requests();
        press(&mut play, Key::F11);
        assert_eq!(play.take_requests(), [Request::ToggleFullScreen]);
        assert_eq!(play.screen(), Screen::Paused);
    }

    #[test]
    fn the_pointer_is_held_only_while_a_ball_is_in_play() {
        let mut play = started();
        assert!(!play.holds_pointer(), "the ball waits on the paddle");
        press(&mut play, Key::SPACE);
        assert!(play.holds_pointer());
        press(&mut play, Key::P);
        assert!(!play.holds_pointer());
        press(&mut play, Key::P);
        assert!(play.holds_pointer());
        play.keyboard_lost();
        assert!(!play.holds_pointer());
        assert!(!menu_play().holds_pointer());
    }

    #[test]
    fn a_click_launches_the_ball() {
        let mut play = started();
        play.pointer_pressed(300.0, 300.0);
        assert!(play.game().unwrap().has_a_ball_in_play());
    }

    #[test]
    fn p_and_escape_pause_and_go_on() {
        for key in [Key::P, Key::ESCAPE] {
            let mut play = started();
            press(&mut play, key);
            assert_eq!(play.screen(), Screen::Paused);
            press(&mut play, key);
            assert_eq!(play.screen(), Screen::Playing);
        }
    }

    #[test]
    fn the_game_pauses_when_the_window_loses_the_keyboard_or_is_minimized() {
        let mut play = started();
        play.keyboard_lost();
        assert_eq!(play.screen(), Screen::Paused);
        press(&mut play, Key::P);
        play.minimized();
        assert_eq!(play.screen(), Screen::Paused);
        play.keyboard_lost();
        assert_eq!(play.screen(), Screen::Paused, "pausing twice stays paused");
        let mut menu = menu_play();
        menu.keyboard_lost();
        assert_eq!(menu.screen(), Screen::Menu);
    }

    #[test]
    fn a_pause_is_said_once() {
        let paused = Request::Say("Paused".to_owned());
        let mut play = started();
        play.take_requests();
        press(&mut play, Key::P);
        assert_eq!(play.take_requests(), std::slice::from_ref(&paused));
        play.keyboard_lost();
        assert_eq!(play.take_requests(), [], "a game already paused is not said again");
        press(&mut play, Key::P);
        play.take_requests();
        play.keyboard_lost();
        assert_eq!(play.take_requests(), [paused]);
    }

    #[test]
    fn nothing_moves_while_paused() {
        let mut play = started();
        press(&mut play, Key::SPACE);
        play.tick();
        press(&mut play, Key::P);
        let before = play.game().unwrap().field().balls[0].clone();
        for _ in 0..100 {
            play.tick();
        }
        assert_eq!(play.game().unwrap().field().balls[0], before);
    }

    #[test]
    fn the_paused_card_has_go_on_and_menu_and_both_work() {
        let mut play = started();
        press(&mut play, Key::P);
        let card = play.card().unwrap();
        assert_eq!(
            (card.title.as_str(), card.primary, card.secondary),
            ("Paused", "Go on", "Menu")
        );
        assert_eq!(card.subtitle, "Level 1, Arch");
        let layout = Layout::new(776.0, 680.0).card(false);
        click(&mut play, layout.primary);
        assert_eq!(play.screen(), Screen::Playing);
        press(&mut play, Key::P);
        click(&mut play, layout.secondary);
        assert_eq!(play.screen(), Screen::Menu);
        assert!(play.game().is_none());
    }

    #[test]
    fn leaving_a_game_for_the_menu_saves_what_it_scored() {
        let mut play = started();
        follow_the_ball(&mut play, 2000);
        let score = play.game().unwrap().score();
        assert!(score > 0);
        press(&mut play, Key::P);
        click(&mut play, Layout::new(776.0, 680.0).card(false).secondary);
        assert_eq!(play.records().best(Speed::Normal).score, score);
        assert!(play.take_requests().contains(&Request::SaveRecords));
    }

    #[test]
    fn the_free_pointer_moves_the_paddle_across_the_field() {
        let mut play = started();
        let layout = Layout::new(776.0, 680.0);
        let field = layout.field();
        play.pointer_moved(field.x + field.w / 4.0, 100.0);
        play.tick();
        let center = play.game().unwrap().field().paddle.center / UNIT;
        assert!((center - 182).abs() <= 1, "{center}");
    }

    #[test]
    fn the_mouses_own_motion_moves_the_paddle_by_that_much() {
        let mut play = started();
        play.tick();
        let before = play.game().unwrap().field().paddle.center;
        let scale = Layout::new(776.0, 680.0).field_scale();
        play.pointer_motion(30.0, 500.0);
        play.tick();
        let by = (play.game().unwrap().field().paddle.center - before) as f32 / UNIT as f32;
        assert!((by - 30.0 / scale).abs() < 0.1, "{by}");
        let mut paused = started();
        press(&mut paused, Key::P);
        let before = paused.game().unwrap().field().paddle.center;
        paused.pointer_motion(30.0, 0.0);
        paused.tick();
        assert_eq!(paused.game().unwrap().field().paddle.center, before);
    }

    #[test]
    fn the_keyboard_steers_by_arrows_and_the_places_of_a_and_d_and_stops_when_paused() {
        for (key, direction) in [(Key::RIGHT, 1), (Key::D, 1), (Key::LEFT, -1), (Key::A, -1)] {
            let mut play = started();
            let before = play.game().unwrap().field().paddle.center;
            play.key_down(key);
            for _ in 0..20 {
                play.tick();
            }
            let moved = play.game().unwrap().field().paddle.center - before;
            assert_eq!(moved.signum(), direction, "{key:?}");
            play.key_up(key);
            let at = play.game().unwrap().field().paddle.center;
            play.tick();
            assert_eq!(play.game().unwrap().field().paddle.center, at);
        }
        let mut play = started();
        play.key_down(Key::RIGHT);
        press(&mut play, Key::P);
        let at = play.game().unwrap().field().paddle.center;
        for _ in 0..20 {
            play.tick();
        }
        assert_eq!(play.game().unwrap().field().paddle.center, at);
        press(&mut play, Key::P);
        for _ in 0..20 {
            play.tick();
        }
        assert!(
            play.game().unwrap().field().paddle.center > at,
            "a key held through a pause still counts"
        );
    }

    #[test]
    fn a_key_let_go_while_the_window_was_away_does_not_stay_down() {
        let mut play = started();
        play.key_down(Key::RIGHT);
        play.keyboard_lost();
        press(&mut play, Key::P);
        let at = play.game().unwrap().field().paddle.center;
        for _ in 0..20 {
            play.tick();
        }
        assert_eq!(play.game().unwrap().field().paddle.center, at);
    }

    #[test]
    fn a_cleared_level_shows_its_card_with_the_bonus_and_the_next_level() {
        let mut play = started();
        let steps = follow_the_ball(&mut play, 600_000);
        assert!(steps < 600_000);
        assert_eq!(play.screen(), Screen::Cleared);
        let card = play.card().unwrap();
        assert_eq!(card.title, "Level 1 cleared");
        assert_eq!(card.subtitle, "Arch");
        assert_eq!(card.big.as_deref(), Some("+100"));
        assert_eq!(card.line[1], ("Next".to_owned(), "Level 2, Diamond".to_owned()));
        assert_eq!((card.primary, card.secondary), ("Next level", "Menu"));
        let requests = play.take_requests();
        assert!(requests.contains(&Request::Say("Level 1 cleared, 100 points".to_owned())));
    }

    #[test]
    fn next_level_goes_on_with_the_score_and_marks_the_level_reached() {
        let mut play = started();
        follow_the_ball(&mut play, 600_000);
        let score = play.game().unwrap().score();
        play.take_requests();
        click(&mut play, Layout::new(776.0, 680.0).card(true).primary);
        assert_eq!(play.screen(), Screen::Playing);
        let game = play.game().unwrap();
        assert_eq!((game.level_index(), game.score()), (1, score));
        assert_eq!(play.records().reached(Speed::Normal), 2);
        assert!(play.take_requests().contains(&Request::Say("Level 2, Diamond".to_owned())));
    }

    #[test]
    fn escape_on_a_cleared_card_goes_to_the_menu_where_the_new_level_can_be_chosen() {
        let mut play = started();
        follow_the_ball(&mut play, 600_000);
        press(&mut play, Key::ESCAPE);
        assert_eq!(play.screen(), Screen::Menu);
        press(&mut play, Key::UP);
        press(&mut play, Key::RIGHT);
        assert_eq!(play.menu().start_level, 0, "level 2 is not reached until it starts");
    }

    #[test]
    fn losing_every_life_ends_the_game_and_the_card_tells_the_best() {
        let mut play = started();
        lose_every_life(&mut play);
        assert_eq!(play.screen(), Screen::Over);
        let card = play.card().unwrap();
        assert_eq!(card.title, "Game over");
        assert_eq!((card.primary, card.secondary), ("Play again", "Menu"));
        let score = play.game().unwrap().score();
        assert_eq!(card.big, Some(said::grouped(score)));
        assert_eq!(card.badge, score > 0, "any score above nothing beats the empty best");
        let said = play.take_requests();
        assert!(said.contains(&Request::Say("Life lost, 2 lives left".to_owned())));
        assert!(said.contains(&Request::Say("Life lost, no lives left".to_owned())));
        assert!(said.iter().any(|request| matches!(request, Request::Say(words) if words.starts_with("Game over, score"))));
    }

    #[test]
    fn a_new_best_is_noted_for_the_speed_played_and_told() {
        let mut play = started();
        lose_every_life(&mut play);
        let score = play.game().unwrap().score();
        assert!(score > 0);
        let card = play.card().unwrap();
        assert!(card.badge);
        assert_eq!(play.records().best(Speed::Normal).score, score);
        assert_eq!(play.records().best(Speed::Fast).score, 0);
        let words = format!("Game over, score {}, new best score", said::grouped(score));
        assert!(play.take_requests().contains(&Request::Say(words)));
        press(&mut play, Key::ENTER);
        lose_every_life(&mut play);
        assert_eq!(play.card().unwrap().badge, play.game().unwrap().score() > score);
    }

    #[test]
    fn play_again_starts_a_fresh_game_with_the_same_choices_and_menu_leaves() {
        let mut play = started();
        lose_every_life(&mut play);
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Playing);
        assert_eq!(play.game().unwrap().lives(), START_LIVES);
        lose_every_life(&mut play);
        click(&mut play, Layout::new(776.0, 680.0).card(true).secondary);
        assert_eq!(play.screen(), Screen::Menu);
    }

    #[test]
    fn clearing_the_last_level_offers_finish_and_then_the_won_card() {
        let mut play = menu_play_reaching(Speed::Normal, 20);
        press(&mut play, Key::UP);
        for _ in 0..30 {
            press(&mut play, Key::RIGHT);
        }
        press(&mut play, Key::ENTER);
        assert_eq!(play.game().unwrap().level_index(), 19);
        follow_the_ball(&mut play, 600_000);
        assert_eq!(play.screen(), Screen::Cleared);
        let card = play.card().unwrap();
        assert_eq!((card.title.as_str(), card.primary), ("Every level cleared", "Finish"));
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Over);
        assert_eq!(play.card().unwrap().title, "You won");
    }

    #[test]
    fn broken_bricks_burst_into_shards_that_fall_and_are_gone_in_half_a_second() {
        let mut play = started();
        let mut most = 0;
        for step in 0..30_000 {
            if play.game().unwrap().is_holding_a_ball() {
                press(&mut play, Key::SPACE);
            }
            let ball_x = play.game().unwrap().field().balls[0].x as f32 / UNIT as f32;
            let layout = Layout::new(776.0, 680.0);
            play.pointer_moved(layout.field().x + ball_x * layout.field_scale(), 0.0);
            let events = play.tick();
            most = most.max(play.shards().len());
            if events.iter().any(|event| matches!(event, Event::Broke { .. })) {
                assert!(play.shards().len() >= 6, "step {step}");
                break;
            }
        }
        assert!((6..=10).contains(&most), "{most}");
        for _ in 0..SHARD_STEPS {
            play.tick();
        }
        assert!(play.shards().iter().all(|shard| shard.age < SHARD_STEPS));
    }

    #[test]
    fn with_shards_off_a_broken_brick_simply_goes() {
        let mut records = Records::default();
        records.last.shards = false;
        let mut play = Play::new(records, Random::seeded(7), WINDOW);
        press(&mut play, Key::ENTER);
        follow_the_ball(&mut play, 20_000);
        assert!(play.game().unwrap().score() > 0);
        assert!(play.shards().is_empty());
    }

    #[test]
    fn a_shard_fades_as_it_ages_and_stays_in_the_field() {
        let young = Shard {
            x: 0,
            y: 0,
            prev_x: 0,
            prev_y: 0,
            vx: 0,
            vy: 0,
            angle: 0,
            spin: 0,
            size: 8,
            age: 0,
            column: 0,
        };
        let old = Shard { age: SHARD_STEPS / 2, ..young };
        assert_eq!(young.cover(), 255);
        assert!((i32::from(old.cover()) - 127).abs() <= 1);
        let mut play = started();
        play.burst(0, 0);
        for _ in 0..SHARD_STEPS {
            play.step_shards();
            assert!(
                play.shards().iter().all(|shard| shard.x >= 0 && shard.y <= FIELD_HEIGHT * UNIT)
            );
        }
        assert!(play.shards().is_empty());
    }

    #[test]
    fn the_window_draws_on_every_frame_only_while_something_moves() {
        let mut play = menu_play();
        assert!(!play.animating());
        press(&mut play, Key::ENTER);
        assert!(play.animating());
        press(&mut play, Key::P);
        assert!(!play.animating());
        assert!(play.take_redraw());
        assert!(!play.take_redraw());
        press(&mut play, Key::P);
        assert!(play.take_redraw());
    }

    #[test]
    fn a_resize_asks_for_a_new_picture() {
        let mut play = menu_play();
        play.take_redraw();
        play.resize(900.0, 700.0);
        assert!(play.take_redraw());
        assert_eq!(play.window(), (900.0, 700.0));
    }

    #[test]
    fn the_same_seed_plays_the_same_game_every_time() {
        let run = || {
            let mut play = started();
            follow_the_ball(&mut play, 20_000);
            let game = play.game().unwrap();
            (
                game.score(),
                game.field().balls.iter().map(|ball| (ball.x, ball.y)).collect::<Vec<_>>(),
            )
        };
        assert_eq!(run(), run());
    }
}
