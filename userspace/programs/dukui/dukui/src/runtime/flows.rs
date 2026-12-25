// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The streams the app's subscriptions run (sections 18.2 and 18.8 of the
//! design): `subscription::stream`, `service` and `watch`.
//!
//! Each is a task, which tells what comes of it as [`Flowed`]; this
//! decides what is next. One with `.reconnect` tries again after its
//! backoff's wait, waits for the network while there is none, and lets go
//! of its connection while nobody can see its component. A connection that
//! does not come back: [`FlowState`] says what it waits for.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Runtime, Spawner, tasks};
use crate::chain::{Chain, WorkOf};
use crate::context::{self, Reads};
use crate::ids::{Address, InstanceId};
use crate::subscription::stream::{Connection, Flow, Flowed};
use crate::subscription::{
    Backoff, Delivery, ErasedSubscription, Options, Source, SubscriptionIdentity,
};
use crate::task::{Priority, TaskId, TaskRecord};
use crate::{DateTime, Text, log};

/// How long a connection stays open before its backoff starts again.
const STEADY: Duration = Duration::from_secs(30);

/// What one stream does now.
#[derive(Debug)]
enum FlowState {
    /// Its task connects, or a test's stand-in has yet to.
    Connecting(Option<TaskId>),
    /// It gives items, since this instant.
    Open(Option<TaskId>, DateTime),
    /// The next try comes at this instant.
    Waiting(DateTime),
    /// The next try comes with the network.
    Offline,
    /// The next try comes as its window shows.
    Unseen,
    /// It ended, and is not to come back.
    Over,
}

struct Running {
    owner: Address,
    identity: SubscriptionIdentity,
    options: Options,
    /// What its owner's `subscriptions` read as it last asked for it: what
    /// a client left there may say where it connects to.
    reads: Reads,
    /// The backoff as the app gave it, and as it stands.
    backoff: Option<(Backoff, Backoff)>,
    state: FlowState,
    /// Until when its window's next frame waits for its first item.
    holds: Option<Instant>,
}

/// The app's streams, in the order they started.
pub(super) struct Flows {
    running: Vec<Running>,
    /// Whether the machine has a network.
    online: bool,
    /// The keys whose streams a test drives.
    #[cfg(feature = "testing")]
    stood_in: Vec<crate::key::ElementKey>,
    /// Whether a test looks at the watched files itself.
    #[cfg(feature = "testing")]
    pub(super) looks: Option<Vec<(Address, SubscriptionIdentity, crate::file::watch::Look)>>,
}

impl Default for Flows {
    fn default() -> Flows {
        Flows {
            running: Vec::new(),
            online: true,
            #[cfg(feature = "testing")]
            stood_in: Vec::new(),
            #[cfg(feature = "testing")]
            looks: None,
        }
    }
}

impl FlowState {
    fn task(&self) -> Option<TaskId> {
        match self {
            FlowState::Connecting(task) | FlowState::Open(task, _) => *task,
            _ => None,
        }
    }
}

impl Runtime {
    /// Starts the stream of `owner`'s new `subscription`.
    pub(super) fn start_flow(
        &mut self,
        owner: Address,
        subscription: &ErasedSubscription,
        reads: &Reads,
    ) {
        self.flows.running.push(Running {
            owner,
            identity: subscription.identity.clone(),
            options: subscription.options,
            reads: reads.clone(),
            backoff: subscription.reconnect.clone().map(|backoff| (backoff.clone(), backoff)),
            state: FlowState::Unseen,
            holds: subscription.options.hold.map(|hold| Instant::now() + hold),
        });
        self.connect_flow(self.flows.running.len() - 1);
    }

    /// Gives a stream that goes on what its component's last look asked
    /// for, having read `reads`.
    pub(super) fn keep_flow(
        &mut self,
        owner: Address,
        subscription: &ErasedSubscription,
        reads: &Reads,
    ) {
        let Some(at) = self.flow_of(owner, &subscription.identity) else { return };
        let flow = &mut self.flows.running[at];
        flow.options = subscription.options;
        reads.clone_into(&mut flow.reads);
        let asked = flow.backoff.as_ref().map(|(asked, _)| asked);
        if asked != subscription.reconnect.as_ref() {
            flow.backoff = subscription.reconnect.clone().map(|backoff| (backoff.clone(), backoff));
        }
        // It may go on unseen from now on.
        let flow = &self.flows.running[at];
        if matches!(flow.state, FlowState::Unseen) && !self.rests(flow) {
            self.connect_flow(at);
        }
    }

