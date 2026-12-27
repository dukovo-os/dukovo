// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window's component, and what each command does.

mod files;
mod games;

use std::sync::Arc;

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::{FileError, Opened, Origin, Selection, SelectionChange, SystemEvent, part};

use super::book::{Book, BookCommand, Kept};
use super::builder::Builder;
use super::guide::Guide;
use super::play::Played;
use super::settings::Section;
use super::shelf::{Shelf, ShelfCommand};
use super::statistics::{Kind, Statistics};
use super::walls_page::{self, Trouble, Why};
use super::{WALL, cover, home, words};
use crate::kept::shelf::ENDING;
use crate::levels::{self, OF_A_PLACE};
use crate::preferences::{Mode, Preferences, PreferencesCommand};
use crate::rules::seen::Seen;
use crate::rules::{Choice, Ending, Game, Status};
use crate::say;
use crate::walls::{MOST_BYTES, Place, Wall, faults, read};

/// How long after a game's end no key counts, so that a last hasty press
/// starts nothing.
const HASTY: Duration = Duration::from_millis(500);
/// How long the window says that the effects are left out.
const SAID: Duration = Duration::from_secs(7);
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
    Builder,
    Field,
}

/// What the field says while it waits for the first ball.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hint {
    /// How the ball is sent.
    Brief,
    /// The same, and what the game is about, at the first start of all.
    First,
    /// That there is help with playing, once.
    Help,
}

/// Whether frames came late since the app started, on a computer that is too
/// slow for all the game draws. It leaves out its effects from then on,
/// whatever is chosen in the preferences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Slow {
    #[default]
    No,
    /// The person is told so at this moment.
    Told,
    /// The person was told.
    Known,
}

/// A game that is to be started.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wish {
    choice: Choice,
    /// The person's own wall that it is played with.
    wall: Option<String>,
}

/// What the person asks the other window's game for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fetch {
    /// To go on with it.
    GoOn,
    /// To start another one here.
    Anew,
}

/// The window.
pub(crate) struct Rubble {
    pub(super) preferences: Shared<Preferences>,
    pub(super) book: Shared<Book>,
    pub(super) shelf: Shared<Shelf>,
    pub(super) page: Page,
    pub(super) played: Option<Played>,
    /// The builder, also while the wall in it is tried.
    pub(super) builder: Option<Part<Builder>>,
    /// The person's own wall that is chosen.
    pub(super) walls_chosen: Selection<String>,
    /// What would take the place of the game under way, while the person is
    /// asked.
    pub(super) asks: Option<Wish>,
    /// The files that came and wait for the person's own walls to be here.
    came: Vec<ReadFile>,
    /// A file that could not be opened, while the person is told.
    pub(super) trouble: Option<Trouble>,
    pub(super) hint: Hint,
    pub(super) slow: Slow,
    /// How many games in a row were lost inside a minute.
    quick: u8,
    /// How many games this window has given the loop.
    games: u64,
    /// The number of the last game whose end the book has.
    ended: u64,
    /// The number of the last game that tried a wall which is being built.
    trial: u64,
    /// The wall whose file the person chooses a place for.
    saving: Option<Arc<Wall>>,
    /// What is done here once the game came from the other window.
    fetches: Option<Fetch>,
    /// The place the journey was last scrolled to.
    place: u8,
}

impl Rubble {
    /// The window with the app's own models.
    pub(crate) fn new() -> Rubble {
        Rubble {
            preferences: Shared::of_app(),
            book: Shared::of_app(),
            shelf: Shared::of_app(),
            page: Page::Home,
            played: None,
            builder: None,
            walls_chosen: Selection::default(),
            asks: None,
            came: Vec::new(),
            trouble: None,
            hint: Hint::Brief,
            slow: Slow::No,
            quick: 0,
            games: 0,
            saving: None,
            fetches: None,
            ended: 0,
            trial: 0,
            place: 0,
        }
    }
}

/// A file as it was read: its name, and the wall in it or why there is none.
pub(crate) type ReadFile = (String, Result<Wall, Why>);

