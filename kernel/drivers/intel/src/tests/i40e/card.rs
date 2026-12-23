// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The simulated X710's registers, and its queues, whose contexts it finds
//! through the host memory cache's table. What its firmware does is
//! [`super::firmware`]'s.
//!
//! It is as strict as the card: a queue goes on only with a context that
//! makes sense, a transmit queue only once the card was told that it is to,
//! and what the card would stop a queue for ends the test.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::vec::Vec;

use radix_hw::{Mmio, Registers};

use super::firmware::Firmware;
use crate::i40e::Chip;
use crate::tests::wire::{Asked, Cut};
use crate::tests::{read_mem, u64_at, write_mem};

const SIZE: usize = 0x40_0000;
/// The first of the card's queues that the function has, how many of each
/// kind, its number and its port.
pub const FIRST: u32 = 130;
pub const QUEUES: u32 = 66;
pub const FUNCTION: u32 = 1;
pub const PORT: u32 = 1;

pub const GL_FWSTS: usize = 0x08_3048;
pub const GLGEN_RSTAT: usize = 0x0b_8188;
const GLNVM_ULD: usize = 0x0b_6008;
pub const PFGEN_CTRL: usize = 0x09_2400;
const PFGEN_PORTNUM: usize = 0x1c_0480;
const PF_FUNC_RID: usize = 0x09_c000;
const GLPCI_CNF2: usize = 0x0b_e494;
const PFLAN_QALLOC: usize = 0x1c_0400;
const GLLAN_TXPRE_QDIS: usize = 0x0e_6500;
pub const QTX_ENA: usize = 0x10_0000;
const QTX_CTL: usize = 0x10_4000;
const QTX_TAIL: usize = 0x10_8000;
pub const QRX_ENA: usize = 0x12_0000;
const QRX_TAIL: usize = 0x12_8000;
const PFHMC_SDCMD: usize = 0x0c_0000;
const PFHMC_SDDATALOW: usize = 0x0c_0100;
const PFHMC_SDDATAHIGH: usize = 0x0c_0200;
const GLHMC_LANTXBASE: usize = 0x0c_6200;
const GLHMC_LANTXCNT: usize = 0x0c_6300;
const GLHMC_LANRXBASE: usize = 0x0c_6400;
const GLHMC_LANRXCNT: usize = 0x0c_6500;
const PFINT_DYN_CTL0: usize = 0x03_8480;
const PFINT_DYN_CTLN: usize = 0x03_4800;
const PFINT_LNKLST0: usize = 0x03_8500;
const PFINT_LNKLSTN: usize = 0x03_5000;
const QINT_RQCTL: usize = 0x03_a000;
const QINT_TQCTL: usize = 0x03_c000;
const GLNVM_SRCTL: usize = 0x0b_6110;
const GLNVM_SRDATA: usize = 0x0b_6114;
pub const PF_MDET_TX: usize = 0x0e_6400;
pub const ATQLEN: usize = 0x08_0200;
pub const ATQT: usize = 0x08_0400;
pub const ARQLEN: usize = 0x08_0280;
pub const ARQT: usize = 0x08_0480;

/// The bits of a vector's register: it is unmasked; its interval stays as
/// it is; and descriptors are written back though it is masked.
const UNMASKED: u32 = 1 << 0;
const NO_INTERVAL: u32 = 3 << 3;
const WRITES_BACK: u32 = 1 << 30;

/// A receive queue that is on.
#[derive(Clone, Copy)]
struct Receive {
    base: u64,
    count: usize,
    longest: usize,
    head: usize,
}

/// The transmit queue that is on.
#[derive(Clone, Copy)]
struct Transmit {
    base: u64,
    count: usize,
    head: usize,
}

#[derive(Default)]
pub struct State {
    pub regs: HashMap<usize, u32>,
    pub firmware: Firmware,
    receives: HashMap<usize, Receive>,
    transmit: Option<Transmit>,
    /// The address of the host memory cache's table, while there is one.
    table: Option<u64>,
    /// The transmit queue that the card was told is to go on.
    announced: Option<u32>,
    /// Nothing is sent while this is so.
    holds: bool,
    pub sent: Vec<Vec<u8>>,
    pub contexts: usize,
    /// The vectors with something to be raised for, and those raised.
    causes: Vec<usize>,
    pub raised: Vec<u32>,
    pub resets: usize,
}

