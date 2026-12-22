// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A client that stays, as on a pipe: the state machine over its
//! messages.
//!
//! The caller gives each message to [`Connection::feed`], takes what the
//! server is to do from [`Connection::next_event`], answers it with
//! [`Connection::answer`] in any order, and sends what
//! [`Connection::next_message`] gives. Nothing here waits, so a test
//! drives it with no thread.
//!
//! What `initialize` negotiates lasts for the connection. A request of
//! 2026-07-28 says its own revision and capabilities, so one connection
//! may mix the two.
//!
//! Everything a client can make grow has a most: [`OPEN_MAX`] requests
//! open at once, [`SUBSCRIPTIONS_MAX`] subscriptions over [`URIS_MAX`]
//! resources, and [`LISTED_BYTES`] of the names of the tools it listed.
//!
//! What waits to be taken is bounded by [`QUEUE_MAX`] messages and events
//! and by [`QUEUE_BYTES`] of messages. Past either the connection [is
//! busy](Connection::is_busy) and [`Connection::feed`] takes nothing. The
//! client has asked for more than it reads, so the server keeps what
//! [`Connection::feed`] refused and stops reading the client's end, which
//! in time stops the client from writing. It goes on once it has sent
//! enough of what [`Connection::next_message`] gives. What the server
//! itself answers is queued however much waits: at most one answer and one
//! notice of progress for each open request. [`Connection::held`] says how
//! much there is of everything.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::{Map, Value, json};

use crate::elicit::Retry;
use crate::listed::Listed;
use crate::outbox::{Outbox, Tag};
use crate::page::PAGE_BYTES;
use crate::progress::Progress;
use crate::protocol::{self, ClientCan, ClientInfo, Era, NO_BATCHES_FROM, Reply, Step};
use crate::rpc::{self, Error, Id, Incoming, Message, Refused};
use crate::server::{Failure, Server, message_max};
use crate::subscribe::{
    Change, Filter, SUBSCRIPTION_KEY, SUBSCRIPTIONS_MAX, URIS_MAX, notification,
};
use crate::tasks::Task;

pub use crate::listed::LISTED_BYTES;

/// The most requests open at once.
pub const OPEN_MAX: usize = 64;
/// The most messages and events that wait to be taken before no more is
/// read. A change notice that is still waiting is not queued again.
pub const QUEUE_MAX: usize = 1024;
/// The most bytes of messages that wait before no more is read: two of the
/// largest pages of a list.
pub const QUEUE_BYTES: usize = 2 * PAGE_BYTES;

/// The name by which the server knows a request that is open. Unlike the
/// client's ID, it is never given twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key(u64);

/// Something for the server to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Serve a request.
    Request {
        /// What to answer under.
        key: Key,
        /// What is asked. Never [`Step::Answer`].
        step: Step,
        /// What the request's client can do.
        client: ClientCan,
        /// What a retried request brings back.
        retry: Option<Retry>,
    },
    /// The client canceled a request, ended a subscription, or withdrew a
    /// `resources/subscribe` that was not yet answered: its work stops, and
    /// the server answers nothing.
    Canceled {
        /// The request.
        key: Key,
        /// The client's reason, when it gave one.
        reason: Option<String>,
    },
    /// A legacy client ended its subscription to the resource at this
    /// address, which the server had agreed to.
    Unsubscribed(String),
}

/// The connection takes no more until what waits is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Busy;

/// What an open request is, beyond any other.
#[derive(Debug)]
enum Kind {
    Request,
    /// A `subscriptions/listen` that is not yet acknowledged.
    Listen(Filter),
    /// A `resources/subscribe` of this address.
    Subscribe(String),
}

impl Kind {
    /// How many resources it subscribes to.
    fn resources(&self) -> usize {
        match self {
            Kind::Listen(filter) => filter.uris.len(),
            Kind::Subscribe(_) => 1,
            Kind::Request => 0,
        }
    }
}

/// A request that is not yet answered.
#[derive(Debug)]
struct Open {
    id: Id,
    era: Era,
    client: ClientCan,
    progress: Progress,
    kind: Kind,
    batch: Option<u64>,
}

/// An acknowledged subscription.
#[derive(Debug)]
struct Listening {
    id: Id,
    filter: Filter,
}

