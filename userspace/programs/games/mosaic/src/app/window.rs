// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window's component, and what each command does. What a press on the
//! board does is in [`super::play`].

use std::sync::Arc;

use dukui::image::ImageKind;
use dukui::prelude::*;
use dukui::{Carried, Frame, Origin};

use super::book::{Book, BookCommand};
use super::days::Days;
use super::guide::Guide;
use super::play::{Held, Laying, Played, Press, Reason, Winning};
use super::settings::Section;
use super::shelf::Shelf;
use super::statistics::Statistics;
use super::{board, cover, home, words};
use crate::draw::Kept;
use crate::preferences::{Act, BoardSize, Preferences, PreferencesCommand};
use crate::rules::seen::Seen;
use crate::rules::{Cell, Game, Status, Why};
use crate::say;

/// How long after a game's end no key counts, so that a last hasty press
/// starts nothing.
const HASTY: Duration = Duration::from_millis(500);
/// The play after which a new board asks before it takes the place of the
/// one under way.
const ASKS_AFTER_MS: u64 = 60_000;
/// How long the board may take to be laid, and a loss to be explained,
/// before the window says that it is at it.
const SLOW_LAYING: Duration = Duration::from_millis(300);
const SLOW_ANSWER: Duration = Duration::from_millis(200);
/// How long each of a client's moves shows before the next.
const NEXT_MOVE: Duration = Duration::from_millis(70);
/// The clock shows whole seconds.
const TICK: Duration = Duration::from_secs(1);

/// The page the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Home,
    Board,
}

/// What would take the place of the board under way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    /// A new board of the chosen kind, of this size.
    New(BoardSize),
    /// The board of a day.
    Day(Date),
    /// The board on the table, from its first clearing.
    Again,
}

/// The window.
pub(crate) struct Mosaic {
    pub(super) preferences: Shared<Preferences>,
    pub(super) book: Shared<Book>,
    pub(super) page: Page,
    pub(super) played: Option<Played>,
    /// What would take the place of the board under way, while the person is
    /// asked.
    pub(super) asks: Option<Choice>,
    /// Whether the board says what the game is about, at the first start of
    /// all.
    pub(super) is_first: bool,
    /// How many boards this window has shown.
    pub(super) games: u64,
    /// Whether the window has the keyboard.
    pub(super) is_looked_at: bool,
    /// Whether the computer is on its way to sleep or asleep. It wakes with
    /// or without the keyboard here.
    pub(super) is_asleep: bool,
    /// What the board's tiles are drawn from.
    pub(super) kept: Kept,
    /// How often the person made the board larger.
    pub(super) zoom: u8,
    /// The board's picture, until the person chose its file.
    picture: Option<Image>,
    /// Whether the board goes on as soon as it is here from another window.
    wish: bool,
}

impl Mosaic {
    /// The window with the app's own models.
    pub(crate) fn new() -> Mosaic {
        Mosaic {
            preferences: Shared::of_app(),
            book: Shared::of_app(),
            page: Page::Home,
            played: None,
            asks: None,
            is_first: false,
            games: 0,
            is_looked_at: true,
            is_asleep: false,
            kept: Kept::default(),
            zoom: 0,
            picture: None,
            wish: false,
        }
    }
}

