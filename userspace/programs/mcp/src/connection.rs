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
//! resources, and [`QUEUE_MAX`] messages and events waiting to be taken,
//! past which [`Connection::feed`] takes no more.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::{Map, Value, json};

use crate::elicit::Retry;
use crate::progress::Progress;
use crate::protocol::{self, ClientCan, Era, NO_BATCHES_FROM, Reply, Step};
use crate::rpc::{self, Error, Id, Incoming, Message, Refused};
use crate::server::{Failure, Server};
use crate::subscribe::{
    Change, Filter, SUBSCRIPTION_KEY, SUBSCRIPTIONS_MAX, URIS_MAX, notification,
};
use crate::tasks::Task;

/// The most requests open at once.
pub const OPEN_MAX: usize = 64;
/// The most messages and events that wait to be taken before no more is
/// read. A change notice that is still waiting is not queued again.
pub const QUEUE_MAX: usize = 1024;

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
    /// The client canceled a request or ended a subscription: its work
    /// stops, and no answer goes.
    Canceled {
        /// The request.
        key: Key,
        /// The client's reason, when it gave one.
        reason: Option<String>,
    },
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
#[derive(Debug, Default)]
struct Batch {
    waiting: usize,
    answers: Vec<Value>,
}

/// What a queued message is, where a later one takes its place or makes
/// it needless.
#[derive(Debug, PartialEq, Eq)]
enum Tag {
    Progress(Key),
    Changed(Option<Key>, Change),
    Task(Key, String),
}

/// A client's connection.
#[derive(Debug, Default)]
pub struct Connection {
    next: u64,
    open: BTreeMap<Key, Open>,
    listening: BTreeMap<Key, Listening>,
    /// The revision `initialize` settled.
    revision: Option<String>,
    /// The resources of `resources/subscribe`.
    subscribed: BTreeSet<String>,
    batches: BTreeMap<u64, Batch>,
    events: VecDeque<Event>,
    out: VecDeque<(Option<Tag>, Value)>,
}

impl Connection {
    /// A connection that has read nothing.
    pub fn new() -> Connection {
        Connection::default()
    }

    /// Whether [`Connection::feed`] would take nothing.
    pub fn is_busy(&self) -> bool {
        self.out.len() + self.events.len() >= QUEUE_MAX
    }

    /// Reads one message, or one batch, of the client's.
    ///
    /// # Errors
    ///
    /// [`Busy`], with nothing read, while too much waits to be taken.
    pub fn feed(&mut self, server: &(impl Server + ?Sized), bytes: &[u8]) -> Result<(), Busy> {
        if self.is_busy() {
            return Err(Busy);
        }
        match rpc::parse(bytes) {
            Ok(Incoming::One(message)) => self.message(server, message, None),
            Ok(Incoming::Batch(messages)) => self.batch(server, messages),
            Err(refused) => self.refuse(refused),
        }
        Ok(())
    }

    /// Queues the refusal of what was read.
    pub(crate) fn refuse(&mut self, refused: Refused) {
        let Refused { id, error } = refused;
        self.out.push_back((None, rpc::answer(id.as_ref(), Err(error))));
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
        let batch = self.next;
        self.batches.insert(batch, Batch::default());
        for message in messages {
            match message {
                Ok(message) => self.message(server, message, Some(batch)),
                Err(Refused { id, error }) => {
                    self.respond(Some(batch), id.as_ref(), Err(error));
                }
            }
        }
        self.flush(batch);
    }

