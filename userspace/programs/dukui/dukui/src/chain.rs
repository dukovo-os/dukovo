// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Chains of commands, and the marks a client's or a page's chain leaves
//! (sections 8.4, 9.1 and 42.3 of the design).
//!
//! Every command carries the chain it belongs to: who began it, its first
//! command and what that command declared it `uses`. A client's or a
//! page's chain may reach only what its first command declared, and it
//! marks every state it changes, so work that runs later in another chain
//! is held to what the person allowed the client. A chain that such a
//! chain set going apart (`cx.run_apart`, or a send by a `Sender` in its
//! work) carries its mark: it is held to it from the start, leaves it on
//! what it changes, and reaches no command the person is asked about apart
//! from that chain's first.
//!
//! A chain of the app's own meets the marks of the keys it named with
//! `cx.sending_from`, or else of all it read or changed, a holder's parts
//! only as it reads them. It leaves those of its keys, windows and parts on
//! the keys it touches, as the app copies what a client left, and hands on
//! what it met to a chain it sets going with arguments. What ended while
//! the chain lived it has met still: a mark outlives its model or component
//! for the chains that began before.
//!
//! `chain/met.rs` holds what a chain met and `chain/ages.rs` how old the
//! living chains are. `chain/terms.rs` says what a chain may reach on the
//! answer its first command was given, `chain/saved.rs` keeps marks in
//! files and `chain/number.rs` tells them apart, `chain/notes.rs` has what
//! the service's log is told, and `chain/record.rs` what a test reads of
//! each chain.

mod ages;
mod met;
mod notes;
mod number;
mod record;
mod saved;
mod terms;

use std::borrow::Cow;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dukui_actions_protocol::{By, CallNumber, Client, Stricter as Strictness};

use crate::command::{AnyCommand, Returns};
use crate::context::{self, Reads};
use crate::ids::{Address, InstanceId, ModelId};
use crate::key::ModelKey;
use crate::{AdministratorPlan, Attributes, DateTime, Origin};

use ages::Life;
pub(crate) use ages::{ChainAge, age_now, oldest_living};
use met::MOST_NAMED;
pub(crate) use met::{Handed, Met};
use notes::Notes;
pub(crate) use notes::{fit, take_notes};
use number::Number;
pub(crate) use number::end_numbers;
pub use record::DialogKind;
pub(crate) use record::WorkOf;
use saved::ANOTHER_PROGRAM;
pub(crate) use saved::{SavedMark, saved_marks, window_marks};
pub(crate) use terms::{Refusal, Stricter, Terms, guarded, stricter};

/// How many marks one key or model keeps of the same command's changes
/// for the same client and first command: past it, the last one stands
/// for the changes after it.
const MOST_ALIKE: usize = 8;

/// How many first commands of clients' and pages' chains one chain is held
/// to apart: past it, it reaches no command that is stricter than a plain
/// one.
const MOST_ASKED: usize = 8;

/// Forgets the marks and the notes of the app that ran on this thread
/// before.
pub(crate) fn begin() {
    number::forget();
    drop(take_notes());
}

/// The client's call that began a chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClientCall {
    pub(crate) client: Client,
    pub(crate) call: CallNumber,
    /// The connection it came over, by the app's own count
    /// (`Runtime::client_call`): on each the service gives the numbers of
    /// calls anew, and once it started again those of clients too.
    pub(crate) connection: u64,
    /// The serial for the acts that the desktop's own app said the call is.
    pub(crate) may_act: Option<NonZeroU32>,
    /// The plan that the trusted prompt asked about in the card's place. It is
    /// done: the chain's first command runs only then.
    pub(crate) administered: Option<AdministratorPlan>,
}

