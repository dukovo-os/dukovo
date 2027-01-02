// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's sleep and its end at the screens. Sleep (ADR 1183): the
//! lid, idle, the sleep key, the power menu and the power button ask Spark
//! for it, and sessiond gets the screens ready for every sleep, whoever
//! asked.
//!
//! Before one, the session the person works in locks if they have it lock
//! when the lid closes, the programs of every session are told and have
//! [`GRACE`] to act on it, and the screens turn off. After one, the screens
//! turn on if the person woke the machine. Otherwise they stay off, and
//! idle puts it back to sleep.
//!
//! Before the machine shuts down, whoever asked, every session signs out
//! and nobody may hold it (ADR 1129): the programs are told while every
//! service runs yet, and Spark goes on once the last session has ended, or
//! after [`SHUT_DOWN_MOST`].
//!
//! An almost empty battery is dealt with here as well: the person is told,
//! and [`CRITICAL_WAIT`] seconds later the machine shuts down or sleeps,
//! unless it is plugged in by then.

use ::display::loan::reader::Speech;
use ::display::screen_link::{Rest, Said};
use session_screens::view::PowerItem;
use spark_api::power::{Event, Reply, Sleep, Woken};

use crate::link::Link;
use crate::power::{LidClose, PowerButton};
use crate::sessions::{Locks, Number, Phase};
use crate::spark::{Heard, Spark};
use crate::{SECOND, Sessiond, idle};

/// How long the programs have from when they are told of a sleep, in
/// nanoseconds.
const GRACE: u64 = SECOND / 2;

/// The longest a sleep waits for the front to come back from a session and
/// for a window server to read what it is told, in nanoseconds.
const READY_MOST: u64 = 2 * SECOND;

/// The longest a shutdown waits for the sessions to end, in nanoseconds. A
/// session has [`FORCED_WITHIN`](crate::sessions::FORCED_WITHIN) of it.
const SHUT_DOWN_MOST: u64 = 9 * SECOND;

/// How many seconds after the person is told of an almost empty battery the
/// machine rests.
const CRITICAL_WAIT: u32 = 60;

/// What the person at sessiond's own screens reads when a sleep they asked
/// for did not come.
const STAYS_AWAKE: &str = "This computer did not go to sleep. The log says why.";

/// A sleep Spark told of.
#[derive(Clone, Copy, Debug)]
struct Falling {
    /// When it was told.
    since: u64,
    /// Whether the screens were off already.
    was_dark: bool,
    /// Whether Spark was told that the machine may sleep.
    ready: bool,
}

/// What sessiond keeps of the machine's sleep.
#[derive(Debug)]
pub struct Sleeping {
    pub spark: Spark,
    falling: Option<Falling>,
    /// Until when the machine, which is about to shut down, waits for the
    /// sessions to end.
    shuts_down: Option<u64>,
    /// Whether the lid is closed.
    lid_closed: bool,
    /// Idle asks for no sleep before this time, as it just did or as the
    /// machine is to shut down for its battery.
    awake_until: u64,
    /// When an almost empty battery has the machine rest, if it is counted.
    critical_at: Option<u64>,
    /// Whether the window servers were last told of a machine on battery,
    /// and of one that saves power.
    told_power: (bool, bool),
}

impl Sleeping {
    /// Watches the machine's sleep from `now` on, and its power button if
    /// that does something else than shut the machine down.
    pub fn watch(button: PowerButton, now: u64) -> Sleeping {
        Sleeping {
            spark: Spark::watch(button != PowerButton::ShutDown, now),
            falling: None,
            shuts_down: None,
            lid_closed: false,
            awake_until: 0,
            critical_at: None,
            told_power: (false, false),
        }
    }

    /// The power button does what `button` says from `now` on.
    pub fn set_button(&mut self, button: PowerButton, now: u64) {
        self.spark.set_button(button != PowerButton::ShutDown, now);
    }

    /// Idle asks for no sleep before this time.
    pub fn awake_until(&self) -> u64 {
        self.awake_until
    }

    /// When there is something to do of itself, as of `now`.
    pub fn due(&self, now: u64) -> Option<u64> {
        let falling = self.falling.filter(|falling| !falling.ready);
        let ready = falling.map(|falling| looks_at(falling.since, now));
        let due = [self.spark.due(), self.critical_at, ready, self.shuts_down];
        due.into_iter().flatten().min()
    }
}

/// When, from `now` on, time alone may let the machine sleep, which it was
/// told of at `since` ([`may_sleep`]).
fn looks_at(since: u64, now: u64) -> u64 {
    since + if now < since + GRACE { GRACE } else { READY_MOST }
}