/// A tile as a client names it, counted from 1 at the top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub(crate) struct Place {
    /// The row, from 1 at the top.
    pub(crate) row: u8,
    /// The column, from 1 at the left.
    pub(crate) column: u8,
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "mosaic", component = Mosaic, uses(PreferencesCommand, BookCommand))]
pub(crate) enum AppCommand {
    /// Starts a board with the choices of the home page, of the size that is
    /// named or else of the one that is chosen. With a board of more than a
    /// minute under way it answers that and does nothing; `replace-game`
    /// takes its place.
    #[command(bind("Ctrl+N", None))]
    NewGame(Option<BoardSize>),
    /// Starts today's board, or asks as [`AppCommand::NewGame`] does.
    #[command(not_scriptable)]
    NewToday,
    /// Starts a board in place of the one under way, which is lost.
    #[command(always_ask)]
    ReplaceGame(Option<BoardSize>),
    /// Starts the board the person was asked about.
    #[command(not_scriptable)]
    Replace,
    /// Starts this board again, which the person was asked about.
    #[command(not_scriptable)]
    ReplaceAgain,
    /// Covers the board, and its clock stands.
    #[command(shortcut = "P")]
    Pause,
    /// Shows the home page, and keeps the board under way.
    #[command(shortcut = "Escape")]
    GoHome,
    /// Goes on with the board under way.
    #[command(not_scriptable)]
    GoOn,
    /// Goes on with the board under way, which has so many mines left.
    #[command(not_scriptable)]
    GoOnWith {
        /// The mines without a flag.
        mines: i32,
    },
    /// Goes on after a loss, with the mine flagged.
    #[command(not_scriptable)]
    GoOnAnyway,
    /// Starts this board again from its first clearing.
    #[command(not_scriptable, shortcut = "Ctrl+R")]
    StartAgain,
    /// Does what the page's prominent button does.
    #[command(not_scriptable, shortcut = "Enter")]
    Onward,
    /// Does not replace the board under way.
    #[command(internal)]
    KeepIt,
    /// Opens tiles of the board, one after another, and answers with the
    /// board as it is then. An open number with as many flags around it as
    /// it says opens the rest around it. The game counts as played with
    /// help from then on.
    #[command(returns = Table)]
    Open {
        /// One to fifty tiles.
        tiles: Vec<Place>,
    },
    /// Sets a flag on each of these closed tiles, or takes off the one that
    /// is there, and answers with the board as it is then. The game counts
    /// as played with help from then on.
    #[command(returns = Table)]
    Flag {
        /// One to fifty tiles.
        tiles: Vec<Place>,
    },
    /// Presses a tile, as a screen reader's own action does.
    #[command(internal)]
    Press(Press),
    /// A button or a finger went down on a tile.
    #[command(internal)]
    Hold(Held),
    /// It came up over this tile, or beside the board.
    #[command(internal)]
    LetGo(Option<Cell>),
    /// It was taken back, or the pointer left.
    #[command(internal)]
    NotHeld,
    /// The pointer moved over this tile.
    #[command(internal)]
    Over(Option<Cell>),
    /// A finger rested on this tile.
    #[command(internal)]
    LongPress(Option<Cell>),
    /// The keyboard's ring moves by so many tiles, or as far as it can.
    #[command(internal)]
    Move {
        /// To the right, or to the left below 0.
        across: i8,
        /// Down, or up below 0.
        down: i8,
        /// Whether it goes to the edge.
        far: bool,
    },
    /// The ring goes to the next closed tile beside an open one, or to the
    /// one before.
    #[command(internal)]
    Next {
        /// Whether it goes to the one before.
        back: bool,
    },
    /// A key does this at the ring.
    #[command(internal)]
    AtRing(Act),
    /// Has a press flag and a right press open, or the other way round.
    #[command(not_scriptable)]
    FlagMode,
    /// Makes the tiles larger.
    #[command(not_scriptable, shortcut = "=")]
    Larger,
    /// Makes the tiles smaller, down to where the board fits.
    #[command(not_scriptable, shortcut = "-")]
    Smaller,
    /// The wheel makes the tiles larger or smaller about this one.
    #[command(internal)]
    ZoomAt {
        /// The tile under the pointer.
        cell: Option<Cell>,
        /// Whether they become larger.
        larger: bool,
    },
    /// Plays the board of this day.
    #[command(internal)]
    PlayDay(Date),
    /// Shows the month's boards, one for everybody each day.
    #[command(view)]
    ShowDays,
    /// Shows the best times and what is counted of all games.
    #[command(view)]
    ShowStatistics,
    /// Shows the pictures found.
    #[command(view)]
    ShowPictures,
    /// Shows how to play.
    #[command(view, shortcut = "F1")]
    HowToPlay,
    /// Shows the preferences.
    #[command(not_scriptable)]
    ShowPreferences,
    /// Saves the picture of a board that is won.
    #[command(not_scriptable, shortcut = "Ctrl+S")]
    SavePicture,
    /// The picture was taken.
    #[command(internal)]
    Pictured(Carried<Option<Image>>),
    /// Writes the picture to the file the person chose.
    #[command(internal)]
    SaveTo(Option<FileRef>),
    /// The picture was written, or not.
    #[command(internal)]
    PictureSaved(bool),
    /// Brings the board that is in another window here, and shows it.
    #[command(not_scriptable)]
    BringItHere,
    /// Goes on after a notice, which the person has read.
    #[command(not_scriptable)]
    Understood,
    /// The book changed.
    #[command(internal)]
    BookChanged,
    /// The board is laid, for the board of this number.
    #[command(internal)]
    Laid {
        /// The number the window has it by.
        number: u64,
        /// The board.
        game: Arc<Game>,
    },
    /// Laying the board takes a while.
    #[command(internal)]
    LayingIsSlow,
    /// Why the board of this number was lost.
    #[command(internal)]
    Explained {
        /// The number the window has it by.
        number: u64,
        /// The answer.
        why: Option<Arc<Why>>,
    },
    /// Finding out why takes a while.
    #[command(internal)]
    AnswerIsSlow,
    /// A second went by.
    #[command(internal)]
    Tick,
    /// The next of a client's moves shows.
    #[command(internal)]
    ShowNext,
    /// The picture spreads.
    #[command(internal)]
    Spread(Frame),
    /// The end has been seen for long enough that a key is meant for what
    /// comes next.
    #[command(internal)]
    EndSeen,
    /// The person left the window or came back to it.
    #[command(internal)]
    LookedAt(SystemEvent),
}

