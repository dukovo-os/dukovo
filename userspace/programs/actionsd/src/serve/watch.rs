// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Subscriptions to resources, in both eras, and the progress of what a
//! client waits for. One watch stands for each address, however many
//! subscriptions name it.

use std::time::Duration;

use mcp::connection::Key;
use mcp::protocol::Reply;
use mcp::server::Failure;
use mcp::subscribe::Filter;

use super::lists::Serving;
use super::tool::Answering;
use super::{CHANGE_GAP, Desk, Pending, View, Wish, resource, result};
use crate::state::{Came, Order, Wants};
use crate::told::Told;

/// The most characters of what an app says of its progress.
const PROGRESS_MOST: usize = 200;

/// The watch of one address. How many there are is bounded by the
/// connection's [`URIS_MAX`](mcp::subscribe::URIS_MAX) resources.
#[derive(Debug)]
pub(super) struct Watch {
    number: u64,
    /// Whether the call side said it stands.
    standing: bool,
    /// The `resources/subscribe` requests that wait for that.
    pub(super) subscribes: Vec<Key>,
    /// Whether a legacy client is subscribed.
    legacy: bool,
    last: Option<Duration>,
    dirty: bool,
}

impl Watch {
    /// When the notice that waits may go.
    pub(super) fn due(&self) -> Option<Duration> {
        self.dirty.then(|| self.last.map_or(Duration::ZERO, |last| last + CHANGE_GAP))
    }

    pub(super) fn sent(&mut self, now: Duration) {
        self.dirty = false;
        self.last = Some(now);
    }
}

/// A `subscriptions/listen`.
#[derive(Debug)]
pub(super) struct Listening {
    /// What it is told of.
    filter: Filter,
    acknowledged: bool,
}

impl Desk {
    /// The watch of `uri`, made if there is none.
    fn watch(&mut self, uri: &str, order: Order) -> &mut Watch {
        if !self.watches.contains_key(uri) {
            let wants = Wants::Watch { order, address: uri.to_owned() };
            let number = self.want(Pending::Watch(uri.to_owned()), wants);
            let watch = Watch {
                number,
                standing: false,
                subscribes: Vec::new(),
                legacy: false,
                last: None,
                dirty: false,
            };
            return self.watches.entry(uri.to_owned()).or_insert(watch);
        }
        self.watches.get_mut(uri).expect("just looked up")
    }

    /// A legacy client's `resources/subscribe`.
    pub(super) fn subscribe(&mut self, view: &View<'_>, key: Key, uri: String) {
        let Some(order) = resource::resolve(view, &uri) else {
            return self.answer(view, key, Err(Failure::NoResource(uri)));
        };
        let watch = self.watch(&uri, order);
        if watch.standing {
            watch.legacy = true;
            self.answer(view, key, Ok(Reply::Done));
        } else {
            watch.subscribes.push(key);
        }
    }

    /// A 2026-07-28 client's `subscriptions/listen`.
    pub(super) fn listen(&mut self, view: &View<'_>, key: Key, mut filter: Filter) {
        let mut asked = std::mem::take(&mut filter.uris);
        asked.sort_unstable();
        asked.dedup();
        filter.tasks.retain(|id| self.has_task(id));
        for uri in asked {
            if let Some(order) = resource::resolve(view, &uri) {
                self.watch(&uri, order);
                filter.uris.push(uri);
            }
        }
        self.listening.insert(key, Listening { filter, acknowledged: false });
        self.acknowledge(key);
    }

    /// Acknowledges the listen `key` once every watch it names stands.
    fn acknowledge(&mut self, key: Key) {
        let Some(one) = self.listening.get_mut(&key).filter(|one| !one.acknowledged) else {
            return;
        };
        let stands = |uri: &String| self.watches.get(uri).is_some_and(|watch| watch.standing);
        if one.filter.uris.iter().all(stands) {
            if self.connection.acknowledge(key, &one.filter) {
                one.acknowledged = true;
            } else {
                self.listening.remove(&key);
                self.release_all();
            }
        }
    }

