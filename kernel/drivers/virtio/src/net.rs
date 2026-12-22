// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The virtio network card (virtio 1.2, section 5.1).
//!
//! The card has a receive queue (0) and a transmit queue (1). Every
//! Ethernet frame on either is preceded by a 12-byte header
//! (`virtio_net_hdr` with `num_buffers`, which virtio 1.0 always has),
//! which says what offloads apply to it ([`Header`]).
//!
//! The host is not a wire: what the card sends often goes to another
//! machine on it, or to a card that cuts packets itself. So the driver
//! hands the card packets of up to 64 KiB whose TCP and UDP checksums are
//! not made, for it to cut and finish if it has to, and takes such packets
//! from it (ADR 0674), when the card offers both ways of it. A packet
//! received that needs its checksum made has not been on a wire, and is as
//! good as one that was checked.
//!
//! Frames are copied, not lent: each queue has a block of DMA memory
//! with a slot of [`SLOT`] bytes for each of its descriptors. A longer
//! packet to send is a chain of descriptors, and one received comes in
//! several receive buffers, which the header of the first counts
//! (`VIRTIO_NET_F_MRG_RXBUF`, 5.1.6.4). Every receive slot is handed to
//! the device at the start; a frame taken out is copied to the caller's
//! buffer and its slots handed back at once. A frame to send is copied into
//! the slots of the descriptors that carry it; slots of frames the device
//! has sent are taken back as more frames are sent.
//!
//! The driver asks for the card's MAC address and link status, and for
//! the control queue with its receive filtering commands when the card
//! offers both (5.1.6.5.1). It uses the first pair of queues alone: the
//! host has joined and checked what they carry, so that a stack is not
//! kept waiting by them. Both queues raise the same MSI-X entry; the
//! control queue raises none, as its answers are polled for
//! ([`Net::set_receive`]).
//!
//! A card without the receive filtering commands is not told to filter:
//! virtio 1.2 leaves what such a card takes to the device, and the
//! driver does not count on it taking every frame
//! ([`Net::set_receive`]).

use radix_hw::{Dma, device_barrier};
use radix_nic::{BESIDES, Filtered, LARGE, MAX_FRAME, Note, Offloads, Receive, Taken, Work};
use radix_packet::{ip_at, sum};

use crate::queue::{Buffer, Queue};
use crate::{Error, Transport, feature as common_feature, status};

/// Network card feature bits.
pub mod feature {
    /// The card makes the checksums of what it is given to send.
    pub const CSUM: u64 = 1;
    /// The driver takes packets whose checksums are not made, or were
    /// checked.
    pub const GUEST_CSUM: u64 = 1 << 1;
    /// The card says how long a packet the network takes.
    pub const MTU: u64 = 1 << 3;
    /// The card has a MAC address in its configuration.
    pub const MAC: u64 = 1 << 5;
    /// The driver takes TCP packets of more than a frame, over IPv4 and
    /// IPv6.
    pub const GUEST_TSO: u64 = 1 << 7 | 1 << 8;
    /// The card cuts such packets.
    pub const HOST_TSO: u64 = 1 << 11 | 1 << 12;
    /// A packet received may be in several buffers.
    pub const MRG_RXBUF: u64 = 1 << 15;
    /// The card says whether its link is up.
    pub const STATUS: u64 = 1 << 16;
    /// The card has a control queue.
    pub const CTRL_VQ: u64 = 1 << 17;
    /// The card takes receive filtering commands on the control queue.
    pub const CTRL_RX: u64 = 1 << 18;
}

/// The bytes of the header in front of every frame.
pub const HEADER: usize = 12;
/// The bytes of a frame's slot: a header and an Ethernet frame of up to
/// 1514 bytes, with a VLAN tag, and room to spare.
pub const SLOT: usize = 2048;
/// How much of a packet its first slot holds, after the header.
const FIRST: usize = SLOT - HEADER;
/// The shortest Ethernet frame worth taking: its two addresses and its
/// type.
pub const MIN_FRAME: usize = 14;

/// The most slots a packet takes: the longest, and its header.
const PIECES: usize = (HEADER + LARGE).div_ceil(SLOT);

