// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window's component, and what each command does.

use std::sync::Arc;

use dukui::Origin;
use dukui::image::ImageKind;
use dukui::prelude::*;

use super::book::{Book, BookCommand};
use super::days::Days;
use super::guide::Guide;
use super::settings::Section;
use super::statistics::Statistics;
use super::{cover, home, mazes_page, words};
use crate::kept::Place;
use crate::mazes::Garden;
use crate::preferences::{Mode, Preferences, PreferencesCommand};
use crate::rules::seen::Seen;
use crate::rules::{Choice, Ending, Game, Status};
use crate::say;

/// How long after a game's end no key counts, so that a last hasty turn
/// starts nothing.
const HASTY: Duration = Duration::from_millis(500);
/// The play after which a new game asks before it takes the place of the one
/// under way.
const ASKS_AFTER_MS: u64 = 60_000;
/// After so many games in a row that were lost sooner than that, help with
/// playing is offered.
const QUICK_ONES: u8 = 3;

/// The page the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Home,
    Mazes,
    Garden,
}

/// What the garden says while it waits for a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hint {
    /// That a turn starts the snake.
    Brief,
    /// The same, and what the game is about, at the first start of all.
    First,
    /// That there is help with playing, once.
    Help,
}

/// What follows once the game was brought here from the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wish {
    /// It goes on.
    GoOn,
    /// The home page, for a new one.
    Anew,
}

/// The game in the garden.
#[derive(Clone, Debug)]
pub(super) struct Played {
    /// Another number is another game.
    pub(super) number: u64,
    pub(super) game: Arc<Game>,
    /// The game as the loop last gave it.
    pub(super) seen: Seen,
    /// Whether the snakes go.
    pub(super) moves: bool,
    /// Whether they went before, so that the next turn goes on.
    pub(super) moved: bool,
    pub(super) paused: bool,
    /// Whether its maze, round or end came only now, so that a key was meant
    /// for the snake.
    just_ended: bool,
}

impl Played {
    /// The game of `number` as it waits for the next turn.
    pub(super) fn new(number: u64, game: Arc<Game>) -> Played {
        let seen = game.seen();
        Played {
            number,
            moves: false,
            moved: seen.played_ms > 0,
            game,
            seen,
            paused: false,
            just_ended: false,
        }
    }

    /// Whether the snakes can still go in this maze, round or garden.
    pub(super) fn is_on(&self) -> bool {
        matches!(self.seen.status, Status::Waiting | Status::Playing)
    }

    /// Whether the game is over for good.
    pub(super) fn is_over(&self) -> bool {
        matches!(self.seen.status, Status::Over(_))
    }

    /// What starts the same way to play again, in the maze it has come to.
    fn again(&self) -> Choice {
        match (self.game.choice(), self.seen.maze) {
            (Choice::Maze { speed, .. }, Some(maze)) => Choice::Maze { number: maze.number, speed },
            (choice, _) => choice,
        }
    }

    /// Whether a plate lies over the garden and says what comes next.
    pub(super) fn is_covered(&self) -> bool {
        self.paused || !self.is_on()
    }
}

/// The window.
pub(crate) struct Meander {
    pub(super) preferences: Shared<Preferences>,
    pub(super) book: Shared<Book>,
    pub(super) page: Page,
    pub(super) played: Option<Played>,
    /// What would take the place of the game under way, while the person is
    /// asked.
    pub(super) asks: Option<Choice>,
    /// What the garden says while it waits for a turn.
    pub(super) hint: Hint,
    /// How many games in a row were lost inside a minute.
    quick: u8,
    /// How many games this window has given the loop.
    games: u64,
    /// Where the berry is, once the person asked.
    pub(super) note: Option<Text>,
    /// How often the loop was asked for its game, and whether the person
    /// waits to hear where the berry is.
    pub(super) asked: u32,
    asks_where: bool,
    /// The garden's picture, until the person chose its file.
    picture: Option<Image>,
    /// What follows once the game is here.
    wish: Option<Wish>,
}