    pub(super) fn stop_flow(&mut self, owner: Address, identity: &SubscriptionIdentity) {
        let Some(at) = self.flow_of(owner, identity) else { return };
        let flow = self.flows.running.remove(at);
        self.stop_flow_task(&flow.state);
        #[cfg(feature = "testing")]
        if let Some(looks) = &mut self.flows.looks {
            looks.retain(|(subscriber, kept, _)| *subscriber != owner || kept != identity);
        }
    }

    fn stop_flow_task(&mut self, state: &FlowState) {
        if let Some(task) = state.task() {
            let mut outcome = tasks::Outcome::default();
            self.tasks.stop(task, &mut outcome);
            self.deliver(outcome);
        }
    }

    fn flow_of(&self, owner: Address, identity: &SubscriptionIdentity) -> Option<usize> {
        self.flows.running.iter().position(|flow| flow.owner == owner && flow.identity == *identity)
    }

    /// Whether `flow` rests, as one that comes back does while nobody can
    /// see its component.
    fn rests(&self, flow: &Running) -> bool {
        flow.backoff.is_some()
            && !flow.options.background
            && self.window_of(flow.owner).is_some_and(|window| self.is_hidden(window))
    }

    /// Makes the stream `at` in the list, or has it wait for what it
    /// needs first.
    fn connect_flow(&mut self, at: usize) {
        if self.plays() {
            // The recording says what it brought. It connects once that was
            // played.
            self.flows.running[at].state = FlowState::Unseen;
            return;
        }
        let flow = &self.flows.running[at];
        let (owner, comes_back) = (flow.owner, flow.backoff.is_some());
        if self.rests(flow) {
            self.flows.running[at].state = FlowState::Unseen;
            return;
        }
        if comes_back && !self.flows.online {
            self.flows.running[at].state = FlowState::Offline;
            self.tell_of_flow(at, Connection::Offline);
            return;
        }
        #[cfg(feature = "testing")]
        if self.stands_in(at) {
            self.flows.running[at].state = FlowState::Connecting(None);
            return;
        }
        let source = self.subscription(owner, &self.flows.running[at].identity);
        let Some(source) = source.and_then(|subscription| subscription.source.clone()) else {
            self.flows.running[at].state = FlowState::Over;
            return;
        };
        context::start_reads();
        let flow = match source {
            Source::Stream(connect) => connect(),
            Source::Watch(file) => {
                let look = crate::file::watch::Look::at(file);
                #[cfg(feature = "testing")]
                if let Some(looks) = &mut self.flows.looks {
                    context::stop_reads();
                    looks.push((owner, self.flows.running[at].identity.clone(), look));
                    self.flows.running[at].state = FlowState::Over;
                    return;
                }
                crate::file::watch::changes(look)
            }
        };
        let mut reads = context::stop_reads();
        reads.add(&self.flows.running[at].reads);
        let task = self.run_flow(owner, flow, &reads);
        self.flows.running[at].state = FlowState::Connecting(Some(task));
    }

    /// Runs `flow`, which `owner` made of its own state and of what it read,
    /// `reads`: a chain of the app's own, which meets the marks a client
    /// left on them before it sends anything out (section 8.4).
    fn run_flow(&mut self, owner: Address, flow: Flow, reads: &Reads) -> TaskId {
        let chain = Arc::new(Chain::of_app("subscription"));
        chain.note_target(owner);
        chain.note_reads(reads);
        #[cfg(feature = "testing")]
        self.list_chain(&chain);
        let mut outcome = tasks::Outcome::default();
        let record = TaskRecord::flow(flow);
        let (work, priority) = (WorkOf::start(), Priority::Utility);
        let by = Spawner { owner, chain, work, priority, joins: None };
        let task = self.tasks.add(by, record, &mut outcome);
        self.tasks.start_now(task, self.now, &mut outcome);
        self.deliver(outcome);
        task
    }

