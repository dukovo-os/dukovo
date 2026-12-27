// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The board on the table: presses, flags, the keyboard's ring, the clock,
//! a client's moves, and what happens at a win or a loss.
//!
//! The mines are laid and a loss is explained in tasks, off the UI thread.
//! Their answers carry the board's number, so one for a board that is gone
//! changes nothing. A client's moves are made at once and shown one after
//! another ([`Played::coming`]); a press of the person's shows them all.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dukui::feedback::Haptic;
use dukui::prelude::*;

use super::book::BookCommand;
use super::window::{AppCommand, Mosaic, Place, is_client, table};
use crate::preferences::Act;
use crate::rules::seen::{Seen, Tile};
use crate::rules::{Cell, Event, Events, Game, Status, Why};
use crate::say::{self, Told};

/// The most tiles one call of a client's presses.
const MOST_TILES: usize = 50;
/// The most the clock goes on between two readings of the computer's, which
/// a running clock has a second apart. Setting the computer's clock moves
/// the board's by no more.
const LONGEST_MS: u128 = 2_000;
/// How long a picture spreads after a win, and how long it takes to its
/// place then.
const SPREADS: Duration = Duration::from_millis(800);
const SETTLES: Duration = Duration::from_millis(300);
/// How often the tiles can be made larger, by a quarter each time.
const MOST_ZOOM: u8 = 8;

/// A press on a tile, once it is known what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    /// Opens it, or does what its number allows.
    Open(Cell),
    /// Flags it, or takes the flag off.
    Flag(Cell),
}

impl Press {
    fn cell(self) -> Cell {
        match self {
            Press::Open(cell) | Press::Flag(cell) => cell,
        }
    }
}

/// A button or a finger that is down on a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) cell: Cell,
    /// Whether it is the button for the other thing: the right one.
    pub(crate) other: bool,
}

/// A board that is being laid.
#[derive(Clone, Debug)]
pub(super) struct Laying {
    /// Ends it when it is set.
    stop: Arc<AtomicBool>,
    /// The presses that wait for it, the first of which it is laid for.
    presses: Vec<Press>,
    /// Whether they are a client's, which waits for an answer.
    for_client: bool,
    /// Whether it takes long enough to say so.
    pub(super) is_slow: bool,
}

/// Why the board was lost.
#[derive(Clone, Debug)]
pub(super) enum Reason {
    /// It was not.
    None,
    /// It is being found out, which may take long enough to say so.
    Looking {
        slow: bool,
    },
    Told(Arc<Told>),
}

/// The picture of a board that was won, as it spreads and then takes its
/// place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Winning {
    /// The tile opened last.
    pub(super) last: Cell,
    /// How long it has gone on.
    time: Duration,
}

impl Winning {
    /// How much of the picture's spreading is done, from 0 to 1.
    pub(super) fn spread(self) -> f64 {
        (self.time.as_secs_f64() / SPREADS.as_secs_f64()).min(1.0)
    }

    /// How much of the way to its place is done, from 0 to 1.
    pub(super) fn settled(self) -> f64 {
        let since = self.time.saturating_sub(SPREADS).as_secs_f64();
        (since / SETTLES.as_secs_f64()).min(1.0)
    }

    pub(super) fn is_going(self) -> bool {
        self.time < SPREADS + SETTLES
    }

    pub(super) fn go_on(&mut self, by: Duration) {
        self.time += by;
    }

    pub(super) fn finish(&mut self) {
        self.time = SPREADS + SETTLES;
    }

    /// A picture that has gone on for `time`.
    #[cfg(test)]
    pub(super) fn after(last: Cell, time: Duration) -> Winning {
        Winning { last, time }
    }
}

/// The board on the table.
#[derive(Clone, Debug)]
pub(super) struct Played {
    /// Another number is another board.
    pub(super) number: u64,
    pub(super) game: Arc<Game>,
    /// The board as it shows, which a client's moves reach one by one.
    pub(super) seen: Arc<Seen>,
    /// Another number is another look of the tiles.
    pub(super) look: u32,
    pub(super) paused: bool,
    /// When the clock was read last, while it goes.
    pub(super) since: Option<DateTime>,
    /// Whether the end came only now, so that a key was meant for the board.
    pub(super) just_ended: bool,
    pub(super) laying: Option<Laying>,
    pub(super) reason: Reason,
    pub(super) winning: Option<Winning>,
    pub(super) held: Option<Held>,
    /// What a client's moves show next, each with what it did.
    pub(super) coming: VecDeque<(Arc<Seen>, Events)>,
    /// Where the keyboard's ring is, and whether it shows.
    pub(super) ring: Cell,
    pub(super) has_ring: bool,
    /// The tile under the pointer.
    pub(super) under: Option<Cell>,
}

