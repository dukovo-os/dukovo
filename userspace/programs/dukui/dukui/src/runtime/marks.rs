// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The marks that clients' and pages' chains leave on the app's state, and
//! what a chain that met one may still do (section 8.4 of the design).
//!
//! A mark is on a key of a model that reports its keys, on a whole model,
//! or on a component. It ends with what it is on, and a chain that began
//! before may hold a copy of that still. So the marks of a removed key go
//! to `gone`, where an undo finds them too, and those of an ended model or
//! component to [`Ended`], until no chain that old lives.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use super::{Runtime, UndoStep};
use crate::Origin;
use crate::chain::{
    self, Chain, ChainAge, Handed, Mark, Met, SavedMark, add_mark, age_now, oldest_living,
};
use crate::command::AnyCommand;
use crate::ids::{Address, InstanceId, ModelId};
use crate::key::{KeyName, ModelKey};
use crate::task::{Handing, MadeIn, Sent};

/// How many keys of a model are marked apart: past it, a client's change
/// marks the whole model, which holds back at least as much.
pub(super) const MOST_MARKED_KEYS: usize = 4096;

/// How many marks one card names: as many items as windowd(8) shows on one.
/// The person's yes is for those, and the rest are asked about after them.
pub(super) const MARKS_ON_A_CARD: usize = 64;

/// A mark that a chain met or that is on the app's state, with what it is
/// on: the model and the text of the key, for one on a single item.
#[derive(Clone, Debug)]
pub(super) struct Found {
    pub(super) on: Option<(ModelId, String)>,
    pub(super) mark: Mark,
}

impl Found {
    pub(super) fn new(on: On<'_>, mark: &Mark) -> Found {
        Found { on: on.map(|(model, key)| (model, key.to_owned())), mark: mark.clone() }
    }
}

/// The model and the text of the key that a mark is on, or none for one on
/// a whole model or component, or on what a chain carries.
pub(super) type On<'a> = Option<(ModelId, &'a str)>;

/// The marks on one model.
#[derive(Debug, Default)]
pub(super) struct ModelMarks {
    /// Those on the whole model.
    pub(super) whole: Vec<Mark>,
    /// Those on single keys, in a model that reports them.
    pub(super) keys: BTreeMap<KeyName, Vec<Mark>>,
    /// Those of removed keys: an undo may bring a key back, and a chain
    /// that met it before may still send what it held.
    gone: BTreeMap<KeyName, Gone>,
}

/// What a command says it changed in a model.
pub(super) struct Changes<'a> {
    /// The keys it touched, those it removed among them.
    pub(super) touched: &'a [ModelKey],
    pub(super) touched_all: bool,
    pub(super) removed: &'a [ModelKey],
}

/// The marks of a key that was removed.
#[derive(Debug)]
struct Gone {
    marks: Vec<Mark>,
    /// The chains older than this one may have met the key.
    at: ChainAge,
}

/// What may still need the marks of a key that was removed.
pub(super) struct Past {
    /// The oldest chain that lives.
    living: ChainAge,
    /// The age no chain had reached as the batch began: the steps of what
    /// was removed since are yet to be recorded.
    batch: ChainAge,
    /// What the steps of undo and redo recorded, from one age to another.
    steps: Vec<(ChainAge, ChainAge)>,
}

impl Past {
    /// Whether a chain may hold what the key had, or a step bring it back:
    /// one that recorded something between the first mark and the removal.
    fn holds(&self, gone: &Gone) -> bool {
        let since = gone.marks.iter().map(Mark::since).min().unwrap_or_default();
        self.living < gone.at
            || self.batch <= gone.at
            || self.steps.iter().any(|&(from, to)| from <= gone.at && since <= to)
    }
}

impl Changes<'_> {
    /// The keys whose items it left changed.
    fn left(&self) -> impl Iterator<Item = &ModelKey> {
        let removed: HashSet<&ModelKey> = self.removed.iter().collect();
        self.touched.iter().filter(move |key| !removed.contains(key))
    }
}

