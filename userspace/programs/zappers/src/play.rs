// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens of Zenith Zappers and how input moves between them: the
//! menu, a stage's card, playing, paused, a stage cleared and the game
//! over.
//!
//! [`Play`] is everything the window's loop talks to. It takes keys by
//! their place ([`Key`]) and the mouse as clicks and, while the pointer
//! is held in the window, as the mouse's own motion. It gathers the
//! [`Input`] of each step from what is held, runs the rules one step at
//! a time in [`Play::tick`], and hands the loop what it should do
//! ([`Request`]): quit, change to or from full screen, save the records,
//! or tell the screen reader something. It knows where each menu row and
//! button lies from the same [`Layout`] the painter draws with, so a click
//! lands on what the person sees. When a click or a key does nothing,
//! start with `Play::key_down` and `Play::pointer_pressed`.

use std::num::NonZeroU32;

use game_kit::keys::Key;
use game_kit::random::Random;

use crate::game::{Event, Game, Input, Phase, Speed};
use crate::paint::{CardShape, Layout};
use crate::records::{Choices, Effects, Records};
use crate::said;
use crate::world::{FIELD_HEIGHT, FIELD_WIDTH, Kind, MOST_STEP, UNIT};

/// How long a shard lives, in steps: half a second.
const SHARD_STEPS: u16 = 120;
/// How far a shard's speed down grows in each step, in 256ths of a unit.
const SHARD_GRAVITY: i32 = 3;
/// How many steps the mouse's motion is spread over, so that a quick
/// move reaches the ship as a run of small ones.
const MOTION_STEPS: i32 = 8;
/// How many steps the stars take to drift one unit down.
pub const SKY_STEPS_PER_UNIT: u32 = 40;
/// The points a stage's flawless bonus adds, which the card names.
const FLAWLESS_LINE: &str = "No life lost";

/// What the window shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Screen {
    /// The menu.
    Menu,
    /// A stage's number and name show before the drones come.
    Card,
    /// A stage is in play.
    Playing,
    /// A game waits behind the Paused card.
    Paused,
    /// A stage is cleared and its card shows.
    Cleared,
    /// The game ended and its card shows.
    Over,
}

/// A row of the menu, from top to bottom.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuRow {
    /// The stage to start at.
    StartAt,
    /// How hard the drones press.
    Speed,
    /// Whether the stars drift and drones burst.
    Effects,
    /// The Play button.
    Play,
    /// The Quit button.
    Quit,
}

impl MenuRow {
    /// The rows from top to bottom.
    pub const ALL: [MenuRow; 5] =
        [MenuRow::StartAt, MenuRow::Speed, MenuRow::Effects, MenuRow::Play, MenuRow::Quit];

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
    /// The stage to start at, from 1: one of [`Records::starts`].
    pub start_stage: u32,
    /// The speed.
    pub speed: Speed,
    /// Whether the stars drift and drones burst.
    pub effects: Effects,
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

/// A piece of a drone that went down, falling and fading. Places are in
/// 256ths of a unit of the field.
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
    /// The kind of drone it came from, which gives its color.
    pub kind: Kind,
}

impl Shard {
    /// How much of it still shows, from 255 when it flies to 0 when it
    /// has lived half a second.
    pub fn cover(&self) -> u8 {
        (255 * u32::from(SHARD_STEPS.saturating_sub(self.age)) / u32::from(SHARD_STEPS)) as u8
    }
}

/// What a card says.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Card {
    /// How tall it is, and whether it has buttons.
    pub shape: CardShape,
    /// The title.
    pub title: String,
    /// The line under it.
    pub subtitle: String,
    /// The big number, if the card has one.
    pub big: Option<String>,
    /// Lines of pairs of a quiet label and the bold words after it.
    pub lines: Vec<Vec<(String, String)>>,
    /// Whether it carries the badge for a new best.
    pub badge: bool,
    /// The labels of its buttons, the default one first; none for a card
    /// that only shows.
    pub buttons: &'static [&'static str],
}

/// Which of the keys that steer or fire are down.
#[derive(Clone, Copy, Debug, Default)]
struct Pressed {
    left: bool,
    right: bool,
    arrow_left: bool,
    arrow_right: bool,
    left_shift: bool,
    right_shift: bool,
    space: bool,
}

/// How a game ended, for its card.
#[derive(Clone, Copy, Debug, Default)]
struct Ending {
    new_best: bool,
}

/// What a stage's closing card shows.
#[derive(Clone, Copy, Debug, Default)]
struct Closing {
    bonus: u32,
    accuracy: u32,
    flawless: bool,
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
    mouse_fire: bool,
    /// The mouse's motion not yet given to the rules, in 256ths of a unit.
    pending_motion: i32,
    sky: u32,
    requests: Vec<Request>,
    redraw: bool,
    /// Which of the card's two buttons has the keyboard: 0 the first, 1
    /// the second.
    card_focus: usize,
    closing: Closing,
    ending: Ending,
}