impl Meander {
    /// The window with the app's own models.
    pub(crate) fn new() -> Meander {
        Meander {
            preferences: Shared::of_app(),
            book: Shared::of_app(),
            page: Page::Home,
            played: None,
            asks: None,
            hint: Hint::Brief,
            quick: 0,
            games: 0,
            note: None,
            asked: 0,
            asks_where: false,
            picture: None,
            wish: None,
        }
    }
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "meander", component = Meander, uses(PreferencesCommand, BookCommand))]
pub(crate) enum AppCommand {
    /// Starts a game with the choices of the home page, of the way to play
    /// that is named or else of the one that is chosen. With a game of more
    /// than a minute under way it answers that and does nothing;
    /// `replace-game` takes its place.
    #[command(bind("Ctrl+N", None))]
    NewGame(Option<Mode>),
    /// Starts today's garden, or asks as [`AppCommand::NewGame`] does.
    #[command(not_scriptable)]
    NewToday,
    /// Starts a game in place of the one under way, which is lost.
    #[command(always_ask)]
    ReplaceGame(Option<Mode>),
    /// Starts the game the person was asked about.
    #[command(not_scriptable)]
    Replace,
    /// Pauses the game under way.
    #[command(shortcut = "Space", shortcut = "P")]
    Pause,
    /// Shows the game under way, paused. The person goes on with it.
    Resume,
    /// Shows the home page, and keeps the game under way.
    #[command(shortcut = "Escape")]
    GoHome,
    /// Shows the mazes to choose from.
    #[command(view)]
    ShowMazes,
    /// Goes on with the game under way.
    #[command(not_scriptable)]
    GoOn,
    /// Goes on with the game under way, which has these points.
    #[command(not_scriptable)]
    GoOnWith {
        /// The points.
        points: u32,
    },
    /// Goes on with the game under way, which is in this maze.
    #[command(not_scriptable)]
    GoOnIn {
        /// The maze's number.
        maze: u8,
    },
    /// Starts the same way to play again after a game.
    #[command(not_scriptable)]
    PlayAgain,
    /// Starts this garden or maze again from its beginning.
    #[command(not_scriptable, shortcut = "Ctrl+R")]
    StartAgain,
    /// Does what the page's prominent button does.
    #[command(not_scriptable, shortcut = "Enter")]
    Onward,
    /// Does not replace the game under way.
    #[command(internal)]
    KeepIt,
    /// Goes on with the next maze.
    #[command(not_scriptable)]
    NextMaze,
    /// Goes on with the next round.
    #[command(not_scriptable)]
    NextRound,
    /// Starts a game in the maze that is chosen on the page of mazes.
    #[command(not_scriptable)]
    PlayMaze,
    /// Plays the garden of this day.
    #[command(internal)]
    PlayDay(Date),
    /// Shows the month's gardens, one for everybody each day.
    #[command(view)]
    ShowDays,
    /// Shows the best scores and what is counted of all games.
    #[command(view)]
    ShowStatistics,
    /// Shows how to play.
    #[command(view, shortcut = "F1")]
    HowToPlay,
    /// Shows the preferences.
    #[command(not_scriptable)]
    ShowPreferences,
    /// Shows the page of preferences that makes playing easier.
    #[command(not_scriptable)]
    ShowHelp,
    /// Goes on without help.
    #[command(not_scriptable)]
    NoHelp,
    /// Says where the berry is from the snake's head.
    #[command(not_scriptable, shortcut = "L")]
    WhereIsBerry,
    /// Chooses the garden whose mazes show.
    #[command(not_scriptable)]
    Place(Garden),
    /// Chooses the maze to start at.
    #[command(not_scriptable)]
    Maze(u8),
    /// Saves the garden as it shows as a picture.
    #[command(not_scriptable, shortcut = "Ctrl+S")]
    SavePicture,
    /// The garden's picture was taken.
    #[command(internal)]
    Pictured(Carried<Option<Image>>),
    /// Writes the picture to the file the person chose.
    #[command(internal)]
    SaveTo(Option<FileRef>),
    /// The picture was written, or not.
    #[command(internal)]
    PictureSaved(bool),
    /// Brings the game that is in a terminal here, and shows it.
    #[command(not_scriptable)]
    BringItHere,
    /// Goes on after a notice, which the person has read.
    #[command(not_scriptable)]
    Understood,
    /// Brings the game that is in a terminal here, for a new one.
    #[command(not_scriptable)]
    NewGameHere,
    /// The book changed.
    #[command(internal)]
    BookChanged,
    /// The first turn after a wait was made.
    #[command(internal)]
    Moves,
    /// Help keeps the snake from a crash for a moment.
    #[command(internal)]
    Holds,
    /// The end has been seen for long enough that a key is meant for what
    /// comes next.
    #[command(internal)]
    EndSeen,
    /// The game of this number, as the loop has it.
    #[command(internal)]
    Stands {
        /// The number the loop got it by.
        number: u64,
        /// The game.
        game: Arc<Game>,
    },
}

