// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An interface's link as smoltcp's device, for as long as a poll takes,
//! and what a packet passes by on its way between the two: the hooks, the
//! firewall's among them, the captures and the counters.

use core::num::NonZeroUsize;

use radix_packet::{IP_MOST, Work};
use smoltcp::phy::{self, Checksum, ChecksumCapabilities, DeviceCapabilities, PacketMeta};
use smoltcp::time::Instant;

use crate::large::{Packets, Waiting};
use crate::{
    Counted, ETHERNET_HEADER, Hearing, Hooks, Hush, Link, Loopback, Medium, Note, Tap, filter,
    ipv6, loopback,
};

/// What an interface's packets pass by on their way.
pub(crate) struct Way<'a> {
    pub counted: &'a Counted,
    pub now: u64,
    /// What the packets of its link pass through, and the datagrams the
    /// interface sent lately, whose answers it lets in: `lo`'s have none.
    pub through: Option<(Hooks, &'a core::cell::RefCell<filter::Flows>)>,
    /// Who hears the errors it receives.
    pub hearing: Option<Hearing<'a>>,
    /// Who sees its frames.
    pub tap: Option<&'a Tap>,
    /// What it keeps quiet, when it keeps anything quiet.
    pub hush: Option<&'a Hush>,
}

impl Way<'_> {
    /// Hands the packet `buffer` starts with, of `len` bytes, which the
    /// stack wrote, to an interface above `link`, or to `link`. `rest` is
    /// for a packet that may be cut: where its frames are made, and where
    /// it is kept if the link has no room for all of them. One without is
    /// lost when the link has none.
    fn send<L: Link>(
        &self,
        link: &mut L,
        buffer: &mut [u8],
        len: usize,
        mut note: Note,
        rest: Option<Rest<'_>>,
    ) {
        let medium = link.medium();
        let packet = &mut buffer[..len];
        if self.hush.is_some_and(|hush| hush.hushes(packet, medium)) {
            self.counted.dropped(note.frames(packet));
            return;
        }
        let above =
            self.through.is_some_and(|(hooks, _)| (hooks.divert)(hooks.number, packet, note));
        if !above && !link.can_send() {
            self.counted.dropped(note.frames(packet));
            return;
        }
        if let Some((_, flows)) = self.through {
            flows.borrow_mut().sent(packet, medium, self.now);
        }
        Tap::saw(self.tap, packet, medium, true, &mut note);
        if above {
            self.counted.handed(true, note.frames(packet), note.bytes(packet));
            return;
        }
        let mut waiting = Waiting::new(len, note.work);
        match rest {
            Some(rest) => {
                if !waiting.push(link, buffer, rest.scratch, self.counted) {
                    *rest.waiting = Some(waiting);
                }
            }
            // One frame, which the link had room for just now.
            None => {
                waiting.push(link, buffer, &mut [], self.counted);
            }
        }
    }
}

/// The link as smoltcp's device, while the stack polls.
pub(crate) struct Phy<'a, L: Link> {
    pub link: &'a mut L,
    /// Whether the link is the loopback link, whose packets are written
    /// and read in place.
    in_place: bool,
    packets: &'a mut Packets,
    /// The interface's MTU.
    mtu: usize,
    pub way: Way<'a>,
    /// The interface's IPv6 state, which hears the router advertisements
    /// and the claims on its addresses that come.
    pub ipv6: Option<&'a mut ipv6::Ipv6>,
}