/// The names that marks of `keys` may be under.
fn names<'a>(keys: impl Iterator<Item = &'a ModelKey>) -> BTreeSet<KeyName> {
    keys.filter_map(ModelKey::name).flat_map(KeyName::both).collect()
}

impl ModelMarks {
    /// Copies of `marks` on a whole model that is made with them, each a
    /// mark of its own.
    pub(super) fn on_whole(marks: &[Mark]) -> ModelMarks {
        let whole = marks.iter().map(|mark| mark.clone().unnumbered().numbered()).collect();
        ModelMarks { whole, ..ModelMarks::default() }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.whole.is_empty() && self.keys.is_empty() && self.gone.is_empty()
    }

    /// Marks the key named `name`, or the whole model when as many keys as
    /// are told apart are marked.
    pub(super) fn mark_key(&mut self, name: KeyName, mark: Mark) {
        if self.keys.len() < MOST_MARKED_KEYS || self.keys.contains_key(&name) {
            add_mark(self.keys.entry(name).or_default(), mark.numbered());
        } else {
            self.mark_whole(mark);
        }
    }

    pub(super) fn mark_whole(&mut self, mark: Mark) {
        add_mark(&mut self.whole, mark.numbered());
    }

    /// Adds the marks `left` by a client's or a page's chain, or one it set
    /// going, that made `changes` in a model that `reports` its keys or
    /// does not. A key it removed holds nothing of it.
    fn mark(&mut self, left: Vec<Mark>, changes: &Changes<'_>, reports: bool) {
        let keys: Option<Vec<KeyName>> = changes.left().map(ModelKey::name).collect();
        match keys {
            Some(keys)
                if reports
                    && !changes.touched_all
                    && self.keys.len() + keys.len() <= MOST_MARKED_KEYS =>
            {
                for key in keys {
                    left.iter().for_each(|mark| self.mark_key(key.clone(), mark.clone()));
                }
            }
            _ => left.into_iter().for_each(|mark| self.mark_whole(mark)),
        }
    }

    /// Adds `copies`, marks a chain of the app's own met, to each key it
    /// left changed, and says whether any was not there. A key that no file
    /// can name stands for its model, as for a client's change.
    fn copy(&mut self, copies: &[Mark], changes: &Changes<'_>) -> bool {
        let mut changed = false;
        for key in changes.left() {
            let name = key.name();
            for mark in copies {
                let there = name.iter().flat_map(|name| name.clone().both());
                let there = there.filter_map(|name| self.keys.get(&name)).flatten();
                if there.chain(&self.whole).any(|kept| kept.same_as(mark)) {
                    continue;
                }
                changed = true;
                let copy = mark.clone().unnumbered();
                match &name {
                    Some(name) => self.mark_key(name.clone(), copy),
                    None => self.mark_whole(copy),
                }
            }
        }
        changed
    }

    /// Whether removing the keys of `changes` leaves more removed keys than
    /// are kept.
    fn is_full(&self, changes: &Changes<'_>) -> bool {
        self.gone.len() + changes.removed.len() > MOST_MARKED_KEYS
    }

    /// Ends the marks of the keys that `changes` removed, and brings back
    /// those of the other keys it touched, or of all when it touched all:
    /// the item is there again as it was. Says whether what the model's
    /// file keeps changed. `past` is there when the removed keys are too
    /// many: the oldest that nothing needs make room.
    fn follow_keys(&mut self, changes: &Changes<'_>, past: Option<&Past>) -> bool {
        // Most models have no mark at all.
        if self.keys.is_empty() && self.gone.is_empty() {
            return false;
        }
        let touched = names(changes.left());
        let mut ended = names(changes.removed.iter());
        // A file's name of a key touched and of one removed is of either.
        ended.retain(|name| !touched.contains(name));
        let back: Vec<KeyName> = if changes.touched_all {
            self.gone.keys().filter(|name| !ended.contains(name)).cloned().collect()
        } else {
            touched.into_iter().filter(|name| self.gone.contains_key(name)).collect()
        };
        ended.retain(|name| self.keys.contains_key(name));
        let changed = !(back.is_empty() && ended.is_empty());
        for name in back {
            for mark in self.gone.remove(&name).into_iter().flat_map(|gone| gone.marks) {
                self.mark_key(name.clone(), mark);
            }
        }
        let mut spare = past.map_or_default(|past| self.spare(past));
        for name in ended {
            // With no room, the key's marks stay, which holds back as much.
            if self.gone.len() < MOST_MARKED_KEYS || self.make_room(&mut spare) {
                self.end_key(name);
            }
        }
        changed
    }

