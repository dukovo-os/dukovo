// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The terminal game's state, and what each key and each due move does to
//! it. It reads no clock and no terminal: the caller says how large the
//! screen is, waits as long as [`App::wait`] asks, and calls [`App::second`]
//! once a second.

use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use dukui::i18n::Translations;
use dukui::stored::{self, Folder, Turn};
use dukui::time::Date;
use dukui::{FileError, Reason, StoredFile, t};

use crate::kept::{self, Place, Recorded, Results, UnderWay};
use crate::mazes;
use crate::preferences::{Mode, Preferences};
use crate::rules::{
    BoardSize, Choice, Direction, Edges, Ending, Event, GLIMPSE, Game, MADE_UP_DAYS, Player, Speed,
    Status, Turned,
};
use crate::say;

/// How long after a game ends its keys do not count, so that a last hasty
/// turn does not start a new one.
const SETTLE: Duration = Duration::from_millis(500);
/// How much play is kept at the latest.
const KEEP_EVERY_MS: u64 = 10_000;
/// A new game asks first when the one under way has more play than this.
const ASK_OVER_MS: u64 = 60_000;

/// What is due after a wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// A move of the snakes.
    Move,
    /// The end of the look at a night maze.
    Dark,
    /// The moment from which keys count again after a game's end.
    Settled,
}

/// A key as the game knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// An arrow key.
    Arrow(Direction),
    /// Enter.
    Enter,
    /// Escape.
    Escape,
    /// A letter, a digit, a sign or the space.
    Letter(char),
}

/// What is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Page {
    Home,
    Play,
    /// The list of mazes, with the one chosen.
    Mazes(u8),
    /// Today's garden, so many days back.
    Today(u8),
    /// The statistics, scrolled down so far.
    Statistics(u16),
    /// The keys, and whether they were asked for in the middle of a game.
    Keys(bool),
}

/// A row of the home page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Play,
    Speed,
    Edges,
    Garden,
    Buttons,
}

/// A button of the home page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Button {
    GoOn,
    New,
    Quit,
}

/// Meander in a terminal.
#[derive(Debug)]
pub struct App {
    /// Where the folder of the files is.
    path: PathBuf,
    /// That folder, which says where the games are.
    pub(super) folder: Folder,
    pub(super) words: Translations,
    pub(super) today: Date,
    seed: u64,
    pub(super) preferences: Preferences,
    pub(super) results: Results,
    pub(super) game: Option<Game>,
    pub(super) page: Page,
    /// The home page's row and button, by their places.
    pub(super) row: usize,
    pub(super) button: usize,
    pub(super) paused: bool,
    /// Whether the question about giving up the game under way is open, and
    /// what would start.
    pub(super) giving_up: Option<Choice>,
    /// What the game that ended brought.
    pub(super) recorded: Recorded,
    /// Whether a game has just ended.
    settling: bool,
    /// What `l` or an event says, until the next turn.
    pub(super) said: Option<String>,
    /// What went wrong, until the next key.
    pub(super) notice: Option<String>,
    /// The play time at which the game was last kept.
    kept_at: u64,
    /// The write of a game that goes on meanwhile.
    keeping: Option<JoinHandle<Result<(), FileError>>>,
    /// The preferences as their file has them.
    written: Preferences,
    /// The games for two that Leaf and River won since the start.
    pub(super) evening: [u32; 2],
    pub(super) size: (u16, u16),
}

impl App {
    /// The game in the folder at `path`, on `today`, whose new games follow from `seed`.
    #[must_use]
    pub fn new(path: PathBuf, words: Translations, today: Date, seed: u64) -> App {
        let mut app = App {
            path,
            folder: Folder::default(),
            words,
            today,
            seed,
            preferences: Preferences::default(),
            results: Results::default(),
            game: None,
            page: Page::Home,
            row: 0,
            button: 0,
            paused: false,
            giving_up: None,
            recorded: Recorded::default(),
            settling: false,
            said: None,
            notice: None,
            kept_at: 0,
            keeping: None,
            written: Preferences::default(),
            evening: [0; 2],
            size: (80, 24),
        };
        app.take(false);
        app
    }