/// One chain: the commands that one command set going, all the way down.
#[derive(Debug)]
pub(crate) struct Chain {
    id: ChainAge,
    origin: Origin,
    first: &'static str,
    terms: Terms,
    /// What its first command answers with, which a later one may give.
    returns: Option<Returns>,
    /// The client's call that began it, when one did.
    call: Option<ClientCall>,
    /// Whether a page's call over the bridge began it.
    bridge: bool,
    /// Where it notes what the service's log is told.
    notes: Arc<Notes>,
    state: Mutex<Reached>,
    #[cfg(feature = "testing")]
    record: record::Record,
}

/// What a chain has done so far.
#[derive(Debug, Default)]
struct Reached {
    failed: bool,
    /// The keys `cx.sending_from` named: when there are any, the chain
    /// meets their marks and none of what it read or changed.
    named: Vec<(ModelId, ModelKey)>,
    /// The models and components it read or changed.
    seen: Met,
    /// What the chain that set it going apart had met by then, and the
    /// chains whose changes it reports.
    before: Met,
    /// The marks of a client or a page that it carries itself.
    carried: Vec<Mark>,
    /// The first commands of the clients' and pages' chains that set it
    /// going apart: on the answers those were given it reaches nothing
    /// stricter.
    asked: Vec<Terms>,
    /// Until the person said yes to a page's call: what they are asked about
    /// in it, which the chain does not reach before.
    unasked: Option<Stricter>,
    /// None once a test alone keeps the chain.
    life: Option<Life>,
}

impl Reached {
    /// The chain has met `met` before it began.
    fn met_before(&mut self, met: &Met) {
        self.before.add(met);
        if let Some(life) = &mut self.life {
            life.reach_back(self.before.since);
        }
    }

    /// The chain is held to `terms` as one a client or a page began.
    fn is_asked(&mut self, terms: &Terms) {
        if self.answers_for(terms) {
        } else if self.asked.len() < MOST_ASKED {
            self.asked.push(terms.clone());
        } else {
            self.asked = vec![Terms::plain()];
        }
    }

    /// Whether the chain is held to `terms` already.
    fn answers_for(&self, terms: &Terms) -> bool {
        self.asked.iter().any(|asked| asked == terms || *asked == Terms::plain())
    }
}

impl Chain {
    /// The chain that the page at `origin` begins with `command` over the
    /// bridge. The person is asked about each such command that is marked.
    pub(crate) fn bridged(origin: Origin, command: &dyn AnyCommand) -> Chain {
        let chain = Chain { bridge: true, ..Chain::begun(origin, command) };
        chain.reached().unasked = stricter(&Terms::plain(), &chain.terms);
        chain
    }

    /// A chain begun by `origin` with a command of `attributes` whose ID is
    /// `first`.
    pub(crate) fn new(origin: Origin, first: &'static str, attributes: &Attributes) -> Chain {
        let id = ages::next_age();
        Chain {
            id,
            origin,
            first,
            terms: Terms::of_attributes(attributes),
            returns: attributes.returns,
            call: None,
            bridge: false,
            notes: Notes::of_app(),
            state: Mutex::new(Reached { life: Some(Life::of(id)), ..Reached::default() }),
            #[cfg(feature = "testing")]
            record: record::Record::default(),
        }
    }

    /// The chain that `origin` begins with `command`.
    pub(crate) fn begun(origin: Origin, command: &dyn AnyCommand) -> Chain {
        let terms = Terms::of(command);
        Chain { terms, ..Chain::new(origin, command.id(), &command.attributes()) }
    }

    /// The chain that the client's call `call` begins with `command`.
    pub(crate) fn called(call: ClientCall, command: &dyn AnyCommand) -> Chain {
        let origin = Origin::client(&call.client.name);
        Chain { call: Some(call), ..Chain::begun(origin, command) }
    }

    /// The chain with its first command as strict as its values make it, so
    /// that the answer it was given covers another as strict.
    pub(crate) fn raised(self, stricter: Option<Strictness>) -> Chain {
        Chain { terms: self.terms.raised(stricter), ..self }
    }