/// The answers of a batch, which go out together.
#[derive(Debug)]
struct Batch {
    /// Its requests that are not yet answered, and one more while the
    /// batch is being read.
    waiting: usize,
    answers: Vec<String>,
}

/// How much a connection holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    /// The requests open, of [`OPEN_MAX`].
    pub open: usize,
    /// The `subscriptions/listen` that wait for the server or are
    /// acknowledged, of [`SUBSCRIPTIONS_MAX`].
    pub subscriptions: usize,
    /// The resources subscribed to in either era, of [`URIS_MAX`].
    pub resources: usize,
    /// The events that wait for the server.
    pub events: usize,
    /// The messages that wait for the client.
    pub messages: usize,
    /// The bytes of those messages, and of the answers held until the rest
    /// of their batch is in.
    pub bytes: usize,
    /// The bytes of the names of the tools last listed, of
    /// [`LISTED_BYTES`].
    pub listed: usize,
}

/// A client's connection.
#[derive(Debug, Default)]
pub struct Connection {
    next: u64,
    open: BTreeMap<Key, Open>,
    listening: BTreeMap<Key, Listening>,
    /// The revision `initialize` settled.
    revision: Option<String>,
    /// What the client last called itself.
    info: Option<ClientInfo>,
    /// The tools on the client's last list.
    listed: Listed,
    /// The resources of `resources/subscribe`.
    subscribed: BTreeSet<String>,
    /// The changes a legacy client is yet to be told of, since their
    /// notices found the queue full. Each is there once.
    owed: VecDeque<Change>,
    batches: BTreeMap<u64, Batch>,
    events: VecDeque<Event>,
    out: Outbox,
}

impl Connection {
    /// A connection that has read nothing.
    pub fn new() -> Connection {
        Connection::default()
    }

    /// Whether [`Connection::feed`] would take nothing, as [`QUEUE_MAX`]
    /// messages and events or [`QUEUE_BYTES`] of messages wait. The server
    /// then reads no more from the client until some of it is taken.
    pub fn is_busy(&self) -> bool {
        self.out.is_full() || self.out.len() + self.events.len() >= QUEUE_MAX
    }

    /// How much the connection holds.
    pub fn held(&self) -> Held {
        let listens = self.open.values().filter(|open| matches!(open.kind, Kind::Listen(_)));
        Held {
            open: self.open.len(),
            subscriptions: listens.count() + self.listening.len(),
            resources: self.subscribed.len()
                + self.open.values().map(|open| open.kind.resources()).sum::<usize>()
                + self.listening.values().map(|one| one.filter.uris.len()).sum::<usize>(),
            events: self.events.len(),
            messages: self.out.len(),
            bytes: self.out.bytes() + self.batched(),
            listed: self.listed.bytes(),
        }
    }

    /// The bytes of the answers held for their batches.
    fn batched(&self) -> usize {
        self.batches.values().flat_map(|batch| &batch.answers).map(String::len).sum()
    }

    /// What the client last called itself, for showing it.
    pub fn client_info(&self) -> Option<&ClientInfo> {
        self.info.as_ref()
    }

    /// Whether the client's last `tools/list` held `tool`, on any of the
    /// pages it has read. Where their names come to more than
    /// [`LISTED_BYTES`], every tool counts as listed.
    pub fn listed(&self, tool: &str) -> bool {
        self.listed.holds(tool)
    }

    /// Reads one message, or one batch, of the client's.
    ///
    /// # Errors
    ///
    /// [`Busy`], with nothing read, while the connection [is
    /// busy](Connection::is_busy). The bytes are the caller's to give
    /// again.
    pub fn feed(&mut self, server: &(impl Server + ?Sized), bytes: &[u8]) -> Result<(), Busy> {
        if self.is_busy() {
            return Err(Busy);
        }
        match rpc::parse(bytes, message_max(server)) {
            Ok(Incoming::One(message)) => self.message(server, message, None),
            Ok(Incoming::Batch(messages)) => self.batch(server, messages),
            Err(refused) => self.refuse(refused),
        }
        Ok(())
    }

