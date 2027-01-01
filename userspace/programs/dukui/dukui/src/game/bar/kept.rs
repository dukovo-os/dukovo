// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The frames of a game that can be gone back to ([`super`]): each as the
//! loop drew it, with what the window drew again for it. A picture that is
//! kept is the commands that draw it and not its pixels.

use std::collections::VecDeque;
use std::sync::Arc;

use dukui_platform::Rect;
use dukui_render::scene::Scene;

/// How much of a game's time is kept, in nanoseconds: its last minute.
const TIME_MOST: u64 = 60_000_000_000;

/// How many bytes the frames that are kept have. A game that draws many
/// hundreds of things in each has less than a minute in it.
const BYTES_MOST: usize = 256 << 20;

/// A frame that was drawn.
#[derive(Debug)]
pub(super) struct Frame {
    pub(super) scene: Arc<Scene>,
    /// The time that passed for the game since the frame before.
    pub(super) since: u64,
    /// How long it took, in microseconds.
    pub(super) took: u64,
    /// What the window drew again for it.
    pub(super) parts: Vec<Rect>,
    bytes: usize,
}

/// The last frames of a game.
#[derive(Debug, Default)]
pub(super) struct Kept {
    frames: VecDeque<Frame>,
    /// The number of the last.
    last: u64,
    /// The time that passes with the next.
    passes: u64,
    /// The time from the first to the last, and the bytes of all.
    time: u64,
    bytes: usize,
}

impl Kept {
    /// The number of the first, or of the last if there is none.
    pub(super) fn first(&self) -> u64 {
        self.last - (self.frames.len() as u64).saturating_sub(1)
    }

    pub(super) fn last(&self) -> u64 {
        self.last
    }

    /// The frame `number`, if it is kept.
    pub(super) fn get(&self, number: u64) -> Option<&Frame> {
        let place = number.checked_sub(self.first())?;
        self.frames.get(usize::try_from(place).ok()?)
    }

    /// So much time passes for the game with the next frame: `since`.
    pub(super) fn passes(&mut self, since: u64) {
        self.passes = since;
    }

    /// Keeps the next frame, which is `scene`, and lets go of those that are
    /// a minute old or too much.
    pub(super) fn keep(&mut self, scene: Arc<Scene>) {
        let (since, bytes) = (std::mem::take(&mut self.passes), scene.bytes());
        self.frames.push_back(Frame { scene, since, took: 0, parts: Vec::new(), bytes });
        self.last += 1;
        self.bytes += bytes;
        self.time += since;
        while self.frames.len() > 1 && (self.time > TIME_MOST || self.bytes > BYTES_MOST) {
            let Some(gone) = self.frames.pop_front() else { break };
            self.bytes -= gone.bytes;
            self.time -= gone.since;
        }
    }

    /// The window drew `parts` again for the last frame, which took `took`
    /// microseconds.
    pub(super) fn drawn(&mut self, parts: &[Rect], took: u64) {
        if let Some(last) = self.frames.back_mut() {
            (last.parts, last.took) = (parts.to_vec(), took);
        }
    }

    /// Lets go of all, and counts on.
    pub(super) fn forget(&mut self) {
        *self = Kept { last: self.last, ..Kept::default() };
    }

    /// Lets go of all, for a game that begins.
    pub(super) fn clear(&mut self) {
        *self = Kept::default();
    }
}

#[cfg(test)]
mod tests {
    use dukui_render::color::Color;
    use dukui_render::geometry::{Point, Rect as Place, Size};
    use dukui_render::painter::Painter;

    use super::*;

    /// A picture of `things` squares.
    fn scene(things: usize) -> Arc<Scene> {
        let mut scene = Scene::new(1.0);
        let place = Place::new(Point::new(0.0, 0.0), Size::new(9.0, 9.0));
        let mut painter = Painter::new(&mut scene, place);
        (0..things).for_each(|_| painter.fill(&place, Color::rgb8(0, 0, 0)));
        Arc::new(scene)
    }

    #[test]
    fn the_last_minute_is_kept_and_the_frames_count_on() {
        let (mut kept, scene) = (Kept::default(), scene(1));
        assert_eq!((kept.first(), kept.last()), (0, 0));
        assert!(kept.get(0).is_none());
        for _ in 0..90 * 60 {
            kept.passes(TIME_MOST / 60 / 60);
            kept.keep(Arc::clone(&scene));
        }
        assert_eq!((kept.first(), kept.last()), (30 * 60 + 1, 90 * 60));
        assert!(kept.get(30 * 60).is_none() && kept.get(30 * 60 + 1).is_some());
        assert!(kept.get(90 * 60).is_some() && kept.get(90 * 60 + 1).is_none());
        // Of a view of another size there is nothing to go back to.
        kept.forget();
        assert!(kept.get(90 * 60).is_none());
        kept.keep(scene);
        assert_eq!((kept.first(), kept.last()), (90 * 60 + 1, 90 * 60 + 1));
    }

    #[test]
    fn a_game_that_draws_much_has_less_of_it_kept_and_never_none() {
        let mut kept = Kept::default();
        let large = scene(100_000);
        let fit = BYTES_MOST / large.bytes();
        assert!(fit < 100, "one takes {} bytes", large.bytes());
        for _ in 0..200 {
            kept.passes(1);
            kept.keep(Arc::clone(&large));
        }
        assert_eq!((kept.last() - kept.first() + 1) as usize, fit);
        assert!(kept.bytes <= BYTES_MOST);
    }
}
