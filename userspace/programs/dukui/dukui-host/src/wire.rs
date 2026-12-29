// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pipe between an app that is previewed and the window that shows it.
//!
//! The app is a program of its own: what it does wrong ends it and not the
//! preview, and the next build runs beside it. It reads its standard input
//! and writes its standard output, which it keeps from what it prints
//! ([`sysapi::output`]). Each way is a row of messages: the length in four
//! bytes, a kind in one, and what it says, as JSON or, for a picture, as
//! its changed pixels. The app greets first with [`GREETING`], since the
//! program that runs previews is a test program, whose harness prints
//! lines of its own before the app begins.
//!
//! The other side is a program that may be broken, so nothing it says is
//! taken for true: every length has a bound, and a picture's rectangles lie
//! within it.

use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;

use dukui_platform::Rect;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::desk::{Input, News};
use crate::game::{Game, Plays};
use crate::paint::Picture;
use crate::server::ROOM_MOST;
use crate::shown::Shown;

/// What the app writes before its first message.
pub const GREETING: &[u8] = b"\x02dukovo-preview 1\n";

/// How much a test harness may print before the greeting.
const BEFORE_MOST: u64 = 64 * 1024;

/// The longest message that is no picture: a copied picture is the largest
/// thing said so.
const WORDS_MOST: usize = 64 * 1024 * 1024;

/// The longest picture: the largest there is.
const PIXELS_MOST: usize = (ROOM_MOST as usize).pow(2) * 4 + 1024;

/// How many rectangles of a picture are another at most.
const RECTS_MOST: u32 = 64;

/// The kinds of messages.
const WORDS: u8 = 1;
const PICTURE: u8 = 2;

/// What the window tells the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Tell {
    /// The person did this in the picture. The look comes with
    /// [`Tell::Shown`] alone.
    Input(Input),
    /// The preview is shown with this from now on.
    Shown(Box<Shown>),
    /// The last picture was shown, and the next may come.
    Painted,
    /// These files of the project are others now, and are read again: words,
    /// icons, pictures.
    Reread(Vec<PathBuf>),
    /// The developer answered the permission question that is open.
    Answer {
        /// The question's number.
        question: u64,
        /// Whether the person would allow it.
        allow: bool,
        /// Whether it is allowed this once.
        once: bool,
    },
    /// The person pressed the notification with this ID, or its button of
    /// that number.
    Pressed {
        /// The notification.
        id: String,
        /// The button.
        button: Option<usize>,
    },
    /// The developer wants something of the element at this place of the
    /// picture, in its pixels, or with no place of the one with the focus.
    Element {
        /// Where, across and down.
        at: Option<(f64, f64)>,
        /// What.
        wants: Wants,
    },
    /// The developer wants this of the game that shows.
    Game(Plays),
    /// The app is to write what it recorded so far into this file.
    Save(PathBuf),
    /// The app is to play this recording, before anything of it shows. This
    /// comes before the first [`Tell::Shown`]. It answers [`Say::Played`] and
    /// waits.
    Play(PathBuf),
    /// The app is to play the recording in this file up to this step and
    /// show how it was then, and do nothing else: it is a copy, beside the
    /// app that asked for it ([`Say::Past`]). This comes before the first
    /// [`Tell::Shown`], in place of [`Tell::Play`]. It answers
    /// [`Say::Played`] once it shows, and waits for nobody.
    Past {
        /// The recording.
        file: PathBuf,
        /// The step it stands after.
        step: u64,
    },
    /// The copy the app asked for ([`Say::Past`]) shows, and how far it was
    /// played, as in its [`Say::Played`].
    PastShows {
        /// How many steps were played.
        kept: u64,
        /// Why no more were.
        stopped: Option<String>,
        /// The step after which it is known to have gone another way.
        differs: Option<u64>,
    },
    /// The person closed the copy.
    PastClosed,
    /// The copy could not be shown, and why, as a sentence with no period.
    PastFailed(String),
    /// The one before it has ended: the app that played its recording takes
    /// over its files as they are, and shows.
    TakeOver,
    /// The app is to end, as if its last window closed.
    End,
}