    /// Takes what the task of a stream told.
    pub(super) fn flowed(&mut self, task: TaskId, told: Flowed) {
        let found = self.flows.running.iter().position(|flow| flow.state.task() == Some(task));
        if let Some(at) = found {
            self.flow_told(at, told);
        }
    }

    fn flow_told(&mut self, at: usize, told: Flowed) {
        let now = self.now;
        let flow = &mut self.flows.running[at];
        match told {
            Flowed::Open => {
                flow.state = FlowState::Open(flow.state.task(), now);
                self.tell_of_flow(at, Connection::Open);
            }
            Flowed::Item(item) => {
                flow.holds = None;
                let (owner, identity) = (flow.owner, flow.identity.clone());
                self.queue_made(owner, &identity, Delivery::Item(item));
            }
            Flowed::Failed(reason) => self.flow_ended(at, Some(reason)),
            Flowed::Ended => self.flow_ended(at, None),
        }
    }

    /// The stream `at` in the list broke for `reason`, or came to its end:
    /// the next try is planned, if it is to come back.
    fn flow_ended(&mut self, at: usize, reason: Option<Text>) {
        // A task that says why it ends has its end to say yet.
        self.stop_flow_task_at(at);
        let random = self.rng.next_u64();
        let (now, online) = (self.now, self.flows.online);
        let flow = &mut self.flows.running[at];
        let Some((_, backoff)) = &mut flow.backoff else {
            if let Some(reason) = reason {
                log::info(format_args!("a subscription's stream failed: {reason:?}"));
            }
            flow.state = FlowState::Over;
            return;
        };
        if let FlowState::Open(_, since) = flow.state
            && now.since(since) >= STEADY
        {
            backoff.reset();
        }
        if !online {
            flow.state = FlowState::Offline;
            return self.tell_of_flow(at, Connection::Offline);
        }
        let after = backoff.next(random);
        flow.state = FlowState::Waiting(now.checked_add(after).unwrap_or(now));
        let reason = reason.unwrap_or_else(|| Text::message("dukui-connection-ended"));
        self.tell_of_flow(at, Connection::Retrying { after, reason });
    }

    fn stop_flow_task_at(&mut self, at: usize) {
        if let Some(task) = self.flows.running[at].state.task() {
            let mut outcome = tasks::Outcome::default();
            self.tasks.stop(task, &mut outcome);
            self.deliver(outcome);
        }
    }

    fn tell_of_flow(&mut self, at: usize, connection: Connection) {
        let flow = &self.flows.running[at];
        if flow.backoff.is_some() {
            let (owner, identity) = (flow.owner, flow.identity.clone());
            self.queue_made(owner, &identity, Delivery::Connection(connection));
        }
    }

    /// Lets go of the connections nobody can see, and tries those whose
    /// time has come.
    pub(super) fn turn_flows(&mut self) {
        for at in 0..self.flows.running.len() {
            let flow = &self.flows.running[at];
            let rests = self.rests(flow);
            match flow.state {
                FlowState::Over => {}
                FlowState::Unseen if rests => {}
                _ if rests => {
                    self.stop_flow_task_at(at);
                    self.flows.running[at].state = FlowState::Unseen;
                }
                FlowState::Unseen => self.connect_flow(at),
                FlowState::Waiting(until) if until <= self.now => self.connect_flow(at),
                _ => {}
            }
        }
    }

    /// Every waiting stream tries now: the clock was set, so that a wait may
    /// last as long as it was set back, or the machine reaches the internet
    /// again.
    pub(super) fn flows_try_now(&mut self) {
        for flow in &mut self.flows.running {
            if let FlowState::Waiting(until) = &mut flow.state {
                *until = self.now;
            }
        }
    }

    /// The machine has a network now, or has none.
    pub(crate) fn flows_online(&mut self, online: bool) {
        self.flows.online = online;
        for at in 0..self.flows.running.len() {
            match self.flows.running[at].state {
                FlowState::Offline if online => self.connect_flow(at),
                FlowState::Waiting(_) if !online => {
                    self.flows.running[at].state = FlowState::Offline;
                    self.tell_of_flow(at, Connection::Offline);
                }
                _ => {}
            }
        }
    }