impl Play {
    /// The menu, set to the choices in `records`. Every game starts from
    /// a copy of `random`, so a seed gives the same drops in each.
    /// `window` is the window's size in units.
    pub fn new(records: Records, random: Random, window: (f32, f32)) -> Play {
        let last = records.last;
        let starts = records.starts(last.speed);
        let start_stage = if starts.contains(&last.start_stage) { last.start_stage } else { 1 };
        let menu =
            Menu { focus: MenuRow::Speed, start_stage, speed: last.speed, effects: last.effects };
        Play {
            screen: Screen::Menu,
            menu,
            records,
            random,
            game: None,
            shards: Vec::new(),
            shard_random: Random::seeded(0x5A41_5050_4552),
            window,
            pressed: Pressed::default(),
            mouse_fire: false,
            pending_motion: 0,
            sky: 0,
            requests: Vec::new(),
            redraw: true,
            card_focus: 0,
            closing: Closing::default(),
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

    /// The stages the menu offers to start at, for the chosen speed.
    pub fn starts(&self) -> Vec<u32> {
        self.records.starts(self.menu.speed)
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

    /// How much the screen moves and bursts.
    pub fn effects(&self) -> Effects {
        self.menu.effects
    }

    /// How many steps the stars have drifted for: they are `1 /
    /// SKY_STEPS_PER_UNIT` of a unit down for each. It stands still with
    /// Effects Calm and while nothing runs.
    pub fn sky(&self) -> u32 {
        self.sky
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

    /// Shows `game` as the one being played, for tests that need a stage
    /// the menu does not offer, such as a boss's.
    #[cfg(test)]
    pub(crate) fn show_for_test(&mut self, game: Game) {
        self.game = Some(game);
        self.screen = Screen::Card;
        self.sync_screen();
    }

    /// Keeps the ship under the lowest drone, or the first part of the
    /// boss still in the fight, and holds fire, as a player would.
    #[cfg(test)]
    pub(crate) fn steer_for_test(&mut self) {
        if !matches!(self.screen, Screen::Playing | Screen::Card) {
            return;
        }
        let Some(game) = &self.game else { return };
        let target = match game.boss() {
            Some(boss) => boss.parts().iter().find(|part| part.is_alive()).map(|p| p.place.x),
            None => game.world().drones.iter().max_by_key(|drone| drone.place.y).map(|d| d.place.x),
        };
        let across = target.unwrap_or(210 * UNIT) - game.world().ship.x;
        for (key, down) in [(Key::LEFT, across < -3 * UNIT), (Key::RIGHT, across > 3 * UNIT)] {
            if down {
                self.key_down(key);
            } else {
                self.key_up(key);
            }
        }
        self.key_down(Key::SPACE);
    }

    fn layout(&self) -> Layout {
        Layout::new(self.window.0, self.window.1)
    }

    /// Whether the pointer should be held in the window and hidden: only
    /// while the stage is in play, not on a card or paused.
    pub fn holds_pointer(&self) -> bool {
        self.screen == Screen::Playing && self.game.as_ref().is_some_and(Game::is_in_play)
    }

    /// Whether the window should draw on every frame callback: while a
    /// stage's card or a stage runs, and while shards still fall behind
    /// a card. Otherwise it draws only when [`Play::take_redraw`] says
    /// something changed.
    pub fn animating(&self) -> bool {
        matches!(self.screen, Screen::Card | Screen::Playing)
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
        let name = said::stage_name(game.stage(), game.stage_name());
        let score = said::grouped(game.score());
        let best = self.records.best(game.speed());
        match self.screen {
            Screen::Card => Some(Card {
                shape: CardShape::Plain,
                title: format!("Stage {}", game.stage()),
                subtitle: if game.boss().is_some() {
                    format!("{}, a boss", game.stage_name())
                } else {
                    game.stage_name().to_owned()
                },
                big: None,
                lines: Vec::new(),
                badge: false,
                buttons: &[],
            }),
            Screen::Paused => Some(Card {
                shape: CardShape::Short,
                title: "Paused".to_owned(),
                subtitle: name,
                big: None,
                lines: Vec::new(),
                badge: false,
                buttons: &["Go on", "Menu"],
            }),
            Screen::Cleared => {
                let closing = self.closing;
                let mut lines = vec![vec![
                    ("Accuracy".to_owned(), format!("{}%", closing.accuracy / 10)),
                    ("Score".to_owned(), score),
                ]];
                if closing.flawless {
                    lines.push(vec![(
                        FLAWLESS_LINE.to_owned(),
                        format!("+{}", said::grouped(crate::game::FLAWLESS_BONUS)),
                    )]);
                }
                Some(Card {
                    shape: CardShape::Tall,
                    title: format!("Stage {} cleared", game.stage()),
                    subtitle: game.stage_name().to_owned(),
                    big: Some(format!("+{}", said::grouped(closing.bonus))),
                    lines,
                    badge: false,
                    buttons: &["Next stage", "Menu"],
                })
            }
            Screen::Over => Some(Card {
                shape: CardShape::Tall,
                title: "Game over".to_owned(),
                subtitle: name,
                big: Some(score),
                lines: vec![vec![(
                    format!("Best at {}", game.speed().name()),
                    said::grouped(best.score),
                )]],
                badge: self.ending.new_best,
                buttons: &["Play again", "Menu"],
            }),
            Screen::Menu | Screen::Playing => None,
        }
    }

    /// Starts a game with what the menu chose.
    fn start_game(&mut self) {
        let menu = self.menu;
        self.records.last =
            Choices { speed: menu.speed, effects: menu.effects, start_stage: menu.start_stage };
        self.shards.clear();
        self.ending = Ending::default();
        self.begin(Game::new(menu.speed, menu.start_stage, self.random.clone()));
        self.requests.push(Request::SaveRecords);
    }

    /// Shows `game` as the one being played and tells the reader its stage.
    fn begin(&mut self, game: Game) {
        self.records.note_stage(game.speed(), game.stage());
        self.requests.push(Request::Say(said::stage_start(
            game.stage(),
            game.stage_name(),
            game.boss().is_some(),
        )));
        self.game = Some(game);
        self.screen = Screen::Card;
        self.pending_motion = 0;
        self.sync_screen();
        self.redraw = true;
    }

    /// Goes back to the menu, noting the score of a game left unfinished.
    fn leave_to_menu(&mut self) {
        if let Some(game) = self.game.take() {
            self.records.note_score(game.speed(), game.score());
            let starts = self.records.starts(self.menu.speed);
            if !starts.contains(&self.menu.start_stage) {
                self.menu.start_stage = 1;
            }
        }
        self.shards.clear();
        self.mouse_fire = false;
        self.screen = Screen::Menu;
        self.requests.push(Request::SaveRecords);
        self.redraw = true;
    }

    fn pause(&mut self) {
        if matches!(self.screen, Screen::Playing | Screen::Card) {
            self.screen = Screen::Paused;
            self.card_focus = 0;
            self.mouse_fire = false;
            self.requests.push(Request::Say(said::paused().to_owned()));
            self.redraw = true;
        }
    }

    fn resume(&mut self) {
        if self.screen == Screen::Paused {
            self.sync_screen();
            self.redraw = true;
        }
    }

    /// Shows the card or the stage, whichever the game is at.
    fn sync_screen(&mut self) {
        if let Some(game) = &self.game {
            self.screen = if game.phase() == Phase::Card { Screen::Card } else { Screen::Playing };
        }
    }

    /// Pauses a game when the window loses the keyboard, and lets go of
    /// every key, since the releases will not come.
    pub fn keyboard_lost(&mut self) {
        self.pressed = Pressed::default();
        self.mouse_fire = false;
        self.pause();
    }

    /// Pauses a game when the window is minimized, and lets go of every
    /// key, since the releases will not be heard while it is hidden.
    pub fn minimized(&mut self) {
        self.keyboard_lost();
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
            Screen::Card | Screen::Playing => {
                if matches!(key, Key::P | Key::ESCAPE) {
                    self.pause();
                }
            }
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
            // A press on a card or the menu is not the start of firing.
            Key::SPACE => {
                self.pressed.space = down && matches!(self.screen, Screen::Card | Screen::Playing);
            }
            _ => {}
        }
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
                let starts = self.starts();
                let place = starts.iter().position(|&stage| stage == self.menu.start_stage);
                let place = place.unwrap_or(0) as isize;
                let next = (place + by).clamp(0, starts.len() as isize - 1) as usize;
                self.menu.start_stage = starts[next];
            }
            MenuRow::Speed => {
                let place =
                    Speed::ALL.iter().position(|&speed| speed == self.menu.speed).unwrap_or(1)
                        as isize;
                self.choose_speed(Speed::ALL[(place + by).clamp(0, 2) as usize]);
            }
            MenuRow::Effects => {
                self.menu.effects = if by < 0 { Effects::Full } else { Effects::Calm };
            }
            MenuRow::Play | MenuRow::Quit => {
                self.menu.focus = if by > 0 { MenuRow::Quit } else { MenuRow::Play };
            }
        }
    }

    /// Picks a speed and keeps the stage to start at among those that
    /// speed offers.
    fn choose_speed(&mut self, speed: Speed) {
        self.menu.speed = speed;
        if !self.starts().contains(&self.menu.start_stage) {
            self.menu.start_stage = 1;
        }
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
            Screen::Cleared => self.next_stage(),
            Screen::Over => self.start_game(),
            Screen::Menu | Screen::Card | Screen::Playing => {}
        }
    }

