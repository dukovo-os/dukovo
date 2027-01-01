// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An order that holds still (`.steady`, section 13.1 of the design): while
//! the person is busy with the rows, they keep their places though the
//! app's order changes, so that no row jumps away under a press.
//!
//! The person is busy while the pointer is over the list and the window has
//! the keyboard: whoever reads before pressing moves nothing for a while. In
//! a window that has not, as one beside the person's work, it is for
//! [`STILL_FOR`] after the pointer last moved. They are for as long after a
//! key moved the chosen row and after a finger was on a row, while a button
//! is down on it, while a row is being renamed, and while the menu of a row
//! is open or a drag runs. The window host tells of the pointer and of
//! fingers ([`ListWidget::note_pointer`], [`ListWidget::note_step`]), for a
//! button in a row keeps its events from the list, and of menus, drags and
//! the keyboard ([`ListWidget::engage`]).
//!
//! What the rows show goes on changing. The row of an item the app no longer
//! has stays, drawn from its last picture ([`Picture`]), for the app cannot
//! describe it; nothing acts on it. New items wait. A key or a press
//! elsewhere in the window ends it, as that may be what asks for other rows
//! ([`ListWidget::let_go`]), until the pointer moves over the list again.
//!
//! Then the list reads the items in the app's order, and the rows that were
//! described glide to their places. A press meanwhile is on the row that is
//! drawn there. If rows never move on, look at `Snapshot::waits`, which says
//! that an order waits, and at [`ListWidget::due`], when it is asked again.

use std::any::TypeId;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use dukui_render::motion::ease;

use crate::Keys;
use crate::element::Node;
use crate::key::ElementKey;
use crate::text::Text;

use super::entries::Entry;
use super::widget::{EntryKey, ListWidget};

/// How long the rows hold still after the chosen row last moved, a finger
/// was on one, or the pointer last moved in a window without the keyboard.
pub(super) const STILL_FOR: Duration = Duration::from_secs(5);

/// How long the rows take to glide to their places.
const GLIDE: Duration = Duration::from_millis(200);

/// How long after one another the rows are drawn on their way.
const STEP: Duration = Duration::from_millis(16);

/// A row as the app last described it.
pub(crate) struct Picture {
    pub(crate) row: Rc<Node>,
    /// What `.row_name` named it.
    pub(crate) name: Option<Text>,
}

/// The rows a list has described, by their items' keys.
pub(crate) type Pictures = HashMap<ElementKey, Picture>;

/// The items in the places a list shows them, in place of the app's order.
pub(super) struct Kept<I, K> {
    pub(super) items: Keys<I>,
    /// Those that the app no longer has.
    pub(super) ended: HashSet<K>,
    /// The positions, among those there were, of the items that left with
    /// no picture of them.
    pub(super) dropped: Vec<usize>,
}