    /// The removed keys that nothing needs, the oldest last.
    fn spare(&self, past: &Past) -> Vec<KeyName> {
        let mut spare: Vec<(&KeyName, &Gone)> =
            self.gone.iter().filter(|(_, gone)| !past.holds(gone)).collect();
        spare.sort_by_key(|(_, gone)| std::cmp::Reverse(gone.at));
        spare.into_iter().map(|(name, _)| name.clone()).collect()
    }

    /// Lets go of the oldest of `spare`, if any is left that did not come
    /// back.
    fn make_room(&mut self, spare: &mut Vec<KeyName>) -> bool {
        std::iter::from_fn(|| spare.pop()).any(|name| self.gone.remove(&name).is_some())
    }

    fn end_key(&mut self, name: KeyName) {
        let Some(marks) = self.keys.remove(&name) else { return };
        let at = age_now();
        let gone = self.gone.entry(name).or_insert(Gone { marks: Vec::new(), at });
        gone.at = at;
        marks.into_iter().for_each(|mark| add_mark(&mut gone.marks, mark));
    }

    /// Calls `visit` with each mark that a chain that met the whole model
    /// met, and the text of the key it is on.
    fn visit(&mut self, met: &Met, visit: &mut dyn FnMut(Option<&str>, &mut Mark)) {
        self.whole.iter_mut().for_each(|mark| visit(None, mark));
        for (name, marks) in &mut self.keys {
            marks.iter_mut().for_each(|mark| visit(Some(name.text()), mark));
        }
        for (name, gone) in &mut self.gone {
            if met.began_before(gone.at) {
                gone.marks.iter_mut().for_each(|mark| visit(Some(name.text()), mark));
            }
        }
    }

    /// Calls `visit` with each mark on `key`, those that ended with it
    /// among them, for a chain that named it.
    fn visit_key(
        &mut self,
        key: &ModelKey,
        met: &Met,
        visit: &mut dyn FnMut(Option<&str>, &mut Mark),
    ) {
        for name in key.name().into_iter().flat_map(KeyName::both) {
            let marks = self.keys.get_mut(&name).into_iter().flatten();
            let gone = self.gone.get_mut(&name).filter(|gone| met.began_before(gone.at));
            for mark in marks.chain(gone.into_iter().flat_map(|gone| &mut gone.marks)) {
                visit(Some(name.text()), mark);
            }
        }
    }

