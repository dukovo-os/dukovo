// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layout cache: each laid-out text kept by its text, style, options,
//! width and scale, the least recently used dropped once the kept layouts
//! pass a budget of bytes.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::laid::Laid;
use crate::style::{Options, TextStyle};

/// The largest scale a layout is made at. No display is denser than
/// four device pixels to a logical one at twice the text size, and a scale
/// from a window's data cannot make every length larger than that.
const LARGEST_SCALE: f64 = 8.0;

/// What a layout is kept by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub(crate) text: Arc<str>,
    pub(crate) style: TextStyle,
    pub(crate) options: Options,
    width: Option<u64>,
    scale: u64,
}

impl Key {
    /// The key of a layout, its width and scale held to what can be laid
    /// out: a width that is not a number or infinite is none, one below
    /// zero is zero, and a scale that is not a positive number is 1.
    pub(crate) fn new(
        text: &str,
        style: &TextStyle,
        options: &Options,
        width: Option<f64>,
        scale: f64,
    ) -> Key {
        let width = width.filter(|width| width.is_finite()).map(|width| width.max(0.0));
        let scale = if scale.is_finite() && scale > 0.0 { scale.min(LARGEST_SCALE) } else { 1.0 };
        Key {
            text: text.into(),
            style: style.clone(),
            options: options.clone(),
            width: width.map(f64::to_bits),
            scale: scale.to_bits(),
        }
    }

    pub(crate) fn width(&self) -> Option<f64> {
        self.width.map(f64::from_bits)
    }

    pub(crate) fn scale(&self) -> f64 {
        f64::from_bits(self.scale)
    }
}

/// Layouts kept, by key, within `budget` bytes.
pub(crate) struct Cache {
    budget: usize,
    used: usize,
    /// The fonts' generation the layouts were made in.
    generation: u64,
    /// A count of uses: the larger, the more recent.
    clock: u64,
    kept: HashMap<Arc<Key>, Entry>,
    /// The keys by their last use, oldest first.
    order: BTreeMap<u64, Arc<Key>>,
}

struct Entry {
    key: Arc<Key>,
    laid: Arc<Laid>,
    bytes: usize,
    used: u64,
}

impl Cache {
    pub(crate) fn new(budget: usize) -> Cache {
        Cache {
            budget,
            used: 0,
            generation: 0,
            clock: 0,
            kept: HashMap::new(),
            order: BTreeMap::new(),
        }
    }

    /// Drops every layout when the fonts are not those it was set in.
    pub(crate) fn fonts_at(&mut self, generation: u64) {
        if generation != self.generation {
            self.kept.clear();
            self.order.clear();
            self.used = 0;
            self.generation = generation;
        }
    }

    pub(crate) fn get(&mut self, key: &Key) -> Option<Arc<Laid>> {
        self.clock += 1;
        let entry = self.kept.get_mut(key)?;
        self.order.remove(&entry.used);
        entry.used = self.clock;
        self.order.insert(self.clock, Arc::clone(&entry.key));
        Some(Arc::clone(&entry.laid))
    }

    /// Keeps `laid` for `key`, dropping the least recently used layouts
    /// until the kept ones fit the budget. A layout larger than the whole
    /// budget is not kept.
    pub(crate) fn insert(&mut self, key: Key, laid: Arc<Laid>) {
        let bytes = laid.bytes() + key.text.len();
        if bytes > self.budget {
            return;
        }
        self.clock += 1;
        let key = Arc::new(key);
        let entry = Entry { key: Arc::clone(&key), laid, bytes, used: self.clock };
        if let Some(old) = self.kept.insert(Arc::clone(&key), entry) {
            self.order.remove(&old.used);
            self.used -= old.bytes;
        }
        self.order.insert(self.clock, key);
        self.used += bytes;
        while self.used > self.budget {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            if let Some(entry) = self.kept.remove(&oldest) {
                self.used -= entry.bytes;
            }
        }
    }

    /// Drops every layout that only the cache holds.
    pub(crate) fn trim(&mut self) {
        let Cache { kept, order, used, .. } = self;
        kept.retain(|_, entry| {
            let held = Arc::strong_count(&entry.laid) > 1;
            if !held {
                order.remove(&entry.used);
                *used -= entry.bytes;
            }
            held
        });
    }

    /// The bytes the layouts it keeps count for, and those of the layouts
    /// that only the cache holds.
    pub(crate) fn held(&self) -> (usize, usize) {
        let alone = self.kept.values().filter(|entry| Arc::strong_count(&entry.laid) == 1);
        (self.used, alone.map(|entry| entry.bytes).sum())
    }
}