pub struct Card {
    pub state: Mutex<State>,
}

/// The `len` bits from bit `at` of a context's `words`.
fn bits(words: &[u64], at: usize, len: usize) -> u64 {
    (0..len).fold(0, |value, bit| {
        let from = at + bit;
        value | (((words[from / 64] >> (from % 64)) & 1) << bit)
    })
}

impl State {
    pub fn reg(&self, at: usize) -> u32 {
        self.regs.get(&at).copied().unwrap_or(0)
    }

    /// The `words` 64-bit words at `at` in the function's memory in the host
    /// memory cache, whose table is looked in for each.
    fn cached(&self, at: usize, words: usize) -> Vec<u64> {
        let table = self.table.expect("a table");
        let word = |at: usize| {
            let entry = u64_at(table + (at / 4096 * 8) as u64);
            assert_eq!(entry & 0xfff, 1, "a page that is there");
            u64_at((entry & !0xfff) + (at % 4096) as u64)
        };
        (0..words).map(|number| word(at + 8 * number)).collect()
    }

    /// Where the context `queue` is among those whose first and number are
    /// in the registers `base` and `count`, each of `len` bytes.
    fn context_at(&self, (base, count): (usize, usize), queue: usize, len: usize) -> usize {
        let of_function = |at: usize| self.reg(at + 4 * FUNCTION as usize);
        assert!(queue < of_function(count) as usize, "a context for queue {queue}");
        of_function(base) as usize * 512 + queue * len
    }

    fn receive_goes_on(&mut self, queue: usize) {
        let at = self.context_at((GLHMC_LANRXBASE, GLHMC_LANRXCNT), queue, 32);
        let context = self.cached(at, 4);
        let field = |at, len| bits(&context, at, len) as usize;
        assert_eq!((field(0, 13), field(114, 2), field(116, 1)), (0, 0, 0), "16-byte descriptors");
        assert_eq!(field(102, 7) * 128, 2048, "a slot");
        assert_eq!((field(117, 1), field(127, 1)), (1, 0), "no check sequence, tags left");
        assert_eq!(field(201, 1), 1, "descriptors are fetched before they are needed");
        let (base, count) = (bits(&context, 32, 57) * 128, field(89, 13));
        assert!(count >= 64 && count.is_multiple_of(32));
        self.receives.insert(queue, Receive { base, count, longest: field(174, 14), head: 0 });
        self.regs.insert(QRX_TAIL + 4 * queue, 0);
    }

    fn transmit_goes_on(&mut self, queue: usize) {
        assert_eq!(self.announced, Some(FIRST + queue as u32), "the card is told before");
        assert_eq!(self.reg(QTX_CTL + 4 * queue), 2 | (FUNCTION << 2), "whose queue it is");
        let at = self.context_at((GLHMC_LANTXBASE, GLHMC_LANTXCNT), queue, 128);
        let context = self.cached(at, 16);
        let field = |at, len| bits(&context, at, len);
        assert_eq!((field(0, 13), field(30, 1)), (0, 1), "a new context");
        assert_eq!(field(7 * 128 + 84, 10), u64::from(super::firmware::QUEUE_SET));
        assert_eq!(field(128 + 32, 1), 0, "heads are written to descriptors");
        let (base, count) = (field(32, 57) * 128, field(128 + 33, 13) as usize);
        self.transmit = Some(Transmit { base, count, head: 0 });
    }

