// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Meander does between games: the menu, playing, paused, a lost try,
//! a cleared level and the end of a game; the clock that says when the
//! next move is due; and a maze run's tries and level order.
//!
//! [`Play`] takes keys (as `game_kit::keys::Key`, by place) and pointer
//! clicks, and answers with what the window loop must do: draw again,
//! save the records, quit. It never sleeps: [`Play::due`] says when the
//! next move is due, and the loop waits until then or for input. The words
//! for the screen reader queue up in [`Play::take_said`]. When a game
//! behaves strangely after a key, the tests below show each flow; for
//! the rules themselves look in [`crate::game`].

use std::time::{Duration, Instant};

use game_kit::keys::Key;
use game_kit::random::Random;

use crate::game::{BoardSize, Crash, Direction, Edges, Game, Setup, Speed, Step};
use crate::mazes;
use crate::paint::{self, Viewport};
use crate::records::{Choices, Mode, Records};
use crate::said::{self, Ending};

/// How many tries a maze run has.
pub const TRIES: u32 = 3;

/// What a cleared maze level is worth for each level number.
const LEVEL_BONUS_PER_NUMBER: u32 = 50;

/// What clearing the last level adds.
const RUN_BONUS: u32 = 500;

/// How many moves one call to [`Play::advance`] makes at most when the
/// program was held up: a program that stalled for a second does not
/// then race through ten moves before the player can look.
const MOST_MOVES_AT_ONCE: u32 = 3;

/// Where the program is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Screen {
    /// The menu.
    Menu,
    /// A game is on, or waits for its first turning key.
    Playing,
    /// A game is on hold.
    Paused,
    /// A maze try ended in a crash and another is left.
    Retry,
    /// A maze level is cleared and the next waits.
    Cleared,
    /// The game is over.
    Over,
}

/// A row of the menu, or one of its buttons.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Row {
    /// Classic or Mazes.
    Game,
    /// How fast.
    Speed,
    /// What the board's edge does, in Classic.
    Edges,
    /// How big the board is, in Classic.
    Board,
    /// Where a maze run starts.
    Level,
    /// The button that starts the game.
    Play,
    /// The button that closes the program.
    Quit,
}

impl Row {
    /// The row's name as the menu shows it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Row::Game => "Game",
            Row::Speed => "Speed",
            Row::Edges => "Edges",
            Row::Board => "Board",
            Row::Level => "Start at",
            Row::Play => "Play",
            Row::Quit => "Quit",
        }
    }
}

/// A row of choices, as the menu shows it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowSpec {
    /// Which row.
    pub row: Row,
    /// The names of its choices, left to right.
    pub choices: Vec<String>,
    /// Which of them is chosen.
    pub selected: usize,
}

/// What the program asks of the window loop after a key or a click.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    /// Nothing but drawing again.
    Nothing,
    /// Close the program.
    Quit,
}

/// What [`Play::advance`] did, which says how much to draw again.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Advance {
    /// No move was due.
    Idle,
    /// The snake moved and nothing else changed: the snake's cells
    /// need drawing again.
    Moved,
    /// Something else changed, such as the score or the screen: draw
    /// everything again.
    Changed,
}

/// One number of the status strip.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Stat {
    /// A label and the number after it.
    Count {
        /// The label.
        label: &'static str,
        /// The number.
        value: u32,
    },
    /// The tries of a maze run, as filled and empty marks.
    Tries {
        /// How many are left.
        left: u32,
        /// How many a run starts with.
        total: u32,
    },
}

/// What the status strip shows over a game.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Status {
    /// The numbers, left to right.
    pub stats: Vec<Stat>,
    /// The words at the strip's right end.
    pub chip: String,
}

/// What a card over the board says.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Card {
    /// The heading.
    pub title: String,
    /// The line under it.
    pub line: String,
    /// The score shown big, if the card shows one.
    pub score: Option<u32>,
    /// Whether a "New best" badge shows under the score.
    pub new_best: bool,
    /// The buttons, left to right; the first is the one Enter presses.
    pub buttons: Vec<&'static str>,
}

/// How a maze run stands.
#[derive(Clone, Copy, Debug)]
struct Run {
    level: u8,
    tries_left: u32,
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Classic,
    Maze(Run),
}

/// A game and what it belongs to.
#[derive(Debug)]
struct Round {
    game: Game,
    kind: Kind,
    /// Whether the first move still waits for a turning key.
    waiting: bool,
}

/// Why the screen is a card.
#[derive(Clone, Copy, Debug)]
enum Outcome {
    Retry { cause: Crash, tries_left: u32 },
    Cleared { level: u8 },
    Over { ending: Ending, cause: Option<Crash>, new_best: bool },
}

/// The program between games and in them.
#[derive(Debug)]
pub struct Play {
    screen: Screen,
    choices: Choices,
    focus: Row,
    records: Records,
    unsaved: bool,
    random: Random,
    round: Option<Round>,
    outcome: Option<Outcome>,
    due: Option<Instant>,
    moved_at: Option<Instant>,
    said: Vec<String>,
}

/// The time between two moves at the game's speed.
fn interval(game: &Game) -> Duration {
    Duration::from_micros(1_000_000 / u64::from(game.moves_per_second()))
}

/// The way a key turns the snake: arrows, W A S D and the number pad's
/// 8 4 6 2, all by their place on the keyboard.
fn turn_of(key: Key) -> Option<Direction> {
    match key {
        Key::UP | Key::W | Key::KEYPAD_8 => Some(Direction::Up),
        Key::DOWN | Key::S | Key::KEYPAD_2 => Some(Direction::Down),
        Key::LEFT | Key::A | Key::KEYPAD_4 => Some(Direction::Left),
        Key::RIGHT | Key::D | Key::KEYPAD_6 => Some(Direction::Right),
        _ => None,
    }
}

impl Play {
    /// The program at its menu, with the choices made last time.
    #[must_use]
    pub fn new(random: Random, records: Records) -> Play {
        Play {
            screen: Screen::Menu,
            choices: records.last_choices(),
            focus: Row::Play,
            records,
            unsaved: false,
            random,
            round: None,
            outcome: None,
            due: None,
            moved_at: None,
            said: Vec::new(),
        }
    }

    /// Where the program is.
    #[must_use]
    pub const fn screen(&self) -> Screen {
        self.screen
    }

    /// What the menu has chosen.
    #[must_use]
    pub const fn choices(&self) -> &Choices {
        &self.choices
    }

    /// The menu row or button the keyboard focus is on.
    #[must_use]
    pub const fn focus(&self) -> Row {
        self.focus
    }

    /// The game being played, shown or waited on.
    #[must_use]
    pub fn game(&self) -> Option<&Game> {
        self.round.as_ref().map(|round| &round.game)
    }

    /// The game being played, for a test to put the snake and the food
    /// where it wants them.
    #[cfg(test)]
    pub(crate) fn game_mut(&mut self) -> Option<&mut Game> {
        self.round.as_mut().map(|round| &mut round.game)
    }

    /// The records, for a window that wants to show them.
    #[must_use]
    pub const fn records(&self) -> &Records {
        &self.records
    }

