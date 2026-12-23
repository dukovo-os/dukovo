// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where each family's descriptors have what: [`Format`]. All are 16 bytes,
//! the address of a slot in the first eight and the rest in the second,
//! which is what the card writes back as well.
//!
//! The X710's are those of FreeBSD's `i40e_type.h`, the receive ones the
//! 16-byte kind.

use radix_nic::{BESIDES, LARGE, MAX_FRAME, MIN_FRAME, Offloads, Transport, Work};

/// A receive descriptor's status, in the lowest bits of its word on every
/// format: the card is done with it, and its buffer ends the frame.
const RX_DD: u32 = 0x01;
const RX_EOP: u32 = 0x02;
/// A legacy receive descriptor's errors, in the byte after its status,
/// that make its frame worth nothing: a CRC or alignment error, a symbol
/// error, a sequence error, a carrier extension error and an RX data
/// error. The checksum errors are about offloads, which are off.
const LEGACY_RX_ERRORS: u32 = (0x01 | 0x02 | 0x04 | 0x10 | 0x80) << 8;
/// The same errors of an advanced receive descriptor, in the top bits of
/// its status word (`E1000_RXDEXT_ERR_FRAME_ERR_MASK`).
const ADVANCED_RX_ERRORS: u32 = 0x0100_0000 | 0x0200_0000 | 0x0400_0000 | 0x1000_0000 | 0x8000_0000;
/// ixgbe's, in other bits of the same word: a CRC, length, packet,
/// oversize or undersize error, the last the 82599's any MAC error
/// (`IXGBE_RXDADV_ERR_FRAME_ERR_MASK`).
const IXGBE_RX_ERRORS: u32 = 0x0100_0000 | 0x0200_0000 | 0x0800_0000 | 0x1000_0000 | 0x2000_0000;
/// The X710's: any error of the MAC, and a frame that is too long.
const I40E_RX_ERRORS: u32 = (1 << 19) | (1 << 25);
/// An advanced receive descriptor's status: the card did not look at the
/// checksums (igb's), and it looked at UDP's (igb's), or at TCP's (igb's)
/// or either (ixgbe's).
const RX_IXSM: u32 = 0x04;
const RX_UDPCS: u32 = 0x10;
const RX_TCPCS: u32 = 0x20;
/// The errors it may find there, in TCP's or UDP's and in IPv4's: igb's
/// bits, and ixgbe's.
const ADVANCED_RX_SUMS: u32 = 0x2000_0000 | 0x4000_0000;
const IXGBE_RX_SUMS: u32 = 0x4000_0000 | 0x8000_0000;
/// The X710's: it looked at the checksums of IPv4 and of what is in it; it
/// skipped an IPv6 extension header, and so may have looked wrongly; and the
/// errors in IPv4's, in TCP's or UDP's, and in a tunnel's.
const I40E_RX_LOOKED: u32 = 1 << 3;
const I40E_RX_EXTENDED: u32 = 1 << 15;
const I40E_RX_SUMS: u32 = (1 << 22) | (1 << 23) | (1 << 24);
/// The X710's kinds of packet (`I40E_RX_PTYPE`) that are UDP or TCP, not in
/// fragments nor in a tunnel: over IPv4, and over IPv6.
const I40E_CHECKED: [u8; 4] = [24, 26, 90, 92];

/// The commands in the fourth byte of a legacy or advanced transmit
/// descriptor's word: the frame ends here, insert its check sequence, and
/// report when it is sent.
const TX_EOP: u64 = 0x01 << 24;
const TX_IFCS: u64 = 0x02 << 24;
const TX_RS: u64 = 0x08 << 24;
/// An advanced one's: that it is one, and to cut the packet as its context
/// says.
const TX_DEXT: u64 = 0x20 << 24;
const TX_TSE: u64 = 0x80 << 24;
/// A transmit descriptor's status: the card is done with it.
const TX_DD: u64 = 1 << 32;
/// An advanced transmit descriptor's type: data.
const TX_DTYP_DATA: u64 = 0x3 << 20;
/// Where an advanced transmit descriptor holds the frame's length again,
/// as its payload's.
const TX_PAYLEN_SHIFT: u32 = 46;
/// What an advanced transmit descriptor's word says is to be done: the IPv4
/// header's checksum, TCP's or UDP's, and, on ixgbe, that there is a context
/// to look at.
const TX_IXSM: u64 = 1 << 40;
const TX_TXSM: u64 = 1 << 41;
const TX_CC: u64 = 1 << 39;
/// A context descriptor's third dword: that it is one, and an advanced one;
/// that the packet is IPv4; and that it is TCP, not UDP.
const CONTEXT: u32 = (0x2 << 20) | (1 << 29);
const CONTEXT_IPV4: u32 = 1 << 10;
const CONTEXT_TCP: u32 = 1 << 11;