    /// Goes on from a cleared stage to the next stage's card.
    fn next_stage(&mut self) {
        let Some(game) = &mut self.game else { return };
        game.next_stage();
        let (speed, stage) = (game.speed(), game.stage());
        let say = said::stage_start(stage, game.stage_name(), game.boss().is_some());
        self.records.note_stage(speed, stage);
        self.requests.push(Request::SaveRecords);
        self.requests.push(Request::Say(say));
        self.screen = Screen::Card;
        self.pending_motion = 0;
        self.redraw = true;
    }

    /// The mouse moved by (`dx`, `dy`) window units while the pointer is
    /// held: the ship goes by that much across the field.
    pub fn pointer_motion(&mut self, dx: f32, _dy: f32) {
        if self.screen != Screen::Playing {
            return;
        }
        let by = (dx / self.layout().field_scale() * UNIT as f32).round() as i32;
        let most = FIELD_WIDTH * UNIT;
        self.pending_motion = self.pending_motion.saturating_add(by).clamp(-most, most);
    }

    /// The main button went down at (`x`, `y`) in window units.
    pub fn pointer_pressed(&mut self, x: f32, y: f32) {
        match self.screen {
            Screen::Menu => self.click_menu(x, y),
            Screen::Card | Screen::Playing => self.mouse_fire = true,
            Screen::Paused | Screen::Cleared | Screen::Over => self.click_card(x, y),
        }
    }