    /// The chain of the client's call `call` of a query, which no command
    /// begins: what answers it may use nothing that sends.
    pub(crate) fn asked(call: ClientCall) -> Chain {
        let origin = Origin::client(&call.client.name);
        Chain { call: Some(call), ..Chain::new(origin, "query", &Attributes::new()) }
    }

    /// The client's call that began the chain. One that such a chain set
    /// going apart is no part of the call.
    pub(crate) fn call(&self) -> Option<&ClientCall> {
        self.call.as_ref()
    }

    /// Whether somebody outside of the app waits to hear how the chain ends:
    /// a client, or a page that called over the bridge.
    pub(crate) fn is_waited_for(&self) -> bool {
        self.call.is_some() || self.bridge
    }

    /// The person said yes to the chain's first command.
    pub(crate) fn was_asked(&self) {
        self.reached().unasked = None;
    }

    /// The chain `cx.run_apart` begins in this one with `then`, asked for
    /// by the command `by` at `at`: a chain of the app's own, held to all
    /// that this one is. When this is the app's own too, it has met what
    /// this one had, if `then` has arguments: without any it takes nothing
    /// along, and meets the marks of what it reads itself.
    pub(crate) fn apart(&self, then: &dyn AnyCommand, by: &'static str, at: DateTime) -> Chain {
        let apart = Chain::begun(Origin::App, then);
        self.set_going(apart, by, at, then.has_args())
    }

    /// The chain of the app's own in which it takes what this one, a
    /// client's or a page's, had it opened with by `first`, a command of
    /// `attributes`, at `at`.
    pub(crate) fn opened(
        &self,
        first: &'static str,
        attributes: &Attributes,
        at: DateTime,
    ) -> Chain {
        self.set_going(Chain::new(Origin::App, first, attributes), first, at, true)
    }

    /// `apart`, which the command `by` of this chain sets going at `at`,
    /// `with` something of what it met or without.
    fn set_going(&self, mut apart: Chain, by: &'static str, at: DateTime, with: bool) -> Chain {
        let reached = apart.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        reached.carried = self.leaves(by, at);
        if self.is_outside() {
            reached.is_asked(&self.terms);
        } else {
            self.reached().asked.iter().for_each(|terms| reached.is_asked(terms));
            if with && self.origin == Origin::App {
                reached.met_before(&self.met());
            }
        }
        #[cfg(feature = "testing")]
        apart.record.answer_to(self);
        apart
    }

    /// The chain has met what `handed` marks, copies a sender had.
    pub(crate) fn take_handed(&self, handed: &Handed) {
        let met = Met { handed: handed.clone(), ..Met::default() };
        self.reached().met_before(&met);
    }

    /// The chain holds what one of the age `age` may have met.
    pub(crate) fn reach_back(&self, age: ChainAge) {
        self.reached().met_before(&Met { since: age, ..Met::default() });
    }

    /// The chain is over, though a test keeps it to read.
    #[cfg(feature = "testing")]
    pub(crate) fn end(&self) {
        self.reached().life = None;
    }

    /// A chain of the app's own that no command began: `start`'s, and a
    /// part's or a model's start.
    pub(crate) fn of_app(first: &'static str) -> Chain {
        Chain::new(Origin::App, first, &Attributes::new().internal())
    }

    /// The chain's age, which no other has.
    pub(crate) fn age(&self) -> ChainAge {
        self.id
    }

    pub(crate) fn origin(&self) -> &Origin {
        &self.origin
    }