impl Component for Meander {
    type Command = AppCommand;

    fn declare(d: &mut Declare<Meander>) {
        d.queries();
    }

    fn subscriptions(&self) -> Subscriptions<AppCommand> {
        let just_ended = self.played.as_ref().is_some_and(|played| played.just_ended);
        subscriptions![
            changes(&self.book, AppCommand::BookChanged),
            just_ended.then(|| after(HASTY, |_| AppCommand::EndSeen)),
        ]
    }

    fn view(&self) -> Element<AppCommand> {
        let elsewhere = self.book.get().elsewhere();
        let page = match (elsewhere, self.page) {
            (Some((place, asked)), _) => cover::elsewhere(place, asked),
            (None, Page::Home) => home::page(self),
            (None, Page::Mazes) => mazes_page::page(self),
            (None, Page::Garden) => cover::garden(self),
        };
        // In the garden the notice stands where a waiting game has its hint.
        let notice =
            self.book.get().notice().filter(|_| self.page != Page::Garden).map(cover::told);
        page.overlay(notice, Anchor::Bottom)
            .model(&self.preferences)
            .model(&self.book)
            .dialog(self.asks.map(|_| self.question()))
    }

    fn command_state(&self, command: &AppCommand) -> CommandState {
        let shows = self.played.as_ref().filter(|_| self.page == Page::Garden);
        let elsewhere = self.book.get().elsewhere();
        let (can, reason) = match command {
            AppCommand::NewGame(_)
            | AppCommand::NewToday
            | AppCommand::ReplaceGame(_)
            | AppCommand::PlayMaze
            | AppCommand::PlayDay(_)
            | AppCommand::Resume
                if elsewhere.is_some() =>
            {
                let in_terminal = elsewhere.is_some_and(|(place, _)| place == Place::Terminal);
                (false, if in_terminal { t!("elsewhere-terminal") } else { t!("elsewhere-window") })
            }
            AppCommand::Pause => {
                (shows.is_some_and(|played| !played.is_covered()), t!("nothing-to-pause"))
            }
            AppCommand::WhereIsBerry => (shows.is_some_and(Played::is_on), t!("no-berry")),
            AppCommand::StartAgain | AppCommand::SavePicture => (shows.is_some(), t!("no-garden")),
            AppCommand::GoOn | AppCommand::Resume => {
                let waits = shows.is_some_and(|played| !played.is_over());
                (waits || self.book.get().under_way().is_some(), t!("no-game"))
            }
            AppCommand::Understood => (self.book.get().notice().is_some(), t!("no-notice")),
            AppCommand::GoHome => (self.page != Page::Home, t!("is-home")),
            AppCommand::Maze(number) => {
                (*number <= self.book.get().results.reached, t!("maze-not-reached"))
            }
            _ => return CommandState::available(),
        };
        if can { CommandState::available() } else { CommandState::unavailable(reason) }
    }