impl Component for Mosaic {
    type Command = AppCommand;

    fn declare(d: &mut Declare<Mosaic>) {
        d.queries();
    }

    fn subscriptions(&self) -> Subscriptions<AppCommand> {
        let played = self.played.as_ref();
        let is = |what: fn(&Played) -> bool| played.is_some_and(what);
        subscriptions![
            changes(&self.book, AppCommand::BookChanged),
            system::events(AppCommand::LookedAt),
            self.clock_runs().then(|| every(TICK, |_| AppCommand::Tick)),
            is(|played| played.just_ended).then(|| after(HASTY, |_| AppCommand::EndSeen)),
            is(|played| played.laying.is_some())
                .then(|| after(SLOW_LAYING, |_| AppCommand::LayingIsSlow)),
            is(|played| matches!(played.reason, Reason::Looking { slow: false }))
                .then(|| after(SLOW_ANSWER, |_| AppCommand::AnswerIsSlow)),
            is(|played| !played.coming.is_empty())
                .then(|| every(NEXT_MOVE, |_| AppCommand::ShowNext)),
            is(|played| played.winning.is_some_and(Winning::is_going))
                .then(|| frames(AppCommand::Spread)),
        ]
    }

    fn view(&self) -> Element<AppCommand> {
        let elsewhere = self.book.get().elsewhere();
        let page = match (elsewhere, self.page) {
            (Some(asked), _) => cover::elsewhere(asked),
            (None, Page::Home) => home::page(self),
            (None, Page::Board) => board::page(self),
        };
        // Over a board the notice stands where a new one has its hint.
        let notice = self.book.get().notice().filter(|_| self.page != Page::Board).map(cover::told);
        page.overlay(notice, Anchor::Bottom)
            .model(&self.preferences)
            .model(&self.book)
            .dialog(self.asks.map(|_| self.question()))
    }

