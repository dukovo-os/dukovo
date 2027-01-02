// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The frames of one capture, between the window server and who reads them.
//!
//! The window server has two buffers for an app and draws the next frame once
//! one is free, so what is held here sets the pace. The feed keeps the newest
//! frame, for a preview that is drawn again and for a reader that comes
//! later, and one that is newer than what was read. It lets a frame go once a
//! reader took it and a newer one is there; with no reader, once the preview
//! showed it. While nobody looks, both stay and nothing more is drawn.

use std::collections::VecDeque;
use std::fmt;
use std::future::{Future, poll_fn};
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use dukui_platform::capture::{Frame, Link, SharedMemory, Told};
use dukui_render::image::Alpha;
use futures_core::Stream;

use super::CaptureEnded;
use crate::image::Image;
use crate::{log, task};

/// The longest side of a frame in pixels, far past any screen's: a frame that
/// says it is larger is not read.
const SIDE_MOST: u32 = 16_384;

/// The most areas that are told of one frame: with more, all of it changed.
const AREAS_MOST: usize = 256;

/// A part of a frame, in its pixels from the top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureArea {
    /// How far it is from the left.
    pub x: u32,
    /// How far it is from the top.
    pub y: u32,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
}

/// One capture, which the UI thread feeds and any thread reads.
pub(crate) struct Feed {
    link: Arc<dyn Link>,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    memory: Option<SharedMemory>,
    /// What was told of the next frame.
    changed: Vec<CaptureArea>,
    pointer: Option<(i32, i32)>,
    /// The frames that came last, each with its number from 1 on.
    frames: VecDeque<(u64, Arc<Shot>)>,
    /// How many frames came, with those that were not read: what the next
    /// changed is told against them.
    count: u64,
    /// The newest that a reader took, and the newest that a preview showed.
    read: u64,
    looked: u64,
    readers: usize,
    /// Who waits for a frame or for the end.
    waiting: Vec<Waker>,
    ended: Option<CaptureEnded>,
}

impl Held {
    /// Takes out the frames that nobody needs any more, which are given back
    /// outside the lock.
    fn passed(&mut self) -> Vec<(u64, Arc<Shot>)> {
        let done = if self.readers > 0 { self.read } else { self.looked };
        let mut passed = Vec::new();
        while self.frames.len() > 1
            && let Some(oldest) = self.frames.pop_front_if(|(number, _)| *number <= done)
        {
            passed.push(oldest);
        }
        passed
    }

    fn wait(&mut self, waker: &Waker) {
        if !self.waiting.iter().any(|waiting| waiting.will_wake(waker)) {
            self.waiting.push(waker.clone());
        }
    }
}

impl Feed {
    pub(crate) fn new(link: Arc<dyn Link>) -> Arc<Feed> {
        Arc::new(Feed { link, held: Mutex::default() })
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes in what the window server told.
    pub(crate) fn hear(&self, told: Told) {
        match told {
            Told::Memory(memory) => self.held().memory = Some(memory),
            Told::Changed([x, y, width, height]) => {
                let mut held = self.held();
                if held.changed.len() <= AREAS_MOST {
                    held.changed.push(CaptureArea { x, y, width, height });
                }
            }
            Told::Pointer(at) => self.held().pointer = at,
            Told::Frame(frame) => self.frame(frame),
            Told::Ended(reason) => self.end(CaptureEnded::of(reason)),
            Told::Chosen { .. } => {}
        }
    }

    fn frame(&self, frame: Frame) {
        let (mut waiting, mut passed) = (Vec::new(), Vec::new());
        {
            let mut held = self.held();
            let (changed, pointer) = (std::mem::take(&mut held.changed), held.pointer.take());
            held.count += 1;
            let sound = is_sound(&frame);
            match held.memory.clone().filter(|_| sound && held.ended.is_none()) {
                Some(memory) => {
                    let changed = Some(changed).filter(|changed| changed.len() <= AREAS_MOST);
                    let link = Arc::clone(&self.link);
                    let number = held.count;
                    let shot = Shot { frame, memory, changed, pointer, link };
                    held.frames.push_back((number, Arc::new(shot)));
                    passed = held.passed();
                    waiting = std::mem::take(&mut held.waiting);
                }
                None => {
                    drop(held);
                    self.link.release(frame.number);
                    if !sound {
                        log::info(format_args!("a frame of a capture is not read: {frame:?}"));
                    }
                }
            }
        }
        drop(passed);
        waiting.into_iter().for_each(Waker::wake);
    }

    /// The capture is over, if it was not: nothing of it is shown or read any
    /// more but the frame a reader has.
    pub(crate) fn end(&self, why: CaptureEnded) {
        let (waiting, frames) = {
            let mut held = self.held();
            if held.ended.is_some() {
                return;
            }
            held.ended = Some(why);
            held.memory = None;
            (std::mem::take(&mut held.waiting), std::mem::take(&mut held.frames))
        };
        drop(frames);
        self.link.stop();
        waiting.into_iter().for_each(Waker::wake);
    }

    /// Waits for the end.
    pub(super) fn ended(self: Arc<Feed>) -> impl Future<Output = CaptureEnded> + Send + 'static {
        poll_fn(move |context| {
            let mut held = self.held();
            let Some(why) = held.ended else {
                held.wait(context.waker());
                task::listens();
                return Poll::Pending;
            };
            Poll::Ready(why)
        })
    }

