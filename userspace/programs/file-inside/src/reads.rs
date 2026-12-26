// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking workers, one for each question.

use std::fs::File;
use std::io::{self, BufRead};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use file_work::inside::{Answer, NAMES_MAX, Name, Nothing, Picture, Preview, SIDE_MAX};
use file_work::lines;

use crate::check;
use crate::words::{Ask, Question, Said, Words};
use crate::worker::Worker;

#[cfg(test)]
mod tests;

/// The program.
pub(crate) const FILE_WORKER: &str = "/system/commands/file-worker";

/// How long an answer may take, however busy the machine and slow the drive
/// is. The worker's own limit is the processor's time.
const PATIENCE: Duration = Duration::from_secs(10);

/// A picture with its pixels: rows from the top, four bytes a pixel, red,
/// green, blue and alpha, the colors multiplied by alpha, in sRGB, one
/// frame after the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    /// Its size and its frames.
    pub picture: Picture,
    /// As many as [`Picture::bytes`] says.
    pub bytes: Vec<u8>,
}

/// What a preview shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    /// The facts, the text and the size of the picture.
    pub preview: Preview,
    /// The picture's pixels, as in [`Pixels`].
    pub pixels: Vec<u8>,
    /// What an archive holds, up to [`NAMES_MAX`].
    pub names: Vec<Name>,
}

/// The words of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// The words.
    pub text: String,
    /// The file's title, where it names one.
    pub title: Option<String>,
    /// Whether the file has more words than these.
    pub more: bool,
}

/// Whoever starts a worker.
type Start = dyn Fn() -> io::Result<Worker> + Send + Sync;

/// Starts workers and asks them. Threads may share one: each asks a worker
/// of its own and waits for its answer, a few seconds at the most.
///
/// Each question takes a `file` that is opened for it, to be read and for
/// nothing else: the worker moves the place in the file that the next read
/// begins at. `name` is the file's, without its folders.
pub struct Workers {
    start: Box<Start>,
    /// Those that wait for a question.
    spare: Mutex<Vec<Worker>>,
    /// How many are to.
    wanted: AtomicUsize,
    patience: Duration,
}

impl Default for Workers {
    fn default() -> Workers {
        Workers::new()
    }
}

impl std::fmt::Debug for Workers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workers").field("wanted", &self.wanted).finish_non_exhaustive()
    }
}

impl Workers {
    /// The system's file-worker(8). None is started before one is needed.
    #[must_use]
    pub fn new() -> Workers {
        Workers::with(Box::new(|| Worker::start(Path::new(FILE_WORKER), &[])))
    }

    /// Workers that `start` starts.
    #[must_use]
    pub fn with(start: Box<Start>) -> Workers {
        let (spare, wanted) = (Mutex::default(), AtomicUsize::new(0));
        Workers { start, spare, wanted, patience: PATIENCE }
    }

    /// Has up to `count` started workers wait for a question from now on, or
    /// ends those over it. Each question starts one more until there are so
    /// many, and none is started before the first: whoever asks here may
    /// know the answers that are wanted without one.
    pub fn keep_ready(&self, count: usize) {
        self.wanted.store(count, Ordering::Relaxed);
        let over = {
            let mut spare = self.spare();
            let kept = spare.len().min(count);
            spare.split_off(kept)
        };
        // Each is waited for as it goes: not while others want the list.
        drop(over);
    }

    /// A picture of `file`, no side of it longer than `side`: smaller where
    /// the picture itself is.
    ///
    /// # Errors
    ///
    /// Why there is none. Only [`Nothing::Busy`] is worth another try
    /// before the file changes.
    pub fn picture(&self, file: &File, name: &str, side: u32) -> Result<Pixels, Nothing> {
        let side = side.min(SIDE_MAX);
        self.ask(file, name, Ask::Picture { side }, |from| {
            let Answer::Picture(picture) = inside(from)? else { return Err(Nothing::Damaged) };
            // Only a preview moves.
            if !picture.frames.is_empty() {
                return Err(Nothing::Damaged);
            }
            let bytes = pixels(from, &picture, side)?;
            Ok(Pixels { picture, bytes })
        })
    }

    /// All that a preview of `file` shows, its picture as [`picture`] gives
    /// it.
    ///
    /// # Errors
    ///
    /// As [`picture`].
    ///
    /// [`picture`]: Workers::picture
    pub fn preview(&self, file: &File, name: &str, side: u32) -> Result<Look, Nothing> {
        let side = side.min(SIDE_MAX);
        self.ask(file, name, Ask::Preview { side }, |from| {
            let Answer::Preview(preview) = inside(from)? else { return Err(Nothing::Damaged) };
            if !check::preview(&preview, side) {
                return Err(Nothing::Damaged);
            }
            let pixels = match &preview.picture {
                Some(picture) => pixels(from, picture, side)?,
                None => Vec::new(),
            };
            let mut names = Vec::new();
            let mut more = preview.holds.is_some_and(|holds| holds.things > 0);
            while more {
                let Answer::Names(group) = inside(from)? else { return Err(Nothing::Damaged) };
                if !check::names(&group, names.len()) {
                    return Err(Nothing::Damaged);
                }
                more = group.more && names.len() + group.rows.len() < NAMES_MAX;
                names.extend(group.rows);
            }
            Ok(Look { preview: *preview, pixels, names })
        })
    }

