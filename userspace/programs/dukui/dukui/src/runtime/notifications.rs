// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notifications the app has posted (section 20.7 of the design):
//! which are kept, which wait for their time, and where a press of one
//! goes.

use std::time::Duration;

use super::{Address, Runtime};
use crate::chain::Chain;
use crate::command::AnyCommand;
use crate::notification::{Notice, NotifyCall, UNNAMED};
use crate::{DateTime, Origin, log};

/// The most notifications kept that have shown; past it, the oldest is
/// forgotten, and a press of it does nothing.
const MOST_SHOWN: usize = 256;

/// The most kept that wait for their time, apart from those that have
/// shown, so that none of those takes a reminder's place.
const MOST_WAITING: usize = 4096;

/// The longest the loop sleeps toward a notification's time, so that a
/// clock set forward, or a machine that slept, shows it soon after.
const LONGEST_SLEEP: Duration = Duration::from_secs(60);

/// A notification the app posted.
pub(crate) struct Kept {
    pub(crate) notice: Notice,
    /// Who posted it, and runs what its buttons send.
    pub(crate) owner: Address,
    /// Whom the "At X's client's request" line names; the person or the
    /// app for a notification with no such line.
    pub(crate) origin: Origin,
    /// Whether its time has come.
    pub(crate) shown: bool,
    /// Its number in the order posted, which tells two of one key, or of
    /// none, apart.
    pub(crate) number: u64,
    /// The key notifyd keeps it by: the app's, or one DukUI made up for
    /// one that answers can come to.
    pub(crate) wire: Option<String>,
}

/// What waits to be told to notifyd, in order.
pub(crate) enum Outgoing {
    /// The notification of this number.
    Post(u64),
    /// The withdrawal of this key.
    Withdraw(String),
}

#[derive(Default)]
pub(crate) struct Notifications {
    pub(crate) kept: Vec<Kept>,
    /// What the host has not told notifyd yet, `MOST_WAITING` at most.
    outgoing: Vec<Outgoing>,
    posted: u64,
}

impl Runtime {
    /// Carries out what `owner`'s command or `start` asked in `chain`.
    pub(super) fn apply_notifications(
        &mut self,
        owner: Address,
        chain: &Chain,
        calls: Vec<NotifyCall>,
    ) {
        for call in calls {
            match call {
                NotifyCall::Post(notice) => self.post(owner, chain, *notice),
                NotifyCall::Withdraw(key) => {
                    self.notifications.kept.retain(|kept| kept.notice.key.as_ref() != Some(&key));
                    self.notifications.tell(Outgoing::Withdraw(key.wire()));
                }
            }
        }
    }

    fn post(&mut self, owner: Address, chain: &Chain, notice: Notice) {
        let origin = self.asked_by(chain);
        let notifications = &mut self.notifications;
        if notice.key.is_some() {
            notifications.kept.retain(|kept| kept.notice.key != notice.key);
        }
        notifications.posted += 1;
        let number = notifications.posted;
        let answerable =
            !notice.buttons.is_empty() || notice.default_action.is_some() || notice.reply.is_some();
        let wire = notice.key.as_ref().map(crate::NotificationKey::wire).or_else(|| {
            // The process and the instant keep it from taking the place of
            // one of an earlier run.
            let run = format!("{}:{}", std::process::id(), self.now);
            answerable.then(|| format!("{UNNAMED}{run}:{number}"))
        });
        notifications.kept.push(Kept { notice, owner, origin, shown: false, number, wire });
        notifications.tell(Outgoing::Post(number));
        self.show_due_notifications();
        self.forget_oldest(true, MOST_SHOWN);
        self.forget_oldest(false, MOST_WAITING);
    }

    /// Forgets the oldest notifications past `most` of those that have
    /// `shown`, or of those that wait for their time.
    fn forget_oldest(&mut self, shown: bool, most: usize) {
        let kept = &mut self.notifications.kept;
        let count = kept.iter().filter(|kept| kept.shown == shown).count();
        let mut past = count.saturating_sub(most);
        if past == 0 {
            return;
        }
        let which = if shown { "that have shown" } else { "that wait for their time" };
        log::info(format_args!(
            "the app keeps {most} notifications {which}; the oldest of them ({past}) are forgotten"
        ));
        kept.retain(|kept| {
            let forgotten = past > 0 && kept.shown == shown;
            past -= usize::from(forgotten);
            !forgotten
        });
    }

    /// Whom a notification posted in `chain` is said to be for: the chain's
    /// origin, or for a chain of the app's own that carries or met a mark of
    /// a client or a page, the mark's.
    fn asked_by(&mut self, chain: &Chain) -> Origin {
        let mut origin = chain.origin().clone();
        if origin == Origin::App
            && let Some(mark) = chain.carried().into_iter().next()
        {
            origin = mark.origin;
        }
        if origin == Origin::App {
            self.visit_marks(&mut chain.met(), &mut |_, mark| {
                if origin == Origin::App {
                    origin = mark.origin.clone();
                }
            });
        }
        origin
    }