/// What the developer wants of an element of the app ([`Tell::Element`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wants {
    /// It is shown in the app's inspector.
    Inspector,
    /// Where the app's code makes it: [`Say::Made`].
    Code,
    /// What it is in, from the window on: [`Say::Path`].
    Path,
}

/// A notification an app shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// Its ID, by which a later one takes its place.
    pub id: String,
    /// Its title.
    pub title: String,
    /// What it says.
    pub body: String,
    /// The words of its buttons.
    pub buttons: Vec<String>,
}

/// What the app tells the window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Say {
    /// Something of its windows changed.
    News(News),
    /// It shows a notification.
    Notice(Notice),
    /// It took the notification with this ID back.
    NoticeGone(String),
    /// It asks for a permission.
    Asks {
        /// The question's number.
        question: u64,
        /// The permission's name, as in the manifest.
        permission: String,
        /// Why, in the app's words.
        reason: String,
    },
    /// It wrote what it recorded into the file it was told: so many steps.
    Saved {
        /// How many steps of the person's it holds.
        steps: u64,
    },
    /// It could not write it, and why.
    NotSaved(String),
    /// It played the recording.
    Played {
        /// How many steps were played.
        kept: u64,
        /// How many there are.
        steps: u64,
        /// Why the rest was not, as a sentence with no period: "`AddNote`
        /// takes one thing more". With no step at all, the recording is
        /// none of this app's, which starts afresh.
        stopped: Option<String>,
        /// The step after which the app is known to have gone another way
        /// than it did then.
        differs: Option<u64>,
    },
    /// Its inspector asks for a copy of the app that shows how it was after
    /// this step of the recording in this file ([`Tell::Past`]), in a window
    /// of its own. It takes the place of the one there is once it shows; of
    /// several asked for meanwhile, the last counts.
    Past {
        /// The recording, which may have more steps by the time it is read.
        file: PathBuf,
        /// The step.
        step: u64,
    },
    /// The copy is asked for no more.
    PastEnd,
    /// Its inspector asks for a test in the app's project that plays the
    /// recording in this file.
    Test {
        /// The recording, up to the step and no further. It is another once
        /// the next test is asked for.
        file: PathBuf,
        /// The step it ends with.
        step: u64,
    },
    /// Where its code makes the element asked for ([`Wants::Code`]).
    Made {
        /// The file, as the compiler names it.
        file: PathBuf,
        /// The line, from 1.
        line: u32,
        /// The column, from 1.
        column: u32,
    },
    /// What the element asked for is in ([`Wants::Path`]), as one line.
    Path(String),
    /// There is no element where one was asked for.
    NoElement,
    /// It shows a game, which is so with this frame; or none any more.
    Game(Option<Box<Game>>),
}

impl Say {
    /// How many bytes it is as a message: a copy of a picture has as many as
    /// one may have, and all else is short.
    #[must_use]
    pub fn size(&self) -> usize {
        struct Count(usize);

        impl Write for Count {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0 += bytes.len();
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let mut count = Count(0);
        // Nothing is written that could fail, and it was read as this.
        let _ = serde_json::to_writer(&mut count, self);
        count.0
    }

    /// Whether nothing is lost when this is said and `before`, which was not
    /// said yet, never is: of the steps the inspector goes through and of a
    /// game's frames the last alone is shown, and a notification takes the
    /// place of the one before it.
    #[must_use]
    pub fn replaces(&self, before: &Say) -> bool {
        match (self, before) {
            (Say::Past { .. } | Say::PastEnd, Say::Past { .. } | Say::PastEnd)
            | (Say::Game(_), Say::Game(_)) => true,
            (Say::Notice(Notice { id, .. }) | Say::NoticeGone(id), Say::Notice(before)) => {
                *id == before.id
            }
            (Say::NoticeGone(id), Say::NoticeGone(before)) => id == before,
            _ => false,
        }
    }
}

/// What a picture's message holds: the pixels that are another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Painted {
    /// The picture's width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Where it changed.
    pub changed: Vec<Rect>,
    /// The rows of each rectangle, one after the other: BGRA in native-endian
    /// words, as bytes.
    pixels: Vec<u8>,
}