    pub(crate) fn has_ended(&self) -> bool {
        self.held().ended.is_some()
    }

    /// The number of the newest frame, if there is one.
    pub(super) fn newest_number(&self) -> Option<u64> {
        self.held().frames.back().map(|(number, _)| *number)
    }

    /// The newest frame for a preview, with its number, which holds no reader
    /// back.
    pub(crate) fn newest(&self) -> Option<(u64, CaptureFrame)> {
        let (newest, passed) = {
            let mut held = self.held();
            let (number, shot) = held.frames.back().cloned()?;
            held.looked = number;
            ((number, CaptureFrame { shot, whole: true }), held.passed())
        };
        drop(passed);
        Some(newest)
    }
}

/// Whether the rows of `frame` have room for its pixels.
fn is_sound(frame: &Frame) -> bool {
    let (width, height) = frame.size;
    let sides = 1..=SIDE_MOST;
    let rows = width.saturating_mul(4)..=SIDE_MOST * 4;
    sides.contains(&width) && sides.contains(&height) && rows.contains(&frame.stride)
}

/// The frames of a [`CaptureStream`](super::CaptureStream), for one reader.
/// They end when the capture does.
pub struct CaptureFrames {
    feed: Arc<Feed>,
    /// The number of the last frame it took.
    last: u64,
    began: bool,
}

impl CaptureFrames {
    pub(super) fn new(feed: Arc<Feed>) -> CaptureFrames {
        let last = {
            let mut held = feed.held();
            held.readers += 1;
            held.frames.back().map_or(held.count, |(number, _)| number - 1)
        };
        CaptureFrames { feed, last, began: false }
    }

    /// Waits for the next frame, and gives none once the capture ended. It
    /// may be dropped before it is done, as in a `select!`: no frame is lost.
    pub async fn next(&mut self) -> Option<CaptureFrame> {
        poll_fn(|context| self.poll(context)).await
    }

    fn poll(&mut self, context: &mut Context<'_>) -> Poll<Option<CaptureFrame>> {
        let (frame, passed) = {
            let mut held = self.feed.held();
            if held.ended.is_some() {
                return Poll::Ready(None);
            }
            let next = held.frames.iter().find(|(number, _)| *number > self.last).cloned();
            let Some((number, shot)) = next else {
                held.wait(context.waker());
                task::listens();
                return Poll::Pending;
            };
            // What changed is told against the frame before.
            let whole = !self.began || number != self.last + 1;
            (self.last, self.began) = (number, true);
            held.read = held.read.max(number);
            (CaptureFrame { shot, whole }, held.passed())
        };
        drop(passed);
        Poll::Ready(Some(frame))
    }
}

impl Stream for CaptureFrames {
    type Item = CaptureFrame;

    fn poll_next(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<CaptureFrame>> {
        self.poll(context)
    }
}

impl Drop for CaptureFrames {
    fn drop(&mut self) {
        let passed = {
            let mut held = self.feed.held();
            held.readers -= 1;
            held.passed()
        };
        drop(passed);
    }
}

impl fmt::Debug for CaptureFrames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CaptureFrames").finish_non_exhaustive()
    }
}

/// A frame in the memory it was drawn in, which is given back with it.
struct Shot {
    frame: Frame,
    memory: SharedMemory,
    /// Empty where only the pointer moved, and none where more areas changed
    /// than are kept.
    changed: Option<Vec<CaptureArea>>,
    pointer: Option<(i32, i32)>,
    link: Arc<dyn Link>,
}

impl Drop for Shot {
    fn drop(&mut self) {
        self.link.release(self.frame.number);
    }
}

/// A frame of a capture: what the screen or window showed at one moment, in
/// sRGB.
///
/// The window server draws into it again once it is dropped, and an app has
/// two at the most: read it and let it go. An app that keeps one is given no
/// newer one, so what is to stay goes into an [`image`](CaptureFrame::image).
/// The frame stays as it is also after its stream was dropped or has ended.
pub struct CaptureFrame {
    shot: Arc<Shot>,
    /// Whether the reader did not have the frame before.
    whole: bool,
}