/// The link status bit in the configuration's `status`.
const LINK_UP: u16 = 1;
/// Where the configuration keeps the MAC address and the status.
const CONFIG_MAC: usize = 0;
const CONFIG_STATUS: usize = 6;
/// And the MTU.
const CONFIG_MTU: usize = 10;
/// The least MTU that is believed: IPv6's.
const MTU_LEAST: u16 = 1280;

const RECEIVE: u16 = 0;
const TRANSMIT: u16 = 1;
/// The control queue's number with one pair of queues (5.1.2).
const CONTROL: u16 = 2;

/// The control queue's entries: commands go one at a time, each in two
/// descriptors.
const CONTROL_ENTRIES: u16 = 4;
/// How many times the driver looks for a command's answer before it
/// gives the card up as not answering. Each look reads the device's
/// status too, as [`Transport::reset`] does for its million: a read of
/// the device is a trip to the hypervisor, which takes about as long on
/// any host, where a look at memory alone can take a few nanoseconds and
/// end the wait before a device served by another thread has answered.
const CONTROL_LOOKS: u32 = 1_000_000;
/// Where in the control memory the answer goes: after the longest
/// command.
const CONTROL_ANSWER: usize = 2048;
/// How many extra unicast addresses the MAC table takes, which is as many
/// as QEMU's device keeps; more make the card take every frame.
const MAC_TABLE_MAX: usize = 64;

/// The control commands (5.1.6.5): a class and a command in it, then the
/// command's data, and an answer byte.
mod control {
    pub const CLASS_RX: u8 = 0;
    pub const RX_PROMISC: u8 = 0;
    pub const RX_ALLMULTI: u8 = 1;
    pub const CLASS_MAC: u8 = 1;
    pub const MAC_TABLE_SET: u8 = 0;
    pub const OK: u8 = 0;
}

/// The header in front of a frame, as far as the driver reads and writes
/// it: what is left to do for a packet, or was done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Header {
    flags: u8,
    /// How the packet is to be cut: `NONE`, or by TCP over IPv4 or IPv6.
    kind: u8,
    /// How long the packet's headers are, if it is to be cut.
    headers: u16,
    /// How much payload each frame of it has.
    cut: u16,
    /// Where the bytes that the checksum covers start.
    sum_start: u16,
    /// Where the checksum is after that.
    sum_offset: u16,
    /// In how many buffers a packet came.
    buffers: u16,
}

impl Header {
    /// The checksum is to be made; its field has the pseudo-header's.
    const NEEDS_SUM: u8 = 1;
    /// The checksum was checked.
    const SOUND: u8 = 2;
    const TCP4: u8 = 1;
    const TCP6: u8 = 4;
    /// In `kind`: a frame of the packet says that there was congestion.
    const CONGESTED: u8 = 0x80;

    /// What a packet to send says that needs `work`.
    fn of(work: &Work) -> Header {
        let headers = &work.headers;
        let kind = match (work.cut, headers.v6) {
            (0, _) => 0,
            (_, false) => Header::TCP4,
            (_, true) => Header::TCP6,
        };
        Header {
            flags: Header::NEEDS_SUM,
            kind,
            headers: if work.cut > 0 { headers.payload } else { 0 },
            cut: work.cut,
            sum_start: headers.transport,
            sum_offset: headers.protocol.sum_at() as u16,
            buffers: 0,
        }
    }

    fn read(bytes: &[u8; HEADER]) -> Header {
        let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        Header {
            flags: bytes[0],
            kind: bytes[1] & !Header::CONGESTED,
            headers: word(2),
            cut: word(4),
            sum_start: word(6),
            sum_offset: word(8),
            buffers: word(10),
        }
    }

    fn bytes(&self) -> [u8; HEADER] {
        let mut bytes = [0; HEADER];
        (bytes[0], bytes[1]) = (self.flags, self.kind);
        let words = [self.headers, self.cut, self.sum_start, self.sum_offset, self.buffers];
        for (at, word) in bytes[2..].as_chunks_mut().0.iter_mut().zip(words) {
            *at = word.to_le_bytes();
        }
        bytes
    }