    /// The ID of the chain's first command.
    pub(crate) fn first(&self) -> &'static str {
        self.first
    }

    /// The terms that the person was asked about its first command on.
    pub(crate) fn terms(&self) -> &Terms {
        &self.terms
    }

    /// What the chain's first command answers with.
    pub(crate) fn returns(&self) -> Option<Returns> {
        self.returns
    }

    /// Whether the chain could have met a mark: it is the app's own (a
    /// client's or a page's is held to its first command's `uses`
    /// instead, section 8.4), and it named, read or changed something, or
    /// carries a mark.
    pub(crate) fn may_meet_marks(&self) -> bool {
        if self.origin != Origin::App {
            return false;
        }
        let reached = self.reached();
        !(reached.named.is_empty()
            && reached.seen.is_empty()
            && reached.before.is_empty()
            && reached.carried.is_empty())
    }

    fn reached(&self) -> MutexGuard<'_, Reached> {
        // What a chain reached stays true if a thread panicked holding it.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn has_failed(&self) -> bool {
        self.reached().failed
    }

    pub(crate) fn fail(&self) {
        self.reached().failed = true;
    }

    pub(crate) fn name_key(&self, model: ModelId, key: ModelKey) {
        let mut reached = self.reached();
        if reached.named.iter().any(|(m, k)| *m == model && *k == key) {
            return;
        }
        // The first stays, which says that keys were named.
        if reached.named.len() == MOST_NAMED {
            reached.before.add_named(model);
        } else {
            reached.named.push((model, key));
        }
    }

    pub(crate) fn note_model(&self, model: ModelId) {
        self.reached().seen.add_model(model);
    }

    /// Notes `to`, which runs a command of this chain.
    pub(crate) fn note_target(&self, to: Address) {
        match to {
            Address::Model(model) => self.note_model(model),
            Address::Instance(instance) => self.note_instance(instance),
        }
    }

    /// Notes the models and the parts that the app's code read in this
    /// chain.
    pub(crate) fn note_reads(&self, reads: &Reads) {
        let mut reached = self.reached();
        reads.models.iter().for_each(|&model| reached.seen.add_model(model));
        reads.parts.iter().for_each(|&part| reached.seen.add_instance(part));
    }

    /// Calls `make`, the app's closure that makes a command of this chain,
    /// and notes what it reads: what it puts into the command may be what a
    /// client left there. What it sends by a `Sender` is this chain's.
    pub(crate) fn making<T>(self: &Arc<Chain>, make: impl FnOnce() -> T) -> T {
        let (made, reads) = context::running_in(self, self.first, || context::reads_of(make));
        self.note_reads(&reads);
        made
    }

    pub(crate) fn note_instance(&self, instance: InstanceId) {
        self.reached().seen.add_instance(instance);
    }

    /// Whether the chain was begun by a client or a page, which it is held
    /// to and which marks what it changes.
    pub(crate) fn is_outside(&self) -> bool {
        matches!(self.origin, Origin::Client(_) | Origin::Page(_))
    }

    /// Whether the chain is a client's or a page's, or was set going apart
    /// by one: what it changes is marked, and what it sends later in a
    /// chain of its own is too.
    pub(crate) fn leaves_marks(&self) -> bool {
        self.is_outside() || self.reached().carried.iter().any(|mark| !mark.has_ended())
    }

    /// Whether a client began the chain or one that set it going apart, and
    /// if so whether with a `view` command.
    pub(crate) fn by_client(&self) -> Option<bool> {
        let is_client = |origin: &Origin| matches!(origin, Origin::Client(_));
        if is_client(&self.origin) {
            return Some(self.terms.views());
        }
        let reached = self.reached();
        let carries = reached.carried.iter().any(|mark| is_client(&mark.origin));
        carries.then(|| reached.asked.iter().any(Terms::views))
    }

    /// Why a command of `terms` may not run in this chain, before any marks
    /// are asked about: a client or a page never reaches a command marked
    /// `not_scriptable`, one whose `uses` names a sending or always-asked
    /// identifier its first command did not declare, nor one the person is
    /// to be asked about apart from the first. A chain of the app's own that
    /// one of theirs set going apart is held to that first command too, but
    /// for the identifiers, which the mark it carries holds back.
    pub(crate) fn refusal(&self, terms: &Terms) -> Option<Refusal> {
        if self.is_outside() {
            let unasked = self.reached().unasked;
            return self.terms.refusal(terms).or(unasked.map(Refusal::Stricter));
        }
        self.reached().asked.iter().find_map(|asked| asked.refusal_apart(terms))
    }

    /// Why `work` in this chain may not use `identifier`, before any marks
    /// are asked about: a client's or a page's chain uses only what its
    /// first command declared, and the work of a `local` command in it
    /// sends nothing out of the app.
    pub(crate) fn use_refusal(&self, work: WorkOf, identifier: &'static str) -> Option<Refusal> {
        if !self.is_outside() {
            return None;
        }
        let refusal = self.terms.use_refusal(identifier);
        refusal.or_else(|| work.keeps_in(identifier).then_some(Refusal::Local(identifier)))
    }

    /// What the chain has met, for the marks' check: the keys it named, or
    /// else every model and component it read or changed, and what was met
    /// before it.
    pub(crate) fn met(&self) -> Met {
        let reached = self.reached();
        let mut met = reached.before.clone();
        if reached.named.is_empty() {
            met.add(&reached.seen);
        } else {
            for (model, key) in &reached.named {
                met.add_key(*model, key);
            }
        }
        met.since = met.since.min(self.id);
        met
    }

    /// Whether a report of `other`'s change may run in this chain: it meets
    /// what `other` met and carries what it carried.
    pub(crate) fn covers(&self, other: &Chain) -> bool {
        if self.id == other.id || self.origin != Origin::App {
            return true;
        }
        let (carried, asked) = {
            let other = other.reached();
            (other.carried.clone(), other.asked.clone())
        };
        let met = self.met().covers(&other.met());
        let reached = self.reached();
        met && carried.iter().all(|mark| stand_for(&reached.carried, mark))
            && asked.iter().all(|terms| reached.answers_for(terms))
    }

    /// A chain like this one that also met what `other` met, carries what it
    /// carried and is held to all it was: the one that reports the changes
    /// of both, which are of the same client's call if they are of one's. It
    /// has failed when both have.
    pub(crate) fn joined(&self, other: &Chain) -> Chain {
        let mut joined = Chain {
            terms: self.terms.clone(),
            call: self.call.clone(),
            ..Chain::new(self.origin.clone(), self.first, &Attributes::new())
        };
        let reached = joined.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        reached.failed = self.has_failed() && other.has_failed();
        for chain in [self, other] {
            reached.met_before(&chain.met());
            // Both go on with these, so a card for either names one by the
            // same number.
            let mut chain = chain.reached();
            chain.carried.iter_mut().for_each(Mark::give_number);
            chain.carried.iter().for_each(|mark| add_mark(&mut reached.carried, mark.clone()));
            chain.asked.iter().for_each(|terms| reached.is_asked(terms));
        }
        #[cfg(feature = "testing")]
        for chain in [self, other] {
            joined.record.answer_with(chain);
        }
        joined
    }

    /// Whether both chains began with commands that hold them to the same,
    /// so work of the one may be charged to the other.
    pub(crate) fn declares_as(&self, other: &Chain) -> bool {
        if self.is_outside() {
            self.terms.hold_as(&other.terms)
        } else {
            self.terms.declare_as(&other.terms)
        }
    }

    /// The marks this chain leaves on what `command` changes, at `at`: a
    /// client's or a page's its own, and one set going apart by such a
    /// chain those it carries.
    pub(crate) fn leaves(&self, command: &'static str, at: DateTime) -> Vec<Mark> {
        if self.is_outside() {
            return vec![Mark {
                chain: self.id,
                origin: self.origin.clone(),
                first: Cow::Borrowed(self.first),
                first_uses: self.terms.allowed(),
                at,
                command: Cow::Borrowed(command),
                allowed: Vec::new(),
                number: None,
            }];
        }
        let mut marks: Vec<Mark> = Vec::new();
        for carried in self.reached().carried.iter().filter(|mark| !mark.has_ended()) {
            let carried = carried.clone().unnumbered();
            let command = Cow::Borrowed(command);
            add_mark(&mut marks, Mark { at, command, allowed: Vec::new(), ..carried });
        }
        marks
    }

    /// The marks the chain carries itself.
    pub(crate) fn carried(&self) -> Vec<Mark> {
        self.reached().carried.iter().filter(|mark| !mark.has_ended()).cloned().collect()
    }

    /// Those marks for a card, which names each by its number. They are on
    /// nothing of the app's, so they have none until a card needs it.
    pub(crate) fn carried_numbered(&self) -> Vec<Mark> {
        self.reached().carried.iter_mut().for_each(Mark::give_number);
        self.carried()
    }

    /// The person allowed `identifier` for the marks of these `numbers`,
    /// among them those the chain carries and those a sender handed it.
    pub(crate) fn allow(&self, identifier: &'static str, numbers: &[u64]) {
        let mut reached = self.reached();
        let reached = &mut *reached;
        let marks = reached.carried.iter_mut().chain(reached.before.handed.marks_mut());
        marks.filter(|mark| mark.is_of(numbers)).for_each(|mark| mark.allow(identifier));
    }
}