impl Played {
    /// The board of `number` as it waits for a press.
    pub(super) fn new(number: u64, game: Arc<Game>) -> Played {
        let grid = game.grid();
        Played {
            number,
            seen: Arc::new(game.seen()),
            look: 0,
            game,
            paused: false,
            since: None,
            just_ended: false,
            laying: None,
            reason: Reason::None,
            winning: None,
            held: None,
            coming: VecDeque::new(),
            ring: Cell { x: grid.columns / 2, y: grid.rows / 2 },
            has_ring: false,
            under: None,
        }
    }

    /// Whether a press on the board counts.
    pub(super) fn is_on(&self) -> bool {
        matches!(self.seen.status, Status::Waiting | Status::Playing)
    }

    pub(super) fn is_won(&self) -> bool {
        self.seen.status == Status::Won
    }

    pub(super) fn is_lost(&self) -> bool {
        matches!(self.seen.status, Status::Lost(_))
    }

    /// The tile at `cell` as it shows.
    pub(super) fn tile(&self, cell: Cell) -> Tile {
        self.seen.tiles[self.seen.size.grid().index(cell)]
    }

    /// The tiles that show as held down: the one pressed, or with an open
    /// number the closed ones around it.
    pub(super) fn held_down(&self) -> Vec<Cell> {
        let Some(held) = self.held.filter(|held| !held.other) else { return Vec::new() };
        let grid = self.seen.size.grid();
        if !matches!(self.tile(held.cell), Tile::Open(_)) {
            return vec![held.cell];
        }
        grid.around(grid.index(held.cell)).map(|at| grid.cell(at)).collect()
    }

    /// Shows the game as it stands.
    fn show(&mut self) {
        self.seen = Arc::new(self.game.seen());
        self.look = self.look.wrapping_add(1);
    }
}

impl Mosaic {
    /// Whether the clock goes: a board is being played, is not covered, and
    /// somebody looks at it.
    pub(super) fn clock_runs(&self) -> bool {
        self.is_looked_at
            && !self.is_asleep
            && self.asks.is_none()
            && self
                .played
                .as_ref()
                .is_some_and(|it| !it.paused && it.game.status() == Status::Playing)
    }

    /// Adds the time since the clock was read last.
    pub(super) fn read_clock(&mut self, now: DateTime) {
        let Some(played) = &mut self.played else { return };
        let Some(since) = played.since.replace(now) else {
            played.since = None;
            return;
        };
        let gone = now.since(since).as_millis().min(LONGEST_MS) as u32;
        if gone > 0 {
            Arc::make_mut(&mut played.game).add_time(gone);
            Arc::make_mut(&mut played.seen).played_ms = played.game.played_ms();
        }
    }

    /// Does what `press` does, for the person. The first press waits until
    /// the board is laid for it.
    pub(super) fn press(&mut self, press: Press, cx: &mut Cx<Mosaic>) {
        self.catch_up(cx);
        let Some(played) = self.played.as_mut().filter(|it| it.is_on() && !it.paused) else {
            return;
        };
        played.ring = press.cell();
        self.is_first = false;
        if let Some(laying) = &mut played.laying {
            // Nothing is open yet: a second press comes after the first.
            if !laying.for_client && laying.presses.len() < MOST_TILES {
                laying.presses.push(press);
            }
            return;
        }
        if waits_for_mines(&played.game, press) {
            self.lay(vec![press], false, cx);
            return;
        }
        let events = make(Arc::make_mut(&mut played.game), press);
        if events.is_empty() {
            return;
        }
        played.show();
        if matches!(press, Press::Flag(_)) {
            cx.haptic(Haptic::Generic);
        }
        self.hand_on(cx);
        self.happened(&events, cx);
    }

    /// Hands the board on to the book after a press: to go on with, or as
    /// one that ended.
    fn hand_on(&mut self, cx: &mut Cx<Mosaic>) {
        match &self.played {
            Some(played) if !played.game.is_under_way() => {
                cx.send(&self.book, BookCommand::Ended(Arc::clone(&played.game)));
            }
            _ => self.give_back(cx),
        }
    }