    fn command_state(&self, command: &AppCommand) -> CommandState {
        let shows = self.played.as_ref().filter(|_| self.page == Page::Board);
        let (can, reason) = match command {
            AppCommand::NewGame(_) | AppCommand::NewToday | AppCommand::ReplaceGame(_) => {
                (self.book.get().elsewhere().is_none(), t!("elsewhere"))
            }
            AppCommand::Pause => (shows.is_some_and(Played::is_on), t!("not-on")),
            AppCommand::FlagMode => (shows.is_some_and(Played::is_on), t!("not-on")),
            AppCommand::StartAgain => {
                (shows.is_some_and(|played| played.game.is_laid()), t!("no-board-to-start"))
            }
            AppCommand::SavePicture => {
                (shows.is_some_and(|played| played.is_won()), t!("no-picture-yet"))
            }
            AppCommand::Larger | AppCommand::Smaller => {
                (shows.is_some_and(Played::is_on), t!("not-on"))
            }
            AppCommand::GoOn => {
                let waits = shows.is_some_and(Played::is_on);
                (waits || self.book.get().under_way().is_some(), t!("no-game"))
            }
            AppCommand::GoOnAnyway => (shows.is_some_and(Played::is_lost), t!("not-lost")),
            AppCommand::Open { .. } | AppCommand::Flag { .. } => {
                let is_on = self.played.as_ref().is_some_and(Played::is_on);
                (is_on || self.book.get().under_way().is_some(), t!("no-game"))
            }
            AppCommand::Understood => (self.book.get().notice().is_some(), t!("no-notice")),
            AppCommand::GoHome => (self.page != Page::Home, t!("is-home")),
            _ => return CommandState::available(),
        };
        if can { CommandState::available() } else { CommandState::unavailable(reason) }
    }

    fn run(&mut self, command: AppCommand, cx: &mut Cx<Mosaic>) {
        self.read_clock(cx.now());
        self.act(command, cx);
        let runs = self.clock_runs();
        if let Some(played) = &mut self.played {
            played.since = runs.then(|| cx.now());
        }
    }
}

impl Mosaic {
    fn act(&mut self, command: AppCommand, cx: &mut Cx<Mosaic>) {
        match command {
            AppCommand::NewGame(size) => self.ask_or_start(self.choice(size), cx),
            AppCommand::NewToday => self.ask_or_start(Choice::Day(system::today()), cx),
            AppCommand::ReplaceGame(size) => self.start(self.choice(size), cx),
            AppCommand::Replace | AppCommand::ReplaceAgain => {
                if let Some(choice) = self.asks.take() {
                    self.start(choice, cx);
                }
            }
            AppCommand::Pause => self.pause(cx),
            AppCommand::GoHome => self.go_home(cx),
            AppCommand::GoOn | AppCommand::GoOnWith { .. } | AppCommand::KeepIt => self.go_on(cx),
            AppCommand::GoOnAnyway => self.go_on_anyway(cx),
            AppCommand::StartAgain => self.ask_or_start(Choice::Again, cx),
            AppCommand::Onward => self.onward(cx),
            AppCommand::Open { tiles } => self.play_for(&tiles, Press::Open, cx),
            AppCommand::Flag { tiles } => self.play_for(&tiles, Press::Flag, cx),
            AppCommand::Press(press) => self.press(press, cx),
            AppCommand::Hold(held) => self.hold(held),
            AppCommand::LetGo(cell) => self.let_go(cell, cx),
            AppCommand::NotHeld => self.not_held(),
            AppCommand::Over(cell) => {
                if let Some(played) = &mut self.played {
                    played.under = cell;
                }
            }
            AppCommand::LongPress(cell) => self.long_press(cell, cx),
            AppCommand::Move { across, down, far } => self.move_ring(across, down, far, cx),
            AppCommand::Next { back } => self.next_closed(back, cx),
            AppCommand::AtRing(act) => self.at_ring(act, cx),
            AppCommand::FlagMode => {
                let on = !self.preferences.get().flag_mode;
                cx.send(&self.preferences, PreferencesCommand::FlagMode(on));
                cx.announce(if on { t!("say-flag-mode") } else { t!("say-open-mode") });
            }
            AppCommand::Larger => self.zoom_at(None, true, cx),
            AppCommand::Smaller => self.zoom_at(None, false, cx),
            AppCommand::ZoomAt { cell, larger } => self.zoom_at(cell, larger, cx),
            AppCommand::PlayDay(day) => self.ask_or_start(Choice::Day(day), cx),
            AppCommand::ShowDays
            | AppCommand::ShowStatistics
            | AppCommand::ShowPictures
            | AppCommand::HowToPlay
            | AppCommand::ShowPreferences => self.show(&command, cx),
            AppCommand::SavePicture => {
                cx.picture_of("board", AppCommand::Pictured);
            }
            AppCommand::Pictured(picture) => {
                self.picture = picture.into_inner();
                if self.picture.is_none() {
                    cx.show_note(t!("picture-not-saved"));
                    return;
                }
                let name =
                    self.played.as_ref().map(|played| say::picture_name(played.seen.picture));
                let name = name.map_or_else(|| cx.words(&t!("app-name")), |name| cx.words(&name));
                cx.save_file(FileRequest::save(format!("{name}.png")), AppCommand::SaveTo);
            }
            AppCommand::SaveTo(file) => {
                let (Some(picture), Some(file)) = (self.picture.take(), file) else { return };
                let write = move || {
                    let png = picture.encode(ImageKind::Png);
                    png.is_ok_and(|png| file.write_blocking(&png).is_ok())
                };
                cx.spawn_blocking(write, AppCommand::PictureSaved);
            }
            AppCommand::PictureSaved(saved) => {
                let text = if saved { t!("picture-saved") } else { t!("picture-not-saved") };
                cx.show_note(text);
            }
            AppCommand::BringItHere => self.bring_it_here(cx),
            AppCommand::Understood => {
                cx.send(&self.book, BookCommand::Dismiss);
                cx.focus(if self.page == Page::Board { "board" } else { "onward" });
            }
            AppCommand::BookChanged => self.follow(cx),
            AppCommand::Laid { number, game } => self.laid(number, game, cx),
            AppCommand::LayingIsSlow => {
                if let Some(laying) = self.played.as_mut().and_then(|it| it.laying.as_mut()) {
                    laying.is_slow = true;
                    cx.announce(t!("laying"));
                }
            }
            AppCommand::Explained { number, why } => self.explained(number, why, cx),
            AppCommand::AnswerIsSlow => {
                if let Some(played) = &mut self.played {
                    played.reason = Reason::Looking { slow: true };
                }
            }
            // The clock was read as the command came.
            AppCommand::Tick => {}
            AppCommand::ShowNext => self.show_next(cx),
            AppCommand::Spread(frame) => {
                if let Some(winning) = self.played.as_mut().and_then(|it| it.winning.as_mut()) {
                    winning.go_on(frame.since_last());
                    // The plate comes with the end of it.
                    if !winning.is_going() {
                        cx.focus("onward");
                    }
                }
            }
            AppCommand::EndSeen => {
                if let Some(played) = &mut self.played {
                    played.just_ended = false;
                }
            }
            AppCommand::LookedAt(event) => self.looked_at(&event, cx),
        }
    }