    /// Calls `visit` with each mark on the model `id`, whose marks these
    /// are, and what it is on.
    fn each(&self, id: ModelId, visit: &mut dyn FnMut(On<'_>, &Mark)) {
        self.whole.iter().for_each(|mark| visit(None, mark));
        for (name, marks) in &self.keys {
            marks.iter().for_each(|mark| visit(Some((id, name.text())), mark));
        }
    }

    /// Drops the marks that the person ended, and says whether there were
    /// any.
    fn drop_ended(&mut self) -> bool {
        let mut dropped = drop_ended(&mut self.whole);
        self.keys.retain(|_, marks| {
            dropped |= drop_ended(marks);
            !marks.is_empty()
        });
        self.gone.retain(|_, gone| {
            dropped |= drop_ended(&mut gone.marks);
            !gone.marks.is_empty()
        });
        dropped
    }

    /// The model's marks as its file keeps them.
    pub(super) fn saved(&self) -> Vec<SavedMark> {
        let whole = self.whole.iter().map(|mark| SavedMark::of(mark, None));
        let on_keys = self.keys.iter().flat_map(|(name, marks)| {
            marks.iter().map(|mark| SavedMark::of(mark, Some(name.text())))
        });
        whole.chain(on_keys).collect()
    }
}

/// Drops those of `marks` that the person ended, and says whether there were
/// any.
fn drop_ended(marks: &mut Vec<Mark>) -> bool {
    let before = marks.len();
    marks.retain(|mark| !mark.has_ended());
    marks.len() < before
}

/// The marks of the models and the components that ended, a part's with its
/// holders', each beside the age the chains older than which may have met
/// it.
#[derive(Default)]
pub(super) struct Ended {
    models: HashMap<ModelId, (ChainAge, ModelMarks)>,
    instances: HashMap<InstanceId, (ChainAge, Vec<Mark>)>,
}

impl Ended {
    pub(super) fn is_empty(&self) -> bool {
        self.models.is_empty() && self.instances.is_empty()
    }

    /// Keeps the marks of `model`, which ends.
    pub(super) fn keep_model(&mut self, model: ModelId, marks: ModelMarks) {
        if !marks.is_empty() {
            self.models.insert(model, (age_now(), marks));
        }
    }

    /// Lets go of what no chain as old as `oldest` or older met.
    fn let_go(&mut self, oldest: ChainAge) {
        self.models.retain(|_, (at, _)| oldest < *at);
        self.instances.retain(|_, (at, _)| oldest < *at);
    }
}

impl Runtime {
    /// The marks that hold `chain`, one of the app's own, back from
    /// `identifier`, which `command` or its work is to use, the oldest
    /// first and at most as many as a card names. An address that the chain
    /// would open the person is to see first, so a mark holds it back unless
    /// it is among those they allowed for this very one, `for_address`,
    /// whatever they allowed for others; and of the marks the chain carries
    /// each does, whatever its first command declared.
    pub(super) fn holding(
        &mut self,
        chain: &Chain,
        command: &'static str,
        identifier: &'static str,
        for_address: Option<&[u64]>,
    ) -> Vec<Found> {
        let carried = chain.carried_numbered();
        let holds = |mark: &Mark, carried: bool| match for_address {
            None => mark.holds(identifier, chain),
            Some(allowed) => {
                (carried || mark.is_apart(identifier, chain))
                    && !mark.has_ended()
                    && !mark.is_of(allowed)
            }
        };
        let (mut held, mut known): (Vec<Found>, HashSet<Option<u64>>) = Default::default();
        // One that a sender handed the chain may be on the app's state too.
        let mut hold = |found: Found| {
            if known.insert(found.mark.known_by()) {
                held.push(found);
            }
        };
        #[cfg(feature = "testing")]
        let mut all: Vec<_> = carried.iter().map(|mark| (None, mark.clone())).collect();
        for mark in &carried {
            if holds(mark, true) {
                hold(Found::new(None, mark));
            }
        }
        self.visit_marks(&mut chain.met(), &mut |on, mark| {
            // A card names each by its number, and so does the yes to it.
            mark.give_number();
            #[cfg(feature = "testing")]
            all.push((on.map(|(_, key)| key.to_owned()), mark.clone()));
            if holds(mark, false) {
                hold(Found::new(on, mark));
            }
        });
        #[cfg(feature = "testing")]
        chain.note_marks(all, command, identifier);
        #[cfg(not(feature = "testing"))]
        let _ = command;
        // Those of one instant stay in the order the chain meets them.
        held.sort_by_key(|found| found.mark.at);
        held.truncate(MARKS_ON_A_CARD);
        held
    }

