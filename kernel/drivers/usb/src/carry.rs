// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What passes between the program that has the file open of an interface
//! whose packets it reads and writes itself, a phone's ([`crate::image`]),
//! a smart card reader's ([`crate::ccid`]) or a security key's
//! ([`crate::fido`]), and the thread of the controller it is on, which alone
//! talks to it.
//!
//! An [`Exchange`] carries one ask at a time to the thread, and its answer
//! back; the program may take an ask back ([`Exchange::cancel`]), and still
//! gets one answer for it, whichever way the race with its end goes.
//! [`Packets`] keeps the packets of the interrupt pipe until the program
//! takes them. Neither locks nor waits: the kernel keeps both under one
//! lock.

use crate::Setup;

/// What a program asks of the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// A transfer of the buffers laid out.
    Transfer {
        /// Whether it is from the device, not to it.
        into_host: bool,
    },
    /// An empty packet to the device.
    Empty,
    /// A request of the class, whose bytes are beside the exchange.
    Request(Setup),
    /// The halts of the pipes that the program reads and writes cleared.
    ClearPipes,
}

/// Why an ask failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The device refused it: a stall.
    Refused,
    /// It was taken back before it ended.
    Cancelled,
    /// The device did not answer in time.
    TimedOut,
    /// The device or the controller did not answer properly.
    Failed,
    /// The device is gone.
    Gone,
}

/// What the controller's thread is to do. `T` is where a transfer it
/// started is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work<T> {
    /// What was asked.
    Start(Ask),
    /// The transfer it started, stopped; then answered with
    /// [`Fault::Cancelled`].
    Stop(T),
}

#[derive(Clone, Copy, Debug)]
enum State<T> {
    Idle,
    Asked(Ask),
    /// The thread has it in hand.
    Taken,
    /// The thread started a transfer, whose event ends it.
    Started(T),
    Answered(Result<usize, Fault>),
}

/// One ask and its answer.
#[derive(Debug)]
pub struct Exchange<T> {
    state: State<T>,
    cancel: bool,
    gone: bool,
}

impl<T: Copy> Default for Exchange<T> {
    fn default() -> Self {
        Exchange { state: State::Idle, cancel: false, gone: false }
    }
}

impl<T: Copy> Exchange<T> {
    /// Asks for `ask`, once the answer to the last ask was taken.
    pub fn ask(&mut self, ask: Ask) -> Result<(), Fault> {
        if self.gone {
            return Err(Fault::Gone);
        }
        debug_assert!(matches!(self.state, State::Idle));
        self.state = State::Asked(ask);
        self.cancel = false;
        Ok(())
    }

    /// Takes the ask back. Its answer still comes: [`Fault::Cancelled`],
    /// unless it ended first.
    pub fn cancel(&mut self) {
        self.cancel = true;
    }

    /// What the thread is to do now, which it then has in hand.
    pub fn take(&mut self) -> Option<Work<T>> {
        let cancel = core::mem::take(&mut self.cancel);
        match self.state {
            State::Asked(_) if cancel => {
                self.answer(Err(Fault::Cancelled));
                None
            }
            State::Asked(ask) => {
                self.state = State::Taken;
                Some(Work::Start(ask))
            }
            State::Started(transfer) if cancel => {
                self.state = State::Taken;
                Some(Work::Stop(transfer))
            }
            _ => None,
        }
    }

    /// The transfer asked for is on its way.
    pub fn started(&mut self, transfer: T) {
        if !self.gone {
            self.state = State::Started(transfer);
        }
    }

    /// The transfer on its way.
    pub fn on_its_way(&self) -> Option<T> {
        match self.state {
            State::Started(transfer) => Some(transfer),
            _ => None,
        }
    }

    /// How the ask ended: how many bytes it moved, or why it failed.
    pub fn answer(&mut self, answer: Result<usize, Fault>) {
        if !self.gone {
            self.state = State::Answered(answer);
        }
    }

    /// Whether an answer waits.
    pub fn is_answered(&self) -> bool {
        matches!(self.state, State::Answered(_))
    }

    /// Takes the answer, after which there may be another ask.
    pub fn take_answer(&mut self) -> Option<Result<usize, Fault>> {
        let State::Answered(answer) = self.state else { return None };
        self.state = State::Idle;
        Some(answer)
    }

    /// The device is gone: what was asked fails, and so does every ask from
    /// now on.
    pub fn gone(&mut self) {
        self.gone = true;
        if !matches!(self.state, State::Idle | State::Answered(_)) {
            self.state = State::Answered(Err(Fault::Gone));
        }
    }

    /// Whether the device is gone.
    pub fn is_gone(&self) -> bool {
        self.gone
    }
}

/// How many packets [`Packets`] keeps.
pub const KEPT: usize = 16;

/// A packet longer than the buffer it was to be put in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong;