    fn run(&mut self, command: AppCommand, cx: &mut Cx<Meander>) {
        match command {
            AppCommand::NewGame(way) => self.new_game(way, cx),
            AppCommand::NewToday => self.new_game(Some(Mode::Today), cx),
            AppCommand::ReplaceGame(way) => {
                let choice = self.choice(way);
                self.start(choice, cx);
            }
            AppCommand::Replace => {
                if let Some(choice) = self.asks.take() {
                    self.start(choice, cx);
                }
            }
            AppCommand::Pause => self.pause(),
            AppCommand::Resume => {
                self.fetch();
                self.pause();
            }
            AppCommand::GoHome => self.go_to(Page::Home, cx),
            AppCommand::ShowMazes => self.go_to(Page::Mazes, cx),
            AppCommand::GoOn
            | AppCommand::GoOnWith { .. }
            | AppCommand::GoOnIn { .. }
            | AppCommand::NextMaze
            | AppCommand::NextRound
            | AppCommand::KeepIt => self.go_on(cx),
            AppCommand::PlayMaze => self.new_game(Some(Mode::Mazes), cx),
            AppCommand::PlayDay(day) => self.ask_or_start(Choice::Today { day }, cx),
            AppCommand::ShowDays => {
                let window = Window::new(Days::new(cx.sender())).size(440.0, 520.0);
                cx.open_window(window.min_size(300.0, 300.0).owned().unique(()));
            }
            AppCommand::ShowStatistics => {
                let Preferences { speed, edges, size, .. } = *self.preferences.get();
                let window = Window::new(Statistics::new(speed, edges, size)).size(760.0, 520.0);
                cx.open_window(window.min_size(300.0, 300.0).owned().unique(()));
            }
            AppCommand::HowToPlay => {
                self.pause();
                let window = Window::new(Guide).size(420.0, 470.0).min_size(300.0, 300.0);
                cx.open_window(window.owned().unique(()));
            }
            AppCommand::ShowPreferences => {
                cx.open_window(super::preferences_window(Section::Playing).unique(()));
            }
            AppCommand::ShowHelp => {
                self.hint = Hint::Brief;
                cx.open_window(super::preferences_window(Section::Help).unique(()));
            }
            AppCommand::NoHelp => {
                self.hint = Hint::Brief;
                cx.focus("garden");
            }
            AppCommand::PlayAgain => self.play_again(cx),
            AppCommand::StartAgain => self.start_again(cx),
            AppCommand::Onward => self.onward(cx),
            AppCommand::WhereIsBerry => {
                if self.played.as_ref().is_some_and(|played| played.moves) {
                    // Only the loop knows where a snake is that moves.
                    self.asked = self.asked.wrapping_add(1);
                    self.asks_where = true;
                } else {
                    self.say_where(cx);
                }
            }
            AppCommand::Place(garden) => {
                let first = words::first_of(garden).min(self.book.get().results.reached);
                cx.send(&self.preferences, PreferencesCommand::Maze(first));
            }
            AppCommand::Maze(number) => {
                cx.send(&self.preferences, PreferencesCommand::Maze(number));
            }
            AppCommand::SavePicture => {
                cx.picture_of("garden", AppCommand::Pictured);
            }
            AppCommand::Pictured(picture) => {
                self.picture = picture.into_inner();
                let name = format!("{}.png", cx.words(&t!("picture-name")));
                cx.save_file(FileRequest::save(name), AppCommand::SaveTo);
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
            AppCommand::BringItHere | AppCommand::NewGameHere => {
                let anew = matches!(command, AppCommand::NewGameHere);
                self.bring_it_here(if anew { Wish::Anew } else { Wish::GoOn }, cx);
            }
            AppCommand::Understood => {
                cx.send(&self.book, BookCommand::Dismiss);
                cx.focus("onward");
            }
            AppCommand::BookChanged => self.follow(cx),
            AppCommand::Moves => {
                self.note = None;
                if let Some(played) = &mut self.played {
                    (played.moves, played.moved, played.paused) = (true, true, false);
                    played.seen.status = Status::Playing;
                }
            }
            AppCommand::Holds => cx.announce(t!("say-held")),
            AppCommand::EndSeen => {
                if let Some(played) = &mut self.played {
                    played.just_ended = false;
                }
            }
            AppCommand::Stands { number, game } => self.stands(number, game, cx),
        }
    }
}

impl Meander {
    /// The game that `way`, or else the chosen way to play, and the choices
    /// start: a maze that was not reached yet is the highest one reached.
    pub(super) fn choice(&self, way: Option<Mode>) -> Choice {
        let mut chosen = Preferences::clone(&self.preferences.get());
        chosen.mode = way.unwrap_or(chosen.mode);
        chosen.maze = self.maze();
        chosen.choice(system::today())
    }

    /// The maze that is chosen, which is one that was reached.
    pub(super) fn maze(&self) -> u8 {
        self.preferences.get().maze.min(self.book.get().results.reached)
    }