/// `now`, the app's items, in the places `shown` has them; `lost` has the
/// positions that changed and the keys that left, where the two are one
/// list changed a step at a time. None where the app's order is the one
/// that shows, or where none of the items shown is left, as those of
/// another folder.
pub(super) fn kept<I, K>(
    now: &Keys<I>,
    shown: &Keys<I>,
    key_of: &dyn Fn(&I) -> K,
    lost: Option<(&[Range<usize>], &Vec<K>)>,
    pictures: &Pictures,
) -> Option<Kept<I, K>>
where
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + std::fmt::Debug + Send + Sync + 'static,
{
    if now.same_list(shown) {
        return None;
    }
    let pictured = |key: &K| pictures.contains_key(&ElementKey::new(key.clone()));
    let mut kept = Kept { items: shown.clone(), ended: HashSet::new(), dropped: Vec::new() };
    if let Some((changed, lost)) = lost.filter(|_| TypeId::of::<I>() == TypeId::of::<K>()) {
        // The items are their keys, which have nothing in them that could
        // be another: only those that left are looked at.
        if lost.len() >= shown.len() {
            return None;
        }
        let lost: HashSet<&K> = lost.iter().collect();
        for at in changed.iter().flat_map(Range::clone) {
            let Some(key) = shown.get(at).map(key_of).filter(|key| lost.contains(key)) else {
                continue;
            };
            if pictured(&key) {
                kept.ended.insert(key);
            } else {
                kept.dropped.push(at);
            }
        }
        for at in kept.dropped.iter().rev() {
            kept.items.remove(*at);
        }
        return Some(kept);
    }
    let have: HashMap<K, &I> = now.iter().map(|item| (key_of(item), item)).collect();
    let mut items = Vec::with_capacity(shown.len());
    for (at, item) in shown.iter().enumerate() {
        let key = key_of(item);
        if let Some(item) = have.get(&key) {
            items.push((*item).clone());
        } else if pictured(&key) {
            items.push(item.clone());
            kept.ended.insert(key);
        } else {
            kept.dropped.push(at);
        }
    }
    let in_order =
        now.len() == items.len() && now.iter().zip(&items).all(|(a, b)| key_of(a) == key_of(b));
    if in_order || items.len() == kept.ended.len() {
        return None;
    }
    if !(items.len() == shown.len() && items.iter().eq(shown.iter())) {
        kept.items = Keys::from(items);
    }
    Some(kept)
}

/// `counts`, how many items each section holds, without the items at the
/// positions `dropped`, in order.
pub(super) fn without(counts: &[usize], dropped: &[usize]) -> Vec<usize> {
    let mut left = counts.to_vec();
    let mut dropped = dropped.iter().peekable();
    let mut end = 0;
    for (count, was) in left.iter_mut().zip(counts) {
        end += was;
        while dropped.next_if(|at| **at < end).is_some() {
            *count -= 1;
        }
    }
    left
}

/// What a list whose rows hold still knows of the person.
#[derive(Default)]
pub(super) struct Still {
    /// Until when they hold still, on the window's clock, and whether that
    /// is for the pointer, which ends it by leaving.
    until: Option<(Duration, bool)>,
    /// Whether the pointer is over the list.
    over: bool,
    /// Whether the window has the keyboard.
    focused: bool,
    /// Whether a button is down on the list.
    pressed: bool,
    /// Whether the menu of a row is open, or a drag runs.
    engaged: bool,
    /// The rows described, for those whose items go.
    pub(super) pictures: Rc<Pictures>,
    glide: Glide,
}

/// The rows on their way to other places.
#[derive(Default)]
struct Glide {
    /// Where the rows stood in the view as the order moved on.
    from: HashMap<EntryKey, f64>,
    /// When they set out, and when they were last drawn, once a frame has
    /// told.
    times: Option<(Duration, Duration)>,
    /// How much of the way is left, from 1 to 0.
    left: f64,
}

impl ListWidget {
    /// The pictures of the rows, while they hold still.
    pub(crate) fn holds(&self) -> Option<Rc<Pictures>> {
        let still = &self.still;
        let busy = still.until.is_some()
            || still.over && still.focused
            || still.pressed
            || still.engaged
            || self.renaming.is_some()
            || self.framing();
        (self.source.steady() && busy).then(|| Rc::clone(&still.pictures))
    }

    /// The rows as the last fill described them.
    pub(crate) fn pictures(&self) -> Rc<Pictures> {
        Rc::clone(&self.still.pictures)
    }

    /// Whether an order waits that no longer has to: the items are to be
    /// read again.
    fn moves_on(&mut self) -> bool {
        let waits = self.snapshot.as_ref().is_some_and(|snapshot| snapshot.waits);
        let on = waits && self.holds().is_none();
        self.reread |= on;
        on
    }

    /// Notes that the pointer did something at `now`, `over` the list or
    /// elsewhere, and whether a button went down or up. Returns whether the
    /// order moves on.
    pub(crate) fn note_pointer(&mut self, over: bool, down: Option<bool>, now: Duration) -> bool {
        if !self.source.steady() {
            return false;
        }
        self.still.over = over;
        self.still.pressed = over && down.unwrap_or(self.still.pressed);
        if over {
            self.still.until = Some((now + STILL_FOR, true));
        } else {
            self.still.until.take_if(|(_, pointer)| *pointer);
        }
        self.moves_on()
    }

