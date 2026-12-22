// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Playing an animated picture: its frames decoded a few ahead on the CPU
//! pool, and whether it plays (section 22.5).
//!
//! Only the frames ahead are held, never the whole animation. Refilling
//! them waits while the picture is off screen or its window unseen, and
//! while it is paused or stopped. A widget is drawn again when its next
//! frame is due, or, while that frame is still being decoded, when the
//! refill comes back; never on a timer that finds nothing new. A decoder
//! that fails stops the animation on the last frame it gave. Where the
//! person reduces motion, an animation rests on its first frame until it
//! is played, then plays once; one that plays when the person asks for
//! less motion rests on the frame it is on. The play button is the
//! picture's widget's; this is what it drives.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dukui_platform::Waker;

use super::{Frame, Frames, ImageError, Plays};
use crate::Priority;
use crate::pool;

/// The frames decoded ahead of the one shown.
const AHEAD: usize = 3;

/// Whether an animation plays.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Play {
    /// Its frames follow one another.
    Playing,
    /// It holds the frame it is on, and goes on from there.
    Paused,
    /// It rests on a frame, and starts again from the first.
    Stopped,
}

/// When a widget showing an animation draws again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Redraw {
    /// When the next frame is due, on the app's clock.
    At(Duration),
    /// When the refill that decodes the frame it needs comes back.
    Decoded,
    /// Not until something else changes: it rests, or it failed.
    Never,
}

/// What the pool's refills share with the UI thread.
struct Ahead {
    frames: VecDeque<Frame>,
    /// The decoder, away while a refill holds it.
    decoder: Option<Frames>,
    /// The bytes the decoder held when it last came back.
    decoder_bytes: usize,
    /// Whether a refill came back since the UI thread last looked.
    fresh: bool,
    /// Whether the decoder has read the last frame of this play.
    ended: bool,
    /// Whether the next refill starts the next play from the first frame.
    rewind: bool,
    failed: Option<ImageError>,
    /// Counts the restarts, so a refill that was away across one drops
    /// the frames it read for the play before.
    generation: u64,
}

/// An animated picture being played.
pub(crate) struct Animation {
    ahead: Arc<Mutex<Ahead>>,
    play: Cell<Play>,
    /// The frame shown, and when it began showing.
    current: RefCell<Option<(Frame, Duration)>>,
    /// Plays left after this one; `None` plays forever.
    plays_left: Cell<Option<u32>>,
    /// The plays the picture itself asks for after its first.
    plays_after_first: Option<u32>,
    /// Whether the person reduced motion when last said.
    reduced: Cell<bool>,
    /// Whether the picture is on screen in a window that is seen.
    visible: Cell<bool>,
    waker: Option<Waker>,
}

impl std::fmt::Debug for Animation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Animation").field("play", &self.play.get()).finish_non_exhaustive()
    }
}

impl Animation {
    /// Plays `frames`, at once unless `reduce_motion` or not `autoplay`;
    /// `waker` wakes the window's loop as frames arrive.
    pub(crate) fn new(
        frames: Frames,
        reduce_motion: bool,
        autoplay: bool,
        waker: Option<Waker>,
    ) -> Self {
        let plays_after_first = match frames.plays() {
            Plays::Forever => None,
            Plays::Times(times) => Some(times.get() - 1),
        };
        let plays_left = if reduce_motion { Some(0) } else { plays_after_first };
        let play = if reduce_motion || !autoplay { Play::Stopped } else { Play::Playing };
        let ahead = Ahead {
            frames: VecDeque::new(),
            decoder_bytes: frames.bytes(),
            fresh: false,
            decoder: Some(frames),
            ended: false,
            rewind: false,
            failed: None,
            generation: 0,
        };
        let animation = Animation {
            ahead: Arc::new(Mutex::new(ahead)),
            play: Cell::new(play),
            current: RefCell::new(None),
            plays_left: Cell::new(plays_left),
            plays_after_first,
            reduced: Cell::new(reduce_motion),
            visible: Cell::new(true),
            waker,
        };
        // The first frame is shown whether it plays or not.
        animation.refill();
        animation
    }

