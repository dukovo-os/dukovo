// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture of the screen that an AI client asked the person for (ADR 1271).
//!
//! The client only asks. The person says yes on a card, marks a part, a
//! window or a screen themselves, looks at the very picture on a second card,
//! and sends it or not. windowd gives it to actionsd then, for that one call,
//! and to nobody before: until the press on Send it is in windowd alone. It is
//! none of the person's own pictures, so no file of it is written and their
//! clipboard does not have it.
//!
//! [`Pictures`] holds the calls that wait for one, in their order, and how far
//! the first of them is. `desktop/asked_picture.rs` does each step on the
//! screen. A call ends without a picture when the person leaves the marking,
//! does not send it or answers nothing, when the screen locks, when the client
//! or actionsd goes, and when the person stops the clients
//! ([`super::stop`]).
//!
//! What is never in the picture is [`crate::scene::leave_out`]'s to say
//! ([`For::Client`](crate::scene::leave_out::For::Client)).

use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{self, PipeReader};
use std::os::fd::{AsFd as _, AsRawFd as _, BorrowedFd};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use smithay::reexports::wayland_server::backend::protocol::Argument;
use sysapi::memory::MemoryFile;
use window_frame::consent::Icon;
use window_protocols::consent::{PICTURE_MOST, object};
use window_protocols::shell::Acted;

use super::Consents;
use super::words::short;
use crate::cards::{Answer, Button, Id, Part, Sheet, Told, Words};
use crate::log;
use crate::screen_picture::saving::encoded;
use crate::screen_picture::taking::Pixels;
use crate::screens::scale_down;

/// How many calls may wait for a picture at once: the person marks one after
/// the other, and a client that wants more than one at a time is told no.
pub const WANTED_MOST: usize = 4;

/// How long after their yes the person can still be asked to mark, when
/// something else came in front: later than that they do not expect it.
pub const MARKS_WITHIN: Duration = Duration::from_secs(60);

/// How long the longer side of a picture may be, in pixels. A larger one is
/// made smaller: letters stay legible, and an answer has room for it.
const SIDE_MOST: u32 = 2000;

/// How long the longer side is of what the card shows: more than a card is
/// wide on any screen.
const SHOWN_MOST: u32 = 1600;

/// The places of the buttons under the picture.
const SEND: usize = 0;
const AGAIN: usize = 1;

/// A picture that the person marked, made ready to be sent.
#[derive(Clone, Debug)]
pub struct Made {
    /// The file.
    png: Arc<Vec<u8>>,
    /// The width and height of the picture in it.
    size: (u32, u32),
    /// What the card shows of it: all of it, and smaller where it is large.
    shows: Arc<Pixels>,
    /// How many windows are a plate in it.
    left_out: usize,
}

/// How large a picture of `size` is once neither side is longer than `most`.
fn within(size: (u32, u32), most: u32) -> (u32, u32) {
    let longer = size.0.max(size.1).max(1);
    if longer <= most {
        return size;
    }
    // Neither is more than `most`, which is a u32.
    let side = |side: u32| (u64::from(side) * u64::from(most) / u64::from(longer)).max(1) as u32;
    (side(size.0), side(size.1))
}

/// `pixels` with no side longer than `most`.
fn smaller(mut pixels: Pixels, most: u32) -> Pixels {
    let (from, to) = (pixels.size, within(pixels.size, most));
    if from == to {
        return pixels;
    }
    let cells = Cell::from_mut(&mut pixels.bytes[..]).as_slice_of_cells();
    Pixels { size: to, bytes: scale_down(cells, from.0 as usize * 4, from, to) }
}

impl Made {
    /// The picture `pixels`, in which `left_out` windows are a plate, as the
    /// client is to have it.
    ///
    /// # Errors
    ///
    /// What the encoder fails with.
    fn of(pixels: Pixels, left_out: usize) -> io::Result<Made> {
        let mut pixels = smaller(pixels, SIDE_MOST);
        let mut png = encoded(&pixels)?;
        while png.len() > PICTURE_MOST {
            let half = pixels.size.0.max(pixels.size.1) / 2;
            pixels = smaller(pixels, half.max(1));
            png = encoded(&pixels)?;
        }
        let size = pixels.size;
        let shows = Arc::new(smaller(pixels, SHOWN_MOST));
        Ok(Made { png: Arc::new(png), size, shows, left_out })
    }

