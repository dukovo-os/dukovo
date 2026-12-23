// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The frames of a card's receive queue, on their way to the stack (ADR
//! 0675).
//!
//! The frames of several connections come mixed in a queue. [`Gather`] joins
//! those of each, a few connections at a time, and hands packets over in
//! [`Batch`]es: a batch is one large packet, or many that stayed as they
//! came. What the stack gets of a connection is in the order it came in.

use core::ops::DerefMut;

use crate::headers::{Headers, is_sound};
use crate::merge::Merge;
use crate::note::{Note, Taken, ip_at};

/// How many batches a [`Gather`] can have, those handed over among them.
pub const BATCHES: usize = 16;
/// How many connections' frames are joined at a time.
const CONNECTIONS: usize = 8;
/// The most packets in a batch: 43 full frames of Ethernet's fill it.
const PACKETS: usize = 48;

/// Up to `N` things, first in, first out.
#[derive(Debug)]
pub struct Fifo<T, const N: usize> {
    slots: [Option<T>; N],
    first: usize,
    len: usize,
}

impl<T, const N: usize> Default for Fifo<T, N> {
    fn default() -> Self {
        Fifo::new()
    }
}

impl<T, const N: usize> Fifo<T, N> {
    /// None.
    pub const fn new() -> Self {
        Fifo { slots: [const { None }; N], first: 0, len: 0 }
    }

    /// How many there are.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Puts `thing` last, or gives it back if there is no room.
    pub fn push(&mut self, thing: T) -> Result<(), T> {
        if self.len == N {
            return Err(thing);
        }
        self.slots[(self.first + self.len) % N] = Some(thing);
        self.len += 1;
        Ok(())
    }

    /// Takes the first.
    pub fn pop(&mut self) -> Option<T> {
        let thing = self.slots.get_mut(self.first)?.take()?;
        self.first = (self.first + 1) % N;
        self.len -= 1;
        Some(thing)
    }
}

/// Packets in one buffer, one after another, in the order they are to be
/// read in.
pub struct Batch {
    bytes: &'static mut [u8],
    /// Where each starts, and what it is.
    packets: [(usize, Taken); PACKETS],
    count: usize,
    /// The first not read yet.
    unread: usize,
    /// Where the last one ends.
    end: usize,
}

impl Batch {
    /// An empty one in `bytes`, [`LARGE`](crate::LARGE) long.
    pub fn new(bytes: &'static mut [u8]) -> Batch {
        let none = (0, Taken { len: 0, note: Note::MADE });
        Batch { bytes, packets: [none; PACKETS], count: 0, unread: 0, end: 0 }
    }

    /// Takes the next packet into `into`: by a change of buffers if it is
    /// alone, so that a large packet is not copied. `None` once all are
    /// read.
    pub fn take(&mut self, into: &mut &'static mut [u8]) -> Option<Taken> {
        while self.unread < self.count {
            let (at, mut taken) = self.packets[self.unread];
            self.unread += 1;
            // One that went into another batch has no bytes here.
            if taken.len == 0 {
                continue;
            }
            if self.count == 1 && into.len() == self.bytes.len() {
                core::mem::swap(into, &mut self.bytes);
                return Some(taken);
            }
            taken.len = taken.len.min(into.len());
            into[..taken.len].copy_from_slice(&self.bytes[at..at + taken.len]);
            return Some(taken);
        }
        None
    }

    /// Whether there is room for a packet of `longest` bytes.
    fn has_room(&self, longest: usize) -> bool {
        self.count < PACKETS && self.bytes.len() - self.end >= longest
    }

    /// Puts the packet of `taken`'s length after the last one, where its
    /// bytes are already: its number.
    fn put(&mut self, taken: Taken) -> usize {
        self.packets[self.count] = (self.end, taken);
        self.end += taken.len;
        self.count += 1;
        self.count - 1
    }

    /// The bytes of packet `number`.
    fn packet(&self, number: usize) -> &[u8] {
        let (at, taken) = self.packets[number];
        &self.bytes[at..at + taken.len]
    }

    /// Takes back the place of the last packets, if they went into another
    /// batch.
    fn trim(&mut self) {
        while let Some((at, Taken { len: 0, .. })) = self.packets[..self.count].last() {
            self.end = *at;
            self.count -= 1;
        }
    }

    fn clear(&mut self) {
        (self.count, self.unread, self.end) = (0, 0, 0);
    }
}

