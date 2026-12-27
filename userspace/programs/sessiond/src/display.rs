// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! sessiond's holder of the screens (radix-display(2)): the graphical
//! console consoled lends it, the pictures it shows on each screen, the
//! pointer, and the front it lends each session's window server.
//!
//! Each screen has two pictures in memory files: while sessiond is in
//! front it draws in the one that does not show and puts it on the
//! screen with a change, so nothing is seen half drawn. While a window
//! server has the front, sessiond draws in the picture its last change
//! named, which no screen shows then: when the front comes back the
//! layer puts that picture on the screens at once. So a lock is drawn
//! before the front is asked back, and the person never sees the desktop
//! after it locked.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use display::abi::{
    Buffer, DisplayEvent, FORMAT_ARGB8888, FORMAT_XRGB8888, PLANE_HOT_SPOT, PLANE_PICTURE,
    PLANE_PIPE, PLANE_POINTER, Picture,
};
use display::outputs::{self, Found, Output};
use display::wire::{self, ChangeBytes};
use display::{Control, Holder, Unmade};
use sysapi::kernel;
use sysapi::memory::{MemoryFile, SharedMapping};

/// How many of the layer's events are read at once.
const EVENTS_AT_ONCE: usize = 32;

/// A description of /devices/display/control that is a holder.
#[derive(Debug)]
pub struct Lent(File);

impl Control for Lent {
    fn control(&self, request: u32, argument: u64, buffer: &mut [u8]) -> io::Result<u64> {
        kernel::control(&self.0, request, argument, buffer).map_err(kernel::io_error)
    }
}

/// A picture in a memory file.
struct Pic {
    number: u32,
    pixels: SharedMapping,
    row_bytes: usize,
    size: (u32, u32),
}

impl Pic {
    fn make(holder: &Holder<Lent>, card: u32, format: u32, size: (u32, u32)) -> io::Result<Pic> {
        let (width, height) = size;
        let mut file = MemoryFile::new()?;
        let slot = file.slot();
        let asked = Buffer { file: slot, card, format, width, height, ..Buffer::default() };
        let (row_bytes, bytes) = holder.make_buffer(&asked)?;
        let pixels = file.map(usize::try_from(bytes).map_err(io::Error::other)?)?;
        let described =
            Picture { file: slot, card, format, width, height, row_bytes, ..Picture::default() };
        let number = holder.make_picture(&described)?;
        Ok(Pic { number, pixels, row_bytes: row_bytes as usize, size })
    }

    /// Copies `pixels`, `width * 4` bytes a row, into the picture.
    fn fill(&mut self, pixels: &[u8]) {
        let row = self.size.0 as usize * 4;
        let into = self.pixels.bytes_mut();
        for (y, from) in pixels.chunks_exact(row).take(self.size.1 as usize).enumerate() {
            let at = y * self.row_bytes;
            if let Some(to) = into.get_mut(at..at + row) {
                to.copy_from_slice(from);
            }
        }
    }
}

/// A screen sessiond shows on.
struct Screen {
    output: Output,
    mode: u32,
    pics: [Pic; 2],
    /// Which of the two its last change named.
    showing: usize,
    /// Where it lies among the screens, side by side from the left.
    left: i32,
}

/// What the layer said, as sessiond hears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// sessiond's holder has the front.
    Front,
    /// It has it no more.
    Back,
    /// consoled took it back, with all over it.
    Recalled,
    /// The secure key's raise was passed to sessiond.
    Raised,
    /// The holder sessiond lent the front to closed.
    BorrowerEnded,
    /// A screen came, went or changed.
    Screens,
}

/// sessiond's holder.
pub struct Display {
    holder: Holder<Lent>,
    found: Found,
    screens: Vec<Screen>,
    pointer: Option<(Pic, (u32, u32))>,
    /// The screen the pointer shows on, and its plane there.
    pointer_on: Option<(usize, u32)>,
}

impl Display {
    /// The holder `lent`, whose events are read without waiting.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with.
    pub fn new(lent: OwnedFd) -> io::Result<Display> {
        sysapi::fd::set_nonblocking(&lent, true)?;
        Ok(Display {
            holder: Holder::new(Lent(File::from(lent))),
            found: Found::default(),
            screens: Vec::new(),
            pointer: None,
            pointer_on: None,
        })
    }