    /// Tells what happened, and shows an end.
    fn happened(&mut self, events: &Events, cx: &mut Cx<Mosaic>) {
        let Some(played) = &self.played else { return };
        if let Some(words) = say::change(&played.seen, events) {
            cx.announce(words);
        }
        match events.last() {
            Some(Event::Won { last }) => self.won(*last, cx),
            Some(Event::Lost(_)) => self.lost(cx),
            _ => {}
        }
    }

    /// Lays the mines in a task for the first of `presses`.
    fn lay(&mut self, presses: Vec<Press>, for_client: bool, cx: &mut Cx<Mosaic>) {
        let Some(played) = &mut self.played else { return };
        let Some(first) = presses.iter().find(|press| matches!(press, Press::Open(_))) else {
            return;
        };
        let (cell, number) = (first.cell(), played.number);
        let (mut game, stop) = (Game::clone(&played.game), Arc::new(AtomicBool::new(false)));
        let stopped = Arc::clone(&stop);
        played.laying = Some(Laying { stop, presses, for_client, is_slow: false });
        let work = move || {
            game.lay(cell, &stopped);
            Arc::new(game)
        };
        cx.spawn_compute(work, move |game| AppCommand::Laid { number, game }).latest("lay");
    }

    /// Takes the board laid for the first press, and makes the presses that
    /// waited for it.
    pub(super) fn laid(&mut self, number: u64, game: Arc<Game>, cx: &mut Cx<Mosaic>) {
        let played = self.played.as_mut().filter(|played| played.number == number);
        let Some((played, mut laying)) =
            played.and_then(|played| played.laying.take().map(|laying| (played, laying)))
        else {
            // A client waits for what its press opened.
            if is_client(cx) {
                cx.fail(t!("board-was-left"));
            }
            return;
        };
        played.game = game;
        if laying.for_client {
            self.make_all(&laying.presses, cx);
            return;
        }
        for press in std::mem::take(&mut laying.presses) {
            self.press(press, cx);
        }
    }

    /// Makes the presses of a client on `tiles`, which mark the game as
    /// played with help, and answers with the board after them.
    pub(super) fn play_for(
        &mut self,
        tiles: &[Place],
        press: fn(Cell) -> Press,
        cx: &mut Cx<Mosaic>,
    ) {
        self.catch_up(cx);
        self.fetch(cx);
        let Some(played) = self.played.as_mut().filter(|played| played.is_on()) else {
            cx.fail(t!("no-game"));
            return;
        };
        if !(1..=MOST_TILES).contains(&tiles.len()) {
            cx.fail(t!("tiles-too-many", most = MOST_TILES));
            return;
        }
        let grid = played.game.grid();
        let mut presses = Vec::new();
        for place in tiles {
            let cell = place.row.checked_sub(1).zip(place.column.checked_sub(1));
            let Some(cell) = cell.map(|(y, x)| Cell { x, y }).filter(|&cell| grid.has(cell)) else {
                let (rows, columns) = (grid.rows, grid.columns);
                cx.fail(t!("tile-off-the-board", rows = rows, columns = columns));
                return;
            };
            presses.push(press(cell));
        }
        if played.laying.is_some() {
            cx.fail(t!("laying"));
            return;
        }
        if is_client(cx) {
            Arc::make_mut(&mut played.game).mark_helped();
            played.show();
        }
        played.paused = false;
        let waits = presses.iter().any(|&press| waits_for_mines(&played.game, press));
        if waits { self.lay(presses, true, cx) } else { self.make_all(&presses, cx) }
    }

    /// Makes a client's `presses` at once, and shows them one after another.
    fn make_all(&mut self, presses: &[Press], cx: &mut Cx<Mosaic>) {
        let is_calm = self.preferences.get().is_calm();
        let Some(played) = &mut self.played else { return };
        let game = Arc::make_mut(&mut played.game);
        for &press in presses {
            let events = make(game, press);
            if !events.is_empty() {
                played.coming.push_back((Arc::new(game.seen()), events));
            }
            if !game.is_under_way() {
                break;
            }
        }
        cx.reply(table(&game.seen()));
        // What they did counts from here on, however long it takes to show.
        self.hand_on(cx);
        if is_calm {
            self.catch_up(cx);
        } else {
            self.show_next(cx);
        }
    }