/// The packets that came on the interrupt pipe, oldest first, in the
/// memory `B`, which holds [`KEPT`] of the pipe's largest.
#[derive(Debug)]
pub struct Packets<B> {
    memory: B,
    lengths: [u16; KEPT],
    first: usize,
    count: usize,
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> Packets<B> {
    /// Keeps packets in `memory`, [`KEPT`] places of the same size.
    pub fn new(memory: B) -> Packets<B> {
        Packets { memory, lengths: [0; KEPT], first: 0, count: 0 }
    }

    /// The most bytes of a packet.
    fn place(&self) -> usize {
        self.memory.as_ref().len() / KEPT
    }

    /// Whether none is kept.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Whether there is no room for another.
    pub fn is_full(&self) -> bool {
        self.count == KEPT
    }

    /// Where the packet that comes next goes: `None` with no room for one.
    pub fn room(&mut self) -> Option<&mut [u8]> {
        if self.is_full() {
            return None;
        }
        let (at, place) = ((self.first + self.count) % KEPT, self.place());
        self.memory.as_mut().get_mut(at * place..(at + 1) * place)
    }

    /// A packet of `length` bytes was put where [`Packets::room`] said. One
    /// of no bytes tells of nothing and is not kept.
    pub fn came(&mut self, length: usize) {
        if length == 0 || self.is_full() {
            return;
        }
        self.lengths[(self.first + self.count) % KEPT] = length.min(self.place()) as u16;
        self.count += 1;
    }

    /// Moves the oldest packet to the start of `out` and returns its length;
    /// 0 with none kept.
    ///
    /// # Errors
    ///
    /// [`TooLong`] if it does not fit, and is then still kept.
    pub fn take(&mut self, out: &mut [u8]) -> Result<usize, TooLong> {
        if self.is_empty() {
            return Ok(0);
        }
        let (at, length) = (self.first * self.place(), usize::from(self.lengths[self.first]));
        let packet = &self.memory.as_ref()[at..at + length];
        out.get_mut(..length).ok_or(TooLong)?.copy_from_slice(packet);
        self.first = (self.first + 1) % KEPT;
        self.count -= 1;
        Ok(length)
    }

    /// Forgets every packet.
    pub fn clear(&mut self) {
        self.count = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ: Ask = Ask::Transfer { into_host: true };

    #[test]
    fn an_ask_is_started_ended_and_answered_once() {
        let mut exchange = Exchange::<u32>::default();
        assert_eq!(exchange.take(), None);
        exchange.ask(READ).unwrap();
        assert_eq!(exchange.take(), Some(Work::Start(READ)));
        assert_eq!(exchange.take(), None);
        exchange.started(7);
        assert_eq!(exchange.on_its_way(), Some(7));
        exchange.answer(Ok(512));
        assert!(exchange.is_answered());
        assert_eq!(exchange.on_its_way(), None);
        assert_eq!(exchange.take_answer(), Some(Ok(512)));
        assert_eq!(exchange.take_answer(), None);
    }

    #[test]
    fn an_ask_taken_back_is_answered_whenever_it_was() {
        // Before the thread saw it.
        let mut exchange = Exchange::<u32>::default();
        exchange.ask(READ).unwrap();
        exchange.cancel();
        assert_eq!(exchange.take(), None);
        assert_eq!(exchange.take_answer(), Some(Err(Fault::Cancelled)));
        // On its way.
        exchange.ask(READ).unwrap();
        let _ = exchange.take();
        exchange.started(7);
        exchange.cancel();
        assert_eq!(exchange.take(), Some(Work::Stop(7)));
        assert_eq!(exchange.on_its_way(), None);
        exchange.answer(Err(Fault::Cancelled));
        assert_eq!(exchange.take_answer(), Some(Err(Fault::Cancelled)));
        // After it ended: what came is not lost, and the next ask is not
        // taken back for it.
        exchange.ask(READ).unwrap();
        let _ = exchange.take();
        exchange.started(8);
        exchange.answer(Ok(9));
        exchange.cancel();
        assert_eq!(exchange.take(), None);
        assert_eq!(exchange.take_answer(), Some(Ok(9)));
        exchange.cancel();
        exchange.ask(Ask::Empty).unwrap();
        assert_eq!(exchange.take(), Some(Work::Start(Ask::Empty)));
    }

    #[test]
    fn a_device_that_goes_answers_what_was_asked_and_refuses_the_rest() {
        for steps in 0..3 {
            let mut exchange = Exchange::<u32>::default();
            exchange.ask(READ).unwrap();
            if steps > 0 {
                let _ = exchange.take();
            }
            if steps > 1 {
                exchange.started(7);
            }
            exchange.gone();
            // What the thread still had in hand changes nothing.
            exchange.started(7);
            exchange.answer(Ok(1));
            assert_eq!(exchange.take_answer(), Some(Err(Fault::Gone)));
            assert_eq!(exchange.ask(READ), Err(Fault::Gone));
            assert_eq!(exchange.take_answer(), None);
        }
        // An answer that waited is still taken.
        let mut exchange = Exchange::<u32>::default();
        exchange.ask(READ).unwrap();
        exchange.answer(Ok(3));
        exchange.gone();
        assert_eq!(exchange.take_answer(), Some(Ok(3)));
        assert!(exchange.is_gone());
    }

    #[test]
    fn packets_are_taken_in_order_and_never_lost() {
        let mut packets = Packets::new([0u8; KEPT * 8]);
        let mut out = [0u8; 8];
        assert_eq!(packets.take(&mut out), Ok(0));
        for round in 0..3u8 {
            for i in 0..KEPT as u8 {
                packets.room().unwrap()[..2].copy_from_slice(&[round, i]);
                packets.came(2);
            }
            assert!(packets.is_full());
            assert_eq!(packets.room(), None);
            packets.came(2);
            assert_eq!(packets.take(&mut out[..1]), Err(TooLong));
            for i in 0..KEPT as u8 {
                assert_eq!(packets.take(&mut out), Ok(2));
                assert_eq!(out[..2], [round, i]);
            }
            // One more, so that the next round starts one further on.
            packets.room().unwrap()[0] = 9;
            packets.came(1);
            assert_eq!(packets.take(&mut out), Ok(1));
            assert!(packets.is_empty());
        }
        packets.came(0);
        assert!(packets.is_empty());
        packets.came(100);
        assert_eq!(packets.take(&mut out), Ok(8));
        packets.came(1);
        packets.clear();
        assert_eq!(packets.take(&mut out), Ok(0));
    }
}