/// A connection whose next frame may be joined to its last.
struct Open<B> {
    merge: Merge,
    /// Where its packet is.
    place: Place<B>,
}

enum Place<B> {
    /// One frame, among the plain ones, by its number.
    Plain(usize),
    /// Joined frames, in a batch of their own since the frame of this
    /// number came.
    Own(B, u64),
}

/// The frames of one receive queue as they are joined and handed over. `B`
/// is what holds a [`Batch`], a box.
///
/// [`Gather::room`] says where the next frame is to be written, and
/// [`Gather::put`] takes it from there. Batches come back through
/// [`Gather::give`] once they are read.
pub struct Gather<B> {
    open: [Option<Open<B>>; CONNECTIONS],
    /// The packets that stay as they came, and the number of the frame that
    /// was the first of them.
    plain: Option<(B, u64)>,
    free: Fifo<B, BATCHES>,
    ready: Fifo<B, BATCHES>,
    /// How many frames came.
    count: u64,
    /// The length of the frame that is being put, after the last plain one.
    putting: usize,
}

impl<B: DerefMut<Target = Batch>> Default for Gather<B> {
    fn default() -> Self {
        Gather::new()
    }
}

impl<B: DerefMut<Target = Batch>> Gather<B> {
    /// One with no batches yet.
    pub fn new() -> Self {
        Gather {
            open: [const { None }; CONNECTIONS],
            plain: None,
            free: Fifo::new(),
            ready: Fifo::new(),
            count: 0,
            putting: 0,
        }
    }

    /// Gives it a batch to use, empty or read: back if it has
    /// [`BATCHES`] already.
    pub fn give(&mut self, mut batch: B) -> Result<(), B> {
        batch.clear();
        self.free.push(batch)
    }

    /// Where the next frame is to be written, `longest` bytes long at most.
    /// `None` when it has too few batches to take one: those it handed over
    /// have to come back first.
    pub fn room(&mut self, longest: usize) -> Option<&mut [u8]> {
        if self.plain.as_ref().is_some_and(|(plain, _)| !plain.has_room(longest)) {
            self.hand_plain();
        }
        if self.plain.is_none() {
            self.plain = Some((self.free.pop()?, 0));
        }
        // Putting a frame may take one batch more.
        if self.free.is_empty() {
            return None;
        }
        let (plain, _) = self.plain.as_mut()?;
        let end = plain.end;
        plain.bytes.get_mut(end..)
    }

    /// Takes the frame that was written to the start of [`Gather::room`], as
    /// `taken` says: an Ethernet one, whose TCP or UDP checksum is checked
    /// here if it was not.
    pub fn put(&mut self, mut taken: Taken) {
        let Some((plain, _)) = &self.plain else { return };
        taken.len = taken.len.min(plain.bytes.len() - plain.end);
        self.count += 1;
        self.putting = taken.len;
        let frame = &plain.bytes[plain.end..plain.end + taken.len];
        let ip = ip_at(frame);
        taken.note.checked |= ip.is_none_or(|ip| is_sound(frame, ip));
        // One that is damaged says nothing of a connection.
        let ip = ip.filter(|_| taken.note.checked);
        let starts = ip.filter(|_| taken.note.work.is_none());
        let start = starts.and_then(|ip| Merge::new(frame, ip));
        let headers = match &start {
            Some(start) => Some(*start.headers()),
            None => ip.and_then(|ip| Headers::find(frame, ip)).map(|(headers, _)| headers),
        };
        if let Some(index) = headers.and_then(|headers| self.connection(headers)) {
            if start.as_ref().is_some_and(|start| self.join(index, start)) {
                self.putting = 0;
                if self.open[index].as_ref().is_some_and(|open| open.merge.is_full()) {
                    self.close(index);
                }
                return;
            }
            // What came before it goes first.
            self.close(index);
        }
        let start = start.filter(|start| !start.is_full());
        let slot = start.as_ref().map(|_| self.slot());
        let count = self.count;
        let Some((plain, first)) = &mut self.plain else { return };
        if plain.count == 0 {
            *first = count;
        }
        let number = plain.put(taken);
        self.putting = 0;
        if let (Some(merge), Some(slot)) = (start, slot) {
            self.open[slot] = Some(Open { merge, place: Place::Plain(number) });
        }
    }