/// What a client's or a page's chain left on a state it changed: who, by
/// which first command, when, and through which command. A mark is never
/// replaced, and lives as long as the model or component it marks, in
/// their files too, or until `cx.removed` tells that its key is gone. The
/// chains that began before an end meet it still. It ends for them too when
/// the person takes the app back from the client that left it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mark {
    /// The chain that left it: 0 for one of an earlier run of the app.
    chain: ChainAge,
    pub(crate) origin: Origin,
    pub(crate) first: Cow<'static, str>,
    /// The guarded identifiers its first command allows, in the order
    /// `terms` gives them.
    first_uses: Vec<&'static str>,
    pub(crate) at: DateTime,
    pub(crate) command: Cow<'static, str>,
    /// The identifiers the person allowed for it on the marks' card.
    allowed: Vec<&'static str>,
    /// What the service knows it by, once it is on something of the app's.
    /// Copies that chains keep of it have the same, and a copy on another
    /// key is a mark of its own.
    number: Option<Number>,
}

impl Mark {
    /// Whether this mark holds back `identifier` in a chain other than its
    /// own: its first command did not declare it, and the person has not
    /// allowed it.
    pub(crate) fn holds(&self, identifier: &str, chain: &Chain) -> bool {
        self.is_apart(identifier, chain) && !self.is_allowed(identifier)
    }

