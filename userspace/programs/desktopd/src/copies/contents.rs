// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What was copied, read from the program that copied it, and the little
//! of it that a list shows.
//!
//! What any of this prints leaves out what was copied: it may be anything
//! that a person has on their screen, and the log is a file.

use std::fmt;
use std::io::{self, PipeReader, Read};
use std::os::fd::AsFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use dukui::clipboard::{ClipboardData, DataKind};
use dukui::format;
use dukui::image::Image;
use dukui::shell::{Bytes, Content, Offer, copied};
use dukui_render::image::probe;
use sysapi::poll::{PollFd, poll};

/// The most bytes that a copy has in all it can be read as, for it to be
/// kept: a photo at its full size, or a long book.
pub const COPY_MOST: usize = 32 << 20;

/// How long a program has to write out what was copied. One that does not
/// close its pipe by then has kept back a part of it.
pub const WRITTEN_WITHIN: Duration = Duration::from_secs(10);

/// How often a read looks whether something else was copied since, which
/// ends it.
const LOOKS_EVERY: Duration = Duration::from_millis(100);

/// How many letters of a line, and lines of a text, a list shows: more than
/// the two lines of a row hold.
const LINE_LETTERS: usize = 160;
const LINES: usize = 2;

/// How many letters of a text the search looks at: a person who seeks a
/// longer one remembers how it begins.
const SOUGHT_LETTERS: usize = 4096;

/// How many files of a list are named in it; the rest are counted.
const FILES_NAMED: usize = 3;

/// How many pixels a small picture has at most: twice what a row has room
/// for, for a screen of two pixels to the point.
const SMALL: (u16, u16) = (300, 124);

/// What was copied, in each way it can be read that is worth keeping. The
/// offers made of it share its bytes.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Contents {
    text: Option<Arc<[u8]>>,
    rich: Option<Arc<[u8]>>,
    picture: Option<Arc<[u8]>>,
    files: Option<Arc<[u8]>>,
}

impl fmt::Debug for Contents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Contents({} bytes)", self.len())
    }
}

impl Contents {
    /// What each kind is, for the window server and for other programs.
    fn parts(&self) -> [(DataKind, &Option<Arc<[u8]>>); 4] {
        [
            (DataKind::Text, &self.text),
            (DataKind::Rich, &self.rich),
            (DataKind::Image, &self.picture),
            (DataKind::Files, &self.files),
        ]
    }

    /// Text and nothing else.
    #[cfg(test)]
    pub(crate) fn of_text(text: &str) -> Contents {
        Contents { text: Some(text.as_bytes().into()), ..Contents::default() }
    }

    /// Puts what was read as `kind`, one bit of [`copied`], in its place,
    /// if that is what it is.
    fn put(&mut self, kind: u32, bytes: Vec<u8>) {
        let reads = match kind {
            copied::PICTURE => probe(&bytes).is_ok(),
            _ => std::str::from_utf8(&bytes).is_ok(),
        };
        if bytes.is_empty() || !reads {
            return;
        }
        let place = match kind {
            copied::TEXT => &mut self.text,
            copied::RICH => &mut self.rich,
            copied::PICTURE => &mut self.picture,
            copied::FILES => &mut self.files,
            _ => return,
        };
        *place = Some(bytes.into());
    }

    /// How many bytes it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parts().iter().filter_map(|(_, bytes)| bytes.as_ref()).map(|bytes| bytes.len()).sum()
    }

    /// Whether there is nothing in it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether it can be pasted as text without its looks.
    #[must_use]
    pub fn has_text(&self) -> bool {
        self.text.is_some()
    }

    /// What a program is offered of it: all, or its text alone if `plain`.
    #[must_use]
    pub fn offer(&self, plain: bool) -> Offer {
        let mut offer = Offer::default();
        for (kind, bytes) in self.parts() {
            let Some(bytes) = bytes.as_ref().filter(|_| !plain || kind == DataKind::Text) else {
                continue;
            };
            let as_each = kind.mimes().iter().map(|mime| (*mime).to_owned());
            offer.contents.extend(
                as_each.map(|mime| Content { mime, bytes: Bytes::Held(Arc::clone(bytes)) }),
            );
        }
        offer
    }

    fn words(part: &Option<Arc<[u8]>>) -> Option<&str> {
        part.as_ref().and_then(|bytes| std::str::from_utf8(bytes).ok())
    }

    /// The files' names, of a list of files.
    fn names(&self) -> Option<Vec<String>> {
        let list = self.files.as_ref()?.to_vec();
        let read = ClipboardData::from_mime(DataKind::Files.mimes()[0], list).ok()?;
        let names = read.as_files()?.into_iter().map(|file| line(&format::file_name(&file.name())));
        let names: Vec<String> = names.collect();
        (!names.is_empty()).then_some(names)
    }
}

/// `line` for a list: cut to a length and without what would move or hide
/// the letters around it.
fn line(line: &str) -> String {
    let hides = |letter: char| {
        letter.is_control() || matches!(letter, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let shown = line.chars().map(|letter| if letter == '\t' { ' ' } else { letter });
    shown.filter(|letter| !hides(*letter)).take(LINE_LETTERS).collect()
}

/// What a list shows of a copy.
#[derive(Clone, PartialEq)]
pub enum Shown {
    /// The first lines of a text that have something in them.
    Text(String),
    /// Text that has only its marked-up form, which nothing is shown of.
    Rich,
    /// A picture, made small if it could be, and how many pixels it has.
    Picture(Option<Small>, (u16, u16)),
    /// The names of the first files, and how many there are.
    Files(Vec<String>, usize),
}

/// A picture made small. Two are one if one was cloned from the other.
#[derive(Clone)]
pub struct Small(pub Image);

impl PartialEq for Small {
    fn eq(&self, other: &Small) -> bool {
        self.0.is_clone_of(&other.0)
    }
}

impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Shown::Text(_) => "Text",
            Shown::Rich => "Rich",
            Shown::Picture(..) => "Picture",
            Shown::Files(..) => "Files",
        })
    }
}

