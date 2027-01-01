// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window's component, and what each command does.

use std::cell::Cell;
use std::sync::Arc;

use dukui::layout::Size;
use dukui::prelude::*;
use dukui::{Choices, Origin};

use super::book::{Book, BookCommand};
use super::days::Days;
use super::guide::Guide;
use super::played::{Dealt, Hand, Played, Stands, WIN_STEP_MS, WIN_STEPS, With};
use super::statistics::Statistics;
use super::table::places::{Spot, SpotArg};
use super::{cover, home, table, words};
use crate::kept::{Ended, Game};
use crate::preferences::{Preferences, PreferencesCommand};
use crate::rules::{self, Choice, Deal, Event, Kind, Pile, Refusal};
use crate::say;
use crate::solver::{self, Answer, Hint, Stop, Winnable};

/// The play after which a new game asks before it takes the place of the one
/// under way.
const ASKS_AFTER_MS: u64 = 60_000;
/// How long the strip says why something isn't allowed.
const NOTE: Duration = Duration::from_secs(3);
/// How long the cards of a new deal are seen in one stack.
const DEALS_AFTER_MS: u64 = 20;
/// The time between two moves of a game that finishes by itself.
const FINISH: Duration = Duration::from_millis(90);
/// How long a deal is looked for before the window says so.
const LOOKS_LONG: Duration = Duration::from_millis(300);
/// The most that counts between two looks at the clock: a machine that
/// slept, or a window nobody saw, was not played at.
const TICK_MOST: Duration = Duration::from_secs(2);

/// The page the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Home,
    Table,
}

/// A deal that is looked for off the UI thread, to be played at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Wanted {
    pub(super) what: Sought,
    /// Whether it takes so long that the window says so.
    pub(super) long: bool,
}

/// What deal is looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sought {
    /// One with these choices that can be won.
    Winnable(Choice),
    /// That of this day.
    Of(Date),
}

/// What would take the place of a game under way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// A game of this solitaire, with the choices of the home page.
    New(Kind),
    /// The deal of this day.
    Of(Date),
    /// The same deal from its beginning.
    Again,
}

/// The window.
pub(crate) struct Suits {
    pub(super) preferences: Shared<Preferences>,
    pub(super) book: Shared<Book>,
    pub(super) page: Page,
    pub(super) played: Option<Played>,
    /// What would take the place of the game under way, while the person is
    /// asked.
    pub(super) asks: Option<Next>,
    /// How many games this window has shown.
    games: u64,
    /// What the strip says for a while, by the number of what it said.
    pub(super) note: Option<Text>,
    notes: u32,
    /// Klondike's next deal that can be won, found ahead.
    ready: Option<Deal>,
    pub(super) wanted: Option<Wanted>,
    /// Stops a look at the table that is not needed any more.
    stop: Stop,
    /// The same for the look for a deal that can be won, and for that of a
    /// day.
    stop_deal: Stop,
    stop_day: Stop,
    /// Whether the window has the keyboard, and whether the computer sleeps
    /// or is about to: it wakes with or without the keyboard here.
    is_looked_at: bool,
    is_asleep: bool,
    /// When the clock was last looked at.
    ticked: Option<DateTime>,
    /// The size of the table that was last shown.
    table_size: Cell<Size>,
}

impl Suits {
    /// The window with the app's own models.
    pub(crate) fn new() -> Suits {
        Suits {
            preferences: Shared::of_app(),
            book: Shared::of_app(),
            page: Page::Home,
            played: None,
            asks: None,
            games: 0,
            note: None,
            notes: 0,
            ready: None,
            wanted: None,
            stop: Stop::default(),
            stop_deal: Stop::default(),
            stop_day: Stop::default(),
            is_looked_at: true,
            is_asleep: false,
            ticked: None,
            table_size: Cell::default(),
        }
    }

    /// Whether the table is shown in another size than before: then its
    /// cards are at once where they belong.
    pub(super) fn resizes(&self, size: Size) -> bool {
        self.table_size.replace(size) != size
    }
}

/// A way the keyboard goes on the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Up,
    Down,
    Left,
    Right,
}