    /// Marks as shown each notification whose time has come.
    pub(super) fn show_due_notifications(&mut self) {
        let now: DateTime = self.now;
        for kept in self.notifications.kept.iter_mut().filter(|kept| !kept.shown) {
            if kept.notice.at.instant().is_none_or(|at| at <= now) {
                kept.shown = true;
            }
        }
    }

    /// What was posted and withdrawn since this was last asked.
    pub(crate) fn take_outgoing_notifications(&mut self) -> Vec<Outgoing> {
        std::mem::take(&mut self.notifications.outgoing)
    }

    /// The kept notification of this number.
    pub(crate) fn notification(&self, number: u64) -> Option<&Kept> {
        self.notifications.kept.iter().find(|kept| kept.number == number)
    }

    /// How long until the next notification's time, for the loop's sleep.
    pub(crate) fn notification_due_in(&mut self) -> Option<Duration> {
        if self.is_still() {
            return None;
        }
        let now = (self.clock)();
        self.notifications
            .kept
            .iter()
            .filter(|kept| !kept.shown)
            .filter_map(|kept| kept.notice.at.instant())
            .map(|at| at.since(now).min(LONGEST_SLEEP))
            .min()
    }

    /// Where `command`, a button of a notification `owner` posted, runs
    /// now: in its poster, or when a component has ended, in a window of a
    /// component of the same commands.
    fn taker(&self, owner: Address, command: &dyn AnyCommand) -> Option<Address> {
        let lives = match owner {
            Address::Instance(instance) => self.instances.contains_key(&instance),
            Address::Model(model) => self.models.contains_key(&model),
        };
        if lives {
            return Some(owner);
        }
        self.window_running(command.as_any().type_id()).map(Address::Instance)
    }

    /// Withdraws the buttons that would now do nothing, after a component
    /// or a model ended.
    pub(super) fn drop_dead_buttons(&mut self, gone: Address) {
        let mut kept = std::mem::take(&mut self.notifications.kept);
        for entry in kept.iter_mut().filter(|entry| entry.owner == gone) {
            let alive = |command: &dyn AnyCommand| self.taker(gone, command).is_some();
            entry.notice.buttons.retain(|button| alive(&*button.command));
            entry.notice.default_action.take_if(|command| !alive(&**command));
            // A reply's command is not made yet, so only a living poster
            // takes one.
            entry.notice.reply = None;
        }
        self.notifications.kept = kept;
    }

    /// Forgets the notification of `key`, which the person closed.
    #[cfg(feature = "testing")]
    pub(crate) fn forget_notification(&mut self, key: &crate::NotificationKey) {
        self.notifications.kept.retain(|kept| kept.notice.key.as_ref() != Some(key));
    }

    /// The person pressed the notification notifyd keeps by `wire`: its
    /// button `action`, or with none itself. It is over then, unless it
    /// repeats. Returns whether that sent a command.
    pub(crate) fn press_notification(&mut self, wire: &str, action: Option<&str>) -> bool {
        let Some(at) = self.kept_by(wire) else { return false };
        let kept = &self.notifications.kept[at].notice;
        let command = match action {
            Some(action) => kept.buttons.iter().find(|button| button.id == action),
            None => None,
        };
        let command = match action {
            Some(_) => command.map(|button| button.command.clone_command()),
            None => kept.default_action.as_ref().map(|command| command.clone_command()),
        };
        let Some(command) = command else { return false };
        let owner = self.done_with(at);
        self.send_of_person(owner, command)
    }

    /// The person answered the notification notifyd keeps by `wire` with
    /// `text`. Returns whether that sent a command.
    pub(crate) fn reply_to_notification(&mut self, wire: &str, text: &str) -> bool {
        let Some(at) = self.kept_by(wire) else { return false };
        let Some(make) = self.notifications.kept[at].notice.reply.take() else { return false };
        let owner = self.done_with(at);
        self.send_of_person(owner, make(text.to_owned()))
    }

    fn kept_by(&self, wire: &str) -> Option<usize> {
        self.notifications.kept.iter().position(|kept| kept.wire.as_deref() == Some(wire))
    }

    /// Forgets the notification at `at`, unless it repeats, and returns who
    /// posted it.
    fn done_with(&mut self, at: usize) -> Address {
        let owner = self.notifications.kept[at].owner;
        if self.notifications.kept[at].notice.repeat.is_none() {
            self.notifications.kept.remove(at);
        }
        owner
    }

    fn send_of_person(&mut self, owner: Address, command: Box<dyn AnyCommand>) -> bool {
        let Some(to) = self.taker(owner, &*command) else { return false };
        self.send(to, command, Origin::Person);
        true
    }
}

impl Notifications {
    fn tell(&mut self, what: Outgoing) {
        // Without a way to notifyd, as before an app has a window, the
        // oldest makes room.
        if self.outgoing.len() == MOST_WAITING {
            self.outgoing.remove(0);
        }
        self.outgoing.push(what);
    }
}