impl Painted {
    /// Puts what changed into `picture`, the whole one as it was, which is
    /// made anew when the picture has another size.
    pub fn put(&self, picture: &mut Vec<u32>) {
        let whole = self.width as usize * self.height as usize;
        if picture.len() != whole {
            picture.clear();
            picture.resize(whole, 0);
        }
        let mut words = self.pixels.as_chunks::<4>().0.iter();
        for rect in &self.changed {
            for y in rect.y..rect.y + rect.height {
                let from = (y * self.width + rect.x) as usize;
                let row = &mut picture[from..from + rect.width as usize];
                for (pixel, word) in row.iter_mut().zip(&mut words) {
                    *pixel = u32::from_ne_bytes(*word);
                }
            }
        }
    }
}

/// What came from the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// Words.
    Said(Say),
    /// A picture.
    Painted(Painted),
}

/// The end of the pipe that messages go into.
#[derive(Debug)]
pub struct Sender<W: Write> {
    to: W,
}

impl<W: Write> Sender<W> {
    /// Sends to `to`, which is written to in whole messages.
    pub fn new(to: W) -> Sender<W> {
        Sender { to }
    }

    /// Says that messages come from here on.
    ///
    /// # Errors
    ///
    /// When the other side is gone.
    pub fn greet(&mut self) -> io::Result<()> {
        self.to.write_all(GREETING)?;
        self.to.flush()
    }

    /// Tells the app `told`. What is longer than a message may be, which only
    /// something copied is, is left out, and standard error says so.
    ///
    /// # Errors
    ///
    /// When the other side is gone.
    pub fn tell(&mut self, told: &Tell) -> io::Result<()> {
        self.words(told)
    }

    /// Says `said` to the window, as [`Sender::tell`] does.
    ///
    /// # Errors
    ///
    /// When the other side is gone.
    pub fn say(&mut self, said: &Say) -> io::Result<()> {
        self.words(said)
    }

    fn words(&mut self, message: &impl Serialize) -> io::Result<()> {
        let mut bytes = vec![0; 5];
        serde_json::to_writer(&mut bytes, message)?;
        let length = bytes.len() - 4;
        if length > WORDS_MOST {
            eprintln!("What was copied is too large to go between the preview and its app.");
            return Ok(());
        }
        bytes[..4].copy_from_slice(&word(length).to_le_bytes());
        bytes[4] = WORDS;
        self.to.write_all(&bytes)?;
        self.to.flush()
    }

    /// Sends what is another in `picture`.
    ///
    /// # Errors
    ///
    /// When the other side is gone.
    pub fn picture(&mut self, picture: &Picture<'_>) -> io::Result<()> {
        let rows = |rect: &Rect| (rect.y..rect.y + rect.height, rect.x, rect.width);
        let area: usize =
            picture.changed.iter().map(|r| r.width as usize * r.height as usize).sum();
        let mut bytes = Vec::with_capacity(17 + 16 * picture.changed.len() + 4 * area);
        let length = bytes.capacity() - 4;
        bytes.extend(word(length).to_le_bytes());
        bytes.push(PICTURE);
        let counted = word(picture.changed.len());
        for number in [picture.width, picture.height, counted] {
            bytes.extend(number.to_le_bytes());
        }
        for rect in &picture.changed {
            for number in [rect.x, rect.y, rect.width, rect.height] {
                bytes.extend(number.to_le_bytes());
            }
        }
        for (lines, x, width) in picture.changed.iter().map(rows) {
            for y in lines {
                let from = (y * picture.width + x) as usize;
                let row = &picture.pixels[from..from + width as usize];
                bytes.extend(row.iter().flat_map(|pixel| pixel.to_ne_bytes()));
            }
        }
        self.to.write_all(&bytes)?;
        self.to.flush()
    }
}

