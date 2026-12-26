// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The runtime's side of subscriptions (section 18.2 of the design): it
//! reads what each component and model asks for, starts what is new,
//! stops what is gone, and sends the commands the timers and the system's
//! changes make.
//!
//! Each such command begins a chain of the app's own and is a group of
//! its own in the batch. A timer that starts fires in the batch that
//! started it, before the frame, so what shows the time never shows
//! without it: [`Runtime::queue_first_ticks`].
//!
//! A subscription holds what its owner's `subscriptions` read as it was
//! made. When a model that was read changes, the owner is asked again
//! before the batch ends, so no command is made of what is gone.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::shell::ShellEvent;

use super::{Queued, Runtime, reach};
use crate::chain::{Chain, ChainAge};
use crate::command::AnyCommand;
use crate::context::{self, Reads};
use crate::ids::Address;
use crate::inspector::record::{SystemValue, Via};
use crate::subscription::{Delivery, ErasedSubscription, SubscriptionIdentity, What};
use crate::system_event::SystemEvent;
use crate::time::settings::{Began, time_settings};
use crate::{DateTime, Origin, log, system};

/// How many times one batch builds views for timers its own views
/// started: a component made by each tick would otherwise hold it for
/// ever. What is left waits for the next batch.
pub(super) const TICK_ROUNDS: usize = 8;

/// The system's changes the subscribers have yet to hear, and who they
/// are, in the order they subscribed.
#[derive(Default)]
pub(super) struct Listeners {
    subscribed: Vec<(Address, SubscriptionIdentity)>,
    events: VecDeque<SystemEvent>,
    /// What the window server told the desktop.
    shell: VecDeque<ShellEvent>,
    /// The owners whose subscriptions were made of a model or a part they
    /// read, which are few.
    readers: BTreeSet<Address>,
}

impl Listeners {
    /// Passes over what the subscribers have yet to hear, while a recording
    /// says what they heard.
    pub(super) fn pass_over(&mut self) {
        self.events.clear();
        self.shell.clear();
    }
}

/// A command a subscription made, and what it may hold something of: what
/// `make` read, and what the subscription is made of.
pub(super) struct Made {
    command: Box<dyn AnyCommand>,
    reads: Reads,
    /// Something of that changed since the subscription was made: the age
    /// of the chains before the batch that changed it.
    outdated: Option<ChainAge>,
}

impl Made {
    /// The command, for `chain`, which has met all that it holds.
    pub(super) fn within(self, chain: &Chain) -> Box<dyn AnyCommand> {
        chain.note_reads(&self.reads);
        if let Some(age) = self.outdated {
            chain.reach_back(age);
        }
        self.command
    }
}

impl Runtime {
    /// Reads `owner`'s subscriptions again, starts the new ones and stops
    /// those that are gone; one that stays keeps running with its new
    /// `make` and options. One to a model the runtime does not know is not
    /// kept, so the next read starts it if the model is there by then.
    pub(super) fn read_subscriptions(&mut self, owner: Address) {
        context::start_reads();
        let new = match owner {
            Address::Instance(instance) => {
                reach(&mut self.roots, &self.instances, instance, |component| {
                    component.subscriptions()
                })
            }
            Address::Model(model) => self.model(model).map(|model| model.subscriptions()),
        };
        let reads = context::stop_reads();
        let Some(mut new) = new else { return };
        new.retain(|subscription| {
            let known = match subscription.identity.what {
                What::Changes(model) | What::ChangedKeys(model) => self.models.contains_key(&model),
                _ => true,
            };
            if !known {
                log::debug(format_args!(
                    "{} follows a model that has ended",
                    self.type_name(owner)
                ));
            }
            known
        });
        let Some(old) = self.replace_subscriptions(owner, &new, &reads) else { return };
        for subscription in &old {
            if !new.iter().any(|kept| kept.identity == subscription.identity) {
                self.unsubscribe(owner, &subscription.identity);
            }
        }
        for subscription in new {
            if old.iter().any(|kept| kept.identity == subscription.identity) {
                self.keep_subscription(owner, &subscription, &reads);
                continue;
            }
            if subscription.source.is_some() {
                self.start_flow(owner, &subscription, &reads);
                continue;
            }
            let (identity, options) = (subscription.identity, subscription.options);
            match identity.what {
                What::Changes(model) | What::ChangedKeys(model) => {
                    if let Some(source) = self.models.get_mut(&model) {
                        source.subscribers.push((owner, identity));
                    }
                }
                What::Every(_) | What::At(_) | What::After(_) => {
                    self.timers.start(owner, identity, options, self.now);
                }
                What::System | What::Shell => self.listeners.subscribed.push((owner, identity)),
                What::Frames => self.follow_frames(owner, identity, options),
                What::Stream | What::Service(_) | What::Watch(_) => {}
            }
        }
    }