    /// The person allowed `chain` to use `identifier` with what the marks
    /// `met` are on: none of them holds it back from now on.
    pub(super) fn allow(&mut self, chain: &Chain, identifier: &'static str, met: &[Found]) {
        let numbers: Vec<u64> = met.iter().filter_map(|found| found.mark.known_by()).collect();
        let mut met = chain.met();
        self.visit_marks(&mut met, &mut |_, mark| {
            if mark.is_of(&numbers) {
                mark.allow(identifier);
            }
        });
        chain.allow(identifier, &numbers);
        for model in met.models.iter().chain(met.keys.iter().map(|(model, _)| model)) {
            self.marks_changed(*model);
        }
    }

    /// Calls `visit` with each mark on the app's state, and what it is on.
    pub(super) fn each_mark(&self, visit: &mut dyn FnMut(On<'_>, &Mark)) {
        self.models.iter().for_each(|(id, entry)| entry.marks.each(*id, visit));
        let of_components = self.instances.values().flat_map(|found| &found.marks);
        of_components.for_each(|mark| visit(None, mark));
    }

    /// Ends the marks of these `numbers`, wherever they or copies of them
    /// are.
    pub(super) fn drop_marks(&mut self, numbers: &[u64]) {
        chain::end_numbers(numbers);
        let mut dropped = Vec::new();
        for (model, entry) in &mut self.models {
            if entry.marks.drop_ended() {
                dropped.push(*model);
            }
        }
        dropped.into_iter().for_each(|model| self.marks_changed(model));
        self.instances.values_mut().for_each(|found| _ = drop_ended(&mut found.marks));
        self.ended.models.values_mut().for_each(|(_, marks)| _ = marks.drop_ended());
        self.ended.instances.values_mut().for_each(|(_, marks)| _ = drop_ended(marks));
    }

    /// The marks of a model changed: the service is to hear of it, and the
    /// file of a stored one keeps them.
    pub(super) fn marks_changed(&mut self, model: ModelId) {
        self.asking.marks_changed();
        if let Some(stored) = self.stored_models.get(&model) {
            self.store.changed(stored.file);
            self.marked.insert(model);
        }
    }

    /// Whether `chain` is a client's or a page's, or the app's own that met
    /// a mark of one: no dialog of the person's opens in it (section 9.6).
    pub(crate) fn is_from_outside(&mut self, chain: &Chain) -> bool {
        let mut outside = chain.leaves_marks();
        if *chain.origin() == Origin::App {
            self.visit_marks(&mut chain.met(), &mut |_, _| outside = true);
        }
        outside
    }

    /// Calls `visit` with each mark a chain met, once, and what it is on:
    /// those a sender handed it, those on the app's state, and those of what
    /// ended since.
    pub(super) fn visit_marks(&mut self, met: &mut Met, visit: &mut dyn FnMut(On<'_>, &mut Mark)) {
        let handed = met.handed.marks_mut().filter(|mark| !mark.has_ended());
        handed.for_each(|mark| visit(None, mark));
        for model in &met.models {
            if let Some(marks) = self.marks_of(*model, met) {
                marks.visit(met, &mut |key, mark| visit(key.map(|key| (*model, key)), mark));
            }
        }
        // A named key meets its own marks and its model's whole ones (a
        // keyless model's, or `touched_all`'s).
        let mut whole = HashSet::new();
        for (model, key) in met.keys.iter().filter(|(model, _)| !met.models.contains(model)) {
            let Some(marks) = self.marks_of(*model, met) else { continue };
            if whole.insert(*model) {
                marks.whole.iter_mut().for_each(|mark| visit(None, mark));
            }
            marks.visit_key(key, met, &mut |key, mark| visit(key.map(|key| (*model, key)), mark));
        }
        // A component's mark covers its parts: a chain that ran in a part
        // meets its holders' marks.
        let mut seen = HashSet::new();
        for &instance in &met.instances {
            let mut at = Some(instance);
            while let Some(id) = at
                && seen.insert(id)
            {
                at = if let Some(found) = self.instances.get_mut(&id) {
                    found.marks.iter_mut().for_each(|mark| visit(None, mark));
                    found.parent
                } else {
                    let ended = self.ended.instances.get_mut(&id);
                    if let Some((_, marks)) = ended.filter(|(at, _)| met.began_before(*at)) {
                        marks.iter_mut().for_each(|mark| visit(None, mark));
                    }
                    None
                };
            }
        }
    }

    /// The marks of `model`, or those it ended with for a chain that may
    /// have met it.
    fn marks_of(&mut self, model: ModelId, met: &Met) -> Option<&mut ModelMarks> {
        if let Some(entry) = self.models.get_mut(&model) {
            return Some(&mut entry.marks);
        }
        let ended = self.ended.models.get_mut(&model);
        ended.filter(|(at, _)| met.began_before(*at)).map(|(_, marks)| marks)
    }

    /// Marks what `command` changed in a chain that leaves marks: each key
    /// it touched in a model that reports keys, a model without keys
    /// whole, a component with its parts whole. A key with no text, which
    /// no file could name, marks its model whole. A chain of the app's own
    /// leaves the marks it met on the keys it touched, for it may copy
    /// there what a client left. A key it removed loses the marks it had,
    /// whoever's the chain is.
    pub(super) fn mark(
        &mut self,
        to: Address,
        chain: &Chain,
        command: &'static str,
        changes: &Changes<'_>,
    ) {
        let left = chain.leaves(command, self.now);
        match to {
            Address::Model(model) => {
                let copies = if *chain.origin() == Origin::App && changes.left().next().is_some() {
                    self.met_marks(chain.met().items())
                } else {
                    Vec::new()
                };
                let full = |entry: &super::ModelEntry| entry.marks.is_full(changes);
                let past = self.models.get(&model).is_some_and(full).then(|| self.past());
                let Some(entry) = self.models.get_mut(&model) else { return };
                let mut changed = entry.marks.follow_keys(changes, past.as_ref());
                if !left.is_empty() {
                    entry.marks.mark(left, changes, entry.reports_touched);
                    changed = true;
                }
                changed |= entry.marks.copy(&copies, changes);
                if changed {
                    self.marks_changed(model);
                }
            }
            Address::Instance(instance) => {
                if let Some(found) = self.instances.get_mut(&instance) {
                    if !left.is_empty() {
                        self.asking.marks_changed();
                    }
                    left.into_iter().for_each(|mark| add_mark(&mut found.marks, mark.numbered()));
                }
            }
        }
    }

    /// Copies of the marks `met` holds, as few as [`add_mark`] keeps.
    fn met_marks(&mut self, mut met: Met) -> Vec<Mark> {
        let mut marks = Vec::new();
        self.visit_marks(&mut met, &mut |_, mark| add_mark(&mut marks, mark.clone()));
        marks
    }

    /// What may still need the marks of a removed key.
    fn past(&self) -> Past {
        let cut_short = self.cut_short.iter().map(|cut| &cut.step);
        let steps = self.history.iter().chain(&self.redo).chain(cut_short);
        Past {
            living: self.oldest_living(),
            batch: self.batch_age,
            steps: steps.map(UndoStep::recorded_over).collect(),
        }
    }

    /// The age of the oldest chain that lives. One that a test alone still
    /// holds, to read what it did, is over.
    #[cfg_attr(
        not(feature = "testing"),
        expect(clippy::unused_self, reason = "a test's runtime keeps the chains it ran")
    )]
    fn oldest_living(&self) -> ChainAge {
        #[cfg(feature = "testing")]
        self.chains.iter().filter(|chain| Arc::strong_count(chain) == 1).for_each(|c| c.end());
        oldest_living()
    }