    fn new_game(&mut self, way: Option<Mode>, cx: &mut Cx<Meander>) {
        self.ask_or_start(self.choice(way), cx);
    }

    /// The longest of the games that a game of `choice` takes the place of:
    /// one for two leaves the game of one who plays alone where it is.
    fn lost_to(&self, choice: Choice) -> Option<Seen> {
        let played = self.played.as_ref().filter(|played| !played.is_over());
        let book = self.book.get();
        let games = played.map(|played| &played.game).into_iter().chain(book.games());
        games
            .filter(|game| choice != Choice::Two || game.choice() == Choice::Two)
            .map(|game| game.seen())
            .max_by_key(|seen| seen.played_ms)
    }

    /// Starts a game of `choice`, unless that would lose more than a minute
    /// of play: then the person is asked, and a client told.
    fn ask_or_start(&mut self, choice: Choice, cx: &mut Cx<Meander>) {
        if self.lost_to(choice).is_none_or(|seen| seen.played_ms <= ASKS_AFTER_MS) {
            self.start(choice, cx);
        } else if matches!(cx.origin(), Origin::Client(_) | Origin::Page(_)) {
            cx.fail(t!("game-under-way"));
        } else {
            // What the window with the days sends is the app's own, not the
            // person's.
            self.pause();
            self.asks = Some(choice);
        }
    }

    /// Starts a game of `choice` in the garden.
    fn start(&mut self, choice: Choice, cx: &mut Cx<Meander>) {
        let help = self.preferences.get().help;
        match Game::new(choice, help, cx.random()) {
            Ok(game) => {
                self.hint = self.hint(cx);
                cx.send(&self.book, BookCommand::Forget(choice));
                self.put_on_table(Arc::new(game), cx);
            }
            Err(error) => cx.fail(Text::data(&error.to_string())),
        }
    }

    /// What the garden of a new game says while it waits: at the first of
    /// all what the game is about, and once, after some quick losses, that
    /// there is help.
    fn hint(&self, cx: &mut Cx<Meander>) -> Hint {
        let preferences = self.preferences.get();
        if self.games == 0 && self.book.get().results.last.is_empty() {
            Hint::First
        } else if self.quick >= QUICK_ONES && !preferences.help_was_offered {
            cx.send(&self.preferences, PreferencesCommand::HelpWasOffered);
            Hint::Help
        } else {
            Hint::Brief
        }
    }

    /// Gives the loop `game`, which waits for its first turn.
    fn put_on_table(&mut self, game: Arc<Game>, cx: &mut Cx<Meander>) {
        self.games += 1;
        self.played = Some(Played::new(self.games, game));
        (self.asks, self.note) = (None, None);
        self.page = Page::Garden;
        cx.focus("garden");
    }

    /// Shows the page `to`. The loop gives its game back as its view goes.
    fn go_to(&mut self, to: Page, cx: &mut Cx<Meander>) {
        // A game that never began is not worth going on with.
        let goes_on = |played: &Played| played.moved && !played.is_over();
        if let Some(played) = self.played.take().filter(goes_on) {
            cx.send(&self.book, BookCommand::Keep(played.game));
        }
        (self.page, self.note) = (to, None);
        cx.focus("onward");
    }

    /// The game under way: the one in the garden unless it is over, or the
    /// one in the book.
    fn under_way(&self) -> Option<Arc<Game>> {
        match self.played.as_ref().filter(|played| !played.is_over()) {
            Some(played) => Some(Arc::clone(&played.game)),
            None => self.book.get().under_way().cloned(),
        }
    }

    /// Does what a change of the book asks for: gives the game back to
    /// another place that wants it, and goes on once it came from there.
    fn follow(&mut self, cx: &mut Cx<Meander>) {
        if self.book.get().is_asked() {
            // The loop has the newest of a game that moves, and gives it as
            // it pauses.
            if self.played.as_ref().is_some_and(|played| played.moves) {
                self.pause();
            } else {
                cx.send(&self.book, BookCommand::LetGo);
            }
        } else if let Some((_, asked)) = self.book.get().elsewhere() {
            (self.played, self.asks, self.page) = (None, None, Page::Home);
            // While the other place is asked there is nothing to press.
            if !asked {
                cx.focus("onward");
            }
        } else if let Some(Wish::GoOn) = self.wish.take() {
            self.fetch();
        } else if self.is_first_start() {
            self.start(self.choice(None), cx);
        }
    }

