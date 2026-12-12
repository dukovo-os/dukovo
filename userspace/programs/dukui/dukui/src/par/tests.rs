// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the loops: the same bits on any number of workers, each adapter
//! and consumer, and the calls beside them.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::prelude::*;
use super::{compute, join, scope, workers};
use crate::pool::with_workers;

const WORKERS: [usize; 4] = [1, 2, 8, 16];

/// Runs `loop_` with each number of workers and checks that all agree.
fn same_on_every_pool<T: PartialEq + std::fmt::Debug>(loop_: impl Fn() -> T) -> T {
    let alone = with_workers(WORKERS[0], &loop_);
    for count in &WORKERS[1..] {
        assert_eq!(with_workers(*count, &loop_), alone, "with {count} workers");
    }
    alone
}

/// Values whose sum depends on the order of the additions.
fn floats() -> Vec<f64> {
    (0..5000).map(|n| 1.0 / f64::from(n + 1) * if n % 3 == 0 { 1e9 } else { 1e-7 }).collect()
}

#[test]
fn a_float_sum_has_the_same_bits_on_any_number_of_workers() {
    let data = floats();
    let sum = same_on_every_pool(|| data.par_iter().map(|x| *x).sum::<f64>().to_bits());
    let sequential: f64 = data.iter().sum();
    // The pieces' order differs from one long sum, so the two may differ;
    // what the design promises is equality across worker counts.
    assert!((f64::from_bits(sum) - sequential).abs() < 1e-3 * sequential.abs());
}

#[test]
fn collect_keeps_the_order_on_any_number_of_workers() {
    let collected =
        same_on_every_pool(|| (0..3000u32).into_par_iter().map(|n| n * 3).collect::<Vec<_>>());
    assert_eq!(collected, (0..3000u32).map(|n| n * 3).collect::<Vec<_>>());
}

#[test]
fn reduce_has_the_same_bits_on_any_number_of_workers() {
    let data = floats();
    same_on_every_pool(|| data.par_iter().map(|x| *x).reduce(|| 0.0, |a, b| a + b).to_bits());
    let joined = same_on_every_pool(|| {
        (0..400u32).into_par_iter().map(|n| n.to_string()).reduce(String::new, |a, b| a + &b)
    });
    assert_eq!(joined, (0..400u32).map(|n| n.to_string()).collect::<String>());
}

#[test]
fn the_pieces_depend_on_the_length_alone() {
    let lens = |count| {
        with_workers(count, || {
            super::iter::run_pieces(&(0..1000usize).into_par_iter(), &|items| items.count())
        })
    };
    assert_eq!(lens(1), lens(16));
    assert_eq!(lens(1).len(), 250, "1000 items in pieces of 4");
    let heavy = super::iter::run_pieces(&(0..10usize).into_par_iter(), &|items| items.count());
    assert_eq!(heavy, vec![1; 10], "a small loop has one item for each piece");
    let min = super::iter::run_pieces(&(0..100usize).into_par_iter().with_min_len(30), &|items| {
        items.count()
    });
    assert_eq!(min, vec![30, 30, 30, 10]);
}

#[test]
fn sources_and_chunks() {
    let items: Vec<u32> = (0..100).collect();
    assert_eq!(items.par_iter().map(|n| *n).sum::<u32>(), 4950);
    assert_eq!(items[..].par_iter().count(), 100);
    assert_eq!((&items[..]).into_par_iter().count(), 100);
    assert_eq!(items.clone().into_par_iter().map(|n| n + 1).sum::<u32>(), 5050);
    assert_eq!((5..5usize).into_par_iter().count(), 0);
    assert_eq!((-3..3i64).into_par_iter().collect::<Vec<_>>(), (-3..3).collect::<Vec<_>>());
    let sums = same_on_every_pool(|| {
        items.par_chunks(7).map(|chunk| chunk.iter().sum::<u32>()).collect::<Vec<_>>()
    });
    assert_eq!(sums.len(), 15);
    assert_eq!(sums[14], 98 + 99);
}