    /// Keeps the marks of the component `instance`, which ends, and of its
    /// holders, for the chains that met it.
    pub(super) fn keep_marks_of(&mut self, instance: InstanceId) {
        let mut marks = Vec::new();
        let mut at = Some(instance);
        while let Some(id) = at {
            let (of, holder) = match self.instances.get(&id) {
                Some(found) => (Some(&found.marks), found.parent),
                // A window's root ends before its parts.
                None => (self.ended.instances.get(&id).map(|(_, marks)| marks), None),
            };
            of.into_iter().flatten().for_each(|mark| add_mark(&mut marks, mark.clone()));
            at = holder;
        }
        if !marks.is_empty() {
            self.ended.instances.insert(instance, (age_now(), marks));
        }
    }

    /// Lets go of the marks of ended models and components that no living
    /// chain can have met.
    pub(super) fn let_go_of_ended(&mut self) {
        if !self.ended.is_empty() {
            let oldest = self.oldest_living();
            self.ended.let_go(oldest);
        }
    }

    /// The marks of the window whose root is `root`, those of its parts
    /// among them, as its file keeps them: the oldest first, and those of
    /// one instant in the order the parts were made.
    pub(crate) fn window_marks(&self, root: InstanceId) -> Vec<SavedMark> {
        let held = self.instances.iter().filter(|(_, found)| found.window == root);
        let mut held: Vec<_> = held.map(|(id, found)| (*id, &found.marks)).collect();
        held.sort_by_key(|(id, _)| *id);
        let mut found: Vec<&Mark> = held.into_iter().flat_map(|(_, marks)| marks).collect();
        found.sort_by_key(|mark| mark.at);
        let mut marks = Vec::new();
        found.into_iter().for_each(|mark| add_mark(&mut marks, mark.clone()));
        marks.iter().map(|mark| SavedMark::of(mark, None)).collect()
    }