impl CaptureFrame {
    /// Its width and height in pixels, which change with the window's or the
    /// screen's.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.shot.frame.size
    }

    /// When it showed, on the clock that only goes on: the time between two
    /// frames is the difference.
    #[must_use]
    pub fn time(&self) -> Duration {
        Duration::from_nanos(self.shot.frame.time_ns)
    }

    /// What changed since the frame that its reader had before: nothing where
    /// only the [`pointer`](CaptureFrame::pointer) moved beside it.
    #[must_use]
    pub fn changed(&self) -> Vec<CaptureArea> {
        let told = self.shot.changed.as_ref().filter(|_| !self.whole);
        told.cloned().unwrap_or_else(|| {
            let (width, height) = self.size();
            vec![CaptureArea { x: 0, y: 0, width, height }]
        })
    }

    /// Where the pointer is in it, in its pixels, for a request with
    /// [`CaptureCursor::Metadata`](super::CaptureCursor::Metadata): none
    /// while it is elsewhere.
    #[must_use]
    pub fn pointer(&self) -> Option<(i32, i32)> {
        self.shot.pointer
    }

    /// Reads all of it into `into`, which it makes as long as that takes: the
    /// rows from the top without a gap, four bytes a pixel, which are blue,
    /// green, red and cover, the colors multiplied by the cover. It copies,
    /// so call it in a task.
    ///
    /// # Errors
    ///
    /// When the memory has no such frame, as where the window server is not
    /// what it says.
    pub fn read(&self, into: &mut Vec<u8>) -> io::Result<()> {
        let (width, height) = self.size();
        let (row, stride) = (width as usize * 4, self.shot.frame.stride as usize);
        let rows = height as usize;
        into.resize(stride * (rows - 1) + row, 0);
        self.shot.memory.0.read(into, u64::from(self.shot.frame.offset))?;
        if stride > row {
            for at in 1..rows {
                into.copy_within(at * stride..at * stride + row, at * row);
            }
        }
        into.truncate(row * rows);
        Ok(())
    }

    /// All of it as a picture. It copies, so call it in a task.
    ///
    /// # Errors
    ///
    /// As [`read`](CaptureFrame::read) has them.
    pub fn image(&self) -> io::Result<Image> {
        let (width, height) = self.size();
        let mut pixels = Vec::new();
        self.read(&mut pixels)?;
        pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
        picture(width, height, pixels)
    }

    /// It in `width` by `height` pixels, each the middle of what it covers.
    /// It reads no more than four rows for each of its own, so a preview of a
    /// large screen costs what a preview is worth.
    pub(super) fn small(&self, width: u32, height: u32) -> io::Result<Image> {
        /// How many pixels each way make one.
        const TAPS: u32 = 4;
        let (of_width, of_height) = self.size();
        let (width, height) = (width.clamp(1, of_width), height.clamp(1, of_height));
        // The places in `of` pixels that the `at`th of `all` is made of.
        let places = |at: u32, all: u32, of: u32| {
            let (from, to) = (at * of / all, ((at + 1) * of / all).max(at * of / all + 1));
            let taps = (to - from).min(TAPS);
            (0..taps).map(move |tap| from + tap * (to - from) / taps)
        };
        let columns: Vec<Vec<usize>> = (0..width)
            .map(|x| places(x, width, of_width).map(|x| x as usize * 4).collect())
            .collect();
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        let mut row = vec![0; of_width as usize * 4];
        let mut sums = vec![[0_u32; 5]; width as usize];
        for y in 0..height {
            sums.fill([0; 5]);
            for from in places(y, height, of_height) {
                let at = u64::from(from) * u64::from(self.shot.frame.stride);
                self.shot.memory.0.read(&mut row, u64::from(self.shot.frame.offset) + at)?;
                for (sum, places) in sums.iter_mut().zip(&columns) {
                    for &place in places {
                        for (sum, part) in sum.iter_mut().zip(&row[place..place + 4]) {
                            *sum += u32::from(*part);
                        }
                        sum[4] += 1;
                    }
                }
            }
            for [blue, green, red, cover, count] in &sums {
                let middle = |sum: &u32| u8::try_from(sum / count).unwrap_or(u8::MAX);
                pixels.extend([middle(red), middle(green), middle(blue), middle(cover)]);
            }
        }
        picture(width, height, pixels)
    }
}

/// `pixels` as a picture.
fn picture(width: u32, height: u32, pixels: Vec<u8>) -> io::Result<Image> {
    let sides = (u16::try_from(width), u16::try_from(height));
    let (Ok(width), Ok(height)) = sides else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    Image::new(width, height, pixels, Alpha::Premultiplied).map_err(io::Error::other)
}

impl fmt::Debug for CaptureFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("CaptureFrame");
        shown.field("size", &self.size()).field("time", &self.time()).finish_non_exhaustive()
    }
}