    /// Keeps `new`, which were made of `reads`, as what `owner` asks for,
    /// and gives what it asked for before. None once it has ended.
    fn replace_subscriptions(
        &mut self,
        owner: Address,
        new: &[ErasedSubscription],
        reads: &Reads,
    ) -> Option<Vec<ErasedSubscription>> {
        let (subscriptions, made_of, outdated) = match owner {
            Address::Instance(instance) => {
                let found = self.instances.get_mut(&instance)?;
                (&mut found.subscriptions, &mut found.subscription_reads, &mut found.outdated)
            }
            Address::Model(model) => {
                let entry = self.models.get_mut(&model)?;
                (&mut entry.subscriptions, &mut entry.subscription_reads, &mut entry.outdated)
            }
        };
        *outdated = None;
        made_of.clone_from(reads);
        if reads.is_empty() {
            self.listeners.readers.remove(&owner);
        } else {
            self.listeners.readers.insert(owner);
        }
        Some(std::mem::replace(subscriptions, new.to_vec()))
    }

    /// `owner` ended, and its subscriptions with it.
    pub(super) fn forget_subscriptions(&mut self, owner: Address) {
        self.listeners.readers.remove(&owner);
    }

    /// `changed`, a model or a component, changed: the subscriptions of
    /// every other owner that were made of it are read again before the
    /// batch ends.
    pub(super) fn outdate_subscriptions(&mut self, changed: Address) {
        let before = self.batch_age.saturating_sub(1);
        for &reader in self.listeners.readers.iter().filter(|reader| **reader != changed) {
            let (reads, outdated) = match reader {
                Address::Instance(instance) => {
                    let Some(found) = self.instances.get_mut(&instance) else { continue };
                    (&found.subscription_reads, &mut found.outdated)
                }
                Address::Model(model) => {
                    let Some(entry) = self.models.get_mut(&model) else { continue };
                    (&entry.subscription_reads, &mut entry.outdated)
                }
            };
            if reads.has(changed) {
                outdated.get_or_insert(before);
            }
        }
    }

    /// Since when the subscriptions of `owner` hold what changed: the age
    /// of the chains before the batch that changed it.
    fn outdated(&self, owner: Address) -> Option<ChainAge> {
        match owner {
            Address::Instance(instance) => self.instances.get(&instance)?.outdated,
            Address::Model(model) => self.models.get(&model)?.outdated,
        }
    }

    /// Reads again the subscriptions that were made of what changed in the
    /// batch, and that no view read since.
    pub(super) fn reread_outdated(&mut self) {
        let readers = self.listeners.readers.iter().copied();
        let outdated: Vec<Address> =
            readers.filter(|&reader| self.outdated(reader).is_some()).collect();
        for owner in outdated {
            self.read_subscriptions(owner);
        }
    }

    /// `subscription` was asked for before: it takes the options it is
    /// asked for with now, by a look that read `reads`.
    fn keep_subscription(
        &mut self,
        owner: Address,
        subscription: &ErasedSubscription,
        reads: &Reads,
    ) {
        match subscription.identity.what {
            What::Every(_) | What::At(_) | What::After(_) => {
                self.timers.keep(owner, &subscription.identity, subscription.options, self.now);
            }
            What::Frames => {
                self.keep_frames(owner, &subscription.identity, subscription.options);
            }
            What::Stream | What::Service(_) | What::Watch(_) => {
                self.keep_flow(owner, subscription, reads);
            }
            _ => {}
        }
    }