    /// Queues the refusal of what was read. One of no request has no `id`:
    /// no revision's schema lets it be null.
    pub(crate) fn refuse(&mut self, refused: Refused) {
        let Refused { id, error } = refused;
        let mut answer = rpc::answer(id.as_ref(), Err(error));
        if id.is_none()
            && let Some(members) = answer.as_object_mut()
        {
            members.remove("id");
        }
        self.out.push(None, answer.to_string());
    }

    fn batch(&mut self, server: &(impl Server + ?Sized), messages: Vec<Result<Message, Refused>>) {
        let newer = self.revision.as_deref().is_some_and(|r| r >= NO_BATCHES_FROM);
        let checked = if newer {
            Err(Error::invalid("the revision this connection speaks has no batches"))
        } else {
            protocol::batch(&messages, None)
        };
        if let Err(error) = checked {
            self.refuse(Refused { id: None, error });
            return;
        }
        self.next += 1;
        let batch = Some(self.next);
        self.batches.insert(self.next, Batch { waiting: 1, answers: Vec::new() });
        for message in messages {
            match message {
                // A batch's answers go out as one message, so the client
                // cannot make room by reading the first of them.
                Ok(Message::Request { id, .. })
                    if self.out.bytes() + self.batched() >= QUEUE_BYTES =>
                {
                    let why = "too much waits to be read: ask again outside the batch";
                    self.respond(batch, Some(&id), Err(Error::internal(why)));
                }
                Ok(message) => self.message(server, message, batch),
                Err(Refused { id, error }) => self.respond(batch, id.as_ref(), Err(error)),
            }
        }
        self.settle(batch);
    }

    fn message(&mut self, server: &(impl Server + ?Sized), message: Message, batch: Option<u64>) {
        match message {
            // What a notification's `_meta` says is not looked at: nobody
            // could be told what is wrong with it, and a cancel that is let
            // be leaves its work going.
            Message::Notification { method, params } => {
                if method == "notifications/cancelled" {
                    self.cancel(&params);
                }
            }
            Message::Request { id, method, params } => {
                if self.is_open(&id) {
                    let error = Error::invalid("a request with that ID is open");
                    self.respond(batch, Some(&id), Err(error));
                    return;
                }
                let step = match protocol::request(&method, &params, None, server) {
                    Ok(step) => step,
                    Err(error) => return self.respond(batch, Some(&id), Err(error)),
                };
                if let Some(info) = ClientInfo::of(&method, &params) {
                    self.info = Some(info);
                }
                match step {
                    Step::Answer(result) => {
                        self.note(&method, &params, &result);
                        self.respond(batch, Some(&id), Ok(result));
                    }
                    step => self.defer(server, id, step, &params, batch),
                }
            }
        }
    }

    /// Keeps what the `result` of a request answered at once settles.
    fn note(&mut self, method: &str, params: &Map<String, Value>, result: &Value) {
        match method {
            "initialize" => {
                let revision = result.get("protocolVersion").and_then(Value::as_str);
                self.revision = revision.map(str::to_string);
            }
            "tools/list" => {
                let first = params.get("cursor").is_none_or(Value::is_null);
                self.listed.page(first, &result["tools"]);
            }
            _ => {}
        }
    }

    /// Opens a request that the server serves.
    fn defer(
        &mut self,
        server: &(impl Server + ?Sized),
        id: Id,
        step: Step,
        params: &Map<String, Value>,
        batch: Option<u64>,
    ) {
        let era = protocol::era_of(params);
        let kind = match &step {
            // Ending a subscription needs no reply of the server's.
            Step::Unsubscribe(uri) => {
                self.unsubscribe(uri);
                let result = protocol::shape(era, server, &Reply::Done);
                self.respond(batch, Some(&id), Ok(result));
                return;
            }
            Step::Listen(filter) => Kind::Listen(filter.clone()),
            Step::Subscribe(uri) => Kind::Subscribe(uri.clone()),
            _ => Kind::Request,
        };
        if let Err(error) = self.room(&kind) {
            self.respond(batch, Some(&id), Err(error));
            return;
        }
        self.next += 1;
        let key = Key(self.next);
        let client = match era {
            Era::Stateless => ClientCan::of(params),
            Era::Handshake => ClientCan::default(),
        };
        let progress = Progress::of(params.get("_meta"));
        self.open.insert(key, Open { id, era, client, progress, kind, batch });
        if let Some(batch) = batch.and_then(|batch| self.batches.get_mut(&batch)) {
            batch.waiting += 1;
        }
        let retry = Retry::of(params);
        self.events.push_back(Event::Request { key, step, client, retry });
    }

