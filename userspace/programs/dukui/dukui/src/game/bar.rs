// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar over a game in the window of `dukovo preview`: it holds the game,
//! goes a frame on or back, slows the game down and begins it again.
//!
//! [`Bar`] is what the app's threads share. The UI thread passes on what the
//! window tells ([`Plays`]); the loop that began last is the one it is for.
//! Each loop has a [`Seat`] at the bar, by which the render thread knows what
//! the loop does at a refresh ([`Turn`]) and at what time.
//!
//! **Time.** A loop's frames show at the times of a clock of the game's
//! ([`Clock`]), which stands while the game is held and runs slower as the
//! game does. What the person does comes at the times of the same clock. In a
//! game that was never held or slowed it is the frames' own.
//!
//! **Going back** shows the pictures that the loop drew ([`Kept`]) and runs
//! nothing. A loop holds its world in any form it likes, so nobody but the
//! loop could take it back to a frame. A game that goes on from a frame of
//! the past shows those that followed, and once it is at the last one the
//! loop draws the next.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use dukui_host::game::{Game, Plays};
use dukui_platform::{Rect, Waker, WindowId};
use dukui_render::scene::Scene;
use serde_json::Value;

use self::clock::Clock;
use self::kept::Kept;

mod clock;
mod kept;

/// How much of the time passes for a game at most and at least, in percent.
/// A loop hears of time in frames, which at more than this were too long for
/// its steps.
const SPEEDS: std::ops::RangeInclusive<u32> = 1..=400;

/// The most that waits for a loop to be there.
const WAITS_MOST: usize = 256;

/// The bar of this app, once the window of `dukovo preview` shows it.
static BAR: OnceLock<Arc<Bar>> = OnceLock::new();

/// The bar, if the app has one.
pub(crate) fn of_this_app() -> Option<Arc<Bar>> {
    BAR.get().cloned()
}

/// Gives this app a bar, which has `says` tell the window how the game is
/// after each frame, and that there is none any more.
pub(crate) fn begin(says: impl Fn(Option<Box<Game>>) + Send + Sync + 'static) -> Arc<Bar> {
    Arc::clone(BAR.get_or_init(|| Arc::new(Bar::new(says))))
}

/// What the window's bar is told and tells.
pub(crate) struct Bar {
    told: Mutex<Told>,
    says: Box<dyn Fn(Option<Box<Game>>) + Send + Sync>,
}

#[derive(Default)]
struct Told {
    /// What the window told and no loop did yet.
    waits: Vec<Plays>,
    /// The seat that it is for, if there is one.
    sits: Option<u64>,
    /// How many seats there were.
    seats: u64,
    /// Wakes the thread of the loop with that seat.
    waker: Option<Waker>,
}

impl Bar {
    pub(crate) fn new(says: impl Fn(Option<Box<Game>>) + Send + Sync + 'static) -> Bar {
        Bar { told: Mutex::default(), says: Box::new(says) }
    }

    /// The window has the game do `plays`.
    pub(crate) fn tell(&self, plays: Plays) {
        let mut told = self.told();
        if told.waits.len() < WAITS_MOST {
            told.waits.push(plays);
        }
        if let Some(waker) = &told.waker {
            waker.wake();
        }
    }

    fn told(&self) -> std::sync::MutexGuard<'_, Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl std::fmt::Debug for Bar {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Bar").finish_non_exhaustive()
    }
}

/// What a loop does at a refresh.
#[derive(Debug)]
pub(crate) enum Turn {
    /// Nothing: what shows stays.
    Stays,
    /// It draws a frame if it wants one, or `surely`.
    Draws { surely: bool },
    /// It begins again, and draws its first.
    Again,
    /// A picture that it drew before shows.
    Shows(Arc<Scene>),
}

/// How a frame's time passes for a loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Passes {
    /// As the display's.
    On,
    /// One frame's, whatever passed since the last.
    Once,
    /// None: the same moment is drawn again, for another size or theme.
    Not,
}

/// A loop's place at the bar.
#[derive(Debug)]
pub(crate) struct Seat {
    bar: Arc<Bar>,
    number: u64,
    waker: Option<Waker>,
    plays: bool,
    speed: u32,
    /// The frames that a held loop is still to draw.
    owed: u32,
    kept: Kept,
    /// The frame of the past that is to show.
    at: Option<u64>,
    /// The frame that shows.
    shows: u64,
    /// The refresh for which it last showed one of the past, while the game
    /// goes on from there.
    past: Option<u64>,
    /// The time the past has gone on for since the frame that shows did.
    since: u64,
    clock: Clock,
    passes: Passes,
    /// The game stood since the loop last drew.
    stood: bool,
    seed: Option<String>,
    /// The last frame kept is still to hear what the window drew for it.
    is_new: bool,
    /// The window is still to hear how the game is.
    tells: bool,
}

