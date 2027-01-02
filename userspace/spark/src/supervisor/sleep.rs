// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The power socket (spark(8), ADR 1182): the machine's sleep, and the
//! presses of its power button, for a program that decides what they do.
//!
//! Spark alone holds the power capability, so every sleep goes through
//! here: `sleep` tells each watcher, waits until they are ready, puts the
//! machine to sleep, and once it is awake tells them again and answers. As
//! the kernel stops every program but Spark meanwhile, Spark waits in the
//! kernel for the machine to wake.
//!
//! Anyone may connect. Root and the graphical sign-in ask for a sleep and
//! watch; anyone may keep the machine awake while it works, which holds up
//! only a sleep nobody asked for, and may ask who does. Each user has a few
//! connections and all of them together leave some for root and the
//! sign-in, so that nobody can keep those out.
//!
//! A button press goes to the last watcher that asked for them. If it does
//! not take the press in time, as when it hangs, Spark powers the machine
//! off as it does when nobody watches: the button always works.
//!
//! The watchers also hear that the machine is about to shut down, before
//! the first service is stopped, so that the graphical sign-in signs out
//! the people at the screens first (ADR 1129).
//!
//! The words of the socket are [`spark_api::power`]'s, whose tests cover
//! them; the `power-sleep` boot test covers this file.

use alloc::format;
use alloc::string::String;

use libradix::abi::errors::Kernel;
use libradix::abi::file as file_abi;
use libradix::abi::power::{self, WakeReason};
use libradix::abi::process::{self, ClockKind};
use libradix::abi::startup::SLOT_PROCESS;
use radix_rt::{SYS, println};
use spark_api::power::{
    Event, Hold, Last, READY_WITHIN, Reply, Request, SHUT_DOWN_WITHIN, Sleep, Status, TAKEN_WITHIN,
    Woken, woke,
};

use super::read::Door;
use super::{CONNECTION_WAIT, Connection, SECOND, Supervisor, now};

/// The power socket, beneath the root, and its mode: anyone may write to
/// it, which connecting takes (unix(7)).
pub(super) const SOCKET: &str = "system/live/spark/power";
pub(super) const MODE: u16 = 0o666;

/// The most connections to it served at once, how many of them those that
/// are neither root's nor the sign-in's may take, and how many of those one
/// user may.
pub(super) const ROOM: usize = 24;
const ROOM_OF_OTHERS: usize = 16;
const ROOM_OF_ONE: usize = 4;

/// The service that may ask for a sleep and watch besides root: sessiond(8).
const SIGN_IN: &str = "sessiond";

/// The longest line a watcher answers with, and the most of Spark's lines
/// it may leave unread.
const REPLY_MOST: usize = 64;
const UNREAD_MOST: usize = 1024;

/// What a connection to the power socket stays open for.
#[derive(Debug)]
pub(super) enum Role {
    /// It asked for the sleep under way, and gets its answer afterwards.
    Sleeper,
    /// It hears of each sleep and of the shutdown, and of the button's
    /// presses if `button`.
    Watcher {
        button: bool,
        /// Whether the sleep or the shutdown under way waits for its
        /// `ready`.
        owes_ready: bool,
        /// Whether a press waits for its `taken`.
        owes_taken: bool,
    },
    /// It keeps the machine from sleeping by itself.
    Holder { who: String, why: String },
}

/// The machine's sleep: the one under way, and those that were.
#[derive(Debug, Default)]
pub(super) struct Sleeping {
    /// The sleep that waits for the watchers, and until when it does.
    falling: Option<(Sleep, u64)>,
    /// The percent of its battery that wakes it, the highest a watcher
    /// that got ready named, 0 for none.
    low: u32,
    /// When a press nobody has taken powers the machine off.
    pressed: Option<u64>,
    /// How often the machine slept, and its last sleep.
    sleeps: u64,
    last: Option<Last>,
}

impl Sleeping {
    /// When Spark must look again.
    pub(super) fn deadline(&self) -> Option<u64> {
        self.falling.as_ref().map(|(_, by)| *by).into_iter().chain(self.pressed).min()
    }
}

