// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app as it was after a step, which the inspector's line of time asks
//! for: the program that shows started once more, which does what was done
//! up to that step and stands still there.
//!
//! For each step there is a copy of its own, which takes the place of the
//! one before once it has a picture, so that nothing flickers. While one
//! comes, the last step asked for waits. The copies end with the program
//! they are copies of.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Instant;

use app_watch::alive::Heard;
use dukui_host::wire::{Say, Tell};
use dukui_host::{Input, Room};

use super::{PLAYS_MOST, Runs};
use crate::session::scene::{Scene, cut};

/// A step of what was done, and the file it is written down in.
type Step = (PathBuf, u64);

/// The copies that show the app as it was.
pub struct Past<R> {
    /// The step asked for since the copy that comes was started.
    wants: Option<Step>,
    comes: Option<Coming<R>>,
    shows: Option<Copy<R>>,
    /// The room in the window that shows them, once there is one.
    room: Option<Room>,
    /// How often what shows changed.
    changes: u64,
}

struct Copy<R> {
    number: u64,
    /// It ends with this. The window only borrows it.
    runs: Arc<R>,
    scene: Scene,
}

/// A copy that is on its way.
struct Coming<R> {
    copy: Copy<R>,
    /// When it takes too long.
    until: Instant,
    /// What the app is told once the copy shows, which did what was done.
    played: Option<Tell>,
}

/// A copy of the app, for the window that shows it.
pub struct Shown<'a, R> {
    /// Its number, which is another for each step.
    pub number: u64,
    /// What it shows.
    pub scene: &'a Scene,
    /// The program, for as long as it runs.
    pub runs: Weak<R>,
}

impl<R> Default for Past<R> {
    fn default() -> Past<R> {
        Past { wants: None, comes: None, shows: None, room: None, changes: 0 }
    }
}

impl<R: Runs> Past<R> {
    /// The copy that shows, if there is one.
    pub fn shown(&self) -> Option<Shown<'_, R>> {
        let Copy { number, runs, scene } = self.shows.as_ref()?;
        Some(Shown { number: *number, scene, runs: Arc::downgrade(runs) })
    }

    /// How often what shows changed: a window that knows this number shows
    /// it as it is.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// The window of the copies has this much room.
    pub fn has_room(&mut self, room: Room) {
        if self.room.replace(room) != Some(room) {
            self.tell(&Tell::Input(Input::Room(room)));
        }
    }

    /// Tells every copy.
    pub(super) fn tell(&self, tell: &Tell) {
        let comes = self.comes.as_ref().map(|coming| &coming.copy);
        for copy in self.shows.iter().chain(comes) {
            copy.runs.tell(tell.clone());
        }
    }

    /// The app asks for how it was after `step` of what is written down in
    /// `file`.
    pub(super) fn ask(&mut self, file: PathBuf, step: u64) {
        self.wants = Some((file, step));
    }

    /// The step to start a copy for, unless one is on its way.
    pub(super) fn wanted(&mut self) -> Option<Step> {
        self.wants.take_if(|_| self.comes.is_none())
    }

    /// The copy `runs` was started with `number` at `now` for the step last
    /// `wanted`. It is told `around`, and has the room there is or, before
    /// there is a window for it, the room `first`.
    pub(super) fn comes(
        &mut self,
        (number, runs): (u64, R),
        (file, step): Step,
        around: impl IntoIterator<Item = Tell>,
        first: Option<Room>,
        now: Instant,
    ) {
        runs.tell(Tell::Past { file, step });
        if let Some(room) = self.room.or(first) {
            runs.tell(Tell::Input(Input::Room(room)));
        }
        around.into_iter().for_each(|tell| runs.tell(tell));
        // There is room for its first picture.
        runs.tell(Tell::Painted);
        let copy = Copy { number, runs: Arc::new(runs), scene: Scene::default() };
        self.comes = Some(Coming { copy, until: now + PLAYS_MOST, played: None });
    }

    /// Hears what the copy `number` said, and gives what the app is told of
    /// it.
    pub(super) fn hear(&mut self, number: u64, heard: Heard) -> Option<Tell> {
        if self.comes.as_ref().is_some_and(|coming| coming.copy.number == number) {
            return self.hear_coming(heard);
        }
        let shows = self.shows.as_mut().filter(|copy| copy.number == number)?;
        self.changes += 1;
        match heard {
            Heard::Painted(painted) => shows.scene.paint(&painted),
            // It stands still, and wants nothing done.
            Heard::Said(said) => _ = shows.scene.hear(said),
            Heard::Ended(_) => {
                self.shows = None;
                // One that comes shows the app again.
                return self.comes.is_none().then_some(Tell::PastClosed);
            }
        }
        None
    }

    fn hear_coming(&mut self, heard: Heard) -> Option<Tell> {
        let coming = self.comes.as_mut()?;
        match heard {
            Heard::Painted(painted) => coming.copy.scene.paint(&painted),
            Heard::Said(Say::Played { kept: 0, stopped: Some(why), .. }) => {
                return Some(self.fail(&why));
            }
            Heard::Said(Say::Played { kept, stopped, differs, .. }) => {
                let stopped = stopped.map(|why| cut(&why));
                coming.played = Some(Tell::PastShows { kept, stopped, differs });
            }
            Heard::Said(said) => _ = coming.copy.scene.hear(said),
            Heard::Ended(ended) => return Some(self.fail(&ended.how)),
        }
        if coming.copy.scene.picture.is_empty() {
            return None;
        }
        let told = coming.played.take()?;
        self.shows = self.comes.take().map(|coming| coming.copy);
        self.changes += 1;
        Some(told)
    }

    /// Ends all copies over `why`, which the app is told: the one that shows
    /// is of another step than the last asked for.
    pub(super) fn fail(&mut self, why: &str) -> Tell {
        self.end();
        Tell::PastFailed(cut(why))
    }

    /// Ends all copies.
    pub(super) fn end(&mut self) {
        (self.wants, self.comes) = (None, None);
        if self.shows.take().is_some() {
            self.changes += 1;
        }
    }

    /// When [`Past::time`] is to be called, if nothing is heard before.
    pub(super) fn wakes_at(&self) -> Option<Instant> {
        self.comes.as_ref().map(|coming| coming.until)
    }

    /// Goes on without a copy that takes longer than it may, and gives what
    /// the app is told of it.
    pub(super) fn time(&mut self, now: Instant) -> Option<Tell> {
        self.wakes_at().filter(|until| *until <= now)?;
        Some(self.fail(&io::Error::from(io::ErrorKind::TimedOut).to_string()))
    }
}