/// A length as four bytes hold it. Every message is shorter than that.
fn word(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

/// The end of the pipe that messages come out of.
#[derive(Debug)]
pub struct Receiver<R: BufRead> {
    from: R,
}

impl<R: BufRead> Receiver<R> {
    /// Hears what comes from `from`.
    pub fn new(from: R) -> Receiver<R> {
        Receiver { from }
    }

    /// Passes over what the program printed before its greeting, and gives
    /// it. None when it ended without one.
    ///
    /// # Errors
    ///
    /// When the pipe fails, or the program printed on and on.
    pub fn greeting(&mut self) -> io::Result<Option<Vec<u8>>> {
        let mut before = Vec::new();
        let mut most = (&mut self.from).take(BEFORE_MOST);
        while most.read_until(b'\n', &mut before)? > 0 {
            if before.ends_with(GREETING) {
                before.truncate(before.len() - GREETING.len());
                return Ok(Some(before));
            }
        }
        if most.limit() == 0 { Err(broken("no greeting came")) } else { Ok(None) }
    }

    /// The next thing the window tells the app, or none once it is gone.
    ///
    /// # Errors
    ///
    /// When the pipe fails, or what came is no message.
    pub fn told(&mut self) -> io::Result<Option<Tell>> {
        let Some((kind, bytes)) = self.message()? else { return Ok(None) };
        if kind == WORDS { read(&bytes).map(Some) } else { Err(broken("a kind it has not")) }
    }

    /// The next thing the app says, or none once it is gone.
    ///
    /// # Errors
    ///
    /// As [`Receiver::told`].
    pub fn heard(&mut self) -> io::Result<Option<Heard>> {
        let Some((kind, bytes)) = self.message()? else { return Ok(None) };
        match kind {
            WORDS => read(&bytes).map(|said| Some(Heard::Said(said))),
            PICTURE => painted(&bytes).map(|painted| Some(Heard::Painted(painted))),
            _ => Err(broken("a kind it has not")),
        }
    }

    fn message(&mut self) -> io::Result<Option<(u8, Vec<u8>)>> {
        // The other side goes between two messages, or in the middle of one.
        if self.from.fill_buf()?.is_empty() {
            return Ok(None);
        }
        let mut head = [0; 5];
        self.from.read_exact(&mut head)?;
        let [a, b, c, d, kind] = head;
        let length = u32::from_le_bytes([a, b, c, d]) as usize;
        let most = if kind == PICTURE { PIXELS_MOST } else { WORDS_MOST };
        let Some(length) = length.checked_sub(1).filter(|length| *length <= most) else {
            return Err(broken("a length it cannot have"));
        };
        let mut bytes = Vec::new();
        let read = (&mut self.from).take(length as u64).read_to_end(&mut bytes)?;
        if read < length {
            Err(io::ErrorKind::UnexpectedEof.into())
        } else {
            Ok(Some((kind, bytes)))
        }
    }
}

fn read<T: DeserializeOwned>(bytes: &[u8]) -> io::Result<T> {
    serde_json::from_slice(bytes).map_err(|error| broken(&error.to_string()))
}

/// The picture's message that `bytes` is, if its rectangles lie within it
/// and all their pixels came.
fn painted(bytes: &[u8]) -> io::Result<Painted> {
    let (words, _) = bytes.as_chunks::<4>();
    let mut numbers = words.iter().map(|word| u32::from_le_bytes(*word));
    let mut next = || numbers.next().ok_or_else(|| broken("a picture without its size"));
    let (width, height, count) = (next()?, next()?, next()?);
    if width.max(height) > ROOM_MOST || count > RECTS_MOST {
        return Err(broken("a picture of a size it cannot have"));
    }
    let mut changed = Vec::new();
    let mut area = 0;
    for _ in 0..count {
        let rect = Rect { x: next()?, y: next()?, width: next()?, height: next()? };
        let within =
            |at: u32, length: u32, most: u32| at.checked_add(length).is_some_and(|end| end <= most);
        if !within(rect.x, rect.width, width) || !within(rect.y, rect.height, height) {
            return Err(broken("pixels outside its picture"));
        }
        area += rect.width as usize * rect.height as usize;
        changed.push(rect);
    }
    let head = 12 + 16 * changed.len();
    if bytes.len() - head != 4 * area {
        return Err(broken("a picture without all its pixels"));
    }
    let mut pixels = bytes.to_vec();
    pixels.drain(..head);
    Ok(Painted { width, height, changed, pixels })
}

/// The error of a program that says something no app says.
fn broken(what: &str) -> io::Error {
    let words = format!("the preview's app sent a message that does not read: {what}");
    io::Error::new(io::ErrorKind::InvalidData, words)
}

#[cfg(test)]
mod tests;