    /// Opens one of the windows beside the game's.
    fn show(&mut self, command: &AppCommand, cx: &mut Cx<Mosaic>) {
        const LEAST: (f64, f64) = (300.0, 300.0);
        match command {
            AppCommand::ShowDays => {
                let window = Window::new(Days::new(cx.sender())).size(440.0, 520.0);
                cx.open_window(window.min_size(LEAST.0, LEAST.1).owned().unique(()));
            }
            AppCommand::ShowStatistics => {
                let Preferences { size, boards, .. } = self.preferences.get().clone();
                let window = Window::new(Statistics::new(size, boards)).size(760.0, 520.0);
                cx.open_window(window.min_size(LEAST.0, LEAST.1).owned().unique(()));
            }
            AppCommand::ShowPictures => {
                let window = Window::new(Shelf::new()).size(350.0, 520.0);
                cx.open_window(window.min_size(LEAST.0, LEAST.1).owned().unique(()));
            }
            AppCommand::HowToPlay => {
                let window = Window::new(Guide).size(420.0, 470.0);
                cx.open_window(window.min_size(LEAST.0, LEAST.1).owned().unique(()));
            }
            _ => {
                cx.open_window(super::preferences_window(Section::Playing).unique(()));
            }
        }
    }

    /// The board that `size`, or else the chosen size, starts.
    fn choice(&self, size: Option<BoardSize>) -> Choice {
        Choice::New(size.unwrap_or(self.preferences.get().size))
    }

    /// The board that a new one takes the place of, as it is seen.
    fn would_lose(&self) -> Option<Seen> {
        self.under_way().map(|game| game.seen())
    }

