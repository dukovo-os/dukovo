// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The render thread's side of a platform: the buffers a window's frames
//! are drawn into, and their commits (section 35.3 of the design).
//!
//! The UI thread opens windows and hears their input through the
//! [`Platform`](crate::Platform); the render thread draws and commits
//! through the platform's [`Presenter`], which it waits on as the UI
//! thread waits on the platform. So a frame that only moves something
//! is drawn and committed while the UI thread runs a long command.
//!
//! A window's buffers are memory files the window server maps. Where
//! the window server promises to map them read-only (version 2 of
//! `dukovo_frame_clock_v1`), each is sealed against every other writer
//! and lent as a slice ([`sysapi::memory::SealedMapping`]), and a frame
//! is drawn straight into it: a [`Canvas`] is then `direct`. Anywhere
//! else, a frame is drawn into the window's picture, its own memory,
//! and the rows it changed are written into the buffer at the commit
//! (ADR 1079). Each buffer is a file of its own, since no range of a
//! file can be given back, so freeing a buffer gives back its memory.
//!
//! A window has two buffers, and a third only while a frame finds both
//! held by the window server. A buffer is behind the last frame by the
//! rows the frames since its own changed: [`Canvas::behind`] says which,
//! and the newest frame's pixels are lent beside it to bring them up to
//! date from ([`Canvas::last`]).

use std::ops::Range;

use crate::{Event, Interest, PlatformError, Rect, Wait, Waker, WindowId};

/// The bytes of a pixel: premultiplied BGRA in native-endian words
/// (Wayland's ARGB8888).
pub const PIXEL: usize = 4;

/// What a row's length in bytes is a multiple of, so that a window
/// server that composes on a graphics card can take a buffer as it is
/// (section 35.3).
pub const STRIDE_STEP: usize = 256;

/// The longest side of a frame in pixels, past which no canvas is given
/// and no resize reserves: what the graphics cards Dukovo drives take as
/// one picture at the most, so that a buffer's bytes stay within 1 GiB.
pub const LARGEST: u32 = 16_384;

/// The bytes of a row of `width` pixels in a buffer.
#[must_use]
pub fn stride_of(width: u32) -> usize {
    (width as usize * PIXEL).next_multiple_of(STRIDE_STEP)
}

/// A buffer to draw a window's next frame into.
#[derive(Debug)]
pub struct Canvas<'a> {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// The bytes from the start of a row to the start of the next: at
    /// least `width * PIXEL`, and a multiple of [`STRIDE_STEP`].
    pub stride: usize,
    /// Its rows, `stride` bytes each, `height` of them.
    pub pixels: &'a mut [u8],
    /// The rows that are older than the last frame committed, which the
    /// frame brings up to date as well as drawing what it changes: from
    /// [`Canvas::last`] where it is given, and by drawing them where not.
    pub behind: Range<u32>,
    /// The last frame's pixels, of this size and stride, where they can
    /// be read.
    pub last: Option<&'a [u8]>,
    /// Whether `pixels` is the memory the window server reads, so that a
    /// pass writes its rows with [`sysapi::memory::rows::RowWriter`]; if
    /// not, they are the window's picture, and the commit writes the
    /// rows that changed into the buffer.
    pub direct: bool,
}

impl Canvas<'_> {
    /// Copies the rows of [`Canvas::behind`] from [`Canvas::last`], on
    /// the calling thread, but for those of `except`, which the frame
    /// draws anyway. Returns whether it could: with no last frame to
    /// copy from, the rows must be drawn.
    pub fn catch_up(&mut self, except: Range<u32>) -> bool {
        let Range { start, end } = self.behind.clone();
        let parts = [start..except.start.clamp(start, end), except.end.clamp(start, end)..end];
        let stride = self.stride;
        let bytes = |rows: &Range<u32>| rows.start as usize * stride..rows.end as usize * stride;
        let pass: usize = parts.iter().map(|rows| bytes(rows).len()).sum();
        if pass > 0 {
            let Some(last) = self.last else { return false };
            measure!(crate::measure::copied(pass));
            let writer = sysapi::memory::rows::RowWriter::for_pass(pass);
            for span in parts.iter().filter(|rows| !rows.is_empty()).map(bytes) {
                writer.write(&mut self.pixels[span.clone()], &last[span]);
            }
        }
        self.behind = 0..0;
        true
    }
}

/// What a commit says of the frame drawn into the last [`Canvas`].
#[derive(Clone, Copy, Debug)]
pub struct Commit<'a> {
    /// The frame's number, by which [`Event::Presented`] and
    /// [`Event::Discarded`] name it.
    pub number: u64,
    /// What changed since the last frame committed, or nothing for all
    /// of it.
    pub damage: &'a [Rect],
    /// The configure the frame was drawn for ([`Event::Configure`]'s
    /// `serial`), if it is one the window server has not been told of.
    pub configure: Option<u32>,
    /// Pixels to a point: the window shows at its size in points.
    pub scale: f64,
    /// Whether every pixel of the frame is known to be opaque, so that
    /// the window server copies it and draws nothing under it.
    pub covers: bool,
}