    fn message(&mut self, server: &(impl Server + ?Sized), message: Message, batch: Option<u64>) {
        match message {
            Message::Notification { method, params } => {
                if protocol::notification(&method, &params, None).is_ok()
                    && method == "notifications/cancelled"
                {
                    self.cancel(&params);
                }
            }
            Message::Request { id, method, params } => {
                if self.is_open(&id) {
                    let error = Error::invalid("a request with that ID is open");
                    self.respond(batch, Some(&id), Err(error));
                    return;
                }
                match protocol::request(&method, &params, None, server) {
                    Ok(Step::Answer(result)) => {
                        if method == "initialize" {
                            let revision = result.get("protocolVersion").and_then(Value::as_str);
                            self.revision = revision.map(str::to_string);
                        }
                        self.respond(batch, Some(&id), Ok(result));
                    }
                    Ok(step) => self.defer(server, id, step, &params, batch),
                    Err(error) => self.respond(batch, Some(&id), Err(error)),
                }
            }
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
            // Ending a subscription needs nothing from the server.
            Step::Unsubscribe(uri) => {
                self.subscribed.remove(uri);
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
        let asked = |kind: &Kind| match kind {
            Kind::Listen(filter) => filter.uris.len(),
            Kind::Subscribe(_) => 1,
            Kind::Request => 0,
        };
        let pending = self.open.values().filter(|o| matches!(o.kind, Kind::Listen(_))).count();
        if matches!(kind, Kind::Listen(_)) && pending + self.listening.len() >= SUBSCRIPTIONS_MAX {
            let why = format!("at most {SUBSCRIPTIONS_MAX} subscriptions are open at once");
            return Err(Error::internal(why));
        }
        let held = self.subscribed.len()
            + self.open.values().map(|open| asked(&open.kind)).sum::<usize>()
            + self.listening.values().map(|one| one.filter.uris.len()).sum::<usize>();
        if asked(kind) > 0 && held + asked(kind) > URIS_MAX {
            let why = format!("at most {URIS_MAX} resources are subscribed to at once");
            return Err(Error::internal(why));
        }
        // An acknowledged subscription is no longer an open request.
        if self.open.len() >= OPEN_MAX {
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
            if let Some(number) = batch {
                if let Some(batch) = self.batches.get_mut(&number) {
                    batch.waiting -= 1;
                }
                self.flush(number);
            }
            key
        };
        // A request the server has not yet taken is not given to it.
        let before = self.events.len();
        self.events.retain(|event| !matches!(event, Event::Request { key: k, .. } if *k == key));
        if self.events.len() == before {
            self.events.push_back(Event::Canceled { key, reason });
        }
    }

    /// Takes out what is queued for the request `key` alone.
    fn drop_queued(&mut self, key: Key) {
        self.out.retain(|(tag, _)| match tag {
            Some(Tag::Progress(of) | Tag::Task(of, _)) => *of != key,
            Some(Tag::Changed(of, _)) => *of != Some(key),
            None => true,
        });
    }

    /// Queues the answer to the request `id`, or holds it for its batch.
    fn respond(&mut self, batch: Option<u64>, id: Option<&Id>, outcome: Result<Value, Error>) {
        let answer = rpc::answer(id, outcome);
        match batch.and_then(|batch| self.batches.get_mut(&batch)) {
            Some(batch) => batch.answers.push(answer),
            None => self.out.push_back((None, answer)),
        }
    }

    /// Sends a batch's answers once none is waiting.
    fn flush(&mut self, number: u64) {
        if self.batches.get(&number).is_some_and(|batch| batch.waiting == 0)
            && let Some(batch) = self.batches.remove(&number)
            && !batch.answers.is_empty()
        {
            self.out.push_back((None, Value::Array(batch.answers)));
        }
    }

    /// The next thing for the server to do.
    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// The next message for the client.
    pub fn next_message(&mut self) -> Option<Value> {
        self.out.pop_front().map(|(_, message)| message)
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
            && let Kind::Subscribe(uri) = open.kind
        {
            self.subscribed.insert(uri);
        }
        let outcome = match reply {
            Ok(reply) => Ok(protocol::shape(open.era, server, &reply)),
            Err(failure) => Err(failure.error(open.era)),
        };
        self.respond(open.batch, Some(&open.id), outcome);
        if let Some(number) = open.batch {
            if let Some(batch) = self.batches.get_mut(&number) {
                batch.waiting -= 1;
            }
            self.flush(number);
        }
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
            let tag = Some(Tag::Progress(key));
            self.out.retain(|(queued, _)| *queued != tag);
            self.out.push_back((tag, notification("notifications/progress", params, None)));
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
        self.out.push_back((None, notice));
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

    /// Answers a subscription's request and says that it is over.
    fn close(&mut self, id: &Id, outcome: Result<Value, Error>) {
        self.respond(None, Some(id), outcome);
        let params = json!({ "requestId": id.json() });
        self.out.push_back((None, notification("notifications/cancelled", params, None)));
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

    /// Queues one notice of `change`, unless the same one waits.
    fn notice(&mut self, subscription: Option<Key>, change: &Change) {
        let tag = Some(Tag::Changed(subscription, change.clone()));
        if self.out.iter().any(|(queued, _)| *queued == tag) {
            return;
        }
        let id = subscription.and_then(|key| self.listening.get(&key)).map(|one| one.id.json());
        self.queue(subscription, tag, notification(change.method(), change.params(), id));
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
            let tag = Some(Tag::Task(key, task.id().to_string()));
            self.out.retain(|(queued, _)| *queued != tag);
            let notice = notification("notifications/tasks", task.json(), Some(id));
            self.queue(Some(key), tag, notice);
        }
    }

    /// Queues a notice. When the queue is full, the client is not
    /// reading, and the subscription the notice is for ends with an
    /// error.
    fn queue(&mut self, subscription: Option<Key>, tag: Option<Tag>, notice: Value) {
        if self.out.len() < QUEUE_MAX {
            self.out.push_back((tag, notice));
            return;
        }
        let Some(key) = subscription else {
            return;
        };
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
