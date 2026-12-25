// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd says of the inside of a file: a small picture of it, and what
//! a preview shows (ADR 1229). The pixels come in memory beside the line,
//! and are taken over here.

use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::time::Duration;

use dukui::image::{Alpha, Image};
use file_work::ask::Ask;
use file_work::inside::{self, Colored, Fact, Holds, Name, Nothing};
use tokio::sync::oneshot;

use super::client::{Dropped, Sink};
use super::{Docd, Failure};

/// A picture of a file.
#[derive(Clone, Debug)]
pub struct Shown {
    /// Its frames, of which a picture that does not move has one.
    frames: Vec<Image>,
    /// How long each is shown; none for a picture that does not move.
    times: Vec<Duration>,
}

impl Shown {
    /// Its first frame.
    #[must_use]
    pub fn first(&self) -> &Image {
        // There is always one: a picture without does not come to be.
        &self.frames[0]
    }

    /// The frame `at`, counted over and over.
    #[must_use]
    pub fn frame(&self, at: usize) -> &Image {
        &self.frames[at % self.frames.len()]
    }

    /// How long the frame `at` is shown; none if the picture does not move.
    #[must_use]
    pub fn time(&self, at: usize) -> Option<Duration> {
        let of = self.times.len().max(1);
        self.times.get(at % of).copied()
    }

    /// How many bytes its pixels take.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.frames.iter().map(Image::bytes).sum()
    }

    /// A picture that does not move.
    #[must_use]
    pub fn still(image: Image) -> Shown {
        Shown { frames: vec![image], times: Vec::new() }
    }

    /// Takes over the pixels in `memory` that `picture` is about.
    fn take(picture: &inside::Picture, memory: OwnedFd) -> Option<Shown> {
        let all = picture.bytes()?;
        let count = picture.frames.len().max(1);
        let sides = (u16::try_from(picture.width).ok()?, u16::try_from(picture.height).ok()?);
        let (memory, one) = (File::from(memory), all / count);
        let frame = |at: usize| {
            let mut pixels = vec![0; one];
            memory.read_exact_at(&mut pixels, (at * one) as u64).ok()?;
            Image::new(sides.0, sides.1, pixels, Alpha::Premultiplied).ok()
        };
        let frames = (0..count).map(frame).collect::<Option<Vec<Image>>>()?;
        let times = picture.frames.iter().map(|&time| Duration::from_millis(time.into()));
        // Two frames at least move.
        let times = if count > 1 { times.collect() } else { Vec::new() };
        Some(Shown { frames, times })
    }
}

/// What a preview shows of a file.
#[derive(Clone, Debug, Default)]
pub struct Inside {
    /// What the file says about itself, in the order it is shown.
    pub facts: Vec<Fact>,
    /// Its picture.
    pub picture: Option<Shown>,
    /// Its first lines.
    pub text: Option<Colored>,
    /// How much an archive holds.
    pub holds: Option<Holds>,
    /// What an archive holds, in its order.
    pub names: Vec<Name>,
}

/// Takes what is inside a file, or why nothing of it is shown.
type Tell = Box<dyn FnOnce(Result<Inside, Nothing>) + Send>;

/// Who waits for what is inside a file, and what came so far.
pub(super) struct Gathering {
    so_far: Inside,
    tell: Tell,
}

impl Gathering {
    /// Tells that there is nothing to show, and why.
    pub(super) fn end(self, why: Nothing) {
        (self.tell)(Err(why));
    }

    /// Takes an answer with the memory `beside` it, and gives itself back
    /// while more comes.
    pub(super) fn take(
        mut self,
        answer: inside::Answer,
        beside: Vec<OwnedFd>,
    ) -> Option<Gathering> {
        let mut beside = beside.into_iter();
        let mut shown = |picture| beside.next().and_then(|memory| Shown::take(picture, memory));
        let is_over = match answer {
            inside::Answer::Nothing(why) => {
                self.end(why);
                return None;
            }
            inside::Answer::Picture(picture) => {
                let Some(picture) = shown(&picture) else {
                    self.end(Nothing::Busy);
                    return None;
                };
                self.so_far.picture = Some(picture);
                true
            }
            inside::Answer::Preview(preview) => {
                self.so_far.picture = preview.picture.as_ref().and_then(shown);
                self.so_far.facts = preview.facts;
                self.so_far.text = preview.text;
                self.so_far.holds = preview.holds;
                self.so_far.holds.is_none()
            }
            inside::Answer::Names(group) => {
                self.so_far.names.extend(group.rows);
                !group.more
            }
            // Nobody asked for that here.
            inside::Answer::Kept(_) => false,
        };
        if !is_over {
            return Some(self);
        }
        (self.tell)(Ok(self.so_far));
        None
    }
}

impl Docd {
    /// The same docd on a connection of its own, for what asks a lot: docd
    /// takes so many requests at a time from each.
    #[must_use]
    pub fn apart(&self) -> Docd {
        Docd::new(self.0.socket())
    }

    /// Asks for a picture of the file at `path`, no side longer than `side`
    /// pixels, and has the thread of the connection `tell` it.
    /// [`Nothing::Busy`] stands also for a docd that is not there.
    pub(crate) fn ask_picture(
        &self,
        path: String,
        side: u32,
        tell: impl FnOnce(Result<Inside, Nothing>) + Send + 'static,
    ) -> Asking {
        self.inside(inside::Ask::Picture { file: path, side, large: false }, Box::new(tell))
    }

    /// Asks likewise for what a preview shows, with a picture no side of
    /// which is longer than `side` pixels.
    pub(crate) fn ask_preview(
        &self,
        path: String,
        side: u32,
        tell: impl FnOnce(Result<Inside, Nothing>) + Send + 'static,
    ) -> Asking {
        self.inside(inside::Ask::Preview { file: path, side }, Box::new(tell))
    }

    /// What a preview shows of the file at `path`, which the person asked
    /// for. Letting go of the future has docd no longer look into it.
    ///
    /// # Errors
    ///
    /// Why there is nothing to show; [`Nothing::Busy`] also when docd is not
    /// there.
    pub async fn preview(&self, path: String, side: u32) -> Result<Inside, Nothing> {
        let (to, answer) = oneshot::channel();
        let _asking = self.ask_preview(path, side, |said| drop(to.send(said)));
        answer.await.unwrap_or(Err(Nothing::Busy))
    }

    /// How many bytes the small pictures take that docd keeps, after they
    /// are all taken away if `clear` says so.
    ///
    /// # Errors
    ///
    /// Why docd did not say.
    pub async fn kept_pictures(&self, clear: bool) -> Result<u64, Failure> {
        let (sender, answer) = oneshot::channel();
        self.0.request(Ask::Inside(inside::Ask::Kept { clear }), Sink::Kept(sender));
        answer.await.unwrap_or(Err(Failure::NoService))
    }

    fn inside(&self, ask: inside::Ask, tell: Tell) -> Asking {
        let gathering = Gathering { so_far: Inside::default(), tell };
        let id = self.0.request(Ask::Inside(ask), Sink::Inside(Box::new(gathering)));
        Asking(self.0.dropped(id))
    }
}

/// Something asked about the inside of a file: docd is told that nobody
/// waits any more once it is let go of.
#[derive(Debug)]
pub(crate) struct Asking(#[expect(dead_code, reason = "it does its work when dropped")] Dropped);