    /// Whether a game is to show that waits for the first key: at the first
    /// start of all, before anything was done in the window.
    fn is_first_start(&self) -> bool {
        self.book.get().is_new() && self.games == 0 && self.page == Page::Home
    }

    /// Has the game under way in the garden, if there is one.
    fn fetch(&mut self) {
        if self.played.is_some() {
            return;
        }
        let under_way = self.book.get().under_way().cloned();
        if let Some(game) = under_way {
            self.games += 1;
            self.played = Some(Played::new(self.games, game));
            self.page = Page::Garden;
        }
    }

    fn pause(&mut self) {
        if let Some(played) = self.played.as_mut().filter(|played| played.is_on()) {
            (played.paused, played.moves) = (true, false);
        }
    }

    /// Goes on with the game under way: after a pause where it was, and
    /// after a maze or a round with the next.
    fn go_on(&mut self, cx: &mut Cx<Meander>) {
        self.asks = None;
        let Some(played) = &mut self.played else {
            let under_way = self.book.get().under_way().cloned();
            if let Some(game) = under_way {
                self.put_on_table(game, cx);
            }
            return;
        };
        if played.is_on() {
            played.paused = false;
            cx.focus("garden");
        } else if !played.is_over() && !played.just_ended {
            let mut game = Game::clone(&played.game);
            match game.go_on() {
                Ok(_) => self.put_on_table(Arc::new(game), cx),
                Err(error) => cx.fail(Text::data(&error.to_string())),
            }
        }
    }

    fn play_again(&mut self, cx: &mut Cx<Meander>) {
        if let Some(played) = self.played.as_ref().filter(|played| !played.just_ended) {
            self.start(played.again(), cx);
        }
    }

    /// Starts the garden or the maze that shows from its beginning.
    fn start_again(&mut self, cx: &mut Cx<Meander>) {
        if let Some(played) = &self.played {
            self.ask_or_start(played.again(), cx);
        }
    }

    /// Asks the other place for the game, for `wish`.
    fn bring_it_here(&mut self, wish: Wish, cx: &mut Cx<Meander>) {
        self.wish = Some(wish);
        cx.send(&self.book, BookCommand::BringItHere);
    }

    /// What the page's prominent button does.
    fn onward(&mut self, cx: &mut Cx<Meander>) {
        let elsewhere = self.book.get().elsewhere();
        if let Some((_, asked)) = elsewhere {
            if !asked {
                self.bring_it_here(Wish::GoOn, cx);
            }
            return;
        }
        match (self.page, &self.played) {
            (Page::Home, _) if self.book.get().under_way().is_some() => self.go_on(cx),
            (Page::Home, _) => self.new_game(None, cx),
            (Page::Mazes, _) => self.new_game(Some(Mode::Mazes), cx),
            (Page::Garden, Some(played)) if played.is_over() => self.play_again(cx),
            (Page::Garden, Some(played)) if played.is_covered() => self.go_on(cx),
            (Page::Garden, _) => {}
        }
    }

    /// Takes the game of `number` as the loop has it.
    fn stands(&mut self, number: u64, game: Arc<Game>, cx: &mut Cx<Meander>) {
        let Some(played) = self.played.as_mut().filter(|played| played.number == number) else {
            // The view went meanwhile, and the book has the game to go on
            // with, unless it never began or another one took its place.
            if number == self.games && game.seen().played_ms > 0 {
                let is_over = matches!(game.status(), Status::Over(_));
                let keep = if is_over { BookCommand::Ended } else { BookCommand::Keep };
                cx.send(&self.book, keep(game));
            }
            return;
        };
        let before = std::mem::replace(&mut played.seen, game.seen());
        played.game = Arc::clone(&game);
        self.note = None;
        let asks_where = std::mem::take(&mut self.asks_where);
        let seen = &played.seen;
        let ate = seen.berries > before.berries || seen.golden_eaten > before.golden_eaten;
        if matches!(before.status, Status::Waiting | Status::Playing) && !played.is_on() {
            self.came_to_an_end(game, cx);
        } else {
            if seen.status == Status::Waiting && played.moves {
                played.moves = false;
                if let Some(maze) = seen.maze {
                    cx.announce(t!("say-tries", left = maze.tries));
                }
            }
            // A game that never began is not worth going on with.
            if seen.played_ms > 0 {
                cx.send(&self.book, BookCommand::Keep(game));
            }
            if asks_where {
                self.say_where(cx);
            } else if ate {
                self.places(cx);
            }
        }
        if self.book.get().is_asked() {
            cx.send(&self.book, BookCommand::LetGo);
        }
    }