    /// Something happened to `queue`, one that sends or not: the vector that
    /// its register names is raised for it, if it is to raise one.
    fn cause(&mut self, queue: usize, sends: bool) {
        let control = |(queue, sends): (usize, bool)| {
            self.reg(if sends { QINT_TQCTL } else { QINT_RQCTL } + 4 * queue)
        };
        let own = control((queue, sends));
        if own & (1 << 30) == 0 {
            return;
        }
        // The queue is in its vector's list, whose next is with each queue.
        let vector = (own & 0xff) as usize;
        let entry = |index: u32, kind: u32| {
            (index & 0x7ff != 0x7ff).then_some(((index & 0x7ff) as usize, kind & 0x3 == 1))
        };
        let first = self.reg(match vector {
            0 => PFINT_LNKLST0,
            vector => PFINT_LNKLSTN + 4 * (vector - 1),
        });
        let mut list = core::iter::successors(entry(first, first >> 11), |&at| {
            let next = control(at);
            entry(next >> 16, next >> 27)
        });
        assert!(list.any(|at| at == (queue, sends)), "queue {queue} of vector {vector}");
        if !self.causes.contains(&vector) {
            self.causes.push(vector);
        }
        self.raise();
    }

    /// Raises the vectors that have a cause and are unmasked, which masks
    /// them.
    fn raise(&mut self) {
        let (regs, raised) = (&mut self.regs, &mut self.raised);
        self.causes.retain(|&vector| {
            let at = if vector == 0 { PFINT_DYN_CTL0 } else { PFINT_DYN_CTLN + 4 * (vector - 1) };
            let control = regs.entry(at).or_insert(0);
            let is_unmasked = *control & UNMASKED != 0;
            if is_unmasked {
                raised.push(vector as u32);
                *control &= !UNMASKED;
            }
            !is_unmasked
        });
    }

    /// Writes `frame` to receive queue `queue`, with `status` in its last
    /// descriptor besides that it is done: whether there was room.
    fn receive(&mut self, queue: usize, frame: &[u8], status: u64) -> bool {
        let Some(on) = self.receives.get(&queue).copied() else { return false };
        let (tail, count) = (self.reg(QRX_TAIL + 4 * queue) as usize, on.count);
        let pieces = frame.len().div_ceil(2048);
        if frame.len() + 4 > on.longest.min(self.firmware.longest)
            || (tail + count - on.head) % count < pieces
        {
            return false;
        }
        let mut head = on.head;
        for (number, piece) in frame.chunks(2048).enumerate() {
            let at = on.base + (head * 16) as u64;
            assert_eq!(u64_at(at + 8), 0, "no header buffer");
            write_mem(u64_at(at), piece);
            let ends = if number + 1 == pieces { 0x02 | status } else { 0 };
            write_mem(at, &[0; 8]);
            write_mem(at + 8, &(0x01 | ends | ((piece.len() as u64) << 38)).to_le_bytes());
            head = (head + 1) % count;
        }
        self.receives.insert(queue, Receive { head, ..on });
        self.cause(queue, false);
        true
    }

    /// Sends what is in the transmit ring up to its tail.
    fn send(&mut self) {
        let Some(mut on) = self.transmit.filter(|_| !self.holds) else { return };
        let tail = self.reg(QTX_TAIL) as usize;
        let (mut packet, mut pieces, mut context) = (Vec::new(), Vec::new(), None);
        let mut has_sent = false;
        while on.head != tail {
            let at = on.base + (on.head * 16) as u64;
            on.head = (on.head + 1) % on.count;
            let word = u64_at(at + 8);
            if word & 0xf == 1 {
                assert!(packet.is_empty() && context.is_none(), "one context before a packet");
                assert_eq!(u64_at(at), 0, "no tunnel");
                context = Some(word);
                self.contexts += 1;
                continue;
            }
            assert_eq!(word & 0xf, 0, "a data descriptor");
            assert_ne!(word & (4 << 4), 0, "the frame check sequence is to be made");
            let (ends, reports) = (word & (1 << 4) != 0, word & (2 << 4) != 0);
            assert_eq!(ends, reports, "the last descriptor of a packet alone reports");
            let len = (word >> 34) as usize & 0x3fff;
            packet.extend(read_mem(u64_at(at), len));
            pieces.push(len);
            if ends {
                let whole = core::mem::take(&mut packet);
                self.finish(whole, &core::mem::take(&mut pieces), word, context.take());
                // The write-back: its type is that it is done.
                write_mem(at + 8, &0xfu64.to_le_bytes());
                has_sent = true;
            }
        }
        assert!(packet.is_empty(), "half a packet");
        self.transmit = Some(on);
        if has_sent {
            self.cause(0, true);
        }
    }

