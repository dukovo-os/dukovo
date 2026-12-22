// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An X710's port, running: what sends and receives, by registers and memory
//! alone. What only the firmware knows is its [`Jack`](super::Jack)'s, as
//! none of this may wait.

use radix_hw::{Dma, Mmio};
use radix_nic::{
    Delay, Error, Errors, FirmwareVersion, Info, Interrupt, Link, Nic, Offloads, Taken, Work,
};

use super::memory::Memory;
use super::{admin, queues, reg, reset};
use crate::Lane;
use crate::rings::{Receiver, Transmitter};

/// Which of the card's things are the function's.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// The function's number, and its port's.
    pub function: usize,
    pub port: usize,
    /// The number on the card of its first queue.
    pub first: usize,
    /// Its VSI's queue set and counters.
    pub queue_set: u16,
    pub counters: usize,
}

/// A card set up and running.
pub struct Card {
    pub(super) regs: Mmio,
    info: Info,
    interrupt: Interrupt,
    place: Place,
    /// Its receive queue, unless its lanes have several.
    receiver: Option<Receiver>,
    transmitter: Transmitter,
    /// What its queues' contexts are in.
    memory: Memory,
    /// The link as its jack last saw it.
    link: Link,
    pub(super) fastest: u32,
    pub(super) firmware: Option<FirmwareVersion>,
    /// What its counters said last, which go on from there.
    counted: [u32; 3],
    errors: Errors,
    stopped: bool,
}

impl Card {
    /// The card with its queues off, a `model` whose address is `mac`; the
    /// rings of its lanes come with [`Card::run`].
    // Out of line, so that its caller's stack has one copy of it.
    #[inline(never)]
    pub(super) fn new(
        (model, mac): (&'static str, [u8; 6]),
        regs: Mmio,
        memory: Memory,
        place: Place,
        interrupt: Interrupt,
        alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    ) -> Result<Card, Error> {
        let Place { function, queue_set, .. } = place;
        let transmitter = queues::transmitter(&regs, &memory, function, queue_set, alloc)?;
        let receiver = match interrupt {
            Interrupt::Lanes(_) => None,
            Interrupt::Polled | Interrupt::Msi => Some(queues::receiver(&regs, &memory, 0, alloc)?),
        };
        // One receive descriptor is always the card's tail, and one transmit
        // descriptor tells a full ring from an empty one.
        let transmit_slots = (transmitter.count() - 1) as u16;
        let mut card = Card {
            regs,
            info: Info { model, mac, receive_slots: 0, transmit_slots },
            interrupt,
            place,
            receiver,
            transmitter,
            memory,
            link: Link::default(),
            fastest: 0,
            firmware: None,
            counted: [0; 3],
            errors: Errors::default(),
            stopped: false,
        };
        card.info.receive_slots = (queues::RECEIVE * card.receives() - 1) as u16;
        card.counted = card.count();
        // What it stopped another driver for.
        card.regs.write32(reg::PF_MDET_TX, reg::FORGET);
        Ok(card)
    }

    /// Turns its queues on, those of its lanes given to `give`, and has them
    /// raise their vectors.
    pub(super) fn run(
        &mut self,
        give: &mut dyn FnMut(Lane) -> bool,
        alloc: &mut dyn FnMut(usize) -> Option<Dma>,
        delay: &mut Delay<'_>,
    ) -> Result<(), Error> {
        queues::set_vectors(&self.regs, self.interrupt);
        queues::transmit(&self.regs, self.place.first, delay)?;
        if let Interrupt::Lanes(spread) = self.interrupt {
            queues::open_lanes(&self.regs, &self.memory, spread, give, alloc, delay)?;
        } else if let Some(receiver) = &mut self.receiver {
            queues::receive(&self.regs, 0, delay)?;
            receiver.flush();
        }
        queues::unmask(&self.regs, self.interrupt);
        Ok(())
    }

    /// What the counters say: the frames that were damaged, and those there
    /// was no room for in the port and in the function's queues.
    fn count(&self) -> [u32; 3] {
        let Place { port, counters, .. } = self.place;
        let counters = [
            reg::GLPRT_CRCERRS + 8 * port,
            reg::GLPRT_RDPC + 8 * port,
            reg::GLV_RDPC + 8 * counters,
        ];
        counters.map(|at| self.regs.read32(at))
    }

    /// How many receive queues it has.
    fn receives(&self) -> usize {
        if let Interrupt::Lanes(spread) = self.interrupt { spread.lanes() } else { 1 }
    }
}

impl Nic for Card {
    fn info(&self) -> Info {
        self.info
    }

