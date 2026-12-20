// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Sorted` against a rebuild (section 13.6 of the design): after every
//! batch of random changes to a model, `update` of the keys the batch
//! touched gives the same keys, and the same section counts, as `rebuild`
//! of the whole model. The changes are drawn from a seeded generator, so a
//! failure names a seed that fails again on every run.

#![forbid(unsafe_code)]

// The seeded generator of PR 2c, which draws the same on every machine.
#[path = "../src/rng.rs"]
mod rng;

use std::collections::{HashMap, HashSet};

use dukui::{Keys, Sorted};
use rng::Rng;

/// How many models each test changes.
const MODELS: u64 = 60;
/// How many batches of changes each model gets.
const BATCHES: usize = 40;
/// The numbers an item's key is drawn from: few enough that batches touch
/// keys that are already there, and enough that a model grows to hundreds.
const KEYS: u32 = 400;

/// What the model knows of one item.
#[derive(Clone, Debug)]
struct Item {
    day: u8,
    rank: u16,
    /// Whether the window's search lets the item through.
    shown: bool,
}

/// An item's place: its day, then its rank, then its key, so no two are
/// equal and each day's items are together.
type SortKey = (u8, u16, u32);

type Model = HashMap<u32, Item>;

fn sort_key_of(model: &Model, key: u32) -> Option<SortKey> {
    let item = model.get(&key).filter(|item| item.shown)?;
    Some((item.day, item.rank, key))
}

fn by_day() -> impl Fn(&SortKey) -> u8 + Send + Sync + 'static {
    |sort_key| sort_key.0
}

struct Draw(Rng);

impl Draw {
    fn below(&mut self, end: u64) -> u64 {
        self.0.next_u64() % end
    }

    fn item(&mut self) -> Item {
        Item {
            // A few days with many items each, and days far apart.
            day: [0, 1, 2, 3, 7, 40, 200][self.below(7) as usize],
            rank: self.below(50) as u16,
            shown: self.below(5) != 0,
        }
    }

    /// Changes the model at random and returns the keys it touched, which
    /// may repeat.
    fn batch(&mut self, model: &mut Model) -> Vec<u32> {
        let count = 1 + self.below(8);
        (0..count)
            .map(|_| {
                let key = self.below(u64::from(KEYS)) as u32;
                match self.below(6) {
                    0 => {
                        model.remove(&key);
                    }
                    1 => {
                        if let Some(item) = model.get_mut(&key) {
                            item.shown = !item.shown;
                        }
                    }
                    _ => {
                        let item = self.item();
                        model.insert(key, item);
                    }
                }
                key
            })
            .collect()
    }
}

/// The sections of `keys` in order, with their sizes, worked out from the
/// model alone.
fn sections_of(model: &Model, keys: &[u32]) -> Vec<(u8, usize)> {
    let mut sections: Vec<(u8, usize)> = Vec::new();
    for key in keys {
        let day = model[key].day;
        match sections.last_mut() {
            Some((last, count)) if *last == day => *count += 1,
            _ => sections.push((day, 1)),
        }
    }
    sections
}

fn rebuilt(model: &Model) -> Sorted<u32, SortKey, u8> {
    let mut sorted = Sorted::with_sections(by_day());
    sorted.rebuild(model.keys(), |key| sort_key_of(model, *key));
    sorted
}

fn assert_same_order(updated: &Sorted<u32, SortKey, u8>, model: &Model, seed: u64, batch: usize) {
    let fresh = rebuilt(model);
    let (kept, wanted) = (updated.keys().to_vec(), fresh.keys().to_vec());
    assert_eq!(kept, wanted, "the keys after batch {batch} of seed {seed}");
    assert_eq!(updated.sections(), fresh.sections(), "the sections, batch {batch}, seed {seed}");
    assert_eq!(updated.sections(), sections_of(model, &kept), "sections of the model, seed {seed}");
    assert_eq!(updated.len(), kept.len());
    for (position, key) in kept.iter().enumerate().step_by(7) {
        assert_eq!(updated.position(key), Some(position), "position of {key}, seed {seed}");
        assert_eq!(updated.get(position), Some(key));
    }
}

#[test]
fn an_update_gives_the_keys_and_sections_a_rebuild_does() {
    for seed in 0..MODELS {
        let mut draw = Draw(Rng::seeded(seed));
        let mut model = Model::new();
        let mut updated: Sorted<u32, SortKey, u8> = Sorted::with_sections(by_day());
        for batch in 0..BATCHES {
            let touched = draw.batch(&mut model);
            updated.update(touched, |key| sort_key_of(&model, *key));
            assert_same_order(&updated, &model, seed, batch);
        }
    }
}

#[test]
fn an_update_after_a_rebuild_gives_what_a_rebuild_does() {
    for seed in 0..MODELS {
        let mut draw = Draw(Rng::seeded(1000 + seed));
        let mut model = Model::new();
        for _ in 0..30 {
            draw.batch(&mut model);
        }
        let mut updated = rebuilt(&model);
        for batch in 0..BATCHES {
            let touched = draw.batch(&mut model);
            updated.update(touched, |key| sort_key_of(&model, *key));
            assert_same_order(&updated, &model, seed, batch);
        }
    }
}

#[test]
fn a_list_without_sections_keeps_the_order_a_rebuild_gives() {
    for seed in 0..MODELS {
        let mut draw = Draw(Rng::seeded(2000 + seed));
        let mut model = Model::new();
        let mut updated: Sorted<u32, SortKey> = Sorted::new();
        for batch in 0..BATCHES {
            let touched = draw.batch(&mut model);
            updated.update(touched, |key| sort_key_of(&model, *key));
            let mut fresh: Sorted<u32, SortKey> = Sorted::new();
            fresh.rebuild(model.keys().copied().collect::<Keys<u32>>(), |key| {
                sort_key_of(&model, *key)
            });
            assert_eq!(updated.keys(), fresh.keys(), "batch {batch}, seed {seed}");
            assert_eq!(updated.sections(), fresh.sections());
        }
    }
}

#[test]
fn a_view_of_the_list_reads_the_changes_between_two_versions() {
    for seed in 0..MODELS {
        let mut draw = Draw(Rng::seeded(3000 + seed));
        let mut model = Model::new();
        for _ in 0..40 {
            draw.batch(&mut model);
        }
        let mut sorted = rebuilt(&model);
        for batch in 0..BATCHES {
            let before = sorted.keys();
            let touched = draw.batch(&mut model);
            sorted.update(touched, |key| sort_key_of(&model, *key));
            let now = sorted.keys();
            let ranges = now.changes_since(&before).expect("one Sorted, no rebuild between");
            let old: HashSet<u32> = before.iter().copied().collect();
            for (position, key) in now.iter().enumerate() {
                assert!(
                    old.contains(key) || ranges.iter().any(|range| range.contains(&position)),
                    "{key} at {position} is new and unnamed, batch {batch}, seed {seed}"
                );
            }
        }
    }
}