impl Seat {
    /// The place at `bar` of a loop that begins from `input`, as it is
    /// written down, on the thread `waker` wakes. The bar is for this loop
    /// from now on.
    pub(crate) fn new(bar: Arc<Bar>, waker: Option<Waker>, input: Option<&Value>) -> Seat {
        let number = {
            let mut told = bar.told();
            told.seats += 1;
            (told.sits, told.waker) = (Some(told.seats), waker.clone());
            told.seats
        };
        Seat {
            bar,
            number,
            waker,
            plays: true,
            speed: 100,
            owed: 0,
            kept: Kept::default(),
            at: None,
            shows: 0,
            past: None,
            since: 0,
            clock: Clock::default(),
            passes: Passes::On,
            stood: false,
            seed: input.and_then(seed_of),
            is_new: false,
            tells: false,
        }
    }

    /// The view gave the loop `input`, as it is written down.
    pub(crate) fn hears(&mut self, input: &Value) {
        self.seed = seed_of(input);
    }

    /// Whether the loop has a turn at the next refresh, or none if it is as
    /// without the bar: when the loop wants one.
    pub(crate) fn is_due(&self) -> Option<bool> {
        let told = self.bar.told();
        if told.sits != Some(self.number) {
            return None;
        }
        if !told.waits.is_empty() {
            return Some(true);
        }
        match (self.plays, self.at) {
            (true, None) => None,
            (true, Some(_)) => Some(true),
            (false, _) => Some(self.owes()),
        }
    }

    /// Whether a loop that is held is to draw all the same: the frames asked
    /// for, and its first.
    fn owes(&self) -> bool {
        self.owed > 0 || self.kept.last() == 0
    }

    /// What the loop does at the refresh at `shows`, a frame's time being
    /// `beat`. Whatever the bar has it do, it draws if its view was `resized`
    /// or has another theme and so `turned`.
    pub(crate) fn turn(&mut self, shows: u64, beat: u64, resized: bool, turned: bool) -> Turn {
        self.stood |= !self.plays || self.at.is_some();
        let Some(waits) = self.hear() else {
            return self.draws(false);
        };
        if resized {
            // What was drawn before is of another size.
            self.kept.forget();
        }
        if resized || turned {
            self.at = None;
        }
        let mut again = false;
        for plays in waits {
            again |= plays == Plays::Again;
            self.does(plays);
            self.tells = true;
        }
        if again {
            self.passes = Passes::Once;
            return Turn::Again;
        }
        match self.at {
            Some(at) if self.plays => self.go_on(at, shows, beat),
            _ => (self.past, self.since) = (None, 0),
        }
        let redraws = resized || turned;
        let shown = std::mem::replace(&mut self.shows, self.at.unwrap_or(self.kept.last()));
        if shown != self.shows
            && !redraws
            && let Some(frame) = self.kept.get(self.shows)
        {
            // At the last one again the loop goes on from the next refresh.
            (self.tells, self.stood) = (true, true);
            return Turn::Shows(Arc::clone(&frame.scene));
        }
        if self.at.is_some() || !(self.plays || self.owes() || redraws) {
            return Turn::Stays;
        }
        self.draws(redraws)
    }

    /// The loop draws, for its view alone if it is held and only `redraws`.
    fn draws(&mut self, redraws: bool) -> Turn {
        self.passes = match (self.plays, self.stood) {
            (true, false) => Passes::On,
            (false, _) if redraws && !self.owes() => Passes::Not,
            _ => Passes::Once,
        };
        self.owed = self.owed.saturating_sub(1);
        Turn::Draws { surely: self.stood }
    }

    /// Takes what the window told; none if it is not for this loop, which
    /// then goes on as without a bar. Once the loop that has the bar ended it
    /// is for the next one that asks.
    fn hear(&mut self) -> Option<Vec<Plays>> {
        let mut told = self.bar.told();
        if told.sits.is_none() {
            (told.sits, told.waker) = (Some(self.number), self.waker.clone());
        }
        if told.sits == Some(self.number) {
            return Some(std::mem::take(&mut told.waits));
        }
        drop(told);
        (self.plays, self.speed, self.owed, self.at) = (true, 100, 0, None);
        self.kept.clear();
        None
    }

    fn does(&mut self, plays: Plays) {
        let shows = self.at.unwrap_or(self.kept.last());
        match plays {
            Plays::On(plays) => self.plays = plays,
            Plays::Next if self.at.is_none() => {
                (self.plays, self.owed) = (false, self.owed.saturating_add(1));
            }
            Plays::Next => self.show(shows + 1),
            Plays::Before => self.show(shows.saturating_sub(1)),
            Plays::At(frame) => self.show(frame),
            Plays::Speed(percent) => {
                self.speed = percent.clamp(*SPEEDS.start(), *SPEEDS.end());
            }
            Plays::Again => self.begin_again(),
        }
    }

    /// Holds the game at `frame`, or the nearest that is kept.
    fn show(&mut self, frame: u64) {
        (self.plays, self.owed) = (false, 0);
        self.at = Some(frame.max(self.kept.first())).filter(|frame| *frame < self.kept.last());
    }

    fn begin_again(&mut self) {
        self.kept.clear();
        (self.at, self.shows, self.owed) = (None, 0, 0);
    }

