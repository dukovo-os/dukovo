// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window's component, and what each command does.

use std::sync::Arc;

use dukui::prelude::*;
use dukui::{Origin, SystemEvent};

use super::book::{Book, BookCommand};
use super::guide::Guide;
use super::settings::Section;
use super::statistics::Statistics;
use super::{cover, home, words};
use crate::preferences::{Preferences, PreferencesCommand};
use crate::rules::{Choice, Ending, Game, Status};
use crate::stages;
use crate::world::Counts;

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
    Field,
}

/// What a new game says beside its stage's card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hint {
    Nothing,
    /// What to press, at the first start of all.
    First,
    /// That there is help with playing, once. The game waits for the answer.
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

/// Where a game begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub(crate) enum Start {
    /// At the stage after the last boss beaten, or at the first one.
    LastBoss,
    /// At the first stage.
    FirstStar,
    /// The stages again, harder each round, once the last one was cleared.
    Endless,
}

/// The game in the field.
#[derive(Clone, Debug)]
pub(super) struct Played {
    /// Another number is another game.
    pub(super) number: u64,
    pub(super) game: Arc<Game>,
    /// What the loop last told of it.
    pub(super) counts: Counts,
    pub(super) paused: bool,
    /// How often the button on the strip sent the Zap.
    pub(super) zaps: u32,
    /// Whether it ended only now, so that a press was meant for the ship.
    just_ended: bool,
}

impl Played {
    /// The game of `number` as it is before the loop has it.
    pub(super) fn new(number: u64, game: Arc<Game>) -> Played {
        Played {
            number,
            counts: Counts::of(&game.seen(), false, None),
            game,
            paused: false,
            zaps: 0,
            just_ended: false,
        }
    }

    /// Whether the game is over for good.
    pub(super) fn is_over(&self) -> bool {
        matches!(self.counts.status, Status::Over(_))
    }
}

/// The window.
pub(crate) struct Zappers {
    pub(super) preferences: Shared<Preferences>,
    pub(super) book: Shared<Book>,
    pub(super) page: Page,
    pub(super) played: Option<Played>,
    /// What would take the place of the game under way, while the person is
    /// asked.
    pub(super) asks: Option<Choice>,
    pub(super) hint: Hint,
    pub(super) slow: Slow,
    /// How many games in a row were lost inside a minute.
    quick: u8,
    /// How many games this window has given the loop.
    games: u64,
    /// The last stage that was told to the book as cleared: the game's
    /// number, the round and the stage.
    noted: Option<(u64, u32, u8)>,
    /// The figure on the home page's sky that is chosen; none for where the
    /// game goes on.
    pub(super) chosen: Option<u8>,
    /// Whether the game goes on once it is here.
    wish: bool,
}