    /// Whether it is another chain's than `chain`, whose first command did
    /// not declare `identifier`.
    pub(crate) fn is_apart(&self, identifier: &str, chain: &Chain) -> bool {
        self.chain != chain.id && !self.first_uses.contains(&identifier)
    }

    /// Whether the person allowed `identifier` for it on a card, or ended
    /// it.
    pub(crate) fn is_allowed(&self, identifier: &str) -> bool {
        self.allowed.contains(&identifier) || self.has_ended()
    }

    /// Gives the mark a number, if it has none.
    pub(crate) fn give_number(&mut self) {
        self.number.get_or_insert_with(Number::draw);
    }

    /// The mark with a number.
    pub(crate) fn numbered(mut self) -> Mark {
        self.give_number();
        self
    }

    /// The mark as one that is on something else, which has a number of its
    /// own to come.
    pub(crate) fn unnumbered(self) -> Mark {
        Mark { number: None, ..self }
    }

    /// The number the service knows it by, if it has one.
    pub(crate) fn known_by(&self) -> Option<u64> {
        self.number.as_ref().map(Number::get)
    }

    /// Whether it is a mark of one of these `numbers`.
    pub(crate) fn is_of(&self, numbers: &[u64]) -> bool {
        self.known_by().is_some_and(|number| numbers.contains(&number))
    }