    /// Shows the next of a client's moves.
    pub(super) fn show_next(&mut self, cx: &mut Cx<Mosaic>) {
        let Some(played) = &mut self.played else { return };
        let Some((mut seen, events)) = played.coming.pop_front() else { return };
        Arc::make_mut(&mut seen).played_ms = played.seen.played_ms;
        (played.seen, played.look) = (seen, played.look.wrapping_add(1));
        // One sentence for all of them, once the last one shows.
        if played.coming.is_empty() {
            self.happened(&events, cx);
        }
    }

    /// Shows all that a client did.
    pub(super) fn catch_up(&mut self, cx: &mut Cx<Mosaic>) {
        if let Some(played) = &mut self.played
            && let Some(last) = played.coming.pop_back()
        {
            played.coming = VecDeque::from([last]);
            self.show_next(cx);
        }
    }

    fn won(&mut self, last: Cell, cx: &mut Cx<Mosaic>) {
        let is_calm = self.preferences.get().is_calm();
        let Some(played) = &mut self.played else { return };
        let mut winning = Winning { last, time: Duration::ZERO };
        if is_calm {
            winning.finish();
        }
        (played.winning, played.just_ended) = (Some(winning), true);
        (played.held, played.under) = (None, None);
        cx.focus("onward");
    }

    fn lost(&mut self, cx: &mut Cx<Mosaic>) {
        let Some(played) = &mut self.played else { return };
        (played.reason, played.just_ended) = (Reason::Looking { slow: false }, true);
        (played.held, played.under) = (None, None);
        let (game, number) = (Arc::clone(&played.game), played.number);
        let work = move || game.why(&AtomicBool::new(false)).map(Arc::new);
        cx.spawn_compute(work, move |why| AppCommand::Explained { number, why }).latest("why");
        cx.focus("onward");
    }

    /// Takes the answer to why the board of `number` was lost.
    pub(super) fn explained(&mut self, number: u64, why: Option<Arc<Why>>, cx: &mut Cx<Mosaic>) {
        let played = self.played.as_mut().filter(|it| it.number == number && it.is_lost());
        let (Some(played), Some(why)) = (played, why) else { return };
        let told = say::why(&played.seen, &why);
        cx.announce(told.about.clone());
        (played.reason, played.look) = (Reason::Told(Arc::new(told)), played.look.wrapping_add(1));
        cx.focus("onward");
    }

    /// Goes on after a loss, with the mine flagged.
    pub(super) fn go_on_anyway(&mut self, cx: &mut Cx<Mosaic>) {
        let Some(played) = self.played.as_mut().filter(|it| it.is_lost() && !it.just_ended) else {
            return;
        };
        if Arc::make_mut(&mut played.game).go_on() {
            played.reason = Reason::None;
            played.show();
            self.give_back(cx);
            cx.focus("board");
        }
    }

    /// Starts the board on the table again from its first clearing.
    pub(super) fn start_again(&mut self, cx: &mut Cx<Mosaic>) {
        self.catch_up(cx);
        let Some(played) = &self.played else { return };
        let mut game = Game::clone(&played.game);
        game.start_again();
        cx.send(&self.book, BookCommand::Forget);
        self.put_on_table(Arc::new(game), cx);
        // Its first clearing may be all there is to clear.
        if let Some(played) = self.played.as_mut().filter(|played| played.is_won()) {
            let mut winning = Winning { last: played.ring, time: Duration::ZERO };
            winning.finish();
            played.winning = Some(winning);
            cx.focus("onward");
        }
    }

    /// A button or a finger went down.
    pub(super) fn hold(&mut self, held: Held) {
        let ring = held.cell;
        if let Some(played) = self.played.as_mut().filter(|it| it.is_on() && !it.paused) {
            (played.held, played.ring, played.has_ring) = (Some(held), ring, false);
        }
    }

    pub(super) fn not_held(&mut self) {
        if let Some(played) = &mut self.played {
            (played.held, played.under) = (None, None);
        }
    }

    /// The button or the finger came up over `cell`. It is a press only
    /// where it went down.
    pub(super) fn let_go(&mut self, cell: Option<Cell>, cx: &mut Cx<Mosaic>) {
        let held = self.played.as_mut().and_then(|played| played.held.take());
        if let Some(held) = held.filter(|held| Some(held.cell) == cell) {
            self.pressed(held, cx);
        }
    }

