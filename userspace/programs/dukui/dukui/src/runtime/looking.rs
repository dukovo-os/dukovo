// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The inspector's State panel (section 24.1 of the design): the app's
//! components and models with their subscriptions, its tasks, and the
//! threads of its pools.
//!
//! A line's key is the number of what it is of, which no other has: a
//! component's and a model's come from one count, and a task's, a
//! subscription's, a pool's and a group's are each in a range of their own.

use std::collections::HashMap;

use super::Runtime;
use crate::Text;
use crate::ids::{Address, InstanceId, ModelId};
use crate::inspector::record::short;
use crate::inspector::seen::{Fact, Key, Line, Outline, message};
use crate::pool::{self, Class, Load};
use crate::subscription::ErasedSubscription;
use crate::task::TaskLook;

/// Where the ranges of keys begin.
const TASKS: Key = 1 << 62;
const SUBSCRIPTIONS: Key = 1 << 61;
const POOLS: Key = 1 << 60;
const GROUPS: Key = 1 << 59;

/// How many of one owner's subscriptions have a key of their own.
const MOST_SUBSCRIPTIONS: usize = 1 << 12;

impl Runtime {
    /// What the app holds now, but for the window whose root is `own`, with
    /// what is told of `chosen`.
    pub(crate) fn state_seen(&self, own: InstanceId, chosen: Option<Key>) -> (Outline, Vec<Fact>) {
        let mut look = Look { outline: Outline::default(), facts: Vec::new(), chosen };
        self.components_seen(own, &mut look);
        self.models_seen(own, &mut look);
        self.tasks_seen(own, &mut look);
        let pools = look.group(3, "pools");
        for (at, (name, load)) in (0..).zip(pool::loads()) {
            let told = message("pool-load")
                .arg("running", load.running)
                .arg("queued", load.queued)
                .arg("threads", load.threads.iter().sum::<usize>());
            let line = Line::new(message(&format!("pool-{name}"))).note(Some(told));
            look.add(Some(pools), POOLS | at, line, || of_pool(&load));
        }
        (look.outline, look.facts)
    }

    fn components_seen(&self, own: InstanceId, look: &mut Look) {
        let group = look.group(0, "components");
        // Older components hold newer ones, so each is after its holder.
        let mut shown: Vec<_> =
            self.instances.iter().filter(|(_, instance)| instance.window != own).collect();
        shown.sort_unstable_by_key(|(id, _)| **id);
        for (id, instance) in shown {
            let key = id.number();
            let reads: Vec<String> = instance
                .reads
                .iter()
                .map(|model| short(self.type_name(Address::Model(*model))))
                .collect();
            let note =
                (!reads.is_empty()).then(|| message("reads").arg("models", reads.join(", ")));
            let around = instance.parent.map_or(group, InstanceId::number);
            look.add(Some(around), key, Line::new(name(instance.type_name)).note(note), || {
                vec![
                    Fact::new("component", Text::data(instance.type_name)),
                    Fact::new("reads", Text::data(&reads.join(", "))),
                ]
            });
            subscriptions(key, &instance.subscriptions, look);
        }
    }

    fn models_seen(&self, own: InstanceId, look: &mut Look) {
        let mut readers: HashMap<ModelId, Vec<String>> = HashMap::new();
        for instance in self.instances.values().filter(|instance| instance.window != own) {
            for model in &instance.reads {
                readers.entry(*model).or_default().push(short(instance.type_name));
            }
        }
        let group = look.group(1, "models");
        let mut models: Vec<_> = self
            .models
            .iter()
            .filter_map(|(id, entry)| Some((*id, entry, entry.model.upgrade()?.type_name())))
            .collect();
        models.sort_unstable_by_key(|(id, ..)| *id);
        for (id, entry, type_name) in models {
            let mut read_by = readers.remove(&id).unwrap_or_default();
            read_by.sort_unstable();
            let note = message("read-by").arg("count", read_by.len());
            let line = Line::new(name(type_name)).note(Some(note));
            look.add(Some(group), id.number(), line, || {
                let mut facts = vec![
                    Fact::new("model", Text::data(type_name)),
                    Fact::new("readers", Text::data(&read_by.join(", "))),
                ];
                if self.stored_models.contains_key(&id) {
                    facts.push(Fact::new("saved", message("stored")));
                }
                facts
            });
            subscriptions(id.number(), &entry.subscriptions, look);
        }
    }