/// `reason` as the socket says it.
fn woken(reason: WakeReason) -> Woken {
    match reason {
        WakeReason::Timer => Woken::Timer,
        WakeReason::PowerButton => Woken::PowerButton,
        WakeReason::Lid => Woken::Lid,
        WakeReason::Key => Woken::Key,
        WakeReason::Battery => Woken::Battery,
        _ => Woken::System,
    }
}

/// `ns` as seconds, to the nearest, so that a sleep of ten seconds that
/// began a moment after it was asked for is one of ten.
fn whole_seconds(ns: u64) -> u64 {
    ns.saturating_add(SECOND / 2) / SECOND
}

/// The time of the clock `kind`, in nanoseconds.
fn clock(kind: ClockKind) -> u64 {
    process::clock(&SYS, SLOT_PROCESS, kind).map_or(0, |clock| clock.ns)
}

impl Supervisor {
    /// Whether process `peer`, acting for `user`, may put the machine to
    /// sleep and watch.
    fn may_sleep(&self, peer: u64, user: u32) -> bool {
        let sign_in = self.services.iter().find(|s| s.spec.name == SIGN_IN);
        user == 0 || (peer != 0 && sign_in.and_then(|s| s.state.pid()) == Some(peer))
    }

    /// Whether the power socket takes another connection of process `peer`,
    /// acting for `user`.
    pub(super) fn power_has_room(&self, peer: u64, user: u32) -> bool {
        if self.may_sleep(peer, user) {
            return true;
        }
        let others = || {
            self.connections
                .iter()
                .filter(|c| c.door == Door::Power && !self.may_sleep(c.peer, c.user))
        };
        others().count() < ROOM_OF_OTHERS
            && others().filter(|c| c.user == user).count() < ROOM_OF_ONE
    }

    /// Answers `request`, the first line of connection `index`, or keeps the
    /// connection for what it asked.
    pub(super) fn begin_power(&mut self, index: usize, request: &str) {
        let (peer, user) = (self.connections[index].peer, self.connections[index].user);
        let (answer, role) = match Request::parse(request) {
            Err(why) => (format!("error: {why}\n"), None),
            Ok(Request::Sleep(_) | Request::Watch { .. }) if !self.may_sleep(peer, user) => (
                String::from("error: only root and the graphical sign-in ask this of Spark\n"),
                None,
            ),
            Ok(Request::Sleep(asked)) => match self.fall_asleep(asked, peer) {
                Ok(()) => (String::new(), Some(Role::Sleeper)),
                Err(why) => (format!("error: {why}\n"), None),
            },
            Ok(Request::Watch { button }) => {
                let role = Role::Watcher { button, owes_ready: false, owes_taken: false };
                (String::from("ok: watching\n"), Some(role))
            }
            Ok(Request::Awake { who, why }) => {
                println!("spark: {who} keeps the machine awake: {why} (process {peer})");
                (String::from("ok: awake\n"), Some(Role::Holder { who, why }))
            }
            Ok(Request::Status) => (self.power_status().to_line(), None),
        };
        let connection = &mut self.connections[index];
        connection.request.clear();
        connection.answered = true;
        connection.out = answer.into_bytes();
        connection.until = now() + CONNECTION_WAIT;
        connection.role = role;
        self.write_answer(index);
    }

    /// Begins the sleep `asked`, by process `peer`: tells the watchers. Or
    /// says why the machine stays awake.
    fn fall_asleep(&mut self, asked: Sleep, peer: u64) -> Result<(), String> {
        if self.power.is_none() {
            return Err(String::from("the kernel gave Spark no power capability"));
        }
        if self.shutdown.is_some() {
            return Err(String::from("the machine is shutting down, or is set to"));
        }
        if self.sleep.falling.is_some() {
            return Err(String::from("the machine is going to sleep already"));
        }
        if asked.idle {
            let hold = self.connections.iter().find_map(|c| match &c.role {
                Some(Role::Holder { who, why }) => Some(format!("{who} keeps it awake: {why}")),
                _ => None,
            });
            if let Some(hold) = hold {
                return Err(hold);
            }
            if self.hooks.is_some() || self.running.is_some() {
                return Err(String::from("a program Spark runs for a request keeps it awake"));
            }
        }
        let idle = if asked.idle { "idle, " } else { "" };
        audit!("asked to put the machine to sleep, {idle}by process {peer}");
        self.sleep.falling = Some((asked, now() + READY_WITHIN * SECOND));
        self.sleep.low = 0;
        self.tell_watchers(Event::Sleep);
        Ok(())
    }