/// When Spark is told that the machine may sleep, which it was told of at
/// `since`: once the screens are `ready`, but not before the programs had
/// their time.
fn may_sleep(since: u64, ready: bool, now: u64) -> bool {
    now >= since + if ready { GRACE } else { READY_MOST }
}

/// Whether the screens turn on after a sleep `woke` ended: when the person
/// woke the machine, or when it did not sleep and they were on before.
fn lights_up(woke: Option<Woken>, was_dark: bool) -> bool {
    match woke {
        Some(Woken::Key | Woken::Lid | Woken::PowerButton) => true,
        Some(Woken::Timer | Woken::Battery | Woken::System) => false,
        None => !was_dark,
    }
}

impl Sessiond {
    /// What closing the lid does now.
    fn lid_does(&self) -> LidClose {
        let power = &self.settings.power;
        if self.battery.on_battery() { power.lid_close_on_battery } else { power.lid_close }
    }

    /// Whether the machine is only awake for a moment: its lid is closed,
    /// which has it sleep.
    pub fn sleeps_closed(&self) -> bool {
        self.sleeping.lid_closed
            && self.lid_does() == LidClose::Sleep
            && self.display.screens().len() <= 1
    }

    /// The lid closed, for `closed`, or opened, at `now` (section 4.19).
    /// Opening it turns the screens on. Closing it does as session.toml(5)
    /// has it: with `sleep`, nothing while another screen shows, as the
    /// person works on that one. The window servers hear it too.
    pub fn lid(&mut self, closed: bool, now: u64) {
        self.sleeping.lid_closed = closed;
        let said = Said::Lid { closed };
        for link in self.links.values_mut() {
            link.say(&said);
        }
        eprintln!("sessiond: the lid {}", if closed { "closed" } else { "opened" });
        if !closed {
            // The person is back: idle counts from here, and a sleep on its
            // way is called off, as the lid no longer wakes the machine.
            self.last_input = self.last_input.max(now);
            self.sleeping.spark.call_off();
            if self.sessions.dark() {
                self.screens_on(now);
            }
            return;
        }
        let sleeps = self.sleeps_closed();
        if !sleeps && self.lid_does() != LidClose::Lock {
            return;
        }
        self.lock_for("the lid", now);
        if !self.sessions.dark() {
            eprintln!("sessiond: the lid turns the screens off");
            self.screens_off(now);
        }
        if sleeps {
            self.sleep("the lid", now);
        }
    }

    /// Locks the session the person works in, if they have it lock when the
    /// lid closes, for `why` at `now`.
    fn lock_for(&mut self, why: &str, now: u64) {
        let working =
            self.sessions.chosen().and_then(|number| self.sessions.get(number)).filter(|session| {
                // A session signing out locks too: the person may cancel
                // the sign-out once they are back.
                session.locking.lock_on_lid && !session.locked && session.phase != Phase::Ending
            });
        if let Some(number) = working.map(|session| session.number) {
            eprintln!("sessiond: {why} locks session {number}");
            let done = self.sessions.lock(number, Locks::AtOnce, now);
            self.perform(done, now);
        }
    }

    /// Asks for a sleep, as `why` has it, at `now`.
    pub fn sleep(&mut self, why: &str, now: u64) {
        self.ask_sleep(why, false, now);
    }

    /// Asks for a sleep because nobody uses the machine, at `now`. A program
    /// that holds the machine awake refuses it, and idle asks again later;
    /// it does not keep a machine awake whose lid is closed.
    pub fn sleep_idle(&mut self, now: u64) {
        self.sleeping.awake_until = now + u64::from(idle::SLEEP_AGAIN) * SECOND;
        self.ask_sleep("idle", !self.sleeps_closed(), now);
    }

    /// Session `number`'s window server heard the sleep key at `now`, which
    /// counts while that session is in front.
    pub fn sleep_key(&mut self, number: Number, now: u64) {
        if self.sessions.front() == Some(number) {
            self.sleep("the sleep key", now);
        } else {
            eprintln!("sessiond: session {number} asked for sleep while behind");
        }
    }

    /// The percent of the battery that wakes the machine: what is almost
    /// empty, if it shuts the machine down. If it has the machine sleep, the
    /// battery is to last as long as it can.
    fn low(&self) -> u32 {
        let power = &self.settings.power;
        if power.at_critical == Rest::ShutDown { u32::from(power.critical) } else { 0 }
    }

    fn ask_sleep(&mut self, why: &str, idle: bool, now: u64) {
        eprintln!("sessiond: {why} puts the machine to sleep");
        if let Err(why) = self.sleeping.spark.sleep(Sleep { for_seconds: None, idle }) {
            self.stays_awake(&why, now);
        }
    }