    /// Ends every packet: all that was put is ready to be handed over.
    pub fn finish(&mut self) {
        while let Some(index) = self.oldest() {
            self.close(index);
        }
        if self.plain.as_ref().is_some_and(|(plain, _)| plain.count > 0) {
            self.hand_plain();
        }
    }

    /// The next batch to hand over.
    pub fn next_ready(&mut self) -> Option<B> {
        self.ready.pop()
    }

    /// The bytes of the frame that is being put.
    fn frame(&self) -> &[u8] {
        match &self.plain {
            Some((plain, _)) => &plain.bytes[plain.end..plain.end + self.putting],
            None => &[],
        }
    }

    /// The connection among the open ones that the frame being put, whose
    /// headers are `headers`, is of.
    fn connection(&self, headers: Headers) -> Option<usize> {
        let frame = self.frame();
        self.open.iter().position(|open| {
            open.as_ref().is_some_and(|open| {
                let packet = match &open.place {
                    Place::Plain(number) => self.plain.as_ref().map(|(b, _)| b.packet(*number)),
                    Place::Own(batch, _) => Some(&*batch.bytes),
                };
                packet.is_some_and(|packet| open.merge.is_of(packet, &headers, frame))
            })
        })
    }

    /// Joins the frame being put, which starts `start`, to the packet of the
    /// open connection `index`: false if it cannot be.
    fn join(&mut self, index: usize, start: &Merge) -> bool {
        let Some((plain, _)) = &mut self.plain else { return false };
        let Some(open) = &mut self.open[index] else { return false };
        let end = plain.end;
        if let Place::Plain(number) = open.place {
            let frame = &plain.bytes[end..end + self.putting];
            if !open.merge.is_next(plain.packet(number), start, frame) {
                return false;
            }
            // From now on it has a batch of its own.
            let Some(mut own) = self.free.pop() else { return false };
            let len = open.merge.len();
            own.bytes[..len].copy_from_slice(&plain.packet(number)[..len]);
            plain.packets[number].1.len = 0;
            open.place = Place::Own(own, self.count);
        }
        let Place::Own(own, _) = &mut open.place else { return false };
        let joined = open.merge.join(own.bytes, start, &plain.bytes[end..end + self.putting]);
        if joined {
            plain.trim();
        }
        joined
    }

    /// Ends the packet of the open connection `index`, which is then ready
    /// if it has a batch of its own: after the plain ones before it, which
    /// may be of its connection.
    fn close(&mut self, index: usize) {
        let Some(Open { merge, place: Place::Own(mut own, since) }) = self.open[index].take()
        else {
            return;
        };
        let (len, work) = merge.end(own.bytes);
        own.put(Taken { len, note: Note { checked: true, work } });
        if self.plain.as_ref().is_some_and(|(plain, first)| plain.count > 0 && *first < since) {
            self.hand_plain();
        }
        // There are no more batches than it has room for.
        let _ = self.ready.push(own);
    }

    /// Makes the plain packets ready. The frame being put goes to the start
    /// of the next batch.
    fn hand_plain(&mut self) {
        let Some((plain, _)) = self.plain.take() else { return };
        for open in &mut self.open {
            if matches!(open, Some(Open { place: Place::Plain(_), .. })) {
                *open = None;
            }
        }
        if self.putting > 0
            && let Some(mut next) = self.free.pop()
        {
            let frame = &plain.bytes[plain.end..plain.end + self.putting];
            next.bytes[..self.putting].copy_from_slice(frame);
            self.plain = Some((next, 0));
        }
        let _ = self.ready.push(plain);
    }

    /// The open connection whose own batch is the oldest, or else any.
    fn oldest(&self) -> Option<usize> {
        let since = |open: &Open<B>| match open.place {
            Place::Plain(_) => u64::MAX,
            Place::Own(_, since) => since,
        };
        let open = self.open.iter().enumerate();
        open.filter_map(|(index, open)| Some((since(open.as_ref()?), index)))
            .min()
            .map(|(_, index)| index)
    }

    /// A place for one more open connection, whose packets are ended if it
    /// has to be made: one with a single frame first, which loses nothing.
    fn slot(&mut self) -> usize {
        let free = |open: &Option<Open<B>>| open.is_none();
        let single =
            |open: &Option<Open<B>>| matches!(open, Some(Open { place: Place::Plain(_), .. }));
        let index = self
            .open
            .iter()
            .position(free)
            .or_else(|| self.open.iter().position(single))
            .or_else(|| self.oldest())
            .unwrap_or(0);
        self.close(index);
        index
    }
}