impl Way {
    pub(super) fn step(self) -> Vector {
        match self {
            Way::Up => Vector::new(0.0, -1.0),
            Way::Down => Vector::new(0.0, 1.0),
            Way::Left => Vector::new(-1.0, 0.0),
            Way::Right => Vector::new(1.0, 0.0),
        }
    }
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "suits", component = Suits, uses(PreferencesCommand, BookCommand))]
pub(crate) enum AppCommand {
    /// Deals a new game with the choices of the home page, of the solitaire
    /// that is named or else of the one that shows. With a game of it of more
    /// than a minute under way it answers that and does nothing;
    /// `replace-game` takes its place.
    #[command(bind("Ctrl+N", None))]
    NewGame(Option<Kind>),
    /// Deals a new game in place of the one of that solitaire under way,
    /// which is lost.
    #[command(always_ask)]
    ReplaceGame(Option<Kind>),
    /// Starts the game the person was asked about.
    #[command(not_scriptable)]
    Replace,
    /// Does not replace the game under way.
    #[command(internal)]
    KeepIt,
    /// Shows the game of the solitaire that shows on the home page.
    #[command(not_scriptable)]
    GoOn,
    /// Goes on with the game under way, which has so many moves.
    #[command(not_scriptable)]
    GoOnWith {
        /// The solitaire.
        game: Kind,
        /// The moves made.
        moves: u32,
    },
    /// Shows the home page, and keeps the game under way.
    #[command(shortcut = "Escape")]
    GoHome,
    /// Deals the same cards again, from the beginning.
    #[command(not_scriptable, shortcut = "Ctrl+R")]
    StartAgain,
    /// Deals today's cards, or shows the game with them.
    #[command(not_scriptable)]
    PlayToday,
    /// Deals the cards of this day.
    #[command(internal)]
    PlayDay(Date),
    /// Plays the move of this number, as the query `moves` counts them, and
    /// answers the table after it. The game counts as played with help.
    #[command(returns = TableSaid)]
    Move(u32),
    /// Takes the last move back and answers the table before it.
    #[command(returns = TableSaid, shortcut = "Ctrl+Z")]
    Undo,
    /// Makes the move again that was taken back.
    #[command(not_scriptable, shortcut = "Ctrl+Shift+Z", shortcut = "Ctrl+Y")]
    Redo,
    /// Goes to the moment after so many moves and answers the table there.
    #[command(returns = TableSaid)]
    GoBackTo(u32),
    /// Goes back to the last moment found to win from.
    #[command(not_scriptable)]
    GoBackThere {
        /// The moves made then.
        moment: u32,
    },
    /// Goes on with a game that can't be won.
    #[command(not_scriptable)]
    PlayOn,
    /// Shows one move that leads to a win where one is known, and else a
    /// sensible one, and answers with it.
    #[command(returns = HintSaid, shortcut = "H")]
    Hint,
    /// Opens the way back, a line of the whole game, or closes it.
    #[command(not_scriptable, shortcut = "B")]
    WayBack,
    /// Plays every card home once all lie open.
    #[command(not_scriptable)]
    Finish,
    /// Sends the card to its best place, or does what the place is for: the
    /// place that is named, or else the keyboard's.
    #[command(not_scriptable, bind("Enter", None))]
    SendOn(Option<SpotArg>),
    /// Picks the card up with those on it, or lays down what is held.
    #[command(not_scriptable, bind("Space", None))]
    PickUp(Option<SpotArg>),
    /// Rings the piles that take the card.
    #[command(not_scriptable)]
    ShowWhere(Option<SpotArg>),
    /// Shows the month's deals, one for everybody each day.
    #[command(view)]
    ShowDays,
    /// Shows what is counted of all games.
    #[command(view)]
    ShowStatistics,
    /// Shows how to play.
    #[command(view, shortcut = "F1")]
    HowToPlay,
    /// Shows the preferences.
    #[command(not_scriptable)]
    ShowPreferences,
    /// Goes on after a notice, which the person has read.
    #[command(not_scriptable)]
    Understood,
    /// The pointer went down on this place.
    #[command(internal)]
    Press(Option<Spot>),
    /// A screen reader's press on this place.
    #[command(internal)]
    Choose(Spot),
    /// The pointer was let go where it went down.
    #[command(internal)]
    LetGo,
    /// The pointer took the cards it went down on.
    #[command(internal)]
    Lift,
    /// What the pointer holds is over this pile that takes it, or over none.
    #[command(internal)]
    HeldOver(Option<Pile>),
    /// The pointer let go of what it held over this pile, or over none.
    #[command(internal)]
    PutDown(Option<Pile>),
    /// What is held goes back.
    #[command(internal)]
    PutBack,
    /// The pointer came over this place.
    #[command(internal)]
    Hover(Option<Spot>),
    /// The keyboard goes to this place.
    #[command(internal)]
    Cursor(Spot),
    /// What the keyboard holds goes over this pile.
    #[command(internal)]
    Over(Pile),
    /// The line of the way back shows this moment.
    #[command(internal)]
    Moment(u32),
    /// The cards of a new deal set out for their places.
    #[command(internal)]
    DealOn,
    /// The last card of a new deal lies in its place.
    #[command(internal)]
    Lies,
    /// The next step of a win's show.
    #[command(internal)]
    ShowOn,
    /// The next move of a game that finishes by itself.
    #[command(internal)]
    FinishOn,
    /// A second went by.
    #[command(internal)]
    Tick(DateTime),
    /// The person came to the window or left it, or the computer slept.
    #[command(internal)]
    LookedAt(SystemEvent),
    /// The strip has said its note.
    #[command(internal)]
    NoteSaid,
    /// The look for a deal takes long.
    #[command(internal)]
    LooksLong,
    /// The preferences changed.
    #[command(internal)]
    Chosen,
    /// A deal with these choices that can be won was found, or none.
    #[command(internal)]
    Found(Choice, Option<Deal>),
    /// The deal of this day was worked out.
    #[command(internal)]
    FoundOf(Date, Option<Deal>),
    /// The solver's move for the game of this number at this moment.
    #[command(internal)]
    Hinted(u64, usize, Option<Hint>),
    /// Whether the game of this number is lost at this moment.
    #[command(internal)]
    IsLost(u64, usize, bool),
    /// The last moment to win the game of this number from, as it stood at
    /// this moment.
    #[command(internal)]
    LastChance(u64, usize, Option<Winnable>),
}

impl Component for Suits {
    type Command = AppCommand;

    fn declare(d: &mut Declare<Suits>) {
        d.queries();
    }

    fn start(&self, cx: &mut Cx<Suits>) {
        cx.run_next(AppCommand::Chosen);
    }

    fn subscriptions(&self) -> Subscriptions<AppCommand> {
        let shows = self.played.as_ref().filter(|_| self.page == Page::Table);
        let step = Duration::from_millis;
        let deals = shows.is_some_and(|played| played.dealt == Some(Dealt::Stacked));
        let parades = shows.and_then(|played| played.show);
        let finishes = shows.is_some_and(|played| played.finishes && played.dealt.is_none());
        let counts = shows.is_some_and(|played| played.is_on() && played.game.has_begun())
            && self.is_looked_at
            && !self.is_asleep;
        let looks = self.wanted.is_some_and(|wanted| !wanted.long);
        subscriptions![
            changes(&self.preferences, AppCommand::Chosen),
            system::events(AppCommand::LookedAt),
            self.note.is_some().then(|| after(NOTE, |_| AppCommand::NoteSaid).key(self.notes)),
            deals.then(|| after(step(DEALS_AFTER_MS), |_| AppCommand::DealOn)),
            parades.map(|at| after(step(WIN_STEP_MS), |_| AppCommand::ShowOn).key(("show", at))),
            finishes.then(|| every(FINISH, |_| AppCommand::FinishOn)),
            (counts && self.asks.is_none())
                .then(|| every(Duration::from_secs(1), AppCommand::Tick)),
            looks.then(|| after(LOOKS_LONG, |_| AppCommand::LooksLong)),
        ]
    }

    fn view(&self) -> Element<AppCommand> {
        let page = match self.page {
            Page::Home => home::page(self),
            Page::Table => cover::table(self),
        };
        // On the table the notice stands over the cards, so it goes first.
        let notice = self.book.get().notice().map(cover::told);
        let looks = self.wanted.filter(|wanted| wanted.long).map(|_| cover::looking());
        page.overlay(notice.or(looks), Anchor::Bottom)
            .model(&self.preferences)
            .model(&self.book)
            .dialog(self.asks.map(|next| self.question(next)))
    }