    pub(super) fn unsubscribe(&mut self, owner: Address, identity: &SubscriptionIdentity) {
        let others = |(subscriber, kept): &(Address, SubscriptionIdentity)| {
            *subscriber != owner || kept != identity
        };
        match identity.what {
            What::Changes(model) | What::ChangedKeys(model) => {
                if let Some(source) = self.models.get_mut(&model) {
                    source.subscribers.retain(others);
                }
            }
            What::Every(_) | What::At(_) | What::After(_) => self.timers.stop(owner, identity),
            What::System | What::Shell => self.listeners.subscribed.retain(others),
            What::Frames => self.leave_frames(owner, identity),
            What::Stream | What::Service(_) | What::Watch(_) => self.stop_flow(owner, identity),
        }
    }

    /// `subscriber`'s subscription `identity`, as last asked for.
    pub(super) fn subscription(
        &self,
        subscriber: Address,
        identity: &SubscriptionIdentity,
    ) -> Option<&ErasedSubscription> {
        let subscriptions = match subscriber {
            Address::Instance(instance) => &self.instances.get(&instance)?.subscriptions,
            Address::Model(model) => &self.models.get(&model)?.subscriptions,
        };
        subscriptions.iter().find(|subscription| subscription.identity == *identity)
    }

    /// What `subscriber`'s subscription `identity` makes for `delivery`,
    /// with the subscription's latest `make`.
    pub(super) fn make(
        &self,
        subscriber: Address,
        identity: &SubscriptionIdentity,
        delivery: Delivery,
    ) -> Option<Made> {
        let make = &self.subscription(subscriber, identity)?.make;
        let (command, mut reads) = context::reads_of(|| make(delivery));
        reads.add(self.subscription_reads(subscriber)?);
        Some(Made { command: command?, reads, outdated: self.outdated(subscriber) })
    }

    /// What `owner`'s subscriptions were made of when last read.
    fn subscription_reads(&self, owner: Address) -> Option<&Reads> {
        match owner {
            Address::Instance(instance) => {
                self.instances.get(&instance).map(|found| &found.subscription_reads)
            }
            Address::Model(model) => self.models.get(&model).map(|entry| &entry.subscription_reads),
        }
    }

    /// A system value changed that subscriptions may be made of: those no
    /// view that is built again reads are read now, the models' and the
    /// hidden windows'.
    fn reread_subscriptions(&mut self) {
        let models = self.models.keys().copied().map(Address::Model);
        let unseen = self.instances.iter().filter(|(_, found)| self.is_hidden(found.window));
        let unseen = unseen.map(|(id, _)| Address::Instance(*id));
        let owners: Vec<Address> = models.chain(unseen).collect();
        for owner in owners {
            self.read_subscriptions(owner);
        }
    }

    /// `value` changed: every view is built again, and the subscriptions
    /// read, as either may have read it.
    pub(crate) fn system_changed(&mut self, value: SystemValue) {
        self.rebuild_every_view(value);
        self.reread_subscriptions();
    }

    /// Has the subscribers of `system::events` hear `event` in the next
    /// batch.
    pub(crate) fn tell_of_system(&mut self, event: SystemEvent) {
        if !self.listeners.events.contains(&event) {
            self.listeners.events.push_back(event);
        }
    }

    /// Has the subscribers of `shell::events` hear `event` in the next
    /// batch.
    pub(crate) fn tell_of_shell(&mut self, event: ShellEvent) {
        self.listeners.shell.push_back(event);
    }

    /// Who listens to `what`: the system or the desktop's window server.
    fn listening(&self, what: &What) -> Vec<(Address, SubscriptionIdentity)> {
        let subscribed = self.listeners.subscribed.iter();
        subscribed.filter(|(_, identity)| identity.what == *what).cloned().collect()
    }

