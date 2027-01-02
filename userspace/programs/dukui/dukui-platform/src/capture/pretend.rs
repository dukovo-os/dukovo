// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Captures of nothing that is on a screen, for an app with no window server
//! to ask: a test's, and one in the window of `dukovo preview`. Each source
//! is a pattern that moves with every frame.
//!
//! They keep the window server's rules: an app has two frames at the most, a
//! token counts once, and Stop forgets it.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::{Asks, Frame, How, Kind, Link, Memory, Pointer, Reason, SharedMemory, Told, Wants};

/// How many bytes a pixel has.
const PIXEL: usize = 4;

/// The side of the pattern's squares, in pixels, and how far they move with
/// each frame.
const SQUARE: u32 = 16;
const STEP: u32 = 4;

/// The app's end of a capture that somebody else answers.
#[derive(Debug, Default)]
pub struct End {
    released: Mutex<Vec<u32>>,
    stopped: AtomicBool,
}

impl End {
    /// The frames the app gave back since this was asked last.
    #[must_use]
    pub fn take_released(&self) -> Vec<u32> {
        std::mem::take(&mut self.released.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Whether the app is done with it.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

impl Link for End {
    fn release(&self, number: u32) {
        self.released.lock().unwrap_or_else(PoisonError::into_inner).push(number);
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }
}

/// A capture that an app asked for, and its end of it.
#[derive(Clone, Debug)]
pub struct Asked {
    /// The number the app asked with.
    pub id: u32,
    /// What it asked for.
    pub wants: Wants,
    /// Its end.
    pub end: Arc<End>,
}

/// What is captured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// What kind it is.
    pub kind: Kind,
    /// Its name, of which its pattern has its colors.
    pub name: String,
    /// Its width and height in pixels.
    pub size: (u32, u32),
}

impl Source {
    /// One of the kind `kind` with the name `name`, as large as those that
    /// nobody gives a size are.
    #[must_use]
    pub fn new(kind: Kind, name: &str) -> Source {
        let size = if kind == Kind::Screen { (640, 360) } else { (320, 200) };
        Source { kind, name: name.to_owned(), size }
    }

    /// Draws its `count`th frame: squares in two colors of its own, which
    /// move to the left.
    fn draw(&self, count: u32) -> Vec<u8> {
        // The name in 32 bits, by FNV-1a, so each has its colors.
        let hash = |hash: u32, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        let [one, two, three, four] = self.name.bytes().fold(0x811c_9dc5, hash).to_le_bytes();
        let inks = [[one | 128, two, three, 255], [two, three | 128, four, 255]];
        let (width, height) = self.size;
        let ink = |x: u32, y: u32| {
            inks[((x + count.wrapping_mul(STEP)) / SQUARE + y / SQUARE) as usize % inks.len()]
        };
        (0..height).flat_map(|y| (0..width).flat_map(move |x| ink(x, y))).collect()
    }
}

/// The two buffers of a capture.
struct Buffers(Mutex<Vec<u8>>);

impl fmt::Debug for Buffers {
    /// Not the pixels, of which there are many.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Buffers").finish_non_exhaustive()
    }
}

impl Memory for Buffers {
    fn read(&self, into: &mut [u8], from: u64) -> io::Result<()> {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let from = usize::try_from(from).map_err(io::Error::other)?;
        let asked = from.checked_add(into.len()).and_then(|to| bytes.get(from..to));
        into.copy_from_slice(asked.ok_or(io::ErrorKind::UnexpectedEof)?);
        Ok(())
    }
}

/// The captures of an app. What it is told of each comes with the number it
/// asked with.
#[derive(Debug, Default)]
pub struct Captures {
    /// Those of which frames come.
    running: Vec<Running>,
    /// What each token that still counts stands for.
    tokens: BTreeMap<String, Source>,
    /// How many tokens were given.
    given: u64,
}

impl Captures {
    /// Begins the capture `asked` of `source`, with its first frame at
    /// `time_ns`.
    pub fn begin(&mut self, asked: Asked, source: Source, time_ns: u64) -> Vec<(u32, Told)> {
        let id = asked.id;
        let one = matches!(&asked.wants, Wants::Pick(Asks { how: How::Picture, .. }));
        let mut token = String::new();
        if !one {
            self.given += 1;
            token = format!("{:064x}", self.given);
            self.tokens.insert(token.clone(), source.clone());
        }
        let (width, height) = source.size;
        let bytes = vec![0; 2 * width as usize * height as usize * PIXEL];
        let buffers = Arc::new(Buffers(Mutex::new(bytes)));
        let mut told = vec![
            Told::Chosen { source: source.kind, token },
            Told::Memory(SharedMemory(buffers.clone())),
        ];
        let mut running =
            Running { asked, source, buffers, with_app: [None; 2], count: 0, at_ns: 0 };
        told.extend(running.next(time_ns));
        if one {
            told.push(Told::Ended(Reason::Done));
        } else {
            self.running.push(running);
        }
        told.into_iter().map(|told| (id, told)).collect()
    }