    /// Puts `packet`, which came in `pieces`, on the wire as `word`, the
    /// second half of its last descriptor, and its `context` say.
    fn finish(&mut self, packet: Vec<u8>, pieces: &[usize], word: u64, context: Option<u64>) {
        assert!(packet.len() >= 17, "malicious: shorter than 17 bytes");
        let units = |at: u32, bits: u32| (word >> at) as usize & ((1 << bits) - 1);
        let (ip, transport) = (units(16, 7) * 2, units(30, 4) * 4);
        let cut = context.map(|context| {
            assert_eq!((context >> 4) & 0x7f, 1, "a context that cuts and no more");
            let (piece, payload) = ((context >> 50) as u16, (context >> 30) as usize & 0x3_ffff);
            assert!((64..=9_668).contains(&piece), "malicious: pieces of {piece} bytes");
            Cut { piece, transport, payload }
        });
        if cut.is_none() {
            assert!(packet.len() + 4 <= self.firmware.longest, "a frame the MAC sends");
            assert!(pieces.len() <= 8, "malicious: a frame in more than 8 pieces");
        }
        // Which headers it has: IPv6, IPv4, or IPv4 whose checksum is to be
        // made; and TCP or UDP.
        let (network, protocol) = (units(9, 2), units(12, 2));
        if network == 0 {
            assert!(protocol == 0 && cut.is_none() && units(16, 18) == 0, "no headers");
            self.sent.push(packet);
            return;
        }
        assert!(matches!(protocol, 1 | 3));
        let asked = Asked {
            ip,
            network: units(23, 7) * 4,
            v6: network == 1,
            tcp: protocol == 1,
            ip_sum: network == 3,
            cut,
        };
        asked.finish(packet, &mut self.sent);
    }

    fn reset(&mut self) {
        self.resets += 1;
        self.receives.clear();
        self.transmit = None;
        self.announced = None;
        for at in [ATQLEN, ARQLEN, QTX_ENA] {
            self.regs.insert(at, 0);
        }
        (0..QUEUES as usize).for_each(|queue| {
            self.regs.insert(QRX_ENA + 4 * queue, 0);
        });
        self.firmware.reset();
    }

    /// Takes frames of up to `bytes` with their check sequence, whatever it
    /// was told.
    pub fn allow(&mut self, bytes: usize) {
        self.firmware.longest = bytes;
        self.receives.values_mut().for_each(|on| on.longest = bytes);
    }

    /// The card is gone from its bus: every register reads as all ones.
    pub fn write_all_ones(&mut self) {
        self.regs.insert(QTX_ENA, u32::MAX);
    }