    fn has_just_ended(&self) -> bool {
        self.played.as_ref().is_some_and(|played| played.just_ended)
    }

    /// Starts the board of `choice`, unless that would lose more than a
    /// minute of play: then the person is asked, and a client told. A day's
    /// board that is under way goes on.
    fn ask_or_start(&mut self, choice: Choice, cx: &mut Cx<Mosaic>) {
        let under_way = self.under_way();
        let day = under_way.as_ref().and_then(|game| game.day());
        if day.is_some_and(|day| choice == Choice::Day(day)) {
            self.go_on(cx);
        } else if choice != Choice::Again && self.has_just_ended() && !is_client(cx) {
            // The press was meant for the board.
        } else if under_way.is_none_or(|game| game.played_ms() <= ASKS_AFTER_MS) {
            self.start(choice, cx);
        } else if is_client(cx) {
            cx.fail(t!("game-under-way"));
        } else {
            if self.played.as_ref().is_some_and(|played| !played.paused) {
                self.pause(cx);
            }
            self.asks = Some(choice);
        }
    }

    /// Starts the board of `choice`.
    fn start(&mut self, choice: Choice, cx: &mut Cx<Mosaic>) {
        let found = self.book.get().results.found();
        let game = match choice {
            Choice::Again => return self.start_again(cx),
            Choice::Day(day) => {
                let mut game = Game::today(day, found);
                if self.book.get().results.day(day).is_some() {
                    // The person knows its mines.
                    game.start_again();
                }
                game
            }
            Choice::New(size) => {
                let preferences = self.preferences.get();
                Game::new(preferences.size_of(size), preferences.boards, cx.random(), found)
            }
        };
        let book = self.book.get();
        let is_first = self.games == 0 && book.results.last.is_empty();
        drop(book);
        cx.send(&self.book, BookCommand::Forget);
        self.put_on_table(Arc::new(game), cx);
        self.is_first = is_first;
    }

    /// Shows `game`, which waits for a press.
    pub(super) fn put_on_table(&mut self, game: Arc<Game>, cx: &mut Cx<Mosaic>) {
        self.games += 1;
        self.played = Some(Played::new(self.games, game));
        (self.asks, self.is_first, self.zoom) = (None, false, 0);
        self.page = Page::Board;
        cx.focus("board");
    }

    /// Shows the home page. The board goes back to the book.
    fn go_home(&mut self, cx: &mut Cx<Mosaic>) {
        self.catch_up(cx);
        self.give_back(cx);
        (self.page, self.played) = (Page::Home, None);
        cx.focus("onward");
    }

    /// Has the book keep the board as it stands, if it is worth going on
    /// with.
    pub(super) fn give_back(&mut self, cx: &mut Cx<Mosaic>) {
        if let Some(played) = self.played.as_ref().filter(|played| played.game.has_begun()) {
            cx.send(&self.book, BookCommand::Keep(Arc::clone(&played.game)));
        }
    }

    /// The board under way: the one on the table unless it is over, or the
    /// one in the book.
    fn under_way(&self) -> Option<Arc<Game>> {
        match &self.played {
            Some(played) => Some(&played.game).filter(|game| game.is_under_way()).cloned(),
            None => self.book.get().under_way().cloned(),
        }
    }

    /// Does what a change of the book asks for: gives the board back to
    /// another window that wants it, and goes on once it came from there.
    fn follow(&mut self, cx: &mut Cx<Mosaic>) {
        if self.book.get().is_asked() {
            self.catch_up(cx);
            self.give_back(cx);
            cx.send(&self.book, BookCommand::LetGo);
        } else if let Some(asked) = self.book.get().elsewhere() {
            (self.played, self.asks, self.page) = (None, None, Page::Home);
            // While the other window is asked there is nothing to press.
            if !asked {
                cx.focus("onward");
            }
        } else if std::mem::take(&mut self.wish) {
            self.fetch(cx);
        } else if self.is_first_start() {
            self.start(self.choice(None), cx);
        }
    }