    /// The words of `file`, `most` bytes of them at the most, to find the
    /// file by. They are as the file has them, of any length of line and
    /// with any letters.
    ///
    /// # Errors
    ///
    /// As [`picture`](Workers::picture). [`Nothing::Unknown`] is a kind of
    /// file that has no words.
    pub fn words(&self, file: &File, name: &str, most: usize) -> Result<Text, Nothing> {
        self.ask(file, name, Ask::Words { most }, |from| {
            let Words { bytes, title, more } = match said(from)? {
                Said::Words(words) => words,
                Said::Inside(Answer::Nothing(nothing)) => return Err(nothing),
                Said::Inside(_) => return Err(Nothing::Damaged),
            };
            if bytes > most || title.as_deref().is_some_and(|title| !check::word(title)) {
                return Err(Nothing::Damaged);
            }
            let text = String::from_utf8(exactly(from, bytes)?).map_err(|_| Nothing::Damaged)?;
            Ok(Text { text, title, more })
        })
    }

    /// Asks a worker `ask` of `file`, and has `hear` take what it says.
    fn ask<T>(
        &self,
        file: &File,
        name: &str,
        ask: Ask,
        hear: impl FnOnce(&mut dyn BufRead) -> Result<T, Nothing>,
    ) -> Result<T, Nothing> {
        // Of a pipe or a device nobody knows when it ends.
        if !file.metadata().is_ok_and(|about| about.is_file()) {
            return Err(Nothing::Unknown);
        }
        let question = Question { name: name.to_owned(), ask };
        let spare = self.spare().pop().filter(|worker| worker.ask(&question, file).is_ok());
        let worker = match spare {
            Some(worker) => worker,
            // None waits, or the one that did is gone, as when the memory
            // was short.
            None => {
                let worker = (self.start)().map_err(|_| Nothing::Busy)?;
                worker.ask(&question, file).map_err(|_| Nothing::Busy)?;
                worker
            }
        };
        // The next one starts while this one works.
        self.refill();
        let mut from = worker.hear(self.patience).map_err(|_| Nothing::Busy)?;
        hear(&mut from)
    }

    /// Starts one more to wait, if there are to be more.
    fn refill(&self) {
        let is_short = |spare: &Vec<Worker>| spare.len() < self.wanted.load(Ordering::Relaxed);
        if !is_short(&self.spare()) {
            return;
        }
        // Without one the next question starts its own, or says why not.
        let Ok(worker) = (self.start)() else { return };
        let mut spare = self.spare();
        if is_short(&spare) {
            spare.push(worker);
        }
    }

    fn spare(&self) -> MutexGuard<'_, Vec<Worker>> {
        // Nothing that holds the lock can fail half way.
        self.spare.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Why nothing came. A worker that is gone was ended by a limit or by what
/// is in the file. One that is there and says nothing for so long waits for
/// a busy machine or a slow drive, as its own work has a limit.
fn silent(why: &io::Error) -> Nothing {
    match why.kind() {
        io::ErrorKind::TimedOut => Nothing::Busy,
        _ => Nothing::Damaged,
    }
}

/// The next line.
fn said(mut from: &mut dyn BufRead) -> Result<Said, Nothing> {
    match lines::read(&mut from) {
        Ok(Some(said)) => Ok(said),
        Ok(None) => Err(Nothing::Damaged),
        Err(why) => Err(silent(&why)),
    }
}

/// The next line, which is an answer for docd to give on.
fn inside(from: &mut dyn BufRead) -> Result<Answer, Nothing> {
    match said(from)? {
        Said::Inside(Answer::Nothing(nothing)) => Err(nothing),
        Said::Inside(answer) => Ok(answer),
        Said::Words(_) => Err(Nothing::Damaged),
    }
}

fn pixels(from: &mut dyn BufRead, of: &Picture, side: u32) -> Result<Vec<u8>, Nothing> {
    let bytes = check::picture(of, side).ok_or(Nothing::Damaged)?;
    let mut pixels = exactly(from, bytes)?;
    check::mend(&mut pixels);
    Ok(pixels)
}

fn exactly(from: &mut dyn BufRead, count: usize) -> Result<Vec<u8>, Nothing> {
    let mut bytes = vec![0; count];
    from.read_exact(&mut bytes).map_err(|why| silent(&why))?;
    Ok(bytes)
}