    /// Says and shows where the berry is and what is ahead.
    fn say_where(&mut self, cx: &mut Cx<Meander>) {
        self.places(cx);
        self.note = self.played.as_ref().and_then(|played| say::berry(&played.seen));
    }

    /// Has a screen reader say where the berry is and what is ahead.
    fn places(&self, cx: &mut Cx<Meander>) {
        for words in self.played.iter().flat_map(|played| say::places(&played.seen)) {
            cx.announce(words);
        }
    }

    /// Tells the person and the book that a maze, a round or the game in the
    /// garden is at its end.
    fn came_to_an_end(&mut self, game: Arc<Game>, cx: &mut Cx<Meander>) {
        let Some(played) = &mut self.played else { return };
        (played.moves, played.just_ended) = (false, true);
        if let Some(line) = say::end_line(&played.seen) {
            cx.announce(line);
        }
        if played.is_over() {
            let lost = matches!(played.seen.status, Status::Over(Ending::Crashed(_)));
            let quick = lost && played.seen.played_ms < ASKS_AFTER_MS;
            self.quick = if quick { self.quick.saturating_add(1) } else { 0 };
            cx.send(&self.book, BookCommand::Ended(game));
        } else {
            cx.send(&self.book, BookCommand::Cleared(Arc::clone(&game)));
            cx.send(&self.book, BookCommand::Keep(game));
        }
    }

    /// Asks whether a new game may take the place of the one under way.
    fn question(&self) -> Dialog<AppCommand> {
        let seen = self.asks.and_then(|choice| self.lost_to(choice));
        let (points, minutes) =
            seen.map_or((0, 0), |seen| (seen.score, seen.played_ms / ASKS_AFTER_MS));
        task_dialog(t!("replace-ask"))
            .content(t!("replace-ask-detail", points = points, minutes = minutes))
            .button(AppCommand::Replace)
            .on_cancel(AppCommand::KeepIt)
            .cancel_words(t!("replace-keep"))
            .cancel_by_default()
    }
}

/// How the window stands, as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct Standing {
    /// The page that shows: "home", "mazes" or "garden".
    pub(crate) page: String,
    /// The game under way or just over, such as "Classic · Normal · Walls".
    pub(crate) game: Option<String>,
    /// Its points.
    pub(crate) score: u32,
    /// Whether it waits for the person to go on.
    pub(crate) paused: bool,
    /// Whether it was played with help, which keeps it out of the best
    /// scores.
    pub(crate) helped: bool,
    /// How it stands, in sentences.
    pub(crate) says: Vec<String>,
}

#[queries]
impl Meander {
    /// Which page shows, and how the game under way stands.
    fn status(&self) -> Standing {
        let under_way = self.under_way();
        let (choice, seen) = match (&self.played, &under_way) {
            (Some(played), _) => (Some(played.game.choice()), Some(played.seen.clone())),
            (None, Some(game)) => (Some(game.choice()), Some(game.seen())),
            (None, None) => (None, None),
        };
        // Where a snake is that moves, only the loop knows.
        let moves = self.played.as_ref().is_some_and(|played| played.moves);
        let says = if moves { say::standing } else { say::status };
        Standing {
            page: match self.page {
                Page::Home => "home",
                Page::Mazes => "mazes",
                Page::Garden => "garden",
            }
            .to_owned(),
            game: choice.map(|choice| words::said(&words::choice(choice))),
            score: seen.as_ref().map_or(0, |seen| seen.score),
            paused: !moves,
            helped: seen.as_ref().is_some_and(|seen| seen.helped),
            says: seen.iter().flat_map(says).map(|text| words::said(&text)).collect(),
        }
    }
}