    /// Reads what is kept if the games can be had here, for which the other
    /// place is asked where `wanted`.
    pub(super) fn take(&mut self, wanted: bool) {
        let opened = kept::open(&self.path, Place::Terminal, wanted);
        self.folder = opened.folder;
        if self.folder.is_here() {
            self.preferences = self.folder.read().unwrap_or_default();
            self.written = self.preferences.clone();
        }
        if let Some(error) = self.folder.refused().cloned() {
            self.failed(&error);
        }
        if !self.folder.is_here() {
            return;
        }
        self.results = opened.results;
        self.game = opened.under_way;
        if let Some(seen) = self.game.as_ref().map(Game::seen) {
            self.kept_at = seen.played_ms;
            self.paused = seen.status == Status::Playing;
        }
        let told: Vec<_> = self.folder.set_aside().iter().flat_map(say::aside).collect();
        if !told.is_empty() {
            self.notice = Some(say::sentences(&self.words, &told));
        }
        self.go_home();
    }

    fn go_home(&mut self) {
        self.page = Page::Home;
        self.row = self.rows().len() - 1;
        self.button = 0;
    }

    fn failed(&mut self, error: &FileError) {
        self.notice = Some(self.words.format_plain(&t!("term-not-saved", why = error.reason())));
    }

    /// The person's calendar day, which the caller follows past midnight.
    pub fn set_today(&mut self, today: Date) {
        self.today = today;
    }

    /// The columns and rows of the screen. A game that moves pauses when they
    /// get too few.
    pub fn resize(&mut self, columns: u16, rows: u16) {
        let moves = self.moving();
        self.size = (columns, rows);
        self.paused |= moves && self.too_small();
    }

    /// Pauses a game that moves, keeps it and lets go of it, before the
    /// program stops for a while: until [`App::resume`] nothing here could
    /// answer the other place.
    pub fn pause(&mut self) {
        self.paused |= self.moving();
        // It may be played on there before this program runs again, if only
        // to end.
        self.let_go(Place::Window);
    }

    /// Goes on after a stop where it was, unless the game went elsewhere.
    pub fn resume(&mut self) {
        let page = self.page;
        // A game for two is kept nowhere but here.
        let two = self.game.take().filter(|game| game.choice() == Choice::Two);
        self.take(false);
        if self.folder.is_here() {
            self.game = two.or_else(|| self.game.take());
            self.page = if page == Page::Play && self.game.is_none() { Page::Home } else { page };
        }
    }

    /// Keeps the game and lets go of it for `place`.
    fn let_go(&mut self, place: Place) {
        self.keep();
        if let Some(turn) = self.folder.hand_over(place.word()) {
            turn.let_go();
        }
    }

    /// Keeps the game under way and what was chosen. The caller does this
    /// before it ends.
    pub fn keep(&mut self) {
        if !self.folder.is_here() {
            return;
        }
        self.wait_for_the_write();
        if let Some(game) = &self.game {
            self.kept_at = game.seen().played_ms;
            if let Some(kept) = UnderWay::of(game) {
                self.write(&kept);
            }
        }
        if self.written != self.preferences && self.write(&self.preferences.clone()) {
            self.written = self.preferences.clone();
        }
    }

    /// Writes `value` to its file, and says whether that could be done.
    fn write(&mut self, value: &impl StoredFile) -> bool {
        let written = stored::write(&self.path, value);
        if let Err(error) = &written {
            self.failed(error);
        }
        written.is_ok()
    }

    /// Keeps the game while it goes on: on a thread of its own, since a slow
    /// disk must hold no move up.
    fn keep_meanwhile(&mut self) {
        self.wait_for_the_write();
        let Some(game) = &self.game else { return };
        self.kept_at = game.seen().played_ms;
        let (kept, folder) = (UnderWay::of(game), self.path.clone());
        self.keeping = kept.map(|kept| thread::spawn(move || stored::write(&folder, &kept)));
    }

    /// Waits until no write goes on, so that an older game is never written
    /// over a newer one.
    fn wait_for_the_write(&mut self) {
        // A write that panicked has said so.
        if let Some(Ok(Err(error))) = self.keeping.take().map(JoinHandle::join) {
            self.failed(&error);
        }
    }

    /// Looks whether the other place asked for the game, or whether it has
    /// let go of it.
    pub fn second(&mut self) {
        if self.folder.is_asked_for() {
            self.take(true);
        } else if self.folder.has_turn()
            && let Some(who) = Turn::asked(&self.path)
        {
            self.let_go(Place::Terminal.beside(&who));
            self.game = None;
            self.notice = Some(self.words.format_plain(&t!("term-let-go")));
        }
    }