impl Zappers {
    /// The window with the app's own models.
    pub(crate) fn new() -> Zappers {
        Zappers {
            preferences: Shared::of_app(),
            book: Shared::of_app(),
            page: Page::Home,
            played: None,
            asks: None,
            hint: Hint::Nothing,
            slow: Slow::No,
            quick: 0,
            games: 0,
            noted: None,
            chosen: None,
            wish: false,
        }
    }
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "zappers", component = Zappers, uses(PreferencesCommand, BookCommand))]
pub(crate) enum AppCommand {
    /// Starts a game at the place that is named, or else after the last boss
    /// beaten, with the speed of the home page. With a game of more than a
    /// minute under way it answers that and does nothing; `replace-game`
    /// takes its place.
    #[command(bind("Ctrl+N", None))]
    NewGame(Option<Start>),
    /// Starts a game in place of the one under way, which is lost.
    #[command(always_ask)]
    ReplaceGame(Option<Start>),
    /// Starts the game the person was asked about.
    #[command(not_scriptable)]
    Replace,
    /// Plays one stage by itself, one that was reached, or asks as
    /// [`AppCommand::NewGame`] does.
    #[command(range = 1..=20)]
    PlayStage(u8),
    /// Starts a game at the stage after the last boss beaten.
    #[command(not_scriptable)]
    StartAt {
        /// The stage's number.
        stage: u8,
    },
    /// Starts a game at the first stage.
    #[command(not_scriptable)]
    StartFromTheFirst,
    /// Starts Endless.
    #[command(not_scriptable)]
    PlayEndless,
    /// Pauses the game under way.
    Pause,
    /// Pauses the game, or goes on with it, by the key the person chose to
    /// pause with.
    #[command(not_scriptable)]
    PauseOrGoOn,
    /// Shows the game under way, paused. The person goes on with it.
    Resume,
    /// Shows the home page, and keeps the game under way.
    GoHome,
    /// Pauses the game, and from a pause shows the home page.
    #[command(not_scriptable, shortcut = "Escape")]
    Back,
    /// Goes on with the game under way.
    #[command(not_scriptable)]
    GoOn,
    /// Goes on with the game under way, which is in this stage.
    #[command(not_scriptable)]
    GoOnIn {
        /// The stage's number.
        stage: u8,
    },
    /// Plays again after a game: from the last boss beaten, or the same
    /// stage.
    #[command(not_scriptable)]
    PlayAgain,
    /// Starts the game or the stage in the field again from its beginning.
    #[command(not_scriptable, shortcut = "Ctrl+R")]
    StartAgain,
    /// Does what the page's prominent button does.
    #[command(not_scriptable, shortcut = "Enter")]
    Onward,
    /// Does not replace the game under way.
    #[command(internal)]
    KeepIt,
    /// Chooses the figure of this stage in the sky.
    #[command(internal)]
    Choose(u8),
    /// Chooses the next figure along the way, or the one before.
    #[command(internal)]
    Walk {
        /// How many figures on, back when it is less than 0.
        by: i8,
    },
    /// Shows the best scores, the sky and what is counted of all games.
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
    /// Sends the Zap.
    #[command(not_scriptable)]
    Zap,
    /// Brings the game that is in another window here, and shows it.
    #[command(not_scriptable)]
    BringItHere,
    /// Goes on after a notice, which the person has read.
    #[command(not_scriptable)]
    Understood,
    /// The book changed.
    #[command(internal)]
    BookChanged,
    /// The computer or the person goes away from the game.
    #[command(internal)]
    Away(SystemEvent),
    /// Whether the pointer is held for the field. The person takes it back
    /// with Escape.
    #[command(internal)]
    PointerHeld(bool),
    /// The end has been seen for long enough that a press is meant for what
    /// comes next.
    #[command(internal)]
    EndSeen,
    /// Frames came late for a while, as the loop has them.
    #[command(internal)]
    FramesLate,
    /// What was said about that was there for long enough.
    #[command(internal)]
    LateSaid,
    /// What stands on the strip and beside the field of the game of this
    /// number.
    #[command(internal)]
    Counts(u64, Counts),
    /// The game of this number, as the loop has it.
    #[command(internal)]
    Stands {
        /// The number the loop got it by.
        number: u64,
        /// The game.
        game: Arc<Game>,
    },
}

impl Component for Zappers {
    type Command = AppCommand;

    fn declare(d: &mut Declare<Zappers>) {
        d.queries();
    }

    fn subscriptions(&self) -> Subscriptions<AppCommand> {
        let just_ended = self.played.as_ref().is_some_and(|played| played.just_ended);
        subscriptions![
            changes(&self.book, AppCommand::BookChanged),
            just_ended.then(|| after(HASTY, |_| AppCommand::EndSeen)),
            (self.slow == Slow::Told).then(|| after(SAID, |_| AppCommand::LateSaid)),
            self.is_going().then(|| system::events(AppCommand::Away)),
        ]
    }

