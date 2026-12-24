// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A switch between the windows while it is held: by Alt after Tab or the key
//! above it, or by three fingers that went sideways. A person who gave it
//! another key holds it by the modifiers of that.
//!
//! The first press chooses a window at once and shows nothing. A switch that
//! is let go of within [`SHOWS_AFTER_NS`] is windowd's to do, which knows the
//! windows in the order desktopd's panel lists them. After that, or at the
//! next Tab before, desktopd is asked to show the panel, and the keys are the
//! panel's.
//!
//! The panel is not there at once, so the choice is counted here as well, for
//! each key that is kept for the panel or goes to it. That is what makes the
//! end of a switch right whenever it comes:
//!
//! - let go before the panel has the keyboard, it shows the window that is
//!   chosen by then, and desktopd is told that its panel is not wanted;
//! - let go after that, desktopd is told so and shows the window. If it does
//!   not read that, windowd does;
//! - where desktopd does not answer, or is gone, windowd's own list goes on
//!   at the same choice.
//!
//! In a language that reads from the right the panel's windows go to the left,
//! and so do its keys Left and Right.
//!
//! What the pointer chooses in the panel and what Up and Down come to in its
//! rows are the panel's alone, and not counted.
//!
//! The panel knows the keys as they are built, with Alt held or nothing. A
//! step by a key that the person chose is made here, as one of the fingers is,
//! and desktopd is told where the choice is. So is each step of a switch that
//! Ctrl or Super holds, with which the panel hears no key.

use input::abi::{KEY_END, KEY_ESC, KEY_GRAVE, KEY_HOME, KEY_LEFT, KEY_RIGHT, KEY_TAB};
use window_protocols::shell::Key;

use super::HeldBy;
use crate::shell_protocol::HANGS_NS;

/// How long a switch is held before its panel is asked for, in nanoseconds:
/// longer than Alt+Tab takes a hand that knows where it goes, and short
/// enough that one who looks for a window does not wait.
pub const SHOWS_AFTER_NS: u64 = 150_000_000;

/// What is to be done for a switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do<W> {
    /// desktopd is to show its panel for this key, or to go on with it, with
    /// the choice so many steps on from the present window.
    Hold(Key, i32),
    /// desktopd is to show what is chosen in its panel, or windowd this
    /// window if desktopd does not answer.
    LetGo(Key, W),
    /// desktopd's panel is to go, with nothing chosen.
    Cancel(Key),
    /// windowd shows this window itself.
    Show(W),
    /// windowd's own list of these windows shows until this lets go, with the
    /// one at this place chosen. With nothing that holds it, it stays.
    List(Vec<W>, usize, Option<HeldBy>),
}

/// How far a switch is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Nothing shows, and the panel is asked for at this time, or never for
    /// a switch that has one window to choose.
    Waits(Option<u64>),
    /// desktopd was asked for its panel, which is to have the keyboard by
    /// this time.
    Asked(u64),
    /// The panel has the keyboard.
    Shows,
}

/// The switch that is held.
#[derive(Debug)]
struct Held<W> {
    key: Key,
    /// What holds it: nothing for a key that is pressed alone.
    by: Option<HeldBy>,
    /// The windows to choose from, in the order of the panel: at least one,
    /// and no more than there are windows.
    windows: Vec<W>,
    /// The place of the window that the person works in, if they do in one.
    present: Option<usize>,
    /// How many steps from there the choice is, and how many desktopd's
    /// panel has it.
    steps: i32,
    said: i32,
    stage: Stage,
}

impl<W> Held<W> {
    /// The place of the window that is chosen. With no present window the
    /// steps are from before the first and from after the last, as in
    /// desktopd's panel.
    fn place(&self) -> usize {
        let from = match self.present {
            Some(at) => at as i64,
            None if self.steps > 0 => -1,
            None => 0,
        };
        (from + i64::from(self.steps)).rem_euclid(self.windows.len() as i64) as usize
    }

    /// The choice goes `by` windows on.
    fn step(&mut self, by: i32) {
        self.steps = self.steps.saturating_add(by);
        // With no present window there is none at no step.
        if self.present.is_none() && self.steps == 0 {
            self.steps = by.signum();
        }
    }

    /// Whether the panel hears the keys: it has no use for one with Ctrl or
    /// Super held.
    fn is_heard(&self) -> bool {
        !matches!(self.by, Some(HeldBy::Keys { ctrl, logo, .. }) if ctrl || logo)
    }

    /// The window at `at` is chosen.
    fn choose(&mut self, at: usize) {
        let steps = match self.present {
            Some(present) => at as i64 - present as i64,
            None => at as i64 + 1,
        };
        self.steps = i32::try_from(steps).unwrap_or_default();
    }
}