    fn command_state(&self, command: &AppCommand) -> CommandState {
        let game = self.on_table();
        // A client may play the game that waits on the home page, too.
        let waits = self.asked_of().is_some();
        let none = || if waits { t!("game-waits") } else { t!("no-game") };
        let shows = self.played.as_ref().filter(|_| self.page == Page::Table);
        let on = shows.is_some_and(Played::is_on);
        let (can, reason) = match command {
            AppCommand::Undo if game.is_none() => (false, none()),
            AppCommand::Undo => (game.is_some_and(|game| game.history.at() > 0), t!("no-move")),
            AppCommand::Redo => {
                let more = |game: &Arc<Game>| game.history.at() < game.history.moves().len();
                (game.is_some_and(more), t!("no-move-after"))
            }
            AppCommand::Move(_) | AppCommand::GoBackTo(_) => (waits, t!("no-game")),
            AppCommand::Hint => (game.is_some_and(|game| !game.is_won()), none()),
            AppCommand::SendOn(spot) | AppCommand::PickUp(spot) | AppCommand::ShowWhere(spot) => {
                (on && self.meant(*spot).is_some(), t!("no-card"))
            }
            AppCommand::StartAgain => (shows.is_some(), t!("no-game")),
            AppCommand::WayBack => {
                let moved = shows.is_some_and(|played| played.game.has_begun());
                (moved, t!("no-move"))
            }
            AppCommand::Finish => {
                let next = |played: &Played| played.game.history.table().finishing_move();
                (shows.and_then(next).is_some(), t!("not-all-open"))
            }
            AppCommand::GoOn => {
                let kind = self.preferences.get().kind;
                (self.book.get().under_way(kind).is_some(), t!("no-game"))
            }
            AppCommand::Understood => (self.book.get().notice().is_some(), t!("no-notice")),
            AppCommand::GoHome => (self.page != Page::Home, t!("is-home")),
            _ => return CommandState::available(),
        };
        if can { CommandState::available() } else { CommandState::unavailable(reason) }
    }

    fn run(&mut self, command: AppCommand, cx: &mut Cx<Suits>) {
        match command {
            AppCommand::NewGame(kind) => self.ask_or_start(Next::New(self.kind(kind)), cx),
            AppCommand::ReplaceGame(kind) => self.start(Next::New(self.kind(kind)), cx),
            AppCommand::Replace => {
                if let Some(next) = self.asks.take() {
                    self.start(next, cx);
                }
            }
            AppCommand::KeepIt => {
                self.asks = None;
                self.focus(cx);
            }
            AppCommand::GoOn => {
                let kind = self.preferences.get().kind;
                self.fetch(kind, cx);
            }
            AppCommand::GoOnWith { game, .. } => self.fetch(game, cx),
            // Escape with the keyboard on the line of the way back: the way
            // back is closed first.
            AppCommand::GoHome if !is_client(cx) && self.has_way_back() => {
                cx.run_next(AppCommand::WayBack);
            }
            AppCommand::GoHome => self.go_home(cx),
            AppCommand::StartAgain => self.ask_or_start(Next::Again, cx),
            AppCommand::PlayToday => self.play_day(cx.today(), cx),
            AppCommand::PlayDay(day) => self.play_day(day, cx),
            AppCommand::Move(number) => self.move_of(number, cx),
            AppCommand::Undo => self.step_back(cx),
            AppCommand::Redo => {
                let next = self.on_table().map_or(0, |game| game.history.at() + 1);
                self.go_to(next, cx);
            }
            AppCommand::GoBackTo(moment) => {
                self.bring(cx);
                self.go_to(moment as usize, cx);
                self.answer(cx);
            }
            AppCommand::Moment(moment) => {
                // The line of a lost game's plate is the way back, too.
                if let Some(played) = &mut self.played {
                    played.way_back = true;
                }
                self.go_to(moment as usize, cx);
            }
            AppCommand::GoBackThere { moment } => {
                self.mark_helped(cx);
                self.go_to(moment as usize, cx);
                self.leave_way_back(cx);
                self.focus(cx);
            }
            AppCommand::PlayOn => {
                if let Some(played) = &mut self.played {
                    played.plays_on = true;
                }
                self.leave_way_back(cx);
                self.focus(cx);
            }
            AppCommand::Hint => self.hint(cx),
            AppCommand::WayBack => {
                if self.has_way_back() {
                    self.leave_way_back(cx);
                    cx.focus("table");
                } else if let Some(played) = &mut self.played {
                    (played.way_back, played.hand, played.finishes) = (true, None, false);
                    cx.focus("way");
                }
            }
            AppCommand::Finish => {
                if let Some(played) = &mut self.played {
                    played.finishes = true;
                }
            }
            AppCommand::FinishOn => self.finish_on(cx),
            AppCommand::SendOn(spot) => self.send_on(self.meant(spot), cx),
            AppCommand::PickUp(spot) => self.pick_up_or_lay(self.meant(spot), cx),
            AppCommand::ShowWhere(spot) => {
                let spot = self.meant(spot);
                if let Some(played) = &mut self.played {
                    played.shows = spot;
                }
            }
            AppCommand::ShowDays => {
                let window = Window::new(Days::new(cx.sender())).size(440.0, 520.0);
                cx.open_window(window.min_size(300.0, 300.0).owned().unique(()));
            }
            AppCommand::ShowStatistics => {
                let kind = self.kind(None);
                let window = Window::new(Statistics::of(kind)).size(760.0, 560.0);
                cx.open_window(window.min_size(300.0, 300.0).owned().unique(()));
            }
            AppCommand::HowToPlay => {
                let guide = Guide::of(self.kind(None));
                let window = Window::new(guide).size(440.0, 480.0).min_size(300.0, 300.0);
                cx.open_window(window.owned().unique(()));
            }
            AppCommand::ShowPreferences => {
                cx.open_window(super::preferences_window().unique(()));
            }
            AppCommand::Understood => {
                cx.send(&self.book, BookCommand::Dismiss);
                self.focus(cx);
            }
            AppCommand::Press(spot) => self.press(spot, cx),
            AppCommand::Choose(spot) => self.click(spot, cx),
            AppCommand::LetGo => {
                if let Some(spot) = self.played.as_mut().and_then(|played| played.pressed.take()) {
                    self.click(spot, cx);
                }
            }
            AppCommand::Lift => self.lift(cx),
            AppCommand::HeldOver(pile) => {
                if let Some(hand) = self.played.as_mut().and_then(|played| played.hand.as_mut()) {
                    hand.over = pile;
                }
            }
            AppCommand::PutDown(pile) => {
                let hand = self.played.as_mut().and_then(|played| played.hand.take());
                if let (Some(hand), Some(pile)) = (hand, pile) {
                    self.lay(&hand, pile, cx);
                }
            }
            AppCommand::PutBack => {
                if let Some(played) = &mut self.played {
                    (played.hand, played.pressed) = (None, None);
                }
            }
            AppCommand::Hover(spot) => {
                if let Some(played) = &mut self.played {
                    played.hover = spot;
                }
            }
            AppCommand::Cursor(spot) => self.cursor(spot, cx),
            AppCommand::Over(pile) => {
                let Some(played) = &mut self.played else { return };
                if let Some(hand) = &mut played.hand {
                    hand.over = Some(pile);
                    cx.announce(say::pile(pile, played.seen.choice.kind()));
                }
            }
            AppCommand::DealOn => {
                if let Some(played) = &mut self.played {
                    played.dealt = Some(Dealt::Flies);
                }
            }
            AppCommand::Lies => {
                if let Some(played) = &mut self.played {
                    played.dealt = None;
                }
            }
            AppCommand::ShowOn => {
                if let Some(played) = &mut self.played {
                    played.show = played.show.map(|at| at + 1).filter(|&at| at < WIN_STEPS);
                }
            }
            AppCommand::Tick(now) => self.tick(now),
            AppCommand::LookedAt(event) => self.looked_at(&event, cx),
            AppCommand::NoteSaid => self.note = None,
            AppCommand::LooksLong => {
                if let Some(wanted) = &mut self.wanted {
                    wanted.long = true;
                }
            }
            AppCommand::Chosen => {
                self.look_ahead(cx);
                self.look(cx);
            }
            AppCommand::Found(choice, deal) => self.found(choice, deal, cx),
            AppCommand::FoundOf(day, deal) => {
                if self.wanted.is_some_and(|wanted| wanted.what == Sought::Of(day)) {
                    self.wanted = None;
                    if let Some(deal) = deal {
                        self.put_on_table(deal, Some(day), cx);
                    } else {
                        cx.show_note(t!("no-deal-found"));
                    }
                }
            }
            AppCommand::Hinted(number, at, hint) => self.hinted(number, at, hint, cx),
            AppCommand::IsLost(number, at, lost) => self.is_lost(number, at, lost, cx),
            AppCommand::LastChance(number, at, found) => {
                if let Some(played) = self.playing(number, at) {
                    played.stands = Stands::Lost(found);
                }
            }
        }
    }
}