#[test]
fn par_iter_mut_writes_every_element_once() {
    let mut items = vec![0u32; 5000];
    with_workers(8, || {
        items.par_iter_mut().enumerate().for_each(|(at, item)| *item += at as u32 + 1);
    });
    assert!(items.iter().enumerate().all(|(at, item)| *item == at as u32 + 1));
    let mut grid = vec![1u8; 1001];
    grid.par_chunks_mut(10).for_each(|chunk| chunk.fill(chunk.len() as u8));
    assert_eq!(grid.iter().filter(|cell| **cell == 10).count(), 1000);
    assert_eq!(grid[1000], 1);
}

#[test]
fn adapters_give_what_the_sequential_ones_give() {
    let items: Vec<i32> = (0..1000).collect();
    let evens = same_on_every_pool(|| {
        items.par_iter().filter(|n| **n % 2 == 0).map(|n| *n).collect::<Vec<_>>()
    });
    assert_eq!(evens, items.iter().copied().filter(|n| n % 2 == 0).collect::<Vec<_>>());
    let halves = same_on_every_pool(|| {
        items.par_iter().filter_map(|n| (*n % 3 == 0).then_some(n / 3)).collect::<Vec<_>>()
    });
    assert_eq!(halves, (0..334).collect::<Vec<_>>());
    let repeated = same_on_every_pool(|| {
        (0..300u32).into_par_iter().flat_map_iter(|n| 0..n % 4).collect::<Vec<_>>()
    });
    assert_eq!(repeated, (0..300u32).flat_map(|n| 0..n % 4).collect::<Vec<_>>());
    let numbered = same_on_every_pool(|| {
        items.par_iter().enumerate().map(|(at, n)| at as i32 - n).sum::<i32>()
    });
    assert_eq!(numbered, 0);
    let other: Vec<i32> = (0..700).map(|n| n * 2).collect();
    let zipped = same_on_every_pool(|| {
        items.par_iter().zip(other.par_iter()).map(|(a, b)| a + b).collect::<Vec<_>>()
    });
    assert_eq!(zipped.len(), 700);
    assert_eq!(zipped[699], 699 + 1398);
    let zipped_with_range = items.par_iter().zip(0..10usize).count();
    assert_eq!(zipped_with_range, 10);
    assert_eq!(items.par_iter().map(|n| *n).with_min_len(500).sum::<i32>(), 499_500);
}

#[test]
fn consumers_give_what_the_sequential_ones_give() {
    let items: Vec<i32> = (0..1000).map(|n| (n * 37) % 101).collect();
    assert_eq!(items.par_iter().count(), 1000);
    assert_eq!(items.par_iter().map(|n| *n).sum::<i32>(), items.iter().sum::<i32>());
    let pairs: Vec<(i32, usize)> = items.iter().copied().zip(0..).collect();
    let by_key = |pair: &&(i32, usize)| pair.0;
    assert_eq!(
        pairs.par_iter().min_by_key(by_key),
        pairs.iter().min_by_key(by_key),
        "the first smallest"
    );
    assert_eq!(
        pairs.par_iter().max_by_key(by_key),
        pairs.iter().max_by_key(by_key),
        "the last largest"
    );
    assert!(items.par_iter().any(|n| *n == 100));
    assert!(!items.par_iter().any(|n| *n == 101));
    assert!(items.par_iter().all(|n| *n < 101));
    assert!(!items.par_iter().all(|n| *n < 100));
    assert_eq!(items.par_iter().find_first(|n| **n > 98), items.iter().find(|n| **n > 98));
    assert_eq!(items.par_iter().find_first(|n| **n > 200), None);
    assert_eq!((0..0usize).into_par_iter().max_by_key(|n| *n), None);
    assert_eq!((0..0usize).into_par_iter().reduce(|| 7, |a, b| a + b), 7);
    let seen = AtomicUsize::new(0);
    items.par_iter().for_each(|_| {
        seen.fetch_add(1, Ordering::Relaxed);
    });
    assert_eq!(seen.into_inner(), 1000);
}

