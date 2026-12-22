// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the kernel's network card drivers share (ADR 0197).
//!
//! The kernel's network stack (`radix-net`) drives every card the same
//! way, through [`Nic`]: it takes received frames out, hands frames to
//! send in, and rings the card's doorbells once a poll is done. A driver
//! crate (`radix-intel-net`, `radix-vmxnet3`, `radix-ena`, `radix-gve`)
//! implements it for its cards, over the registers and DMA memory that
//! `radix-hw` hands out, and nothing else: like the block drivers, the
//! network drivers are compartments that forbid unsafe code, take no
//! locks and never sleep. The kernel passes in how to allocate DMA memory
//! and how to wait where a card needs time ([`wait_for`]).
//!
//! Frames are copied, as virtio-net's are (ADR 0181): each ring of a
//! card has [`Slots`], a block of DMA memory with a buffer of [`SLOT`]
//! bytes for each descriptor, which the card reads a frame to send from
//! or writes a received one into. A frame is copied once on its way in,
//! from its slot to the stack's buffer, and once on its way out, so the
//! card never reaches memory the stack or a program owns, and its slots
//! are the only memory its IOMMU domain maps.
//!
//! A fast card has several receive queues, and spreads the connections it
//! receives over them ([`Spread`]). Each is then a [`Lane`], which a thread
//! of its own empties, so that several processors share the work (ADR 0675).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use core::fmt;

use radix_hw::Dma;
pub use radix_packet::{LARGE, Note, Offloads, Taken, Transport, Work};

mod jack;
pub mod link;
mod spread;

pub use jack::{Delay, Jack, Light, MODULE, Module, read_module};
pub use spread::Spread;

/// The bytes of a frame's slot: an Ethernet frame of up to 1518 bytes,
/// with a VLAN tag, and its checksum, with room to spare. Cards that
/// write received frames in buffers of a fixed size are told this one.
pub const SLOT: usize = 2048;
/// The longest frame a driver sends or takes until it is told of longer
/// ones ([`Nic::set_longest`]): 1514 bytes and a VLAN tag, without the
/// frame check sequence, which the cards add and strip.
pub const MAX_FRAME: usize = 1500 + BESIDES;
/// What a frame has besides its packet: its Ethernet header and a VLAN
/// tag, which are counted whether it has one or not.
pub const BESIDES: usize = 14 + VLAN_TAG;
/// The bytes of a VLAN tag.
pub const VLAN_TAG: usize = 4;
/// The shortest frame worth taking or sending: its two addresses and its
/// type. Cards pad a shorter one to Ethernet's 60 bytes as they send it.
pub const MIN_FRAME: usize = 14;
/// The size of a page of DMA memory, as the kernel allocates it.
pub const PAGE: usize = 4096;

/// What a card is, once it is running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// Its model, as its maker names it: "82574L", "I210", "VMXNET3".
    pub model: &'static str,
    /// Its MAC address: the card's own, or the one the driver was given
    /// when the card has none it can read.
    pub mac: [u8; 6],
    /// How many frames the card holds for the driver at once.
    pub receive_slots: u16,
    /// How many frames the driver can have waiting to be sent.
    pub transmit_slots: u16,
}

/// The interrupt the kernel set up for a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interrupt {
    /// None: the kernel looks at the card from time to time, and the
    /// card raises nothing.
    Polled,
    /// A message-signalled interrupt (MSI), which the card raises for
    /// every cause it has.
    Msi,
    /// An MSI-X one for each of its [`Lane`]s, over which it is to spread
    /// what it receives, and one for the rest: lane *n*'s is entry *n* + 1
    /// of the card's table, the other entry 0.
    Lanes(Spread),
}

/// The state of a card's link, as the card says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Link {
    /// Whether the link is up.
    pub up: bool,
    /// Its speed in megabits a second, when it is up and the card says.
    pub mbps: u32,
    /// Whether it is full duplex.
    pub full_duplex: bool,
}

/// Why a card could not be set up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The DMA memory a ring needs could not be had.
    NoMemory,
    /// The card did not finish something within its time: what.
    Timeout(&'static str),
    /// The card said it failed, or answered with nonsense: what.
    Device(&'static str),
    /// The card is of a kind the driver knows, without a feature it
    /// needs: which.
    Unsupported(&'static str),
    /// A register window was smaller than the card's registers.
    Registers,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoMemory => f.write_str("out of DMA memory"),
            Error::Timeout(what) => write!(f, "the card timed out: {what}"),
            Error::Device(what) => write!(f, "the card failed: {what}"),
            Error::Unsupported(what) => write!(f, "not supported: {what}"),
            Error::Registers => f.write_str("its registers are smaller than the card's"),
        }
    }
}

/// The version of a card's firmware, as its maker writes it: both in
/// hexadecimal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirmwareVersion {
    /// What it has before the point.
    pub major: u8,
    /// What it has after it, in two digits.
    pub minor: u8,
}

impl fmt::Display for FirmwareVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:x}.{:02x}", self.major, self.minor)
    }
}

