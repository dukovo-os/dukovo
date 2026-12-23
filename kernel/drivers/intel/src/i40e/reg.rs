// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The registers of the X710's family that the driver uses, by the names
//! that Intel's datasheet (332464, section 10) gives them, and the bits in
//! them. A queue's are counted from the function's first queue, but for
//! [`GLLAN_TXPRE_QDIS`].

/// The end of the last register used here.
pub const END: usize = 0x31_0c00;

/// The firmware's state, in its second byte.
pub const GL_FWSTS: usize = 0x08_3048;
/// The state of a reset of the whole card: over while these bits are 0.
pub const GLGEN_RSTAT: usize = 0x0b_8188;
pub const DEVICE_STATE: u32 = 0x3;
/// What of its NVM the card has loaded: what the core and the ports need.
pub const GLNVM_ULD: usize = 0x0b_6008;
pub const LOADED: u32 = (1 << 3) | (1 << 4);
/// Resets this function, until the bit clears itself.
pub const PFGEN_CTRL: usize = 0x09_2400;
pub const PFSWR: u32 = 1 << 0;
/// The port this function has, in two bits.
pub const PFGEN_PORTNUM: usize = 0x1c_0480;
/// The function's number on its bus, and whether that has no device in it
/// (ARI).
pub const PF_FUNC_RID: usize = 0x09_c000;
pub const GLPCI_CAPSUP: usize = 0x0b_e4a8;
pub const ARI: u32 = 1 << 4;
/// How many MSI-X vectors the function has, less one.
pub const GLPCI_CNF2: usize = 0x0b_e494;
pub const VECTORS: u32 = 0x7ff << 2;

/// The rings of commands to the firmware and of its events: their address in
/// two halves, how many descriptors they have, and their head and tail.
#[derive(Clone, Copy)]
pub struct Ring {
    pub low: usize,
    pub high: usize,
    pub len: usize,
    pub head: usize,
    pub tail: usize,
}
pub const COMMANDS: Ring =
    Ring { low: 0x08_0000, high: 0x08_0100, len: 0x08_0200, head: 0x08_0300, tail: 0x08_0400 };
pub const EVENTS: Ring =
    Ring { low: 0x08_0080, high: 0x08_0180, len: 0x08_0280, head: 0x08_0380, tail: 0x08_0480 };
/// The bit in a ring's length that has the firmware look at it.
pub const RING_ENABLE: u32 = 1 << 31;

/// Which of the card's queues the function has: the first, the last from bit
/// 16, and whether that is so.
pub const PFLAN_QALLOC: usize = 0x1c_0400;
pub const QUEUES_VALID: u32 = 1 << 31;
/// Says that a transmit queue, by its number on the card, is to go off or
/// on: a register for each 128.
pub const GLLAN_TXPRE_QDIS: usize = 0x0e_6500;
pub const GOES_OFF: u32 = 1 << 30;
pub const GOES_ON: u32 = 1 << 31;
/// Turns a queue on, and says that it is.
pub const QTX_ENA: usize = 0x10_0000;
pub const QRX_ENA: usize = 0x12_0000;
pub const QUEUE_REQUEST: u32 = 1 << 0;
pub const QUEUE_ON: u32 = 1 << 2;
/// Whose a transmit queue is: a function's, whose number is from bit 2.
pub const QTX_CTL: usize = 0x10_4000;
pub const QUEUE_OF_FUNCTION: u32 = 2;
/// The tails of the rings.
pub const QTX_TAIL: usize = 0x10_8000;
pub const QRX_TAIL: usize = 0x12_8000;
/// Has receive queues use descriptors as a system does, not as a boot loader
/// does.
pub const GLLAN_RCTL_0: usize = 0x12_a500;

/// Tells the card of a page of the host memory cache's tables.
pub const PFHMC_SDCMD: usize = 0x0c_0000;
pub const PFHMC_SDDATALOW: usize = 0x0c_0100;
pub const PFHMC_SDDATAHIGH: usize = 0x0c_0200;
/// Where in the cache each kind of context is, in units of 512 bytes, and
/// how many there are, by the function's number.
pub const GLHMC_LANTXBASE: usize = 0x0c_6200;
pub const GLHMC_LANTXCNT: usize = 0x0c_6300;
pub const GLHMC_LANRXBASE: usize = 0x0c_6400;
pub const GLHMC_LANRXCNT: usize = 0x0c_6500;
pub const GLHMC_FCOEDDPBASE: usize = 0x0c_6600;
pub const GLHMC_FCOEDDPCNT: usize = 0x0c_6700;
pub const GLHMC_FCOEFBASE: usize = 0x0c_6800;
pub const GLHMC_FCOEFCNT: usize = 0x0c_6900;

