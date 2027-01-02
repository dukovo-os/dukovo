// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What became of each client's call that runs (section 43.4 of the
//! design): how its command ended, whether one it set going was refused,
//! how far its tasks are and what its chain touched.
//!
//! `actions/calls.rs` starts a call with [`Runtime::run_call`] and looks at
//! its [`Work`] until it is over. The runtime tells [`Called`] as things
//! happen: `run` and `refuse` of commands, `deliver` of tasks. Only what
//! runs in the call's own chain counts, by the chain itself: a number may
//! come again on another connection.

use std::any::Any;
use std::collections::HashSet;
use std::sync::Arc;

use serde_json::Value;

use super::{Queued, Runtime, Sending};
use crate::Text;
use crate::chain::{Chain, WorkOf};
use crate::command::{AnyCommand, Attributes, Returns, label_message};
use crate::context::Reads;
use crate::ids::{Address, InstanceId, ModelId, StepId};
use crate::inspector::record::Via;
use crate::key::ModelKey;
use crate::task::tasks::{Outcome, Spawner};
use crate::task::{Making, Priority, Report, TaskRecord};

/// The most items one call is noted to have touched: more than the person
/// looks through in the log. The first ones stay.
const TOUCHED_MOST: usize = 1000;

/// The calls that run, and what changed since the watched queries were
/// asked.
#[derive(Default)]
pub(crate) struct Called {
    works: Vec<Work>,
    /// Whether queries are watched, so that changes are noted.
    watches: bool,
    /// The models and components that changed since the last look.
    changed: HashSet<Address>,
    /// A command that a client set going ran since this was last asked, and
    /// whether a `view` command was or set going one that did.
    by_client: Option<bool>,
}

/// What a call came to so far.
pub(crate) struct Work {
    chain: Arc<Chain>,
    /// How the command the client called ended: none while it has not run,
    /// and for good once it was dropped.
    pub(crate) first: Option<First>,
    /// The type the client waits for a value of.
    returns: Option<Returns>,
    /// Why a command it set going was refused or failed, with nobody in the
    /// app to hear it.
    pub(crate) fell: Option<Fell>,
    /// Why something it asked for did not come, which only the person may ask
    /// for. What the app itself says of the call goes before it.
    pub(crate) unopened: Option<Text>,
    /// The app stopped a task of it, and why, if it said.
    pub(crate) stopped: Option<Option<Text>>,
    /// The newest report of its progress, which is taken as it is told.
    pub(crate) told: Option<Report>,
    /// What its chain touched, each with whether it was removed, in the
    /// order first touched.
    pub(crate) touched: Vec<(ModelId, ModelKey, bool)>,
    had: HashSet<(ModelId, ModelKey)>,
    /// The undo step it records into.
    step: StepId,
}

/// How the command a client called ended.
#[derive(Debug, PartialEq)]
pub(crate) enum First {
    /// It ran, with the reply to one that `returns` a value once there is
    /// one: its own, or that of a later command of the call.
    Ran(Option<Value>),
    Refused(Text),
    Failed(Text),
}

/// Why something a call set going came to nothing.
#[derive(Debug, PartialEq)]
pub(crate) enum Fell {
    Refused(Text),
    Failed(Text),
}

/// What a command that ran did, as far as a client hears of it.
pub(super) struct Ran<'a> {
    pub(super) to: Address,
    /// Whether it changes only what a window shows.
    pub(super) views: bool,
    /// Whether another command of the app's waits to hear how it ended.
    pub(super) is_heard: bool,
    pub(super) returns: Option<Returns>,
    pub(super) reply: Option<&'a dyn Any>,
    pub(super) failed: Option<&'a Text>,
    pub(super) progress: &'a [Report],
    pub(super) touched: &'a [ModelKey],
    pub(super) removed: &'a [ModelKey],
}

impl Work {
    fn new(chain: &Arc<Chain>, step: StepId) -> Work {
        Work {
            chain: Arc::clone(chain),
            first: None,
            returns: None,
            fell: None,
            unopened: None,
            stopped: None,
            told: None,
            touched: Vec::new(),
            had: HashSet::new(),
            step,
        }
    }

    fn touch(&mut self, model: ModelId, key: &ModelKey, removed: bool) {
        let named = (model, key.clone());
        if self.had.contains(&named) {
            // Removed after it was changed, or put back after it was
            // removed.
            let had = self.touched.iter_mut().find(|(m, k, _)| *m == model && k == key);
            if let Some((.., was)) = had {
                *was = removed;
            }
        } else if self.touched.len() < TOUCHED_MOST {
            self.had.insert(named);
            self.touched.push((model, key.clone(), removed));
        }
    }
}