/// Starting a game and leaving it.
impl Suits {
    /// The solitaire named, or else the one on the table or the home page.
    fn kind(&self, named: Option<Kind>) -> Kind {
        named.unwrap_or_else(|| match (&self.played, self.page) {
            (Some(played), Page::Table) => played.game.kind(),
            _ => self.preferences.get().kind,
        })
    }

    /// The game on the table, or on the home page the one that waits there.
    fn on_table(&self) -> Option<&Arc<Game>> {
        self.played.as_ref().map(|played| &played.game)
    }

    /// The solitaire that `next` is of.
    fn kind_of(&self, next: Next) -> Kind {
        match next {
            Next::New(kind) => kind,
            Next::Of(day) => Kind::of_day(day),
            Next::Again => self.kind(None),
        }
    }

    /// The game that `next` takes the place of.
    fn lost_to(&self, next: Next) -> Option<Arc<Game>> {
        let kind = self.kind_of(next);
        let game = match self.played.as_ref().filter(|played| played.game.kind() == kind) {
            Some(played) if played.has_ended => None,
            Some(played) => Some(Arc::clone(&played.game)),
            None => self.book.get().under_way(kind).cloned(),
        };
        game.filter(|game| game.has_begun() && !game.is_won())
    }

    /// Starts `next`, unless that would lose more than a minute of play: then
    /// the person is asked, and a client told.
    fn ask_or_start(&mut self, next: Next, cx: &mut Cx<Suits>) {
        if self.lost_to(next).is_none_or(|game| game.played_ms <= ASKS_AFTER_MS) {
            self.start(next, cx);
        } else if is_client(cx) {
            cx.fail(t!("game-under-way"));
        } else {
            self.asks = Some(next);
        }
    }

    /// Starts `next`: at once where its deal is known, and else as soon as
    /// one is found.
    fn start(&mut self, next: Next, cx: &mut Cx<Suits>) {
        self.asks = None;
        match next {
            Next::New(kind) => {
                let choice = self.preferences.get().choice(kind);
                if matches!(choice, Choice::Klondike { winnable: true, .. }) {
                    self.wanted = Some(Wanted { what: Sought::Winnable(choice), long: false });
                    match self.ready.take().filter(|deal| deal.choice == choice) {
                        Some(deal) => self.found(choice, Some(deal), cx),
                        None => self.look_ahead(cx),
                    }
                } else {
                    let deal = self.preferences.get().draw_deal(kind, cx.random());
                    if kind == Kind::FreeCell {
                        // The next deal is another one.
                        cx.send(&self.preferences, PreferencesCommand::AnyDeal);
                    }
                    self.put_on_table(deal, None, cx);
                }
            }
            Next::Of(day) => {
                self.wanted = Some(Wanted { what: Sought::Of(day), long: false });
                let stop = self.stop_day.renew();
                let work = move || solver::today(day, &stop);
                cx.spawn_blocking(work, move |deal| AppCommand::FoundOf(day, deal)).latest("day");
            }
            Next::Again => {
                if let Some(game) = self.on_table().cloned() {
                    self.put_on_table(game.history.deal(), game.day, cx);
                }
            }
        }
    }