/// What can be done in the window.
#[derive(Commands)]
#[commands(
    prefix = "rubble",
    component = Rubble,
    uses(PreferencesCommand, BookCommand, ShelfCommand)
)]
pub(crate) enum AppCommand {
    /// Starts a game with the choices of the home page: the journey from the
    /// chosen level, or the chosen wall. With a game of more than a minute
    /// under way it answers that and does nothing; `replace-game` takes its
    /// place.
    #[command(bind("Ctrl+N", None))]
    NewGame(Option<Mode>),
    /// Starts the journey at its first level.
    #[command(not_scriptable)]
    FromTheStart,
    /// Starts a game in place of the one under way, which is lost.
    #[command(always_ask)]
    ReplaceGame(Option<Mode>),
    /// Starts the game the person was asked about.
    #[command(not_scriptable)]
    Replace,
    /// Does not replace the game under way.
    #[command(internal)]
    KeepIt,
    /// Pauses the game under way.
    Pause,
    /// Pauses the game, or goes on with it.
    #[command(not_scriptable, shortcut = "P")]
    TogglePause,
    /// Shows the game under way, paused. The person goes on with it.
    Resume,
    /// Shows the home page, and keeps the game under way.
    #[command(shortcut = "Escape")]
    GoHome,
    /// Goes on with the game under way.
    #[command(not_scriptable)]
    GoOn,
    /// Starts the same again after a game.
    #[command(not_scriptable)]
    PlayAgain,
    /// Starts this level or wall again from its beginning.
    #[command(not_scriptable, shortcut = "Ctrl+R")]
    StartAgain,
    /// Goes on with the next level.
    #[command(not_scriptable)]
    NextLevel,
    /// Does what the page's prominent button does.
    #[command(not_scriptable, shortcut = "Enter")]
    Onward,
    /// Chooses the level to start at.
    #[command(not_scriptable)]
    Level(u8),
    /// Starts the journey at this level.
    #[command(not_scriptable)]
    PlayLevel(u8),
    /// Chooses one of the person's own walls.
    #[command(internal)]
    ChooseWall(SelectionChange<String>),
    /// Plays one of the person's own walls.
    #[command(not_scriptable)]
    PlayWall(String),
    /// Plays the chosen wall.
    #[command(not_scriptable)]
    PlayChosen,
    /// Begins a wall in the builder.
    #[command(not_scriptable)]
    NewWall,
    /// Shows the chosen wall in the builder.
    #[command(not_scriptable, shortcut = "F2")]
    ChangeWall,
    /// Puts the chosen wall's file on the clipboard.
    #[command(not_scriptable, standard = Copy)]
    CopyFile,
    /// Makes a copy of the chosen wall, or of the one in the builder.
    #[command(not_scriptable)]
    CopyWall,
    /// Saves the chosen wall, or the one in the builder, as a file.
    #[command(not_scriptable, shortcut = "Ctrl+S")]
    SaveWall,
    /// Writes the wall to the file the person chose.
    #[command(internal)]
    SaveTo(Option<FileRef>),
    /// The file was written, or could not be and why.
    #[command(internal)]
    WasSaved(Result<(), FileError>),
    /// Takes the chosen wall out. Undo brings it back.
    #[command(not_scriptable, shortcut = "Delete")]
    TakeOut,
    /// Tries the wall in the builder at once.
    #[command(not_scriptable, shortcut = "F5")]
    TryIt,
    /// Goes back to the wall that was tried.
    #[command(not_scriptable)]
    BackToBuilding,
    /// Chooses files with walls.
    #[command(not_scriptable, shortcut = "Ctrl+O")]
    OpenWalls,
    /// Chooses files again after one that could not be opened.
    #[command(not_scriptable)]
    OpenAnother,
    /// The files that the person chose.
    #[command(internal)]
    Chosen(Option<Vec<FileRef>>),
    /// Files were dropped on the window.
    #[command(internal)]
    Dropped(DropData),
    /// The app was opened with files.
    #[command(internal)]
    Opened(Opened),
    /// The files were read.
    #[command(internal)]
    WereRead(Carried<Vec<ReadFile>>),
    /// The person has read why a file could not be opened.
    #[command(internal)]
    CloseTrouble,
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
    /// Goes on after a notice, which the person has read.
    #[command(not_scriptable)]
    Understood,
    /// Brings the game that is in another window here, and shows it.
    #[command(not_scriptable)]
    BringItHere,
    /// Starts a game here, in the window that has none.
    #[command(not_scriptable)]
    NewGameHere,
    /// The book changed.
    #[command(internal)]
    BookChanged,
    /// The person's own walls changed, or are here.
    #[command(internal)]
    ShelfChanged,
    /// Something happened to the computer or the session.
    #[command(internal)]
    HappenedAround(SystemEvent),
    /// The pointer is held no longer, by the person's own doing.
    #[command(internal)]
    Hold(bool),
    /// The ring has closed, and the ball flies on.
    #[command(internal)]
    Moves,
    /// The end has been seen for long enough that a key is meant for what
    /// comes next.
    #[command(internal)]
    EndSeen,
    /// Frames came late for a while, as the loop has them.
    #[command(internal)]
    FramesLate,
    /// What was said about that was there for long enough.
    #[command(internal)]
    LateSaid,
    /// What counts in the game of this number, as the loop has it.
    #[command(internal)]
    Counts {
        /// The number the loop got it by.
        number: u64,
        /// The game as it is seen.
        seen: Arc<Seen>,
        /// How many bricks came loose since the last time.
        loose: Option<u32>,
    },
    /// The game of this number, as the loop has it.
    #[command(internal)]
    Stands {
        /// The number the loop got it by.
        number: u64,
        /// The game.
        game: Arc<Game>,
    },
}