    /// Whether one more request of `kind` may be opened.
    fn room(&self, kind: &Kind) -> Result<(), Error> {
        let held = self.held();
        if matches!(kind, Kind::Listen(_)) && held.subscriptions >= SUBSCRIPTIONS_MAX {
            let why = format!("at most {SUBSCRIPTIONS_MAX} subscriptions are open at once");
            return Err(Error::internal(why));
        }
        let asked = kind.resources();
        if asked > 0 && held.resources + asked > URIS_MAX {
            let why = format!("at most {URIS_MAX} resources are subscribed to at once");
            return Err(Error::internal(why));
        }
        // An acknowledged subscription is no longer an open request.
        if held.open >= OPEN_MAX {
            return Err(Error::internal(format!("at most {OPEN_MAX} requests are open at once")));
        }
        Ok(())
    }

    fn is_open(&self, id: &Id) -> bool {
        self.open.values().any(|open| open.id == *id)
            || self.listening.values().any(|one| one.id == *id)
    }

    /// Ends the request or subscription a `notifications/cancelled`
    /// names. One that is not there, or is answered, is let be.
    fn cancel(&mut self, params: &Map<String, Value>) {
        let Some(id) = params.get("requestId").and_then(Id::of) else {
            return;
        };
        let reason = params.get("reason").and_then(Value::as_str).map(str::to_string);
        let listening = self.listening.iter().find(|(_, one)| one.id == id).map(|(key, _)| *key);
        let key = if let Some(key) = listening {
            self.listening.remove(&key);
            self.drop_queued(key);
            key
        } else {
            let found = self.open.iter().find(|(_, open)| open.id == id).map(|(key, _)| *key);
            let Some(key) = found else {
                return;
            };
            let batch = self.open.remove(&key).and_then(|open| open.batch);
            self.drop_queued(key);
            self.settle(batch);
            key
        };
        self.canceled(key, reason);
    }

    /// Tells the server that the request `key` is over. One it has not yet
    /// taken is not given to it.
    fn canceled(&mut self, key: Key, reason: Option<String>) {
        let before = self.events.len();
        self.events.retain(|event| !matches!(event, Event::Request { key: k, .. } if *k == key));
        if self.events.len() == before {
            self.events.push_back(Event::Canceled { key, reason });
        }
    }

    /// Ends a legacy client's subscription to the resource at `uri`, and
    /// withdraws each `resources/subscribe` of it that the server has not
    /// answered, so that a later yes subscribes nobody.
    fn unsubscribe(&mut self, uri: &str) {
        let waits = |open: &Open| matches!(&open.kind, Kind::Subscribe(asked) if asked == uri);
        let waiting: Vec<Key> =
            self.open.iter().filter(|(_, open)| waits(open)).map(|(key, _)| *key).collect();
        for key in waiting {
            if let Some(open) = self.open.remove(&key) {
                let why = "the client ended the subscription before it was agreed to";
                self.finish(&open, Err(Error::internal(why)));
                self.canceled(key, None);
            }
        }
        if self.end_resource_subscription(uri) {
            self.events.push_back(Event::Unsubscribed(uri.to_string()));
        }
    }

    /// Takes out what is queued for the request `key` alone.
    fn drop_queued(&mut self, key: Key) {
        self.out.withdraw(|tag| match tag {
            Tag::Progress(of) | Tag::Task(of, _) => *of == key,
            Tag::Changed(of, _) => *of == Some(key),
        });
    }

    /// Queues the answer to the request `id`, or holds it for its batch.
    fn respond(&mut self, batch: Option<u64>, id: Option<&Id>, outcome: Result<Value, Error>) {
        let answer = rpc::answer(id, outcome).to_string();
        match batch.and_then(|batch| self.batches.get_mut(&batch)) {
            Some(batch) => batch.answers.push(answer),
            None => self.out.push(None, answer),
        }
    }