    /// The machine did not sleep as sessiond asked, because of `why`.
    fn stays_awake(&mut self, why: &str, now: u64) {
        eprintln!("sessiond: the machine stays awake: {why}");
        if self.sessions.shows_own() && !self.sessions.dark() {
            self.ui.tell(STAYS_AWAKE.to_owned(), now + 10 * SECOND);
            self.dirty = true;
        }
    }

    /// What Spark said by `now`.
    pub fn heard_spark(&mut self, now: u64) {
        for heard in self.sleeping.spark.heard(now) {
            match heard {
                Heard::Event(Event::Sleep) => self.falls_asleep(now),
                Heard::Event(Event::Woke(woke)) => self.woke(woke, now),
                Heard::Event(Event::ShutDown) => self.shuts_down(now),
                Heard::Event(Event::Button) => {
                    self.sleeping.spark.reply(Reply::Taken);
                    if self.settings.power.button == PowerButton::Sleep {
                        self.sleep("the power button", now);
                    } else {
                        eprintln!("sessiond: the power button does nothing here");
                    }
                }
                Heard::Refused(why) => self.stays_awake(&why, now),
            }
        }
    }

    /// The machine is about to sleep, at `now`.
    fn falls_asleep(&mut self, now: u64) {
        let was_dark = self.sessions.dark();
        self.sleeping.falling = Some(Falling { since: now, was_dark, ready: false });
        self.lock_for("sleep", now);
        for link in self.links.values_mut() {
            link.say(&Said::Sleep);
        }
        // At a text console the kernel alone has the screens off.
        if !was_dark && self.sessions.stacked() {
            self.screens_off(now);
        }
    }

    /// Tells Spark that the machine may sleep, once it may. A sleep nobody
    /// asked for is called off if the person has used the machine since.
    pub fn ready_to_sleep(&mut self, now: u64) {
        let told = !self.links.values().any(Link::writes);
        let ready = told && self.sessions.lent().is_none();
        let Some(falling) = &mut self.sleeping.falling else { return };
        if falling.ready || !may_sleep(falling.since, ready, now) {
            return;
        }
        falling.ready = true;
        let since = falling.since;
        if self.sleeping.spark.sleeps_idle() {
            self.read_last_input();
            if self.last_input > since {
                return self.sleeping.spark.call_off();
            }
        }
        self.sleeping.spark.reply(Reply::Ready { low: self.low() });
    }

    /// The machine is about to power off, restart or halt, at `now`: every
    /// session ends first.
    fn shuts_down(&mut self, now: u64) {
        let (sessions, names): (Vec<Number>, Vec<&str>) =
            self.sessions.all().map(|session| (session.number, session.name.as_str())).unzip();
        if !names.is_empty() {
            eprintln!("sessiond: the machine shuts down: signing out {}", names.join(", "));
        }
        self.sleeping.shuts_down = Some(now + SHUT_DOWN_MOST);
        // The machine goes as Spark was asked last, not as the person at a
        // session's secure screen chose before.
        self.going = None;
        for number in sessions {
            self.end_session(number, now);
        }
    }

    /// Tells Spark that the machine may shut down, once every session has
    /// ended or the time for it is over at `now`.
    pub fn ready_to_shut_down(&mut self, now: u64) {
        let Some(by) = self.sleeping.shuts_down else { return };
        let left = self.sessions.all().count();
        if left > 0 && now < by {
            return;
        }
        if left > 0 {
            eprintln!("sessiond: the machine shuts down with sessions open: {left}");
        }
        self.sleeping.shuts_down = None;
        self.sleeping.spark.reply(Reply::Ready { low: 0 });
    }

    /// The machine is awake again at `now`: why, and after how many seconds,
    /// if it slept at all.
    fn woke(&mut self, woke: Option<(Woken, u64)>, now: u64) {
        let was_dark = self.sleeping.falling.take().is_some_and(|falling| falling.was_dark);
        let seconds = woke.map_or(0, |(_, seconds)| u32::try_from(seconds).unwrap_or(u32::MAX));
        for link in self.links.values_mut() {
            link.say(&Said::Wake(seconds));
        }
        if let Some((woken, seconds)) = woke {
            eprintln!("sessiond: awake after {seconds} s of sleep, woken by {}", woken.words());
            // Idle counts from here.
            self.last_input = self.last_input.max(now);
        }
        let lights = lights_up(woke.map(|(woken, _)| woken), was_dark);
        if lights && !self.sleeps_closed() && self.sessions.dark() {
            self.screens_on(now);
        }
        self.heard_battery(now);
    }