    fn tasks_seen(&self, own: InstanceId, look: &mut Look) {
        let group = look.group(2, "tasks");
        for task in self.tasks.look() {
            if self.window_of(task.owner) == Some(own) {
                continue;
            }
            let line = Line::new(Text::data(task.command)).note(Some(progress(&task)));
            look.add(Some(group), TASKS | task.id.number(), line, || {
                let mut facts = vec![
                    Fact::new("owner", Text::data(self.type_name(task.owner))),
                    Fact::new("priority", Text::data(&format!("{:?}", task.priority))),
                    Fact::new("progress", progress(&task)),
                ];
                facts.extend(
                    task.pool.map(|pool| Fact::new("pool", message(&format!("pool-{pool}")))),
                );
                facts.extend(task.label.clone().map(|label| Fact::new("label", label)));
                facts.extend(task.key.as_ref().map(|key| Fact::of_code("key", key)));
                facts.push(Fact::new("by", Text::data(&format!("{:?}", task.by))));
                facts
            });
        }
    }
}

/// The outline as it is made, with the facts of the chosen line.
struct Look {
    outline: Outline,
    facts: Vec<Fact>,
    chosen: Option<Key>,
}

impl Look {
    fn add(
        &mut self,
        around: Option<Key>,
        key: Key,
        line: Line,
        facts: impl FnOnce() -> Vec<Fact>,
    ) {
        self.outline.add(around, key, line);
        if self.chosen == Some(key) {
            self.facts = facts();
        }
    }

    /// Adds the group `number`, titled with the message
    /// `dukui-inspector-{name}`.
    fn group(&mut self, number: Key, name: &str) -> Key {
        let key = GROUPS | number;
        self.outline.add(None, key, Line::new(message(name)));
        key
    }
}

fn name(type_name: &str) -> Text {
    Text::data(&short(type_name))
}

/// Adds the subscriptions of the component or model whose key is `owner`.
fn subscriptions(owner: Key, of: &[ErasedSubscription], look: &mut Look) {
    for (at, subscription) in (0..).zip(of.iter().take(MOST_SUBSCRIPTIONS)) {
        let key = SUBSCRIPTIONS | ((owner * MOST_SUBSCRIPTIONS as u64 + at) % SUBSCRIPTIONS);
        let line = Line::new(message("subscription"))
            .note(Some(Text::data(&subscription.identity.to_string())));
        look.add(Some(owner), key, line, || {
            vec![Fact::new("subscription", Text::data(&format!("{:#?}", subscription.identity)))]
        });
    }
}

/// How far `task` is, and what it says it is doing.
fn progress(task: &TaskLook) -> Text {
    match (task.running, task.fraction, &task.said) {
        (false, ..) => message("task-waits"),
        (true, Some(fraction), said) => message("task-at")
            .arg("percent", (fraction * 100.0).round())
            .arg("said", said.clone().unwrap_or_else(|| Text::verbatim(""))),
        (true, None, Some(said)) => said.clone(),
        (true, None, None) => message("task-runs"),
    }
}

fn of_pool(load: &Load) -> Vec<Fact> {
    let threads = Class::ALL.into_iter().zip(load.threads).map(|(class, threads)| {
        Fact::new(&format!("threads-{}", class.name()), Text::data(&threads.to_string()))
    });
    let mut facts: Vec<Fact> = threads.collect();
    facts.push(Fact::new("running", Text::data(&load.running.to_string())));
    facts.push(Fact::new("queued", Text::data(&load.queued.to_string())));
    facts
}