    /// What is known of `packet`, received with this header, whose checksum
    /// is made if no one else will. `None` for a packet to be cut that is not
    /// what the header says, and is lost.
    fn note(&self, packet: &mut [u8]) -> Option<Note> {
        let sums = self.flags & Header::NEEDS_SUM != 0;
        let checked = self.flags & (Header::NEEDS_SUM | Header::SOUND) != 0;
        if self.kind == 0 && !sums {
            return Some(Note { checked, work: None });
        }
        let (start, offset) = (usize::from(self.sum_start), usize::from(self.sum_offset));
        let work = ip_at(packet).and_then(|ip| Work::of(packet, ip, self.cut));
        let work = work.filter(|Work { headers, .. }| {
            let place = (usize::from(headers.transport), headers.protocol.sum_at());
            !sums || place == (start, offset)
        });
        if self.kind != 0 {
            let work = work.filter(|Work { headers, cut }| {
                let kind = if headers.v6 { Header::TCP6 } else { Header::TCP4 };
                headers.protocol == radix_nic::Transport::Tcp && self.kind == kind && *cut > 0
            })?;
            return Some(Note { checked, work: Some(work) });
        }
        if let Some(work) = work {
            return Some(Note { checked, work: Some(Work { cut: 0, ..work }) });
        }
        // Of a protocol that is not looked into: the sum is made as the
        // header says, wherever it is.
        let sum = !sum::of(packet.get(start..)?);
        packet.get_mut(start + offset..start + offset + 2)?.copy_from_slice(&sum.to_be_bytes());
        Some(Note { checked: false, work: None })
    }
}

/// What the card is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// Its MAC address: the card's own, or the one the driver was given
    /// when the card has none.
    pub mac: [u8; 6],
    /// Whether the card says whether its link is up; without it, the link
    /// is taken to be up.
    pub link_status: bool,
    /// How long a packet the host says its network takes, if it does.
    pub mtu: Option<u16>,
    /// How many frames the card holds for the driver at once.
    pub receive_slots: u16,
    /// How many frames the driver can have waiting to be sent.
    pub transmit_slots: u16,
}

/// A virtio network card, set up and running.
pub struct Net {
    transport: Transport,
    receive: Queue,
    transmit: Queue,
    /// A slot for each receive descriptor.
    received: Dma,
    /// A slot for each transmit descriptor.
    sending: Dma,
    info: Info,
    offloads: Offloads,
    /// Whether what is received comes in as many buffers as it takes: a
    /// long frame, or a packet the host has joined.
    pieces: bool,
    /// Whether the host gives packets of more than a frame.
    joins: bool,
    /// How many slots the longest packet to send takes.
    most: usize,
    /// The longest frame to send now, and the longest that it can be told to
    /// be.
    sends: usize,
    longest: usize,
    /// Frames received that were not whole or not a frame's length, and
    /// dropped.
    dropped: u64,
    /// The control queue, if the card has it with the receive filtering
    /// commands.
    control: Option<Control>,
}

/// The control queue and the memory its commands and answers go in.
struct Control {
    queue: Queue,
    memory: Dma,
    /// Whether the card did not answer a command, or said it needs a
    /// reset: its buffers may still be in use, so no more commands are
    /// sent.
    broken: bool,
}