    /// A finger that rests on a tile does the other thing.
    pub(super) fn long_press(&mut self, cell: Option<Cell>, cx: &mut Cx<Mosaic>) {
        self.not_held();
        if let Some(cell) = cell {
            self.pressed(Held { cell, other: true }, cx);
        }
    }

    /// Does what the button or the finger that was `held` is for.
    fn pressed(&mut self, held: Held, cx: &mut Cx<Mosaic>) {
        let flag_mode = self.preferences.get().flag_mode;
        let Some(played) = &self.played else { return };
        // A number is pressed in either mode.
        let opens = matches!(played.tile(held.cell), Tile::Open(_)) || held.other == flag_mode;
        let press = if opens { Press::Open } else { Press::Flag };
        self.press(press(held.cell), cx);
    }

    /// Moves the keyboard's ring.
    pub(super) fn move_ring(&mut self, across: i8, down: i8, far: bool, cx: &mut Cx<Mosaic>) {
        self.catch_up(cx);
        let Some(played) = &mut self.played else { return };
        let grid = played.seen.size.grid();
        let to = |at: u8, by: i8, count: u8| {
            let last = count.saturating_sub(1);
            match (by.signum(), far) {
                (0, _) => at,
                (1, true) => last,
                (_, true) => 0,
                (_, false) => at.saturating_add_signed(by).min(last),
            }
        };
        let ring = Cell {
            x: to(played.ring.x, across, grid.columns),
            y: to(played.ring.y, down, grid.rows),
        };
        self.ring_to(ring, cx);
    }

    fn ring_to(&mut self, ring: Cell, cx: &mut Cx<Mosaic>) {
        if let Some(played) = &mut self.played {
            (played.ring, played.has_ring, played.under) = (ring, true, None);
            cx.scroll_into_sight("ring");
        }
    }

    /// Moves the ring to the next closed tile beside an open one, or to the
    /// one before, round the board.
    pub(super) fn next_closed(&mut self, back: bool, cx: &mut Cx<Mosaic>) {
        self.catch_up(cx);
        let Some(played) = &self.played else { return };
        let grid = played.seen.size.grid();
        let tiles = &played.seen.tiles;
        let is_next = |&at: &usize| {
            tiles[at] == Tile::Closed
                && grid.around(at).any(|near| matches!(tiles[near], Tile::Open(_)))
        };
        let (from, count) = (grid.index(played.ring), grid.len());
        let step = if back { count - 1 } else { 1 };
        let round = (1..=count).map(|steps| (from + steps * step) % count);
        if let Some(at) = round.into_iter().find(is_next) {
            self.ring_to(grid.cell(at), cx);
        }
    }

    /// Does what a key is for at the ring. The key for flags turns flag mode
    /// on and off as long as no ring shows, for somebody at the mouse.
    pub(super) fn at_ring(&mut self, act: Act, cx: &mut Cx<Mosaic>) {
        let Some(played) = &mut self.played else { return };
        let ring = played.ring;
        match act {
            Act::Open => {
                played.has_ring = true;
                self.press(Press::Open(ring), cx);
            }
            Act::Flag if played.has_ring => self.press(Press::Flag(ring), cx),
            Act::Flag => cx.run_next(AppCommand::FlagMode),
            Act::Next => self.next_closed(false, cx),
        }
    }

    /// Makes the tiles larger or smaller, and keeps `cell` in sight.
    pub(super) fn zoom_at(&mut self, cell: Option<Cell>, larger: bool, cx: &mut Cx<Mosaic>) {
        let zoom =
            if larger { (self.zoom + 1).min(MOST_ZOOM) } else { self.zoom.saturating_sub(1) };
        if zoom == self.zoom {
            return;
        }
        self.zoom = zoom;
        if let (Some(played), Some(cell)) = (&mut self.played, cell) {
            played.ring = cell;
        }
        cx.scroll_into_sight("ring");
    }
}

/// Whether `press` is the first that opens something, for which the mines
/// are yet to be laid.
fn waits_for_mines(game: &Game, press: Press) -> bool {
    let Press::Open(cell) = press else { return false };
    !game.is_laid() && game.seen().tiles[game.grid().index(cell)] == Tile::Closed
}

fn make(game: &mut Game, press: Press) -> Events {
    match press {
        Press::Open(cell) => game.open(cell),
        Press::Flag(cell) => game.flag(cell),
    }
}

impl Drop for Laying {
    /// A board that is put away needs no mines.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
