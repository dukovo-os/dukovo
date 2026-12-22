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

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use super::{Queued, Runtime, reach};
use crate::chain::Chain;
use crate::command::AnyCommand;
use crate::context;
use crate::ids::{Address, ModelId};
use crate::inspector::record::{SystemValue, Via};
use crate::subscription::{Delivery, ErasedSubscription, SubscriptionIdentity, What};
use crate::system_event::SystemEvent;
use crate::time::settings::{Began, time_settings, until_midnight};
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
        let old = match owner {
            Address::Instance(instance) => self
                .instances
                .get_mut(&instance)
                .map(|found| (&mut found.subscriptions, &mut found.subscription_reads)),
            Address::Model(model) => self
                .models
                .get_mut(&model)
                .map(|entry| (&mut entry.subscriptions, &mut entry.subscription_reads)),
        };
        let Some((old, made_of)) = old else { return };
        made_of.clone_from(&reads);
        let old = std::mem::replace(old, new.clone());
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
                What::Every(_) | What::At(_) => {
                    self.timers.start(owner, identity, options, self.now);
                }
                What::System => self.listeners.subscribed.push((owner, identity)),
                What::Frames => self.follow_frames(owner, identity, options),
                What::Stream | What::Service(_) | What::Watch(_) => {}
            }
        }
    }

    /// `subscription` was asked for before: it takes the options it is
    /// asked for with now, by a look that read the models `reads`.
    fn keep_subscription(
        &mut self,
        owner: Address,
        subscription: &ErasedSubscription,
        reads: &[ModelId],
    ) {
        match subscription.identity.what {
            What::Every(_) | What::At(_) => {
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
            What::Every(_) | What::At(_) => self.timers.stop(owner, identity),
            What::System => self.listeners.subscribed.retain(others),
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

    /// The command `subscriber`'s subscription `identity` makes for
    /// `delivery`, with the subscription's latest `make`, and the models it
    /// may hold something of, which its chain has met: those `make` read,
    /// and those the subscription is made of.
    pub(super) fn make(
        &self,
        subscriber: Address,
        identity: &SubscriptionIdentity,
        delivery: Delivery,
    ) -> Option<(Box<dyn AnyCommand>, Vec<ModelId>)> {
        let make = &self.subscription(subscriber, identity)?.make;
        let (command, mut reads) = context::reads_of(|| make(delivery));
        reads.extend(self.subscription_reads(subscriber));
        Some((command?, reads))
    }

    /// The models `owner`'s subscriptions were made of when last read.
    fn subscription_reads(&self, owner: Address) -> &[ModelId] {
        match owner {
            Address::Instance(instance) => {
                self.instances.get(&instance).map_or(&[], |found| &found.subscription_reads)
            }
            Address::Model(model) => {
                self.models.get(&model).map_or(&[], |entry| &entry.subscription_reads)
            }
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

    /// Queues the commands of the system's changes and of the timers
    /// whose time has come.
    pub(super) fn queue_subscriptions(&mut self) {
        while let Some(event) = self.listeners.events.pop_front() {
            for (owner, identity) in self.listeners.subscribed.clone() {
                self.queue_made(owner, &identity, Delivery::System(event.clone()));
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
    /// `delivery`, in a chain of the app's own and a group of its own.
    pub(super) fn queue_made(
        &mut self,
        owner: Address,
        identity: &SubscriptionIdentity,
        delivery: Delivery,
    ) {
        let via = match &delivery {
            Delivery::Time(_) => Via::Timer,
            Delivery::System(_) => Via::System,
            Delivery::Frame(_) => Via::Frame,
            Delivery::Item(_) | Delivery::Connection(_) => Via::Stream,
            Delivery::Change(_) => Via::App,
        };
        let Some((command, reads)) = self.make(owner, identity, delivery) else { return };
        let chain = Chain::begun(Origin::App, &*command);
        chain.note_models(&reads);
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
        let midnight = now.checked_add(until_midnight(now)).unwrap_or(now);
        self.next_moment(now).map_or(midnight, |next| next.min(midnight))
    }

    /// The next moment after `now` at which a timer fires, a stream tries
    /// again or a held task starts, if one will.
    fn next_moment(&mut self, now: DateTime) -> Option<DateTime> {
        let timers = self.timers.next(now, system::power().spares());
        timers.into_iter().chain(self.next_flow()).chain(self.tasks.held_until()).min()
    }

    /// How long until that moment, if there is one.
    pub(crate) fn timer_in(&mut self) -> Option<Duration> {
        let now = (self.clock)();
        self.next_moment(now).map(|next| next.since(now))
    }
}