impl<'a, L: Link> Phy<'a, L> {
    pub fn new(
        link: &'a mut L,
        packets: &'a mut Packets,
        mtu: usize,
        counted: &'a Counted,
    ) -> Phy<'a, L> {
        let in_place = link.loopback().is_some();
        let way = Way { counted, now: 0, through: None, hearing: None, tap: None, hush: None };
        Phy { link, in_place, packets, mtu, way, ipv6: None }
    }

    /// Takes the next packet that is for the stack into the receive buffer:
    /// its length.
    fn take(&mut self) -> Option<usize> {
        let medium = self.link.medium();
        let Packets { receive, ahead, intake, .. } = &mut *self.packets;
        let way = &self.way;
        loop {
            // What a LAN port sent the machine comes first: it is sorted
            // already, and goes through the firewall alone.
            let inward = way.through.and_then(|(hooks, _)| (hooks.inward)(hooks.number, receive));
            let mut taken = match inward {
                Some(taken) => taken,
                None => intake.take(self.link, receive, ahead)?,
            };
            taken.len = taken.len.min(receive.len());
            let packet = &mut receive[..taken.len];
            way.counted.received(taken.note.frames(packet), taken.note.bytes(packet));
            // Seen before anything takes it, as Linux's captures see a
            // frame its firewall drops.
            Tap::saw(way.tap, packet, medium, false, &mut taken.note);
            if way.hush.is_some_and(|hush| hush.hushes(packet, medium)) {
                continue;
            }
            // A VLAN's, a bridge's or a LAN port's goes no further. A
            // tunnel's packets are for its stack alone.
            if let Some((hooks, _)) = way.through
                && medium == Medium::Ethernet
                && inward.is_none()
                && (hooks.sift)(hooks.number, packet, taken.note)
            {
                continue;
            }
            // The stack does not look at TCP's and UDP's checksums again.
            if !taken.note.checked {
                way.counted.damaged();
                continue;
            }
            // Nor does one that the firewall keeps out.
            let Some((hooks, flows)) = way.through else { return Some(taken.len) };
            let Some(inbound) = filter::inbound(packet, medium) else { return Some(taken.len) };
            if flows.borrow().answers(&inbound, way.now)
                || (hooks.admit)(hooks.number, &inbound, way.now)
            {
                return Some(taken.len);
            }
        }
    }
}

/// A frame received: copied from the card, or a loopback packet in place
/// (counted as it is read).
pub(crate) enum Received<'a> {
    Copied(&'a [u8]),
    InPlace(loopback::Oldest<'a>, &'a Way<'a>),
}

/// What a packet that may be cut needs besides its buffer.
pub(crate) struct Rest<'a> {
    /// Where its frames are made.
    scratch: &'a mut [u8],
    /// Where it is kept until the link has room for the rest of it.
    waiting: &'a mut Option<Waiting>,
}

/// A packet to send: written to one of the stack's buffers for the link to
/// copy, or in place in the loopback link's ring, there or as the answer to
/// the packet received. `spare` takes a loopback packet with no room, which
/// is lost. Each is counted as it goes.
pub(crate) enum Sending<'a, L: Link> {
    Copied {
        link: &'a mut L,
        buffer: &'a mut [u8],
        /// None for an answer, which is one frame.
        rest: Option<Rest<'a>>,
        /// The bytes of TCP payload in each of its frames, if it is to be
        /// cut.
        cut: u16,
        way: &'a Way<'a>,
    },
    InPlace {
        link: &'a mut Loopback,
        spare: &'a mut [u8],
        counted: &'a Counted,
    },
    Answer {
        answer: loopback::Answer<'a>,
        spare: &'a mut [u8],
        counted: &'a Counted,
    },
}

impl phy::RxToken for Received<'_> {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        match self {
            Received::Copied(frame) => f(frame),
            Received::InPlace(packet, way) => packet.read(|packet| {
                way.counted.received(1, packet.len());
                Tap::saw_whole(way.tap, packet, Medium::Ip, false);
                if let Some(hearing) = &way.hearing {
                    hearing.hear(packet, Medium::Ip, way.counted);
                }
                f(packet)
            }),
        }
    }
}

/// `write`, which writes a loopback packet of `len` bytes, counting it as
/// sent, or as lost when it is written to the spare buffer at `spare_at`,
/// out of the ring.
fn counted_write<R>(
    len: usize,
    spare_at: usize,
    counted: &Counted,
    write: impl FnOnce(&mut [u8]) -> R,
) -> impl FnOnce(&mut [u8]) -> R {
    move |packet: &mut [u8]| {
        counted.handed(packet.as_ptr().addr() != spare_at, 1, len);
        write(packet)
    }
}