/// How many frames never came in, as a card counts them from the time it is
/// set up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Errors {
    /// Those that were damaged on their way, by a bad cable or connector:
    /// their check sequence was wrong.
    pub damaged: u64,
    /// Those it had no room for, as earlier ones were not taken in time.
    pub missed: u64,
}

/// Which frames a card takes besides those for its own address, broadcast
/// and multicast (every card takes every multicast frame).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Receive<'a> {
    /// Those only.
    Own,
    /// And those for these unicast addresses: the LAN ports on the card
    /// (ADR 0944).
    Extra(&'a [[u8; 6]]),
    /// Every frame: the card is a bridge's port.
    All,
}

/// How a card took a [`Receive`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filtered {
    /// It takes the frames asked for and no others.
    Exact,
    /// It takes every frame, having too few address slots for those asked
    /// for; the stack drops the frames that are no one's.
    Promiscuous,
}

/// A network card, set up and running, as the stack drives it.
///
/// The stack's thread calls these one at a time, under its lock: none of
/// them waits for the card. A driver stops its card when it is dropped,
/// before its DMA memory is given back, if [`Nic::stop`] has not.
pub trait Nic: Send {
    /// What the card is.
    fn info(&self) -> Info;
    /// Its link, as the card says now.
    fn link(&self) -> Link;
    /// Tells it the link that its [`Jack`] found, for one whose link its own
    /// registers do not say.
    fn set_link(&mut self, link: Link) {
        let _ = link;
    }
    /// Whether the card stopped with an error, so that it does nothing
    /// more until it is set up again.
    fn failed(&self) -> bool;
    /// Copies the next frame the card received into `frame`, cut to its
    /// length, and returns how long it is; `None` when no frame waits.
    /// Frames the card marked as damaged, or too short, are dropped and
    /// counted. With nothing more to take, it acknowledges the card's
    /// interrupt, so that the card raises the next. A card with [`Lane`]s
    /// receives nothing here.
    fn receive(&mut self, frame: &mut [u8]) -> Option<usize>;
    /// As [`Nic::receive`], with what the card found out about the frame:
    /// for a card that checks TCP's and UDP's checksums.
    fn take(&mut self, frame: &mut [u8]) -> Option<Taken> {
        self.receive(frame).map(Taken::frame)
    }
    /// Whether the card can take a frame to send now, once it has taken
    /// back the slots of frames it sent.
    fn can_send(&mut self) -> bool;
    /// Copies `frame` into a slot to send: false, and the frame is lost,
    /// as on a wire, if no slot is free or its length is not from
    /// [`MIN_FRAME`] to the longest ([`Nic::set_longest`]).
    fn send(&mut self, frame: &[u8]) -> bool;
    /// The longest frame the card can be told to send and take, counted as
    /// [`MAX_FRAME`] is: longer than that for a card that has jumbo frames.
    fn longest(&self) -> usize {
        MAX_FRAME
    }
    /// Has the card send and take frames of up to `bytes`, which is
    /// [`MAX_FRAME`] until this is called. It drops longer ones that come in,
    /// unless its firmware is the one that knows how long they may be. A
    /// frame on its way meanwhile may be lost. `Err(Unsupported)` past
    /// [`Nic::longest`].
    fn set_longest(&mut self, bytes: usize) -> Result<(), Error> {
        if bytes > MAX_FRAME { Err(Error::Unsupported("jumbo frames")) } else { Ok(()) }
    }
    /// What the card does to the packets handed to [`Nic::send_with`].
    fn offloads(&self) -> Offloads {
        Offloads::default()
    }
    /// As [`Nic::send`], for a packet that the card is to do `work` to: at
    /// most as much as [`Nic::offloads`] says. Its checksum's field holds
    /// nothing of use.
    fn send_with(&mut self, packet: &[u8], work: Work) -> bool {
        let _ = (packet, work);
        false
    }
    /// Tells the card of the frames handed to it and the slots given back
    /// since the last time: its doorbells.
    fn flush(&mut self);
    /// How many received frames it dropped: damaged, too short, or with
    /// no slot to give back.
    fn dropped(&self) -> u64;
    /// The frames that the card itself lost, which are not among
    /// [`Nic::dropped`]: none for a card whose driver does not ask it.
    fn errors(&mut self) -> Errors {
        Errors::default()
    }
    /// The speed of its fastest link, in megabits a second: 0 for a virtual
    /// card, or one whose driver does not know.
    fn fastest(&self) -> u32 {
        0
    }
    /// The version of its firmware, if its driver asked for it.
    fn firmware(&self) -> Option<FirmwareVersion> {
        None
    }
    /// Stops the card: it raises no more interrupts, and reaches no more
    /// memory, so that its interrupt and its DMA memory can be let go.
    /// Nothing more is sent or received; a second call does nothing.
    fn stop(&mut self);
    /// Changes which frames the card takes. A card with too few address
    /// slots for [`Receive::Extra`] takes every frame and answers
    /// [`Filtered::Promiscuous`]; `Err(Unsupported)` if its driver cannot
    /// take more than its own address, or its [`Jack`] is to be asked
    /// ([`Jack::set_receive`]).
    fn set_receive(&mut self, receive: Receive<'_>) -> Result<Filtered, Error> {
        let _ = receive;
        Err(Error::Unsupported("extra addresses"))
    }
}