impl Component for Rubble {
    type Command = AppCommand;

    fn declare(d: &mut Declare<Rubble>) {
        d.queries();
    }

    fn subscriptions(&self) -> Subscriptions<AppCommand> {
        let just_ended = self.played.as_ref().is_some_and(|played| played.just_ended);
        subscriptions![
            changes(&self.book, AppCommand::BookChanged),
            changes(&self.shelf, AppCommand::ShelfChanged),
            system::events(AppCommand::HappenedAround),
            just_ended.then(|| after(HASTY, |_| AppCommand::EndSeen)),
            (self.slow == Slow::Told).then(|| after(SAID, |_| AppCommand::LateSaid)),
        ]
    }

    fn view(&self) -> Element<AppCommand> {
        let elsewhere = self.book.get().is_elsewhere();
        let page = match (elsewhere, self.page, &self.builder) {
            (Some(asked), ..) => cover::elsewhere(asked),
            (None, Page::Builder, Some(builder)) => {
                part(builder, |window: &mut Rubble| window.builder.as_mut()).into_element()
            }
            (None, Page::Home | Page::Builder, _) => home::page(self),
            (None, Page::Field, _) => cover::field(self),
        };
        // In the field the notice stands where a waiting game has its hint.
        let notice = self.book.get().notice().filter(|_| self.page != Page::Field).map(cover::told);
        let question = self.asks.as_ref().map(|_| self.question());
        page.overlay(notice, Anchor::Bottom)
            .drop(&[DataKind::Files], AppCommand::Dropped)
            .drop_unmarked()
            .model(&self.preferences)
            .model(&self.book)
            .model(&self.shelf)
            .dialog(question.or_else(|| self.trouble.as_ref().map(walls_page::trouble)))
    }