/// What raised vector 0, which reading clears, and which of the causes that
/// are not queues' may.
pub const PFINT_ICR0: usize = 0x03_8780;
pub const PFINT_ICR0_ENA: usize = 0x03_8800;
/// The first queue that raises vector 0, and that raises each next vector:
/// its number, and [`TRANSMITS`] for a transmit queue.
pub const PFINT_LNKLST0: usize = 0x03_8500;
pub const PFINT_LNKLSTN: usize = 0x03_5000;
pub const TRANSMITS: u32 = 1 << 11;
pub const NO_QUEUE: u32 = 0x7ff;
/// Unmasks vector 0, and each next vector.
pub const PFINT_DYN_CTL0: usize = 0x03_8480;
pub const PFINT_DYN_CTLN: usize = 0x03_4800;
/// How a vector is unmasked, its pending bit cleared; and left as it is, in
/// both cases without a new interval.
pub const UNMASK: u32 = (1 << 0) | (1 << 1) | NO_INTERVAL;
pub const NO_INTERVAL: u32 = 3 << 3;
/// Has a vector's queues write their descriptors back when its interval is
/// over, though it is masked: otherwise they wait for four of them.
pub const WRITES_BACK: u32 = 1 << 30;
/// The least time between two interrupts of vector 0, and of each next
/// vector, in units of 2 us: the first of three such intervals.
pub const PFINT_ITR0: usize = 0x03_8000;
pub const PFINT_ITRN: usize = 0x03_0000;
/// Which vector a queue raises, in its first bits, and after which queue
/// comes the next of the same vector, from bit 16, with its kind from bit 27.
pub const QINT_RQCTL: usize = 0x03_a000;
pub const QINT_TQCTL: usize = 0x03_c000;
pub const RAISES: u32 = 1 << 30;
pub const NEXT_SHIFT: u32 = 16;
pub const NEXT_TRANSMITS: u32 = 1 << 27;

/// Which filters the function has.
pub const PFQF_CTL_0: usize = 0x1c_0ac0;
pub const TABLE_512: u32 = 1 << 16;
pub const FILTERS: u32 = (1 << 18) | (1 << 19);
/// The hash's key, its table, and the kinds of packet that are hashed: each
/// register 128 bytes from the last.
pub const PFQF_HKEY: usize = 0x24_4800;
pub const PFQF_HLUT: usize = 0x24_0000;
pub const PFQF_HENA: usize = 0x24_5900;
pub const APART: usize = 128;

/// The pins, of which 22 to 29 may be lights.
pub const GLGEN_GPIO_CTL: usize = 0x08_8100;
pub const LIGHTS: core::ops::Range<usize> = 22..30;
/// A pin's port, and that it has none; what it is; and what a light shows.
pub const PIN_PORT: u32 = 0x3;
pub const PIN_ANY_PORT: u32 = 1 << 3;
pub const PIN_FUNCTION: u32 = 0x7 << 7;
pub const PIN_LIGHT: u32 = 0x1 << 7;
pub const PIN_BLINKS: u32 = 1 << 11;
pub const PIN_SHOWS: u32 = 0x1f << 12;
pub const PIN_ON: u32 = 0xf << 12;

/// The frames that came damaged, by port; and those there was no room for,
/// by port, and by the function's counters.
pub const GLPRT_CRCERRS: usize = 0x30_0080;
pub const GLPRT_RDPC: usize = 0x30_0600;
pub const GLV_RDPC: usize = 0x31_0000;
/// How many functions' counters there are.
pub const COUNTERS: usize = 384;
/// What the card stopped a queue for, as a malicious driver's.
pub const PF_MDET_TX: usize = 0x0e_6400;
pub const MALICIOUS: u32 = 1 << 0;
pub const FORGET: u32 = 0xffff;

/// Reads a word of the NVM's copy in the card's memory: its address from bit
/// 14, and the bits that start it and say that it is done.
pub const GLNVM_SRCTL: usize = 0x0b_6110;
pub const NVM_ADDRESS_SHIFT: u32 = 14;
pub const NVM_START: u32 = 1 << 30;
pub const NVM_DONE: u32 = 1 << 31;
/// The word read, from bit 16.
pub const GLNVM_SRDATA: usize = 0x0b_6114;