/// The buffers a window holds, as its tests and its frame timeline count
/// them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// How many buffers.
    pub buffers: usize,
    /// The bytes of their memory files, and of the picture.
    pub bytes: u64,
    /// The bytes of the buffers the window server does not hold, which
    /// [`Presenter::free_spare`] gives back.
    pub free: u64,
    /// The bytes of the picture, which [`Presenter::trim`] gives back
    /// with them, or 0 without one.
    pub picture: u64,
}

/// The render thread's side of a platform (see the module's text).
///
/// The render thread calls it in a cycle as the UI thread calls the
/// platform: [`Presenter::prepare`], a wait on [`Presenter::wait`] with
/// what else the thread waits for, [`Presenter::ready`], then
/// [`Presenter::events`].
pub trait Presenter: Send {
    /// Gives the presenter what wakes the loop that waits for it, before
    /// its first wait: one whose [`Presenter::wait`] is [`Wait::Waker`] says
    /// with it that it has events.
    fn wake_with(&mut self, _waker: Waker) {}

    /// Gets ready for the render thread to wait: handles what was read
    /// already, sends what waits to be sent, and says what to wait for.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    fn prepare(&mut self) -> Result<Interest, PlatformError>;

    /// What the render thread waits on for the presenter.
    fn wait(&self) -> Wait<'_>;

    /// The wait ended: its descriptor can be read if `readable`, and
    /// written if `writable`. Reads what came, and handles it.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    fn ready(&mut self, readable: bool, writable: bool) -> Result<(), PlatformError>;

    /// What the window server said of the frames since this was last
    /// asked, in its order: [`Event::Free`], [`Event::Presented`] and
    /// [`Event::Discarded`].
    fn events(&mut self) -> Vec<Event>;

    /// The buffer the next frame of `window` is drawn into, at `width`
    /// by `height` pixels, made if the window has none free of that size.
    /// None while the window server holds three: [`Event::Free`] says
    /// when one is free.
    ///
    /// # Errors
    ///
    /// When the window is not open, or memory for a buffer cannot be
    /// had.
    fn canvas(
        &mut self,
        window: WindowId,
        width: u32,
        height: u32,
    ) -> Result<Option<Canvas<'_>>, PlatformError>;

    /// Commits the frame drawn into the last canvas of `window`.
    ///
    /// # Errors
    ///
    /// When the window is not open, no canvas was given since its last
    /// commit, or the rows cannot be written.
    fn commit(&mut self, window: WindowId, commit: &Commit<'_>) -> Result<(), PlatformError>;

    /// Commits a frame of `window`, `size` pixels, all of one color,
    /// `argb`, as a buffer of one pixel where the window server can
    /// stretch one, which costs no memory. Returns whether it could: if
    /// not, the frame is drawn as any other.
    ///
    /// # Errors
    ///
    /// When the window is not open.
    fn commit_color(
        &mut self,
        window: WindowId,
        argb: u32,
        size: (u32, u32),
        commit: &Commit<'_>,
    ) -> Result<bool, PlatformError>;

    /// Tells the window server that `window` takes the configure
    /// `serial` with no new pixels, as when only its state changed.
    ///
    /// # Errors
    ///
    /// When the window is not open.
    fn configured(&mut self, window: WindowId, serial: u32) -> Result<(), PlatformError>;

    /// Makes the buffer a hidden window shows its first frame in once it
    /// shows again (`about_to_show`, section 35.4), and lends it with the
    /// shown frame to copy into it. The caller copies, then calls
    /// [`Presenter::caught_up`]. None when the window shows no frame, or
    /// has a free buffer already.
    ///
    /// # Errors
    ///
    /// When the window is not open, or memory cannot be had.
    fn spare(&mut self, window: WindowId) -> Result<Option<Canvas<'_>>, PlatformError>;

    /// The buffer [`Presenter::spare`] lent holds the frame that shows:
    /// a frame drawn into it next draws only what it changes. Where the
    /// canvas was not direct, this writes the picture's rows into it.
    ///
    /// # Errors
    ///
    /// When the window is not open, or the rows cannot be written.
    fn caught_up(&mut self, window: WindowId) -> Result<(), PlatformError>;

    /// Frees every buffer of `window` the window server does not hold,
    /// as when the show a spare was made for does not come.
    fn free_spare(&mut self, window: WindowId);

    /// Gives the memory of a third buffer of `window` back, if it has one
    /// that the window server does not hold: it was made while that held
    /// both others, as at the start of a window or in a quick motion.
    fn free_third(&mut self, window: WindowId);

    /// Frees all of `window`'s memory but the buffer the window server
    /// shows: its free buffers and its picture, as for a window hidden
    /// for 30 seconds (section 35.4).
    fn trim(&mut self, window: WindowId);

    /// While a resize is dragged, `Some` the screen's size in pixels: the
    /// window's buffers are then made with that screen's stride and
    /// height, or the window's own where larger, so that each configure
    /// takes a buffer cut from memory the window has. `None` when it
    /// ends: buffers are made at the window's own size again, each with
    /// a full frame at its first use (section 35.5).
    fn reserve(&mut self, window: WindowId, screen: Option<(u32, u32)>);

    /// What `window` holds.
    fn held(&self, window: WindowId) -> Held;

    /// Forgets `window`, which the UI thread closed: its buffers go.
    fn forget(&mut self, window: WindowId);
}