    /// Looks for a deal of Klondike that can be won, unless one is ready.
    fn look_ahead(&mut self, cx: &mut Cx<Suits>) {
        let choice = self.preferences.get().choice(Kind::Klondike);
        let is_wanted =
            self.wanted.is_some_and(|wanted| matches!(wanted.what, Sought::Winnable(_)));
        if !matches!(choice, Choice::Klondike { winnable: true, .. })
            || self.ready.is_some_and(|deal| deal.choice == choice)
        {
            return;
        }
        if is_wanted {
            self.wanted = Some(Wanted { what: Sought::Winnable(choice), long: false });
        }
        let (stop, mut random) = (self.stop_deal.renew(), Random::from_seed(cx.random()));
        let work = move || solver::winnable(choice, &mut random, &stop);
        cx.spawn_blocking(work, move |deal| AppCommand::Found(choice, deal)).latest("deal");
    }

    /// Takes a deal that can be won: for the game that waits for it, or for
    /// the next.
    fn found(&mut self, choice: Choice, deal: Option<Deal>, cx: &mut Cx<Suits>) {
        let waits = self.wanted.is_some_and(|wanted| wanted.what == Sought::Winnable(choice));
        match deal {
            Some(deal) if waits => {
                self.wanted = None;
                self.put_on_table(deal, None, cx);
                self.look_ahead(cx);
            }
            Some(deal) => self.ready = Some(deal),
            None if waits => {
                self.wanted = None;
                cx.show_note(t!("no-deal-found"));
            }
            None => {}
        }
    }

    /// Deals `deal`, which is that of `day` if it is one of those. The game
    /// it takes the place of counts as one that was not won.
    fn put_on_table(&mut self, deal: Deal, day: Option<Date>, cx: &mut Cx<Suits>) {
        let Some(game) = Game::new(deal, day) else {
            cx.fail(t!("no-deal-found"));
            return;
        };
        let kind = game.kind();
        if let Some(lost) = self.lost_to(Next::New(kind)) {
            cx.send(&self.book, BookCommand::Ended(ended(&lost, false)));
        }
        let game = Arc::new(game);
        cx.send(&self.book, BookCommand::Keep(Arc::clone(&game)));
        self.show(game, cx);
        if let Some(played) = self.played.as_mut().filter(|_| !self.preferences.get().is_calm()) {
            played.dealt = Some(Dealt::Stacked);
        }
        cx.announce(t!("say-dealt", game = words::choice(deal.choice)));
    }

    /// Shows `game` on the table.
    fn show(&mut self, game: Arc<Game>, cx: &mut Cx<Suits>) {
        let kind = game.kind();
        if self.preferences.get().kind != kind {
            cx.send(&self.preferences, PreferencesCommand::Kind(kind));
        }
        self.games += 1;
        self.played = Some(Played::new(self.games, game));
        self.wants_none();
        (self.asks, self.note, self.ticked) = (None, None, None);
        self.page = Page::Table;
        self.look(cx);
        self.focus(cx);
    }

    /// Shows the game of `kind` that is under way, if there is one.
    fn fetch(&mut self, kind: Kind, cx: &mut Cx<Suits>) {
        let game = self.book.get().under_way(kind).cloned();
        if let Some(game) = game {
            self.show(game, cx);
        }
    }

    /// Has a game on the table for a client: the one that waits on the home
    /// page, if none is there.
    fn bring(&mut self, cx: &mut Cx<Suits>) {
        if self.page == Page::Home || self.played.is_none() {
            let kind = self.preferences.get().kind;
            self.fetch(kind, cx);
        }
    }

    fn play_day(&mut self, day: Date, cx: &mut Cx<Suits>) {
        let kind = Kind::of_day(day);
        let under_way = self.book.get().under_way(kind).cloned();
        match under_way.filter(|game| game.day == Some(day) && game.has_begun()) {
            Some(game) => self.show(game, cx),
            None => self.ask_or_start(Next::Of(day), cx),
        }
    }

    fn has_way_back(&self) -> bool {
        self.played.as_ref().is_some_and(|played| played.way_back)
    }

    /// Gives up the deal that is looked for: the person turned to something
    /// else.
    fn wants_none(&mut self) {
        self.wanted = None;
        self.stop_day.stop();
    }

    /// Has the book keep the game as it stands, unless it ended.
    fn keep(&self, cx: &mut Cx<Suits>) {
        if let Some(played) = self.played.as_ref().filter(|it| it.is_on() && !it.has_ended) {
            cx.send(&self.book, BookCommand::Keep(Arc::clone(&played.game)));
        }
    }

    fn looked_at(&mut self, event: &SystemEvent, cx: &mut Cx<Suits>) {
        match event {
            SystemEvent::Left => self.is_looked_at = false,
            SystemEvent::Sleep => self.is_asleep = true,
            SystemEvent::Returned => self.is_looked_at = true,
            SystemEvent::Wake => self.is_asleep = false,
            _ => return,
        }
        self.ticked = None;
        if self.is_asleep || !self.is_looked_at {
            // The computer may be turned off there.
            self.keep(cx);
        }
    }

    fn go_home(&mut self, cx: &mut Cx<Suits>) {
        self.keep(cx);
        self.played = None;
        self.wants_none();
        self.stop.stop();
        (self.page, self.note, self.ticked) = (Page::Home, None, None);
        self.focus(cx);
    }

    /// Gives the keyboard to what the page is about.
    fn focus(&self, cx: &mut Cx<Suits>) {
        cx.focus(if self.page == Page::Table { "table" } else { "onward" });
    }

    /// Asks whether `next` may take the place of the game under way.
    fn question(&self, next: Next) -> Dialog<AppCommand> {
        let lost = self.lost_to(next);
        let (moves, minutes) =
            lost.map_or((0, 0), |game| (game.history.at(), game.played_ms / ASKS_AFTER_MS));
        task_dialog(t!("replace-ask"))
            .content(t!("replace-ask-detail", moves = moves, minutes = minutes))
            .button(AppCommand::Replace)
            .on_cancel(AppCommand::KeepIt)
            .cancel_words(t!("replace-keep"))
            .cancel_by_default()
    }
}

/// Playing.
impl Suits {
    /// The game of this number, if it is on the table at the moment `at`.
    fn playing(&mut self, number: u64, at: usize) -> Option<&mut Played> {
        self.played
            .as_mut()
            .filter(|played| played.number == number && played.game.history.at() == at)
    }