    /// Queues the answer to `open`, which is open no longer.
    fn finish(&mut self, open: &Open, outcome: Result<Value, Error>) {
        self.respond(open.batch, Some(&open.id), outcome);
        self.settle(open.batch);
    }

    /// Counts one thing less that `batch` waits for, and queues its
    /// answers once that was the last.
    fn settle(&mut self, batch: Option<u64>) {
        let Some(number) = batch else {
            return;
        };
        let Some(batch) = self.batches.get_mut(&number) else {
            return;
        };
        batch.waiting -= 1;
        if batch.waiting > 0 {
            return;
        }
        if let Some(batch) = self.batches.remove(&number)
            && !batch.answers.is_empty()
        {
            self.out.push(None, format!("[{}]", batch.answers.join(",")));
        }
    }

    /// The next thing for the server to do.
    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// The next message for the client: JSON on one line, without a
    /// newline.
    pub fn next_message(&mut self) -> Option<String> {
        while !self.out.is_full()
            && let Some(change) = self.owed.pop_front()
        {
            self.notice(None, &change);
        }
        self.out.pop()
    }

    /// Answers the request `key`. A `subscriptions/listen` is only
    /// refused this way, and agreed to with [`Connection::acknowledge`].
    /// False, with nothing sent, when the request is not open, as after a
    /// cancel.
    pub fn answer(
        &mut self,
        server: &(impl Server + ?Sized),
        key: Key,
        reply: Result<Reply, Failure>,
    ) -> bool {
        let listens = |open: &Open| matches!(open.kind, Kind::Listen(_));
        if reply.is_ok() && self.open.get(&key).is_some_and(listens) {
            return false;
        }
        let Some(open) = self.open.remove(&key) else {
            return false;
        };
        let reply = match reply {
            Ok(Reply::Input(_)) if !open.client.elicit => {
                Err(Failure::Internal("the client cannot be asked".into()))
            }
            Ok(Reply::Task(_)) if !open.client.tasks => {
                Err(Failure::Internal("the client takes no tasks".into()))
            }
            other => other,
        };
        if reply.is_ok()
            && let Kind::Subscribe(uri) = &open.kind
        {
            self.subscribed.insert(uri.clone());
        }
        let outcome = match reply {
            Ok(reply) => {
                let reply = reply.known_to(open.era, self.revision.as_deref());
                Ok(protocol::shape(open.era, server, &reply))
            }
            Err(failure) => Err(failure.error(open.era)),
        };
        self.finish(&open, outcome);
        true
    }

    /// Tells the client that the request `key` is `fraction` done, when
    /// it asked to be told and is still waiting. A notice not yet sent is
    /// replaced.
    pub fn progress(&mut self, key: Key, fraction: f64, message: Option<&str>) {
        let Some(open) = self.open.get_mut(&key) else {
            return;
        };
        if let Some(params) = open.progress.notice(fraction, message) {
            let tag = Tag::Progress(key);
            self.out.withdraw(|queued| *queued == tag);
            let notice = notification("notifications/progress", params, None);
            self.out.push(Some(tag), notice.to_string());
        }
    }

    /// Acknowledges the `subscriptions/listen` `key` with the part of it
    /// the server `honored`. Its notices follow. False when `key` is no
    /// listen that waits.
    pub fn acknowledge(&mut self, key: Key, honored: &Filter) -> bool {
        let Some(Open { kind: Kind::Listen(asked), .. }) = self.open.get(&key) else {
            return false;
        };
        let filter = asked.within(honored);
        let Some(open) = self.open.remove(&key) else {
            return false;
        };
        let params = json!({ "notifications": filter.json() });
        let method = "notifications/subscriptions/acknowledged";
        let notice = notification(method, params, Some(open.id.json()));
        self.out.push(None, notice.to_string());
        self.listening.insert(key, Listening { id: open.id, filter });
        true
    }

    /// Ends the subscription `key`, as a server may: the listen is
    /// answered, and on a pipe also named in `notifications/cancelled`.
    /// False when there is no such subscription.
    pub fn end_subscription(&mut self, server: &(impl Server + ?Sized), key: Key) -> bool {
        let Some(one) = self.listening.remove(&key) else {
            return false;
        };
        let mut result = json!({
            "resultType": "complete",
            "_meta": { SUBSCRIPTION_KEY: one.id.json() },
        });
        protocol::sign(&mut result, server);
        self.close(&one.id, Ok(result));
        true
    }