    fn command_state(&self, command: &AppCommand) -> CommandState {
        let shows = self.played.as_ref().filter(|_| self.page == Page::Field);
        let is_on = shows.is_some_and(Played::is_on);
        let is_here = self.book.get().is_elsewhere().is_none();
        let (can, reason) = match command {
            AppCommand::NewGame(_)
            | AppCommand::FromTheStart
            | AppCommand::ReplaceGame(_)
            | AppCommand::Resume
            | AppCommand::PlayLevel(_)
            | AppCommand::PlayWall(_)
            | AppCommand::PlayChosen
            | AppCommand::NewWall
            | AppCommand::ChangeWall
            | AppCommand::CopyWall
            | AppCommand::TakeOut
                if !is_here =>
            {
                (false, t!("elsewhere"))
            }
            AppCommand::Pause => {
                (shows.is_some_and(|played| !played.is_covered()), t!("nothing-to-pause"))
            }
            AppCommand::TogglePause => (is_on, t!("nothing-to-pause")),
            AppCommand::StartAgain => (shows.is_some(), t!("no-game")),
            AppCommand::GoOn | AppCommand::Resume => {
                let waits = shows.is_some_and(|played| !played.is_over());
                (waits || self.book.get().under_way().is_some(), t!("no-game"))
            }
            AppCommand::Understood => (self.book.get().notice().is_some(), t!("no-notice")),
            AppCommand::GoHome => (self.page != Page::Home, t!("is-home")),
            AppCommand::Level(level) | AppCommand::PlayLevel(level) => {
                (*level <= self.book.get().results.reached, t!("level-not-reached"))
            }
            AppCommand::NewWall => (!self.shelf.get().is_full(), self.is_full()),
            AppCommand::TryIt => {
                let builder = self.builder.as_ref().filter(|_| self.page == Page::Builder);
                match builder {
                    Some(builder) => (builder.is_playable(), t!("wall-is-faulty")),
                    None => (false, t!("no-wall-chosen")),
                }
            }
            AppCommand::CopyWall if self.shelf.get().is_full() => (false, self.is_full()),
            AppCommand::CopyWall | AppCommand::SaveWall => {
                (self.wall_at_hand().is_some(), t!("no-wall-chosen"))
            }
            AppCommand::PlayChosen
            | AppCommand::ChangeWall
            | AppCommand::CopyFile
            | AppCommand::TakeOut => {
                let has = self.page == Page::Home && self.walls_chosen.first().is_some();
                (has && self.shows_walls(), t!("no-wall-chosen"))
            }
            _ => return CommandState::available(),
        };
        if can { CommandState::available() } else { CommandState::unavailable(reason) }
    }

    fn run(&mut self, command: AppCommand, cx: &mut Cx<Rubble>) {
        match command {
            AppCommand::NewGame(way) => {
                if let Some(wish) = self.wish(way, cx) {
                    self.ask_or_start(wish, cx);
                }
            }
            AppCommand::FromTheStart => {
                cx.send(&self.preferences, PreferencesCommand::Level(1));
                let speed = self.preferences.get().speed;
                let wish = Wish { choice: Choice::Journey { level: 1, speed }, wall: None };
                self.ask_or_start(wish, cx);
            }
            AppCommand::ReplaceGame(way) => {
                if let Some(wish) = self.wish(way, cx) {
                    self.start(wish, cx);
                }
            }
            AppCommand::Replace => {
                if let Some(wish) = self.asks.take() {
                    self.start(wish, cx);
                }
            }
            AppCommand::Pause => self.pause(),
            AppCommand::TogglePause => {
                if self.played.as_ref().is_some_and(|played| played.paused) {
                    self.go_on(cx);
                } else {
                    self.pause();
                }
            }
            AppCommand::Resume => {
                self.fetch(cx);
                self.pause();
            }
            AppCommand::GoHome => self.leave(cx),
            AppCommand::GoOn | AppCommand::NextLevel | AppCommand::KeepIt => self.go_on(cx),
            AppCommand::PlayAgain => self.play_again(cx),
            AppCommand::StartAgain => self.start_again(cx),
            AppCommand::Onward => self.onward(cx),
            AppCommand::Level(level) => {
                cx.send(&self.preferences, PreferencesCommand::Level(level));
            }
            AppCommand::PlayLevel(level) => {
                let choice = Choice::Journey { level, speed: self.preferences.get().speed };
                self.ask_or_start(Wish { choice, wall: None }, cx);
            }
            AppCommand::ChooseWall(change) => self.walls_chosen.apply(change),
            AppCommand::PlayWall(_) | AppCommand::PlayChosen => {
                if let AppCommand::PlayWall(id) = command {
                    self.walls_chosen.select(id);
                }
                if let Some(wish) = self.wish(Some(Mode::Walls), cx) {
                    self.ask_or_start(wish, cx);
                }
            }
            AppCommand::BookChanged => {
                self.follow(cx);
                self.take_files(cx);
            }
            AppCommand::ShelfChanged => self.take_files(cx),
            AppCommand::HappenedAround(event) => {
                if matches!(event, SystemEvent::Left | SystemEvent::Sleep) {
                    self.pause();
                }
            }
            AppCommand::Hold(held) => {
                if !held {
                    self.pause();
                }
            }
            AppCommand::Moves => {
                // A pause may have come while the ring closed for good.
                if let Some(played) = self.played.as_mut().filter(|played| !played.paused) {
                    played.moves = true;
                }
            }
            AppCommand::EndSeen => {
                if let Some(played) = &mut self.played {
                    played.just_ended = false;
                }
            }
            AppCommand::FramesLate if self.slow == Slow::No => {
                self.slow = Slow::Told;
                cx.announce(t!("slow"));
            }
            AppCommand::FramesLate | AppCommand::LateSaid => self.slow = Slow::Known,
            AppCommand::Counts { number, seen, loose } => self.counts(number, seen, loose, cx),
            AppCommand::Stands { number, game } => self.stands(number, game, cx),
            command => self.run_beside(command, cx),
        }
    }
}