    pub(crate) fn state(&self) -> Play {
        self.play.get()
    }

    /// Plays on from the frame shown, or from the first once stopped.
    pub(crate) fn play(&self) {
        if self.play.get() == Play::Stopped {
            self.current.replace(None);
            let mut ahead = lock(&self.ahead);
            ahead.frames.clear();
            ahead.ended = false;
            ahead.failed = None;
            ahead.rewind = true;
            ahead.generation += 1;
        }
        self.play.set(Play::Playing);
        self.refill();
    }

    pub(crate) fn pause(&self) {
        if self.play.get() == Play::Playing {
            self.play.set(Play::Paused);
        }
    }

    /// Goes on as `old`, the same picture decoded for another size, was:
    /// what the person paused or played stays so.
    pub(crate) fn resume(&self, old: &Animation) {
        self.play.set(old.play.get());
        self.plays_left.set(old.plays_left.get());
        self.refill();
    }

    /// Says whether the person reduces motion. Turned on, it stops an
    /// animation that plays, which then plays once if asked.
    pub(crate) fn set_reduce_motion(&self, reduce: bool) {
        if self.reduced.replace(reduce) == reduce {
            return;
        }
        if reduce {
            self.stop();
            self.plays_left.set(Some(0));
        } else {
            self.plays_left.set(self.plays_after_first);
        }
    }

    /// Rests on the frame shown; playing again starts from the first.
    pub(crate) fn stop(&self) {
        self.play.set(Play::Stopped);
    }

    /// Says whether the picture is on screen in a seen window; refills
    /// wait while it is not.
    pub(crate) fn set_visible(&self, visible: bool) {
        self.visible.set(visible);
        if visible {
            self.refill();
        }
    }

    /// Why the animation stopped short, if it did.
    pub(crate) fn failed(&self) -> Option<ImageError> {
        lock(&self.ahead).failed
    }

    /// Whether a refill came back since the last call, so a widget that
    /// waits on it draws again.
    pub(crate) fn take_fresh(&self) -> bool {
        std::mem::take(&mut lock(&self.ahead).fresh)
    }

    /// Whether it is on screen in a seen window, as last said.
    pub(crate) fn visible(&self) -> bool {
        self.visible.get()
    }

    /// The bytes it holds: the frame shown, the frames ahead and its
    /// decoder's canvas.
    pub(crate) fn bytes(&self) -> usize {
        let ahead = lock(&self.ahead);
        let frames: usize = ahead.frames.iter().map(|frame| frame.image().bytes()).sum();
        let current = self.current.borrow().as_ref().map_or(0, |(frame, _)| frame.image().bytes());
        frames + current + ahead.decoder_bytes
    }

    /// Drops the frames decoded ahead, to be decoded again from the first
    /// when it next plays; for a cache past its budget while the picture
    /// is out of sight. Gives the bytes it freed.
    pub(crate) fn shed(&self) -> usize {
        let mut ahead = lock(&self.ahead);
        // The last frames of a play that ends stay, so it ends as it would.
        if ahead.ended {
            return 0;
        }
        let freed: usize = ahead.frames.iter().map(|frame| frame.image().bytes()).sum();
        if freed > 0 {
            ahead.frames.clear();
            ahead.rewind = true;
            ahead.generation += 1;
        }
        freed
    }

