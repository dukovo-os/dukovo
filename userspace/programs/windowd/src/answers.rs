// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which programs answer, and which do not.
//!
//! A program that is stuck draws no more and hears nothing, and to the
//! person its window looks like any other. windowd asks each program
//! whether it is there (`xdg_wm_base.ping`) when the person turns to a
//! window of its: gives it the keyboard, presses it or closes it. A desktop
//! at rest asks nobody. One question waits for a program at a time, however
//! often the person presses.
//!
//! A program that has not answered [`PATIENCE_NS`] after it was asked is
//! stuck, and all of its windows say so ([`crate::windows`]) until it
//! answers. A program under a debugger, one that was stopped and one that
//! never answers a ping are the same to the person, and to windowd.
//!
//! A program that stands still reads nothing of what it is told either, and
//! what is told fills its connection. One whose connection is full is cut
//! off, and its unsaved work is lost with it. The pointer alone tells that
//! much, a thousand moves a second, so a program is asked once it was told
//! [`MOVES_ASK`] of them, and hears of no more than [`MOVES_MOST`] until it
//! answers ([`Answers::holds`]). Then it hears where the pointer is.
//!
//! What asks has no clock: the time a question waits counts from the first
//! time [`Answers::due`] is asked after it, which the desktop does before it
//! next waits.

use std::cell::Cell;

use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::shell::xdg::{ShellClient, ToplevelSurface};

/// How long a program has to answer.
pub const PATIENCE_NS: u64 = 5_000_000_000;

/// How much later than it was due windowd may look before it takes it that
/// it was held up itself, as while the machine slept: the programs' answers
/// may wait to be read then, and each has a moment more.
const LATE_NS: u64 = 500_000_000;

/// After how many moves of the pointer a program is asked whether it is there.
const MOVES_ASK: u32 = 64;

/// How many moves of the pointer a program is told of that has not answered: a
/// quarter of a second of the quickest mouse's. A move takes up to 60 bytes,
/// and the connection holds 64 KiB.
const MOVES_MOST: u32 = 320;

/// The moves of the pointer that a program was told of since it answered.
#[derive(Debug)]
struct Moved {
    program: ClientId,
    /// The surface that the pointer was on first: gone with its program.
    on: WlSurface,
    moves: u32,
}

/// A program that was asked and has not answered.
#[derive(Debug)]
struct Asked {
    program: ClientId,
    /// The object it was asked through.
    through: ShellClient,
    /// When it was asked, on the monotonic clock, once that is known.
    since_ns: Cell<Option<u64>>,
    /// When it is stuck if it has not answered.
    until_ns: Cell<u64>,
    stuck: bool,
}

/// The programs that were asked and have not answered: one entry for a
/// program, so no more than are connected.
#[derive(Debug, Default)]
pub struct Answers {
    waits: Vec<Asked>,
    moved: Vec<Moved>,
    /// The latest time that was heard of.
    now_ns: Cell<u64>,
}

impl Answers {
    /// Asks the program of `toplevel` whether it is there, unless a question
    /// waits for it already.
    pub fn ask(&mut self, toplevel: &ToplevelSurface) {
        let Some(client) = toplevel.wl_surface().client() else { return };
        let (program, through) = (client.id(), toplevel.client());
        if self.waits.iter().any(|asked| asked.program == program)
            || through.send_ping(SERIAL_COUNTER.next_serial()).is_err()
        {
            return;
        }
        let (since_ns, until_ns) = (Cell::new(None), Cell::new(u64::MAX));
        self.waits.push(Asked { program, through, since_ns, until_ns, stuck: false });
    }

    /// The program that `through` is an object of has answered.
    pub fn answered(&mut self, through: &ShellClient) {
        let Answers { waits, moved, .. } = self;
        waits.retain(|asked| {
            let waits = asked.through != *through;
            if !waits {
                moved.retain(|moved| moved.program != asked.program);
            }
            waits
        });
    }

    /// The program of `on` is told of a move of the pointer there. Returns
    /// whether it is to be asked if it is there.
    pub fn moved(&mut self, on: &WlSurface) -> bool {
        let Some(program) = on.client().map(|client| client.id()) else { return false };
        let at = self.moved.iter().position(|moved| moved.program == program);
        let at = at.unwrap_or_else(|| {
            self.moved.push(Moved { program: program.clone(), on: on.clone(), moves: 0 });
            self.moved.len() - 1
        });
        self.moved[at].moves = self.moved[at].moves.saturating_add(1);
        self.moved[at].moves >= MOVES_ASK
            && !self.waits.iter().any(|asked| asked.program == program)
    }

    /// Whether the program of `on` is told of no more moves until it answers.
    pub fn holds(&self, on: &WlSurface) -> bool {
        // Most of the time nothing waits, and nobody is looked up.
        !self.waits.is_empty()
            && on.client().map(|client| client.id()).is_some_and(|program| {
                self.waits.iter().any(|asked| asked.program == program)
                    && self
                        .moved
                        .iter()
                        .any(|moved| moved.program == program && moved.moves >= MOVES_MOST)
            })
    }

    /// Forgets the programs that are gone.
    pub fn prune(&mut self) {
        self.waits.retain(|asked| asked.through.alive());
        self.moved.retain(|moved| moved.on.is_alive());
    }

    /// When a program that was asked is next stuck, on the monotonic clock,
    /// if one may be. It is `now_ns`.
    pub fn due(&self, now_ns: u64) -> Option<u64> {
        self.now_ns.set(self.now_ns.get().max(now_ns));
        for asked in self.waits.iter().filter(|asked| asked.since_ns.get().is_none()) {
            asked.since_ns.set(Some(now_ns));
            asked.until_ns.set(now_ns.saturating_add(PATIENCE_NS));
        }
        self.waits.iter().filter(|asked| !asked.stuck).map(|asked| asked.until_ns.get()).min()
    }

    /// It is `now_ns`: the programs that had long enough to answer are
    /// stuck. Returns whether another one is.
    pub fn tick(&mut self, now_ns: u64) -> bool {
        self.due(now_ns);
        let mut another = false;
        for asked in self.waits.iter_mut().filter(|asked| !asked.stuck) {
            let until = asked.until_ns.get();
            if now_ns >= until.saturating_add(LATE_NS) {
                asked.until_ns.set(now_ns.saturating_add(LATE_NS / 2));
            } else if now_ns >= until {
                (asked.stuck, another) = (true, true);
            }
        }
        another
    }

    /// For how long the program `program` has not answered, in nanoseconds,
    /// if it is stuck.
    pub fn stuck_for(&self, program: &ClientId) -> Option<u64> {
        let asked = self.waits.iter().find(|asked| asked.stuck && asked.program == *program)?;
        Some(self.now_ns.get().saturating_sub(asked.since_ns.get()?))
    }

    /// Whether the program of `surface` is stuck.
    pub fn is_stuck(&self, surface: &impl Resource) -> bool {
        // Most of the time nothing waits, and nobody is looked up.
        !self.waits.is_empty()
            && surface.client().is_some_and(|client| self.stuck_for(&client.id()).is_some())
    }
}