    /// Until when the next frame waits for the first items of streams that
    /// run for the windows `shown` has.
    pub(crate) fn frame_held(&self, shown: impl Fn(InstanceId) -> bool) -> Option<Instant> {
        let holding = self.flows.running.iter().filter(|flow| flow.holds.is_some());
        let waits = |flow: &&Running| {
            flow.state.task().is_some() && self.window_of(flow.owner).is_some_and(&shown)
        };
        holding.filter(waits).filter_map(|flow| flow.holds).max()
    }

    /// No frame waits any longer.
    pub(crate) fn release_frames(&mut self) {
        for flow in &mut self.flows.running {
            flow.holds = None;
        }
    }

    /// When the first waiting stream tries again.
    pub(super) fn next_flow(&self) -> Option<DateTime> {
        let waits = |flow: &Running| match flow.state {
            FlowState::Waiting(until) => Some(until),
            _ => None,
        };
        self.flows.running.iter().filter_map(waits).min()
    }
}

/// What a test does with the app's streams.
#[cfg(feature = "testing")]
impl Runtime {
    fn stands_in(&self, at: usize) -> bool {
        let key = self.flows.running[at].identity.stream_key();
        key.is_some_and(|key| self.flows.stood_in.contains(key))
    }

    /// Has a test drive the streams with `key`, now and later, in place of
    /// what their factories make.
    pub(crate) fn stand_in(&mut self, key: crate::key::ElementKey) {
        if self.flows.stood_in.contains(&key) {
            return;
        }
        self.flows.stood_in.push(key);
        for at in 0..self.flows.running.len() {
            if self.stands_in(at) && self.flows.running[at].state.task().is_some() {
                self.stop_flow_task_at(at);
                self.flows.running[at].state = FlowState::Connecting(None);
            }
        }
    }

    /// Whether a test's stream with `key` is asked for now, and does not
    /// wait before its next try.
    pub(crate) fn has_stand_in(&self, key: &crate::key::ElementKey) -> bool {
        let live = |flow: &Running| {
            flow.identity.stream_key() == Some(key)
                && matches!(flow.state, FlowState::Connecting(_) | FlowState::Open(..))
        };
        self.flows.running.iter().any(live)
    }

    /// Has each stream with `key` that waits to connect, or is open, tell
    /// `told`, made for each. Returns how many did.
    pub(crate) fn tell_stand_ins(
        &mut self,
        key: &crate::key::ElementKey,
        mut told: impl FnMut() -> Flowed,
    ) -> usize {
        let mut count = 0;
        for at in 0..self.flows.running.len() {
            let flow = &self.flows.running[at];
            if flow.identity.stream_key() != Some(key) {
                continue;
            }
            let told = told();
            match (&flow.state, &told) {
                (FlowState::Connecting(None), Flowed::Open | Flowed::Failed(_))
                | (FlowState::Open(None, _), Flowed::Failed(_)) => {}
                // One that gives something is connected.
                (FlowState::Connecting(None), Flowed::Item(_) | Flowed::Ended) => {
                    self.flow_told(at, Flowed::Open);
                }
                (FlowState::Open(None, _), Flowed::Item(_) | Flowed::Ended) => {}
                _ => continue,
            }
            self.flow_told(at, told);
            count += 1;
        }
        count
    }

    /// Has a test see to the watched files itself, by
    /// [`Runtime::look_at_watched`].
    pub(crate) fn look_by_hand(&mut self) {
        self.flows.looks.get_or_insert_default();
    }

    /// Looks at every watched file, and queues what changed of it.
    pub(crate) fn look_at_watched(&mut self) {
        let mut looks = self.flows.looks.take();
        for (owner, identity, look) in looks.iter_mut().flatten() {
            while let Some(change) = look.look() {
                self.queue_made(*owner, identity, Delivery::Item(Box::new(change)));
            }
        }
        self.flows.looks = looks;
    }
}