    /// The main button came up.
    pub fn pointer_released(&mut self) {
        self.mouse_fire = false;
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
            let starts = self.starts();
            let place = starts.iter().position(|&stage| stage == self.menu.start_stage);
            self.menu.start_stage = starts[(place.unwrap_or(0) + 1) % starts.len()];
        } else if layout.start_row.contains(x, y) {
            self.menu.focus = MenuRow::StartAt;
        } else if let Some(index) = layout.speed.iter().position(|chip| chip.contains(x, y)) {
            self.pick(MenuRow::Speed, index);
        } else if layout.speed_row.contains(x, y) {
            self.menu.focus = MenuRow::Speed;
        } else if let Some(index) = layout.effects.iter().position(|chip| chip.contains(x, y)) {
            self.pick(MenuRow::Effects, index);
        } else if layout.effects_row.contains(x, y) {
            self.menu.focus = MenuRow::Effects;
        }
    }

    /// Chooses the `choice`th choice of `row`, counted from 0 in the order
    /// the menu shows them (the stages offered, speeds, effects Full then
    /// Calm), or presses a button, as a click on it does. A choice the row
    /// does not have is ignored. Only the menu takes it.
    pub fn pick(&mut self, row: MenuRow, choice: usize) {
        if self.screen != Screen::Menu {
            return;
        }
        self.menu.focus = row;
        self.redraw = true;
        match row {
            MenuRow::StartAt => {
                if let Some(&stage) = self.starts().get(choice) {
                    self.menu.start_stage = stage;
                }
            }
            MenuRow::Speed => {
                if let Some(&speed) = Speed::ALL.get(choice) {
                    self.choose_speed(speed);
                }
            }
            MenuRow::Effects => {
                if let Some(&effects) = Effects::ALL.get(choice) {
                    self.menu.effects = effects;
                }
            }
            MenuRow::Play | MenuRow::Quit => self.activate(row),
        }
    }

    /// Presses the `index`th button of the card that shows, counted from 0
    /// as [`Card`] gives them: the default one, then the other. Nothing
    /// happens when no card with buttons shows or it has no such button.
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
        let Some(card) = self.card() else { return };
        let places = self.layout().card(card.shape);
        if places.primary.contains(x, y) {
            self.press_card_button(0);
        } else if places.secondary.contains(x, y) {
            self.press_card_button(1);
        }
    }

    /// What the rules take as the player's doing in the next step: the
    /// keys held, the button, and the share of the mouse's motion that
    /// is due, which is small enough that the ship never has to move more
    /// than [`MOST_STEP`] to follow it.
    fn input(&mut self) -> Input {
        let held = self.pressed;
        let take = if self.pending_motion.abs() <= MOTION_STEPS {
            self.pending_motion
        } else {
            self.pending_motion / MOTION_STEPS
        }
        .clamp(-MOST_STEP, MOST_STEP);
        self.pending_motion -= take;
        Input {
            left: held.left || held.arrow_left,
            right: held.right || held.arrow_right,
            slow: held.left_shift || held.right_shift,
            motion: take,
            fire: held.space || self.mouse_fire,
        }
    }

    /// Runs one step of the rules, which the loop calls 240 times for
    /// each second of game time, and returns what happened in it.
    pub fn tick(&mut self) -> Vec<Event> {
        self.step_shards();
        if !matches!(self.screen, Screen::Card | Screen::Playing) {
            return Vec::new();
        }
        if self.menu.effects == Effects::Full {
            self.sky = self.sky.wrapping_add(1) % (FIELD_HEIGHT as u32 * SKY_STEPS_PER_UNIT);
        }
        let input = self.input();
        let Some(game) = &mut self.game else { return Vec::new() };
        let before: Vec<(Kind, i32, i32)> =
            game.world().drones.iter().map(|d| (d.kind, d.place.x, d.place.y)).collect();
        let events = game.step(&input);
        let downed = events.iter().filter(|event| matches!(event, Event::Downed { .. })).count();
        let gone = if downed > 0 { vanished(&before, game) } else { Vec::new() };
        for event in &events {
            self.react(*event);
        }
        if self.menu.effects == Effects::Full {
            for (kind, x, y) in gone.into_iter().take(downed) {
                self.burst(kind, x, y);
            }
        }
        if self.screen == Screen::Card && self.game.as_ref().is_some_and(Game::is_in_play) {
            self.screen = Screen::Playing;
            self.redraw = true;
        }
        events
    }

    /// Does what an event asks of the screens: words for the reader and
    /// the change to a card.
    fn react(&mut self, event: Event) {
        let Some(game) = &self.game else { return };
        match event {
            Event::Caught(power) => {
                self.requests.push(Request::Say(said::capsule(power).to_owned()));
            }
            Event::ExtraLife => self.requests.push(Request::Say(said::extra_life().to_owned())),
            Event::LifeLost { lives } => self.requests.push(Request::Say(said::life_lost(lives))),
            Event::PartLost { part, .. } => {
                if let Some(boss) = game.boss() {
                    let left = boss.parts().iter().filter(|part| part.is_alive()).count();
                    let name = boss.parts().get(part).map_or("Part", |part| part.name);
                    self.requests.push(Request::Say(said::part_lost(name, left)));
                }
            }
            Event::BossBeaten { points } => {
                if let Some(boss) = game.boss() {
                    self.requests.push(Request::Say(said::boss_beaten(boss.kind().name(), points)));
                }
            }
            Event::StageCleared { bonus, accuracy, flawless } => {
                let (speed, score, stage) = (game.speed(), game.score(), game.stage());
                let boss = game.boss().is_some();
                self.records.note_score(speed, score);
                if boss {
                    self.records.note_stage(speed, stage + 1);
                }
                self.closing = Closing { bonus, accuracy, flawless };
                self.screen = Screen::Cleared;
                self.card_focus = 0;
                self.mouse_fire = false;
                self.requests.push(Request::SaveRecords);
                self.requests.push(Request::Say(said::cleared(stage, bonus)));
                self.redraw = true;
            }
            Event::Over => {
                let (speed, score) = (game.speed(), game.score());
                let new_best = self.records.note_score(speed, score);
                self.ending = Ending { new_best };
                self.screen = Screen::Over;
                self.card_focus = 0;
                self.mouse_fire = false;
                self.requests.push(Request::SaveRecords);
                self.requests.push(Request::Say(said::game_over(score, new_best)));
                self.redraw = true;
            }
            Event::Fired | Event::Hit | Event::Downed { .. } | Event::ShieldBroke => {}
        }
    }

    /// Throws 6 to 10 shards from the place (`x`, `y`) of a drone of
    /// `kind` that went down.
    fn burst(&mut self, kind: Kind, x: i32, y: i32) {
        let count = 6 + draw(&mut self.shard_random, 5);
        for _ in 0..count {
            let random = &mut self.shard_random;
            let (vx, vy) = ((draw(random, 201) - 100) * UNIT / 240, -draw(random, 90) * UNIT / 240);
            let (angle, spin, size) =
                (draw(random, 360), draw(random, 13) - 6, 5 + draw(random, 6));
            self.shards.push(Shard {
                x: x + (draw(random, 17) - 8) * UNIT,
                y: y + (draw(random, 17) - 8) * UNIT,
                prev_x: x,
                prev_y: y,
                vx,
                vy,
                angle,
                spin,
                size,
                age: 0,
                kind,
            });
        }
    }

    fn step_shards(&mut self) {
        if self.shards.is_empty() || self.screen == Screen::Paused {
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

/// Where the drones that were in `before` and are no longer in the game
/// were. A drone moves less than [`MOST_STEP`] in a step and the list
/// keeps its order, so the drones that stayed are found in turn.
fn vanished(before: &[(Kind, i32, i32)], game: &Game) -> Vec<(Kind, i32, i32)> {
    let after = &game.world().drones;
    let mut next = 0;
    let mut gone = Vec::new();
    for &(kind, x, y) in before {
        let stayed = after.get(next).is_some_and(|drone| {
            drone.kind == kind
                && (drone.place.x - x).abs() <= MOST_STEP
                && (drone.place.y - y).abs() <= MOST_STEP
        });
        if stayed {
            next += 1;
        } else {
            gone.push((kind, x, y));
        }
    }
    gone
}

/// A number from 0 up to but not including `bound`, which is not 0.
fn draw(random: &mut Random, bound: u32) -> i32 {
    random.below(NonZeroU32::new(bound).unwrap_or(NonZeroU32::MIN)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{CARD_STEPS, START_LIVES};
    use crate::paint::Area;
    use crate::world::{Power, STEPS_PER_SECOND};

    const WINDOW: (f32, f32) = (468.0, 680.0);

    fn menu_play() -> Play {
        Play::new(Records::default(), Random::seeded(7), WINDOW)
    }

    fn menu_play_reaching(speed: Speed, stage: u32) -> Play {
        let mut records = Records::default();
        records.note_stage(speed, stage);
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

    /// A game that has gone through its card and is in play.
    fn in_play() -> Play {
        let mut play = started();
        for _ in 0..CARD_STEPS {
            play.tick();
        }
        assert_eq!(play.screen(), Screen::Playing);
        play
    }

    fn says(play: &mut Play) -> Vec<String> {
        play.take_requests()
            .into_iter()
            .filter_map(|request| match request {
                Request::Say(words) => Some(words),
                _ => None,
            })
            .collect()
    }

    /// Steers until the screen is none of `while_on`, with a bound.
    fn play_until_off(play: &mut Play, while_on: &[Screen]) {
        for _ in 0..600_000 {
            if !while_on.contains(&play.screen()) {
                return;
            }
            play.steer_for_test();
            play.tick();
        }
        panic!("the screen stayed {:?}", play.screen());
    }

    /// Plays without steering until every life is lost.
    fn lose_every_life(play: &mut Play) {
        play.key_up(Key::RIGHT);
        play.key_up(Key::SPACE);
        for _ in 0..900_000 {
            if play.screen() == Screen::Over {
                return;
            }
            play.key_down(Key::LEFT);
            play.tick();
        }
        panic!("never lost every life: {:?}", play.screen());
    }

    #[test]
    fn the_menu_starts_on_the_speed_row_with_the_designs_defaults() {
        let play = menu_play();
        assert_eq!(play.screen(), Screen::Menu);
        let menu = play.menu();
        assert_eq!(menu.focus, MenuRow::Speed);
        assert_eq!(menu.speed, Speed::Normal);
        assert_eq!(menu.effects, Effects::Full);
        assert_eq!(menu.start_stage, 1);
    }

    #[test]
    fn up_and_down_choose_a_row_and_left_and_right_change_it() {
        let mut play = menu_play();
        press(&mut play, Key::LEFT);
        assert_eq!(play.menu().speed, Speed::Relaxed);
        press(&mut play, Key::LEFT);
        assert_eq!(play.menu().speed, Speed::Relaxed, "no wrapping round");
        press(&mut play, Key::D);
        press(&mut play, Key::RIGHT);
        assert_eq!(play.menu().speed, Speed::Fast);
        press(&mut play, Key::DOWN);
        assert_eq!(play.menu().focus, MenuRow::Effects);
        press(&mut play, Key::RIGHT);
        assert_eq!(play.menu().effects, Effects::Calm);
        press(&mut play, Key::LEFT);
        assert_eq!(play.menu().effects, Effects::Full);
        press(&mut play, Key::DOWN);
        assert_eq!(play.menu().focus, MenuRow::Play);
        press(&mut play, Key::RIGHT);
        assert_eq!(play.menu().focus, MenuRow::Quit);
        press(&mut play, Key::DOWN);
        assert_eq!(play.menu().focus, MenuRow::StartAt, "the rows wrap");
        press(&mut play, Key::UP);
        assert_eq!(play.menu().focus, MenuRow::Quit);
    }

    #[test]
    fn start_at_offers_stage_one_and_each_stage_after_a_boss_beaten_at_that_speed() {
        let play = menu_play();
        assert_eq!(play.starts(), vec![1]);
        let mut play = menu_play_reaching(Speed::Normal, 12);
        assert_eq!(play.starts(), vec![1, 6, 11]);
        play.pick(MenuRow::StartAt, 2);
        assert_eq!(play.menu().start_stage, 11);
        play.pick(MenuRow::StartAt, 3);
        assert_eq!(play.menu().start_stage, 11, "a stage not offered is ignored");
        play.pick(MenuRow::Speed, 2);
        assert_eq!(play.menu().speed, Speed::Fast);
        assert_eq!(play.menu().start_stage, 1, "fast has beaten no boss yet");
        assert_eq!(play.starts(), vec![1]);
    }

    #[test]
    fn the_start_at_row_steps_through_what_is_offered() {
        let mut play = menu_play_reaching(Speed::Normal, 17);
        play.menu.focus = MenuRow::StartAt;
        for expected in [6, 11, 16, 16] {
            press(&mut play, Key::RIGHT);
            assert_eq!(play.menu().start_stage, expected);
        }
        press(&mut play, Key::LEFT);
        assert_eq!(play.menu().start_stage, 11);
        let combo = Layout::new(WINDOW.0, WINDOW.1).menu().start_at;
        click(&mut play, combo);
        assert_eq!(play.menu().start_stage, 16);
        click(&mut play, combo);
        assert_eq!(play.menu().start_stage, 1, "a click goes round");
    }

    #[test]
    fn a_game_starts_just_after_a_boss_already_beaten_and_says_so() {
        let mut play = menu_play_reaching(Speed::Normal, 6);
        play.pick(MenuRow::StartAt, 1);
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Card);
        let game = play.game().unwrap();
        assert_eq!(game.stage(), 6);
        assert_eq!(game.lives(), START_LIVES);
        assert_eq!(game.score(), 0, "no score carried in");
        assert_eq!(says(&mut play), vec!["Stage 6, Pairs".to_owned()]);
        assert_eq!(play.records().last.start_stage, 6);
    }

    #[test]
    fn a_stage_starts_with_its_card_that_shows_for_two_seconds() {
        let mut play = started();
        assert_eq!(play.screen(), Screen::Card);
        let card = play.card().unwrap();
        assert_eq!(card.title, "Stage 1");
        assert_eq!(card.subtitle, "First Light");
        assert!(card.buttons.is_empty());
        for _ in 0..CARD_STEPS - 1 {
            play.tick();
        }
        assert_eq!(play.screen(), Screen::Card);
        play.tick();
        assert_eq!(play.screen(), Screen::Playing);
        assert!(play.card().is_none());
        assert_eq!(CARD_STEPS, 2 * STEPS_PER_SECOND);
    }

    #[test]
    fn the_stage_card_of_a_boss_names_it() {
        let mut play = menu_play();
        play.show_for_test(Game::new(Speed::Normal, 5, Random::seeded(1)));
        let card = play.card().unwrap();
        assert_eq!(card.title, "Stage 5");
        assert_eq!(card.subtitle, "The Lantern, a boss");
    }

    #[test]
    fn the_games_choices_are_remembered_and_the_records_saved_at_each_start() {
        let mut play = menu_play();
        play.pick(MenuRow::Speed, 0);
        play.pick(MenuRow::Effects, 1);
        press(&mut play, Key::ENTER);
        assert_eq!(
            play.records().last,
            Choices { speed: Speed::Relaxed, effects: Effects::Calm, start_stage: 1 }
        );
        assert!(play.take_requests().contains(&Request::SaveRecords));
        let again = Play::new(play.records().clone(), Random::seeded(1), WINDOW);
        assert_eq!(again.menu().speed, Speed::Relaxed);
        assert_eq!(again.menu().effects, Effects::Calm);
    }

    #[test]
    fn a_choice_that_is_not_offered_any_more_falls_back_to_stage_one() {
        let mut records = Records::default();
        records.last.start_stage = 11;
        let play = Play::new(records, Random::seeded(1), WINDOW);
        assert_eq!(play.menu().start_stage, 1);
    }

    #[test]
    fn clicks_choose_rows_and_choices_where_the_painter_draws_them() {
        let places = Layout::new(WINDOW.0, WINDOW.1).menu();
        let mut play = menu_play();
        click(&mut play, places.speed[2]);
        assert_eq!(play.menu().speed, Speed::Fast);
        click(&mut play, places.effects[1]);
        assert_eq!(play.menu().effects, Effects::Calm);
        assert_eq!(play.menu().focus, MenuRow::Effects);
        click(&mut play, places.start_row);
        assert_eq!(play.menu().focus, MenuRow::StartAt);
        click(&mut play, places.play);
        assert_eq!(play.screen(), Screen::Card);
        let mut quitting = menu_play();
        click(&mut quitting, places.quit);
        assert!(quitting.take_requests().contains(&Request::Quit));
    }

    #[test]
    fn f11_asks_for_full_screen_on_every_screen() {
        let mut play = menu_play();
        press(&mut play, Key::F11);
        assert!(play.take_requests().contains(&Request::ToggleFullScreen));
        let mut play = in_play();
        press(&mut play, Key::F11);
        assert_eq!(play.take_requests(), vec![Request::ToggleFullScreen]);
        assert_eq!(play.screen(), Screen::Playing);
    }

    #[test]
    fn p_and_escape_pause_and_go_on() {
        for key in [Key::P, Key::ESCAPE] {
            let mut play = in_play();
            press(&mut play, key);
            assert_eq!(play.screen(), Screen::Paused);
            assert_eq!(says(&mut play), vec!["Paused".to_owned()]);
            let card = play.card().unwrap();
            assert_eq!((card.title.as_str(), card.buttons), ("Paused", &["Go on", "Menu"][..]));
            press(&mut play, key);
            assert_eq!(play.screen(), Screen::Playing);
            assert!(play.card().is_none());
        }
    }

    #[test]
    fn pausing_in_the_stage_card_goes_on_to_the_card() {
        let mut play = started();
        press(&mut play, Key::P);
        assert_eq!(play.screen(), Screen::Paused);
        press(&mut play, Key::P);
        assert_eq!(play.screen(), Screen::Card);
    }

    #[test]
    fn nothing_runs_while_paused() {
        let mut play = in_play();
        play.key_down(Key::RIGHT);
        press(&mut play, Key::P);
        let at = play.game().unwrap().world().ship.x;
        let sky = play.sky();
        for _ in 0..100 {
            play.tick();
        }
        assert_eq!(play.game().unwrap().world().ship.x, at);
        assert_eq!(play.sky(), sky);
        assert!(!play.animating());
    }

    #[test]
    fn losing_the_keyboard_or_being_minimized_pauses_and_lets_go_of_every_key() {
        for how in 0..2 {
            let mut play = in_play();
            play.key_down(Key::RIGHT);
            play.key_down(Key::SPACE);
            if how == 0 {
                play.keyboard_lost();
            } else {
                play.minimized();
            }
            assert_eq!(play.screen(), Screen::Paused, "{how}");
            press(&mut play, Key::P);
            let before = play.game().unwrap().world().ship.x;
            for _ in 0..60 {
                play.tick();
            }
            let game = play.game().unwrap();
            assert_eq!(game.world().ship.x, before, "the key came up unheard, so it is not held");
            assert!(game.world().bolts.is_empty());
        }
    }

    #[test]
    fn losing_the_keyboard_in_the_menu_does_nothing() {
        let mut play = menu_play();
        play.keyboard_lost();
        assert_eq!(play.screen(), Screen::Menu);
    }

    #[test]
    fn the_paused_card_is_keyboard_complete() {
        let mut play = in_play();
        press(&mut play, Key::P);
        assert_eq!(play.card_focus(), 0);
        for key in [Key::TAB, Key::RIGHT, Key::LEFT, Key::DOWN, Key::UP] {
            let before = play.card_focus();
            press(&mut play, key);
            assert_eq!(play.card_focus(), 1 - before, "{key:?}");
        }
        assert_eq!(play.card_focus(), 1);
        press(&mut play, Key::TAB);
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Playing, "Enter presses Go on");
        press(&mut play, Key::P);
        press(&mut play, Key::SPACE);
        assert_eq!(play.screen(), Screen::Playing, "Space presses Go on");
        press(&mut play, Key::P);
        press(&mut play, Key::TAB);
        press(&mut play, Key::KEYPAD_ENTER);
        assert_eq!(play.screen(), Screen::Menu, "the second button is Menu");
        assert!(play.game().is_none());
    }

    #[test]
    fn the_paused_card_has_its_buttons_for_the_mouse_too() {
        let mut play = in_play();
        press(&mut play, Key::P);
        let places = Layout::new(WINDOW.0, WINDOW.1).card(CardShape::Short);
        click(&mut play, places.primary);
        assert_eq!(play.screen(), Screen::Playing);
        press(&mut play, Key::P);
        click(&mut play, places.secondary);
        assert_eq!(play.screen(), Screen::Menu);
    }

    #[test]
    fn a_card_button_that_is_not_there_does_nothing() {
        let mut play = in_play();
        play.press_card_button(0);
        assert_eq!(play.screen(), Screen::Playing);
        press(&mut play, Key::P);
        play.press_card_button(2);
        assert_eq!(play.screen(), Screen::Paused);
        let mut menu = menu_play();
        menu.press_card_button(1);
        assert_eq!(menu.screen(), Screen::Menu);
    }

    #[test]
    fn the_pointer_is_held_exactly_while_the_stage_is_in_play() {
        let mut play = menu_play();
        assert!(!play.holds_pointer());
        press(&mut play, Key::ENTER);
        let mut held_somewhere = false;
        let mut let_go_somewhere = false;
        for step in 0..3_000 {
            if step == 1_000 {
                press(&mut play, Key::P);
            }
            if step == 1_100 {
                press(&mut play, Key::P);
            }
            play.steer_for_test();
            play.tick();
            let in_play =
                play.game().is_some_and(Game::is_in_play) && play.screen() == Screen::Playing;
            assert_eq!(play.holds_pointer(), in_play, "step {step} on {:?}", play.screen());
            held_somewhere |= play.holds_pointer();
            let_go_somewhere |= !play.holds_pointer();
        }
        assert!(held_somewhere && let_go_somewhere);
        let mut over = menu_play();
        press(&mut over, Key::ENTER);
        lose_every_life(&mut over);
        assert!(!over.holds_pointer());
    }

    #[test]
    fn the_mouses_motion_moves_the_ship_by_that_many_field_units() {
        let mut play = in_play();
        let scale = Layout::new(WINDOW.0, WINDOW.1).field_scale();
        let start = play.game().unwrap().world().ship.x;
        play.pointer_motion(30.0 * scale, 5.0);
        for _ in 0..60 {
            play.tick();
        }
        let moved = play.game().unwrap().world().ship.x - start;
        assert!((moved - 30 * UNIT).abs() <= 2, "{moved}");
        play.pointer_motion(-10.0 * scale, 0.0);
        for _ in 0..60 {
            play.tick();
        }
        let back = play.game().unwrap().world().ship.x - start;
        assert!((back - 20 * UNIT).abs() <= 3, "{back}");
    }

    #[test]
    fn a_flick_of_the_mouse_reaches_the_ship_in_small_steps() {
        let mut play = in_play();
        let scale = Layout::new(WINDOW.0, WINDOW.1).field_scale();
        play.pointer_motion(5_000.0 * scale, 0.0);
        let mut last = play.game().unwrap().world().ship.x;
        let mut moved_steps = 0;
        for _ in 0..600 {
            play.tick();
            let x = play.game().unwrap().world().ship.x;
            assert!((x - last).abs() <= MOST_STEP, "a step moved {}", x - last);
            moved_steps += i32::from(x != last);
            last = x;
        }
        assert!(moved_steps > 8, "the motion was spread over {moved_steps} steps");
        assert_eq!(last, crate::world::Ship::reach().1, "the ship went as far as the field allows");
    }

    #[test]
    fn the_mouse_only_moves_the_ship_while_a_stage_is_in_play() {
        let mut play = started();
        play.pointer_motion(50.0, 0.0);
        for _ in 0..CARD_STEPS {
            play.tick();
        }
        assert_eq!(play.game().unwrap().world().ship.x, 210 * UNIT, "the card held no pointer");
    }

    #[test]
    fn holding_the_mouse_button_fires_and_letting_go_stops() {
        let mut play = in_play();
        play.pointer_pressed(100.0, 100.0);
        for _ in 0..100 {
            play.tick();
        }
        assert!(!play.game().unwrap().world().bolts.is_empty());
        play.pointer_released();
        for _ in 0..600 {
            play.tick();
        }
        assert!(play.game().unwrap().world().bolts.is_empty());
    }

    #[test]
    fn holding_space_fires_and_a_space_that_pressed_a_button_does_not() {
        let mut play = in_play();
        play.key_down(Key::SPACE);
        for _ in 0..100 {
            play.tick();
        }
        assert!(!play.game().unwrap().world().bolts.is_empty());
        play.key_up(Key::SPACE);
        let mut over = menu_play();
        press(&mut over, Key::ENTER);
        lose_every_life(&mut over);
        over.key_up(Key::SPACE);
        over.key_down(Key::SPACE);
        assert_eq!(over.screen(), Screen::Card, "Space pressed Play again");
        for _ in 0..CARD_STEPS + 200 {
            over.tick();
        }
        assert!(over.game().unwrap().world().bolts.is_empty(), "the press did not start firing");
    }

    #[test]
    fn the_arrows_and_a_and_d_move_the_ship_and_shift_slows_it() {
        let travel = |keys: &[Key]| {
            let mut play = in_play();
            let start = play.game().unwrap().world().ship.x;
            for &key in keys {
                play.key_down(key);
            }
            for _ in 0..100 {
                play.tick();
            }
            play.game().unwrap().world().ship.x - start
        };
        let right = travel(&[Key::RIGHT]);
        assert!(right > 40 * UNIT, "{right}");
        assert_eq!(travel(&[Key::D]), right);
        assert_eq!(travel(&[Key::LEFT]), -right);
        assert_eq!(travel(&[Key::A]), -right);
        let slow = travel(&[Key::RIGHT, Key::LEFT_SHIFT]);
        assert!(slow > 0 && slow * 2 < right, "{slow} against {right}");
        assert_eq!(travel(&[Key::RIGHT, Key::RIGHT_SHIFT]), slow);
        assert_eq!(travel(&[Key::LEFT, Key::RIGHT]), 0);
    }

    #[test]
    fn a_stage_cleared_shows_its_card_with_accuracy_bonus_and_the_next_stage() {
        let mut play = started();
        play_until_off(&mut play, &[Screen::Card, Screen::Playing]);
        assert_eq!(play.screen(), Screen::Cleared, "the steering should clear stage 1");
        let card = play.card().unwrap();
        assert_eq!(card.title, "Stage 1 cleared");
        assert_eq!(card.buttons, &["Next stage", "Menu"]);
        let bonus = card.big.clone().unwrap();
        assert!(bonus.starts_with('+'), "{bonus}");
        assert_eq!(card.lines[0][0].0, "Accuracy");
        assert!(card.lines[0][0].1.ends_with('%'));
        assert_eq!(card.lines[0][1].0, "Score");
        let flawless = card.lines.len() == 2;
        assert_eq!(flawless, play.game().unwrap().is_flawless());
        if flawless {
            assert_eq!(card.lines[1][0].1, "+500");
        }
        assert!(says(&mut play).iter().any(|words| words.starts_with("Stage 1 cleared, ")));
        assert!(!play.holds_pointer());
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Card);
        assert_eq!(play.game().unwrap().stage(), 2);
        assert_eq!(says(&mut play), vec!["Stage 2, Wings".to_owned()]);
        assert!(play.records().best(Speed::Normal).score > 0);
        assert_eq!(play.records().best(Speed::Normal).stage, 2);
    }

    #[test]
    fn the_cleared_and_over_cards_are_keyboard_complete() {
        let mut play = started();
        play_until_off(&mut play, &[Screen::Card, Screen::Playing]);
        assert_eq!(play.screen(), Screen::Cleared);
        press(&mut play, Key::TAB);
        assert_eq!(play.card_focus(), 1);
        press(&mut play, Key::TAB);
        press(&mut play, Key::SPACE);
        assert_eq!(play.screen(), Screen::Card, "Space on Next stage");
        let mut play = started();
        play_until_off(&mut play, &[Screen::Card, Screen::Playing]);
        press(&mut play, Key::ESCAPE);
        assert_eq!(play.screen(), Screen::Menu, "Esc on a card goes to the menu");
        let mut over = menu_play();
        press(&mut over, Key::ENTER);
        lose_every_life(&mut over);
        assert_eq!(over.card().unwrap().buttons, &["Play again", "Menu"]);
        press(&mut over, Key::DOWN);
        press(&mut over, Key::ENTER);
        assert_eq!(over.screen(), Screen::Menu);
    }

    #[test]
    fn the_game_over_card_shows_the_score_and_a_new_best() {
        let mut play = menu_play();
        press(&mut play, Key::ENTER);
        play.take_requests();
        for _ in 0..CARD_STEPS {
            play.tick();
        }
        for _ in 0..30_000 {
            play.steer_for_test();
            play.tick();
            if play.game().unwrap().score() > 0 {
                break;
            }
        }
        assert!(play.game().unwrap().score() > 0, "the steering should have scored");
        lose_every_life(&mut play);
        let card = play.card().unwrap();
        assert_eq!(card.title, "Game over");
        let big = card.big.clone().unwrap();
        assert_eq!(big, said::grouped(play.game().unwrap().score()));
        assert!(card.badge, "a first score is a new best");
        assert_eq!(card.lines[0][0].0, "Best at Normal");
        let words = says(&mut play);
        assert!(words.iter().any(|said| said.ends_with("new best score")), "{words:?}");
        assert!(play.take_requests().is_empty());
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Card, "Play again");
        assert_eq!(play.game().unwrap().score(), 0);
        let mut again = Play::new(play.records().clone(), Random::seeded(7), WINDOW);
        press(&mut again, Key::ENTER);
        lose_every_life(&mut again);
        assert!(!again.card().unwrap().badge, "a worse score is no new best");
    }

    #[test]
    fn leaving_a_game_unfinished_keeps_its_score_if_it_is_the_best() {
        let mut play = in_play();
        for _ in 0..3_000 {
            play.steer_for_test();
            play.tick();
        }
        let score = play.game().unwrap().score();
        press(&mut play, Key::P);
        play.press_card_button(1);
        assert_eq!(play.screen(), Screen::Menu);
        assert_eq!(play.records().best(Speed::Normal).score, score);
        assert!(play.take_requests().contains(&Request::SaveRecords));
    }

    #[test]
    fn closing_the_window_notes_the_score_and_asks_to_save_and_quit() {
        let mut play = in_play();
        for _ in 0..2_000 {
            play.steer_for_test();
            play.tick();
        }
        let score = play.game().unwrap().score();
        play.take_requests();
        play.close();
        assert_eq!(play.records().best(Speed::Normal).score, score);
        assert_eq!(play.take_requests(), vec![Request::SaveRecords, Request::Quit]);
    }

    #[test]
    fn beating_a_boss_opens_the_stage_after_it_to_start_at() {
        let mut play = menu_play();
        play.show_for_test(Game::new(Speed::Fast, 5, Random::seeded(1)));
        play.react(Event::StageCleared { bonus: 500, accuracy: 500, flawless: false });
        assert_eq!(play.screen(), Screen::Cleared);
        assert_eq!(play.records().starts(Speed::Fast), vec![1, 6]);
        assert_eq!(play.records().starts(Speed::Normal), vec![1]);
        let mut other = menu_play();
        other.show_for_test(Game::new(Speed::Normal, 4, Random::seeded(1)));
        other.react(Event::StageCleared { bonus: 500, accuracy: 500, flawless: false });
        assert_eq!(other.records().starts(Speed::Normal), vec![1], "no boss in stage 4");
    }

    #[test]
    fn the_reader_hears_what_the_design_says_and_not_every_drone() {
        let mut play = menu_play();
        play.show_for_test(Game::new(Speed::Normal, 5, Random::seeded(1)));
        let events = [
            (Event::Caught(Power::Twin), "Twin shot"),
            (Event::Caught(Power::Shield), "Shield"),
            (Event::ExtraLife, "Extra life"),
            (Event::LifeLost { lives: 2 }, "Life lost, 2 lives left"),
            (Event::LifeLost { lives: 0 }, "Life lost, no lives left"),
            (
                Event::PartLost { boss: crate::bosses::Kind::Lantern, part: 0 },
                "Left pod lost, 3 parts left",
            ),
            (Event::BossBeaten { points: 3_500 }, "The Lantern beaten, 3,500 points"),
        ];
        for (event, words) in events {
            play.react(event);
            assert_eq!(says(&mut play), vec![words.to_owned()], "{event:?}");
        }
        for silent in [
            Event::Fired,
            Event::Hit,
            Event::Downed { kind: Kind::Dart, points: 30 },
            Event::ShieldBroke,
        ] {
            play.react(silent);
            assert!(says(&mut play).is_empty(), "{silent:?}");
        }
    }

    #[test]
    fn a_drone_shot_down_bursts_into_six_to_ten_shards() {
        let mut play = in_play();
        let mut burst = None;
        for _ in 0..30_000 {
            play.steer_for_test();
            let before = play.shards().len();
            let spots: Vec<(i32, i32)> = play
                .game()
                .unwrap()
                .world()
                .drones
                .iter()
                .map(|drone| (drone.place.x, drone.place.y))
                .collect();
            let events = play.tick();
            let downed = events.iter().filter(|e| matches!(e, Event::Downed { .. })).count();
            if downed == 1 && before == 0 && !play.shards().is_empty() {
                burst = Some((play.shards().len(), spots));
                break;
            }
        }
        let (count, spots) = burst.expect("no drone went down alone");
        assert!((6..=10).contains(&count), "{count}");
        assert!(play.shards().iter().all(|shard| shard.cover() == 255));
        for shard in play.shards() {
            assert!(
                spots.contains(&(shard.prev_x, shard.prev_y)),
                "a burst comes from where a drone was"
            );
        }
    }

    #[test]
    fn shards_fade_out_in_half_a_second_and_are_gone() {
        let mut play = menu_play();
        play.show_for_test(Game::new(Speed::Normal, 1, Random::seeded(1)));
        play.burst(Kind::Seed, 100 * UNIT, 100 * UNIT);
        assert!((6..=10).contains(&play.shards().len()));
        for _ in 0..u32::from(SHARD_STEPS) / 2 {
            play.tick();
        }
        let half = play.shards()[0].cover();
        assert!((126..=129).contains(&half), "{half}");
        for _ in 0..u32::from(SHARD_STEPS) / 2 {
            play.tick();
        }
        assert!(play.shards().is_empty());
        assert_eq!(u32::from(SHARD_STEPS), STEPS_PER_SECOND / 2);
    }

    #[test]
    fn effects_calm_has_no_bursts_and_holds_the_stars_still() {
        let mut records = Records::default();
        records.last.effects = Effects::Calm;
        let mut play = Play::new(records, Random::seeded(7), WINDOW);
        press(&mut play, Key::ENTER);
        for _ in 0..12_000 {
            play.steer_for_test();
            play.tick();
            assert!(play.shards().is_empty());
            assert_eq!(play.sky(), 0);
            if play.screen() == Screen::Cleared {
                break;
            }
        }
        assert!(play.game().unwrap().score() > 0, "drones went down without bursts");
        let mut full = menu_play();
        press(&mut full, Key::ENTER);
        for _ in 0..CARD_STEPS + SKY_STEPS_PER_UNIT * 3 {
            full.tick();
        }
        assert!(full.sky() > 0);
    }

    #[test]
    fn nothing_but_a_menu_takes_a_choice() {
        let mut play = in_play();
        play.pick(MenuRow::Speed, 0);
        assert_eq!(play.menu().speed, Speed::Normal);
    }

    #[test]
    fn the_window_is_told_its_size_and_asks_to_be_drawn() {
        let mut play = menu_play();
        play.take_redraw();
        play.resize(315.0, 468.0);
        assert_eq!(play.window(), (315.0, 468.0));
        assert!(play.take_redraw());
        assert!(!play.take_redraw());
    }

    #[test]
    fn only_a_running_stage_or_falling_shards_animate_the_window() {
        let mut play = menu_play();
        assert!(!play.animating());
        press(&mut play, Key::ENTER);
        assert!(play.animating());
        press(&mut play, Key::P);
        assert!(!play.animating());
    }
}