    /// Ends the watches that no subscription is for.
    pub(super) fn release_all(&mut self) {
        let unused: Vec<String> = self
            .watches
            .iter()
            .filter(|(uri, watch)| {
                watch.subscribes.is_empty()
                    && !watch.legacy
                    && !self.listening.values().any(|one| one.filter.uris.contains(uri))
            })
            .map(|(uri, _)| uri.clone())
            .collect();
        for uri in unused {
            if let Some(watch) = self.watches.remove(&uri) {
                self.pending.remove(&watch.number);
                self.wishes.push(Wish::Wants(watch.number, Wants::Cancel));
            }
        }
    }

    /// A legacy client ended its subscription.
    pub(super) fn unsubscribed(&mut self, uri: &str) {
        if let Some(watch) = self.watches.get_mut(uri) {
            watch.legacy = false;
        }
        self.release_all();
    }

    /// What came for the watch under `number`.
    pub(super) fn watched(&mut self, view: &View<'_>, number: u64, came: Came) {
        let Some(Pending::Watch(uri)) = self.pending.get(&number) else { return };
        let uri = uri.clone();
        match came {
            Came::Watching => {
                let Some(watch) = self.watches.get_mut(&uri) else { return };
                watch.standing = true;
                let subscribes = std::mem::take(&mut watch.subscribes);
                watch.legacy |= !subscribes.is_empty();
                for key in subscribes {
                    self.answer(view, key, Ok(Reply::Done));
                }
                let waiting: Vec<Key> = self.listening.keys().copied().collect();
                for key in waiting {
                    self.acknowledge(key);
                }
            }
            Came::Changed => {
                if let Some(watch) = self.watches.get_mut(&uri) {
                    watch.dirty = watch.standing;
                }
                self.flush(view);
            }
            Came::Told(told) => self.end_watch(view, &uri, &told),
            Came::Progress { part, text } => {
                let subscribes = self.watches.get(&uri).map(|w| w.subscribes.clone());
                let listens = self
                    .listening
                    .iter()
                    .filter(|(_, one)| one.filter.uris.contains(&uri))
                    .map(|(key, _)| *key);
                let keys: Vec<Key> = subscribes.into_iter().flatten().chain(listens).collect();
                for key in keys {
                    self.progress(view, number, Some(key), part, &text);
                }
            }
            _ => {}
        }
    }

    /// Ends the watch of `uri` and every subscription to it, as `told` says.
    fn end_watch(&mut self, view: &View<'_>, uri: &str, told: &Told) {
        let Some(watch) = self.watches.remove(uri) else { return };
        self.pending.remove(&watch.number);
        for key in watch.subscribes {
            self.answer(view, key, Err(result::failure(told, uri)));
        }
        self.connection.end_resource_subscription(uri);
        let listens: Vec<Key> = self
            .listening
            .iter()
            .filter(|(_, one)| one.filter.uris.iter().any(|one| one == uri))
            .map(|(key, _)| *key)
            .collect();
        for key in listens {
            let Some(one) = self.listening.get_mut(&key) else { continue };
            if one.acknowledged {
                self.listening.remove(&key);
                let serving = Serving::new(view, self.sealer.as_ref());
                self.connection.end_subscription(&serving, key);
            } else {
                one.filter.uris.retain(|one| one != uri);
                self.acknowledge(key);
            }
        }
        self.release_all();
    }

    /// Ends the watches of what the client may no longer read, or what is
    /// not open any more.
    pub(super) fn drop_unreachable(&mut self, view: &View<'_>) {
        let gone: Vec<(String, u64)> = self
            .watches
            .iter()
            .filter(|(uri, _)| resource::resolve(view, uri).is_none())
            .map(|(uri, watch)| (uri.clone(), watch.number))
            .collect();
        for (uri, number) in gone {
            self.end_watch(view, &uri, &Told::TakenBack);
            self.wishes.push(Wish::Wants(number, Wants::Cancel));
        }
    }

    /// How far the work for the asker `number`, answered to `key`, is.
    pub(super) fn progress(
        &mut self,
        view: &View<'_>,
        number: u64,
        key: Option<Key>,
        part: Option<f64>,
        text: &str,
    ) {
        let text: String = text.chars().filter(|c| !c.is_control()).take(PROGRESS_MOST).collect();
        if let Some(Pending::Call(calling)) = self.pending.get(&number)
            && let Answering::Task(id) = &calling.reply
        {
            let id = id.clone();
            return self.task_progress(view, &id, &text);
        }
        if let Some(key) = key {
            self.connection.progress(key, part.unwrap_or(0.0), Some(&text));
        }
    }
}
