// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Subscriptions: inputs that last as long as the state says (section
//! 18.2 of the design).
//!
//! DukUI reads a component's or a model's `subscriptions` after it starts,
//! after each of its views (a model's after each command), compares the
//! list with the last, starts the new ones and stops those that are gone.
//! Two are the same when their kind, their place among the kind's entries
//! (or their `.key`) and their arguments that can be compared match; one
//! that stays the same keeps running and takes the new `make`.
//!
//! The kinds here are `changes` and `changed_keys`, which follow a model;
//! timers, watches, system events, services and streams join them later.

use std::fmt;
use std::hash::Hash;
use std::rc::Rc;

use crate::command::AnyCommand;
use crate::ids::ModelId;
use crate::key::{ElementKey, ModelKey};
use crate::log;
use crate::model::{Model, Shared};
use crate::{Changed, Commands, Keys};

/// The subscriptions a component or a model asks for now, for its commands
/// `C`. `subscriptions![..]` builds one, as do `Subscriptions::none()` and
/// `.add(..)`.
pub struct Subscriptions<C> {
    entries: Vec<Subscription<C>>,
}

/// One subscription: what it follows, and how it makes a command.
pub struct Subscription<C> {
    kind: SubscriptionKind,
    source: ModelId,
    key: Option<ElementKey>,
    make: Make<C>,
}

/// How a subscription makes its command from a model's change.
pub(crate) type Make<C> = Rc<dyn Fn(&Delivery) -> Option<C>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SubscriptionKind {
    Changes,
    ChangedKeys,
}

impl<C> Subscriptions<C> {
    /// No subscriptions.
    #[must_use]
    pub fn none() -> Subscriptions<C> {
        Subscriptions { entries: Vec::new() }
    }

    /// These and `subscription`, or these alone for `None`.
    #[must_use]
    #[expect(
        clippy::should_implement_trait,
        reason = "the name `subscriptions!` and every language share"
    )]
    pub fn add(mut self, subscription: impl Into<Option<Subscription<C>>>) -> Subscriptions<C> {
        self.entries.extend(subscription.into());
        self
    }
}

impl<C: Commands> Subscriptions<C> {
    /// The subscriptions without their command type, each with its
    /// identity. `owner` names the component or model in a panic.
    ///
    /// # Panics
    ///
    /// In a debug build, if two have the same identity: they need `.key`
    /// to tell them apart.
    pub(crate) fn erase(self, owner: &str) -> Vec<ErasedSubscription> {
        let mut places = [0_usize; 2];
        let mut erased: Vec<ErasedSubscription> = Vec::with_capacity(self.entries.len());
        for entry in self.entries {
            let place = &mut places[entry.kind as usize];
            let identity = SubscriptionIdentity {
                kind: entry.kind,
                source: entry.source,
                place: entry.key.is_none().then_some(*place),
                key: entry.key,
            };
            *place += 1;
            if erased.iter().any(|other| other.identity == identity) {
                log::bug(format_args!(
                    "{owner} asks for two subscriptions that are the same, {identity:?}: give each a `.key(..)`; \
                     the second is left out"
                ));
                continue;
            }
            let make = entry.make;
            erased.push(ErasedSubscription {
                identity,
                make: Rc::new(move |delivery| {
                    make(delivery).map(|command| Box::new(command) as Box<dyn AnyCommand>)
                }),
            });
        }
        erased
    }
}

impl<C> Subscription<C> {
    /// Tells this subscription apart from another that would be the same,
    /// such as two of one kind added in a loop, whose places move.
    #[must_use]
    pub fn key<K: Hash + Eq + fmt::Debug + 'static>(mut self, key: K) -> Subscription<C> {
        self.key = Some(ElementKey::new(key));
        self
    }
}

/// Builds [`Subscriptions`] from subscriptions and `Option`s of them;
/// `None` leaves one out.
#[macro_export]
macro_rules! subscriptions {
    ($($subscription:expr),* $(,)?) => {
        $crate::Subscriptions::none()$(.add($subscription))*
    };
}

/// Sends `command` after each change of `model`, before any view the
/// change rebuilds, in the chain of the command that changed it, for state
/// a component derives from the model.
pub fn changes<M: Model, C: Commands>(model: &Shared<M>, command: C) -> Subscription<C> {
    Subscription {
        kind: SubscriptionKind::Changes,
        source: model.id(),
        key: None,
        make: Rc::new(move |_| Some(command.clone())),
    }
}

/// Sends `make(change)` after each change of `model`, with the keys its
/// command touched, so the subscriber updates only those items.
pub fn changed_keys<M, K, C>(
    model: &Shared<M>,
    make: impl Fn(Changed<K>) -> C + 'static,
) -> Subscription<C>
where
    M: Model,
    K: Clone + Send + Sync + 'static,
    C: Commands,
{
    Subscription {
        kind: SubscriptionKind::ChangedKeys,
        source: model.id(),
        key: None,
        make: Rc::new(move |delivery: &Delivery| {
            if delivery.all {
                return Some(make(Changed::everything(delivery.own, delivery.undo)));
            }
            let keys: Keys<K> =
                delivery.keys.iter().filter_map(|key| key.downcast::<K>().cloned()).collect();
            if keys.len() != delivery.keys.len() {
                log::bug(format_args!(
                    "changed_keys of {} takes keys of type {}, but the model touched {:?}; \
                     the subscriber hears that everything changed",
                    std::any::type_name::<M>(),
                    std::any::type_name::<K>(),
                    delivery.keys
                ));
                return Some(make(Changed::everything(delivery.own, delivery.undo)));
            }
            Some(make(Changed::touched(keys, delivery.own, delivery.undo)))
        }),
    }
}

/// What a model's change hands a subscriber.
#[derive(Clone, Debug, Default)]
pub(crate) struct Delivery {
    pub(crate) all: bool,
    pub(crate) keys: Vec<ModelKey>,
    pub(crate) own: bool,
    pub(crate) undo: bool,
}

impl Delivery {
    /// Merges `other` into this, keeping each key once in the order first
    /// touched.
    pub(crate) fn merge(&mut self, other: Delivery) {
        self.all |= other.all;
        for key in other.keys {
            if !self.keys.contains(&key) {
                self.keys.push(key);
            }
        }
    }
}

/// What makes two subscriptions the same.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SubscriptionIdentity {
    pub(crate) kind: SubscriptionKind,
    pub(crate) source: ModelId,
    place: Option<usize>,
    key: Option<ElementKey>,
}

/// A subscription without its command type.
#[derive(Clone)]
pub(crate) struct ErasedSubscription {
    pub(crate) identity: SubscriptionIdentity,
    pub(crate) make: Make<Box<dyn AnyCommand>>,
}
