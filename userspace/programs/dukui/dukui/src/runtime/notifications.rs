// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notifications the app has posted (section 20.7 of the design):
//! which are kept, which wait for their time, and where a press of one
//! goes.

use std::time::Duration;

use super::{Address, Runtime};
use crate::chain::Chain;
use crate::command::AnyCommand;
use crate::notification::{Notice, NotifyCall};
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
}

#[derive(Default)]
pub(crate) struct Notifications {
    pub(crate) kept: Vec<Kept>,
    /// Those whose time has come since the host last asked, by number.
    due: Vec<u64>,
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
        notifications.kept.push(Kept { notice, owner, origin, shown: false, number });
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
        let notifications = &mut self.notifications;
        for kept in notifications.kept.iter_mut().filter(|kept| !kept.shown) {
            if kept.notice.at.instant().is_none_or(|at| at <= now) {
                kept.shown = true;
                notifications.due.push(kept.number);
            }
        }
    }

    /// The notifications whose time has come since this was last asked.
    pub(crate) fn take_due_notifications(&mut self) -> Vec<&Kept> {
        let due = std::mem::take(&mut self.notifications.due);
        self.notifications.kept.iter().filter(|kept| due.contains(&kept.number)).collect()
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
            entry.notice.buttons.retain(|(_, command)| alive(&**command));
            entry.notice.default_action.take_if(|command| !alive(&**command));
            // A reply's command is not made yet, so only a living poster
            // takes one.
            entry.notice.reply = None;
        }
        self.notifications.kept = kept;
    }

    /// The person presses the notification numbered `number`: its `button`,
    /// or itself. It is over then. Returns whether that sent a command.
    #[cfg(feature = "testing")]
    pub(crate) fn press_notification(&mut self, number: u64, button: Option<usize>) -> bool {
        let Some(at) = self.notifications.kept.iter().position(|kept| kept.number == number) else {
            return false;
        };
        let mut kept = self.notifications.kept.remove(at);
        let command = match button {
            Some(button) if button < kept.notice.buttons.len() => {
                Some(kept.notice.buttons.remove(button).1)
            }
            Some(_) => None,
            None => kept.notice.default_action.take(),
        };
        self.send_of_person(kept.owner, command)
    }

    /// The person answers the notification numbered `number` with `text`.
    /// Returns whether it took a reply.
    #[cfg(feature = "testing")]
    pub(crate) fn reply_to_notification(&mut self, number: u64, text: String) -> bool {
        let Some(at) = self.notifications.kept.iter().position(|kept| kept.number == number) else {
            return false;
        };
        let kept = self.notifications.kept.remove(at);
        let command = kept.notice.reply.map(|make| make(text));
        self.send_of_person(kept.owner, command)
    }

    #[cfg(feature = "testing")]
    fn send_of_person(&mut self, owner: Address, command: Option<Box<dyn AnyCommand>>) -> bool {
        let Some(command) = command else { return false };
        let Some(to) = self.taker(owner, &*command) else { return false };
        self.send(to, command, Origin::Person);
        true
    }
}
