// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game under way: its cursor, the cards held or dragged, the slides,
//! the clock and the end of the game, and what keys and the pointer do to
//! them.
//!
//! A [`Board`] holds no window and no records; what it needs of them it
//! asks of a [`Ctx`], and what it cannot do alone (go to the menu, deal
//! again) it answers as an [`Exit`] for [`crate::play::Play`] to do.

use std::time::Duration;

use std::collections::HashMap;

use game_kit::keys::Key;

use crate::cards::Card;
use crate::klondike::Scoring;
use crate::layout::{
    Frame, Layout, STRIP_HEIGHT, StripButton, card_buttons, card_frame, strip_buttons, table_area,
};
use crate::records::{Game, Records};
use crate::rules::{Move, PileId, PileKind, Slot, Status, Table};
use crate::said;
use crate::session::{Deal, Kind, Session};
use crate::solver::HINT_BUDGET;

use super::Request;

/// How long a card takes to slide.
pub const SLIDE: Duration = Duration::from_millis(120);
/// How long the dealt cards take from the first to the last landing.
pub const DEAL: Duration = Duration::from_millis(520);
/// How long the kings rise, and then how long the light sweeps.
pub const RISE: Duration = Duration::from_millis(1200);
/// How long the light takes to cross the kings.
pub const SWEEP: Duration = Duration::from_millis(1300);
/// The time between cards sent up by themselves at the end.
const FINISH_STEP: Duration = Duration::from_millis(150);
/// The time between the cards Clock turns for itself.
const AUTO_STEP: Duration = Duration::from_millis(500);
/// Two clicks on one card this close are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// How far the pointer goes before a press is a drag, in window units.
const DRAG_START: f32 = 4.0;
/// A game of Klondike scoring Standard earns this over the seconds it
/// took, for a game longer than half a minute.
const BONUS: u32 = 700_000;
/// The longest a game is quick enough to earn nothing from the bonus.
const BONUS_AFTER: u32 = 30;
/// The frame time while something moves.
const FRAME: Duration = Duration::from_millis(16);

/// What a board asks of the program around it.
pub struct Ctx<'a> {
    /// The statistics and the menu's choices.
    pub records: &'a mut Records,
    /// What the board asks the window.
    pub requests: &'a mut Vec<Request>,
    /// Whether to draw again.
    pub redraw: &'a mut bool,
    /// The window's size in units.
    pub size: (f32, f32),
    /// The time now, on the game's own clock.
    pub now: Duration,
}

impl Ctx<'_> {
    fn say(&mut self, words: impl Into<String>) {
        self.requests.push(Request::Say(words.into()));
    }
}

/// What the board cannot do alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Exit {
    /// Go to the menu.
    Menu,
    /// Deal a new game.
    New,
    /// Deal this game again from its start.
    Restart,
}

/// Cards picked up by the keyboard or by a click, waiting to be put down.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Held {
    /// The pile they came from.
    pub from: PileId,
    /// How many, from the top.
    pub count: usize,
}

/// Cards under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    /// The pile they came from.
    pub from: PileId,
    /// How many, from the top.
    pub count: usize,
    /// Where in the first card the pointer took hold.
    pub grab: (f32, f32),
    /// Where the pointer is.
    pub at: (f32, f32),
    /// Where it was pressed.
    pub start: (f32, f32),
    /// Whether it went far enough to be a drag and not a click.
    pub moved: bool,
    /// Whether the cards were held already when it was pressed.
    pub was_held: bool,
}

/// A card on its way from where it was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    /// The pile it is in now.
    pub pile: PileId,
    /// Its number in the pile.
    pub index: usize,
    /// How far from its place it starts.
    pub from: (f32, f32),
    /// How long it waits before it starts.
    pub delay: Duration,
    /// How long it takes.
    pub length: Duration,
}

/// Cards sliding to their places.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    /// When it started.
    pub start: Duration,
    /// The cards.
    pub flights: Vec<Flight>,
}

impl Motion {
    /// The slides of the cards that changed piles between two tables of
    /// the same game, each from where it stood.
    #[must_use]
    pub fn between(old: (&Table, &Layout), new: (&Table, &Layout), start: Duration) -> Motion {
        let mut was = HashMap::new();
        for pile in old.0.piles() {
            let Some(placed) = old.1.pile(pile.id()) else { continue };
            for (slot, frame) in pile.cards().iter().zip(&placed.cards) {
                was.insert(slot.card, (pile.id(), *frame));
            }
        }
        let mut flights = Vec::new();
        for pile in new.0.piles() {
            let Some(placed) = new.1.pile(pile.id()) else { continue };
            for (index, (slot, frame)) in pile.cards().iter().zip(&placed.cards).enumerate() {
                match was.get(&slot.card) {
                    Some((id, from)) if *id != pile.id() => flights.push(Flight {
                        pile: pile.id(),
                        index,
                        from: (from.x - frame.x, from.y - frame.y),
                        delay: Duration::ZERO,
                        length: SLIDE,
                    }),
                    _ => {}
                }
            }
        }
        Motion { start, flights }
    }