    /// The columns and rows the page at hand needs.
    pub(super) fn needs(&self) -> (u16, u16) {
        let seen = self.game.as_ref().filter(|_| self.page == Page::Play).map(Game::seen);
        seen.map_or((58, 20), |seen| {
            let (columns, rows) = (u16::from(seen.columns), u16::from(seen.rows));
            ((columns * 2 + 2).max(58), rows + 4)
        })
    }

    pub(super) fn too_small(&self) -> bool {
        let needs = self.needs();
        self.size.0 < needs.0 || self.size.1 < needs.1
    }

    /// Whether the snakes are moving on the screen.
    fn moving(&self) -> bool {
        self.folder.is_here()
            && self.page == Page::Play
            && !self.paused
            && self.giving_up.is_none()
            && !self.too_small()
            && self.game.as_ref().is_some_and(|game| game.seen().status == Status::Playing)
    }

    /// What comes next by itself and how long after what came before it, if
    /// anything does: then [`App::tick`] is due.
    #[must_use]
    pub fn wait(&self) -> Option<(Due, Duration)> {
        if self.settling {
            return Some((Due::Settled, SETTLE));
        }
        let game = self.game.as_ref()?;
        if self.moving() {
            return Some((Due::Move, Duration::from_secs(256) / game.moves_a_second()));
        }
        let is_looked_at = self.page == Page::Play && self.folder.is_here() && !self.too_small();
        (game.shows_whole() && is_looked_at).then_some((Due::Dark, GLIMPSE))
    }

    /// Does what is due after [`App::wait`].
    pub fn tick(&mut self) {
        match self.wait() {
            Some((Due::Settled, _)) => self.settling = false,
            Some((Due::Move, _)) => {
                self.step();
            }
            Some((Due::Dark, _)) => {
                if let Some(game) = &mut self.game {
                    game.darken();
                }
            }
            None => {}
        }
    }

    /// Moves the snakes once and takes note of what happened.
    pub(super) fn step(&mut self) -> Vec<Event> {
        let Some(game) = &mut self.game else { return Vec::new() };
        let events = game.step();
        let seen = game.seen();
        let choice = game.choice();
        for event in &events {
            match *event {
                Event::Cleared { maze, .. } => {
                    self.results.maze_cleared(maze, seen.helped);
                    self.write(&self.results.clone());
                    self.keep();
                }
                Event::LostLife { hit, left } => {
                    let told = [say::hit(hit), t!("say-tries", left = left)];
                    self.said = Some(say::sentences(&self.words, &told));
                }
                Event::Held => self.said = Some(self.words.format_plain(&t!("say-held"))),
                Event::Ended(ending) => {
                    if let Ending::Won(player) = ending {
                        self.evening[player as usize] += 1;
                    }
                    self.recorded = self.results.record(&seen, choice, self.today);
                    if choice != Choice::Two {
                        self.wait_for_the_write();
                        // Until the results are written, the kept game is
                        // all there is of it.
                        if self.write(&self.results.clone()) {
                            self.write(&UnderWay::default());
                        }
                    }
                    self.said = None;
                    self.settling = true;
                }
                _ => {}
            }
        }
        if seen.status == Status::Playing && seen.played_ms >= self.kept_at + KEEP_EVERY_MS {
            self.keep_meanwhile();
        }
        events
    }

    /// The game under way, which a new one would give up.
    pub(super) fn under_way(&self) -> Option<&Game> {
        self.game.as_ref().filter(|game| !matches!(game.seen().status, Status::Over(_)))
    }

    /// The game under way for one player: the one at hand, or while a game
    /// for two is at hand the one that is kept.
    fn solo(&mut self) -> Option<Game> {
        match &self.game {
            Some(game) if game.choice() != Choice::Two => Some(game.clone()),
            _ => UnderWay::read(&self.path),
        }
    }

    /// Starts `choice`, after asking when that gives up much play.
    pub(super) fn start(&mut self, choice: Choice) {
        let much = |game: Game| {
            let seen = game.seen();
            !matches!(seen.status, Status::Over(_)) && seen.played_ms > ASK_OVER_MS
        };
        if choice != Choice::Two && self.solo().is_some_and(much) {
            self.giving_up = Some(choice);
        } else {
            self.begin(choice);
        }
    }

    pub(super) fn begin(&mut self, choice: Choice) {
        self.giving_up = None;
        self.seed = self.seed.wrapping_add(1);
        match Game::new(choice, self.preferences.help, self.seed) {
            Ok(game) => {
                self.game = Some(game);
                self.page = Page::Play;
                self.paused = false;
                self.said = None;
                self.kept_at = 0;
                self.keep();
            }
            Err(error) => self.notice = Some(error.to_string()),
        }
    }