    /// Takes in what `began` says differs from the last batch, and that
    /// the clock was set if it was.
    pub(super) fn take_time(&mut self, began: Began) {
        let set = std::mem::take(&mut self.clock_set) || began.zone;
        if set {
            self.timers.clock_changed();
            self.flows_try_now();
            self.tell_of_system(SystemEvent::ClockChanged);
        }
        if let Some(day) = began.day {
            self.tell_of_system(SystemEvent::DayChanged(day));
        }
        if set || began.changed() {
            self.system_changed(SystemValue::Time);
        }
    }

    /// The clock was set: the next batch counts every timer from the new
    /// time.
    pub(crate) fn clock_was_set(&mut self) {
        self.clock_set = true;
    }

    /// Queues the commands of the system's changes, of what the desktop was
    /// told and of the timers whose time has come.
    pub(super) fn queue_subscriptions(&mut self) {
        while let Some(event) = self.listeners.events.pop_front() {
            for (owner, identity) in self.listening(&What::System) {
                self.queue_made(owner, &identity, Delivery::System(event.clone()));
            }
        }
        while let Some(event) = self.listeners.shell.pop_front() {
            for (owner, identity) in self.listening(&What::Shell) {
                self.queue_made(owner, &identity, Delivery::Shell(event.clone()));
            }
        }
        self.turn_flows();
        self.queue_ticks();
    }

    fn queue_ticks(&mut self) {
        let (now, zone) = (self.now, time_settings().zone());
        let mut timers = std::mem::take(&mut self.timers);
        let due = timers.due(now, zone, |owner| {
            self.window_of(owner).is_none_or(|window| !self.is_hidden(window))
        });
        self.timers = timers;
        for (owner, identity) in due {
            self.queue_made(owner, &identity, Delivery::Time(now));
        }
    }

    /// Queues the first ticks of the timers the batch's views started, and
    /// says whether there were any, for the views to be built once more.
    pub(super) fn queue_first_ticks(&mut self) -> bool {
        let new = self.timers.has_new();
        if new {
            self.queue_ticks();
        }
        new
    }

    /// Queues the command `owner`'s subscription `identity` makes for
    /// `delivery`, in a group of its own and a chain of the app's own, or of
    /// the person's for a key they pressed.
    pub(super) fn queue_made(
        &mut self,
        owner: Address,
        identity: &SubscriptionIdentity,
        delivery: Delivery,
    ) {
        let via = match &delivery {
            Delivery::Time(_) => Via::Timer,
            Delivery::Shell(ShellEvent::Key(_)) => Via::Shortcut,
            Delivery::System(_) | Delivery::Shell(_) => Via::System,
            Delivery::Frame(_) => Via::Frame,
            Delivery::Item(_) | Delivery::Connection(_) => Via::Stream,
            Delivery::Change(_) => Via::App,
        };
        let origin = match &delivery {
            Delivery::Shell(ShellEvent::Key(_)) => Origin::Person,
            _ => Origin::App,
        };
        let Some(made) = self.make(owner, identity, delivery) else { return };
        self.note_heard(owner, &*made.command, via, origin.is_person());
        let chain = Chain::begun(origin, &*made.command);
        let command = made.within(&chain);
        self.input.push_back(vec![Queued {
            window: self.window_of(owner),
            reports: true,
            via,
            ..Queued::new(owner, command, Arc::new(chain))
        }]);
    }

    /// The next moment of the wall clock at which the app has work: a
    /// timer's or a held task's, or the end of the person's day.
    pub(crate) fn wakes_at(&mut self) -> DateTime {
        let now = (self.clock)();
        let midnight = now.checked_add(self.midnight_after(now)).unwrap_or(now);
        self.next_moment(now).map_or(midnight, |next| next.min(midnight))
    }

    /// The next moment after `now` at which a timer fires, a stream tries
    /// again or a held task starts, if one will.
    fn next_moment(&mut self, now: DateTime) -> Option<DateTime> {
        if self.is_still() {
            return None;
        }
        let timers = self.timers.next(now, system::power().spares());
        timers.into_iter().chain(self.next_flow()).chain(self.tasks.held_until()).min()
    }

    /// How long until that moment, if there is one.
    pub(crate) fn timer_in(&mut self) -> Option<Duration> {
        let now = (self.clock)();
        self.next_moment(now).map(|next| next.since(now))
    }
}