    /// The cards of a deal flying from `from`, one after another.
    #[must_use]
    pub fn dealt(layout: &Layout, from: (f32, f32), start: Duration) -> Motion {
        let mut order: Vec<(usize, usize, PileId, Frame)> = Vec::new();
        for (number, placed) in layout.placed().iter().enumerate() {
            if placed.id.kind == PileKind::Stock {
                continue;
            }
            for (index, frame) in placed.cards.iter().enumerate() {
                order.push((index, number, placed.id, *frame));
            }
        }
        order.sort_by_key(|&(index, number, ..)| (index, number));
        let length = SLIDE * 2;
        let spread = DEAL.saturating_sub(length);
        let count = order.len().max(1) as u32;
        let flights = order
            .into_iter()
            .enumerate()
            .map(|(at, (index, _, pile, frame))| Flight {
                pile,
                index,
                from: (from.0 - frame.x, from.1 - frame.y),
                delay: spread * at as u32 / count,
                length,
            })
            .collect();
        Motion { start, flights }
    }

    /// Whether card `index` of `pile` waits at `now` to start on its way,
    /// as the cards of a deal do in the stock.
    #[must_use]
    pub fn waiting(&self, pile: PileId, index: usize, now: Duration) -> bool {
        self.flights.iter().any(|flight| {
            flight.pile == pile && flight.index == index && now < self.start + flight.delay
        })
    }

    /// Whether any card is still on its way at `now`.
    #[must_use]
    pub fn active(&self, now: Duration) -> bool {
        self.flights.iter().any(|flight| now < self.start + flight.delay + flight.length)
    }

    /// How far card `index` of `pile` still is from its place at `now`,
    /// and how high it is lifted, 0 to 1, if it is on its way.
    #[must_use]
    pub fn offset(&self, pile: PileId, index: usize, now: Duration) -> Option<(f32, f32, f32)> {
        let flight =
            self.flights.iter().find(|flight| flight.pile == pile && flight.index == index)?;
        let begin = self.start + flight.delay;
        if now < begin {
            return Some((flight.from.0, flight.from.1, 1.0));
        }
        let t = (now - begin).as_secs_f32() / flight.length.as_secs_f32();
        if t >= 1.0 {
            return None;
        }
        let left = (1.0 - t).powi(3);
        Some((flight.from.0 * left, flight.from.1 * left, 1.0 - t))
    }
}

/// What a card at the end of a game is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CardKind {
    /// The game is won.
    Won,
    /// No move is left.
    Stuck,
    /// Asks before a new deal.
    New,
    /// Asks before dealing this game again.
    Restart,
}

impl EndCard {
    /// How many rows of words the card holds besides its title and
    /// subtitle: the numbers take two, a new best one.
    #[must_use]
    pub fn rows(&self) -> usize {
        usize::from(!self.lines.is_empty()) * 2 + usize::from(self.badge.is_some())
    }
}

/// A card over the table: the end of a game or a question.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EndCard {
    /// What it is for.
    pub kind: CardKind,
    /// Its title.
    pub title: String,
    /// The line under the title.
    pub subtitle: String,
    /// The game's numbers, each with its name.
    pub lines: Vec<(String, String)>,
    /// A new best, if there is one.
    pub badge: Option<String>,
    /// The words on its buttons.
    pub buttons: Vec<&'static str>,
    /// The button that has the keyboard.
    pub focus: usize,
}

/// How far the game has come.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    /// The player plays.
    Playing,
    /// The rest of the cards go up by themselves.
    Finishing,
    /// The kings rise and the light sweeps over them.
    Winning,
    /// The game is over and a card says how it went.
    Over,
}

/// The game under way and everything about the way it is shown.
#[derive(Clone, Debug)]
pub struct Board {
    /// The game and its history.
    pub session: Session,
    /// The pile the cursor is on.
    pub cursor: PileId,
    /// How many face-up cards from the top of the cursor's pile it takes.
    pub depth: usize,
    /// Cards picked up and waiting to be put down.
    pub held: Option<Held>,
    /// Cards under the pointer.
    pub drag: Option<Drag>,
    /// The move a hint showed.
    pub hint: Option<Move>,
    /// Cards sliding.
    pub motion: Option<Motion>,
    /// How far the game has come.
    pub phase: Phase,
    /// When the phase began.
    pub since: Duration,
    /// How long the game has been played.
    pub elapsed: Duration,
    /// Whether the player paused.
    pub paused: bool,
    /// Whether the window has no keyboard or is out of sight.
    pub away: bool,
    /// Whether the game was counted as played in the statistics.
    pub counted: bool,
    /// The card over the table, if there is one.
    pub card: Option<EndCard>,
    /// Whether Clock plays itself.
    pub auto: bool,
    finishing: Vec<Move>,
    next_at: Duration,
    last: Duration,
    last_click: Option<(Duration, PileId, usize)>,
}

impl Board {
    /// The board of `session`, played for `elapsed` already, from `ctx`'s
    /// time. A new deal flies in.
    #[must_use]
    pub fn new(session: Session, elapsed: Duration, deal: bool, ctx: &Ctx<'_>) -> Board {
        let cursor = match session.game().clock() {
            Some(clock) => clock.next_pile(),
            None => PileId::new(PileKind::Column, 0),
        };
        let counted = !session.done_moves().is_empty();
        let mut board = Board {
            session,
            cursor,
            depth: 1,
            held: None,
            drag: None,
            hint: None,
            motion: None,
            phase: Phase::Playing,
            since: ctx.now,
            elapsed,
            paused: false,
            away: false,
            counted,
            card: None,
            auto: ctx.records.last.auto,
            finishing: Vec::new(),
            next_at: ctx.now,
            last: ctx.now,
            last_click: None,
        };
        if deal && ctx.records.last.animations {
            let layout = board.layout(ctx.size);
            let size = layout.card();
            let from = layout
                .pile(PileId::new(PileKind::Stock, 0))
                .map_or(((ctx.size.0 - size.0) / 2.0, STRIP_HEIGHT - size.1), |placed| {
                    (placed.place.x, placed.place.y)
                });
            board.motion = Some(Motion::dealt(&layout, from, ctx.now));
        }
        board
    }