    /// Plays `mv` and answers whether it was allowed.
    fn play(&mut self, mv: rules::Move, cx: &mut Cx<Suits>) -> bool {
        let Some(played) = &mut self.played else { return false };
        let words = say::shown_move(mv, &played.seen);
        let mut game = Game::clone(&played.game);
        let events = match game.history.play(mv) {
            Ok(events) => events,
            Err(why) => {
                self.refuse(why, cx);
                return false;
            }
        };
        if is_client(cx) {
            game.history.mark_helped();
        }
        played.take(Arc::new(game));
        (played.stands, played.plays_on) = (Stands::Open, false);
        cx.announce(words);
        for event in events {
            if let Event::Turned { pile, card } = event {
                let kind = played.seen.choice.kind();
                let turned = t!("say-turned", card = say::card(card), pile = say::pile(pile, kind));
                cx.announce(turned);
            }
        }
        self.note = None;
        self.moved(cx);
        true
    }

    /// Keeps the game after a move, and looks at how it stands now.
    fn moved(&mut self, cx: &mut Cx<Suits>) {
        let (finishes, calm) = {
            let preferences = self.preferences.get();
            (preferences.finishes, preferences.is_calm())
        };
        let Some(played) = &mut self.played else { return };
        if played.seen.won {
            (played.finishes, played.way_back) = (false, false);
            played.show = (!calm).then_some(0);
            cx.announce(t!("say-won"));
            if !std::mem::replace(&mut played.has_ended, true) {
                cx.send(&self.book, BookCommand::Ended(ended(&played.game, true)));
            }
        } else {
            let next = played.game.history.table().finishing_move();
            played.finishes = next.is_some() && (finishes || played.finishes);
            self.keep(cx);
        }
        self.look(cx);
    }

    /// The next move of a game that finishes by itself.
    fn finish_on(&mut self, cx: &mut Cx<Suits>) {
        let Some(played) = self.played.as_mut().filter(|played| played.hand.is_none()) else {
            return;
        };
        match played.game.history.table().finishing_move() {
            Some(mv) => {
                self.play(mv, cx);
            }
            None => played.finishes = false,
        }
    }

    /// Says for a while why something isn't allowed.
    fn refuse(&mut self, why: Refusal, cx: &mut Cx<Suits>) {
        let kind = self.kind(None);
        let words = say::refusal(why, kind);
        cx.announce(words.clone());
        self.says(words);
    }

    fn says(&mut self, words: Text) {
        self.notes = self.notes.wrapping_add(1);
        self.note = Some(words);
    }

    /// Shows the game at `moment`. The moves after it stay until another one
    /// is made there.
    fn go_to(&mut self, moment: usize, cx: &mut Cx<Suits>) {
        let Some(played) = &mut self.played else { return };
        if moment == played.game.history.at() {
            return;
        }
        let mut game = Game::clone(&played.game);
        game.history.go_to(moment);
        if is_client(cx) {
            game.history.mark_helped();
        }
        played.take(Arc::new(game));
        (played.dealt, played.show, played.finishes) = (None, None, false);
        if !played.way_back {
            (played.stands, played.plays_on) = (Stands::Open, false);
        }
        let looks = !played.way_back;
        cx.announce(t!("say-moment", moves = played.game.history.at()));
        self.keep(cx);
        if looks {
            self.look(cx);
        }
    }

    /// Closes the way back. At another moment than the one that was found
    /// lost nothing is known of the game.
    fn leave_way_back(&mut self, cx: &mut Cx<Suits>) {
        let Some(played) = &mut self.played else { return };
        played.way_back = false;
        if played.stands_at != played.game.history.at() {
            (played.stands, played.plays_on) = (Stands::Open, false);
            self.look(cx);
        }
    }

    /// Takes the last move back. What finished by itself goes back a move
    /// at a time, too.
    fn step_back(&mut self, cx: &mut Cx<Suits>) {
        let before = self.on_table().and_then(|game| game.history.at().checked_sub(1));
        if let Some(before) = before {
            self.go_to(before, cx);
        }
        self.answer(cx);
    }

    fn mark_helped(&mut self, cx: &mut Cx<Suits>) {
        if let Some(played) = &mut self.played {
            Arc::make_mut(&mut played.game).history.mark_helped();
            self.keep(cx);
        }
    }

    /// Plays the move of this number for a client.
    fn move_of(&mut self, number: u32, cx: &mut Cx<Suits>) {
        self.bring(cx);
        let moves = self.on_table().map_or_else(Vec::new, |game| game.history.table().moves());
        let at = (number as usize).checked_sub(1);
        match at.and_then(|at| moves.get(at)) {
            Some(&mv) => {
                if self.play(mv, cx) {
                    self.answer(cx);
                }
            }
            None => cx.fail(t!("no-such-number")),
        }
    }

    /// Answers a client's command with the table as it is now.
    fn answer(&self, cx: &mut Cx<Suits>) {
        cx.reply(self.table());
    }

    /// The solver's move at this moment.
    fn hint(&mut self, cx: &mut Cx<Suits>) {
        if is_client(cx) {
            self.mark_helped(cx);
        }
        let Some(played) = self.played.as_ref().filter(|played| played.is_on()) else { return };
        let (number, at) = (played.number, played.game.history.at());
        let (table, stop) = (*played.game.history.table(), self.stop.flag());
        let work = move || solver::hint(&table, &stop);
        cx.spawn_blocking(work, move |hint| AppCommand::Hinted(number, at, hint)).latest("hint");
    }

    fn hinted(&mut self, number: u64, at: usize, hint: Option<Hint>, cx: &mut Cx<Suits>) {
        let Some(played) = self.playing(number, at) else {
            // A client waits for the answer.
            if is_client(cx) {
                cx.fail(t!("hint-late"));
            }
            return;
        };
        played.hint = hint.map(|hint| hint.mv);
        let words = match hint {
            Some(hint) => {
                let shown = say::shown_move(hint.mv, &played.seen);
                if hint.wins { shown } else { t!("hint-sensible", mv = shown) }
            }
            None => t!("hint-none"),
        };
        let best = played.hint.and_then(|mv| said_moves(&played.game).find(|said| said.0 == mv));
        cx.reply(HintSaid {
            best: best.map(|(_, said)| said),
            wins: hint.is_some_and(|hint| hint.wins),
        });
        cx.announce(words.clone());
        self.says(words);
    }