    /// Goes on with what the token of `asked` stands for, if it still counts.
    pub fn again(&mut self, asked: Asked, time_ns: u64) -> Vec<(u32, Told)> {
        let Wants::Again { token, .. } = &asked.wants else { return Vec::new() };
        match self.tokens.remove(token) {
            Some(source) => self.begin(asked, source, time_ns),
            None => vec![(asked.id, Told::Ended(Reason::Gone))],
        }
    }

    /// Has each show its next frame at `time_ns`, where the app left room for
    /// one. One that is `paced` waits as long as the rate its app asked for
    /// has it wait.
    pub fn go_on(&mut self, time_ns: u64, paced: bool) -> Vec<(u32, Told)> {
        self.running.retain(|running| !running.asked.end.is_stopped());
        let next = |running: &mut Running| {
            let id = running.asked.id;
            let told =
                if paced && !running.is_due(time_ns) { Vec::new() } else { running.next(time_ns) };
            told.into_iter().map(move |told| (id, told))
        };
        self.running.iter_mut().flat_map(next).collect()
    }

    /// Ends every one for `reason`, and forgets the tokens.
    pub fn end(&mut self, reason: Reason) -> Vec<(u32, Told)> {
        self.tokens.clear();
        let running = std::mem::take(&mut self.running).into_iter();
        let lasts = running.filter(|running| !running.asked.end.is_stopped());
        lasts.map(|running| (running.asked.id, Told::Ended(reason))).collect()
    }

    /// How many the app has frames of.
    #[must_use]
    pub fn running(&self) -> usize {
        self.running.iter().filter(|running| !running.asked.end.is_stopped()).count()
    }
}

/// One of which frames come.
#[derive(Debug)]
struct Running {
    asked: Asked,
    source: Source,
    buffers: Arc<Buffers>,
    /// The frame that the app has in each buffer.
    with_app: [Option<u32>; 2],
    /// How many frames there were, and when the last showed.
    count: u32,
    at_ns: u64,
}

impl Running {
    /// Whether the rate its app asked for lets it show a frame at `time_ns`.
    fn is_due(&self, time_ns: u64) -> bool {
        let (Wants::Pick(Asks { max_rate, .. }) | Wants::Again { max_rate, .. }) =
            &self.asked.wants;
        let apart = 1_000_000_000_u64.checked_div(u64::from(*max_rate)).unwrap_or(0);
        time_ns >= self.at_ns + apart
    }

    /// Draws the next frame at `time_ns`, if the app left a buffer free, and
    /// returns what the app is told of it.
    fn next(&mut self, time_ns: u64) -> Vec<Told> {
        let released = self.asked.end.take_released();
        for with_app in &mut self.with_app {
            with_app.take_if(|number| released.contains(number));
        }
        let Some(at) = self.with_app.iter().position(Option::is_none) else { return Vec::new() };
        self.count += 1;
        self.at_ns = time_ns;
        self.with_app[at] = Some(self.count);
        let pixels = self.source.draw(self.count);
        let offset = at * pixels.len();
        let mut bytes = self.buffers.0.lock().unwrap_or_else(PoisonError::into_inner);
        bytes[offset..offset + pixels.len()].copy_from_slice(&pixels);
        let (width, height) = self.source.size;
        let mut told = vec![Told::Changed([0, 0, width, height])];
        let pointer = match &self.asked.wants {
            Wants::Pick(Asks { pointer, .. }) | Wants::Again { pointer, .. } => *pointer,
        };
        if pointer == Pointer::Beside {
            told.push(Told::Pointer(Some((self.count.cast_signed(), 0))));
        }
        told.push(Told::Frame(Frame {
            number: self.count,
            offset: u32::try_from(offset).unwrap_or(u32::MAX),
            size: self.source.size,
            stride: width * PIXEL as u32,
            time_ns,
        }));
        told
    }
}
