// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Work on several CPUs at once, by the thumbnails of an album.

use dukui::par::{self, Scope};

#[test]
fn two_halves_are_worked_on_at_once() {
    let photos: Vec<u64> = (1..=100).collect();
    // ANCHOR: join
    let (first, second) = photos.split_at(photos.len() / 2);
    let (a, b) = par::join(|| first.iter().sum::<u64>(), || second.iter().sum::<u64>());
    // ANCHOR_END: join
    assert_eq!(a + b, 5050);
}

// ANCHOR: Scope
fn halve<'env>(scope: &Scope<'env>, pixels: &'env mut [u8]) {
    for row in pixels.chunks_mut(64) {
        scope.spawn(move |_| row.iter_mut().for_each(|pixel| *pixel /= 2));
    }
}
// ANCHOR_END: Scope

#[test]
fn every_row_is_done_when_the_scope_ends() {
    let mut pixels = vec![200; 640];
    // ANCHOR: scope
    par::scope(|scope| halve(scope, &mut pixels));
    // ANCHOR_END: scope
    assert!(pixels.iter().all(|pixel| *pixel == 100));
}

#[test]
fn a_list_is_cut_into_one_part_for_each_cpu() {
    let photos = [0; 100];
    // ANCHOR: workers
    let part = photos.len().div_ceil(par::workers().max(1));
    // ANCHOR_END: workers
    assert!(part > 0);
}

// ANCHOR: compute
/// Counts away from the thread that runs a future, on the CPU pool.
async fn brightest(pixels: Vec<u8>) -> Option<u8> {
    par::compute(move || pixels.into_iter().max()).await
}
// ANCHOR_END: compute

#[test]
fn the_brightest_pixel_is_found_apart() {
    let found = crate::wait(brightest(vec![3, 9, 4]));
    assert_eq!(found, Some(9));
}