    /// Goes on in the past from the frame `at`, as far as the time since the
    /// last refresh has it.
    fn go_on(&mut self, mut at: u64, shows: u64, beat: u64) {
        if let Some(last) = self.past.replace(shows) {
            self.since += self.slowed(shows.saturating_sub(last).min(4 * beat));
        }
        while let Some(next) = self.kept.get(at + 1).filter(|next| next.since <= self.since) {
            self.since -= next.since;
            at += 1;
        }
        self.at = Some(at).filter(|at| *at < self.kept.last());
    }

    /// How much of `time` passes for the game.
    fn slowed(&self, time: u64) -> u64 {
        time * u64::from(self.speed) / 100
    }

    /// The times of the frame that the loop draws now, for the refresh at
    /// `shows` and `since` nanoseconds after its last, or a frame's time
    /// `beat` where it rested meanwhile; its input was taken at `taken`.
    pub(crate) fn times(&mut self, shows: u64, taken: u64, since: u64, beat: u64) -> Times {
        let passes = self.passes;
        self.stood = false;
        let since = match passes {
            Passes::On => self.slowed(since),
            Passes::Once => self.slowed(beat),
            Passes::Not => 0,
        };
        let from = self.clock.taken();
        match passes {
            Passes::On => self.clock.goes_on(shows, self.speed),
            _ => self.clock.goes_by(since, shows, self.speed),
        }
        self.kept.passes(since);
        let taken = self.clock.take(taken);
        Times { shows: self.clock.now(), taken, since, from, clock: self.clock.clone() }
    }

    /// The time of the loop's last frame.
    pub(crate) fn now(&self) -> u64 {
        self.clock.now()
    }

    /// The loop drew `scene`.
    pub(crate) fn drew(&mut self, scene: &Arc<Scene>) {
        if self.bar.told().sits == Some(self.number) {
            self.kept.keep(Arc::clone(scene));
            self.shows = self.kept.last();
            (self.is_new, self.tells) = (true, true);
        }
    }

    /// The window has drawn its frame, in which it drew `parts` of `whole`
    /// pixels again and which took so many microseconds: `took`. It tells the
    /// bar's window how the game is, if that is another than before.
    pub(crate) fn drawn(&mut self, window: WindowId, whole: u64, parts: &[Rect], took: u64) {
        if std::mem::take(&mut self.is_new) {
            self.kept.drawn(parts, took);
        }
        if !std::mem::take(&mut self.tells) {
            return;
        }
        let Some(frame) = self.kept.get(self.shows) else { return };
        let area = |part: &Rect| u64::from(part.width) * u64::from(part.height);
        let drawn: u64 = frame.parts.iter().map(area).sum();
        (self.bar.says)(Some(Box::new(Game {
            plays: self.plays,
            speed: self.speed,
            frame: self.shows,
            first: self.kept.first(),
            last: self.kept.last(),
            took: frame.took,
            window,
            parts: frame.parts.clone(),
            share: drawn as f64 / whole.max(1) as f64,
            seed: self.seed.clone(),
        })));
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut told = self.bar.told();
        if told.sits == Some(self.number) {
            (told.sits, told.waker) = (None, None);
            drop(told);
            (self.bar.says)(None);
        }
    }
}

/// The times of a frame, by the game's clock.
#[derive(Debug)]
pub(crate) struct Times {
    pub(crate) shows: u64,
    pub(crate) taken: u64,
    /// The time since the frame before it.
    pub(crate) since: u64,
    /// When the input of the frame before it was taken.
    from: u64,
    clock: Clock,
}

impl Times {
    /// The time of what happened at `time` and comes with this frame: after
    /// all that came with the one before, however long ago it was.
    pub(crate) fn of(&self, time: u64) -> u64 {
        self.clock.at(time).clamp(self.from.min(self.taken), self.taken)
    }
}

/// The number called `seed` in `input` or in what it holds.
fn seed_of(input: &Value) -> Option<String> {
    let input = input.as_object()?;
    let own = input.get("seed").and_then(|seed| match seed {
        Value::Number(seed) => Some(seed.to_string()),
        Value::String(seed) => Some(seed.clone()),
        _ => None,
    });
    own.or_else(|| input.values().find_map(seed_of))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_seed_is_the_one_the_input_names_wherever_it_has_it() {
        let seed = |input: Value| seed_of(&input);
        assert_eq!(seed(json!({ "seed": 7, "goes": true })).as_deref(), Some("7"));
        assert_eq!(seed(json!({ "round": { "seed": "autumn" } })).as_deref(), Some("autumn"));
        assert_eq!(seed(json!({ "seed": { "seed": 9 } })).as_deref(), Some("9"));
        assert_eq!(seed(json!({ "level": 3 })), None);
        assert_eq!(seed(json!(7)), None);
    }

    #[test]
    fn what_waits_for_a_loop_that_never_comes_has_an_end() {
        let bar = Bar::new(|_| {});
        (0..10_000).for_each(|frame| bar.tell(Plays::At(frame)));
        assert_eq!(bar.told().waits.len(), WAITS_MOST);
    }
}