impl<L: Link> phy::TxToken for Sending<'_, L> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        match self {
            Sending::Copied { link, buffer, rest, cut, way } => {
                // smoltcp asks for no more than the capabilities' largest
                // packet, which is no longer than the buffer. Were it to
                // ask for more, a packet cut short would be wrong: it is
                // written, but not sent.
                let room = buffer.len();
                let packet = &mut buffer[..len.min(room)];
                let result = f(packet);
                if len > room {
                    way.counted.dropped(1);
                    return result;
                }
                let ip = match link.medium() {
                    Medium::Ethernet => ETHERNET_HEADER,
                    Medium::Ip => 0,
                };
                let whole = cut == 0 && !link.needs_checksums();
                let work = if whole { None } else { Work::of(packet, ip, cut) };
                way.send(link, buffer, len, Note { checked: true, work }, rest);
                result
            }
            Sending::InPlace { link, spare, counted } => {
                let write = counted_write(len, spare.as_ptr().addr(), counted, f);
                link.send_with(len, spare, write)
            }
            Sending::Answer { answer, spare, counted } => {
                let write = counted_write(len, spare.as_ptr().addr(), counted, f);
                answer.send_with(len, spare, write)
            }
        }
    }

    fn set_meta(&mut self, meta: PacketMeta) {
        if let Sending::Copied { cut, .. } = self {
            *cut = meta.segmentation_offload_size.map_or(0, core::num::NonZeroU16::get);
        }
    }
}

impl<L: Link> phy::Device for Phy<'_, L> {
    type RxToken<'b>
        = Received<'b>
    where
        Self: 'b;
    type TxToken<'b>
        = Sending<'b, L>
    where
        Self: 'b;

    fn receive(&mut self, _now: Instant) -> Option<(Received<'_>, Sending<'_, L>)> {
        if self.in_place {
            let way = &self.way;
            // A packet kept quiet is taken out of the ring unread: it was
            // counted as sent, and is counted as dropped now.
            if let Some(hush) = way.hush {
                let link = self.link.loopback()?;
                while let Some((packet, _)) = link.oldest() {
                    if !hush.hushes(packet.bytes(), Medium::Ip) {
                        break;
                    }
                    packet.read(|_| ());
                    way.counted.dropped(1);
                }
            }
            let (packet, answer) = self.link.loopback()?.oldest()?;
            let spare = &mut *self.packets.transmit;
            let answer = Sending::Answer { answer, spare, counted: way.counted };
            return Some((Received::InPlace(packet, way), answer));
        }
        let len = self.take()?;
        let medium = self.link.medium();
        let Packets { receive, frame, .. } = &mut *self.packets;
        let packet = &receive[..len];
        if let Some(ipv6) = self.ipv6.as_deref_mut()
            && ipv6.enabled()
            && let Some(heard) = ipv6::hear(packet)
        {
            ipv6.heard(heard, self.way.now);
        }
        if let Some(hearing) = &self.way.hearing {
            hearing.hear(packet, medium, self.way.counted);
        }
        // The transmit buffer may hold a packet the link had no room for:
        // an answer, which is one frame, is written beside it.
        let sending =
            Sending::Copied { link: self.link, buffer: frame, rest: None, cut: 0, way: &self.way };
        Some((Received::Copied(packet), sending))
    }

    fn transmit(&mut self, _now: Instant) -> Option<Sending<'_, L>> {
        let counted = self.way.counted;
        if self.in_place {
            let link = self.link.loopback()?;
            let spare = &mut *self.packets.transmit;
            return link.can_send().then_some(Sending::InPlace { link, spare, counted });
        }
        if !self.packets.send_rest(self.link, counted) || !self.link.can_send() {
            return None;
        }
        let Packets { transmit, frame, waiting, .. } = &mut *self.packets;
        let rest = Some(Rest { scratch: frame, waiting });
        Some(Sending::Copied { link: self.link, buffer: transmit, rest, cut: 0, way: &self.way })
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        let header = match self.link.medium() {
            Medium::Ethernet => {
                caps.medium = phy::Medium::Ethernet;
                ETHERNET_HEADER
            }
            Medium::Ip => {
                caps.medium = phy::Medium::Ip;
                0
            }
        };
        caps.max_transmission_unit = header + self.mtu;
        // TCP's and UDP's checksums are made and checked beside the stack,
        // by the card if it does, and its long packets cut there; the rest
        // is made and checked here, in software. A link that cannot damage
        // a frame needs none.
        let both = if self.link.needs_checksums() { Checksum::Both } else { Checksum::None };
        let mut checksum = ChecksumCapabilities::default();
        checksum.ipv4 = both;
        checksum.icmpv4 = both;
        checksum.icmpv6 = both;
        checksum.udp = Checksum::None;
        checksum.tcp = Checksum::None;
        caps.checksum = checksum;
        let most = self.packets.transmit.len().min(header + IP_MOST);
        if !self.in_place && most > caps.max_transmission_unit {
            caps.segmentation.tcpv4 = NonZeroUsize::new(most);
            caps.segmentation.tcpv6 = NonZeroUsize::new(most);
        }
        caps
    }
}