impl Called {
    fn of(&mut self, chain: &Arc<Chain>) -> Option<&mut Work> {
        self.works.iter_mut().find(|work| Arc::ptr_eq(&work.chain, chain))
    }

    /// A command in `chain` ran.
    pub(super) fn ran(&mut self, chain: &Arc<Chain>, ran: &Ran<'_>) {
        // By the chain, for what a call set going may run long after it was
        // answered.
        if let Some(views) = chain.by_client() {
            self.by_client = Some(self.by_client == Some(true) || views || ran.views);
        }
        let Some(work) = self.works.iter_mut().find(|work| Arc::ptr_eq(&work.chain, chain)) else {
            return;
        };
        if let Address::Model(model) = ran.to {
            for key in ran.touched {
                work.touch(model, key, false);
            }
            for key in ran.removed {
                work.touch(model, key, true);
            }
        }
        if let Some(report) = ran.progress.last() {
            work.told = Some(report.clone());
        }
        // A later command need not be marked: it replies for the first.
        let returns = ran.returns.or(work.returns);
        let reply = returns.and_then(|returns| returns.json(ran.reply?));
        match (&mut work.first, ran.failed) {
            (None, Some(why)) => work.first = Some(First::Failed(why.clone())),
            (None, None) => {
                work.returns = ran.returns;
                work.first = Some(First::Ran(reply));
            }
            (Some(_), Some(why)) if !ran.is_heard => {
                work.fell.get_or_insert_with(|| Fell::Failed(why.clone()));
            }
            // What is said to a sender's `.then` is for that alone.
            (Some(First::Ran(answer @ None)), None)
                if !ran.is_heard && work.returns.is_some() && work.returns == returns =>
            {
                *answer = reply;
            }
            _ => {}
        }
    }

    /// `item` was refused, for `why`.
    pub(super) fn refused(&mut self, item: &Queued, why: &Text) {
        // A refusal that ends the chain is the call's end, whoever in the
        // app hears it.
        let ends = item.then.is_none() || item.chain.has_failed();
        let Some(work) = self.of(&item.chain) else { return };
        if work.first.is_none() {
            work.first = Some(First::Refused(why.clone()));
        } else if ends {
            work.fell.get_or_insert_with(|| Fell::Refused(why.clone()));
        }
    }

    /// What `chain` asked for was not done, for `why`, as an address that
    /// did not open.
    pub(super) fn not_done(&mut self, chain: &Arc<Chain>, why: &Text) {
        if let Some(work) = self.of(chain) {
            work.fell.get_or_insert_with(|| Fell::Refused(why.clone()));
        }
    }

    /// What `chain` asked for is the person's alone to ask for, for `why`.
    pub(super) fn unopened(&mut self, chain: &Arc<Chain>, why: Text) {
        if let Some(work) = self.of(chain) {
            work.unopened.get_or_insert(why);
        }
    }

    /// Takes what became of the tasks of calls.
    pub(super) fn tasks(&mut self, outcome: &mut Outcome) {
        for (chain, why) in outcome.stopped.drain(..) {
            if let Some(work) = self.of(&chain) {
                work.stopped.get_or_insert(why);
            }
        }
        for (chain, report) in outcome.told.drain(..) {
            if let Some(work) = self.of(&chain) {
                work.told = Some(report);
            }
        }
    }

    /// `what` changed.
    pub(super) fn changed(&mut self, what: Address) {
        if self.watches {
            self.changed.insert(what);
        }
    }
}

impl Runtime {
    /// Runs `command` in `chain`, that of the client's call which begins
    /// with it, now, in the batch under way. A model's records its undo
    /// step in the history of the window whose root is `history`, for it
    /// comes from none.
    pub(crate) fn run_call(
        &mut self,
        to: Address,
        command: Box<dyn AnyCommand>,
        chain: &Arc<Chain>,
        history: Option<InstanceId>,
    ) {
        let step = StepId::new();
        self.called.works.push(Work::new(chain, step));
        let window = self.window_of(to);
        self.note_sent(&Sending {
            to,
            command: &*command,
            by: chain.origin(),
            via: Via::App,
            window: history.or(window),
            edit: None,
            opened: false,
        });
        self.run_group(vec![Queued {
            window,
            history: history.filter(|_| window.is_none()),
            joins: Some(step),
            is_done: chain.call().is_some_and(|call| call.administered.is_some()),
            ..Queued::new(to, command, Arc::clone(chain))
        }]);
        let by = chain.call().map(|call| call.client.name.clone());
        if let Some(step) = self.step_mut(step) {
            step.by = by;
        }
    }