    /// Tells every watcher `event`. Each owes its `ready` from
    /// [`Event::Sleep`] until it answers or the machine woke, and from
    /// [`Event::ShutDown`] until it answers.
    fn tell_watchers(&mut self, event: Event) {
        for connection in &mut self.connections {
            if let Some(Role::Watcher { owes_ready, .. }) = &mut connection.role {
                *owes_ready = matches!(event, Event::Sleep | Event::ShutDown);
                connection.tell(event);
            }
        }
    }

    /// Tells the watchers that the machine is about to shut down; returns
    /// until when their word is waited for, or `time` with nobody to wait
    /// for.
    pub(super) fn tell_of_shutdown(&mut self, time: u64) -> u64 {
        self.tell_watchers(Event::ShutDown);
        if self.unready() == 0 { time } else { time + SHUT_DOWN_WITHIN * SECOND }
    }

    /// How many watchers owe their `ready`.
    pub(super) fn unready(&self) -> usize {
        let owes = |c: &&Connection| matches!(c.role, Some(Role::Watcher { owes_ready: true, .. }));
        self.connections.iter().filter(owes).count()
    }

    /// Reads what the client of connection `index`, which stays open, sent,
    /// and writes what it has not taken yet. A client that closes its end is
    /// gone, and what it asked for with it.
    pub(super) fn serve_power(&mut self, index: usize) {
        let connection = &mut self.connections[index];
        let mut buffer = [0u8; REPLY_MOST];
        match file_abi::read(&SYS, connection.file.slot(), file_abi::CURRENT, &mut buffer) {
            Ok(read) if read.count > 0 => {
                connection.request.extend_from_slice(&buffer[..read.count as usize]);
            }
            Err(status) if Kernel::from_status(status) == Some(Kernel::WouldBlock) => {}
            _ => {
                if let Some(Role::Holder { who, .. }) = &connection.role {
                    println!("spark: {who} no longer keeps the machine awake");
                }
                self.connections.remove(index);
                return;
            }
        }
        while let Some(end) = connection.request.iter().position(|&byte| byte == b'\n') {
            let line = String::from_utf8_lossy(&connection.request[..end]).into_owned();
            connection.request.drain(..=end);
            let Some(Role::Watcher { owes_ready, owes_taken, .. }) = &mut connection.role else {
                continue;
            };
            match Reply::parse(&line) {
                Some(Reply::Ready { low }) if *owes_ready => {
                    *owes_ready = false;
                    self.sleep.low = self.sleep.low.max(low);
                }
                Some(Reply::Taken) if *owes_taken => {
                    *owes_taken = false;
                    self.sleep.pressed = None;
                    audit!("the power button was pressed; process {} takes it", connection.peer);
                }
                _ => {}
            }
        }
        if connection.request.len() > REPLY_MOST {
            self.connections.remove(index);
        } else if connection.written < connection.out.len() {
            self.write_answer(index);
        }
    }

    /// Hands a press of the power button to the last watcher that asked for
    /// them; returns whether there is one.
    pub(super) fn hand_over_press(&mut self) -> bool {
        if self.sleep.pressed.is_some() {
            return true;
        }
        for connection in self.connections.iter_mut().rev() {
            if let Some(Role::Watcher { button: true, owes_taken, .. }) = &mut connection.role {
                *owes_taken = true;
                connection.tell(Event::Button);
                self.sleep.pressed = Some(now() + TAKEN_WITHIN * SECOND);
                return true;
            }
        }
        false
    }