/// The X710's transmit descriptors (`I40E_TXD_QW1`): their type in the lowest
/// bits, a context's and one the card is done with (a frame's is 0); then the
/// commands.
const I40E_TX_TYPE: u64 = 0xf;
const I40E_TX_CONTEXT: u64 = 0x1;
const I40E_TX_DONE: u64 = 0xf;
const I40E_TX_EOP: u64 = 0x01 << 4;
const I40E_TX_RS: u64 = 0x02 << 4;
const I40E_TX_ICRC: u64 = 0x04 << 4;
/// What the packet is: IPv6, IPv4, or IPv4 whose checksum is to be made; and
/// TCP, or UDP.
const I40E_TX_IPV6: u64 = 0x20 << 4;
const I40E_TX_IPV4: u64 = 0x40 << 4;
const I40E_TX_IPV4_SUM: u64 = 0x60 << 4;
const I40E_TX_TCP: u64 = 0x100 << 4;
const I40E_TX_UDP: u64 = 0x300 << 4;
/// Where the lengths of its headers are, in units of 2, 4 and 4 bytes, and
/// how many bytes the descriptor's buffer has.
const I40E_TX_MAC_SHIFT: u32 = 16;
const I40E_TX_IP_SHIFT: u32 = 23;
const I40E_TX_TRANSPORT_SHIFT: u32 = 30;
const I40E_TX_BYTES_SHIFT: u32 = 34;
/// A context's command to cut the packet, and where it has how many bytes
/// are to be cut, and into pieces of how many.
const I40E_TX_CUT: u64 = 0x01 << 4;
const I40E_TX_PAYLOAD_SHIFT: u32 = 30;
const I40E_TX_PIECE_SHIFT: u32 = 50;
/// The smallest pieces it cuts a packet into, and the shortest frame it
/// sends: it takes a driver that asks for less for a malicious one, and
/// stops the queue.
const I40E_LEAST_PIECE: u16 = 64;
const I40E_SHORTEST: usize = 17;

/// Which descriptors a card's rings hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// The e1000's and e1000e's: a receive descriptor's length in the
    /// lowest two bytes of its word, its status and errors in the fifth and
    /// sixth.
    Legacy,
    /// igb's advanced descriptors, one buffer each: a receive
    /// descriptor's status and errors in the lower half of its word, its
    /// length in the next two bytes; a transmit descriptor of type data with
    /// its length twice.
    Advanced,
    /// ixgbe's, igb's but for the bits of a receive descriptor's errors.
    Ixgbe,
    /// The X710's and its family's.
    I40e,
}

/// What a receive descriptor says that the card is done with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Received {
    /// Whether its buffer ends the frame. What follows is only right then.
    pub ends: bool,
    /// How many bytes of the frame are in its buffer, which is right in
    /// every one.
    pub len: usize,
    /// Whether the frame is worth nothing.
    pub damaged: bool,
    /// Whether the card says that its TCP or UDP checksum is right. One it
    /// says is wrong is looked at again by the stack, which counts it: the
    /// 82599 also says so of a UDP datagram sent without one.
    pub checked: bool,
}

/// What a context descriptor holds.
pub type Context = [u64; 2];

impl Format {
    /// What the word of a receive descriptor says: `None` until the card is
    /// done with it.
    pub fn received(self, word: u64) -> Option<Received> {
        let (low, high) = (word as u32, (word >> 32) as u32);
        // Its status with its errors, and its length.
        let (status, len) = match self {
            Format::Legacy => (high, low & 0xffff),
            Format::Advanced | Format::Ixgbe => (low, high & 0xffff),
            Format::I40e => (low, (high >> 6) & 0x3fff),
        };
        if status & RX_DD == 0 {
            return None;
        }
        let (errors, checked) = match self {
            Format::Legacy => (LEGACY_RX_ERRORS, false),
            Format::Advanced => {
                let looked = status & RX_IXSM == 0 && status & (RX_TCPCS | RX_UDPCS) != 0;
                (ADVANCED_RX_ERRORS, looked && status & ADVANCED_RX_SUMS == 0)
            }
            Format::Ixgbe => {
                (IXGBE_RX_ERRORS, status & RX_TCPCS != 0 && status & IXGBE_RX_SUMS == 0)
            }
            Format::I40e => {
                let kind = (word >> 30) as u8;
                let looked = status & (I40E_RX_LOOKED | I40E_RX_EXTENDED) == I40E_RX_LOOKED
                    && I40E_CHECKED.contains(&kind);
                (I40E_RX_ERRORS, looked && status & I40E_RX_SUMS == 0)
            }
        };
        Some(Received {
            ends: status & RX_EOP != 0,
            len: len as usize,
            damaged: status & errors != 0,
            checked,
        })
    }

    /// Whether the word of a transmit descriptor says that the card is done
    /// with it.
    pub fn is_sent(self, word: u64) -> bool {
        match self {
            Format::I40e => word & I40E_TX_TYPE == I40E_TX_DONE,
            _ => word & TX_DD != 0,
        }
    }

    /// Whether the card was asked to say when it is done with the transmit
    /// descriptor whose word this is.
    pub fn reports(self, word: u64) -> bool {
        match self {
            Format::I40e => word & I40E_TX_TYPE == 0 && word & I40E_TX_RS != 0,
            _ => word & TX_RS != 0,
        }
    }