    /// The layout of the table in a window of `size`.
    #[must_use]
    pub fn layout(&self, size: (f32, f32)) -> Layout {
        Layout::new(self.session.game(), table_area(size))
    }

    /// The kind of game.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.session.deal().kind()
    }

    /// Whole seconds played.
    #[must_use]
    pub fn seconds(&self) -> u32 {
        u32::try_from(self.elapsed.as_secs()).unwrap_or(u32::MAX)
    }

    /// Whether the clock of the game runs.
    #[must_use]
    pub fn running(&self) -> bool {
        !self.paused
            && !self.away
            && self.card.is_none()
            && matches!(self.phase, Phase::Playing | Phase::Finishing)
    }

    /// The game as `game.json` keeps it, or `None` once it is over.
    #[must_use]
    pub fn saved(&self) -> Option<Game> {
        matches!(self.phase, Phase::Playing | Phase::Finishing).then(|| Game {
            deal: *self.session.deal(),
            done: self.session.done_moves(),
            undone: self.session.redoable_moves(),
            seconds: self.seconds(),
        })
    }

    /// Leaves the game: a game that had moves and no end is lost.
    pub fn abandon(&self, records: &mut Records) {
        if self.counted && matches!(self.phase, Phase::Playing | Phase::Finishing) {
            records.note_lost(&self.session.deal().stat_key());
        }
    }

    /// The numbers of the status strip, each with its name.
    #[must_use]
    pub fn strip_numbers(&self) -> Vec<(&'static str, String)> {
        let game = self.session.game();
        let mut numbers = Vec::new();
        match self.kind() {
            Kind::Clock => {
                let turned: usize =
                    game.table().piles().iter().map(super::super::rules::Pile::up_count).sum();
                numbers.push(("Turned", format!("{turned} of 52")));
                numbers.push((
                    "Kings",
                    format!(
                        "{} of 4",
                        game.clock().map_or(0, super::super::clock::Clock::kings_turned)
                    ),
                ));
            }
            kind => {
                if let Some(score) = game.score() {
                    numbers.push(("Score", said::grouped(score.max(0) as u32)));
                }
                numbers.push(("Moves", game.moves_made().to_string()));
                if kind == Kind::Spider {
                    numbers.push(("Runs", format!("{} of 8", game.runs_made())));
                }
            }
        }
        numbers.push(("Time", said::clock(self.seconds())));
        numbers
    }

    /// The four kings that rise at a win.
    #[must_use]
    pub fn kings(&self) -> Vec<Card> {
        let table = self.session.table();
        let mut kings: Vec<Card> = if self.kind() == Kind::Clock {
            table
                .of(PileKind::Clock)
                .last()
                .map_or_else(Vec::new, |pile| pile.cards().iter().map(|slot| slot.card).collect())
        } else {
            table
                .of(PileKind::Foundation)
                .iter()
                .filter_map(super::super::rules::Pile::top)
                .map(|slot| slot.card)
                .collect()
        };
        kings.truncate(4);
        kings
    }

    /// The moves that put the cards held, or the card under the cursor,
    /// somewhere: the piles that take them, in the order the cursor
    /// visits piles.
    #[must_use]
    pub fn targets(&self, held: Held) -> Vec<PileId> {
        let mut places: Vec<PileId> = self
            .session
            .game()
            .legal_moves()
            .into_iter()
            .filter_map(|mv| match mv {
                Move::Carry { from, to, count }
                    if from == held.from && usize::from(count) == held.count =>
                {
                    Some(to)
                }
                _ => None,
            })
            .collect();
        let order: Vec<PileId> =
            self.layout((1000.0, 700.0)).grid().iter().flatten().copied().collect();
        places.sort_by_key(|id| order.iter().position(|one| one == id));
        places.dedup();
        places
    }

    fn pickable(&self, from: PileId, count: usize) -> bool {
        self.session.game().legal_moves().iter().any(|mv| {
            matches!(mv, Move::Carry { from: f, count: c, .. } if *f == from && usize::from(*c) == count)
        })
    }

    fn held_slots(&self, held: Held) -> Vec<Slot> {
        let cards = self.session.table().get(held.from).map_or(&[][..], |pile| pile.cards());
        cards[cards.len().saturating_sub(held.count)..].to_vec()
    }

    /// Whether Undo has a move to take back.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.phase == Phase::Playing && self.card.is_none() && self.session.can_undo()
    }

    /// Whether Redo has a move to do again.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.phase == Phase::Playing && self.card.is_none() && self.session.can_redo()
    }

    /// Plays `mv`: slides the cards, says it, and looks for the end.
    fn play(&mut self, mv: Move, ctx: &mut Ctx<'_>) -> bool {
        let old_table = self.session.table().clone();
        let old_layout = self.layout(ctx.size);
        if !self.session.play(mv) {
            return false;
        }
        if !self.counted {
            self.counted = true;
            ctx.records.note_started(&self.session.deal().stat_key());
            ctx.requests.push(Request::SaveRecords);
        }
        self.settle(&old_table, &old_layout, ctx);
        let said = said::move_done(self.kind(), &old_table, self.session.table(), mv);
        ctx.say(said);
        self.after(ctx);
        true
    }

    /// Slides what moved between `old_table` and the table now.
    fn settle(&mut self, old_table: &Table, old_layout: &Layout, ctx: &mut Ctx<'_>) {
        self.hint = None;
        self.held = None;
        self.drag = None;
        let layout = self.layout(ctx.size);
        if ctx.records.last.animations {
            self.motion = Some(Motion::between(
                (old_table, old_layout),
                (self.session.table(), &layout),
                ctx.now,
            ));
        }
        if self.session.table().get(self.cursor).is_none() {
            self.cursor = PileId::new(PileKind::Column, 0);
        }
        let up =
            self.session.table().get(self.cursor).map_or(1, super::super::rules::Pile::up_count);
        self.depth = self.depth.clamp(1, up.max(1));
        *ctx.redraw = true;
    }

    /// What follows a move: the end of the game, or the cards that go up
    /// by themselves.
    fn after(&mut self, ctx: &mut Ctx<'_>) {
        *ctx.redraw = true;
        match self.session.game().status() {
            Status::Won => self.win(ctx),
            Status::Lost => self.lose(ctx),
            Status::Playing => {
                if self.phase == Phase::Playing {
                    let mut line = self.session.game().finishing_moves();
                    if !line.is_empty() {
                        line.reverse();
                        self.finishing = line;
                        self.phase = Phase::Finishing;
                        self.since = ctx.now;
                        self.next_at = ctx.now + FINISH_STEP;
                        if !ctx.records.last.animations {
                            self.finish_now(ctx);
                        }
                    }
                }
            }
        }
    }

    /// Sends up the cards that are left without waiting.
    fn finish_now(&mut self, ctx: &mut Ctx<'_>) {
        while self.phase == Phase::Finishing {
            let Some(mv) = self.finishing.pop() else { break };
            self.play(mv, ctx);
        }
        if self.phase == Phase::Finishing {
            self.phase = Phase::Playing;
        }
    }

    fn win(&mut self, ctx: &mut Ctx<'_>) {
        let seconds = self.seconds();
        let moves = self.session.game().moves_made();
        let deal = *self.session.deal();
        if !self.counted {
            self.counted = true;
            ctx.records.note_started(&deal.stat_key());
        }
        let bonus = match deal {
            Deal::Klondike { options, .. }
                if options.scoring == Scoring::Standard && seconds > BONUS_AFTER =>
            {
                BONUS / seconds
            }
            _ => 0,
        };
        let score = self.session.game().score().map(|score| score.max(0) as u32 + bonus);
        let beaten = ctx.records.note_won(&deal.stat_key(), seconds, moves);
        let streak = ctx.records.stat(&deal.stat_key()).streak;
        let mut lines = vec![
            ("Time".to_owned(), said::clock(seconds)),
            ("Moves".to_owned(), moves.to_string()),
        ];
        if let Some(score) = score {
            lines.push(("Score".to_owned(), said::grouped(score)));
        }
        lines.push(("Streak".to_owned(), streak.to_string()));
        let mut best = Vec::new();
        if beaten.time {
            best.push("time");
        }
        if beaten.moves {
            best.push("moves");
        }
        let badge = (!best.is_empty()).then(|| format!("New best {}", best.join(" and ")));
        ctx.say(said::won(seconds, moves, score, &best));
        self.card = Some(EndCard {
            kind: CardKind::Won,
            title: "You won".to_owned(),
            subtitle: said::game_title(&deal),
            lines,
            badge,
            buttons: vec!["Deal again", "Menu"],
            focus: 0,
        });
        self.held = None;
        self.drag = None;
        self.hint = None;
        self.since = ctx.now;
        self.phase = if ctx.records.last.animations { Phase::Winning } else { Phase::Over };
        ctx.requests.push(Request::SaveRecords);
        ctx.requests.push(Request::SaveGame);
    }

    fn lose(&mut self, ctx: &mut Ctx<'_>) {
        let deal = *self.session.deal();
        if !self.counted {
            self.counted = true;
            ctx.records.note_started(&deal.stat_key());
        }
        ctx.records.note_lost(&deal.stat_key());
        let title = if self.kind() == Kind::Clock { "Clock is lost" } else { "No moves left" };
        ctx.say(said::stuck(self.kind()));
        self.card = Some(EndCard {
            kind: CardKind::Stuck,
            title: title.to_owned(),
            subtitle: said::game_title(&deal),
            lines: vec![
                ("Moves".to_owned(), self.session.game().moves_made().to_string()),
                ("Time".to_owned(), said::clock(self.seconds())),
            ],
            badge: None,
            buttons: vec!["New deal", "Restart", "Menu"],
            focus: 0,
        });
        self.phase = Phase::Over;
        self.since = ctx.now;
        ctx.requests.push(Request::SaveRecords);
        ctx.requests.push(Request::SaveGame);
    }

    /// Moves on the clock of the game to `to`: the timer, the slides, the
    /// cards that go up by themselves and Clock playing itself.
    pub fn advance(&mut self, to: Duration, ctx: &mut Ctx<'_>) {
        let step = to.saturating_sub(self.last);
        self.last = to;
        if self.running() {
            let before = self.seconds();
            self.elapsed += step;
            if self.seconds() != before {
                *ctx.redraw = true;
            }
        }
        if self.motion.as_ref().is_some_and(|motion| !motion.active(to)) {
            self.motion = None;
            *ctx.redraw = true;
        }
        match self.phase {
            Phase::Finishing => {
                while to >= self.next_at && self.phase == Phase::Finishing {
                    match self.finishing.pop() {
                        Some(mv) => {
                            self.next_at += FINISH_STEP;
                            self.play(mv, ctx);
                        }
                        None => self.phase = Phase::Playing,
                    }
                }
            }
            Phase::Winning if to >= self.since + RISE + SWEEP => self.phase = Phase::Over,
            Phase::Playing
                if self.auto
                    && self.running()
                    && self.kind() == Kind::Clock
                    && to >= self.next_at =>
            {
                self.next_at = to + AUTO_STEP;
                self.play(Move::Turn, ctx);
            }
            _ => {}
        }
    }

    /// The time the board next has something to do on its own.
    #[must_use]
    pub fn due(&self, now: Duration) -> Option<Duration> {
        let mut due: Vec<Duration> = Vec::new();
        if self.motion.as_ref().is_some_and(|motion| motion.active(now))
            || self.phase == Phase::Winning
        {
            due.push(now + FRAME);
        }
        if self.phase == Phase::Finishing {
            due.push(self.next_at);
        }
        if self.auto && self.running() && self.kind() == Kind::Clock && self.phase == Phase::Playing
        {
            due.push(self.next_at);
        }
        if self.running() {
            let into = Duration::from_nanos(u64::from(self.elapsed.subsec_nanos()));
            due.push(now + Duration::from_secs(1).saturating_sub(into));
        }
        due.into_iter().min()
    }

    /// Whether cards move on the screen at `now`.
    #[must_use]
    pub fn animating(&self, now: Duration) -> bool {
        self.phase == Phase::Winning
            || self.motion.as_ref().is_some_and(|motion| motion.active(now))
    }

    /// Skips the kings' rise.
    fn skip_win(&mut self, ctx: &mut Ctx<'_>) {
        self.phase = Phase::Over;
        *ctx.redraw = true;
    }

    /// Asks for a new deal, first asking the player when the game has
    /// moves.
    fn ask_new(&mut self, ctx: &mut Ctx<'_>) -> Option<Exit> {
        if self.phase == Phase::Playing && !self.session.done_moves().is_empty() {
            self.ask(CardKind::New, ctx);
            None
        } else {
            Some(Exit::New)
        }
    }

    fn ask_restart(&mut self, ctx: &mut Ctx<'_>) -> Option<Exit> {
        if self.phase == Phase::Playing && !self.session.done_moves().is_empty() {
            self.ask(CardKind::Restart, ctx);
            None
        } else if self.phase == Phase::Playing {
            None
        } else {
            Some(Exit::Restart)
        }
    }

    fn ask(&mut self, kind: CardKind, ctx: &mut Ctx<'_>) {
        let (title, yes) = match kind {
            CardKind::New => ("Start a new deal?", "New deal"),
            _ => ("Deal this game again?", "Restart"),
        };
        self.card = Some(EndCard {
            kind,
            title: title.to_owned(),
            subtitle: "The game under way is left unfinished".to_owned(),
            lines: Vec::new(),
            badge: None,
            buttons: vec![yes, "Keep playing"],
            focus: 1,
        });
        ctx.say(format!("{title} {yes}, or keep playing"));
        *ctx.redraw = true;
    }

    /// Presses the card's button number `index`.
    pub fn press_card(&mut self, index: usize, ctx: &mut Ctx<'_>) -> Option<Exit> {
        let kind = self.card.as_ref()?.kind;
        *ctx.redraw = true;
        match (kind, index) {
            (CardKind::Won, 0) => Some(Exit::New),
            (CardKind::Stuck, 0) => Some(Exit::New),
            (CardKind::Stuck, 1) => Some(Exit::Restart),
            (CardKind::New, 0) => Some(Exit::New),
            (CardKind::Restart, 0) => Some(Exit::Restart),
            (CardKind::New | CardKind::Restart, _) => {
                self.card = None;
                None
            }
            _ => Some(Exit::Menu),
        }
    }

    fn undo(&mut self, ctx: &mut Ctx<'_>) {
        if !self.can_undo() || self.paused {
            return;
        }
        let old_table = self.session.table().clone();
        let old_layout = self.layout(ctx.size);
        if self.session.undo().is_some() {
            self.settle(&old_table, &old_layout, ctx);
            ctx.say("Undid the last move");
        }
    }

    fn redo(&mut self, ctx: &mut Ctx<'_>) {
        if !self.can_redo() || self.paused {
            return;
        }
        let old_table = self.session.table().clone();
        let old_layout = self.layout(ctx.size);
        if self.session.redo().is_some() {
            self.settle(&old_table, &old_layout, ctx);
            ctx.say("Did the move again");
            self.after(ctx);
        }
    }

    fn show_hint(&mut self, ctx: &mut Ctx<'_>) {
        if self.kind() == Kind::Clock {
            ctx.say("Clock has no hints, every move is forced");
            return;
        }
        let Some(mv) = self.session.hint(HINT_BUDGET) else {
            ctx.say("No move to suggest");
            return;
        };
        self.hint = Some(mv);
        match mv {
            Move::Carry { from, count, .. } => {
                self.cursor = from;
                self.depth = usize::from(count);
            }
            Move::Stock => {
                self.cursor = PileId::new(PileKind::Stock, 0);
                self.depth = 1;
            }
            Move::Turn => {}
        }
        ctx.say(said::hint(self.kind(), self.session.table(), mv));
        *ctx.redraw = true;
    }

    fn stock_move(&mut self, ctx: &mut Ctx<'_>) {
        if !self.play(Move::Stock, ctx) {
            ctx.say("The stock cannot be turned or dealt now");
        }
    }

    fn turn(&mut self, ctx: &mut Ctx<'_>) {
        if !self.play(Move::Turn, ctx) {
            ctx.say("No card to turn");
        }
    }

    /// Sends the top card of `pile` to a foundation.
    fn send_home(&mut self, pile: PileId, ctx: &mut Ctx<'_>) -> bool {
        let found = self
            .session
            .game()
            .foundation_moves()
            .into_iter()
            .find(|mv| matches!(mv, Move::Carry { from, .. } if *from == pile));
        found.is_some_and(|mv| self.play(mv, ctx))
    }

    /// The cursor moved, or changed how many cards it takes. Nothing is
    /// said here: the reader's tree has the cursor's pile as its focus,
    /// with what the cursor is on as its value, and the reader says it as
    /// it changes.
    fn cursor_moved(ctx: &mut Ctx<'_>) {
        *ctx.redraw = true;
    }

    fn pick_up(&mut self, ctx: &mut Ctx<'_>) {
        let Some(pile) = self.session.table().get(self.cursor) else { return };
        let count = self.depth.min(pile.up_count());
        if count == 0 || !self.pickable(self.cursor, count) {
            ctx.say("That card cannot move");
            return;
        }
        let held = Held { from: self.cursor, count };
        self.held = Some(held);
        self.hint = None;
        let places = self.targets(held).len();
        ctx.say(said::picked_up(&self.held_slots(held), places));
        *ctx.redraw = true;
    }

    fn put_down(&mut self, ctx: &mut Ctx<'_>) {
        let Some(held) = self.held else { return };
        if self.cursor == held.from {
            self.held = None;
            ctx.say("Put back");
            *ctx.redraw = true;
        } else if self.targets(held).contains(&self.cursor) {
            let count = u8::try_from(held.count).unwrap_or(u8::MAX);
            self.play(Move::Carry { from: held.from, to: self.cursor, count }, ctx);
        } else {
            ctx.say("The cards do not go there");
        }
    }

    fn arrow(&mut self, key: Key, ctx: &mut Ctx<'_>) {
        let layout = self.layout(ctx.size);
        let forward = key == Key::RIGHT || key == Key::DOWN;
        if let Some(held) = self.held {
            let targets = self.targets(held);
            if targets.is_empty() {
                return;
            }
            let order: Vec<PileId> = layout.grid().iter().flatten().copied().collect();
            let place = |id: &PileId| order.iter().position(|one| one == id).unwrap_or(0);
            let here = place(&self.cursor);
            let next = if forward {
                targets.iter().find(|id| place(id) > here).or(targets.first())
            } else {
                targets.iter().rev().find(|id| place(id) < here).or(targets.last())
            };
            if let Some(&next) = next {
                self.cursor = next;
                self.depth = 1;
            }
        } else {
            let along = |board: &mut Board, step: isize| {
                if let Some(next) = layout.along(board.cursor, step) {
                    board.cursor = next;
                    board.depth = 1;
                }
            };
            let clock = self.kind() == Kind::Clock;
            match key {
                Key::LEFT => along(self, -1),
                Key::RIGHT => along(self, 1),
                Key::UP if clock => along(self, -1),
                Key::DOWN if clock => along(self, 1),
                Key::UP => {
                    let up = self
                        .session
                        .table()
                        .get(self.cursor)
                        .map_or(0, super::super::rules::Pile::up_count);
                    if self.cursor.kind == PileKind::Column && self.depth < up {
                        self.depth += 1;
                    } else if let Some(next) = layout.across(self.cursor, true) {
                        self.cursor = next;
                        self.depth = 1;
                    }
                }
                _ => {
                    if self.depth > 1 {
                        self.depth -= 1;
                    } else if let Some(next) = layout.across(self.cursor, false) {
                        self.cursor = next;
                        self.depth = 1;
                    }
                }
            }
        }
        Self::cursor_moved(ctx);
    }

    fn edge(&mut self, last: bool, ctx: &mut Ctx<'_>) {
        let layout = self.layout(ctx.size);
        let row = layout.grid().iter().find(|row| row.contains(&self.cursor));
        let pick = row.and_then(|row| if last { row.last() } else { row.first() });
        if let Some(&pile) = pick {
            self.cursor = pile;
            self.depth = 1;
            Self::cursor_moved(ctx);
        }
    }

    fn read_table(&mut self, key: Key, ctx: &mut Ctx<'_>) {
        let kind = self.kind();
        let drawn = self.session.game().drawn();
        let table = self.session.table().clone();
        if key == Key::T {
            let layout = self.layout(ctx.size);
            for words in said::table_piles(kind, &table, layout.grid()) {
                ctx.say(words);
            }
        } else if key == Key::F {
            ctx.say(said::foundations(kind, &table));
        } else {
            ctx.say(said::waste_or_cells(kind, &table, drawn));
        }
    }

    fn toggle_pause(&mut self, ctx: &mut Ctx<'_>) {
        if self.phase != Phase::Playing {
            return;
        }
        self.paused = !self.paused;
        ctx.say(said::paused(self.paused));
        ctx.requests.push(Request::SaveGame);
        *ctx.redraw = true;
    }

    fn toggle_auto(&mut self, ctx: &mut Ctx<'_>) {
        if self.kind() != Kind::Clock {
            return;
        }
        self.auto = !self.auto;
        self.next_at = ctx.now;
        ctx.say(if self.auto { "Clock plays itself" } else { "Clock waits for you" });
        *ctx.redraw = true;
    }

    /// Does what the strip's button `button` does.
    pub fn strip_press(&mut self, button: StripButton, ctx: &mut Ctx<'_>) -> Option<Exit> {
        if self.card.is_some() || self.phase != Phase::Playing {
            return None;
        }
        match button {
            StripButton::Undo => self.undo(ctx),
            StripButton::Redo => self.redo(ctx),
            StripButton::Hint if !self.paused => self.show_hint(ctx),
            StripButton::Auto => self.toggle_auto(ctx),
            StripButton::NewDeal => return self.ask_new(ctx),
            StripButton::Menu => return Some(Exit::Menu),
            StripButton::Hint => {}
        }
        None
    }

    /// Does what the key `key` does, while `ctrl` is held or not.
    pub fn key_down(&mut self, key: Key, ctrl: bool, ctx: &mut Ctx<'_>) -> Option<Exit> {
        match self.phase {
            Phase::Winning => {
                self.skip_win(ctx);
                return None;
            }
            Phase::Finishing => {
                self.finish_now(ctx);
                return None;
            }
            _ => {}
        }
        if self.card.is_some() {
            return self.card_key(key, ctx);
        }
        if self.paused {
            return match key {
                Key::P => {
                    self.toggle_pause(ctx);
                    None
                }
                Key::ESCAPE => Some(Exit::Menu),
                _ => None,
            };
        }
        if ctrl {
            match key {
                Key::Z => self.undo(ctx),
                Key::Y => self.redo(ctx),
                Key::N => return self.ask_new(ctx),
                Key::R => return self.ask_restart(ctx),
                _ => {}
            }
            return None;
        }
        match key {
            Key::LEFT | Key::RIGHT | Key::UP | Key::DOWN => self.arrow(key, ctx),
            Key::HOME => self.edge(false, ctx),
            Key::END => self.edge(true, ctx),
            Key::SPACE => match self.cursor.kind {
                PileKind::Stock if self.held.is_none() => self.stock_move(ctx),
                PileKind::Clock => self.turn(ctx),
                _ if self.held.is_some() => self.put_down(ctx),
                _ => self.pick_up(ctx),
            },
            Key::ENTER | Key::KEYPAD_ENTER => match self.cursor.kind {
                _ if self.held.is_some() => self.put_down(ctx),
                PileKind::Stock => self.stock_move(ctx),
                PileKind::Clock => self.turn(ctx),
                _ => {
                    let pile = self.cursor;
                    if !self.send_home(pile, ctx) {
                        ctx.say("That card cannot go to a foundation");
                    }
                }
            },
            Key::S if self.kind() != Kind::Clock && self.kind() != Kind::FreeCell => {
                self.stock_move(ctx);
            }
            Key::H => self.show_hint(ctx),
            Key::A => self.toggle_auto(ctx),
            Key::P => self.toggle_pause(ctx),
            Key::T | Key::F | Key::W => self.read_table(key, ctx),
            Key::ESCAPE => {
                if self.held.take().is_some()
                    || self.drag.take().is_some()
                    || self.hint.take().is_some()
                {
                    ctx.say("Cancelled");
                    *ctx.redraw = true;
                } else {
                    return Some(Exit::Menu);
                }
            }
            _ => {}
        }
        None
    }

    fn card_key(&mut self, key: Key, ctx: &mut Ctx<'_>) -> Option<Exit> {
        let card = self.card.as_mut()?;
        let count = card.buttons.len();
        match key {
            Key::LEFT | Key::UP => card.focus = (card.focus + count - 1) % count,
            Key::RIGHT | Key::DOWN | Key::TAB => card.focus = (card.focus + 1) % count,
            Key::ENTER | Key::SPACE | Key::KEYPAD_ENTER => {
                let focus = card.focus;
                return self.press_card(focus, ctx);
            }
            Key::ESCAPE => {
                return if matches!(card.kind, CardKind::New | CardKind::Restart) {
                    self.card = None;
                    *ctx.redraw = true;
                    None
                } else {
                    Some(Exit::Menu)
                };
            }
            _ => return None,
        }
        let words = card.buttons[card.focus];
        ctx.say(words);
        *ctx.redraw = true;
        None
    }

    /// The pointer pressed the left button at (`x`, `y`).
    pub fn pressed(&mut self, x: f32, y: f32, ctx: &mut Ctx<'_>) -> Option<Exit> {
        match self.phase {
            Phase::Winning => {
                self.skip_win(ctx);
                return None;
            }
            Phase::Finishing => {
                self.finish_now(ctx);
                return None;
            }
            _ => {}
        }
        if let Some(card) = &self.card {
            let frame = card_frame(table_area(ctx.size), card.rows());
            let hit =
                card_buttons(&frame, card.buttons.len()).iter().position(|b| b.contains(x, y));
            return hit.and_then(|index| self.press_card(index, ctx));
        }
        if let Some((button, _)) = strip_buttons(self.kind(), ctx.size.0)
            .into_iter()
            .find(|(_, frame)| frame.contains(x, y))
        {
            return self.strip_press(button, ctx);
        }
        if self.paused {
            self.toggle_pause(ctx);
            return None;
        }
        if self.kind() == Kind::Clock {
            // Every move of Clock is forced, so a click anywhere on the
            // table turns the next card.
            if y >= STRIP_HEIGHT {
                self.turn(ctx);
            }
            return None;
        }
        let layout = self.layout(ctx.size);
        let hit = layout.card_at(x, y);
        if let (Some(held), Some((pile, _))) = (self.held, hit)
            && pile != held.from
            && self.targets(held).contains(&pile)
        {
            let count = u8::try_from(held.count).unwrap_or(u8::MAX);
            self.play(Move::Carry { from: held.from, to: pile, count }, ctx);
            return None;
        }
        let Some((pile, index)) = hit else {
            if self.held.take().is_some() || self.hint.take().is_some() {
                *ctx.redraw = true;
            }
            return None;
        };
        self.cursor = pile;
        match pile.kind {
            PileKind::Stock => self.stock_move(ctx),
            _ => self.press_card_at(pile, index, (x, y), &layout, ctx),
        }
        None
    }

    fn press_card_at(
        &mut self,
        pile: PileId,
        index: usize,
        at: (f32, f32),
        layout: &Layout,
        ctx: &mut Ctx<'_>,
    ) {
        let Some(cards) = self.session.table().get(pile).map(|pile| pile.cards().to_vec()) else {
            return;
        };
        let Some(slot) = cards.get(index).filter(|slot| slot.up) else { return };
        let _ = slot;
        let count = cards.len() - index;
        if let Some((when, was, number)) = self.last_click.take()
            && was == pile
            && number == index
            && ctx.now.saturating_sub(when) <= DOUBLE_CLICK
            && count == 1
        {
            self.held = None;
            self.send_home(pile, ctx);
            return;
        }
        if !self.pickable(pile, count) {
            return;
        }
        let frame = layout.card_frame(pile, index).unwrap_or_default();
        self.depth = count;
        self.last_click = Some((ctx.now, pile, index));
        self.drag = Some(Drag {
            from: pile,
            count,
            grab: (at.0 - frame.x, at.1 - frame.y),
            at,
            start: at,
            moved: false,
            was_held: self.held == Some(Held { from: pile, count }),
        });
    }

    /// Does what the key that acts on a pile does, as the reader's press
    /// of the pile does: puts the cursor on `pile` taking `depth` cards,
    /// then picks up, puts down, turns or deals.
    pub fn press_pile(&mut self, pile: PileId, depth: usize, ctx: &mut Ctx<'_>) {
        if self.card.is_some() || self.phase != Phase::Playing || self.paused {
            return;
        }
        if self.session.table().get(pile).is_none() {
            return;
        }
        self.cursor = pile;
        self.depth = depth.max(1);
        self.key_down(Key::SPACE, false, ctx);
    }

    /// The pointer moved to (`x`, `y`).
    pub fn moved(&mut self, x: f32, y: f32, ctx: &mut Ctx<'_>) {
        if let Some(drag) = &mut self.drag {
            drag.at = (x, y);
            let far = (x - drag.start.0).hypot(y - drag.start.1) > DRAG_START;
            if far && !drag.moved {
                drag.moved = true;
                self.held = None;
                self.hint = None;
            }
            if drag.moved {
                *ctx.redraw = true;
            }
        }
    }

    /// The left button came up at (`x`, `y`).
    pub fn released(&mut self, x: f32, y: f32, ctx: &mut Ctx<'_>) {
        let Some(drag) = self.drag.take() else { return };
        *ctx.redraw = true;
        let held = Held { from: drag.from, count: drag.count };
        if !drag.moved {
            if drag.was_held {
                self.held = None;
            } else {
                self.held = Some(held);
                let places = self.targets(held).len();
                ctx.say(said::picked_up(&self.held_slots(held), places));
            }
            return;
        }
        let layout = self.layout(ctx.size);
        let (w, h) = layout.card();
        let dropped = Frame::new(x - drag.grab.0, y - drag.grab.1, w, h);
        let targets = self.targets(held);
        if let Some(to) = layout.drop_target(&dropped, &targets) {
            let count = u8::try_from(held.count).unwrap_or(u8::MAX);
            self.play(Move::Carry { from: held.from, to, count }, ctx);
            // The cards are where the player let them go: they do not
            // slide there again from where they were picked up.
            self.motion = None;
            return;
        }
        if ctx.records.last.animations {
            let cards =
                self.session.table().get(held.from).map_or(0, super::super::rules::Pile::len);
            let first = cards.saturating_sub(held.count);
            let home = layout.card_frame(held.from, first).unwrap_or_default();
            let flights = (first..cards)
                .map(|index| Flight {
                    pile: held.from,
                    index,
                    from: (dropped.x - home.x, dropped.y - home.y),
                    delay: Duration::ZERO,
                    length: SLIDE,
                })
                .collect();
            self.motion = Some(Motion { start: ctx.now, flights });
        }
    }

    /// The right button went down at (`x`, `y`): the card there goes home.
    pub fn secondary(&mut self, x: f32, y: f32, ctx: &mut Ctx<'_>) {
        if self.card.is_some() || self.paused || self.phase != Phase::Playing {
            return;
        }
        let layout = self.layout(ctx.size);
        if let Some((pile, _)) = layout.card_at(x, y)
            && !matches!(pile.kind, PileKind::Stock | PileKind::Clock)
        {
            self.held = None;
            self.send_home(pile, ctx);
        }
    }

    /// The window lost the keyboard or went out of sight, or got it back.
    pub fn set_away(&mut self, away: bool, ctx: &mut Ctx<'_>) {
        if self.away != away {
            self.away = away;
            if away {
                ctx.requests.push(Request::SaveGame);
            }
            *ctx.redraw = true;
        }
    }
}