    /// Tells the window servers whether the machine runs on its battery and
    /// whether it saves power, if either changed.
    pub fn tell_power(&mut self) {
        let (on_battery, saving) = (self.battery.on_battery(), self.saving.is_on());
        let told = std::mem::replace(&mut self.sleeping.told_power, (on_battery, saving));
        if told != (on_battery, saving) {
            if told.1 != saving {
                let how = if saving { "saves power" } else { "saves power no more" };
                eprintln!("sessiond: the machine {how}");
            }
            for link in self.links.values_mut() {
                link.say(&Said::Power { on_battery, saving });
            }
        }
    }

    /// Begins to count when the battery is almost empty at `now`, and stops
    /// when it no longer is.
    pub fn watch_critical(&mut self, now: u64) {
        let power = self.settings.power;
        match (self.battery.almost_empty(power.critical), self.sleeping.critical_at) {
            (Some(percent), None) => {
                eprintln!(
                    "sessiond: the battery is almost empty: {percent}%; {} in {CRITICAL_WAIT} s",
                    power.at_critical.word()
                );
                let at = now + u64::from(CRITICAL_WAIT) * SECOND;
                self.sleeping.critical_at = Some(at);
                // The person hears of it, and the machine then has its time
                // to shut down, without idle putting it to sleep.
                let over = at + u64::from(idle::SLEEP_AGAIN) * SECOND;
                self.sleeping.awake_until = self.sleeping.awake_until.max(over);
                for number in self.links.keys().copied().collect::<Vec<_>>() {
                    self.tell_critical(number, now);
                }
                let words = supplies::words::critical(
                    percent,
                    power.at_critical == Rest::Sleep,
                    CRITICAL_WAIT,
                );
                let words = format!("{}. {}", words.title, words.body);
                if self.sessions.shows_own() && self.read_out.is_on() {
                    self.borrowed.say(Speech::Now(words.clone()));
                }
                self.ui.tell(words, at);
                self.dirty = true;
            }
            (None, Some(_)) => {
                eprintln!("sessiond: the battery is no longer almost empty");
                self.sleeping.critical_at = None;
                self.ui.untell();
                self.dirty = true;
            }
            _ => {}
        }
    }

    /// Tells session `number`'s window server at `now` that the battery is
    /// almost empty, if that is counted.
    pub fn tell_critical(&mut self, number: Number, now: u64) {
        let power = self.settings.power;
        if let Some(at) = self.sleeping.critical_at
            && let Some(percent) = self.battery.almost_empty(power.critical)
            && let Some(link) = self.links.get_mut(&number)
        {
            let seconds = u32::try_from(at.saturating_sub(now).div_ceil(SECOND));
            let seconds = seconds.unwrap_or(CRITICAL_WAIT);
            link.say(&Said::BatteryCritical { percent, rest: power.at_critical, seconds });
        }
    }

    /// The machine shuts down or sleeps, once an almost empty battery was
    /// counted to the end at `now` and still is.
    pub fn rest_if_critical(&mut self, now: u64) {
        if self.sleeping.critical_at.is_none_or(|at| at > now) {
            return;
        }
        self.heard_battery(now);
        if self.sleeping.critical_at.take().is_none() {
            return;
        }
        match self.settings.power.at_critical {
            Rest::ShutDown => self.power(PowerItem::ShutDown, None, now),
            Rest::Sleep => self.sleep("the almost empty battery", now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_have_their_time_and_a_window_server_that_hangs_holds_nothing_up_for_long() {
        let since = 7 * SECOND;
        assert!(!may_sleep(since, true, since));
        assert!(may_sleep(since, true, since + GRACE));
        assert!(!may_sleep(since, false, since + GRACE));
        assert!(may_sleep(since, false, since + READY_MOST));
        // It is looked at when time may have changed the answer, and never
        // at a time that is over.
        assert_eq!(looks_at(since, since), since + GRACE);
        assert_eq!(looks_at(since, since + GRACE), since + READY_MOST);
        // Spark waits for longer than that.
        const { assert!(READY_MOST < spark_api::power::READY_WITHIN * SECOND) };
    }

    #[test]
    fn a_session_that_hangs_is_ended_before_spark_shuts_the_machine_down() {
        const { assert!(crate::sessions::FORCED_WITHIN < SHUT_DOWN_MOST) };
        const { assert!(SHUT_DOWN_MOST < spark_api::power::SHUT_DOWN_WITHIN * SECOND) };
    }

    #[test]
    fn the_screens_turn_on_for_the_person_and_stay_off_for_the_machine() {
        for woken in Woken::ALL {
            let person = matches!(woken, Woken::PowerButton | Woken::Lid | Woken::Key);
            assert_eq!(lights_up(Some(woken), false), person, "{woken:?}");
            assert_eq!(lights_up(Some(woken), true), person, "{woken:?}");
        }
        // A sleep that was called off leaves them as they were.
        assert!(lights_up(None, false));
        assert!(!lights_up(None, true));
    }
}