    /// The word of a transmit descriptor with `piece` bytes of a packet, the
    /// last ones or not, whose length is to be told as `len`, for `work` to
    /// be done to it.
    pub fn transmit_word(self, piece: usize, len: usize, last: bool, work: Option<&Work>) -> u64 {
        let ends = if last { TX_EOP | TX_RS } else { 0 };
        let (piece, len) = (piece as u64, len as u64);
        match self {
            Format::Legacy => piece | TX_IFCS | ends,
            Format::Advanced | Format::Ixgbe => {
                let own = TX_DTYP_DATA | TX_IFCS | TX_DEXT | (len << TX_PAYLEN_SHIFT);
                piece | own | ends | work.map_or(0, |work| self.advanced_work(work))
            }
            Format::I40e => {
                let ends = if last { I40E_TX_EOP | I40E_TX_RS } else { 0 };
                let work = work.map_or(0, i40e_work);
                (piece << I40E_TX_BYTES_SHIFT) | I40E_TX_ICRC | ends | work
            }
        }
    }

    /// What an advanced descriptor's word says for the card to do `work`.
    fn advanced_work(self, work: &Work) -> u64 {
        let context = if self == Format::Ixgbe { TX_CC } else { 0 };
        let cut = match (work.cut, work.headers.v6) {
            (0, _) => 0,
            (_, true) => TX_TSE,
            (_, false) => TX_TSE | TX_IXSM,
        };
        TX_TXSM | context | cut
    }

    /// The context that is to come before a packet with `payload` bytes
    /// besides its headers, for `work` to be done to it, if it needs one.
    pub fn context(self, work: &Work, payload: usize) -> Option<Context> {
        match self {
            Format::Legacy => None,
            Format::Advanced | Format::Ixgbe => Some(advanced_context(work)),
            Format::I40e if work.cut == 0 => None,
            Format::I40e => {
                let piece = u64::from(work.cut.max(I40E_LEAST_PIECE));
                let cut = I40E_TX_CONTEXT | I40E_TX_CUT;
                let payload = (payload as u64) << I40E_TX_PAYLOAD_SHIFT;
                Some([0, cut | payload | (piece << I40E_TX_PIECE_SHIFT)])
            }
        }
    }

    /// Whether the card keeps a context for the packets after the one it
    /// came before, until the next one.
    pub fn keeps_context(self) -> bool {
        self != Format::I40e
    }

    /// What a card with these descriptors does to a packet it sends.
    pub fn offloads(self) -> Offloads {
        match self {
            Format::Legacy => Offloads::default(),
            Format::Advanced | Format::Ixgbe | Format::I40e => {
                Offloads { checksums: true, cut: LARGE }
            }
        }
    }

    /// The shortest frame it can be given.
    pub fn shortest(self) -> usize {
        if self == Format::I40e { I40E_SHORTEST } else { MIN_FRAME }
    }

    /// The longest frame a card with these descriptors sends and takes,
    /// without its check sequence: igb's datasheets allow 9.5 KiB, of which
    /// every system uses an MTU of 9,216; ixgbe's 15.5 KiB, of which 9,710,
    /// the most that all its members take; the X710's 9,728 with the check
    /// sequence.
    pub fn longest(self) -> usize {
        match self {
            Format::Legacy => MAX_FRAME,
            Format::Advanced => 9_216 + BESIDES,
            Format::Ixgbe => 9_710 + BESIDES,
            Format::I40e => 9_706 + BESIDES,
        }
    }
}

/// An advanced context: how long the packet's headers are, what they are,
/// and how it is to be cut.
fn advanced_context(work: &Work) -> Context {
    let headers = &work.headers;
    let (ip, transport) = (u32::from(headers.ip), u32::from(headers.transport));
    let version = if headers.v6 { 0 } else { CONTEXT_IPV4 };
    let protocol = if headers.protocol == Transport::Tcp { CONTEXT_TCP } else { 0 };
    let cut = match work.cut {
        0 => 0,
        cut => (u32::from(cut) << 16) | ((u32::from(headers.payload) - transport) << 8),
    };
    let kind = CONTEXT | version | protocol;
    [u64::from((ip << 9) | (transport - ip)), u64::from(kind) | (u64::from(cut) << 32)]
}

/// What the word of an X710's descriptor says of a packet's headers, for the
/// card to do `work` to it.
fn i40e_work(work: &Work) -> u64 {
    let headers = &work.headers;
    let [ip, transport, payload] = [headers.ip, headers.transport, headers.payload].map(u64::from);
    let version = match (headers.v6, work.cut) {
        (true, _) => I40E_TX_IPV6,
        (false, 0) => I40E_TX_IPV4,
        (false, _) => I40E_TX_IPV4_SUM,
    };
    let protocol = if headers.protocol == Transport::Tcp { I40E_TX_TCP } else { I40E_TX_UDP };
    version
        | protocol
        | ((ip / 2) << I40E_TX_MAC_SHIFT)
        | (((transport - ip) / 4) << I40E_TX_IP_SHIFT)
        | (((payload - transport) / 4) << I40E_TX_TRANSPORT_SHIFT)
}