impl Net {
    /// Sets the card up: resets it, agrees on features, reads its MAC
    /// address (taking `fallback_mac` when it has none, which should be a
    /// random, locally administered address), sets up its first pair of
    /// queues with their interrupts on MSI-X entry `vector`, hands every
    /// receive slot to the card and tells it the driver is ready. `alloc`
    /// gives zeroed DMA memory, in pages.
    pub fn new(
        transport: Transport,
        vector: u16,
        fallback_mac: [u8; 6],
        alloc: &mut dyn FnMut(usize) -> Option<Dma>,
    ) -> Result<Net, Error> {
        if !transport.reset() {
            return Err(Error::DeviceFailed);
        }
        transport.add_status(status::ACKNOWLEDGE);
        transport.add_status(status::DRIVER);
        let offered = transport.device_features();
        if offered & common_feature::VERSION_1 == 0 {
            transport.add_status(status::FAILED);
            return Err(Error::MissingFeature("virtio 1.0"));
        }
        let mut wanted = feature::MAC
            | feature::STATUS
            | common_feature::EVENT_IDX
            | common_feature::ACCESS_PLATFORM;
        // A packet of 64 KiB must fit in the queue several times. The host
        // may only send such ones if their parts can be told.
        let roomy = |queue: u16| transport.queue_size(queue) >= 4 * PIECES as u16;
        let sending = feature::CSUM | feature::HOST_TSO;
        wanted |=
            if offered & sending == sending && roomy(TRANSMIT) { sending } else { feature::CSUM };
        let pieces = offered & feature::MRG_RXBUF != 0 && roomy(RECEIVE);
        if pieces {
            wanted |= feature::MRG_RXBUF;
        }
        let receiving = feature::GUEST_CSUM | feature::GUEST_TSO;
        let joins = pieces && offered & receiving == receiving;
        wanted |= if joins { receiving } else { feature::GUEST_CSUM };
        // The commands are of no use without the queue they go on.
        let filtering = feature::CTRL_VQ | feature::CTRL_RX;
        if offered & filtering == filtering && transport.queues() > CONTROL {
            wanted |= filtering;
        }
        // Frames longer than a slot need several each way, and no offload:
        // a host whose network has none takes them too. One whose network
        // takes longer packets than the driver can receive is told that the
        // driver does not know its MTU.
        let jumbo = pieces && roomy(TRANSMIT);
        let mtu = (offered & feature::MTU != 0)
            .then(|| transport.read_config(|config| config.read16(CONFIG_MTU)))
            .filter(|&mtu| mtu >= MTU_LEAST && (jumbo || usize::from(mtu) + BESIDES <= MAX_FRAME));
        if mtu.is_some() {
            wanted |= feature::MTU;
        }
        let features = common_feature::VERSION_1 | (offered & wanted);
        if let Err(err) = transport.set_driver_features(features) {
            transport.add_status(status::FAILED);
            return Err(err);
        }
        transport.no_config_interrupt();
        let mac = if features & feature::MAC != 0 {
            transport.read_config(|config| core::array::from_fn(|i| config.read8(CONFIG_MAC + i)))
        } else {
            fallback_mac
        };
        let fail = |err: Error| {
            transport.add_status(status::FAILED);
            err
        };
        let size = crate::queue::MAX_SIZE;
        let mut receive =
            Queue::new(&transport, RECEIVE, size, vector, features, (0, 0), alloc).map_err(fail)?;
        let transmit = Queue::new(&transport, TRANSMIT, size, vector, features, (0, 0), alloc)
            .map_err(fail)?;
        let control = if features & feature::CTRL_RX != 0 {
            let no_vector = crate::NO_VECTOR;
            let mut queue = Queue::new(
                &transport,
                CONTROL,
                CONTROL_ENTRIES,
                no_vector,
                features,
                (0, 0),
                alloc,
            )
            .map_err(fail)?;
            queue.set_quiet(true);
            let Some(memory) = alloc(1) else {
                transport.reset();
                return Err(Error::NoMemory);
            };
            Some(Control { queue, memory, broken: false })
        } else {
            None
        };
        let slots = |queue: &Queue| (usize::from(queue.size()) * SLOT).div_ceil(4096);
        let Some(received) = alloc(slots(&receive)) else {
            transport.reset();
            return Err(Error::NoMemory);
        };
        let Some(sending) = alloc(slots(&transmit)) else {
            transport.reset();
            return Err(Error::NoMemory);
        };
        // Every receive slot to the card, before it may use the queue.
        for _ in 0..receive.size() {
            Net::give(&mut receive, &received)?;
        }
        let cuts = features & feature::HOST_TSO != 0;
        let offloads = Offloads {
            checksums: features & feature::CSUM != 0,
            cut: if cuts { LARGE } else { 0 },
        };
        let info = Info {
            mac,
            link_status: features & feature::STATUS != 0,
            mtu,
            receive_slots: receive.size(),
            transmit_slots: transmit.size(),
        };
        transport.add_status(status::DRIVER_OK);
        receive.notify();
        Ok(Net {
            transport,
            receive,
            transmit,
            received,
            sending,
            info,
            offloads,
            pieces,
            joins,
            most: if cuts { PIECES } else { 1 },
            sends: MAX_FRAME,
            longest: match mtu {
                Some(mtu) => usize::from(mtu) + BESIDES,
                None if jumbo => LARGE,
                None => MAX_FRAME,
            },
            dropped: 0,
            control,
        })
    }