/// One of a card's receive queues, which a thread of its own empties while
/// others empty the others (ADR 0675), without the stack's lock. A lane may
/// outlive its [`Nic`], which stopped the card: it then receives nothing
/// more.
pub trait Lane: Send {
    /// Copies the next frame the queue holds into `frame`, as [`Nic::take`]
    /// does. With nothing more to take it returns `None`, and the next frame
    /// to come raises the lane's interrupt.
    fn take(&mut self, frame: &mut [u8]) -> Option<Taken>;
    /// Gives the card the slots of the frames taken back.
    fn flush(&mut self);
    /// How many received frames it dropped, as [`Nic::dropped`] counts them.
    fn dropped(&self) -> u64;
}

/// A slot for each of a ring's descriptors: `count` buffers of [`SLOT`]
/// bytes in one block of DMA memory.
pub struct Slots {
    memory: Dma,
    count: usize,
}

impl Slots {
    /// `count` zeroed slots from `alloc`, which gives zeroed DMA memory in
    /// pages; `None` without the memory.
    pub fn new(count: usize, alloc: &mut dyn FnMut(usize) -> Option<Dma>) -> Option<Slots> {
        let memory = alloc((count * SLOT).div_ceil(PAGE))?;
        (memory.len() >= count * SLOT).then_some(Slots { memory, count })
    }

    /// How many slots there are.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The physical address of slot `index`, which the card uses.
    ///
    /// # Panics
    ///
    /// If `index` is not below [`Slots::count`].
    pub fn phys(&self, index: usize) -> u64 {
        assert!(index < self.count, "slot {index} of {}", self.count);
        self.memory.phys() + (index * SLOT) as u64
    }

    /// Copies the first `out.len()` bytes of slot `index` into `out`.
    ///
    /// # Panics
    ///
    /// If `index` is not below [`Slots::count`] or `out` is longer than a
    /// slot.
    pub fn read(&self, index: usize, out: &mut [u8]) {
        self.read_at(index, 0, out);
    }

    /// Copies the `out.len()` bytes from `offset` in slot `index` into
    /// `out`: for a card that writes a frame further into its slot.
    ///
    /// # Panics
    ///
    /// If `index` is not below [`Slots::count`] or the bytes run past the
    /// end of the slot.
    pub fn read_at(&self, index: usize, offset: usize, out: &mut [u8]) {
        assert!(index < self.count && offset.checked_add(out.len()).is_some_and(|end| end <= SLOT));
        self.memory.read(index * SLOT + offset, out);
    }

    /// Copies `data` to the start of slot `index`.
    ///
    /// # Panics
    ///
    /// If `index` is not below [`Slots::count`] or `data` is longer than
    /// a slot.
    pub fn write(&self, index: usize, data: &[u8]) {
        assert!(index < self.count && data.len() <= SLOT);
        self.memory.write(index * SLOT, data);
    }

    /// Copies `data` into slot `index` from `offset`: for a card that
    /// takes a header of its own before the frame.
    ///
    /// # Panics
    ///
    /// If `index` is not below [`Slots::count`] or the bytes run past the
    /// end of the slot.
    pub fn write_at(&self, index: usize, offset: usize, data: &[u8]) {
        assert!(
            index < self.count && offset.checked_add(data.len()).is_some_and(|end| end <= SLOT)
        );
        self.memory.write(index * SLOT + offset, data);
    }
}

/// Waits for `done` to say true, looking every `step_us` microseconds
/// for up to `total_us`, with `delay` waiting the given number of
/// microseconds: whether it did. It looks once more at the end, so that a
/// slow `delay` cannot make it give up early.
pub fn wait_for(
    delay: &mut dyn FnMut(u32),
    total_us: u32,
    step_us: u32,
    mut done: impl FnMut() -> bool,
) -> bool {
    let step_us = step_us.max(1);
    let mut waited = 0u32;
    while waited < total_us {
        if done() {
            return true;
        }
        delay(step_us);
        waited = waited.saturating_add(step_us);
    }
    done()
}

/// Whether `mac` can be a card's own address: not all zeros, all ones or
/// a multicast address, as an empty or unprogrammed EEPROM gives.
pub fn usable_mac(mac: [u8; 6]) -> bool {
    mac != [0; 6] && mac != [0xff; 6] && mac[0] & 0x01 == 0
}

/// A locally administered, unicast address made from `random` bytes, for
/// a card whose own cannot be read.
pub fn local_mac(random: [u8; 6]) -> [u8; 6] {
    let mut mac = random;
    mac[0] = (mac[0] & !0x01) | 0x02;
    mac
}

/// Counts the frames of a ring as they go round: the next index after
/// `index` in a ring of `count`.
pub fn next(index: usize, count: usize) -> usize {
    if index + 1 == count { 0 } else { index + 1 }
}

#[cfg(test)]
mod tests;