    /// Notes that a key moved the chosen row, or that a finger was on one.
    pub(crate) fn note_step(&mut self, now: Duration) {
        if self.source.steady() {
            self.still.until = Some((now + STILL_FOR, false));
        }
    }

    /// Notes whether the menu of a row is open, or a drag runs, and whether
    /// the window is `focused`. Returns whether the order moves on.
    pub(crate) fn engage(&mut self, engaged: bool, focused: bool) -> bool {
        self.still.engaged = engaged;
        self.still.focused = focused;
        self.moves_on()
    }

    /// The person types or presses elsewhere in the window: the rows no
    /// longer hold still. Returns whether the order moves on.
    pub(crate) fn let_go(&mut self) -> bool {
        self.still.until = None;
        self.still.over = false;
        self.moves_on()
    }

    /// When the rows hold still no longer, or are drawn on their way next.
    pub(super) fn still_due(&self) -> Option<Duration> {
        let glide = &self.still.glide;
        if !glide.from.is_empty() {
            return Some(glide.times.map_or(Duration::ZERO, |(_, drawn)| drawn + STEP));
        }
        self.still.until.map(|(until, _)| until)
    }

    /// Moves the rows on their way by `now`, or has the order move on where
    /// it waited long enough. Returns whether what shows changes.
    pub(super) fn still_tick(&mut self, now: Duration) -> bool {
        let glide = &mut self.still.glide;
        if !glide.from.is_empty() {
            let (began, _) = glide.times.unwrap_or((now, now));
            glide.times = Some((began, now));
            let gone = now.saturating_sub(began).as_secs_f64() / GLIDE.as_secs_f64();
            glide.left = 1.0 - ease(gone.min(1.0));
            if gone >= 1.0 {
                *glide = Glide::default();
            }
            return true;
        }
        self.still.until.take_if(|(until, _)| *until <= now);
        self.moves_on()
    }

    /// Notes where the rows stand, as the order that waited is to take the
    /// place of theirs.
    pub(super) fn begin_glide(&mut self) {
        let places = self.shown.iter().filter_map(|entry| {
            let at = self.entries.index_of(*entry)?;
            Some((self.entry_key(*entry)?, self.entries.top(at) - self.offset))
        });
        let from = places.collect();
        self.still.glide = Glide { from, times: None, left: 1.0 };
    }

    /// How far from its place down the view the row of `entry`, at `top`, is
    /// drawn.
    pub(super) fn glides_by(&self, entry: Entry, top: f64) -> f64 {
        let glide = &self.still.glide;
        if glide.from.is_empty() {
            return 0.0;
        }
        let from = self.entry_key(entry).and_then(|key| glide.from.get(&key).copied());
        from.map_or(0.0, |from| (from - top) * glide.left)
    }

    /// The row drawn at `y` down the view while rows are on their way, the
    /// one drawn last where two cross.
    pub(super) fn gliding_at(&self, y: f64) -> Option<Entry> {
        let is_at = |entry: &&Entry| {
            self.entries.index_of(**entry).is_some_and(|at| {
                let top = self.entries.top(at) - self.offset;
                let drawn = top + self.glides_by(**entry, top);
                (drawn..drawn + self.entries.height(at)).contains(&y)
            })
        };
        self.shown.iter().rev().find(is_at).copied()
    }

    /// Whether rows are on their way to other places.
    pub(super) fn glides(&self) -> bool {
        !self.still.glide.from.is_empty()
    }

    /// Has the rows stand in their places at once. Returns whether any was
    /// on its way.
    pub(super) fn end_glide(&mut self) -> bool {
        let glided = self.glides();
        self.still.glide = Glide::default();
        glided
    }
}