    /// Takes a key, and answers whether the game goes on.
    pub fn key(&mut self, key: Key) -> bool {
        self.notice = None;
        if !self.folder.is_here() {
            let asked = self.folder.is_asked_for();
            if key == Key::Enter && !asked {
                self.take(true);
            }
            return !matches!(key, Key::Escape | Key::Letter('q'));
        }
        if let Some(choice) = self.giving_up {
            match key {
                Key::Enter => self.begin(choice),
                Key::Escape => self.giving_up = None,
                _ => {}
            }
            return true;
        }
        match self.page {
            Page::Home => return self.home(key),
            Page::Play => self.play(key),
            Page::Mazes(at) => self.mazes(key, at),
            Page::Today(back) => self.today_page(key, back),
            Page::Statistics(top) => self.scroll(key, top),
            Page::Keys(playing) => {
                if matches!(key, Key::Escape | Key::Enter | Key::Letter('?' | 'q')) {
                    self.page = if playing { Page::Play } else { Page::Home };
                }
            }
        }
        true
    }

    /// The rows of the home page, which the way to play decides.
    pub(super) fn rows(&self) -> Vec<Row> {
        match self.preferences.mode {
            Mode::Classic => vec![Row::Play, Row::Speed, Row::Edges, Row::Garden, Row::Buttons],
            Mode::Mazes => vec![Row::Play, Row::Speed, Row::Buttons],
            Mode::Today | Mode::Two => vec![Row::Play, Row::Buttons],
        }
    }

    pub(super) fn buttons(&self) -> Vec<Button> {
        let go_on = self.under_way().map(|_| Button::GoOn);
        go_on.into_iter().chain([Button::New, Button::Quit]).collect()
    }

    fn home(&mut self, key: Key) -> bool {
        let rows = self.rows();
        self.row = self.row.min(rows.len() - 1);
        let row = rows[self.row];
        match key {
            Key::Arrow(Direction::Up) => self.row = self.row.saturating_sub(1),
            Key::Arrow(Direction::Down) => self.row = (self.row + 1).min(rows.len() - 1),
            Key::Arrow(way) => self.change(row, way == Direction::Right),
            Key::Enter => {
                let button = self.buttons()[self.button.min(self.buttons().len() - 1)];
                match (row, button) {
                    (Row::Buttons, Button::Quit) => return false,
                    (Row::Buttons, Button::GoOn) => self.page = Page::Play,
                    _ => self.open(),
                }
            }
            Key::Letter('s') => self.page = Page::Statistics(0),
            Key::Letter('?') => self.page = Page::Keys(false),
            Key::Letter('q') => return false,
            _ => {}
        }
        true
    }

    /// Goes on to what the chosen way to play starts with.
    fn open(&mut self) {
        match self.preferences.mode {
            Mode::Classic | Mode::Two => self.start(self.preferences.choice(self.today)),
            Mode::Mazes => {
                let at = self.preferences.maze.clamp(1, self.results.reached);
                self.page = Page::Mazes(at);
            }
            Mode::Today => self.page = Page::Today(0),
        }
    }

    /// Changes what a row of the home page chooses, one place on or back.
    fn change(&mut self, row: Row, on: bool) {
        let preferences = &mut self.preferences;
        match row {
            Row::Play => {
                let modes = [Mode::Classic, Mode::Mazes, Mode::Today, Mode::Two];
                preferences.mode = beside(&modes, preferences.mode, on);
            }
            Row::Speed => {
                let speeds = [Speed::Relaxed, Speed::Normal, Speed::Fast];
                preferences.speed = beside(&speeds, preferences.speed, on);
            }
            Row::Edges => {
                let edges = [Edges::Walls, Edges::WrapAround];
                preferences.edges = beside(&edges, preferences.edges, on);
            }
            Row::Garden => {
                let sizes = [BoardSize::Small, BoardSize::Medium, BoardSize::Large];
                preferences.size = beside(&sizes, preferences.size, on);
            }
            Row::Buttons => {
                let buttons = self.buttons();
                let at = self.button.min(buttons.len() - 1);
                self.button =
                    if on { (at + 1).min(buttons.len() - 1) } else { at.saturating_sub(1) };
            }
        }
    }