/// The switch between the windows, while one is held.
#[derive(Debug)]
pub struct Switch<W> {
    held: Option<Held<W>>,
    /// Whether desktopd's panel has its first window at the right.
    from_the_right: bool,
}

impl<W> Default for Switch<W> {
    fn default() -> Switch<W> {
        Switch { held: None, from_the_right: false }
    }
}

impl<W: Clone + PartialEq> Switch<W> {
    /// The person's first language reads from the right, or `so` not: which
    /// way desktopd's panel goes.
    pub fn reads_from_the_right(&mut self, so: bool) {
        self.from_the_right = so;
    }

    /// `key` is pressed, or fingers go sideways, at `now_ns`: the choice is
    /// the window `steps` on from the present one, which is at `present`
    /// among `windows`. With no window there is nothing to hold.
    pub fn begin(
        &mut self,
        (key, by): (Key, Option<HeldBy>),
        (windows, present): (Vec<W>, Option<usize>),
        steps: i32,
        now_ns: u64,
    ) {
        let shows = windows.len() > 1;
        let stage = Stage::Waits(shows.then(|| now_ns.saturating_add(SHOWS_AFTER_NS)));
        let held = Held { key, by, windows, present, steps, said: steps, stage };
        self.held = Some(held).filter(|held| !held.windows.is_empty());
    }

    /// What holds the switch, if one is held.
    pub fn held_by(&self) -> Option<HeldBy> {
        self.held.as_ref().and_then(|held| held.by)
    }

