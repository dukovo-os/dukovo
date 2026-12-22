// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a chain met: the models, keys and components whose marks hold it,
//! and the marks a sender handed it.

use super::ages::ChainAge;
use super::{Mark, add_mark, stand_for};
use crate::ids::{InstanceId, ModelId};
use crate::key::ModelKey;

/// How many keys a chain names apart: past it, the chain meets every mark
/// of the models it names.
pub(super) const MOST_NAMED: usize = 256;

/// What a chain met: every mark of each of these models and components,
/// and the marks of these keys.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Met {
    pub(crate) models: Vec<ModelId>,
    /// Those of `models` that stand for keys the chain named, more than
    /// are told apart.
    pub(crate) named: Vec<ModelId>,
    pub(crate) instances: Vec<InstanceId>,
    pub(crate) keys: Vec<(ModelId, ModelKey)>,
    /// What a sender handed the chain.
    pub(crate) handed: Handed,
    /// The oldest of the chains that met them. What it met may have been
    /// removed since, and what it holds of it is still the client's.
    pub(crate) since: ChainAge,
}

/// The marks a chain of the app's own had met as the command that made a
/// sender ended, for the chains the sender's sends begin: copies, since
/// what is marked later is not what the sender's holder was given.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Handed {
    /// Those of the keys it named, and of the windows and parts it met.
    pub(crate) of_items: Vec<Mark>,
    /// Those of the models it read without naming a key.
    pub(crate) of_models: Vec<Mark>,
}

impl Handed {
    pub(crate) fn is_empty(&self) -> bool {
        self.of_items.is_empty() && self.of_models.is_empty()
    }

    pub(crate) fn marks_mut(&mut self) -> impl Iterator<Item = &mut Mark> {
        self.of_items.iter_mut().chain(&mut self.of_models)
    }

    fn add(&mut self, other: &Handed) {
        other.of_items.iter().for_each(|mark| add_mark(&mut self.of_items, mark.clone()));
        other.of_models.iter().for_each(|mark| add_mark(&mut self.of_models, mark.clone()));
    }

    fn covers(&self, other: &Handed) -> bool {
        other.of_items.iter().all(|mark| stand_for(&self.of_items, mark))
            && other.of_models.iter().all(|mark| stand_for(&self.of_models, mark))
    }
}

impl Default for Met {
    /// Nothing, met by no chain.
    fn default() -> Met {
        Met {
            models: Vec::new(),
            named: Vec::new(),
            instances: Vec::new(),
            keys: Vec::new(),
            handed: Handed::default(),
            since: ChainAge::MAX,
        }
    }
}

impl Met {
    pub(super) fn is_empty(&self) -> bool {
        self.models.is_empty()
            && self.instances.is_empty()
            && self.keys.is_empty()
            && self.handed.is_empty()
    }

    pub(super) fn add_model(&mut self, model: ModelId) {
        push_new(&mut self.models, model);
    }

    pub(super) fn add_instance(&mut self, instance: InstanceId) {
        push_new(&mut self.instances, instance);
    }

    /// More keys of `model` were named than are told apart.
    pub(super) fn add_named(&mut self, model: ModelId) {
        self.add_model(model);
        push_new(&mut self.named, model);
    }

    /// Whether a chain older than `age` met them.
    pub(crate) fn began_before(&self, age: ChainAge) -> bool {
        self.since < age
    }

    fn has_key(&self, model: ModelId, key: &ModelKey) -> bool {
        self.named.contains(&model) || self.keys.iter().any(|(m, k)| *m == model && k == key)
    }

    /// Past [`MOST_NAMED`] keys, the key's whole model is met.
    pub(super) fn add_key(&mut self, model: ModelId, key: &ModelKey) {
        if self.has_key(model, key) {
        } else if self.keys.len() < MOST_NAMED {
            self.keys.push((model, key.clone()));
        } else {
            self.add_named(model);
        }
    }

    pub(super) fn add(&mut self, other: &Met) {
        other.models.iter().for_each(|&model| self.add_model(model));
        other.named.iter().for_each(|&model| self.add_named(model));
        other.instances.iter().for_each(|&instance| self.add_instance(instance));
        other.keys.iter().for_each(|(model, key)| self.add_key(*model, key));
        self.handed.add(&other.handed);
        self.since = self.since.min(other.since);
    }

    pub(super) fn covers(&self, other: &Met) -> bool {
        self.since <= other.since
            && other.models.iter().all(|model| self.models.contains(model))
            && other.named.iter().all(|model| self.named.contains(model))
            && other.instances.iter().all(|instance| self.instances.contains(instance))
            && other.keys.iter().all(|(model, key)| self.has_key(*model, key))
            && self.handed.covers(&other.handed)
    }

    /// The part whose marks a chain of the app's own leaves on the keys it
    /// touches: the keys it named, and the windows and parts it met. What
    /// it read of a model without naming a key is no part of it, or a
    /// client's one change would spread to all the app writes.
    pub(crate) fn items(mut self) -> Met {
        self.models.clone_from(&self.named);
        self.handed.of_models.clear();
        self
    }
}

fn push_new<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}