    // What a `Sender` sends.

    /// Hands `handing`, which the senders that a command of `chain` made
    /// read, the marks the chain has met as that command ends.
    pub(super) fn hand_on(&mut self, chain: &Chain, handing: OnceCell<Handing>) {
        let Some(handing) = handing.into_inner() else { return };
        let of_items = self.met_marks(chain.met().items());
        let mut of_models = self.met_marks(chain.met());
        of_models.retain(|mark| !of_items.contains(mark));
        // One command ends once.
        let _ = handing.set(Handed { of_items, of_models });
    }

    /// The chain of `command`, which a sender sent as `sent` says. It goes
    /// on in the chain the sender was made in when that leaves marks. Sent
    /// in the work of another chain that leaves marks or met some, it is set
    /// going apart by that one, and carries the marks of both.
    pub(super) fn chain_of_sent(&mut self, sent: Sent, command: &dyn AnyCommand) -> Arc<Chain> {
        let Sent { made, within } = sent;
        let another =
            |chain: &Arc<Chain>| !matches!(&made, MadeIn::Chain(own) if Arc::ptr_eq(own, chain));
        let within = within
            .filter(|(chain, _)| another(chain))
            .filter(|(chain, _)| self.is_from_outside(chain));
        let apart = within.map(|(chain, by)| chain.apart(command, by, self.now));
        if let MadeIn::Chain(own) = made {
            return match apart {
                None => own,
                Some(apart) => Arc::new(apart.joined(&own.apart(command, own.first(), self.now))),
            };
        }
        let chain = apart.unwrap_or_else(|| Chain::begun(Origin::App, command));
        if let MadeIn::App(handed) = made
            && command.has_args()
            && let Some(handed) = handed.get()
        {
            chain.take_handed(handed);
        }
        Arc::new(chain)
    }
}

#[cfg(any(test, feature = "testing"))]
impl Runtime {
    /// The marks on `to`, each with the text of the key it is on.
    pub(crate) fn marks_on(&mut self, to: Address) -> Vec<(Option<String>, Mark)> {
        let mut met = match to {
            Address::Instance(instance) => Met { instances: vec![instance], ..Met::default() },
            Address::Model(model) => Met { models: vec![model], ..Met::default() },
        };
        let mut marks = Vec::new();
        self.visit_marks(&mut met, &mut |on, mark| {
            marks.push((on.map(|(_, key)| key.to_owned()), mark.clone()));
        });
        marks
    }
}