    /// The holder, to wait on.
    pub fn waited_on(&self) -> BorrowedFd<'_> {
        self.holder.file().0.as_fd()
    }

    /// The holder's description, to give consoled when it starts again.
    ///
    /// # Errors
    ///
    /// What duplicating the descriptor fails with.
    pub fn lendable(&self) -> io::Result<OwnedFd> {
        screen_loan::lendable(self.waited_on())
    }

    /// What the layer said since it was last asked. EVENT_FRONT with the
    /// secure key's EVENT_ATTENTION after it is one raise.
    pub fn heard(&self) -> Vec<Heard> {
        let mut events: Vec<DisplayEvent> = Vec::new();
        let mut bytes = vec![0u8; EVENTS_AT_ONCE * size_of::<DisplayEvent>()];
        loop {
            match (&self.holder.file().0).read(&mut bytes) {
                Ok(0) => break,
                Ok(read) => events.extend(wire::events(&bytes[..read])),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        heard_of(&events)
    }

    /// Asks the layer what screens there are, and makes two pictures for
    /// each. They show at the next [`Display::paint`] in front: the layer
    /// takes a change only from the holder in front.
    ///
    /// # Errors
    ///
    /// What making the pictures fails with.
    pub fn arrange(&mut self) -> Result<(), Unmade> {
        self.found = Found::read(&self.holder).map_err(Unmade::Failed)?;
        let mut screens = Vec::new();
        let mut left = 0;
        for output in outputs::outputs(&self.found) {
            let size = (output.mode.width, output.mode.height);
            let mode = self.holder.make_mode(&output.mode).map_err(Unmade::Failed)?;
            let make = || Pic::make(&self.holder, output.card, FORMAT_XRGB8888, size);
            let pics = [make().map_err(Unmade::Failed)?, make().map_err(Unmade::Failed)?];
            screens.push(Screen { output, mode, pics, showing: 0, left });
            left += i32::try_from(size.0).unwrap_or(i32::MAX);
        }
        for old in std::mem::replace(&mut self.screens, screens) {
            // An object a screen still shows goes when it no longer does;
            // the layer's refusal changes nothing here.
            let _ = self.holder.drop_object(old.mode);
            for pic in &old.pics {
                let _ = self.holder.drop_object(pic.number);
            }
        }
        self.pointer_on = None;
        Ok(())
    }

    /// Puts each screen's picture on it.
    fn show(&mut self) -> Result<(), Unmade> {
        let on: Vec<Output> = self.screens.iter().map(|screen| screen.output).collect();
        let made: Vec<(u32, u32)> =
            self.screens.iter().map(|s| (s.pics[s.showing].number, s.mode)).collect();
        self.holder.change(&mut outputs::change(&self.found, &on, &made))
    }

    /// Each screen's place and size, side by side from the left.
    pub fn screens(&self) -> Vec<(i32, (u32, u32))> {
        self.screens.iter().map(|screen| (screen.left, screen.pics[0].size)).collect()
    }

    /// Puts `pixels`, B, G, R and an unused byte a pixel, `width * 4`
    /// bytes a row, on screen `at`: drawn where nothing shows, and shown
    /// at once if sessiond is in front.
    ///
    /// # Errors
    ///
    /// The change's refusal.
    pub fn paint(&mut self, at: usize, pixels: &[u8], in_front: bool) -> Result<(), Unmade> {
        let Some(screen) = self.screens.get_mut(at) else { return Ok(()) };
        if !in_front {
            screen.pics[screen.showing].fill(pixels);
            return Ok(());
        }
        let next = 1 - screen.showing;
        screen.pics[next].fill(pixels);
        let was = screen.showing;
        screen.showing = next;
        let shown = self.show();
        if shown.is_err() {
            self.screens[at].showing = was;
        }
        shown
    }

    /// Turns every screen off: a change with no pipe on.
    ///
    /// # Errors
    ///
    /// The change's refusal: busy if sessiond is not in front.
    pub fn off(&mut self) -> Result<(), Unmade> {
        self.pointer_on = None;
        self.holder.change(&mut outputs::change(&self.found, &[], &[]))
    }

    /// Turns the screens on again, as they were.
    ///
    /// # Errors
    ///
    /// The change's refusal.
    pub fn on(&mut self) -> Result<(), Unmade> {
        self.show()
    }

    /// Shows the pointer at `place` of the screens side by side, with
    /// `picture` and its hot spot.
    pub fn point(&mut self, place: (i32, i32), picture: &window_pointers::Picture) {
        let Some(at) = self.screens.iter().rposition(|screen| screen.left <= place.0) else {
            return;
        };
        let screen = &self.screens[at];
        let (x, y) = (place.0 - screen.left, place.1);
        if self.pointer_on.is_none_or(|(on, _)| on != at) && self.put_pointer(at, picture).is_err()
        {
            return;
        }
        if let Some((_, plane)) = self.pointer_on {
            let clamp = |v: i32| i16::try_from(v).unwrap_or(i16::MAX);
            // Refused only while another holder is in front, which
            // draws its own pointer.
            let _ = self.holder.move_pointer(plane, clamp(x), clamp(y));
        }
    }

    /// Puts the pointer's picture on screen `at`'s pointer plane, and
    /// takes it off the screen it was on.
    fn put_pointer(&mut self, at: usize, picture: &window_pointers::Picture) -> io::Result<()> {
        let output = self.screens[at].output;
        let plane = self
            .found
            .planes
            .iter()
            .find(|plane| {
                plane.card == output.card
                    && plane.kind == PLANE_POINTER
                    && (plane.fixed_pipe == output.pipe || plane.fixed_pipe == 0)
            })
            .map(|plane| plane.id)
            .ok_or_else(|| io::Error::other("no pointer plane"))?;
        let side = picture.side;
        if self.pointer.as_ref().is_none_or(|(pic, _)| pic.size != (side, side)) {
            let pic = Pic::make(&self.holder, output.card, FORMAT_ARGB8888, (side, side))?;
            self.pointer = Some((pic, picture.hot));
        }
        let Some((pic, hot)) = &mut self.pointer else { return Ok(()) };
        pic.fill(&picture.pixels);
        *hot = picture.hot;
        let mut change = ChangeBytes::new(0, 0);
        if let Some((_, old)) = self.pointer_on {
            change.set(old, PLANE_PICTURE, 0);
        }
        change.set(plane, PLANE_PIPE, u64::from(output.pipe));
        change.set(plane, PLANE_PICTURE, u64::from(pic.number));
        change.set(plane, PLANE_HOT_SPOT, u64::from(hot.0) | (u64::from(hot.1) << 16));
        self.holder.change(&mut change).map_err(|unmade| match unmade {
            Unmade::Failed(err) => err,
            Unmade::Refused { .. } => io::Error::other("the pointer's change was refused"),
        })?;
        self.pointer_on = Some((at, plane));
        Ok(())
    }

    /// Lends the front to the holder `to`, a session's.
    ///
    /// # Errors
    ///
    /// What the layer refuses it with.
    pub fn lend(&self, to: BorrowedFd<'_>) -> io::Result<()> {
        self.holder.lend(kernel::slot_of(&to))
    }

    /// Takes the front back from the holder it was lent to.
    ///
    /// # Errors
    ///
    /// What the layer refuses it with.
    pub fn recall(&self) -> io::Result<()> {
        self.holder.recall()
    }

    /// Ends the secure key's raise.
    ///
    /// # Errors
    ///
    /// What the layer refuses it with.
    pub fn attention_end(&self) -> io::Result<()> {
        self.holder.attention_end()
    }

    /// Gives the front back to consoled, its lender.
    ///
    /// # Errors
    ///
    /// What the layer refuses it with.
    pub fn give_back(&self) -> io::Result<()> {
        self.holder.give_back()
    }
}

/// What `events` say, as sessiond hears them.
fn heard_of(events: &[DisplayEvent]) -> Vec<Heard> {
    use display::abi::{
        EVENT_ATTENTION, EVENT_BACK, EVENT_BORROWER_ENDED, EVENT_FRONT, EVENT_RECALLED,
        EVENT_SCREEN,
    };
    let mut heard = Vec::new();
    let mut front = false;
    for event in events {
        match event.kind {
            EVENT_FRONT => front = true,
            EVENT_ATTENTION if event.count == 1 => {
                front = false;
                heard.push(Heard::Raised);
            }
            kind => {
                if std::mem::take(&mut front) {
                    heard.push(Heard::Front);
                }
                match kind {
                    EVENT_BACK => heard.push(Heard::Back),
                    EVENT_BORROWER_ENDED => heard.push(Heard::BorrowerEnded),
                    EVENT_RECALLED => heard.push(Heard::Recalled),
                    EVENT_SCREEN => heard.push(Heard::Screens),
                    _ => {}
                }
            }
        }
    }
    if front {
        heard.push(Heard::Front);
    }
    heard
}

#[cfg(test)]
mod tests {
    use display::abi::{EVENT_ATTENTION, EVENT_BACK, EVENT_BEAT, EVENT_FRONT, EVENT_RECALLED};

    use super::*;

    fn event(kind: u32, count: u64) -> DisplayEvent {
        DisplayEvent { kind, count, ..DisplayEvent::default() }
    }

    #[test]
    fn the_front_with_the_secure_key_after_it_is_one_raise() {
        let heard = |events: &[DisplayEvent]| heard_of(events);
        assert_eq!(heard(&[event(EVENT_FRONT, 0)]), [Heard::Front]);
        assert_eq!(heard(&[event(EVENT_FRONT, 0), event(EVENT_ATTENTION, 1)]), [Heard::Raised]);
        assert_eq!(
            heard(&[event(EVENT_BACK, 0), event(EVENT_FRONT, 0), event(EVENT_ATTENTION, 1)]),
            [Heard::Back, Heard::Raised]
        );
        assert_eq!(
            heard(&[event(EVENT_FRONT, 0), event(EVENT_BEAT, 0), event(EVENT_RECALLED, 0)]),
            [Heard::Front, Heard::Recalled]
        );
        // A press while sessiond is raised already passes nothing.
        assert_eq!(heard(&[event(EVENT_ATTENTION, 0)]), []);
    }
}