impl Shown {
    /// What is shown of `contents`, whose picture is made small if
    /// `pictures`.
    fn of(contents: &Contents, pictures: bool) -> Shown {
        if let Some(mut names) = contents.names() {
            let count = names.len();
            names.truncate(FILES_NAMED);
            return Shown::Files(names, count);
        }
        if let Some(text) = Contents::words(&contents.text) {
            let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
            let lines: Vec<String> = lines.take(LINES).map(line).collect();
            return Shown::Text(lines.join("\n"));
        }
        let Some(picture) = &contents.picture else { return Shown::Rich };
        let size = probe(picture).map_or((0, 0), |header| (header.width(), header.height()));
        let small = pictures.then(|| Image::decode_within(picture, SMALL.0, SMALL.1).ok());
        Shown::Picture(small.flatten().map(Small), size)
    }
}

/// What came of reading a copy.
#[derive(Clone, PartialEq)]
pub struct Taken {
    /// What was copied.
    pub contents: Arc<Contents>,
    /// What a list shows of it.
    pub shown: Shown,
    /// What the search looks at, in small letters.
    pub sought: String,
}

impl fmt::Debug for Taken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Taken")
            .field("contents", &self.contents)
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

impl Taken {
    /// What is kept of `contents`, whose picture is made small if
    /// `pictures`.
    #[must_use]
    pub fn new(contents: Contents, pictures: bool) -> Taken {
        let shown = Shown::of(&contents, pictures);
        let begin = |words: &str| words.chars().take(SOUGHT_LETTERS).collect::<String>();
        let sought = match &shown {
            Shown::Files(..) => contents.names().map(|names| begin(&names.join("\n"))),
            _ => Contents::words(&contents.text).map(begin),
        };
        let sought = sought.unwrap_or_default().to_lowercase();
        Taken { contents: Arc::new(contents), shown, sought }
    }
}

/// The copy that is being read: its number, and the pipes that its program
/// writes to, each with what it is written as.
#[derive(Debug)]
pub struct Reading {
    /// Its number.
    pub number: u32,
    /// The pipes, with one bit of [`copied`] each.
    pub pipes: Vec<(u32, PipeReader)>,
    /// The number of the copy that is wanted, which ends the read of any
    /// other.
    pub wanted: Arc<AtomicU32>,
}

/// One pipe of a [`Reading`], with what came through it.
struct Pipe {
    kind: u32,
    reader: PipeReader,
    bytes: Vec<u8>,
}

impl Reading {
    /// Reads all that comes within `within`: what the program wrote to its
    /// end. A copy of more than [`COPY_MOST`] bytes is not kept, and
    /// neither is one that is not the last any more. It waits, and is not
    /// for the thread that draws.
    #[must_use]
    pub fn read(self, within: Duration) -> Option<Contents> {
        let until = Instant::now() + within;
        let mut contents = Contents::default();
        let mut left = COPY_MOST;
        let empty = |(kind, reader)| Pipe { kind, reader, bytes: Vec::new() };
        let mut pipes: Vec<Pipe> = self.pipes.into_iter().map(empty).collect();
        while !pipes.is_empty() {
            let rest = until.saturating_duration_since(Instant::now());
            if self.wanted.load(Ordering::Relaxed) != self.number {
                return None;
            }
            if rest.is_zero() {
                break;
            }
            // From the last, so that taking one away moves none still to come.
            for at in ready(&pipes, rest.min(LOOKS_EVERY)).into_iter().rev() {
                match step(&mut pipes[at], &mut left) {
                    Step::More => {}
                    Step::TooMuch => return None,
                    Step::Ended => {
                        let Pipe { kind, bytes, .. } = pipes.swap_remove(at);
                        contents.put(kind, bytes);
                    }
                    Step::Failed => drop(pipes.swap_remove(at)),
                }
            }
        }
        (!contents.is_empty()).then_some(contents)
    }
}

/// Waits `within` for any of `pipes` to have something to read, or its end,
/// and says which do.
fn ready(pipes: &[Pipe], within: Duration) -> Vec<usize> {
    let mut fds: Vec<PollFd<'_>> =
        pipes.iter().map(|pipe| PollFd::new(pipe.reader.as_fd(), libc::POLLIN)).collect();
    // A wait that a signal ended is begun again until the time is over.
    match poll(&mut fds, Some(within)) {
        Ok(count) if count > 0 => {
            fds.iter().enumerate().filter(|(_, fd)| fd.revents() != 0).map(|(at, _)| at).collect()
        }
        _ => Vec::new(),
    }
}

/// What one read from a pipe came to.
enum Step {
    More,
    Ended,
    TooMuch,
    Failed,
}

/// Reads what is ready in `pipe`, of which `left` bytes still fit.
fn step(pipe: &mut Pipe, left: &mut usize) -> Step {
    // A few pages of what a pipe holds.
    let mut part = [0; 16 << 10];
    match pipe.reader.read(&mut part) {
        Ok(0) => Step::Ended,
        Ok(count) if count > *left => Step::TooMuch,
        Ok(count) => {
            *left -= count;
            pipe.bytes.extend_from_slice(&part[..count]);
            Step::More
        }
        Err(why) if why.kind() == io::ErrorKind::Interrupted => Step::More,
        Err(_) => Step::Failed,
    }
}