    /// Whether a switch is held.
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// Whether the keys that are no modifiers are a switch's: it is held, and
    /// has more than one window to choose.
    pub fn takes_keys(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.stage != Stage::Waits(None))
    }

    /// Whether a panel that takes the keyboard now is the one that desktopd
    /// was asked for.
    pub fn is_for_panel(&self) -> bool {
        let held = self.held.as_ref();
        held.is_some_and(|held| matches!(held.stage, Stage::Asked(_) | Stage::Shows))
    }

    /// Whether desktopd was asked for its panel, which has not had the
    /// keyboard.
    pub fn waits_for_panel(&self) -> bool {
        self.held.as_ref().is_some_and(|held| matches!(held.stage, Stage::Asked(_)))
    }

    /// The window that is chosen.
    pub fn chosen(&self) -> Option<&W> {
        self.held.as_ref().and_then(|held| held.windows.get(held.place()))
    }

    /// The panel is asked for at `now_ns`, if it is not yet.
    pub fn ask(&mut self, now_ns: u64) -> Vec<Do<W>> {
        let Some(held) = &mut self.held else { return Vec::new() };
        if !matches!(held.stage, Stage::Waits(Some(_))) {
            return Vec::new();
        }
        held.stage = Stage::Asked(now_ns.saturating_add(HANGS_NS));
        held.said = held.steps;
        vec![Do::Hold(held.key, held.steps)]
    }

    /// The fingers have the choice `by` windows further on, or a key that the
    /// person chose has.
    pub fn step(&mut self, by: i32, now_ns: u64) -> Vec<Do<W>> {
        let Some(held) = &mut self.held else { return Vec::new() };
        held.step(by);
        self.tell(now_ns)
    }

    /// desktopd is told of the choice, once its panel is there: it opens one
    /// for each time it is asked before.
    fn tell(&mut self, now_ns: u64) -> Vec<Do<W>> {
        let Some(held) = &mut self.held else { return Vec::new() };
        match held.stage {
            Stage::Waits(_) => self.ask(now_ns),
            Stage::Shows if held.said != held.steps => {
                held.said = held.steps;
                vec![Do::Hold(held.key, held.steps)]
            }
            Stage::Asked(_) | Stage::Shows => Vec::new(),
        }
    }

    /// The key of Linux code `code`, which is no modifier, went down at
    /// `now_ns`, with Shift held or not, while the keys are the switch's. As
    /// one that switches between the windows it goes `on` as many. Returns
    /// whether it is the panel's, and what is to be done before the panel has
    /// it.
    pub fn key(
        &mut self,
        (code, shift): (u16, bool),
        on: Option<i32>,
        now_ns: u64,
    ) -> (bool, Vec<Do<W>>) {
        let Some(held) = &mut self.held else { return (false, Vec::new()) };
        let (waits, heard) = (matches!(held.stage, Stage::Waits(_)), held.is_heard());
        let tab = matches!(code, KEY_TAB | KEY_GRAVE);
        if let Some(on) = on.filter(|_| !(heard && tab)) {
            return (false, self.step(on, now_ns));
        }
        if code == KEY_ESC {
            // The panel closes by itself, if it is there to have the key.
            let shows = heard && held.stage == Stage::Shows;
            let done = self.cancel();
            let done = done.filter(|_| !shows).map(Do::Cancel);
            return (shows, done.into_iter().collect());
        }
        let (before, back) = (held.steps, if shift { -1 } else { 1 });
        let on = if self.from_the_right { -1 } else { 1 };
        match code {
            KEY_TAB | KEY_GRAVE => held.step(back),
            KEY_RIGHT => held.step(on),
            KEY_LEFT => held.step(-on),
            KEY_HOME => held.choose(0),
            KEY_END => held.choose(held.windows.len() - 1),
            _ => {}
        }
        if waits && tab || !heard {
            // The panel opens with that step made, or is told of it.
            return (false, self.tell(now_ns));
        }
        let done = if waits {
            held.stage = Stage::Asked(now_ns.saturating_add(HANGS_NS));
            vec![Do::Hold(held.key, before)]
        } else {
            Vec::new()
        };
        // The panel makes the step itself once it has the key.
        held.said = match code {
            KEY_HOME | KEY_END => held.steps,
            _ => held.said.saturating_add(held.steps.saturating_sub(before)),
        };
        (true, done)
    }

    /// desktopd's panel has the keyboard, and the keys that were kept for it.
    pub fn shows(&mut self) -> Vec<Do<W>> {
        let Some(held) = &mut self.held else { return Vec::new() };
        if !matches!(held.stage, Stage::Asked(_)) {
            return Vec::new();
        }
        held.stage = Stage::Shows;
        let on = held.said != held.steps;
        held.said = held.steps;
        on.then(|| Do::Hold(held.key, held.steps)).into_iter().collect()
    }

    /// What holds the switch lets go: what is chosen is to show.
    pub fn let_go(&mut self) -> Vec<Do<W>> {
        let Some(held) = self.held.take() else { return Vec::new() };
        let Some(chosen) = held.windows.get(held.place()).cloned() else { return Vec::new() };
        match held.stage {
            Stage::Waits(_) => vec![Do::Show(chosen)],
            Stage::Asked(_) => vec![Do::Cancel(held.key), Do::Show(chosen)],
            Stage::Shows => vec![Do::LetGo(held.key, chosen)],
        }
    }

    /// Nothing is to come of the switch: the session is locked or not in
    /// front, the fingers came back, or the person went elsewhere. Returns
    /// the key that desktopd was asked with, which is to hear of it.
    pub fn cancel(&mut self) -> Option<Key> {
        let held = self.held.take()?;
        matches!(held.stage, Stage::Asked(_) | Stage::Shows).then_some(held.key)
    }

    /// Something else was done with the windows in its place, as by desktopd,
    /// whose panel has been told what to do: it is over.
    pub fn over(&mut self) {
        self.held = None;
    }

    /// windowd's list has the switch from here on.
    pub fn list(&mut self) -> Vec<Do<W>> {
        let Some(held) = self.held.take() else { return Vec::new() };
        let at = held.place();
        vec![Do::List(held.windows, at, held.by)]
    }

    /// desktopd does not answer, or is gone: windowd's list goes on for it if
    /// the panel was asked for.
    pub fn lost(&mut self) -> Vec<Do<W>> {
        let asked = self.held.as_ref().filter(|_| self.is_for_panel()).map(|held| held.key);
        let Some(key) = asked else { return Vec::new() };
        let mut done = vec![Do::Cancel(key)];
        done.extend(self.list());
        done
    }

    /// When something is due of it, on the monotonic clock: the panel is
    /// asked for, or is to be there.
    pub fn due(&self) -> Option<u64> {
        match self.held.as_ref()?.stage {
            Stage::Waits(until) => until,
            Stage::Asked(until) => Some(until),
            Stage::Shows => None,
        }
    }

    /// It is `now_ns`.
    pub fn tick(&mut self, now_ns: u64) -> Vec<Do<W>> {
        if self.due().is_none_or(|due| due > now_ns) {
            return Vec::new();
        }
        if self.is_for_panel() { self.lost() } else { self.ask(now_ns) }
    }

    /// Only the windows that are `there` are chosen from any more. What was
    /// after a chosen one that is gone has its place, as in the panel. With
    /// none left it is over, as [`Switch::cancel`] says.
    pub fn keep(&mut self, there: impl Fn(&W) -> bool) -> Option<Key> {
        let held = self.held.as_mut()?;
        if held.windows.iter().all(&there) {
            return None;
        }
        let gone_before = |at: usize| held.windows[..at].iter().filter(|w| !there(w)).count();
        let place = held.place();
        let chosen = place - gone_before(place);
        let present = held.present.filter(|at| there(&held.windows[*at]));
        let present = present.map(|at| at - gone_before(at));
        held.windows.retain(there);
        if held.windows.is_empty() {
            return self.cancel();
        }
        held.present = present;
        held.choose(chosen.min(held.windows.len() - 1));
        held.said = held.steps;
        None
    }
}

#[cfg(test)]
mod tests;