    fn write(&mut self, at: usize, value: u32) {
        let queue_of = |first: usize| {
            (first..first + 4 * QUEUES as usize).contains(&at).then(|| (at - first) / 4)
        };
        self.regs.insert(at, value);
        match at {
            // It is over at the second look.
            PFGEN_CTRL if value & 1 != 0 => self.reset(),
            ATQT => self.commands(),
            PFHMC_SDCMD => {
                assert_eq!(value, 1 << 31, "writes the first table");
                let (low, high) = (self.reg(PFHMC_SDDATALOW), self.reg(PFHMC_SDDATAHIGH));
                let is_there = low & 1 != 0;
                assert_eq!((low >> 1) & 0x7ff, 512 << 1, "a table of 512 pages, which it holds");
                let is_off = self.receives.is_empty() && self.transmit.is_none();
                assert!(is_there || is_off, "its queues are off before it is let go");
                self.table = is_there.then_some((u64::from(high) << 32) | u64::from(low & !0xfff));
            }
            GLNVM_SRCTL => {
                assert_eq!(value & (1 << 30), 1 << 30);
                let word = self.firmware.nvm_word((value >> 14) & 0x7fff);
                self.regs.insert(GLNVM_SRCTL, 1 << 31);
                self.regs.insert(GLNVM_SRDATA, u32::from(word) << 16);
            }
            QTX_TAIL => self.send(),
            // A bit written with 1 is cleared.
            PF_MDET_TX => {
                self.regs.insert(at, 0);
            }
            at if (GLLAN_TXPRE_QDIS..GLLAN_TXPRE_QDIS + 48).contains(&at) => {
                let queue = ((at - GLLAN_TXPRE_QDIS) / 4 * 128) as u32 + (value & 0x7ff);
                assert_ne!(value & (1 << 30) == 0, value & (1 << 31) == 0, "off or on");
                self.announced = (value & (1 << 31) != 0).then_some(queue);
            }
            at if (PFINT_DYN_CTLN..PFINT_DYN_CTLN + 4 * 512).contains(&at)
                || at == PFINT_DYN_CTL0 =>
            {
                assert_eq!(value & NO_INTERVAL, NO_INTERVAL, "its interval stays");
                self.raise();
            }
            _ => {}
        }
        if let Some(queue) = queue_of(QRX_ENA) {
            if value & 1 != 0 {
                self.receive_goes_on(queue);
            } else {
                self.receives.remove(&queue);
            }
            self.regs.insert(at, if value & 1 != 0 { 0x5 } else { 0 });
        } else if let Some(queue) = queue_of(QTX_ENA) {
            if value & 1 != 0 {
                self.transmit_goes_on(queue);
            } else {
                assert!(self.transmit.is_none() || self.announced.is_none(), "told before");
                self.transmit = None;
            }
            self.regs.insert(at, if value & 1 != 0 { 0x5 } else { 0 });
        }
    }
}

impl Card {
    pub fn new(chip: Chip) -> Arc<Card> {
        let mut state = State { firmware: Firmware::new(chip), ..State::default() };
        state.regs.extend([
            (GLNVM_ULD, 0x18),
            (PFGEN_PORTNUM, PORT),
            (PF_FUNC_RID, 0x0300 | FUNCTION),
            (GLPCI_CNF2, 128 << 2),
            (PFLAN_QALLOC, FIRST | ((FIRST + QUEUES - 1) << 16) | (1 << 31)),
            (GLNVM_SRCTL, 1 << 31),
        ]);
        Arc::new(Card { state: Mutex::new(state) })
    }

    pub fn regs(self: &Arc<Card>) -> Mmio {
        Mmio::fake(self.clone(), SIZE)
    }

    pub fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.state.lock().unwrap())
    }

    pub fn reg(&self, at: usize) -> u32 {
        self.with(|state| state.reg(at))
    }

    pub fn set(&self, at: usize, value: u32) {
        self.with(|state| state.regs.insert(at, value));
    }

    pub fn deliver_to(&self, queue: usize, frame: &[u8], status: u64) -> bool {
        self.with(|state| state.receive(queue, frame, status))
    }

    pub fn hold(&self, holds: bool) {
        self.with(|state| {
            state.holds = holds;
            state.send();
        });
    }

    pub fn sent(&self) -> Vec<Vec<u8>> {
        self.with(|state| core::mem::take(&mut state.sent))
    }

    pub fn raised(&self) -> Vec<u32> {
        self.with(|state| core::mem::take(&mut state.raised))
    }

    /// Whether a masked vector has the card write descriptors back.
    pub fn writes_back(&self) -> bool {
        self.reg(PFINT_DYN_CTL0) & (WRITES_BACK | UNMASKED) == WRITES_BACK
    }
}

impl Registers for Card {
    fn read(&self, offset: usize, size: usize) -> u64 {
        assert_eq!(size, 4, "register {offset:#x} is of 32 bits");
        self.with(|state| {
            let value = state.reg(offset);
            if offset == PFGEN_CTRL {
                state.regs.insert(offset, value & !1);
            }
            value.into()
        })
    }

    fn write(&self, offset: usize, size: usize, value: u64) {
        assert_eq!(size, 4, "register {offset:#x} is of 32 bits");
        self.with(|state| state.write(offset, value as u32));
    }
}