    fn view(&self) -> Element<AppCommand> {
        let elsewhere = self.book.get().elsewhere();
        let page = match (elsewhere, self.page) {
            (Some(asked), _) => cover::elsewhere(asked),
            (None, Page::Home) => home::page(self),
            (None, Page::Field) => cover::field(self),
        };
        let notice = self.book.get().notice().filter(|_| !self.is_going()).map(cover::told);
        page.overlay(notice, Anchor::Bottom)
            .model(&self.preferences)
            .model(&self.book)
            .dialog(self.asks.map(|_| self.question()))
    }

    fn command_state(&self, command: &AppCommand) -> CommandState {
        let shows = self.played.as_ref().filter(|_| self.page == Page::Field);
        let is_elsewhere = self.book.get().elsewhere().is_some();
        let (can, reason) = match command {
            // It would take the place of the one that may come from there.
            AppCommand::NewGame(_)
            | AppCommand::ReplaceGame(_)
            | AppCommand::PlayStage(_)
            | AppCommand::StartAt { .. }
            | AppCommand::StartFromTheFirst
            | AppCommand::PlayEndless
                if is_elsewhere =>
            {
                (false, t!("elsewhere"))
            }
            AppCommand::Pause | AppCommand::Zap => (self.is_going(), t!("nothing-to-pause")),
            AppCommand::PauseOrGoOn => {
                (shows.is_some_and(|played| !played.is_over()), t!("nothing-to-pause"))
            }
            AppCommand::StartAgain => (shows.is_some(), t!("no-game")),
            AppCommand::GoOn | AppCommand::Resume => {
                let waits = shows.is_some_and(|played| !played.is_over());
                (waits || self.book.get().under_way().is_some(), t!("no-game"))
            }
            AppCommand::Understood => (self.book.get().notice().is_some(), t!("no-notice")),
            AppCommand::GoHome => (self.page != Page::Home, t!("is-home")),
            AppCommand::PlayStage(stage) => {
                (*stage <= self.book.get().results.reached, t!("figure-not-reached"))
            }
            AppCommand::PlayEndless
            | AppCommand::NewGame(Some(Start::Endless))
            | AppCommand::ReplaceGame(Some(Start::Endless)) => {
                (self.book.get().results.has_endless(), t!("endless-after"))
            }
            _ => return CommandState::available(),
        };
        if can { CommandState::available() } else { CommandState::unavailable(reason) }
    }