    /// The card that asks whether the client called `name` gets it.
    pub fn sheet(&self, name: &str) -> Sheet {
        let name = short(name);
        let asks = Words::new().say("Send this picture to ").name(&name).say("?");
        let mut parts =
            vec![Part::Sentence(asks), Part::Picture { shows: self.shows.clone(), of: self.size }];
        let quiet = |words: &str| Part::Quiet(Words::new().say(words));
        match self.left_out {
            0 => {}
            1 => parts.push(quiet("1 window is left out of it.")),
            count => parts.push(quiet(&format!("{count} windows are left out of it."))),
        }
        let says = " has seen nothing of it yet.";
        parts.push(Part::Quiet(Words::new().name(&name).say(says)));
        Sheet {
            about: "The desktop",
            locked: false,
            icon: Icon::Client,
            parts,
            buttons: vec![
                Button::yes("Send"),
                Button::no("Choose again\u{2026}"),
                Button::no("Don't send"),
            ],
            default: 2,
            takes_key: false,
        }
    }
}

/// A picture that a thread of its own makes ready, since that takes longer
/// than a frame may wait. The thread ends with it.
#[derive(Debug)]
struct Making {
    made: Receiver<io::Result<Made>>,
    /// Hangs up once the thread is done.
    woken: PipeReader,
}

impl Making {
    fn start(pixels: Pixels, left_out: usize) -> io::Result<Making> {
        let (says, made) = mpsc::channel();
        let (woken, wake) = io::pipe()?;
        let run = move || {
            // Nobody hears of one that was given up.
            let _ = says.send(Made::of(pixels, left_out));
            drop(wake);
        };
        std::thread::Builder::new().name("client's picture".to_owned()).spawn(run)?;
        Ok(Making { made, woken })
    }

    /// The picture, or why there is none, once it is known.
    fn take(&self) -> Option<io::Result<Made>> {
        match self.made.try_recv() {
            Ok(made) => Some(made),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(io::Error::other("the thread ended"))),
        }
    }
}

/// How far a call is with its picture.
#[derive(Debug)]
enum Stage {
    /// The person is to mark it, once nothing else is in front.
    Waits,
    /// They mark it.
    Marks,
    /// It is made ready.
    Making(Making),
    /// It is ready, and its card is to come.
    Ready(Made),
    /// They look at it, on this card.
    Shows(Id, Made),
}

/// A call that the person said they would choose a picture for.
#[derive(Debug)]
struct Wanted {
    /// What desktopd and actionsd know the call by.
    serial: u32,
    /// The client's number.
    client: u32,
    /// What it is called.
    name: String,
    /// When the person said so, or was asked to mark again.
    since: Duration,
    stage: Stage,
}

/// A call that is over, for desktopd to hear.
#[derive(Debug, PartialEq, Eq)]
pub struct Over {
    pub serial: u32,
    pub outcome: Acted,
    /// The card that is to go with it, if one shows or waits.
    pub card: Option<Id>,
}

/// The calls that wait for a picture.
#[derive(Debug, Default)]
pub struct Pictures {
    /// The first is the one the person is at.
    wanted: VecDeque<Wanted>,
    over: Vec<Over>,
}

impl Pictures {
    /// The call `serial` of the client `client`, called `name`, waits for a
    /// picture from `now` on. Returns whether there is room for it.
    pub fn want(&mut self, serial: u32, (client, name): (u32, &str), now: Duration) -> bool {
        if self.wanted.len() >= WANTED_MOST {
            return false;
        }
        let name = name.to_owned();
        self.wanted.push_back(Wanted { serial, client, name, since: now, stage: Stage::Waits });
        true
    }

    /// Ends `wanted` with no picture, for `outcome`.
    fn end(&mut self, wanted: &Wanted, outcome: Acted) {
        let card = match wanted.stage {
            Stage::Shows(card, _) => Some(card),
            _ => None,
        };
        self.over.push(Over { serial: wanted.serial, outcome, card });
    }

    /// The person gives no picture for the call that they are at.
    pub fn declined(&mut self) {
        if let Some(wanted) = self.wanted.pop_front() {
            self.end(&wanted, Acted::Declined);
        }
    }

    /// The client `client` is gone, and its calls with it.
    pub fn forget(&mut self, client: u32) {
        while let Some(at) = self.wanted.iter().position(|wanted| wanted.client == client)
            && let Some(wanted) = self.wanted.remove(at)
        {
            self.end(&wanted, Acted::Refused);
        }
    }

    /// No call gets a picture any more.
    pub fn empty(&mut self) {
        while let Some(wanted) = self.wanted.pop_front() {
            self.end(&wanted, Acted::Refused);
        }
    }

    /// The calls that are over since this was asked last.
    pub fn take_over(&mut self) -> Vec<Over> {
        std::mem::take(&mut self.over)
    }