    /// The records if they changed since they were last handed out, for
    /// the loop to save with `game_kit::scores::Store::save`, which merges
    /// the file into them.
    pub fn unsaved_records(&mut self) -> Option<&mut Records> {
        if std::mem::take(&mut self.unsaved) { Some(&mut self.records) } else { None }
    }

    /// The words the screen reader has not been told yet, oldest first.
    pub fn take_said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.said)
    }

    /// When the next move is due, or `None` when nothing is on a clock:
    /// the loop then sleeps until input comes.
    #[must_use]
    pub const fn due(&self) -> Option<Instant> {
        self.due
    }

    /// How far through the move the snake is at `now`, from 0 to 1, for
    /// drawing it gliding. 1 when no move has been made yet.
    #[must_use]
    pub fn glide(&self, now: Instant) -> f32 {
        let (Some(moved_at), Some(round)) = (self.moved_at, &self.round) else {
            return 1.0;
        };
        let through = now.saturating_duration_since(moved_at).as_secs_f32();
        (through / interval(&round.game).as_secs_f32()).clamp(0.0, 1.0)
    }

    /// The rows of choices the menu shows for the chosen game.
    #[must_use]
    pub fn menu_rows(&self) -> Vec<RowSpec> {
        let choices = &self.choices;
        let mut rows = vec![
            RowSpec {
                row: Row::Game,
                choices: names(&Mode::ALL.map(Mode::name)),
                selected: position(&Mode::ALL, &choices.mode),
            },
            RowSpec {
                row: Row::Speed,
                choices: names(&Speed::ALL.map(Speed::name)),
                selected: position(&Speed::ALL, &choices.speed),
            },
        ];
        let furthest = self.records.furthest_level();
        match choices.mode {
            Mode::Classic => {
                rows.push(RowSpec {
                    row: Row::Edges,
                    choices: names(&Edges::ALL.map(Edges::name)),
                    selected: position(&Edges::ALL, &choices.edges),
                });
                rows.push(RowSpec {
                    row: Row::Board,
                    choices: names(&BoardSize::ALL.map(BoardSize::name)),
                    selected: position(&BoardSize::ALL, &choices.board),
                });
            }
            Mode::Mazes => rows.push(RowSpec {
                row: Row::Level,
                choices: (1..=furthest).map(|number| number.to_string()).collect(),
                selected: usize::from(choices.start_level.clamp(1, furthest) - 1),
            }),
        }
        rows
    }

    /// The best score for what the menu has chosen.
    #[must_use]
    pub fn best_for_choices(&self) -> u32 {
        self.records.best_for(&self.choices)
    }

    /// How the screen reader reads a menu row: "Speed, Normal, 2 of 3", or
    /// "Play, button".
    #[must_use]
    pub fn row_words(&self, row: Row) -> String {
        let Some(spec) = self.menu_rows().into_iter().find(|spec| spec.row == row) else {
            return said::menu_button(row.label());
        };
        let value = match row {
            Row::Level => {
                let number = u8::try_from(spec.selected + 1).unwrap_or(1);
                format!("Level {number}, {}", mazes::level(number).name)
            }
            _ => spec.choices[spec.selected].clone(),
        };
        said::menu_row(row.label(), &value, spec.selected + 1, spec.choices.len())
    }

    /// The numbers and words of the status strip while a game is shown.
    #[must_use]
    pub fn status(&self) -> Option<Status> {
        let round = self.round.as_ref()?;
        let game = &round.game;
        let choices = &self.choices;
        let count = |label, value| Stat::Count { label, value };
        Some(match round.kind {
            Kind::Classic => Status {
                stats: vec![
                    count("Score", game.score()),
                    count("Best", self.best_for_choices().max(game.score())),
                    count("Length", u32::try_from(game.length()).unwrap_or(u32::MAX)),
                ],
                chip: format!(
                    "{} \u{b7} {} \u{b7} {} \u{b7} {}",
                    Mode::Classic.name(),
                    choices.speed.name(),
                    choices.edges.name(),
                    choices.board.name()
                ),
            },
            Kind::Maze(run) => Status {
                stats: vec![
                    count("Level", u32::from(run.level)),
                    count("Food left", game.food_left().unwrap_or(0)),
                    Stat::Tries { left: run.tries_left, total: TRIES },
                    count("Score", game.score()),
                ],
                chip: format!("{} \u{b7} {}", mazes::level(run.level).name, choices.speed.name()),
            },
        })
    }

    /// The card shown over the board, if the screen has one.
    #[must_use]
    pub fn card(&self) -> Option<Card> {
        let score = self.game().map(Game::score);
        let again = ["Play again", "Menu"].to_vec();
        match (self.screen, self.outcome) {
            (Screen::Paused, _) => Some(Card {
                title: "Paused".to_owned(),
                line: "Space to go on, Esc for the menu".to_owned(),
                score: None,
                new_best: false,
                buttons: Vec::new(),
            }),
            (Screen::Over, Some(Outcome::Over { ending, cause, new_best })) => {
                let (title, line) = match (ending, cause) {
                    (Ending::Crashed, Some(cause)) => ("Game over", said::cause(cause)),
                    (Ending::Crashed, None) => ("Game over", ""),
                    (Ending::BoardFilled, _) => ("Board filled", "No room is left to grow"),
                    (Ending::RunCleared, _) => ("All levels cleared", "Every maze is behind you"),
                };
                Some(Card {
                    title: title.to_owned(),
                    line: line.to_owned(),
                    score,
                    new_best,
                    buttons: again,
                })
            }
            (Screen::Retry, Some(Outcome::Retry { cause, tries_left })) => Some(Card {
                title: "Try lost".to_owned(),
                line: format!("{}, {}", said::cause(cause), tries_words(tries_left)),
                score,
                new_best: false,
                buttons: ["Try again", "Menu"].to_vec(),
            }),
            (Screen::Cleared, Some(Outcome::Cleared { level })) => Some(Card {
                title: format!("Level {level} cleared"),
                line: format!("Next: {}", mazes::level(level + 1).name),
                score,
                new_best: false,
                buttons: ["Next level", "Menu"].to_vec(),
            }),
            _ => None,
        }
    }

    /// Handles a key press. Holding a key down repeats the press, which
    /// the loop must not pass on for Enter and Space.
    pub fn key(&mut self, key: Key, now: Instant) -> Effect {
        match self.screen {
            Screen::Menu => return self.menu_key(key),
            Screen::Playing => self.playing_key(key, now),
            Screen::Paused => self.paused_key(key, now),
            Screen::Retry | Screen::Cleared | Screen::Over => self.card_key(key),
        }
        Effect::Nothing
    }

    /// Handles a click of the primary button at `at`, in pixels of the
    /// window's content drawn with `viewport`.
    pub fn click(&mut self, at: (i32, i32), viewport: Viewport) -> Effect {
        match self.screen {
            Screen::Menu => {
                let rows = self.menu_rows();
                let hit = paint::MenuLayout::new(viewport, &rows).hit(at);
                hit.map_or(Effect::Nothing, |(row, index)| self.pick(row, index))
            }
            Screen::Retry | Screen::Cleared | Screen::Over => {
                let Some(card) = self.card() else { return Effect::Nothing };
                let buttons = paint::card_buttons(viewport, &card);
                let hit = buttons.iter().position(|button| button.contains(at.0, at.1));
                hit.map_or(Effect::Nothing, |index| self.press_card_button(index))
            }
            Screen::Playing | Screen::Paused => Effect::Nothing,
        }
    }

    /// Picks the `index`th choice of a menu row, or presses the Play or
    /// Quit button, as a click on it does; the screen reader's press does
    /// the same. Does nothing outside the menu.
    pub fn pick(&mut self, row: Row, index: usize) -> Effect {
        if self.screen != Screen::Menu {
            return Effect::Nothing;
        }
        self.focus = row;
        match row {
            Row::Play => self.start(),
            Row::Quit => return Effect::Quit,
            _ => self.choose(row, index),
        }
        Effect::Nothing
    }

    /// Presses the `index`th button of the card over the board: the first
    /// goes on (the next try, the next level, a new game) and the others
    /// go back to the menu. Does nothing where no card has that button.
    pub fn press_card_button(&mut self, index: usize) -> Effect {
        let on_card = matches!(self.screen, Screen::Retry | Screen::Cleared | Screen::Over);
        let buttons = self.card().map_or(0, |card| card.buttons.len());
        if !on_card || index >= buttons {
            return Effect::Nothing;
        }
        if index == 0 {
            self.proceed();
        } else {
            self.leave_round();
        }
        Effect::Nothing
    }

    /// Ends what the program was doing because it closes: the score of a
    /// game left unfinished is kept if it is a best, as it is on the way
    /// back to the menu.
    pub fn close(&mut self) {
        self.leave_round();
    }

    /// Pauses a game when the window loses the keyboard, is minimized or
    /// is hidden.
    pub fn focus_lost(&mut self) {
        if self.screen == Screen::Playing {
            self.pause();
        }
    }

    /// Makes the moves that are due at `now`, up to a few if the program
    /// was held up, and says what changed.
    pub fn advance(&mut self, now: Instant) -> Advance {
        let mut result = Advance::Idle;
        let mut moves = 0;
        while let Some(due) = self.due.filter(|&due| due <= now) {
            result = result.max(self.move_once(due));
            moves += 1;
            if moves == MOST_MOVES_AT_ONCE {
                // The moves not made are given up, so the clock does not
                // run behind from here on.
                if let Some(round) = &self.round
                    && self.due.is_some()
                {
                    self.due = Some(now + interval(&round.game));
                }
                break;
            }
        }
        result
    }

    fn menu_key(&mut self, key: Key) -> Effect {
        match key {
            Key::UP => self.move_focus(-1),
            Key::DOWN => self.move_focus(1),
            Key::LEFT => self.change_focus(-1),
            Key::RIGHT => self.change_focus(1),
            Key::ENTER | Key::KEYPAD_ENTER => {
                if self.focus == Row::Quit {
                    return Effect::Quit;
                }
                self.start();
            }
            _ => {}
        }
        Effect::Nothing
    }

    /// The rows and buttons the keyboard focus visits, top to bottom.
    fn focus_order(&self) -> Vec<Row> {
        let mut order: Vec<Row> = self.menu_rows().iter().map(|spec| spec.row).collect();
        order.extend([Row::Play, Row::Quit]);
        order
    }

    fn move_focus(&mut self, by: isize) {
        let order = self.focus_order();
        let at = order.iter().position(|&row| row == self.focus).unwrap_or(0);
        let moved = at.saturating_add_signed(by).min(order.len() - 1);
        self.focus = order[moved];
    }

    /// Left and Right: change the focused row's choice, or move between
    /// the two buttons.
    fn change_focus(&mut self, by: isize) {
        match self.focus {
            Row::Play | Row::Quit => self.focus = if by < 0 { Row::Play } else { Row::Quit },
            row => {
                let Some(spec) = self.menu_rows().into_iter().find(|spec| spec.row == row) else {
                    return;
                };
                let chosen = spec.selected.saturating_add_signed(by).min(spec.choices.len() - 1);
                self.choose(row, chosen);
            }
        }
    }

    /// Chooses the `index`th choice of `row`.
    fn choose(&mut self, row: Row, index: usize) {
        let choices = &mut self.choices;
        match row {
            Row::Game => choices.mode = Mode::ALL[index.min(Mode::ALL.len() - 1)],
            Row::Speed => choices.speed = Speed::ALL[index.min(Speed::ALL.len() - 1)],
            Row::Edges => choices.edges = Edges::ALL[index.min(Edges::ALL.len() - 1)],
            Row::Board => choices.board = BoardSize::ALL[index.min(BoardSize::ALL.len() - 1)],
            Row::Level => {
                let furthest = usize::from(self.records.furthest_level());
                choices.start_level = u8::try_from(index.min(furthest - 1) + 1).unwrap_or(1);
            }
            Row::Play | Row::Quit => {}
        }
    }

    /// Starts the game the menu has chosen.
    fn start(&mut self) {
        self.records.remember(self.choices);
        self.unsaved = true;
        match self.choices.mode {
            Mode::Classic => {
                let setup =
                    Setup::classic(self.choices.speed, self.choices.edges, self.choices.board);
                self.begin(setup, Kind::Classic);
            }
            Mode::Mazes => {
                let start = Run { level: self.choices.start_level, tries_left: TRIES };
                self.begin_level(start, 0);
            }
        }
    }

    /// Starts a try at the run's level with `score` carried in.
    fn begin_level(&mut self, run: Run, score: u32) {
        self.records.reach_level(run.level);
        self.unsaved = true;
        let setup = Setup::maze(run.level, self.choices.speed, score);
        self.begin(setup, Kind::Maze(run));
    }

    fn begin(&mut self, setup: Setup, kind: Kind) {
        let game = Game::new(setup, &mut self.random);
        let level = match kind {
            Kind::Classic => None,
            Kind::Maze(run) => Some((run.level, mazes::level(run.level).name)),
        };
        self.said.push(said::ready(level));
        self.round = Some(Round { game, kind, waiting: true });
        self.outcome = None;
        self.screen = Screen::Playing;
        self.due = None;
        self.moved_at = None;
    }

    fn playing_key(&mut self, key: Key, now: Instant) {
        if let Some(direction) = turn_of(key) {
            self.turn(direction, now);
            return;
        }
        match key {
            Key::SPACE | Key::ESCAPE => self.pause(),
            Key::L => {
                if let Some(round) = &self.round {
                    self.said.push(said::food_location(&round.game));
                }
            }
            _ => {}
        }
    }

    /// Turns the snake, and starts the clock if the game waited for a
    /// first key. A key that would reverse the snake does not start it.
    fn turn(&mut self, direction: Direction, now: Instant) {
        let Some(round) = &mut self.round else { return };
        if round.waiting && direction != round.game.heading().opposite() {
            round.waiting = false;
            self.due = Some(now + interval(&round.game));
        }
        round.game.turn(direction);
    }

    fn pause(&mut self) {
        self.screen = Screen::Paused;
        self.due = None;
        self.said.push(said::paused().to_owned());
    }

    fn paused_key(&mut self, key: Key, now: Instant) {
        match key {
            Key::SPACE => {
                self.screen = Screen::Playing;
                self.moved_at = None;
                if let Some(round) = &self.round
                    && !round.waiting
                {
                    self.due = Some(now + interval(&round.game));
                }
            }
            Key::ESCAPE => self.leave_round(),
            _ => {}
        }
    }

    fn card_key(&mut self, key: Key) {
        match key {
            Key::ENTER | Key::KEYPAD_ENTER => self.proceed(),
            Key::ESCAPE => self.leave_round(),
            _ => {}
        }
    }

    /// Enter on a card: the next try, the next level, or a new game.
    fn proceed(&mut self) {
        let Some(round) = &self.round else { return };
        let score = round.game.score();
        match (self.screen, round.kind) {
            (Screen::Retry, Kind::Maze(run)) => self.begin_level(run, score),
            (Screen::Cleared, Kind::Maze(run)) => {
                let next = Run { level: run.level + 1, ..run };
                self.begin_level(next, score);
            }
            _ => self.start(),
        }
    }

    /// Goes back to the menu, keeping the score of a game left unfinished
    /// if it is a best.
    fn leave_round(&mut self) {
        if self.screen != Screen::Over {
            self.record_score();
        }
        self.round = None;
        self.outcome = None;
        self.screen = Screen::Menu;
        self.due = None;
        self.moved_at = None;
    }

    /// Keeps the round's score as a best score if it is one, and says
    /// whether it is.
    fn record_score(&mut self) -> bool {
        let Some(round) = &self.round else { return false };
        let score = round.game.score();
        let choices = &self.choices;
        let new_best = match round.kind {
            Kind::Classic => {
                self.records.record_classic(choices.speed, choices.edges, choices.board, score)
            }
            Kind::Maze(_) => self.records.record_maze(choices.speed, score),
        };
        self.unsaved |= new_best;
        new_best
    }

    /// Makes the move that was due at `at`.
    fn move_once(&mut self, at: Instant) -> Advance {
        let Some(round) = &mut self.round else {
            self.due = None;
            return Advance::Idle;
        };
        let rate = round.game.moves_per_second();
        let step = round.game.step(&mut self.random);
        let faster = round.game.moves_per_second() > rate;
        if matches!(step, Step::Moved | Step::Ate) {
            self.moved_at = Some(at);
            self.due = Some(at + interval(&round.game));
        }
        match step {
            Step::Moved => Advance::Moved,
            Step::Ate => {
                if faster {
                    self.said.push(said::speed_up(round.game.moves_per_second()));
                }
                Advance::Changed
            }
            Step::Crashed(cause) => {
                self.crashed(cause);
                Advance::Changed
            }
            Step::Cleared => {
                self.cleared();
                Advance::Changed
            }
            Step::Filled => {
                self.finish(Ending::BoardFilled, None);
                Advance::Changed
            }
        }
    }

    fn crashed(&mut self, cause: Crash) {
        let Some(Round { kind: Kind::Maze(run), .. }) = &mut self.round else {
            self.finish(Ending::Crashed, Some(cause));
            return;
        };
        run.tries_left -= 1;
        let tries_left = run.tries_left;
        if tries_left == 0 {
            self.finish(Ending::Crashed, Some(cause));
            return;
        }
        self.said.push(said::crashed(cause, Some(tries_left)));
        self.outcome = Some(Outcome::Retry { cause, tries_left });
        self.screen = Screen::Retry;
        self.due = None;
    }

    fn cleared(&mut self) {
        let Some(Round { game, kind: Kind::Maze(run), .. }) = &mut self.round else { return };
        let level = run.level;
        let mut bonus = LEVEL_BONUS_PER_NUMBER * u32::from(level);
        if level == mazes::COUNT {
            bonus += RUN_BONUS;
        }
        game.award(bonus);
        self.said.push(said::level_cleared(level, bonus));
        if level == mazes::COUNT {
            self.finish(Ending::RunCleared, None);
            return;
        }
        self.outcome = Some(Outcome::Cleared { level });
        self.screen = Screen::Cleared;
        self.due = None;
    }

    /// Ends the game: records its score and tells what happened.
    fn finish(&mut self, ending: Ending, cause: Option<Crash>) {
        let new_best = self.record_score();
        let score = self.round.as_ref().map_or(0, |round| round.game.score());
        if let Some(cause) = cause {
            self.said.push(said::crashed(cause, None));
        }
        self.said.push(said::ended(ending, score, new_best));
        self.outcome = Some(Outcome::Over { ending, cause, new_best });
        self.screen = Screen::Over;
        self.due = None;
    }
}