    /// Whether a board is to show that waits for the first tile: at the
    /// first start of all, before anything was done in the window.
    fn is_first_start(&self) -> bool {
        self.book.get().is_new() && self.games == 0 && self.page == Page::Home
    }

    /// Has the board under way on the table, if there is one.
    pub(super) fn fetch(&mut self, cx: &mut Cx<Mosaic>) {
        if self.played.is_some() {
            return;
        }
        let under_way = self.book.get().under_way().cloned();
        if let Some(game) = under_way {
            self.put_on_table(game, cx);
        }
    }

    /// Covers the board, or goes on where it is covered: the key for it is
    /// the same. A client can only cover it.
    fn pause(&mut self, cx: &mut Cx<Mosaic>) {
        let is_paused = self.played.as_ref().is_some_and(|played| played.paused);
        if is_paused && !is_client(cx) {
            self.go_on(cx);
            return;
        }
        self.catch_up(cx);
        if let Some(played) = self.played.as_mut().filter(|played| played.is_on()) {
            (played.paused, played.held) = (true, None);
            cx.focus("onward");
        }
        self.give_back(cx);
    }

    /// Goes on with the board under way: after a pause where it was.
    fn go_on(&mut self, cx: &mut Cx<Mosaic>) {
        self.asks = None;
        match &mut self.played {
            None => self.fetch(cx),
            Some(played) if played.is_on() => {
                played.paused = false;
                cx.focus("board");
            }
            Some(_) => {}
        }
    }

    /// Asks the other window for the board under way.
    fn bring_it_here(&mut self, cx: &mut Cx<Mosaic>) {
        self.wish = true;
        cx.send(&self.book, BookCommand::BringItHere);
    }

    /// What the page's prominent button does.
    fn onward(&mut self, cx: &mut Cx<Mosaic>) {
        let elsewhere = self.book.get().elsewhere();
        if let Some(asked) = elsewhere {
            if !asked {
                self.bring_it_here(cx);
            }
            return;
        }
        match (self.page, &mut self.played) {
            (Page::Home, _) if self.book.get().under_way().is_some() => self.go_on(cx),
            (Page::Home, _) => self.ask_or_start(self.choice(None), cx),
            (Page::Board, Some(played)) if played.is_on() => {
                if played.paused {
                    self.go_on(cx);
                }
            }
            (Page::Board, Some(played)) => match &mut played.winning {
                Some(winning) if winning.is_going() => {
                    winning.finish();
                    cx.focus("onward");
                }
                _ => self.ask_or_start(self.choice(None), cx),
            },
            (Page::Board, None) => {}
        }
    }

    /// Takes note of whether the person looks at the window. The clock
    /// stands while they don't, and the board stays in sight.
    fn looked_at(&mut self, event: &SystemEvent, cx: &mut Cx<Mosaic>) {
        match event {
            SystemEvent::Left => self.is_looked_at = false,
            SystemEvent::Sleep => self.is_asleep = true,
            SystemEvent::Returned => self.is_looked_at = true,
            SystemEvent::Wake => self.is_asleep = false,
            _ => return,
        }
        if self.is_asleep || !self.is_looked_at {
            self.not_held();
            self.give_back(cx);
        }
    }

    /// Asks whether a new board may take the place of the one under way.
    fn question(&self) -> Dialog<AppCommand> {
        let seen = self.would_lose();
        let (mines, minutes) =
            seen.map_or((0, 0), |seen| (seen.mines_left, seen.played_ms / ASKS_AFTER_MS));
        let ask = task_dialog(t!("replace-ask"));
        let ask = if self.asks == Some(Choice::Again) {
            ask.content(t!("again-ask-detail", mines = mines, minutes = minutes))
                .button(AppCommand::ReplaceAgain)
        } else {
            ask.content(t!("replace-ask-detail", mines = mines, minutes = minutes))
                .button(AppCommand::Replace)
        };
        ask.on_cancel(AppCommand::KeepIt).cancel_words(t!("replace-keep")).cancel_by_default()
    }
}

/// Whether what runs now was asked for by an AI client or a web page.
pub(super) fn is_client(cx: &Cx<Mosaic>) -> bool {
    matches!(cx.origin(), Origin::Client(_) | Origin::Page(_))
}