impl Rubble {
    /// Does what has to do with walls, files and other windows, and not with
    /// a game.
    fn run_beside(&mut self, command: AppCommand, cx: &mut Cx<Rubble>) {
        match command {
            AppCommand::NewWall => {
                let name = cx.words(&t!("first-name"));
                if let Some(wall) = Wall::new(&name, Place::Quarry) {
                    self.build(None, wall, cx);
                }
            }
            AppCommand::ChangeWall => {
                let id = self.walls_chosen.first().cloned();
                let wall = id.as_ref().and_then(|id| self.shelf.get().get(id).cloned());
                if let Some(wall) = wall {
                    self.build(id, Wall::clone(&wall), cx);
                }
            }
            AppCommand::CopyFile => {
                cx.copy(ClipboardData::files(self.files_of(&self.walls_chosen.keys())))
            }
            AppCommand::CopyWall => self.copy(cx),
            AppCommand::SaveWall => {
                self.saving = self.wall_at_hand();
                if let Some(wall) = &self.saving {
                    let name = format!("{}.{ENDING}", wall.name().replace('/', "-"));
                    cx.save_file(FileRequest::save(name).kinds([WALL]), AppCommand::SaveTo);
                }
            }
            AppCommand::SaveTo(file) => {
                if let (Some(wall), Some(file)) = (self.saving.take(), file) {
                    // The app ends after such a task, also right after this.
                    let key = file.clone();
                    let write = move || file.write_blocking(wall.text().as_bytes());
                    cx.spawn_blocking(write, AppCommand::WasSaved).latest(key);
                }
            }
            AppCommand::WasSaved(how) => {
                cx.show_note(match how {
                    Ok(()) => t!("wall-saved"),
                    Err(why) => t!("wall-not-saved", why = why.reason()),
                });
            }
            AppCommand::TakeOut => self.take_out(cx),
            AppCommand::TryIt => self.try_it(cx),
            AppCommand::BackToBuilding => self.leave(cx),
            AppCommand::OpenWalls | AppCommand::OpenAnother => {
                self.trouble = None;
                let request = FileRequest::open().kinds([WALL]).multiple();
                cx.choose_file(request, AppCommand::Chosen);
            }
            AppCommand::Chosen(files) => self.read(files.unwrap_or_default(), cx),
            AppCommand::Dropped(data) => self.read(data.files().unwrap_or_default(), cx),
            AppCommand::Opened(opened) => self.read(opened.files().to_vec(), cx),
            AppCommand::WereRead(files) => {
                self.came.extend(files.into_inner());
                if self.book.get().is_elsewhere().is_some() {
                    cx.show_note(t!("files-wait"));
                }
                self.take_files(cx);
            }
            AppCommand::CloseTrouble => self.trouble = None,
            command => self.show(command, cx),
        }
    }