    fn play(&mut self, key: Key) {
        if key == Key::Escape {
            self.keep();
            // A game for two that ended makes way for the one that was kept.
            let done = |game: &Game| {
                game.choice() == Choice::Two && matches!(game.seen().status, Status::Over(_))
            };
            if self.game.as_ref().is_some_and(done) {
                self.game = self.solo();
            }
            self.go_home();
            return;
        }
        if key == Key::Letter('?') {
            self.paused = true;
            self.page = Page::Keys(true);
            return;
        }
        let Some(game) = &mut self.game else { return };
        let status = game.seen().status;
        match (status, key) {
            (Status::Over(_), Key::Enter) if !self.settling => {
                let choice = game.choice();
                self.begin(choice);
            }
            (Status::Cleared | Status::RoundOver(_), Key::Enter) => {
                if let Err(error) = game.go_on() {
                    self.notice = Some(error.to_string());
                }
                self.said = None;
            }
            (Status::Waiting | Status::Playing, Key::Letter(' ')) => {
                self.paused = !self.paused && status == Status::Playing;
                if self.paused {
                    self.keep();
                }
            }
            (Status::Waiting | Status::Playing, Key::Letter('l')) => {
                self.said = Some(say::sentences(&self.words, &say::places(&game.seen())));
            }
            (Status::Waiting | Status::Playing, _) => {
                let two = game.choice() == Choice::Two;
                if let Some((player, way)) = turn_of(key, two) {
                    // A turn goes on with a game that is paused, also one that
                    // has nothing to turn.
                    self.paused = false;
                    if game.turn(player, way) == Turned::Taken {
                        self.said = None;
                    }
                }
            }
            _ => {}
        }
    }

    fn mazes(&mut self, key: Key, at: u8) {
        let reached = self.results.reached;
        // Two columns of ten.
        let to = |to: u8| Page::Mazes(to.clamp(1, reached));
        match key {
            Key::Arrow(Direction::Up) => self.page = to(at.saturating_sub(1)),
            Key::Arrow(Direction::Down) => self.page = to(at + 1),
            Key::Arrow(Direction::Left) => self.page = to(at.saturating_sub(mazes::COUNT / 2)),
            Key::Arrow(Direction::Right) => self.page = to(at + mazes::COUNT / 2),
            Key::Enter => {
                self.preferences.maze = at;
                self.start(self.preferences.choice(self.today));
            }
            Key::Escape => self.page = Page::Home,
            _ => {}
        }
    }

    fn today_page(&mut self, key: Key, back: u8) {
        match key {
            Key::Arrow(Direction::Left) => self.page = Page::Today((back + 1).min(MADE_UP_DAYS)),
            Key::Arrow(Direction::Right) => self.page = Page::Today(back.saturating_sub(1)),
            Key::Enter => {
                let day = self.today.plus_days(-i64::from(back));
                self.start(Choice::Today { day });
            }
            Key::Escape => self.page = Page::Home,
            _ => {}
        }
    }

    fn scroll(&mut self, key: Key, top: u16) {
        match key {
            Key::Arrow(Direction::Up) => self.page = Page::Statistics(top.saturating_sub(1)),
            Key::Arrow(Direction::Down) => {
                self.page = Page::Statistics((top + 1).min(self.last_top()));
            }
            Key::Escape | Key::Enter | Key::Letter('q') => self.page = Page::Home,
            _ => {}
        }
    }
}

/// The one after `at` in `all`, or before it, without going round.
fn beside<T: Copy + PartialEq>(all: &[T], at: T, on: bool) -> T {
    let place = all.iter().position(|&one| one == at).unwrap_or(0);
    let to = if on { (place + 1).min(all.len() - 1) } else { place.saturating_sub(1) };
    all[to]
}

/// Whose snake `key` turns, and where. For two, the letters are Leaf's and
/// the arrows River's; one player has both, and the number pad.
fn turn_of(key: Key, two: bool) -> Option<(Player, Direction)> {
    let way = match key {
        Key::Arrow(way) => {
            return Some((if two { Player::River } else { Player::Leaf }, way));
        }
        Key::Letter('w' | 'W') => Direction::Up,
        Key::Letter('a' | 'A') => Direction::Left,
        Key::Letter('s' | 'S') => Direction::Down,
        Key::Letter('d' | 'D') => Direction::Right,
        Key::Letter('8') if !two => Direction::Up,
        Key::Letter('4') if !two => Direction::Left,
        Key::Letter('2') if !two => Direction::Down,
        Key::Letter('6') if !two => Direction::Right,
        _ => return None,
    };
    Some((Player::Leaf, way))
}