/// The names of choices as the menu holds them.
fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// The index of `chosen` in `all`.
fn position<T: PartialEq>(all: &[T], chosen: &T) -> usize {
    all.iter().position(|item| item == chosen).unwrap_or(0)
}

/// "2 tries left" or "1 try left".
fn tries_words(left: u32) -> String {
    if left == 1 { "1 try left".to_owned() } else { format!("{left} tries left") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Cell;

    /// The size the layout tests draw the window at.
    const VIEW: Viewport = Viewport { width: 700, height: 560, scale: 1.0 };

    fn play() -> Play {
        Play::new(Random::seeded(5), Records::default())
    }

    fn press(play: &mut Play, key: Key) {
        let now = Instant::now();
        assert_eq!(play.key(key, now), Effect::Nothing);
    }

    fn rows(play: &Play) -> Vec<Row> {
        play.menu_rows().iter().map(|spec| spec.row).collect()
    }

    /// Where a click on a choice or button of the menu lands.
    fn at_choice(play: &Play, row: Row, index: usize) -> (i32, i32) {
        let layout = paint::MenuLayout::new(VIEW, &play.menu_rows());
        let rect = match row {
            Row::Play => layout.play_button(),
            Row::Quit => layout.quit_button(),
            _ => layout.choice(row, index).unwrap(),
        };
        (rect.x + rect.w / 2, rect.y + rect.h / 2)
    }

    /// Starts a game from the menu and sets the first key's clock going
    /// by turning the snake the way it already heads.
    fn started(mut play: Play, now: Instant) -> Play {
        press(&mut play, Key::ENTER);
        let heading = play.game().unwrap().heading();
        let key = match heading {
            Direction::Up => Key::UP,
            Direction::Down => Key::DOWN,
            Direction::Left => Key::LEFT,
            Direction::Right => Key::RIGHT,
        };
        assert_eq!(play.key(key, now), Effect::Nothing);
        play
    }

    /// Makes the move that is due next and returns what it did.
    fn next_move(play: &mut Play) -> Advance {
        let due = play.due().unwrap();
        play.advance(due)
    }

    /// Puts the snake back on its start with food in the next cell, and
    /// makes the move that eats it.
    fn eat_ahead(play: &mut Play, start: &[Cell]) -> Advance {
        let game = play.game_mut().unwrap();
        let heading = game.heading();
        game.put_snake(start, heading);
        game.put_food(start[0].toward(heading));
        next_move(play)
    }

    /// The cells the snake starts on in the game being played.
    fn start_cells(play: &Play) -> Vec<Cell> {
        play.game().unwrap().snake().collect()
    }

    #[test]
    fn the_menu_has_the_rows_of_the_chosen_game() {
        let mut play = play();
        assert_eq!(rows(&play), [Row::Game, Row::Speed, Row::Edges, Row::Board]);
        let names: Vec<Vec<String>> =
            play.menu_rows().into_iter().map(|spec| spec.choices).collect();
        assert_eq!(names[0], ["Classic", "Mazes"]);
        assert_eq!(names[1], ["Relaxed", "Normal", "Fast"]);
        assert_eq!(names[2], ["Walls", "Wrap-around"]);
        assert_eq!(names[3], ["Small", "Medium", "Large"]);
        play.choose(Row::Game, 1);
        assert_eq!(rows(&play), [Row::Game, Row::Speed, Row::Level]);
    }

    #[test]
    fn the_menu_opens_on_the_defaults_with_play_in_focus() {
        let play = play();
        let selected: Vec<usize> = play.menu_rows().iter().map(|spec| spec.selected).collect();
        assert_eq!(selected, [0, 1, 0, 1]);
        assert_eq!(play.focus(), Row::Play);
        assert_eq!(play.screen(), Screen::Menu);
    }

    #[test]
    fn up_and_down_move_between_rows_and_stop_at_the_ends() {
        let mut play = play();
        press(&mut play, Key::DOWN);
        assert_eq!(play.focus(), Row::Quit);
        press(&mut play, Key::DOWN);
        assert_eq!(play.focus(), Row::Quit);
        for expected in [Row::Play, Row::Board, Row::Edges, Row::Speed, Row::Game, Row::Game] {
            press(&mut play, Key::UP);
            assert_eq!(play.focus(), expected);
        }
    }

    #[test]
    fn left_and_right_change_a_choice_and_stop_at_the_ends() {
        let mut play = play();
        for _ in 0..3 {
            press(&mut play, Key::UP);
        }
        assert_eq!(play.focus(), Row::Speed);
        press(&mut play, Key::RIGHT);
        press(&mut play, Key::RIGHT);
        assert_eq!(play.choices().speed, Speed::Fast);
        press(&mut play, Key::LEFT);
        press(&mut play, Key::LEFT);
        press(&mut play, Key::LEFT);
        assert_eq!(play.choices().speed, Speed::Relaxed);
    }

    #[test]
    fn left_and_right_on_the_buttons_move_between_them() {
        let mut play = play();
        press(&mut play, Key::RIGHT);
        assert_eq!(play.focus(), Row::Quit);
        press(&mut play, Key::LEFT);
        assert_eq!(play.focus(), Row::Play);
    }

    #[test]
    fn the_game_row_switches_between_classic_and_mazes() {
        let mut play = play();
        for _ in 0..4 {
            press(&mut play, Key::UP);
        }
        assert_eq!(play.focus(), Row::Game);
        press(&mut play, Key::RIGHT);
        assert_eq!(play.choices().mode, Mode::Mazes);
        assert_eq!(rows(&play), [Row::Game, Row::Speed, Row::Level]);
        press(&mut play, Key::LEFT);
        assert_eq!(play.choices().mode, Mode::Classic);
    }

    #[test]
    fn the_start_level_choices_reach_as_far_as_the_furthest_level() {
        let mut records = Records::default();
        records.reach_level(4);
        let mut play = Play::new(Random::seeded(1), records);
        play.choose(Row::Game, 1);
        let level = play.menu_rows().pop().unwrap();
        assert_eq!(level.choices, ["1", "2", "3", "4"]);
        play.choose(Row::Level, 9);
        assert_eq!(play.choices().start_level, 4);
        play.choose(Row::Level, 1);
        assert_eq!(play.choices().start_level, 2);
    }

    #[test]
    fn the_best_score_shown_is_for_exactly_the_choices() {
        let mut records = Records::default();
        records.record_classic(Speed::Normal, Edges::Walls, BoardSize::Medium, 320);
        records.record_classic(Speed::Fast, Edges::Walls, BoardSize::Medium, 90);
        records.record_maze(Speed::Fast, 1460);
        let mut play = Play::new(Random::seeded(1), records);
        assert_eq!(play.best_for_choices(), 320);
        play.choose(Row::Speed, 2);
        assert_eq!(play.best_for_choices(), 90);
        play.choose(Row::Board, 0);
        assert_eq!(play.best_for_choices(), 0);
        play.choose(Row::Game, 1);
        assert_eq!(play.best_for_choices(), 1460);
    }

    #[test]
    fn rows_are_read_as_groups_of_radio_buttons() {
        let mut play = play();
        assert_eq!(play.row_words(Row::Speed), "Speed, Normal, 2 of 3");
        assert_eq!(play.row_words(Row::Game), "Game, Classic, 1 of 2");
        assert_eq!(play.row_words(Row::Play), "Play, button");
        play.choose(Row::Game, 1);
        assert_eq!(play.row_words(Row::Level), "Start at, Level 1, Open Field, 1 of 1");
    }

    #[test]
    fn enter_plays_with_the_choices_made_and_remembers_them() {
        let mut play = play();
        play.choose(Row::Speed, 2);
        play.choose(Row::Edges, 1);
        play.choose(Row::Board, 2);
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Playing);
        let board = play.game().unwrap().board();
        assert_eq!((board.width(), board.height()), (40, 28));
        assert_eq!(board.edges(), Edges::Wrap);
        assert_eq!(play.game().unwrap().moves_per_second(), 13);
        assert_eq!(play.unsaved_records().unwrap().last_choices().speed, Speed::Fast);
        assert!(play.unsaved_records().is_none());
        assert_eq!(play.records().last_choices().board, BoardSize::Large);
    }

    #[test]
    fn a_new_program_starts_with_the_last_choices() {
        let mut play = play();
        play.choose(Row::Speed, 0);
        press(&mut play, Key::ENTER);
        let records = play.unsaved_records().unwrap().clone();
        let again = Play::new(Random::seeded(2), records);
        assert_eq!(again.choices().speed, Speed::Relaxed);
    }

    #[test]
    fn enter_on_quit_quits_and_escape_in_the_menu_does_not() {
        let mut play = play();
        press(&mut play, Key::ESCAPE);
        assert_eq!(play.screen(), Screen::Menu);
        press(&mut play, Key::DOWN);
        assert_eq!(play.key(Key::ENTER, Instant::now()), Effect::Quit);
    }

    #[test]
    fn the_first_move_waits_for_a_turning_key() {
        let now = Instant::now();
        let mut play = play();
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Playing);
        assert_eq!(play.due(), None);
        assert_eq!(play.advance(now + Duration::from_secs(5)), Advance::Idle);
        press(&mut play, Key::ENTER);
        assert_eq!(play.due(), None);
        // The snake heads right, so left would turn it onto itself.
        press(&mut play, Key::LEFT);
        assert_eq!(play.due(), None);
        assert_eq!(play.key(Key::UP, now), Effect::Nothing);
        assert_eq!(play.due(), Some(now + Duration::from_micros(1_000_000 / 9)));
    }

    #[test]
    fn a_key_the_snake_already_follows_starts_it_too() {
        let now = Instant::now();
        let mut play = play();
        press(&mut play, Key::ENTER);
        play.key(Key::D, now);
        assert!(play.due().is_some());
    }

    #[test]
    fn turning_keys_are_read_by_their_place_on_the_keyboard() {
        let keys = [
            (Key::UP, Direction::Up),
            (Key::W, Direction::Up),
            (Key::KEYPAD_8, Direction::Up),
            (Key::DOWN, Direction::Down),
            (Key::S, Direction::Down),
            (Key::KEYPAD_2, Direction::Down),
            (Key::LEFT, Direction::Left),
            (Key::A, Direction::Left),
            (Key::KEYPAD_4, Direction::Left),
            (Key::RIGHT, Direction::Right),
            (Key::D, Direction::Right),
            (Key::KEYPAD_6, Direction::Right),
        ];
        for (key, direction) in keys {
            assert_eq!(turn_of(key), Some(direction));
        }
        assert_eq!(turn_of(Key::SPACE), None);
        assert_eq!(turn_of(Key::Q), None);
    }

    #[test]
    fn a_move_is_made_when_it_is_due_and_not_before() {
        let now = Instant::now();
        let mut play = started(play(), now);
        let head = play.game().unwrap().head();
        let due = play.due().unwrap();
        assert_eq!(play.advance(due - Duration::from_millis(1)), Advance::Idle);
        assert_eq!(play.game().unwrap().head(), head);
        assert_eq!(play.advance(due), Advance::Moved);
        assert_eq!(play.game().unwrap().head(), Cell { x: head.x + 1, ..head });
        assert_eq!(play.due(), Some(due + Duration::from_micros(1_000_000 / 9)));
    }

    #[test]
    fn a_program_held_up_makes_a_few_moves_and_then_goes_on_from_now() {
        let now = Instant::now();
        let mut play = started(play(), now);
        let head = play.game().unwrap().head();
        let late = now + Duration::from_secs(1);
        assert_eq!(play.advance(late), Advance::Moved);
        assert_eq!(play.game().unwrap().head().x, head.x + 3);
        assert!(play.due().unwrap() > late);
    }

    #[test]
    fn the_snake_glides_through_each_move() {
        let now = Instant::now();
        let mut play = started(play(), now);
        assert_eq!(play.glide(now), 1.0);
        let due = play.due().unwrap();
        play.advance(due);
        let interval = Duration::from_micros(1_000_000 / 9);
        assert_eq!(play.glide(due), 0.0);
        let half = play.glide(due + interval / 2);
        assert!((half - 0.5).abs() < 0.01, "{half}");
        assert_eq!(play.glide(due + interval * 3), 1.0);
    }

    #[test]
    fn space_pauses_and_goes_on_and_the_clock_waits_while_paused() {
        let now = Instant::now();
        let mut play = started(play(), now);
        press(&mut play, Key::SPACE);
        assert_eq!(play.screen(), Screen::Paused);
        assert_eq!(play.due(), None);
        assert_eq!(play.card().unwrap().title, "Paused");
        let later = now + Duration::from_secs(60);
        assert_eq!(play.advance(later), Advance::Idle);
        assert_eq!(play.key(Key::SPACE, later), Effect::Nothing);
        assert_eq!(play.screen(), Screen::Playing);
        assert_eq!(play.due(), Some(later + Duration::from_micros(1_000_000 / 9)));
    }

    #[test]
    fn losing_the_keyboard_pauses_the_game() {
        let mut play = started(play(), Instant::now());
        play.focus_lost();
        assert_eq!(play.screen(), Screen::Paused);
        assert_eq!(play.due(), None);
    }

    #[test]
    fn losing_the_keyboard_in_the_menu_changes_nothing() {
        let mut play = play();
        play.focus_lost();
        assert_eq!(play.screen(), Screen::Menu);
    }

    #[test]
    fn a_pause_before_the_first_key_keeps_the_game_waiting() {
        let now = Instant::now();
        let mut play = play();
        press(&mut play, Key::ENTER);
        play.focus_lost();
        play.key(Key::SPACE, now);
        assert_eq!(play.screen(), Screen::Playing);
        assert_eq!(play.due(), None);
    }

    #[test]
    fn escape_pauses_first_and_then_goes_to_the_menu() {
        let now = Instant::now();
        let mut play = started(play(), now);
        play.key(Key::ESCAPE, now);
        assert_eq!(play.screen(), Screen::Paused);
        play.key(Key::ESCAPE, now);
        assert_eq!(play.screen(), Screen::Menu);
        assert!(play.game().is_none());
    }

    #[test]
    fn leaving_a_game_unfinished_keeps_its_score_if_it_is_a_best() {
        let now = Instant::now();
        let mut play = started(play(), now);
        let start = start_cells(&play);
        eat_ahead(&mut play, &start);
        play.key(Key::ESCAPE, now);
        play.key(Key::ESCAPE, now);
        assert_eq!(play.records().best_classic(Speed::Normal, Edges::Walls, BoardSize::Medium), 10);
    }

    #[test]
    fn l_says_where_the_food_is_without_pausing() {
        let now = Instant::now();
        let mut play = started(play(), now);
        play.take_said();
        play.key(Key::L, now);
        assert_eq!(play.screen(), Screen::Playing);
        let said = play.take_said();
        assert_eq!(said.len(), 1);
        assert!(said[0].starts_with("Food "), "{}", said[0]);
        assert!(said[0].ends_with("Wall 13 ahead."), "{}", said[0]);
    }

    #[test]
    fn a_game_tells_the_reader_when_it_is_ready() {
        let mut play = play();
        press(&mut play, Key::ENTER);
        assert_eq!(play.take_said(), ["Press an arrow key to start."]);
        assert!(play.take_said().is_empty());
    }

    #[test]
    fn eating_five_food_speeds_the_snake_up_and_tells_the_reader() {
        let now = Instant::now();
        let mut play = started(play(), now);
        let start = start_cells(&play);
        play.take_said();
        for _ in 0..4 {
            assert_eq!(eat_ahead(&mut play, &start), Advance::Changed);
        }
        assert!(play.take_said().is_empty());
        eat_ahead(&mut play, &start);
        assert_eq!(play.game().unwrap().moves_per_second(), 10);
        assert_eq!(play.take_said(), ["Faster, 10 moves a second."]);
        assert_eq!(play.due().unwrap() - play.moved_at.unwrap(), Duration::from_millis(100));
    }

    /// Moves the snake up until it crashes into the top wall.
    fn crash_upward(play: &mut Play, now: Instant) {
        play.key(Key::UP, now);
        for _ in 0..40 {
            if play.screen() != Screen::Playing {
                return;
            }
            next_move(play);
        }
        panic!("the snake never crashed");
    }

    #[test]
    fn a_crash_ends_a_classic_game_and_says_why() {
        let now = Instant::now();
        let mut play = started(play(), now);
        let start = start_cells(&play);
        eat_ahead(&mut play, &start);
        play.take_said();
        crash_upward(&mut play, now);
        assert_eq!(play.screen(), Screen::Over);
        let card = play.card().unwrap();
        assert_eq!(card.title, "Game over");
        assert_eq!(card.line, "Hit the wall");
        assert_eq!(card.score, Some(10));
        assert!(card.new_best);
        assert_eq!(card.buttons, ["Play again", "Menu"]);
        assert_eq!(play.take_said(), ["Hit the wall.", "Game over. Score 10. New best."]);
        assert_eq!(play.due(), None);
        assert!(play.unsaved_records().is_some());
    }

    #[test]
    fn a_lower_score_is_no_new_best() {
        let now = Instant::now();
        let mut records = Records::default();
        records.record_classic(Speed::Normal, Edges::Walls, BoardSize::Medium, 500);
        let mut play = started(Play::new(Random::seeded(5), records), now);
        crash_upward(&mut play, now);
        let card = play.card().unwrap();
        assert!(!card.new_best);
        assert!(play.status().is_some());
    }

    #[test]
    fn a_crash_into_the_tail_is_told_as_such() {
        let now = Instant::now();
        let mut play = started(play(), now);
        let head = play.game().unwrap().head();
        let ring = [
            head,
            Cell { x: head.x, y: head.y + 1 },
            Cell { x: head.x - 1, y: head.y + 1 },
            Cell { x: head.x - 1, y: head.y },
            Cell { x: head.x - 2, y: head.y },
        ];
        let game = play.game_mut().unwrap();
        game.put_snake(&ring, Direction::Up);
        game.turn(Direction::Left);
        next_move(&mut play);
        assert_eq!(play.card().unwrap().line, "Hit your tail");
    }

    #[test]
    fn enter_on_the_game_over_card_plays_again_and_escape_goes_to_the_menu() {
        let now = Instant::now();
        let mut play = started(play(), now);
        crash_upward(&mut play, now);
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Playing);
        assert_eq!(play.game().unwrap().score(), 0);
        assert_eq!(play.due(), None);
        crash_upward(&mut play, now);
        press(&mut play, Key::ESCAPE);
        assert_eq!(play.screen(), Screen::Menu);
    }

    #[test]
    fn the_strip_shows_score_best_and_length_in_classic() {
        let mut records = Records::default();
        records.record_classic(Speed::Normal, Edges::Walls, BoardSize::Medium, 320);
        let now = Instant::now();
        let mut play = started(Play::new(Random::seeded(5), records), now);
        let start = start_cells(&play);
        eat_ahead(&mut play, &start);
        let status = play.status().unwrap();
        assert_eq!(status.chip, "Classic \u{b7} Normal \u{b7} Walls \u{b7} Medium");
        let count = |label, value| Stat::Count { label, value };
        assert_eq!(status.stats, [count("Score", 10), count("Best", 320), count("Length", 5)]);
    }

    fn maze_play(start_level: u8) -> Play {
        let mut records = Records::default();
        records.reach_level(start_level);
        let mut play = Play::new(Random::seeded(5), records);
        play.choose(Row::Game, 1);
        play.choose(Row::Level, usize::from(start_level) - 1);
        play
    }

    #[test]
    fn a_maze_run_starts_at_the_chosen_level_with_three_tries() {
        let play = started(maze_play(7), Instant::now());
        let status = play.status().unwrap();
        assert_eq!(status.chip, "Crossroads \u{b7} Normal");
        let count = |label, value| Stat::Count { label, value };
        assert_eq!(
            status.stats,
            [
                count("Level", 7),
                count("Food left", 12),
                Stat::Tries { left: 3, total: 3 },
                count("Score", 0)
            ]
        );
        assert_eq!(play.game().unwrap().head(), mazes::layout(7).head);
    }

    #[test]
    fn a_maze_run_tells_the_reader_its_level() {
        let mut play = maze_play(7);
        press(&mut play, Key::ENTER);
        assert_eq!(play.take_said(), ["Level 7, Crossroads. Press an arrow key to start."]);
    }

    #[test]
    fn a_crash_in_a_maze_costs_a_try_and_starts_the_level_over() {
        let now = Instant::now();
        let mut play = started(maze_play(1), now);
        let start = start_cells(&play);
        eat_ahead(&mut play, &start);
        play.take_said();
        crash_upward(&mut play, now);
        assert_eq!(play.screen(), Screen::Retry);
        let card = play.card().unwrap();
        assert_eq!(card.title, "Try lost");
        assert_eq!(card.line, "Hit the wall, 2 tries left");
        assert_eq!(card.buttons, ["Try again", "Menu"]);
        assert_eq!(play.take_said(), ["Hit the wall. 2 tries left."]);
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Playing);
        assert_eq!(start_cells(&play), start);
        assert_eq!(play.game().unwrap().food_eaten(), 0);
        assert_eq!(play.game().unwrap().score(), 10);
        let Stat::Tries { left, .. } = play.status().unwrap().stats[2] else { panic!() };
        assert_eq!(left, 2);
    }

    #[test]
    fn the_third_crash_ends_the_run() {
        let now = Instant::now();
        let mut play = started(maze_play(1), now);
        for tries_left in [2, 1] {
            crash_upward(&mut play, now);
            assert_eq!(play.screen(), Screen::Retry);
            assert!(play.card().unwrap().line.ends_with(&tries_words(tries_left)));
            press(&mut play, Key::ENTER);
        }
        crash_upward(&mut play, now);
        assert_eq!(play.screen(), Screen::Over);
        assert_eq!(play.card().unwrap().title, "Game over");
    }

    #[test]
    fn clearing_a_level_gives_the_bonus_and_the_next_level_comes_on_enter() {
        let now = Instant::now();
        let mut play = started(maze_play(1), now);
        let start = start_cells(&play);
        for _ in 0..11 {
            assert_eq!(eat_ahead(&mut play, &start), Advance::Changed);
        }
        assert_eq!(play.screen(), Screen::Playing);
        play.take_said();
        eat_ahead(&mut play, &start);
        assert_eq!(play.screen(), Screen::Cleared);
        assert_eq!(play.due(), None);
        let card = play.card().unwrap();
        assert_eq!(card.title, "Level 1 cleared");
        assert_eq!(card.line, "Next: Four Stones");
        assert_eq!(card.score, Some(120 + 50));
        assert_eq!(play.take_said(), ["Level 1 cleared. 50 bonus points."]);
        press(&mut play, Key::ENTER);
        assert_eq!(play.screen(), Screen::Playing);
        assert_eq!(play.game().unwrap().score(), 170);
        assert_eq!(play.game().unwrap().head(), mazes::layout(2).head);
        assert_eq!(play.records().furthest_level(), 2);
        assert_eq!(play.take_said(), ["Level 2, Four Stones. Press an arrow key to start."]);
    }

    #[test]
    fn a_maze_level_speeds_up_every_four_food() {
        let now = Instant::now();
        let mut play = started(maze_play(1), now);
        let start = start_cells(&play);
        for _ in 0..3 {
            eat_ahead(&mut play, &start);
        }
        assert_eq!(play.game().unwrap().moves_per_second(), 9);
        play.take_said();
        eat_ahead(&mut play, &start);
        assert_eq!(play.game().unwrap().moves_per_second(), 10);
        assert_eq!(play.take_said(), ["Faster, 10 moves a second."]);
    }

    #[test]
    fn a_whole_run_plays_the_ten_levels_in_order_and_ends_with_the_big_bonus() {
        let now = Instant::now();
        let mut play = started(maze_play(1), now);
        for level in 1..=mazes::COUNT {
            let start = start_cells(&play);
            assert_eq!(
                play.status().unwrap().stats[0],
                Stat::Count { label: "Level", value: level.into() }
            );
            for _ in 0..12 {
                eat_ahead(&mut play, &start);
            }
            if level < mazes::COUNT {
                assert_eq!(play.screen(), Screen::Cleared, "level {level}");
                press(&mut play, Key::ENTER);
                let heading = play.game().unwrap().heading();
                assert_eq!(play.game().unwrap().head(), mazes::layout(level + 1).head);
                play.key(
                    match heading {
                        Direction::Right => Key::RIGHT,
                        Direction::Left => Key::LEFT,
                        Direction::Up => Key::UP,
                        Direction::Down => Key::DOWN,
                    },
                    now,
                );
            }
        }
        assert_eq!(play.screen(), Screen::Over);
        let card = play.card().unwrap();
        assert_eq!(card.title, "All levels cleared");
        let food: u32 = 10 * 12 * 10;
        let bonuses: u32 = (1..=10).map(|level| 50 * level).sum();
        assert_eq!(card.score, Some(food + bonuses + 500));
        assert!(card.new_best);
        assert_eq!(play.records().furthest_level(), 10);
        assert_eq!(play.records().best_maze(Speed::Normal), food + bonuses + 500);
    }

    #[test]
    fn leaving_a_run_keeps_its_score_as_the_best_maze_score() {
        let now = Instant::now();
        let mut play = started(maze_play(1), now);
        let start = start_cells(&play);
        eat_ahead(&mut play, &start);
        crash_upward(&mut play, now);
        press(&mut play, Key::ESCAPE);
        assert_eq!(play.screen(), Screen::Menu);
        assert_eq!(play.records().best_maze(Speed::Normal), 10);
    }

    #[test]
    fn clicking_a_choice_chooses_it_and_moves_the_focus_there() {
        let mut play = play();
        let at = at_choice(&play, Row::Speed, 2);
        assert_eq!(play.click(at, VIEW), Effect::Nothing);
        assert_eq!(play.choices().speed, Speed::Fast);
        assert_eq!(play.focus(), Row::Speed);
        let at = at_choice(&play, Row::Game, 1);
        play.click(at, VIEW);
        assert_eq!(play.choices().mode, Mode::Mazes);
        assert_eq!(rows(&play), [Row::Game, Row::Speed, Row::Level]);
    }

    #[test]
    fn clicking_play_plays_and_quit_quits() {
        let mut play = play();
        assert_eq!(play.click((0, 0), VIEW), Effect::Nothing);
        assert_eq!(play.screen(), Screen::Menu);
        let quit = at_choice(&play, Row::Quit, 0);
        assert_eq!(play.click(quit, VIEW), Effect::Quit);
        let at = at_choice(&play, Row::Play, 0);
        assert_eq!(play.click(at, VIEW), Effect::Nothing);
        assert_eq!(play.screen(), Screen::Playing);
    }

    #[test]
    fn the_buttons_of_the_game_over_card_can_be_clicked() {
        let now = Instant::now();
        let mut play = started(play(), now);
        crash_upward(&mut play, now);
        let buttons = paint::card_buttons(VIEW, &play.card().unwrap());
        let middle =
            |at: usize| (buttons[at].x + buttons[at].w / 2, buttons[at].y + buttons[at].h / 2);
        play.click(middle(0), VIEW);
        assert_eq!(play.screen(), Screen::Playing);
        crash_upward(&mut play, now);
        play.click(middle(1), VIEW);
        assert_eq!(play.screen(), Screen::Menu);
    }

    #[test]
    fn picking_a_choice_does_what_clicking_it_does() {
        let mut picked = play();
        let mut clicked = play();
        let at = at_choice(&clicked, Row::Speed, 2);
        clicked.click(at, VIEW);
        assert_eq!(picked.pick(Row::Speed, 2), Effect::Nothing);
        assert_eq!(picked.choices(), clicked.choices());
        assert_eq!(picked.focus(), Row::Speed);
        assert_eq!(picked.focus(), clicked.focus());
    }

    #[test]
    fn picking_play_starts_and_picking_quit_quits() {
        let mut play = play();
        assert_eq!(play.pick(Row::Quit, 0), Effect::Quit);
        assert_eq!(play.screen(), Screen::Menu);
        assert_eq!(play.pick(Row::Play, 0), Effect::Nothing);
        assert_eq!(play.screen(), Screen::Playing);
    }

    #[test]
    fn picking_outside_the_menu_does_nothing() {
        let mut play = started(play(), Instant::now());
        assert_eq!(play.pick(Row::Quit, 0), Effect::Nothing);
        assert_eq!(play.pick(Row::Speed, 0), Effect::Nothing);
        assert_eq!(play.screen(), Screen::Playing);
        assert_eq!(play.choices().speed, Speed::Normal);
    }

    #[test]
    fn pressing_card_buttons_does_what_clicking_them_does() {
        let now = Instant::now();
        let mut play = started(play(), now);
        crash_upward(&mut play, now);
        assert_eq!(play.press_card_button(2), Effect::Nothing);
        assert_eq!(play.screen(), Screen::Over);
        play.press_card_button(0);
        assert_eq!(play.screen(), Screen::Playing);
        crash_upward(&mut play, now);
        play.press_card_button(1);
        assert_eq!(play.screen(), Screen::Menu);
        assert_eq!(play.press_card_button(0), Effect::Nothing);
        assert_eq!(play.screen(), Screen::Menu);
    }

    #[test]
    fn a_card_button_is_not_pressed_on_the_paused_card() {
        let mut play = started(play(), Instant::now());
        play.focus_lost();
        assert_eq!(play.screen(), Screen::Paused);
        play.press_card_button(0);
        assert_eq!(play.screen(), Screen::Paused);
    }

    #[test]
    fn closing_keeps_the_score_of_a_game_left_unfinished() {
        let now = Instant::now();
        let mut play = started(play(), now);
        let start = start_cells(&play);
        eat_ahead(&mut play, &start);
        play.unsaved_records();
        play.close();
        assert_eq!(play.records().best_for(&Choices::default()), 10);
        assert!(play.unsaved_records().is_some());
    }

    #[test]
    fn a_click_during_play_does_nothing() {
        let mut play = started(play(), Instant::now());
        assert_eq!(play.click((350, 300), VIEW), Effect::Nothing);
        assert_eq!(play.screen(), Screen::Playing);
    }

    #[test]
    fn a_full_board_ends_the_game_as_a_win() {
        let now = Instant::now();
        let mut play = play();
        play.choose(Row::Board, 0);
        let mut play = {
            press(&mut play, Key::ENTER);
            play.key(Key::RIGHT, now);
            play
        };
        // Cover every cell but one with the snake, then eat the last.
        let (width, height) = (20, 14);
        let mut cells = Vec::new();
        for y in 0..height {
            let row: Vec<i32> =
                if y % 2 == 0 { (0..width).collect() } else { (0..width).rev().collect() };
            cells.extend(row.into_iter().map(|x| Cell { x, y }));
        }
        let last = cells.pop().unwrap();
        cells.reverse();
        let game = play.game_mut().unwrap();
        game.put_snake(&cells, Direction::Left);
        game.put_food(last);
        next_move(&mut play);
        assert_eq!(play.screen(), Screen::Over);
        let card = play.card().unwrap();
        assert_eq!(card.title, "Board filled");
        assert!(play.take_said().last().unwrap().starts_with("The board is full, you win."));
    }
}