    /// Has `command` run in `chain`, that of a page's call which begins with
    /// it, in the next batch.
    pub(crate) fn queue_call(
        &mut self,
        to: Address,
        command: Box<dyn AnyCommand>,
        chain: &Arc<Chain>,
    ) {
        let step = StepId::new();
        self.called.works.push(Work::new(chain, step));
        let window = self.window_of(to);
        self.note_sent(&Sending {
            to,
            command: &*command,
            by: chain.origin(),
            via: Via::App,
            window,
            edit: None,
            opened: false,
        });
        self.input.push_back(vec![Queued {
            window,
            joins: Some(step),
            ..Queued::new(to, command, Arc::clone(chain))
        }]);
    }

    /// The undo step that the call of `chain` left, if it left one, names
    /// `by` as whose it is.
    pub(crate) fn name_step(&mut self, chain: &Arc<Chain>, by: &str) {
        let Some(step) = self.called.of(chain).map(|work| work.step) else { return };
        if let Some(step) = self.step_mut(step) {
            step.by = Some(by.to_owned());
        }
    }

    /// Has a task of `owner`'s in `chain`, a client's, make the answer of a
    /// query it asked, which `land` takes.
    pub(crate) fn answer_later<O: Send + 'static>(
        &mut self,
        owner: Address,
        chain: &Arc<Chain>,
        answer: Making<O>,
        land: impl FnOnce(O) + 'static,
    ) {
        let by = Spawner {
            owner,
            chain: Arc::clone(chain),
            work: WorkOf::command("query", &Attributes::new()),
            priority: Priority::UserInitiated,
            joins: None,
        };
        self.tasks.life(owner);
        let mut outcome = Outcome::default();
        self.tasks.add(by, TaskRecord::own(answer, land), &mut outcome);
        self.deliver(outcome);
    }

    /// Whether commands that a client set going ran since this was last
    /// asked, and if so whether a `view` command was among them or what set
    /// one going.
    pub(crate) fn take_by_client(&mut self) -> Option<bool> {
        self.called.by_client.take()
    }

    /// What became of the call of `chain`, while it runs.
    pub(crate) fn work_of(&mut self, chain: &Arc<Chain>) -> Option<&mut Work> {
        self.called.of(chain)
    }

    /// Whether commands of the call of `chain` are on their way, or its
    /// tasks work on.
    pub(crate) fn goes_on(&self, chain: &Arc<Chain>) -> bool {
        self.tasks.work_for(chain) || self.sends_in(chain)
    }

    /// Whether commands of `chain` wait for the next batch.
    pub(crate) fn sends_in(&self, chain: &Arc<Chain>) -> bool {
        self.input.iter().flatten().any(|item| Arc::ptr_eq(&item.chain, chain))
    }

    /// The call of `chain` is over, and nothing of it is noted any more.
    pub(crate) fn end_call(&mut self, chain: &Arc<Chain>) -> Option<Work> {
        let at = self.called.works.iter().position(|work| Arc::ptr_eq(&work.chain, chain))?;
        Some(self.called.works.swap_remove(at))
    }

    /// The person stopped the client of the call of `chain`: its tasks are
    /// told so before they end.
    pub(crate) fn hold_call(&self, chain: &Arc<Chain>) {
        self.tasks.hold(chain);
    }

    /// The client gave up the call of `chain`: its tasks end, and what has
    /// not run of it does not.
    pub(crate) fn give_up_call(&mut self, chain: &Arc<Chain>) {
        chain.fail();
        let mut outcome = Outcome::default();
        self.tasks.give_up(chain, &mut outcome);
        self.deliver(outcome);
    }

    /// The name, in English, of the undo step the call of `chain` left, if
    /// it left one.
    pub(crate) fn undo_of(&self, chain: &Arc<Chain>) -> Option<String> {
        let work = self.called.works.iter().find(|work| Arc::ptr_eq(&work.chain, chain))?;
        let step = self.history.iter().find(|step| step.id == work.step)?;
        let lead = step.lead.as_ref().filter(|_| !step.inverses.is_empty())?;
        let named = lead.message().and_then(|message| message.english_attribute("undo"));
        Some(named.unwrap_or_else(|| label_message(&**lead).in_english()))
    }

    /// Whether changes are noted from now on, for watched queries.
    pub(crate) fn watch_changes(&mut self, watches: bool) {
        self.called.watches = watches;
        if !watches {
            self.called.changed.clear();
        }
    }

    /// Whether `owner`, or something of `reads`, changed since the last
    /// [`Runtime::changes_seen`].
    pub(crate) fn changed_any(&self, owner: Address, reads: &Reads) -> bool {
        self.called.changed.iter().any(|changed| *changed == owner || reads.has(*changed))
    }

    /// Whether anything changed since then.
    pub(crate) fn has_changes(&self) -> bool {
        !self.called.changed.is_empty()
    }

    /// The changes noted so far were looked at.
    pub(crate) fn changes_seen(&mut self) {
        self.called.changed.clear();
    }
}