    /// What the client is called that the person is to mark a picture for now,
    /// at `now`. One that they said yes to too long ago is over.
    pub fn next_to_mark(&mut self, now: Duration) -> Option<&str> {
        while let Some(first) = self.wanted.front()
            && matches!(first.stage, Stage::Waits)
            && now.saturating_sub(first.since) > MARKS_WITHIN
        {
            self.declined();
        }
        let first = self.wanted.front()?;
        matches!(first.stage, Stage::Waits).then_some(&*first.name)
    }

    /// The person marks now for the call that they are at.
    pub fn marks_now(&mut self) {
        if let Some(first) = self.wanted.front_mut() {
            first.stage = Stage::Marks;
        }
    }

    /// Whether the person marks for a call.
    pub fn marks(&self) -> bool {
        self.wanted.front().is_some_and(|first| matches!(first.stage, Stage::Marks))
    }

    /// The person marked `pixels`, in which `left_out` windows are a plate.
    /// Without a marking for a call nothing becomes of them.
    pub fn marked(&mut self, pixels: Pixels, left_out: usize) {
        if !self.marks() {
            return;
        }
        match (Making::start(pixels, left_out), self.wanted.front_mut()) {
            (Ok(making), Some(first)) => first.stage = Stage::Making(making),
            (Err(why), _) => self.failed(&why),
            (Ok(_), None) => {}
        }
    }

    fn failed(&mut self, why: &io::Error) {
        log::say(&format!("clients: the picture that the person marked was not made: {why}"));
        self.declined();
    }

    /// Takes the picture from the thread once it is ready. Returns the card
    /// that is to show it then, and whose it is.
    pub fn next_to_show(&mut self) -> Option<(u32, Sheet)> {
        if let Stage::Making(making) = &self.wanted.front()?.stage {
            match making.take()? {
                Ok(made) => self.wanted.front_mut()?.stage = Stage::Ready(made),
                Err(why) => self.failed(&why),
            }
        }
        let first = self.wanted.front()?;
        let Stage::Ready(made) = &first.stage else { return None };
        Some((first.client, made.sheet(&first.name)))
    }

    /// The card `id` shows the picture.
    pub fn shows_on(&mut self, id: Id) {
        if let Some(first) = self.wanted.front_mut()
            && let Stage::Ready(made) = &first.stage
        {
            first.stage = Stage::Shows(id, made.clone());
        }
    }

    /// `told` became of the card `id` at `now`, as the screen is `locked` or
    /// not: None if the card shows none of these pictures, and else what is to
    /// be sent, if anything is.
    pub fn told(
        &mut self,
        (id, told): (Id, Told),
        locked: bool,
        now: Duration,
    ) -> Option<Option<Sends>> {
        let first = self.wanted.front_mut()?;
        let Stage::Shows(card, made) = &first.stage else { return None };
        if *card != id {
            return None;
        }
        let button = match told {
            Told::Shown => return Some(None),
            Told::Answered(Answer { button, .. }) if !locked => Some(button),
            Told::Answered(_) | Told::Unanswered | Told::Waited | Told::Away => None,
        };
        match button {
            Some(SEND) => {
                let sends = Sends { serial: first.serial, png: made.png.clone() };
                self.wanted.pop_front();
                return Some(Some(sends));
            }
            Some(AGAIN) => (first.stage, first.since) = (Stage::Waits, now),
            _ => {
                // Its card is gone.
                first.stage = Stage::Waits;
                self.declined();
            }
        }
        Some(None)
    }

    /// What to wait on for the thread.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        match &self.wanted.front()?.stage {
            Stage::Making(making) => Some(making.woken.as_fd()),
            _ => None,
        }
    }
}

/// A picture that the person sends.
#[derive(Debug)]
pub struct Sends {
    pub serial: u32,
    png: Arc<Vec<u8>>,
}

impl Consents {
    /// Gives actionsd the picture `sends`, and returns whether it is on its
    /// way: written to actionsd's connection before desktopd hears that the
    /// call was done, so that actionsd has it when desktopd answers.
    pub fn send_picture(&mut self, sends: &Sends) -> bool {
        if !self.is_there() {
            return false;
        }
        let file = match MemoryFile::sealed_with([&sends.png[..]]) {
            Ok(file) => file,
            Err(why) => {
                log::say(&format!("clients: a picture was not sent: {why}"));
                return false;
            }
        };
        // No picture is larger than PICTURE_MOST, which fits in 32 bits.
        let size = Argument::Uint(sends.png.len() as u32);
        let args = [Argument::Uint(sends.serial), Argument::Fd(file.as_raw_fd()), size];
        self.tell(object::PICTURE, args);
        self.display.flush_clients().is_ok()
    }
}

#[cfg(test)]
mod tests;