    /// Hands the card the receive slot of the next free descriptor.
    fn give(receive: &mut Queue, slots: &Dma) -> Result<(), Error> {
        let head = receive.next_free();
        let phys = slots.phys() + (usize::from(head) * SLOT) as u64;
        receive.add(1, |_| Buffer { phys, len: SLOT as u32, device_writes: true })?;
        Ok(())
    }

    /// What the card is.
    pub fn info(&self) -> Info {
        self.info
    }

    /// Whether the link is up, as the card says it is.
    pub fn link_up(&self) -> bool {
        !self.info.link_status
            || self.transport.read_config(|config| config.read16(CONFIG_STATUS)) & LINK_UP != 0
    }

    /// Whether the card asks to be reset after an error.
    pub fn failed(&self) -> bool {
        self.transport.status() & status::NEEDS_RESET != 0
    }

    /// What the card does itself for the packets it sends.
    pub fn offloads(&self) -> Offloads {
        self.offloads
    }

    /// Whether the card gives packets of more than a frame, up to [`LARGE`]
    /// bytes.
    pub fn joins(&self) -> bool {
        self.joins
    }

    /// The longest frame the driver can be told to send
    /// ([`Net::set_longest`]): as the host's network takes, if it says so.
    pub fn longest(&self) -> usize {
        self.longest
    }

    /// Sends frames of up to `bytes` from now on, which is
    /// [`radix_nic::MAX_FRAME`] until this is called. Frames as long as
    /// [`Net::longest`] are received whatever it is.
    ///
    /// # Errors
    ///
    /// [`radix_nic::Error::Unsupported`] past [`Net::longest`].
    pub fn set_longest(&mut self, bytes: usize) -> Result<(), radix_nic::Error> {
        if bytes > self.longest {
            return Err(radix_nic::Error::Unsupported("such long frames"));
        }
        self.sends = bytes;
        let whole = (HEADER + bytes).div_ceil(SLOT);
        self.most = if self.offloads.cut > 0 { PIECES } else { whole };
        Ok(())
    }

    /// Copies the next frame the card received into `frame`, without its
    /// header, and hands its slots back to the card. Returns its length and
    /// what the card says of it, or `None` when no frame waits. A frame
    /// longer than `frame` is cut to it; frames shorter than an Ethernet
    /// header, or that are not what the card says of them, are dropped and
    /// counted ([`Net::dropped`]). Call [`Net::notify`] after taking frames,
    /// so that the card sees the slots handed back.
    pub fn receive(&mut self, frame: &mut [u8]) -> Option<Taken> {
        // At most a queue's worth of frames dropped in one call.
        for _ in 0..self.receive.size() {
            let mut header = [0; HEADER];
            let mut len = self.piece(&mut header, &mut *frame)?;
            let header = Header::read(&header);
            // The card puts all the buffers of a packet in the queue at
            // once.
            for _ in 1..if self.pieces { header.buffers } else { 1 } {
                let at = len.unwrap_or(0).min(frame.len());
                let Some(more) = self.piece(&mut [], &mut frame[at..]) else {
                    len = None;
                    break;
                };
                len = len.zip(more).map(|(len, more)| len + more);
            }
            let len = len.filter(|len| *len >= MIN_FRAME).map(|len| len.min(frame.len()));
            let taken = len.and_then(|len| {
                let note = header.note(&mut frame[..len])?;
                Some(Taken { len, note })
            });
            if taken.is_some() {
                return taken;
            }
            self.dropped += 1;
        }
        None
    }

    /// Copies the next buffer the card filled into `header` and then
    /// `frame`, and hands its slot back: how many bytes it has after the
    /// header, more than were copied if `frame` is shorter; `Some(None)` if
    /// it cannot have as many as the card says; `None` if there is none.
    fn piece(&mut self, header: &mut [u8], frame: &mut [u8]) -> Option<Option<usize>> {
        let (head, written) = self.receive.used()?;
        device_barrier();
        let written = written as usize;
        let len = (header.len()..=SLOT).contains(&written).then(|| written - header.len());
        if let Some(len) = len {
            let start = usize::from(head) * SLOT;
            self.received.read(start, header);
            let len = len.min(frame.len());
            self.received.read(start + header.len(), &mut frame[..len]);
        }
        // The chain was one descriptor, now free again: the next head
        // handed out is it, so the slot handed back is its own.
        let given = Net::give(&mut self.receive, &self.received);
        debug_assert!(given.is_ok());
        Some(len)
    }