    /// Does what shows another window or answers a plate.
    fn show(&mut self, command: AppCommand, cx: &mut Cx<Rubble>) {
        match command {
            AppCommand::ShowStatistics => {
                self.pause();
                let speed = self.preferences.get().speed;
                let window = Window::new(Statistics::of(Kind::All, speed)).size(760.0, 520.0);
                cx.open_window(window.min_size(300.0, 300.0).owned().unique(()));
            }
            AppCommand::HowToPlay => {
                self.pause();
                let window = Window::new(Guide).size(420.0, 480.0).min_size(300.0, 300.0);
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
                cx.focus("field");
            }
            AppCommand::BringItHere | AppCommand::NewGameHere => {
                let anew = matches!(command, AppCommand::NewGameHere);
                self.bring_it_here(if anew { Fetch::Anew } else { Fetch::GoOn }, cx);
            }
            AppCommand::Understood => {
                cx.send(&self.book, BookCommand::Dismiss);
                cx.focus(if self.page == Page::Field { "field" } else { "onward" });
            }
            _ => {}
        }
    }

    /// Asks about a game of `choice`.
    #[cfg(test)]
    pub(super) fn asks_about(&mut self, choice: Choice) {
        self.asks = Some(Wish { choice, wall: None });
    }

    /// The level that is chosen, which is one that was reached.
    pub(super) fn level(&self) -> u8 {
        self.preferences.get().level.min(self.book.get().results.reached)
    }

    /// Whether something waits for the person's answer.
    pub(super) fn is_asked_something(&self) -> bool {
        self.asks.is_some() || self.trouble.is_some()
    }

    fn shows_walls(&self) -> bool {
        self.preferences.get().mode == Mode::Walls
    }

    fn is_full(&self) -> Text {
        t!("shelf-full", most = crate::kept::shelf::MOST)
    }

    /// The wall in the builder, or else the chosen one.
    fn wall_at_hand(&self) -> Option<Arc<Wall>> {
        match &self.builder {
            Some(builder) => Some(Arc::new(builder.draft.wall().clone())),
            None if self.shows_walls() && self.page == Page::Home => {
                self.shelf.get().get(self.walls_chosen.first()?).cloned()
            }
            None => None,
        }
    }
}

/// How the window stands, as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct Standing {
    /// The page that shows: "home", "builder" or "field".
    pub(crate) page: String,
    /// The game under way or just over, such as "The journey · Normal".
    pub(crate) game: Option<String>,
    /// The wall that is played, such as "Level 8 · Keystone".
    pub(crate) wall: Option<String>,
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
impl Rubble {
    /// Which page shows, and how the game under way stands.
    fn status(&self) -> Standing {
        let book = self.book.get();
        let (choice, seen) = match (&self.played, book.under_way()) {
            (Some(played), _) => {
                (Some(played.kept.game.choice().clone()), Some(Arc::clone(&played.seen)))
            }
            (None, Some(kept)) => {
                (Some(kept.game.choice().clone()), Some(Arc::new(kept.game.seen())))
            }
            (None, None) => (None, None),
        };
        let moves = self.played.as_ref().is_some_and(|played| played.moves);
        let says = seen.iter().flat_map(|seen| say::status(seen));
        Standing {
            page: match self.page {
                Page::Home => "home",
                Page::Builder => "builder",
                Page::Field => "field",
            }
            .to_owned(),
            game: choice.map(|choice| words::said(&words::choice(&choice))),
            wall: seen.as_ref().map(|seen| words::said(&words::title(seen))),
            score: seen.as_ref().map_or(0, |seen| seen.score),
            paused: !moves,
            helped: seen.as_ref().is_some_and(|seen| seen.helped),
            says: says.map(|text| words::said(&text)).collect(),
        }
    }
}