#[test]
fn collect_makes_maps_in_order() {
    let ordered: BTreeMap<u32, u32> = (0..50u32).into_par_iter().map(|n| (n % 10, n)).collect();
    assert_eq!(ordered[&3], 43, "the later of equal keys wins, as sequentially");
    let hashed: HashMap<u32, u32> = (0..50u32).into_par_iter().map(|n| (n, n)).collect();
    assert_eq!(hashed.len(), 50);
    let all: Result<Vec<u32>, String> = (0..20u32).into_par_iter().map(Ok).collect();
    assert_eq!(all.map(|items| items.len()), Ok(20));
}

#[test]
fn par_sort_by_key_equals_the_stable_sort() {
    let make = |len: usize| -> Vec<(u32, usize)> {
        (0..len).map(|at| (((at * 7919) % 13) as u32, at)).collect()
    };
    for len in [0, 1, 2, 3, 255, 256, 257, 1000, 5001] {
        let mut expected = make(len);
        expected.sort_by_key(|item| item.0);
        let got = same_on_every_pool(|| {
            let mut items = make(len);
            items.par_sort_by_key(|item| item.0);
            items
        });
        assert_eq!(got, expected, "{len} items");
    }
}

#[test]
fn join_gives_both_results_and_nests() {
    let (a, (b, c)) = same_on_every_pool(|| join(|| 1 + 1, || join(|| "two", || 3.5f32.to_bits())));
    assert_eq!((a, b, c), (2, "two", 3.5f32.to_bits()));
    let local = [1, 2, 3];
    let (left, right) = join(|| local.iter().sum::<i32>(), || local.len());
    assert_eq!((left, right), (6, 3));
}

#[test]
fn scope_runs_nested_spawns_that_borrow_a_local() {
    let counts: Vec<AtomicUsize> = (0..40).map(|_| AtomicUsize::new(0)).collect();
    let spawned = AtomicUsize::new(0);
    with_workers(8, || {
        scope(|s| {
            for outer in 0..10 {
                let (counts, spawned) = (&counts, &spawned);
                s.spawn(move |s| {
                    counts[outer].fetch_add(1, Ordering::Relaxed);
                    for inner in 0..3 {
                        s.spawn(move |s| {
                            counts[10 + outer * 3 + inner].fetch_add(1, Ordering::Relaxed);
                            spawned.fetch_add(1, Ordering::Relaxed);
                            s.spawn(|_| {});
                        });
                    }
                });
            }
        });
    });
    assert_eq!(spawned.into_inner(), 30);
    assert!(counts.iter().all(|count| count.load(Ordering::Relaxed) == 1));
}

#[test]
fn workers_follows_the_override() {
    assert_eq!(with_workers(3, workers), 3);
}

#[test]
fn a_panic_in_a_piece_reaches_the_caller() {
    let caught = std::panic::catch_unwind(|| {
        with_workers(4, || {
            (0..1000u32).into_par_iter().for_each(|n| assert!(n != 500, "item 500 failed"));
        });
    });
    assert!(caught.is_err());
    let joined = std::panic::catch_unwind(|| join(|| 1, || -> u8 { panic!("right failed") }));
    assert!(joined.is_err());
}

#[test]
fn compute_runs_on_the_pool_and_gives_its_result() {
    let runtime = tokio::runtime::Builder::new_current_thread().build().expect("a runtime");
    let here = std::thread::current().id();
    let (there, total) = runtime.block_on(async {
        let there = compute(move || std::thread::current().id()).await;
        let total = compute(|| (0..1000u64).into_par_iter().sum::<u64>()).await;
        (there, total)
    });
    assert_ne!(there, here);
    assert_eq!(total, 499_500);
    let failed = runtime.block_on(async {
        let work = compute(|| -> u8 { panic!("compute failed") });
        tokio::task::spawn(work).await
    });
    assert!(failed.is_err_and(|error| error.is_panic()));
}