    /// The frame to show at `now`, if one is decoded, and when the widget
    /// draws again: when the next frame is due, when the frame it needs
    /// now is decoded, or never while it rests or after its decoder failed.
    pub(crate) fn frame(&self, now: Duration) -> (Option<Frame>, Redraw) {
        let mut current = self.current.borrow_mut();
        if current.is_none() {
            let Some(first) = lock(&self.ahead).frames.pop_front() else {
                drop(current);
                self.refill();
                // A decoder that failed before its first frame leaves
                // nothing to wait for; the widget shows the still.
                let redraw = if self.failed().is_some() { Redraw::Never } else { Redraw::Decoded };
                return (None, redraw);
            };
            *current = Some((first, now));
        }
        if self.play.get() == Play::Playing && self.visible.get() {
            self.advance(&mut current, now);
        }
        drop(current);
        self.refill();
        let current = self.current.borrow();
        let Some((frame, began)) = current.as_ref() else { return (None, Redraw::Never) };
        let due = *began + frame.delay();
        let redraw = match self.play.get() {
            // Unseen, it went no further; drawing it again sees it.
            Play::Playing if now < due || !self.visible.get() => Redraw::At(due),
            // Due, but the next frame is still being decoded.
            Play::Playing => Redraw::Decoded,
            Play::Paused | Play::Stopped => Redraw::Never,
        };
        (Some(frame.clone()), redraw)
    }

    /// Moves `current` on to the frame due at `now`, as far as the frames
    /// decoded ahead reach.
    fn advance(&self, current: &mut Option<(Frame, Duration)>, now: Duration) {
        while let Some((frame, began)) = current.as_ref() {
            let due = *began + frame.delay();
            if now < due {
                return;
            }
            let mut ahead = lock(&self.ahead);
            if let Some(next) = ahead.frames.pop_front() {
                // Far behind, as after a long pause of the loop, the frames
                // go on from now rather than racing to catch up.
                let began = if now - due > frame.delay() { now } else { due };
                *current = Some((next, began));
                continue;
            }
            if ahead.ended {
                match self.plays_left.get() {
                    Some(0) => self.play.set(Play::Stopped),
                    left => {
                        self.plays_left.set(left.map(|left| left - 1));
                        ahead.ended = false;
                        ahead.rewind = true;
                    }
                }
            } else if ahead.failed.is_some() {
                // No frame will follow: it rests on the last it gave.
                self.play.set(Play::Stopped);
            }
            return;
        }
    }

    /// Decodes frames ahead on the pool, where it plays in view, or where
    /// no frame is decoded yet.
    fn refill(&self) {
        let first = self.current.borrow().is_none();
        let wanted = first || (self.play.get() == Play::Playing && self.visible.get());
        if !wanted {
            return;
        }
        let mut ahead = lock(&self.ahead);
        if ahead.frames.len() >= AHEAD || ahead.ended || ahead.failed.is_some() {
            return;
        }
        let Some(decoder) = ahead.decoder.take() else { return };
        let rewind = std::mem::take(&mut ahead.rewind);
        let generation = ahead.generation;
        drop(ahead);
        let (shared, waker) = (Arc::clone(&self.ahead), self.waker.clone());
        let job = move || {
            let mut decoder = decoder;
            let mut failed = None;
            if rewind && let Err(error) = decoder.rewind() {
                failed = Some(error);
            }
            let mut decoded = Vec::new();
            let mut ended = false;
            let held = lock(&shared).frames.len();
            while failed.is_none() && held + decoded.len() < AHEAD {
                match decoder.next() {
                    Some(Ok(frame)) => {
                        frame.image().prepare();
                        decoded.push(frame);
                    }
                    Some(Err(error)) => failed = Some(error),
                    None => ended = true,
                }
                if ended {
                    break;
                }
            }
            let mut ahead = lock(&shared);
            if ahead.generation == generation {
                ahead.frames.extend(decoded);
                ahead.ended |= ended;
                ahead.failed = ahead.failed.or(failed);
            } else {
                // Restarted meanwhile: the decoder goes back to the start.
                ahead.rewind = true;
            }
            ahead.decoder_bytes = decoder.bytes();
            ahead.decoder = Some(decoder);
            ahead.fresh = true;
            drop(ahead);
            if let Some(waker) = waker {
                waker.wake();
            }
        };
        pool::pools().cpu.push(Priority::Utility, (), false, Box::new(job));
    }

    /// Whether a refill is away on the pool.
    #[cfg(test)]
    fn refilling(&self) -> bool {
        lock(&self.ahead).decoder.is_none()
    }
}

fn lock(ahead: &Mutex<Ahead>) -> MutexGuard<'_, Ahead> {
    // Nothing panics under the lock.
    ahead.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