    /// Looks on another thread whether the game is lost.
    fn look(&mut self, cx: &mut Cx<Suits>) {
        let stop = self.stop.renew();
        let tells = self.preferences.get().tells_lost;
        let Some(played) = self.played.as_ref().filter(|played| played.is_on()) else { return };
        if !played.game.has_begun() {
            return;
        }
        let (number, at) = (played.number, played.game.history.at());
        let table = *played.game.history.table();
        let work = move || {
            let cannot = || solver::solve(&table, solver::MOMENT_BUDGET, &stop);
            table.stuck() || (tells && matches!(cannot(), Answer::CannotBeWon))
        };
        cx.spawn_blocking(work, move |lost| AppCommand::IsLost(number, at, lost)).latest("look");
    }

    fn is_lost(&mut self, number: u64, at: usize, lost: bool, cx: &mut Cx<Suits>) {
        let stop = self.stop.flag();
        let Some(played) = self.playing(number, at).filter(|_| lost) else { return };
        (played.stands, played.stands_at) = (Stands::Looking, at);
        cx.announce(t!("lost"));
        let history = played.game.history.clone();
        let work = move || solver::last_winnable(&history, &stop);
        cx.spawn_blocking(work, move |found| AppCommand::LastChance(number, at, found))
            .latest("last");
    }

    /// Counts the time since the clock was last looked at.
    fn tick(&mut self, now: DateTime) {
        let gone = self.ticked.map_or(Duration::ZERO, |before| now.since(before));
        self.ticked = Some(now);
        if let Some(played) = &mut self.played {
            let game = Arc::make_mut(&mut played.game);
            game.played_ms = game.played_ms.saturating_add(gone.min(TICK_MOST).as_millis() as u64);
        }
    }
}

/// The pointer and the keyboard on the table.
impl Suits {
    /// The place that a command names, or else the one the keyboard means.
    fn meant(&self, named: Option<SpotArg>) -> Option<Spot> {
        named.map_or_else(|| self.spot(), SpotArg::spot)
    }

    /// The place that the keyboard means.
    pub(super) fn spot(&self) -> Option<Spot> {
        let played = self.played.as_ref()?;
        if played.by_keys { played.cursor } else { played.hover.or(played.cursor) }
    }

    /// Ends a deal's or a win's motion at once, and answers whether there
    /// was one.
    fn hurry(&mut self, cx: &mut Cx<Suits>) -> bool {
        let Some(played) = &mut self.played else { return false };
        played.dealt = None;
        let showed = played.show.take().is_some();
        if showed {
            cx.focus("onward");
        }
        showed
    }

    fn press(&mut self, spot: Option<Spot>, cx: &mut Cx<Suits>) {
        if self.hurry(cx) {
            return;
        }
        let Some(played) = self.played.as_mut().filter(|played| played.is_on()) else { return };
        (played.by_keys, played.shows, played.hint) = (false, None, None);
        played.finishes = false;
        if let Some(hand) = played.hand.take() {
            // A second click lays down what the first took up.
            if let Some(spot) = spot.filter(|spot| *spot != hand.spot) {
                self.lay(&hand, spot.pile, cx);
            }
            return;
        }
        played.pressed = spot;
        played.cursor = spot.or(played.cursor);
    }

    /// Takes the cards of `spot` up, if they can be.
    fn take_up(&mut self, spot: Spot, with: With, cx: &mut Cx<Suits>) {
        let Some(played) = &mut self.played else { return };
        let table = played.game.history.table();
        match table.lifts(spot.pile, spot.count) {
            Ok(()) => {
                let drops = table.drops(spot.pile, spot.count);
                played.hand = Some(Hand { spot, with, drops, over: None });
            }
            Err(why) => self.refuse(why, cx),
        }
    }

    /// Has the pointer take the cards it went down on.
    fn lift(&mut self, cx: &mut Cx<Suits>) {
        let pressed = self.played.as_mut().and_then(|played| played.pressed.take());
        if let Some(spot) = pressed.filter(|spot| spot.pile != Pile::Stock && spot.count > 0) {
            self.take_up(spot, With::Pointer, cx);
        }
    }

    /// Does what one click on `spot` is for.
    fn click(&mut self, spot: Spot, cx: &mut Cx<Suits>) {
        if spot.pile == Pile::Stock {
            self.play(rules::Move::Stock, cx);
        } else if self.preferences.get().one_click {
            self.send(spot, cx);
        } else if spot.count > 0 {
            self.take_up(spot, With::Keys, cx);
        }
    }

    /// Sends the cards of `spot` to their best place, or says why there is
    /// none.
    fn send(&mut self, spot: Spot, cx: &mut Cx<Suits>) {
        let Some(played) = &self.played else { return };
        let table = played.game.history.table();
        if let Some(mv) = table.best_move(spot.pile, spot.count) {
            self.play(mv, cx);
        } else if let Err(why) = table.lifts(spot.pile, spot.count) {
            // An empty place has nothing to send.
            if spot.count > 0 {
                self.refuse(why, cx);
            }
        } else {
            let words = t!("no-place");
            cx.announce(words.clone());
            self.says(words);
        }
    }

    /// Lays what `hand` holds on `to`, or says why it can't lie there.
    fn lay(&mut self, hand: &Hand, to: Pile, cx: &mut Cx<Suits>) {
        let Spot { pile: from, count } = hand.spot;
        let kind = self.kind(None);
        let pairs = kind == Kind::Pyramid && to != Pile::Foundation(0);
        let mv = if pairs {
            rules::Move::Pair { a: from.min(to), b: from.max(to) }
        } else {
            rules::Move::Carry { from, to, count }
        };
        self.play(mv, cx);
    }

    fn cursor(&mut self, spot: Spot, cx: &mut Cx<Suits>) {
        self.hurry(cx);
        let Some(played) = &mut self.played else { return };
        (played.cursor, played.by_keys, played.shows) = (Some(spot), true, None);
        cx.announce(table::said_of(&played.seen, spot));
    }