    /// The addresses of the resources a legacy client is subscribed to, in
    /// their order.
    pub fn resource_subscriptions(&self) -> impl Iterator<Item = &str> {
        self.subscribed.iter().map(String::as_str)
    }

    /// Ends a legacy client's subscription to the resource at `uri`, as a
    /// server does that no longer lets the client read it. The client hears
    /// no more of the resource, and nothing says so to it: its revisions
    /// have no message for that. False when there is no such subscription.
    pub fn end_resource_subscription(&mut self, uri: &str) -> bool {
        let ended = self.subscribed.remove(uri);
        let of_it = |change: &Change| matches!(change, Change::Resource(of) if of == uri);
        self.out.withdraw(|tag| matches!(tag, Tag::Changed(None, change) if of_it(change)));
        self.owed.retain(|change| !of_it(change));
        ended
    }

    /// Answers a subscription's request and says that it is over.
    fn close(&mut self, id: &Id, outcome: Result<Value, Error>) {
        self.respond(None, Some(id), outcome);
        let params = json!({ "requestId": id.json() });
        let notice = notification("notifications/cancelled", params, None);
        self.out.push(None, notice.to_string());
    }

    /// Queues the notices of `change` for whoever listens for it.
    pub fn changed(&mut self, server: &(impl Server + ?Sized), change: &Change) {
        let can = server.capabilities();
        let legacy = self.revision.is_some()
            && match change {
                Change::Tools => can.tools_changed,
                Change::Prompts => can.prompts_changed,
                Change::Resources => can.resources_changed,
                Change::Resource(uri) => self.subscribed.contains(uri),
            };
        if legacy {
            self.notice(None, change);
        }
        let listening: Vec<Key> = self
            .listening
            .iter()
            .filter(|(_, one)| one.filter.wants(change))
            .map(|(key, _)| *key)
            .collect();
        for key in listening {
            self.notice(Some(key), change);
        }
    }

    /// Queues one notice of `change`, unless the same one waits. A legacy
    /// client's that finds the queue full is owed to it, as it has no
    /// subscription whose end could tell it that it missed something.
    fn notice(&mut self, subscription: Option<Key>, change: &Change) {
        let tag = Tag::Changed(subscription, change.clone());
        if self.out.holds(&tag) {
            return;
        }
        let Some(key) = subscription else {
            if !self.out.is_full() {
                let notice = notification(change.method(), change.params(), None);
                self.out.push(Some(tag), notice.to_string());
            } else if !self.owed.contains(change) {
                self.owed.push_back(change.clone());
            }
            return;
        };
        let id = self.listening.get(&key).map(|one| one.id.json());
        self.queue(key, tag, &notification(change.method(), change.params(), id));
    }

    /// Queues the state of `task` for each subscription that named it.
    pub fn task_changed(&mut self, task: &Task) {
        let listening: Vec<(Key, Value)> = self
            .listening
            .iter()
            .filter(|(_, one)| one.filter.tasks.iter().any(|id| id == task.id()))
            .map(|(key, one)| (*key, one.id.json()))
            .collect();
        for (key, id) in listening {
            let tag = Tag::Task(key, task.id().to_string());
            self.out.withdraw(|queued| *queued == tag);
            self.queue(key, tag, &notification("notifications/tasks", task.json(), Some(id)));
        }
    }

    /// Queues a notice for the subscription `key`. When the queue is full,
    /// the client is not reading, and the subscription ends with an error.
    fn queue(&mut self, key: Key, tag: Tag, notice: &Value) {
        if !self.out.is_full() {
            self.out.push(Some(tag), notice.to_string());
            return;
        }
        if let Some(one) = self.listening.remove(&key) {
            self.drop_queued(key);
            let error = Error::internal("the client reads too slowly: the subscription is over");
            self.close(&one.id, Err(error));
            self.events.push_back(Event::Canceled { key, reason: None });
        }
    }
}

#[cfg(test)]
mod tests;