    /// Whether a packet can be sent now, as long as any: enough transmit
    /// descriptors are free once the frames the card sent are taken back.
    pub fn can_send(&mut self) -> bool {
        self.reclaim();
        usize::from(self.transmit.free()) >= self.most
    }

    /// Takes back the slots of the frames the card has sent.
    fn reclaim(&mut self) {
        while self.transmit.used().is_some() {}
    }

    /// Copies `frame` (an Ethernet frame without its header) into a free
    /// transmit slot and hands it to the card. Call [`Net::notify`] after
    /// the frames of a batch, so that the card takes them together.
    pub fn send(&mut self, frame: &[u8]) -> Result<(), Error> {
        if frame.len() > self.sends {
            return Err(Error::BadRequest);
        }
        self.put(frame, Header::default(), None)
    }

    /// As [`Net::send`], for a packet that the card is to do `work` for,
    /// within what [`Net::offloads`] says.
    pub fn send_with(&mut self, packet: &[u8], work: Work) -> Result<(), Error> {
        let longest = if work.cut > 0 { self.offloads.cut } else { self.sends };
        if !self.offloads.checksums || packet.len() > longest {
            return Err(Error::BadRequest);
        }
        let headers = &work.headers;
        let covered = packet.len() - usize::from(headers.transport).min(packet.len());
        let sum = headers.pseudo(packet, covered);
        self.put(packet, Header::of(&work), Some((headers.sum_at(), sum)))
    }

    /// Hands the card `packet` after `header`, with `sum`, a checksum and
    /// where it is, in place of its own.
    fn put(
        &mut self,
        packet: &[u8],
        header: Header,
        sum: Option<(usize, u16)>,
    ) -> Result<(), Error> {
        if packet.len() < MIN_FRAME {
            return Err(Error::BadRequest);
        }
        let len = HEADER + packet.len();
        let count = len.div_ceil(SLOT);
        self.reclaim();
        if usize::from(self.transmit.free()) < count {
            return Err(Error::Full);
        }
        let start = |desc: u16| usize::from(desc) * SLOT;
        let head = self.transmit.next_free();
        self.sending.write(start(head), &header.bytes());
        let (first, rest) = packet.split_at(packet.len().min(FIRST));
        self.sending.write(start(head) + HEADER, first);
        // The headers are in the first slot.
        if let Some((at, sum)) = sum
            && at + 2 <= first.len()
        {
            self.sending.write(start(head) + HEADER + at, &sum.to_be_bytes());
        }
        let mut descs = [head; PIECES];
        for (index, piece) in rest.chunks(SLOT).enumerate() {
            descs[index + 1] = self.transmit.next_free_after(descs[index]);
            self.sending.write(start(descs[index + 1]), piece);
        }
        let phys = self.sending.phys();
        self.transmit.add(count, |i| Buffer {
            phys: phys + start(descs[i]) as u64,
            len: (len - i * SLOT).min(SLOT) as u32,
            device_writes: false,
        })?;
        Ok(())
    }

    /// Rings the card's doorbells for the frames sent and the receive
    /// slots handed back since the last time.
    pub fn notify(&mut self) {
        self.receive.notify();
        self.transmit.notify();
    }

    /// How many frames were dropped as damaged, too short or too long.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// How many used entries the card gave that named no buffer in
    /// flight, on both queues: a card that misbehaves.
    pub fn bad_entries(&self) -> u32 {
        self.receive.bad_entries().saturating_add(self.transmit.bad_entries())
    }