    /// Moves the sleep under way on, and a press nobody took, as of `time`.
    pub(super) fn step_power(&mut self, time: u64) {
        if self.shuts_down().is_some() {
            // The machine ends as it was asked to before the press.
            self.sleep.pressed = None;
        }
        if let Some(by) = self.sleep.pressed {
            let owed = |role: &Role| matches!(role, Role::Watcher { owes_taken: true, .. });
            if by <= time || !self.connections.iter().any(|c| c.role.as_ref().is_some_and(owed)) {
                self.sleep.pressed = None;
                println!("spark: nobody took the press of the power button");
                self.power_off_now();
            }
        }
        let Some((asked, by)) = self.sleep.falling else { return };
        let asker = self.connections.iter().position(|c| matches!(c.role, Some(Role::Sleeper)));
        let Some(asker) = asker else {
            println!("spark: the machine stays awake: who asked for its sleep is gone");
            self.sleep.falling = None;
            return self.tell_watchers(Event::Woke(None));
        };
        if self.shutdown.is_some() {
            return self.stay_awake(asker, "the machine is shutting down");
        }
        let late = self.unready();
        if late > 0 && by > time {
            return;
        }
        if late > 0 {
            println!("spark: the machine sleeps without the word of {late} of its watchers");
        }
        self.sleep_now(asker, asked);
    }

    /// Puts the machine to sleep as `asked`, and once it is awake again
    /// tells the watchers and connection `asker`.
    fn sleep_now(&mut self, asker: usize, asked: Sleep) {
        let Some(slot) = self.power else { return };
        let until = asked.for_seconds.map_or(0, |seconds| {
            clock(ClockKind::Boottime).saturating_add(seconds.saturating_mul(SECOND))
        });
        let slept = match power::sleep(&SYS, slot, until, self.sleep.low) {
            Ok(slept) => slept,
            Err(status) => {
                let why = match Kernel::from_status(status) {
                    Some(Kernel::WouldBlock) => "a program did not stop within 10 seconds".into(),
                    Some(Kernel::NotSupported) => "this machine's clock does not stop".into(),
                    _ => format!("the kernel refused: {:#x}", status.0),
                };
                return self.stay_awake(asker, &why);
            }
        };
        let last = Last {
            woke_at: clock(ClockKind::Realtime) / SECOND,
            woken_by: woken(slept.reason),
            seconds: whole_seconds(slept.slept_ns),
            at_rest: whole_seconds(slept.stood_ns),
        };
        println!(
            "spark: awake after {} s of sleep, woken by {}",
            last.seconds,
            last.woken_by.words()
        );
        self.sleep.sleeps += 1;
        self.sleep.last = Some(last);
        self.end_sleep(
            asker,
            &woke(last.woken_by, last.seconds),
            Some((last.woken_by, last.seconds)),
        );
    }

    /// Gives up the sleep connection `asker` asked for, because of `why`.
    fn stay_awake(&mut self, asker: usize, why: &str) {
        println!("spark: the machine stays awake: {why}");
        self.end_sleep(asker, &format!("error: {why}\n"), None);
    }

    /// Answers connection `asker`'s sleep with `answer`, and tells the
    /// watchers what `woke` the machine, if it slept.
    fn end_sleep(&mut self, asker: usize, answer: &str, woke: Option<(Woken, u64)>) {
        self.sleep.falling = None;
        let connection = &mut self.connections[asker];
        connection.role = None;
        connection.out.extend_from_slice(answer.as_bytes());
        connection.until = now() + CONNECTION_WAIT;
        self.tell_watchers(Event::Woke(woke));
    }

    /// The answer to `status`.
    fn power_status(&self) -> Status {
        let holds = self.connections.iter().filter_map(|c| match &c.role {
            Some(Role::Holder { who, why }) => {
                Some(Hold { who: who.clone(), why: why.clone(), pid: c.peer, user: c.user })
            }
            _ => None,
        });
        Status { awake: holds.collect(), sleeps: self.sleep.sleeps, last: self.sleep.last }
    }
}

impl Connection {
    /// Tells its watcher `event`, once the socket takes it: the next turn of
    /// the loop writes it. A watcher that has left too much unread is let go
    /// instead, and closed at the end of the turn.
    fn tell(&mut self, event: Event) {
        self.out.extend_from_slice(format!("{event}\n").as_bytes());
        if self.out.len() - self.written > UNREAD_MOST {
            self.role = None;
            self.out.clear();
            self.written = 0;
            self.until = 0;
        }
    }
}