    /// Whether the person ended it, by taking the app back from its client.
    pub(crate) fn has_ended(&self) -> bool {
        self.number.as_ref().is_some_and(Number::has_ended)
    }

    /// The person is asked about it on a card, by the item it is on.
    pub(crate) fn ask_about(&self) {
        if let Some(number) = &self.number {
            number.ask();
        }
    }

    /// The mark as the service is told of it, on `item`, unless it has no
    /// number.
    pub(crate) fn told(&self, item: String) -> Option<dukui_actions_protocol::Mark> {
        let by = if self.is_another_program_s() {
            By::Program { program: ANOTHER_PROGRAM.to_owned() }
        } else {
            notes::named(&self.origin)?
        };
        Some(dukui_actions_protocol::Mark {
            number: self.known_by()?,
            by,
            action: fit(&self.first),
            item,
            at: self.at.unix_seconds(),
        })
    }

    pub(crate) fn allow(&mut self, identifier: &'static str) {
        if !self.allowed.contains(&identifier) {
            self.allowed.push(identifier);
        }
    }

    /// The age of the chain that left it, before which nothing was the
    /// client's by it.
    pub(crate) fn since(&self) -> ChainAge {
        self.chain
    }

    /// Whether `other` marks the same change: the same chain and
    /// changing command, while the person has allowed nothing for this
    /// one that `other` holds back. The earlier is kept; a change after an
    /// allowing is marked anew, so the allowing never covers it. So is one
    /// after the person was asked about this mark: what they looked at was
    /// not that change's.
    ///
    /// A mark of an earlier run no longer tells its chain, so its instant
    /// tells it from another call's. One mark stands for every change that
    /// other programs made, which each start of the app may find.
    pub(crate) fn same_as(&self, other: &Mark) -> bool {
        self.chain == other.chain
            && (self.number == other.number || !self.number.as_ref().is_some_and(Number::was_asked))
            && (self.chain != 0 || self.at == other.at || self.is_another_program_s())
            && self.is_like(other)
    }

    /// Whether `other` marks another change of the same kind: the same
    /// command's, for the same client or page and first command, while this
    /// one holds back all that `other` does.
    fn is_like(&self, other: &Mark) -> bool {
        self.command == other.command
            && self.origin == other.origin
            && self.first == other.first
            && self.first_uses == other.first_uses
            && self.allowed.iter().all(|identifier| other.allowed.contains(identifier))
    }
}

/// Whether `marks` hold back all that they would with `mark` among them:
/// one is the same, or as many as are kept are like it.
fn stand_for(marks: &[Mark], mark: &Mark) -> bool {
    marks.iter().any(|kept| kept.same_as(mark)) || alike(marks, mark) >= MOST_ALIKE
}

/// How many of `marks` are like `mark`.
fn alike(marks: &[Mark], mark: &Mark) -> usize {
    marks.iter().filter(|kept| kept.is_like(mark)).count()
}

/// Adds `mark` to `marks` unless one the same is there already.
pub(crate) fn add_mark(marks: &mut Vec<Mark>, mark: Mark) {
    if marks.iter().any(|kept| kept.same_as(&mark)) {
        return;
    }
    if alike(marks, &mark) >= MOST_ALIKE
        && let Some(last) = marks.iter_mut().rfind(|kept| kept.is_like(&mark))
    {
        // It stands for the one before too, for which no more was allowed.
        let allowed = std::mem::take(&mut last.allowed);
        *last = Mark { allowed, ..mark };
    } else {
        marks.push(mark);
    }
}

/// What the marks' card asks the person (section 8.4), for a test that
/// answers at once: whether a chain may go on to `identifier` though it met
/// marks whose first commands did not declare it.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug)]
#[cfg_attr(not(test), expect(dead_code, reason = "DukUI's own tests alone read it"))]
pub(crate) struct ConsentRequest<'a> {
    pub(crate) identifier: &'static str,
    pub(crate) marks: &'a [Mark],
}

#[cfg(test)]
mod tests;