    fn run(&mut self, command: AppCommand, cx: &mut Cx<Zappers>) {
        match command {
            AppCommand::NewGame(start) => self.ask_or_start(self.choice(start), cx),
            AppCommand::ReplaceGame(start) => self.start(self.choice(start), cx),
            AppCommand::Replace => {
                if let Some(choice) = self.asks.take() {
                    self.start(choice, cx);
                }
            }
            AppCommand::PlayStage(stage) => self.play_stage(stage, cx),
            AppCommand::StartAt { .. } => self.new_game(Start::LastBoss, cx),
            AppCommand::StartFromTheFirst => self.new_game(Start::FirstStar, cx),
            AppCommand::PlayEndless => self.new_game(Start::Endless, cx),
            AppCommand::Pause => self.pause(),
            AppCommand::PauseOrGoOn if self.is_going() => self.pause(),
            AppCommand::PauseOrGoOn => self.go_on(cx),
            AppCommand::Resume => {
                self.fetch();
                self.pause();
            }
            AppCommand::Back if self.is_going() => self.pause(),
            AppCommand::Back | AppCommand::GoHome => self.go_home(cx),
            AppCommand::GoOn | AppCommand::GoOnIn { .. } | AppCommand::KeepIt => self.go_on(cx),
            AppCommand::PlayAgain => self.play_again(cx),
            AppCommand::StartAgain => {
                if let Some(played) = &self.played {
                    self.ask_or_start(played.game.choice(), cx);
                }
            }
            AppCommand::Onward => self.onward(cx),
            AppCommand::Choose(stage) => {
                self.chosen = Some(stage.clamp(1, stages::COUNT));
            }
            AppCommand::Walk { by } => self.walk(by, cx),
            AppCommand::ShowStatistics => {
                let speed = self.preferences.get().speed;
                let window = Window::new(Statistics::new(speed)).size(760.0, 520.0);
                cx.open_window(window.min_size(300.0, 300.0).owned().unique(()));
            }
            AppCommand::HowToPlay => {
                self.pause();
                let window = Window::new(Guide).size(460.0, 400.0).min_size(300.0, 300.0);
                cx.open_window(window.owned().unique(()));
            }
            AppCommand::ShowPreferences => {
                self.pause();
                cx.open_window(super::preferences_window(Section::Playing).unique(()));
            }
            AppCommand::ShowHelp => {
                self.hint = Hint::Nothing;
                self.pause();
                cx.open_window(super::preferences_window(Section::Help).unique(()));
            }
            AppCommand::NoHelp => {
                self.hint = Hint::Nothing;
                cx.focus("field");
            }
            AppCommand::Zap => {
                if let Some(played) = &mut self.played {
                    played.zaps = played.zaps.wrapping_add(1);
                }
                cx.focus("field");
            }
            AppCommand::BringItHere => self.bring_it_here(cx),
            AppCommand::Understood => {
                cx.send(&self.book, BookCommand::Dismiss);
                cx.focus("onward");
            }
            AppCommand::BookChanged => self.follow(cx),
            AppCommand::Away(event) => {
                if matches!(event, SystemEvent::Sleep | SystemEvent::Left) {
                    self.pause();
                }
            }
            AppCommand::PointerHeld(held) => {
                if !held {
                    self.pause();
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
            AppCommand::Counts(number, counts) => self.counts(number, counts, cx),
            AppCommand::Stands { number, game } => self.stands(number, game, cx),
        }
    }
}

impl Zappers {
    /// Whether the game in the field goes on, with nothing over it that asks
    /// for an answer.
    pub(super) fn is_going(&self) -> bool {
        let goes = |played: &Played| !played.paused && !played.is_over();
        self.page == Page::Field
            && self.played.as_ref().is_some_and(goes)
            && self.hint != Hint::Help
            && self.asks.is_none()
    }

    /// The game that begins at `start`, or else after the last boss beaten.
    fn choice(&self, start: Option<Start>) -> Choice {
        let speed = self.preferences.get().speed;
        match start.unwrap_or(Start::LastBoss) {
            Start::LastBoss => {
                Choice::Stages { from: self.book.get().results.goes_on_from(), speed }
            }
            Start::FirstStar => Choice::Stages { from: 1, speed },
            Start::Endless => Choice::Endless { speed },
        }
    }

    fn new_game(&mut self, start: Start, cx: &mut Cx<Zappers>) {
        self.ask_or_start(self.choice(Some(start)), cx);
    }

    /// Plays one stage by itself.
    fn play_stage(&mut self, stage: u8, cx: &mut Cx<Zappers>) {
        let speed = self.preferences.get().speed;
        self.ask_or_start(Choice::One { stage, speed }, cx);
    }

    fn bring_it_here(&mut self, cx: &mut Cx<Zappers>) {
        self.wish = true;
        cx.send(&self.book, BookCommand::BringItHere);
    }

    /// The game under way: the one in the field unless it is over, or the
    /// one in the book.
    fn under_way(&self) -> Option<Arc<Game>> {
        match self.played.as_ref().filter(|played| !played.is_over()) {
            Some(played) => Some(Arc::clone(&played.game)),
            None => self.book.get().under_way().cloned(),
        }
    }

    /// Starts a game of `choice`, unless that would lose more than a minute
    /// of play: then the person is asked, and a client told.
    fn ask_or_start(&mut self, choice: Choice, cx: &mut Cx<Zappers>) {
        let is_short = |game: Arc<Game>| game.seen().played_ms <= ASKS_AFTER_MS;
        if self.under_way().is_none_or(is_short) {
            self.start(choice, cx);
        } else if by_client(cx) {
            cx.fail(t!("game-under-way"));
        } else {
            self.pause();
            self.asks = Some(choice);
        }
    }

    /// Starts a game of `choice` in the field.
    fn start(&mut self, choice: Choice, cx: &mut Cx<Zappers>) {
        let help = self.preferences.get().help;
        match Game::new(choice, help, cx.random()) {
            Ok(game) => {
                self.hint = self.hint(cx);
                cx.send(&self.book, BookCommand::Forget);
                self.put_on_table(Arc::new(game), cx);
                // Nobody may be at the keys when a client starts a game.
                if by_client(cx) {
                    self.pause();
                }
            }
            Err(error) => cx.fail(Text::data(&error.to_string())),
        }
    }

    /// What a new game says: at the first of all what to press, and once,
    /// after some quick losses, that there is help.
    fn hint(&self, cx: &mut Cx<Zappers>) -> Hint {
        let preferences = self.preferences.get();
        if self.games == 0 && self.book.get().results.last.is_empty() {
            Hint::First
        } else if self.quick >= QUICK_ONES && !preferences.help_was_offered {
            cx.send(&self.preferences, PreferencesCommand::HelpWasOffered);
            Hint::Help
        } else {
            Hint::Nothing
        }
    }

    /// Gives the loop `game`.
    fn put_on_table(&mut self, game: Arc<Game>, cx: &mut Cx<Zappers>) {
        self.table(game);
        self.asks = None;
        cx.focus(if self.hint == Hint::Help { "onward" } else { "field" });
    }

    /// Has `game` in the field.
    fn table(&mut self, game: Arc<Game>) {
        self.games += 1;
        let played = Played::new(self.games, game);
        // What was cleared before the game was kept stands in the sky.
        let counts = &played.counts;
        self.noted = counts.brought.map(|_| (self.games, counts.round, counts.stage));
        self.played = Some(played);
        self.page = Page::Field;
    }

    /// Has the game under way in the field, if there is one.
    fn fetch(&mut self) {
        let under_way = self.book.get().under_way().cloned();
        if let (None, Some(game)) = (&self.played, under_way) {
            self.table(game);
        }
    }

    fn pause(&mut self) {
        let is_going = self.is_going();
        if let Some(played) = self.played.as_mut().filter(|_| is_going) {
            played.paused = true;
        }
    }

    /// Goes on with the game under way, where it was.
    fn go_on(&mut self, cx: &mut Cx<Zappers>) {
        self.asks = None;
        self.fetch();
        if let Some(played) = self.played.as_mut().filter(|played| !played.is_over()) {
            played.paused = false;
            cx.focus("field");
        }
    }

    /// Shows the home page. The loop gives its game back as its view goes.
    fn go_home(&mut self, cx: &mut Cx<Zappers>) {
        if let Some(played) = self.played.take().filter(|played| !played.is_over()) {
            cx.send(&self.book, BookCommand::Keep(played.game));
        }
        (self.page, self.chosen, self.hint) = (Page::Home, None, Hint::Nothing);
        cx.focus("onward");
    }

    fn play_again(&mut self, cx: &mut Cx<Zappers>) {
        let Some(played) = self.played.as_ref().filter(|played| !played.just_ended) else {
            return;
        };
        let choice = self.again(played.game.choice());
        self.start(choice, cx);
    }

    /// What plays again after a game of `choice`: a game of all stages goes
    /// on from the last boss beaten, unless it began at the first star and no
    /// boss was beaten since.
    pub(super) fn again(&self, choice: Choice) -> Choice {
        match choice {
            Choice::Stages { speed, .. } => {
                Choice::Stages { from: self.book.get().results.goes_on_from(), speed }
            }
            choice => choice,
        }
    }

    /// What the page's prominent button does.
    fn onward(&mut self, cx: &mut Cx<Zappers>) {
        let elsewhere = self.book.get().elsewhere();
        if let Some(asked) = elsewhere {
            if !asked {
                self.bring_it_here(cx);
            }
            return;
        }
        match (self.page, &self.played) {
            (Page::Home, _) => match self.chosen {
                Some(stage) => self.play_stage(stage, cx),
                None if self.book.get().under_way().is_some() => self.go_on(cx),
                None => self.new_game(Start::LastBoss, cx),
            },
            (Page::Field, Some(played)) if played.is_over() => self.play_again(cx),
            (Page::Field, Some(played)) if played.paused => self.go_on(cx),
            (Page::Field, _) => {}
        }
    }

    /// Chooses the figure `by` further along the way, no further than was
    /// reached, and says how it stands.
    fn walk(&mut self, by: i8, cx: &mut Cx<Zappers>) {
        let book = self.book.get();
        let results = &book.results;
        let under_way = book.under_way().map(|game| game.seen().stage);
        let from = self.chosen.unwrap_or(home::current(results, under_way));
        let to = from.saturating_add_signed(by).clamp(1, results.reached);
        self.chosen = Some(to);
        let state = words::figure_about(to, results);
        cx.announce(t!("figure-said", stage = words::stage(to), state = state));
    }

    /// Does what a change of the book asks for: gives the game back to
    /// another window that wants it, and goes on once it came from there.
    fn follow(&mut self, cx: &mut Cx<Zappers>) {
        // Emptied statistics hold no figure that was reached before.
        let reached = self.book.get().results.reached;
        self.chosen = self.chosen.filter(|stage| *stage <= reached);
        if self.book.get().is_asked() {
            // The loop has the newest of a game that moves, and gives it as
            // it pauses.
            if self.played.as_ref().is_some_and(|played| played.counts.goes) {
                self.pause();
            } else {
                cx.send(&self.book, BookCommand::LetGo);
            }
        } else if let Some(asked) = self.book.get().elsewhere() {
            (self.played, self.asks, self.page) = (None, None, Page::Home);
            // While the other window is asked there is nothing to press.
            if !asked {
                cx.focus("onward");
            }
        } else if std::mem::take(&mut self.wish) {
            self.fetch();
            self.pause();
        } else if self.is_first_start() {
            self.start(self.choice(None), cx);
        }
    }

    /// Whether a game is to show that waits for the first shot: at the first
    /// start of all, before anything was done in the window.
    fn is_first_start(&self) -> bool {
        self.book.get().is_new() && self.games == 0 && self.page == Page::Home
    }

    /// Takes what stands on the strip and beside the field, and tells a
    /// screen reader what of it matters.
    fn counts(&mut self, number: u64, counts: Counts, cx: &mut Cx<Zappers>) {
        let Some(played) = self.played.as_mut().filter(|played| played.number == number) else {
            return;
        };
        let before = std::mem::replace(&mut played.counts, counts);
        let now = &played.counts;
        if (now.round, now.stage) != (before.round, before.stage) {
            cx.announce(words::stage_in(now.stage, now.round));
        }
        if now.ships < before.ships {
            cx.announce(t!("say-ship-lost", left = now.ships));
        }
        if now.zap == now.zap_full && before.zap < before.zap_full {
            cx.announce(t!("say-zap-ready"));
        }
        if now.score > 0 && self.hint == Hint::First {
            self.hint = Hint::Nothing;
        }
    }

    /// Takes the game of `number` as the loop has it.
    fn stands(&mut self, number: u64, game: Arc<Game>, cx: &mut Cx<Zappers>) {
        // The view may have gone meanwhile, and another game may have taken
        // the place of this one.
        if number != self.games {
            return;
        }
        let seen = game.seen();
        let is_over = matches!(seen.status, Status::Over(_));
        let stage = (number, seen.round, seen.stage);
        if let Some(brought) = seen.brought.filter(|_| self.noted != Some(stage)) {
            self.noted = Some(stage);
            cx.announce(words::joins(seen.stage, brought.none_lost > 0 && !seen.helped));
            cx.send(&self.book, BookCommand::Cleared(Arc::clone(&game)));
        }
        if let Some(played) = self.played.as_mut() {
            played.game = Arc::clone(&game);
            if is_over {
                played.counts = Counts::of(&seen, false, Some(&played.counts));
                played.just_ended = true;
                cx.focus("onward");
            }
        }
        if let Status::Over(ending) = seen.status {
            let lost = ending == Ending::Lost;
            let quick = lost && seen.played_ms < ASKS_AFTER_MS && !seen.helped;
            self.quick = if quick { self.quick.saturating_add(1) } else { 0 };
            // A stage alone that was cleared has just joined the sky.
            cx.announce(if lost {
                t!("say-over", points = seen.score)
            } else {
                t!("say-points", points = seen.score)
            });
            cx.send(&self.book, BookCommand::Ended(game));
        } else {
            cx.send(&self.book, BookCommand::Keep(game));
        }
        if self.book.get().is_asked() {
            cx.send(&self.book, BookCommand::LetGo);
        }
    }

    /// Asks whether a new game may take the place of the one under way.
    fn question(&self) -> Dialog<AppCommand> {
        let seen = self.under_way().map(|game| game.seen());
        let (stage, points, minutes) =
            seen.map_or((1, 0, 0), |seen| (seen.stage, seen.score, seen.played_ms / ASKS_AFTER_MS));
        let stage = words::stage(stage);
        task_dialog(t!("replace-ask"))
            .content(t!("replace-ask-detail", stage = stage, points = points, minutes = minutes))
            .button(AppCommand::Replace)
            .on_cancel(AppCommand::KeepIt)
            .cancel_words(t!("replace-keep"))
            .cancel_by_default()
    }
}

/// Whether a client gave the command, and not the person.
fn by_client(cx: &Cx<Zappers>) -> bool {
    matches!(cx.origin(), Origin::Client(_) | Origin::Page(_))
}

/// How the window stands, as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct Standing {
    /// The page that shows: "home" or "field".
    pub(crate) page: String,
    /// The game under way or just over, such as "Stages · Normal".
    pub(crate) game: Option<String>,
    /// The stage it is in, such as "Stage 12 · Chevron".
    pub(crate) stage: Option<String>,
    /// Its points.
    pub(crate) score: u32,
    /// The ships it has.
    pub(crate) ships: u8,
    /// Whether it stands, for the person to go on.
    pub(crate) paused: bool,
    /// Whether it was played with help, which keeps it out of the best
    /// scores.
    pub(crate) helped: bool,
    /// How it stands, in one sentence.
    pub(crate) says: Option<String>,
}

#[queries]
impl Zappers {
    /// Which page shows, and how the game under way stands.
    fn status(&self) -> Standing {
        let (choice, counts) = match (&self.played, self.under_way()) {
            (Some(played), _) => (Some(played.game.choice()), Some(played.counts.clone())),
            (None, Some(game)) => {
                (Some(game.choice()), Some(Counts::of(&game.seen(), false, None)))
            }
            (None, None) => (None, None),
        };
        let counts = counts.as_ref();
        let page = if self.page == Page::Home { "home" } else { "field" };
        let stage = |counts: &Counts| words::said(&words::stage_in(counts.stage, counts.round));
        Standing {
            page: page.to_owned(),
            game: choice.map(|choice| words::said(&words::choice(choice))),
            stage: counts.map(stage),
            score: counts.map_or(0, |counts| counts.score),
            ships: counts.map_or(0, |counts| counts.ships),
            paused: !self.is_going(),
            helped: counts.is_some_and(|counts| counts.helped),
            says: counts.map(|counts| words::said(&words::field(counts))),
        }
    }
}
