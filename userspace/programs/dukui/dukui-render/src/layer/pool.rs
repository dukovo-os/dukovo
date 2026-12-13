// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layer pool: memory of freed layers, kept for new ones (section
//! 35.4).
//!
//! A page push or a popup takes its layers' memory from here and asks the
//! system for none. The pool keeps at most its bound, about two window
//! sizes; past it the largest memory goes back to the system.

use vello_common::pixmap::Pixmap;

use crate::tiles::Picture;

/// Memory of freed layers, kept for new ones.
#[derive(Debug, Default)]
pub struct Pool {
    kept: Vec<Pixmap>,
    bound: usize,
}

impl Pool {
    /// An empty pool that keeps at most `bound` bytes.
    #[must_use]
    pub fn new(bound: usize) -> Self {
        Self { kept: Vec::new(), bound }
    }

    /// Bounds it at two sizes of a `width` by `height` window, giving back
    /// to the system what it keeps past that.
    pub fn bound_to_window(&mut self, width: u16, height: u16) {
        self.bound = 2 * usize::from(width) * usize::from(height) * 4;
        self.trim();
    }

    /// The bytes it keeps.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.kept.iter().map(|pixmap| pixmap.capacity() * 4).sum()
    }

    /// A picture of `width` by `height` pixels, in the smallest memory kept
    /// that holds it, else in the largest grown, else in new memory. Its
    /// pixels are whatever the memory held: a layer draws all of them
    /// before it shows.
    pub fn take(&mut self, width: u16, height: u16) -> Picture {
        let need = usize::from(width) * usize::from(height);
        let fits = (0..self.kept.len())
            .filter(|&at| self.kept[at].capacity() >= need)
            .min_by_key(|&at| self.kept[at].capacity());
        let largest = (0..self.kept.len()).max_by_key(|&at| self.kept[at].capacity());
        let Some(at) = fits.or(largest) else {
            return Picture::from_pixmap(Pixmap::new(width, height));
        };
        let mut pixmap = self.kept.swap_remove(at);
        pixmap.resize(width, height);
        Picture::from_pixmap(pixmap)
    }

    /// Keeps `picture`'s memory for a new layer, unless a stack still draws
    /// it, and gives back to the system the largest memory past the bound.
    pub fn give(&mut self, picture: Picture) {
        if let Ok(pixmap) = picture.into_pixmap() {
            self.kept.push(pixmap);
            self.trim();
        }
    }

    /// Makes memory for one `width` by `height` layer if it keeps none, as
    /// a window's first idle moment does so that its first page push finds
    /// a layer ready.
    pub fn fill(&mut self, width: u16, height: u16) {
        if self.kept.is_empty() {
            self.kept.push(Pixmap::new(width, height));
            self.trim();
        }
    }

    /// Gives all its memory back to the system, as a hidden window does
    /// and a window does when memory is low.
    pub fn free(&mut self) {
        self.kept = Vec::new();
    }

    /// Gives back the largest memory until it keeps no more than its bound.
    fn trim(&mut self) {
        while self.bytes() > self.bound {
            let largest = (0..self.kept.len()).max_by_key(|&at| self.kept[at].capacity());
            if let Some(at) = largest {
                self.kept.swap_remove(at);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_layer_takes_the_smallest_memory_that_holds_it() {
        let mut pool = Pool::new(usize::MAX);
        pool.give(Picture::new(100, 100));
        pool.give(Picture::new(20, 20));
        pool.give(Picture::new(50, 50));
        let picture = pool.take(30, 30);
        assert_eq!((picture.width(), picture.height()), (30, 30));
        assert_eq!(picture.capacity(), 50 * 50 * 4, "the 50 by 50 memory");
        assert_eq!(pool.bytes(), (100 * 100 + 20 * 20) * 4);
    }

    #[test]
    fn with_none_large_enough_the_largest_grows_and_with_none_at_all_memory_is_made() {
        let mut pool = Pool::new(usize::MAX);
        let made = pool.take(8, 8);
        assert_eq!(made.capacity(), 8 * 8 * 4);
        pool.give(made);
        pool.give(Picture::new(4, 4));
        let grown = pool.take(16, 16);
        assert_eq!((grown.width(), grown.height()), (16, 16));
        assert_eq!(pool.bytes(), 4 * 4 * 4, "the 8 by 8 memory grew");
    }

    #[test]
    fn the_pool_keeps_two_window_sizes_and_gives_back_the_largest_past_them() {
        let mut pool = Pool::default();
        pool.bound_to_window(100, 50);
        assert_eq!(pool.bytes(), 0);
        pool.give(Picture::new(100, 50));
        pool.give(Picture::new(10, 10));
        pool.give(Picture::new(100, 50));
        assert_eq!(pool.bytes(), (100 * 50 + 10 * 10) * 4, "one window size went back");
        pool.bound_to_window(10, 10);
        assert_eq!(pool.bytes(), 10 * 10 * 4);
        pool.free();
        assert_eq!(pool.bytes(), 0);
    }

    #[test]
    fn a_picture_a_stack_still_draws_is_not_kept() {
        let mut pool = Pool::new(usize::MAX);
        let picture = Picture::new(10, 10);
        let drawn = picture.clone();
        pool.give(picture);
        assert_eq!(pool.bytes(), 0);
        pool.give(drawn);
        assert_eq!(pool.bytes(), 10 * 10 * 4);
    }

    #[test]
    fn the_first_idle_moment_makes_one_layer_ready() {
        let mut pool = Pool::new(usize::MAX);
        pool.fill(40, 30);
        pool.fill(40, 30);
        assert_eq!(pool.bytes(), 40 * 30 * 4);
    }
}