    fn link(&self) -> Link {
        self.link
    }

    fn set_link(&mut self, link: Link) {
        self.link = link;
    }

    fn failed(&self) -> bool {
        // Its queue is off after a reset that another port asked for, and
        // reads as all ones if the card is gone.
        let on = self.regs.read32(reg::QTX_ENA);
        on == u32::MAX
            || on & reg::QUEUE_ON == 0
            || self.regs.read32(reg::PF_MDET_TX) & reg::MALICIOUS != 0
    }

    fn receive(&mut self, frame: &mut [u8]) -> Option<usize> {
        self.take(frame).map(|taken| taken.len)
    }

    fn take(&mut self, frame: &mut [u8]) -> Option<Taken> {
        let receiver = self.receiver.as_mut().filter(|_| !self.stopped)?;
        if let Some(taken) = receiver.take(frame) {
            return Some(taken);
        }
        if self.interrupt == Interrupt::Msi {
            // Acknowledge the interrupt and have the next one come, then look
            // again for a frame that came in between.
            let _ = self.regs.read32(reg::PFINT_ICR0);
            self.regs.write32(reg::PFINT_DYN_CTL0, reg::UNMASK);
            if receiver.is_waiting() {
                return receiver.take(frame);
            }
        }
        None
    }

    fn can_send(&mut self) -> bool {
        if self.stopped {
            return false;
        }
        if self.transmitter.can_send() {
            return true;
        }
        if !matches!(self.interrupt, Interrupt::Lanes(_)) {
            return false;
        }
        // The same for the vector for room, which nothing else unmasks.
        let _ = self.regs.read32(reg::PFINT_ICR0);
        self.regs.write32(reg::PFINT_DYN_CTL0, reg::UNMASK);
        self.transmitter.can_send()
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        !self.stopped && self.transmitter.send(frame, None)
    }

    fn longest(&self) -> usize {
        self.transmitter.longest()
    }

    fn set_longest(&mut self, bytes: usize) -> Result<(), Error> {
        if bytes > self.longest() {
            return Err(Error::Unsupported("such long frames"));
        }
        // It takes frames of any length that it can from the start.
        self.transmitter.set_longest(bytes);
        Ok(())
    }

    fn offloads(&self) -> Offloads {
        self.transmitter.offloads()
    }

    fn send_with(&mut self, packet: &[u8], work: Work) -> bool {
        !self.stopped && self.transmitter.send(packet, Some(work))
    }

    fn flush(&mut self) {
        if self.stopped {
            return;
        }
        if let Some(receiver) = &mut self.receiver {
            receiver.flush();
        }
        self.transmitter.flush();
    }

    fn dropped(&self) -> u64 {
        self.receiver.as_ref().map_or(0, Receiver::dropped)
    }

    fn errors(&mut self) -> Errors {
        // One that is gone reads as all ones.
        if !self.stopped && !self.failed() {
            let now = self.count();
            let [damaged, port, queues] =
                core::array::from_fn(|n| u64::from(now[n].wrapping_sub(self.counted[n])));
            self.counted = now;
            self.errors.damaged += damaged;
            self.errors.missed += port + queues;
        }
        self.errors
    }

    fn fastest(&self) -> u32 {
        self.fastest
    }

    fn firmware(&self) -> Option<FirmwareVersion> {
        self.firmware
    }

    fn stop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        queues::halt(&self.regs, self.place.first, self.receives());
        // Its jack's commands fail from here on.
        admin::turn_off(&self.regs);
        reset::ask(&self.regs);
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        self.stop();
    }
}