    /// Changes which frames the card takes besides those for its own
    /// address and broadcast.
    ///
    /// With the control queue, [`Receive::Own`] and [`Receive::Extra`]
    /// send the MAC table with the extra addresses and no multicast
    /// addresses, then turn all-multicast on and promiscuous mode off, so
    /// that the card is [`Filtered::Exact`]; more than 64 addresses, and
    /// [`Receive::All`], turn promiscuous mode on, and the first answers
    /// [`Filtered::Promiscuous`].
    ///
    /// A card without the control queue and the filtering commands gets
    /// no command: virtio 1.2 does not say what such a card takes, only
    /// that the commands are best effort, so the driver does not count on
    /// it taking every frame (QEMU's does, as it starts in promiscuous
    /// mode, but another device need not).
    ///
    /// # Errors
    ///
    /// [`radix_nic::Error::Unsupported`] without the control queue;
    /// [`radix_nic::Error::Timeout`] if the card does not answer within
    /// [`CONTROL_LOOKS`] looks, and [`radix_nic::Error::Device`] if it
    /// says it needs a reset meanwhile, after either of which it takes no
    /// more commands; [`radix_nic::Error::Device`] if it answers that a
    /// command failed.
    pub fn set_receive(&mut self, receive: Receive<'_>) -> Result<Filtered, radix_nic::Error> {
        let Some(queue) = &mut self.control else {
            return Err(radix_nic::Error::Unsupported("receive filtering"));
        };
        let transport = &self.transport;
        let extra: &[[u8; 6]] = if let Receive::Extra(macs) = receive { macs } else { &[] };
        if receive == Receive::All || extra.len() > MAC_TABLE_MAX {
            queue.send(transport, &[control::CLASS_RX, control::RX_PROMISC, 1])?;
            return Ok(if receive == Receive::All {
                Filtered::Exact
            } else {
                Filtered::Promiscuous
            });
        }
        // The unicast table, then the empty multicast table, each a count
        // and that many addresses (5.1.6.5.2).
        let mut table = [0u8; 2 + 4 + 6 * MAC_TABLE_MAX + 4];
        table[..2].copy_from_slice(&[control::CLASS_MAC, control::MAC_TABLE_SET]);
        table[2..6].copy_from_slice(&(extra.len() as u32).to_le_bytes());
        for (i, mac) in extra.iter().enumerate() {
            table[6 + 6 * i..12 + 6 * i].copy_from_slice(mac);
        }
        // Promiscuous mode goes off last: until the table and every group
        // are taken, the card drops no frame of an address asked for, and
        // a command that fails leaves it taking more frames, not fewer.
        queue.send(transport, &table[..6 + 6 * extra.len() + 4])?;
        queue.send(transport, &[control::CLASS_RX, control::RX_ALLMULTI, 1])?;
        queue.send(transport, &[control::CLASS_RX, control::RX_PROMISC, 0])?;
        Ok(Filtered::Exact)
    }

    /// Resets the card: it stops using every buffer it was given.
    pub fn reset(&self) {
        self.transport.reset();
    }
}

impl Control {
    /// Sends the command `bytes` (class, command and data) to the card
    /// `transport` reaches and waits for its answer.
    fn send(&mut self, transport: &Transport, bytes: &[u8]) -> Result<(), radix_nic::Error> {
        if self.broken {
            return Err(radix_nic::Error::Timeout("the control queue after no answer"));
        }
        self.memory.write(0, bytes);
        self.memory.write8(CONTROL_ANSWER, !control::OK);
        let phys = self.memory.phys();
        let len = bytes.len() as u32;
        let added = self.queue.add(2, |i| match i {
            0 => Buffer { phys, len, device_writes: false },
            _ => Buffer { phys: phys + CONTROL_ANSWER as u64, len: 1, device_writes: true },
        });
        if added.is_err() {
            return Err(radix_nic::Error::Device("the control queue is full"));
        }
        self.queue.notify();
        for _ in 0..CONTROL_LOOKS {
            if self.queue.used().is_some() {
                device_barrier();
                if self.memory.read8(CONTROL_ANSWER) != control::OK {
                    return Err(radix_nic::Error::Device("a receive filter command was refused"));
                }
                return Ok(());
            }
            if transport.status() & status::NEEDS_RESET != 0 {
                break;
            }
        }
        self.broken = true;
        if transport.status() & status::NEEDS_RESET != 0 {
            return Err(radix_nic::Error::Device("it needs a reset"));
        }
        Err(radix_nic::Error::Timeout("a receive filter command"))
    }
}

impl Drop for Net {
    /// Resets the card before its queues and slots are given back, so
    /// that it writes to none of them after.
    fn drop(&mut self) {
        self.transport.reset();
    }
}