/// How the window stands, as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct Standing {
    /// The page that shows: "home" or "board".
    pub(crate) page: String,
    /// The board under way or just over, such as "Large · Never a guess".
    pub(crate) game: Option<String>,
    /// Its mines without a flag.
    pub(crate) mines_left: i32,
    /// The time on its clock, in whole seconds.
    pub(crate) seconds: u64,
    /// Whether it is paused, or waits on the home page.
    pub(crate) paused: bool,
    /// Whether it was played with help, which keeps it out of the best
    /// times.
    pub(crate) helped: bool,
    /// How it stands, in sentences.
    pub(crate) says: Vec<String>,
}

/// A board as a client reads it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct Table {
    /// The board from the top, a line for each row and a letter for each
    /// tile: "#" closed, "F" closed with a flag, "0" to "8" open with so
    /// many mines around it. After a loss "*" is a mine, "X" the one that
    /// was pressed and "!" a flag where no mine is.
    pub(crate) rows: Vec<String>,
    /// The mines less the flags.
    pub(crate) mines_left: i32,
    /// How it stands: "waiting", "playing", "won" or "lost".
    pub(crate) status: String,
}

/// A tile in an answer, counted from 1 at the top left.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct Tile {
    /// The row, from 1 at the top.
    pub(crate) row: u8,
    /// The column, from 1 at the left.
    pub(crate) column: u8,
}

/// Why a board was lost, as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct Answer {
    /// The reason, in sentences.
    pub(crate) says: Vec<String>,
    /// The numbers the reason stands on.
    pub(crate) numbers: Vec<Tile>,
    /// The tiles that were certainly safe.
    pub(crate) safe: Vec<Tile>,
}

/// The board as `seen` has it.
pub(super) fn table(seen: &Seen) -> Table {
    let status = match seen.status {
        Status::Waiting => "waiting",
        Status::Playing => "playing",
        Status::Won => "won",
        Status::Lost(_) => "lost",
    };
    Table { rows: say::rows(seen), mines_left: seen.mines_left, status: status.to_owned() }
}

#[queries]
impl Mosaic {
    /// Which page shows, and how the board under way stands.
    fn status(&self) -> Standing {
        let seen = self.seen();
        let says = seen.iter().flat_map(say::status).map(|text| words::said(&text));
        Standing {
            page: match self.page {
                Page::Home => "home",
                Page::Board => "board",
            }
            .to_owned(),
            game: seen.as_ref().map(|seen| words::said(&words::board(seen))),
            mines_left: seen.as_ref().map_or(0, |seen| seen.mines_left),
            seconds: seen.as_ref().map_or(0, |seen| seen.played_ms / 1000),
            paused: self.played.as_ref().is_none_or(|played| played.paused),
            helped: seen.as_ref().is_some_and(|seen| seen.helped),
            says: says.collect(),
        }
    }

    /// The board under way or just over, row by row as it is seen.
    fn board(&self) -> Option<Table> {
        self.seen().as_ref().map(table)
    }

    /// Why the board was lost: what could have been known before the last
    /// press, and how. Nothing unless a loss shows.
    fn why(&self) -> Option<Answer> {
        let played = self.played.as_ref()?;
        let Reason::Told(told) = &played.reason else { return None };
        let says = [&told.title, &told.about].into_iter().chain(&told.steps);
        let tiles = |cells: &[Cell]| {
            cells.iter().map(|cell| Tile { row: cell.y + 1, column: cell.x + 1 }).collect()
        };
        Some(Answer {
            says: says.map(words::said).collect(),
            numbers: tiles(&told.rings),
            safe: tiles(&told.safe),
        })
    }
}

impl Mosaic {
    /// All a person may see of the board on the table, or of the one in the
    /// book.
    fn seen(&self) -> Option<Seen> {
        match &self.played {
            Some(played) => Some(played.game.seen()),
            None => self.book.get().under_way().map(|game| game.seen()),
        }
    }

    /// Whether the board is being laid for a first press.
    pub(super) fn laying(&self) -> Option<&Laying> {
        self.played.as_ref()?.laying.as_ref()
    }
}
