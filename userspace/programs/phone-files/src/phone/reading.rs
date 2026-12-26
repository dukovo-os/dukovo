// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reading a file of a device: in parts, so that the device can be asked
//! for something else in between, or, from one that sends only whole files,
//! as they come.

use super::Phone;
use super::writing::with_place;
use crate::mtp;
use crate::pipe::Pipe;
use crate::ptp::{HEADER, operation};
use crate::session::Error;

/// How much is asked for at once at first.
const LEAST: usize = 256 << 10;
/// And how much at most, by one that is read from start to end: every part
/// costs a question and an answer.
const MOST: usize = 4 << 20;

/// The part of a file that was read last.
#[derive(Debug, Default)]
pub(super) struct Window {
    handle: u32,
    at: u64,
    bytes: Vec<u8>,
    /// How far the bytes of a file that is sent whole have come.
    came: u64,
}

impl Window {
    /// Forgets what it has of `handle`, which is no longer that.
    pub(super) fn forget(&mut self, handle: u32) {
        if self.handle == handle {
            *self = Window::default();
        }
    }

    fn end(&self) -> u64 {
        self.at + self.bytes.len() as u64
    }
}

impl<P: Pipe> Phone<P> {
    /// Reads the file `handle` from byte `at` on: how many bytes came, as
    /// many as `into` takes unless the file ends before.
    ///
    /// # Errors
    ///
    /// Why the device sent none; [`Error::Broken`] for a file that ends
    /// before it should, which is never taken for its end, and for one whose
    /// size the device does not say, whose end nobody would know.
    pub fn read(&mut self, handle: u32, at: u64, into: &mut [u8]) -> Result<usize, Error> {
        self.ready()?;
        let object = self.object(handle).filter(|object| object.has_size);
        let size = object.ok_or(Error::Broken)?.size;
        let left = size.saturating_sub(at);
        let wanted = usize::try_from(left).map_or(into.len(), |left| left.min(into.len()));
        let mut length = 0;
        while length < wanted {
            let at = at + length as u64;
            let window = &self.window;
            if window.handle != handle || !(window.at..window.end()).contains(&at) {
                self.fill(handle, at, size)?;
            }
            let from = usize::try_from(at - self.window.at).map_err(|_| Error::Broken)?;
            let there = self.window.bytes.get(from..).unwrap_or_default();
            if there.is_empty() {
                return Err(Error::Broken);
            }
            let count = there.len().min(wanted - length);
            into[length..length + count].copy_from_slice(&there[..count]);
            length += count;
        }
        Ok(length)
    }

    /// Has the window hold `handle` from byte `at` on.
    fn fill(&mut self, handle: u32, at: u64, size: u64) -> Result<(), Error> {
        let goes_on = self.window.handle == handle && self.window.end() == at && at > 0;
        let wanted = if goes_on { 2 * self.window.bytes.len() } else { LEAST };
        let wanted = wanted.clamp(LEAST, MOST);
        let wanted = usize::try_from(size - at).map_or(wanted, |left| left.min(wanted));
        // The last packet is kept from being full, which some phones forget
        // to say that nothing follows.
        let packet = self.session.pipe().about().packet_in;
        let is_full = wanted > 1 && (HEADER + wanted).is_multiple_of(packet);
        let part = wanted - usize::from(is_full);
        let count = u32::try_from(part).map_err(|_| Error::Broken)?;
        if self.info.knows(mtp::operation::GET_PARTIAL_OBJECT_64) {
            let [handle, low, high] = with_place(handle, at);
            let asked = [handle, low, high, count];
            self.fetch_part(mtp::operation::GET_PARTIAL_OBJECT_64, &asked, at, part)
        } else if self.info.knows(operation::GET_PARTIAL_OBJECT) && size <= u32::MAX.into() {
            let [handle, low, _] = with_place(handle, at);
            let asked = [handle, low, count];
            self.fetch_part(operation::GET_PARTIAL_OBJECT, &asked, at, part)
        } else {
            self.stream(handle, at, wanted)
        }
    }

    fn fetch_part(
        &mut self,
        operation: u16,
        asked: &[u32],
        at: u64,
        count: usize,
    ) -> Result<(), Error> {
        let mut bytes = std::mem::take(&mut self.window).bytes;
        self.session.begin_fetch(operation, asked)?;
        fill(&mut bytes, count, |into| self.session.fetch_more(into))?;
        self.session.end_fetch()?;
        self.window = Window { handle: asked[0], at, bytes, came: 0 };
        Ok(())
    }

    /// Goes on with a file that is sent whole until byte `at`, from its
    /// start if that has passed, and takes `count` from there.
    fn stream(&mut self, handle: u32, at: u64, count: usize) -> Result<(), Error> {
        let Window { handle: before, mut bytes, mut came, .. } = std::mem::take(&mut self.window);
        if before != handle || came > at || !self.session.is_fetching() {
            self.session.begin_fetch(operation::GET_OBJECT, &[handle])?;
            came = 0;
        }
        while came < at {
            let over = usize::try_from(at - came).map_or(MOST, |over| over.min(MOST));
            fill(&mut bytes, over, |into| self.session.fetch_more(into))?;
            if bytes.is_empty() {
                break;
            }
            came += bytes.len() as u64;
        }
        fill(&mut bytes, count, |into| self.session.fetch_more(into))?;
        came += bytes.len() as u64;
        if came >= self.object(handle).map_or(0, |object| object.size) || bytes.len() < count {
            self.session.end_fetch()?;
        }
        self.window = Window { handle, at, bytes, came };
        Ok(())
    }
}

/// Fills `bytes` with up to `count` that `more` brings, fewer if there are
/// no more.
fn fill(
    bytes: &mut Vec<u8>,
    count: usize,
    mut more: impl FnMut(&mut [u8]) -> Result<usize, Error>,
) -> Result<(), Error> {
    bytes.resize(count, 0);
    let mut length = 0;
    while length < count {
        let came = more(&mut bytes[length..])?;
        if came == 0 {
            break;
        }
        length += came;
    }
    bytes.truncate(length);
    Ok(())
}