    /// Does what Enter is for: turns the stock, sends the card on, or lays
    /// what is held down.
    fn send_on(&mut self, spot: Option<Spot>, cx: &mut Cx<Suits>) {
        if self.hurry(cx) {
            return;
        }
        let holds = self.played.as_ref().is_some_and(|played| played.hand.is_some());
        match spot {
            _ if holds => self.pick_up_or_lay(spot, cx),
            Some(Spot { pile: Pile::Stock, .. }) => {
                self.play(rules::Move::Stock, cx);
            }
            Some(spot) => self.send(spot, cx),
            None => {}
        }
    }

    /// Does what Space is for: takes the cards at `spot` up, or lays them
    /// where they are now.
    fn pick_up_or_lay(&mut self, spot: Option<Spot>, cx: &mut Cx<Suits>) {
        if self.hurry(cx) {
            return;
        }
        let Some(played) = &mut self.played else { return };
        if let Some(hand) = played.hand.take() {
            if let Some(to) = hand.over {
                self.lay(&hand, to, cx);
                self.follow(to);
            }
            return;
        }
        match spot {
            Some(Spot { pile: Pile::Stock, .. }) => {
                self.play(rules::Move::Stock, cx);
            }
            Some(spot) if spot.count > 0 => {
                self.take_up(spot, With::Keys, cx);
                if let Some(Played { hand: Some(hand), seen, .. }) = &mut self.played {
                    hand.over = hand.drops.first().copied();
                    let kind = seen.choice.kind();
                    cx.announce(match hand.over {
                        Some(over) => t!("say-held-over", pile = say::pile(over, kind)),
                        None => t!("no-place"),
                    });
                }
            }
            _ => {}
        }
    }

    /// Has the keyboard on the card that was just laid on `pile`.
    fn follow(&mut self, pile: Pile) {
        if let Some(played) = &mut self.played {
            let shown = played.seen.pile(pile).map_or(0, |seen| seen.cards.len());
            played.cursor = Some(Spot { pile, count: shown.min(1) as u8 });
        }
    }
}

/// Whether what runs now was asked for by an AI client or a web page.
fn is_client(cx: &Cx<Suits>) -> bool {
    matches!(cx.origin(), Origin::Client(_) | Origin::Page(_))
}

/// What the results take of a game that ended.
fn ended(game: &Game, won: bool) -> Ended {
    let history = &game.history;
    Ended {
        choice: history.deal().choice,
        number: history.deal().number,
        won,
        moves: history.at() as u32,
        played_ms: game.played_ms,
        helped: history.helped(),
        day: game.day,
    }
}

/// How the window stands, as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct Standing {
    /// The page that shows: "home" or "table".
    pub(crate) page: String,
    /// The game on the table, such as "Spider · two suits".
    pub(crate) game: Option<String>,
    /// The solitaires with a game under way.
    pub(crate) under_way: Vec<String>,
    /// The moves made.
    pub(crate) moves: u32,
    /// The time, in seconds.
    pub(crate) seconds: u64,
    /// Whether it was played with help, which keeps it out of the
    /// statistics.
    pub(crate) helped: bool,
    /// Whether it is won.
    pub(crate) won: bool,
    /// How it stands, in sentences.
    pub(crate) says: Vec<String>,
}

/// The table as a client gets it: what a person sees and no more.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct TableSaid {
    /// Each pile with the cards in sight, the top one last.
    pub(crate) piles: Vec<String>,
    /// How the game stands, in sentences.
    pub(crate) says: Vec<String>,
}

/// A move as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct MoveSaid {
    /// The number the command `move` takes.
    pub(crate) number: u32,
    /// What it does.
    pub(crate) says: String,
}

/// A hint as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct HintSaid {
    /// The move; none where none helps.
    pub(crate) best: Option<MoveSaid>,
    /// Whether it leads to a win for certain.
    pub(crate) wins: bool,
}

impl Suits {
    /// The game a client asks about: the one on the table, or the one that
    /// waits on the home page.
    fn asked_of(&self) -> Option<Arc<Game>> {
        let waits = || self.book.get().under_way(self.preferences.get().kind).cloned();
        self.on_table().cloned().or_else(waits)
    }
}

#[queries]
impl Suits {
    /// Which page shows, and how the game on the table stands.
    fn status(&self) -> Standing {
        let game = self.asked_of();
        let game = game.as_ref();
        let moves = game.map_or(0, |game| game.history.at());
        let says = game.map_or_else(Vec::new, |game| say::standing(&game.history.seen(), moves));
        let kinds = self.book.get().kinds();
        Standing {
            page: if self.page == Page::Home { "home" } else { "table" }.to_owned(),
            game: game.map(|game| words::said(&words::choice(game.history.deal().choice))),
            under_way: kinds.into_iter().map(|kind| words::said(&kind.label())).collect(),
            moves: moves as u32,
            seconds: game.map_or(0, |game| game.played_ms / 1000),
            helped: game.is_some_and(|game| game.history.helped()),
            won: game.is_some_and(|game| game.is_won()),
            says: says.iter().map(words::said).collect(),
        }
    }

    /// The cards of the game on the table that can be seen.
    fn table(&self) -> TableSaid {
        let Some(game) = self.asked_of() else {
            return TableSaid { piles: Vec::new(), says: vec![words::said(&t!("no-game"))] };
        };
        let seen = game.history.seen();
        let kind = seen.choice.kind();
        let piles = seen.piles.iter().map(|pile| words::said(&say::holds(pile, kind))).collect();
        let says = say::standing(&seen, game.history.at());
        TableSaid { piles, says: says.iter().map(words::said).collect() }
    }

    /// The moves allowed now, numbered for the command `move`.
    fn moves(&self) -> Vec<MoveSaid> {
        let game = self.asked_of();
        game.map_or_else(Vec::new, |game| said_moves(&game).map(|(_, said)| said).collect())
    }
}

/// The moves allowed in `game` now, with what a client gets of each.
fn said_moves(game: &Game) -> impl Iterator<Item = (rules::Move, MoveSaid)> + use<> {
    let seen = game.history.seen();
    let says = move |mv| words::said(&say::shown_move(mv, &seen));
    let moves = (1..).zip(game.history.table().moves());
    moves.map(move |(number, mv)| (mv, MoveSaid { number, says: says(mv) }))
}
