// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The network driver against a simulated virtio-net card: the same PCI
//! configuration space as the block tests, a BAR with two queues, and a
//! wire whose frames the test puts in and takes out.

use std::sync::{Arc, Mutex};
use std::vec::Vec;

use radix_hw::{Mmio, Registers, fake_memory, fake_memory_write};
use radix_nic::{Filtered, LARGE, MAX_FRAME, Note, Offloads, Receive, Taken, Work};
use radix_packet::{Cutter, Headers, is_sound};

use crate::net::{HEADER, Net, SLOT, feature};
use crate::tests::{BAR_SIZE, alloc, function};
use crate::{Error, Transport, feature as common_feature, status};

const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];

#[derive(Clone, Copy, Default)]
struct Ring {
    size: u16,
    desc: u64,
    driver: u64,
    device: u64,
    enabled: bool,
    last_avail: u16,
    used_idx: u16,
}

#[derive(Default)]
struct State {
    device_select: u32,
    driver_select: u32,
    driver_features: u64,
    status: u8,
    select: u16,
    rings: [Ring; 3],
    link_up: bool,
    /// Frames the driver sent, without their headers, cut and with their
    /// checksums made.
    sent: Vec<Vec<u8>>,
    /// How many packets they were.
    packets: usize,
    /// Whether the card takes frames to send when its doorbell rings.
    stalled: bool,
    /// The control commands the card took: class, command and data.
    commands: Vec<Vec<u8>>,
    /// The answer the card gives them, and whether it gives none.
    control_answer: u8,
    control_silent: bool,
    /// What it says the network's MTU is.
    mtu: u16,
}

/// Buffers the driver handed over: the head of their chain, the address and
/// length of each, and whether the card writes them.
type Chain = (u16, Vec<(u64, usize)>, bool);

struct Card {
    state: Mutex<State>,
    features: u64,
}

fn read_mem(phys: u64, len: usize) -> Vec<u8> {
    let mut out = std::vec![0u8; len];
    fake_memory(phys, &mut out);
    out
}

fn u16_at(phys: u64) -> u16 {
    u16::from_le_bytes(read_mem(phys, 2).try_into().unwrap())
}

impl Card {
    fn new(features: u64) -> Arc<Card> {
        let state = State { link_up: true, ..State::default() };
        Arc::new(Card { state: Mutex::new(state), features })
    }

    /// The next chain the driver made available on `ring`, if any.
    fn next(ring: &mut Ring) -> Option<Chain> {
        let size = u64::from(ring.size);
        if u16_at(ring.driver + 2) == ring.last_avail {
            return None;
        }
        let head = u16_at(ring.driver + 4 + 2 * (u64::from(ring.last_avail) % size));
        ring.last_avail = ring.last_avail.wrapping_add(1);
        let mut buffers = Vec::new();
        let mut desc = head;
        loop {
            let d = read_mem(ring.desc + 16 * u64::from(desc), 16);
            let word = |at: usize| u16::from_le_bytes([d[at], d[at + 1]]);
            let addr = u64::from_le_bytes(d[0..8].try_into().unwrap());
            buffers.push((addr, u32::from_le_bytes(d[8..12].try_into().unwrap()) as usize));
            if word(12) & 1 == 0 {
                return Some((head, buffers, word(12) & 2 != 0));
            }
            desc = word(14);
        }
    }

    fn put_used(ring: &mut Ring, head: u16, len: u32) {
        let slot = ring.device + 4 + 8 * (u64::from(ring.used_idx) % u64::from(ring.size));
        fake_memory_write(slot, &u32::from(head).to_le_bytes());
        fake_memory_write(slot + 4, &len.to_le_bytes());
        ring.used_idx = ring.used_idx.wrapping_add(1);
        fake_memory_write(ring.device + 2, &ring.used_idx.to_le_bytes());
    }

    /// Takes every frame the driver made available to send.
    fn transmit(s: &mut State) {
        let ring = &mut s.rings[1];
        while let Some((head, buffers, writes)) = Card::next(ring) {
            assert!(!writes, "the card writes no frame it sends");
            let bytes: Vec<u8> =
                buffers.iter().flat_map(|&(addr, len)| read_mem(addr, len)).collect();
            let (header, packet) = bytes.split_at(HEADER);
            s.sent.extend(finish(header, packet.to_vec()));
            s.packets += 1;
            Card::put_used(ring, head, 0);
        }
        // Told of what comes next, with event indexes.
        let event = ring.device + 4 + 8 * u64::from(ring.size);
        fake_memory_write(event, &ring.last_avail.to_le_bytes());
    }

    /// Takes every command the driver made available on the control
    /// queue, and answers each with the state's answer.
    fn control(s: &mut State) {
        let answer = s.control_answer;
        let ring = &mut s.rings[2];
        let mut taken = Vec::new();
        while u16_at(ring.driver + 2) != ring.last_avail {
            let head =
                u16_at(ring.driver + 4 + 2 * (u64::from(ring.last_avail) % u64::from(ring.size)));
            ring.last_avail = ring.last_avail.wrapping_add(1);
            let first = read_mem(ring.desc + 16 * u64::from(head), 16);
            let flags = u16::from_le_bytes(first[12..14].try_into().unwrap());
            assert_eq!(flags & 1, 1, "a command and its answer chain");
            let next = u16::from_le_bytes(first[14..16].try_into().unwrap());
            let last = read_mem(ring.desc + 16 * u64::from(next), 16);
            let last_flags = u16::from_le_bytes(last[12..14].try_into().unwrap());
            assert_eq!(last_flags & 2, 2, "the answer is the card's to write");
            assert_eq!(u32::from_le_bytes(last[8..12].try_into().unwrap()), 1);
            let addr = u64::from_le_bytes(first[0..8].try_into().unwrap());
            let len = u32::from_le_bytes(first[8..12].try_into().unwrap());
            taken.push(read_mem(addr, len as usize));
            fake_memory_write(u64::from_le_bytes(last[0..8].try_into().unwrap()), &[answer]);
            Card::put_used(ring, head, 1);
        }
        // Told of what comes next, with event indexes.
        let event = ring.device + 4 + 8 * u64::from(ring.size);
        fake_memory_write(event, &ring.last_avail.to_le_bytes());
        s.commands.extend(taken);
    }

    /// Puts `frame` on the wire to the driver, saying it is `claimed`
    /// bytes long (header included): false if the driver gave no buffer.
    fn deliver(&self, frame: &[u8], claimed: Option<u32>) -> bool {
        let mut s = self.state.lock().unwrap();
        let ring = &mut s.rings[0];
        let Some((head, buffers, writes)) = Card::next(ring) else { return false };
        assert!(writes && buffers.len() == 1 && buffers[0].1 >= HEADER + frame.len());
        let mut bytes = std::vec![0u8; HEADER];
        bytes.extend_from_slice(frame);
        fake_memory_write(buffers[0].0, &bytes);
        Card::put_used(ring, head, claimed.unwrap_or(bytes.len() as u32));
        true
    }

    /// Gives the driver `packet` in as many buffers as it takes, with
    /// `header` in front, which says it is in `more` more.
    fn deliver_with(&self, mut header: [u8; HEADER], packet: &[u8], more: u16) {
        let mut s = self.state.lock().unwrap();
        let ring = &mut s.rings[0];
        let pieces = (HEADER + packet.len()).div_ceil(SLOT) as u16;
        header[10..].copy_from_slice(&(pieces + more).to_le_bytes());
        let bytes = [&header, packet].concat();
        for piece in bytes.chunks(SLOT) {
            let (head, buffers, _) = Card::next(ring).expect("a buffer");
            fake_memory_write(buffers[0].0, piece);
            Card::put_used(ring, head, piece.len() as u32);
        }
    }

    fn available(&self, queue: usize) -> u16 {
        let s = self.state.lock().unwrap();
        u16_at(s.rings[queue].driver + 2)
    }
}

impl Registers for Card {
    fn read(&self, offset: usize, size: usize) -> u64 {
        let s = self.state.lock().unwrap();
        match (offset, size) {
            (0x04, 4) => (self.features >> (32 * s.device_select)) & 0xffff_ffff,
            (0x12, 2) => {
                if self.features & feature::CTRL_VQ != 0 {
                    3
                } else {
                    2
                }
            }
            (0x14, 1) => u64::from(s.status),
            (0x15, 1) => 0,
            (0x18, 2) => 256,
            (0x1e, 2) => u64::from(s.select),
            (0x1a, 2) => 0,
            (0x2000..0x2006, 1) => u64::from(MAC[offset - 0x2000]),
            (0x2006, 2) => u64::from(s.link_up),
            (0x200a, 2) => u64::from(s.mtu),
            _ => 0,
        }
    }

    fn write(&self, offset: usize, _size: usize, value: u64) {
        let mut s = self.state.lock().unwrap();
        let select = usize::from(s.select);
        match offset {
            0x00 => s.device_select = value as u32,
            0x08 => s.driver_select = value as u32,
            0x0c => {
                let shift = 32 * s.driver_select;
                s.driver_features =
                    (s.driver_features & !(0xffff_ffff << shift)) | (value << shift);
            }
            0x14 => {
                let value = value as u8;
                if value & status::FEATURES_OK != 0 && s.driver_features & !self.features != 0 {
                    s.status = value & !status::FEATURES_OK;
                } else {
                    s.status = value;
                }
                if value == 0 {
                    s.rings = [Ring::default(); 3];
                }
            }
            0x16 => s.select = value as u16,
            0x18 => s.rings[select].size = value as u16,
            0x1c => s.rings[select].enabled = value == 1,
            0x20 => s.rings[select].desc = value,
            0x28 => s.rings[select].driver = value,
            0x30 => s.rings[select].device = value,
            0x3000 | 0x3004 | 0x3008 => {
                assert!(s.status & status::DRIVER_OK != 0, "notified before ready");
                if offset == 0x3004 && !s.stalled {
                    Card::transmit(&mut s);
                }
                if offset == 0x3008 && !s.control_silent {
                    Card::control(&mut s);
                }
            }
            _ => {}
        }
    }
}

/// The frames of `packet`, which the driver gave the card to send with
/// `header`, as the card puts them on the wire.
fn finish(header: &[u8], mut packet: Vec<u8>) -> Vec<Vec<u8>> {
    let word = |at: usize| usize::from(u16::from_le_bytes([header[at], header[at + 1]]));
    if header[0] == 0 {
        assert_eq!(header, &[0; HEADER], "nothing is asked for");
        return std::vec![packet];
    }
    let (headers, end) = Headers::find(&packet, 14).unwrap();
    assert_eq!((header[0], end), (1, packet.len()));
    let start = usize::from(headers.transport);
    assert_eq!((word(6), word(6) + word(8)), (start, headers.sum_at()));
    let field = [packet[headers.sum_at()], packet[headers.sum_at() + 1]];
    let pseudo = headers.pseudo(&packet, packet.len() - start);
    assert_eq!(u16::from_be_bytes(field), pseudo, "the pseudo-header's sum");
    let work = Work { headers, cut: word(4) as u16 };
    if header[1] == 0 {
        assert_eq!((word(2), word(4)), (0, 0));
        work.finish(&mut packet);
        return std::vec![packet];
    }
    assert_eq!(header[1], if headers.v6 { 4 } else { 1 });
    assert_eq!(word(2), usize::from(headers.payload));
    let mut cutter = Cutter::new(&packet, work).unwrap();
    let mut out = [0; SLOT];
    let mut frames = Vec::new();
    while let Some(len) = cutter.next(&packet, &mut out, true) {
        frames.push(out[..len].to_vec());
    }
    frames
}

const FEATURES: u64 =
    common_feature::VERSION_1 | common_feature::EVENT_IDX | feature::MAC | feature::STATUS;
/// Those of a card that does everything the driver knows.
const LARGE_FEATURES: u64 = FEATURES
    | feature::CSUM
    | feature::GUEST_CSUM
    | feature::GUEST_TSO
    | feature::HOST_TSO
    | feature::MRG_RXBUF;

fn setup(features: u64) -> (Arc<Card>, Net) {
    setup_on(features, 0)
}

/// As [`setup`], for a card on a network whose MTU is `mtu`.
fn setup_on(features: u64, mtu: u16) -> (Arc<Card>, Net) {
    let card = Card::new(features);
    card.state.lock().unwrap().mtu = mtu;
    let f = function(1, 0x1041);
    let regs = card.clone();
    let transport =
        Transport::find(&f, &mut |_, _| Some(Mmio::fake(regs.clone(), BAR_SIZE))).unwrap();
    let net = Net::new(transport, 0, [0x02, 0, 0, 0, 0, 1], &mut alloc).unwrap();
    (card, net)
}

fn frame(n: u8, len: usize) -> Vec<u8> {
    (0..len).map(|i| n.wrapping_add(i as u8)).collect()
}

#[test]
fn sets_up_with_the_cards_mac_and_every_receive_slot_given() {
    let (card, net) = setup(FEATURES);
    let info = net.info();
    assert_eq!(info.mac, MAC);
    assert!(info.link_status && net.link_up());
    assert_eq!((info.receive_slots, info.transmit_slots), (256, 256));
    assert_eq!(card.available(0), 256);
    let s = card.state.lock().unwrap();
    assert_ne!(s.status & status::DRIVER_OK, 0);
}

#[test]
fn takes_the_fallback_mac_and_an_up_link_without_the_features() {
    let (_card, net) = setup(common_feature::VERSION_1);
    assert_eq!(net.info().mac, [0x02, 0, 0, 0, 0, 1]);
    assert!(!net.info().link_status && net.link_up());
}

#[test]
fn says_when_the_link_goes_down() {
    let (card, net) = setup(FEATURES);
    card.state.lock().unwrap().link_up = false;
    assert!(!net.link_up());
}

#[test]
fn refuses_a_card_older_than_virtio_1() {
    let card = Card::new(feature::MAC);
    let f = function(1, 0x1000);
    let regs = card.clone();
    let transport =
        Transport::find(&f, &mut |_, _| Some(Mmio::fake(regs.clone(), BAR_SIZE))).unwrap();
    let err = Net::new(transport, 0, [0; 6], &mut alloc).err();
    assert_eq!(err, Some(Error::MissingFeature("virtio 1.0")));
}

#[test]
fn receives_frames_in_order_and_gives_their_slots_back() {
    let (card, mut net) = setup(FEATURES);
    let mut buf = [0u8; 2048];
    assert_eq!(net.receive(&mut buf), None);
    // More frames than slots, so that slots must come back to be reused.
    for n in 0..600u32 {
        let sent = frame(n as u8, 60 + (n as usize % 1400));
        assert!(card.deliver(&sent, None), "frame {n} found no slot");
        let len = net.receive(&mut buf).unwrap().len;
        assert_eq!(&buf[..len], &sent[..]);
        net.notify();
    }
    assert_eq!(net.receive(&mut buf), None);
    assert_eq!(card.available(0), 256 + 600);
    assert_eq!((net.dropped(), net.bad_entries()), (0, 0));
}

#[test]
fn drops_frames_too_short_or_longer_than_their_slot() {
    let (card, mut net) = setup(FEATURES);
    let mut buf = [0u8; 2048];
    assert!(card.deliver(&frame(1, 10), None));
    assert!(card.deliver(&frame(2, 60), Some(SLOT as u32 + 1)));
    let good = frame(3, 100);
    assert!(card.deliver(&good, None));
    let len = net.receive(&mut buf).unwrap().len;
    assert_eq!(&buf[..len], &good[..]);
    assert_eq!(net.dropped(), 2);
    // The dropped frames' slots went back too.
    assert_eq!(card.available(0), 256 + 3);
}

#[test]
fn cuts_a_frame_to_the_callers_buffer() {
    let (card, mut net) = setup(FEATURES);
    assert!(card.deliver(&frame(7, 1514), None));
    let mut small = [0u8; 100];
    assert_eq!(net.receive(&mut small), Some(Taken::frame(100)));
    assert_eq!(&small[..], &frame(7, 100)[..]);
}

#[test]
fn sends_frames_with_an_empty_header() {
    let (card, mut net) = setup(FEATURES);
    let frames: Vec<Vec<u8>> = (0..300u32).map(|n| frame(n as u8, 14 + n as usize)).collect();
    for f in &frames {
        net.send(f).unwrap();
        net.notify();
    }
    assert_eq!(card.state.lock().unwrap().sent, frames);
}

#[test]
fn refuses_frames_it_cannot_send() {
    let (_card, mut net) = setup(FEATURES);
    assert_eq!(net.send(&frame(0, 13)), Err(Error::BadRequest));
    assert_eq!(net.send(&frame(0, MAX_FRAME + 1)), Err(Error::BadRequest));
    assert_eq!(net.send(&frame(0, MAX_FRAME)), Ok(()));
}

#[test]
fn says_the_queue_is_full_until_the_card_sends() {
    let (card, mut net) = setup(FEATURES);
    card.state.lock().unwrap().stalled = true;
    for n in 0..256u32 {
        net.send(&frame(n as u8, 60)).unwrap();
    }
    net.notify();
    assert!(!net.can_send());
    assert_eq!(net.send(&frame(0, 60)), Err(Error::Full));
    {
        let mut s = card.state.lock().unwrap();
        s.stalled = false;
        Card::transmit(&mut s);
        assert_eq!(s.sent.len(), 256);
    }
    assert!(net.can_send());
    net.send(&frame(9, 60)).unwrap();
    net.notify();
    assert_eq!(card.state.lock().unwrap().sent.len(), 257);
}

const FILTERING: u64 = FEATURES | feature::CTRL_VQ | feature::CTRL_RX;

fn commands(card: &Card) -> Vec<Vec<u8>> {
    core::mem::take(&mut card.state.lock().unwrap().commands)
}

#[test]
fn asks_for_the_control_queue_only_with_the_filtering_commands() {
    let (card, net) = setup(FILTERING);
    assert_eq!(card.state.lock().unwrap().driver_features & (3 << 17), 3 << 17);
    drop(net);
    let (card, mut net) = setup(FEATURES | feature::CTRL_VQ);
    assert_eq!(card.state.lock().unwrap().driver_features & (3 << 17), 0);
    assert_eq!(
        net.set_receive(Receive::All),
        Err(radix_nic::Error::Unsupported("receive filtering"))
    );
    let (card, mut net) = setup(FEATURES | feature::CTRL_RX);
    assert_eq!(card.state.lock().unwrap().driver_features & (3 << 17), 0);
    assert_eq!(
        net.set_receive(Receive::Own),
        Err(radix_nic::Error::Unsupported("receive filtering"))
    );
}

#[test]
fn a_card_without_the_control_queue_still_runs() {
    let (card, mut net) = setup(FEATURES);
    assert_eq!(
        net.set_receive(Receive::Extra(&[[2, 0, 0, 0, 0, 9]])),
        Err(radix_nic::Error::Unsupported("receive filtering"))
    );
    assert!(card.deliver(&frame(1, 60), None));
    let mut buf = [0u8; 2048];
    assert_eq!(net.receive(&mut buf), Some(Taken::frame(60)));
    net.send(&frame(2, 60)).unwrap();
    net.notify();
    assert_eq!(card.state.lock().unwrap().sent.len(), 1);
}

#[test]
fn own_sends_promiscuous_off_all_multicast_on_and_an_empty_table() {
    let (card, mut net) = setup(FILTERING);
    assert_eq!(net.set_receive(Receive::Own), Ok(Filtered::Exact));
    assert_eq!(
        commands(&card),
        [
            // The class, the command, no unicast addresses, no multicast.
            std::vec![1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            std::vec![0, 1, 1],
            std::vec![0, 0, 0],
        ]
    );
}

#[test]
fn extra_sends_the_unicast_addresses_and_an_empty_multicast_table() {
    let (card, mut net) = setup(FILTERING);
    let extra = [[2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2]];
    assert_eq!(net.set_receive(Receive::Extra(&extra)), Ok(Filtered::Exact));
    let sent = commands(&card);
    let mut table = std::vec![1, 0, 2, 0, 0, 0];
    table.extend_from_slice(&extra[0]);
    table.extend_from_slice(&extra[1]);
    table.extend_from_slice(&[0; 4]);
    assert_eq!(sent[0], table);
    // Promiscuous mode goes off once the table is in.
    assert_eq!(&sent[1..], [std::vec![0, 1, 1], std::vec![0, 0, 0]]);
}

#[test]
fn all_sends_promiscuous_on() {
    let (card, mut net) = setup(FILTERING);
    assert_eq!(net.set_receive(Receive::All), Ok(Filtered::Exact));
    assert_eq!(commands(&card), [std::vec![0, 0, 1]]);
}

#[test]
fn more_addresses_than_the_table_holds_turn_promiscuous_on() {
    let (card, mut net) = setup(FILTERING);
    let full: Vec<[u8; 6]> = (0..64u8).map(|n| [2, 0, 0, 0, 0, n]).collect();
    assert_eq!(net.set_receive(Receive::Extra(&full)), Ok(Filtered::Exact));
    let sent = commands(&card);
    assert_eq!(sent[0].len(), 6 + 6 * 64 + 4);
    let mut more = full;
    more.push([2, 0, 0, 0, 0, 64]);
    assert_eq!(net.set_receive(Receive::Extra(&more)), Ok(Filtered::Promiscuous));
    assert_eq!(commands(&card), [std::vec![0, 0, 1]]);
}

#[test]
fn a_card_that_answers_an_error_is_reported_and_asked_again_later() {
    let (card, mut net) = setup(FILTERING);
    card.state.lock().unwrap().control_answer = 1;
    assert_eq!(
        net.set_receive(Receive::All),
        Err(radix_nic::Error::Device("a receive filter command was refused"))
    );
    card.state.lock().unwrap().control_answer = 0;
    assert_eq!(net.set_receive(Receive::All), Ok(Filtered::Exact));
}

#[test]
fn a_card_that_never_answers_is_given_up_on_without_a_reset() {
    let (card, mut net) = setup(FILTERING);
    card.state.lock().unwrap().control_silent = true;
    assert_eq!(
        net.set_receive(Receive::All),
        Err(radix_nic::Error::Timeout("a receive filter command"))
    );
    assert_eq!(
        net.set_receive(Receive::All),
        Err(radix_nic::Error::Timeout("the control queue after no answer"))
    );
    // Frames still go.
    net.send(&frame(2, 60)).unwrap();
    net.notify();
    assert_eq!(card.state.lock().unwrap().sent.len(), 1);
}

#[test]
fn a_card_that_needs_a_reset_is_given_up_on_without_waiting_out_the_looks() {
    let (card, mut net) = setup(FILTERING);
    {
        let mut state = card.state.lock().unwrap();
        state.control_silent = true;
        state.status |= status::NEEDS_RESET;
    }
    assert_eq!(net.set_receive(Receive::Own), Err(radix_nic::Error::Device("it needs a reset")));
    assert_eq!(
        net.set_receive(Receive::Own),
        Err(radix_nic::Error::Timeout("the control queue after no answer"))
    );
}

/// A TCP packet with `len` bytes of payload, over IPv4 or IPv6, whose
/// checksum field holds nothing.
fn tcp(v6: bool, len: usize) -> Vec<u8> {
    let mut packet = std::vec![2u8; 12];
    let segment = (20 + len) as u16;
    if v6 {
        packet.extend([0x86, 0xdd, 0x60, 0, 0, 0]);
        packet.extend(segment.to_be_bytes());
        packet.extend([6, 64]);
        packet.extend(1..=32);
    } else {
        packet.extend([0x08, 0x00, 0x45, 0]);
        packet.extend((20 + segment).to_be_bytes());
        packet.extend([0x12, 0x34, 0x40, 0, 64, 6, 0, 0, 192, 0, 2, 1, 192, 0, 2, 2]);
        let sum = !radix_packet::sum::of(&packet[14..]);
        packet[24..26].copy_from_slice(&sum.to_be_bytes());
    }
    packet.extend([0, 80, 0x90, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0x50, 0x10, 0x20, 0, 0xee, 0xee, 0, 0]);
    packet.extend((0..len).map(|n| (n * 13 / 3) as u8));
    packet
}

/// The header of a received packet: its flags, how it is cut, and by how
/// much, and where its checksum is.
fn header(flags: u8, kind: u8, cut: u16, sum: (u16, u16)) -> [u8; HEADER] {
    let mut header = [0; HEADER];
    (header[0], header[1]) = (flags, kind);
    header[4..6].copy_from_slice(&cut.to_le_bytes());
    header[6..8].copy_from_slice(&sum.0.to_le_bytes());
    header[8..10].copy_from_slice(&sum.1.to_le_bytes());
    header
}

#[test]
fn large_packets_are_asked_for_only_with_all_they_need() {
    let asked = |features: u64| {
        let (card, net) = setup(features);
        let features = card.state.lock().unwrap().driver_features & !FEATURES;
        (features, net.offloads().checksums, net.offloads().cut, net.joins())
    };
    let all = LARGE_FEATURES & !FEATURES;
    assert_eq!(asked(LARGE_FEATURES), (all, true, LARGE, true));
    let (sums, pieces) = (feature::CSUM | feature::GUEST_CSUM, feature::MRG_RXBUF);
    assert_eq!(asked(FEATURES | sums), (sums, true, 0, false));
    // No buffers for them, or no checksums.
    let sending = feature::HOST_TSO | sums;
    assert_eq!(asked(LARGE_FEATURES & !pieces), (sending, true, LARGE, false));
    let bare = LARGE_FEATURES & !sums;
    assert_eq!(asked(bare), (pieces, false, 0, false));
    // Only one of the two versions of IP.
    let one = LARGE_FEATURES & !(1 << 7) & !(1 << 11);
    assert_eq!(asked(one), (sums | pieces, true, 0, false));
}

#[test]
fn long_frames_come_in_several_slots_from_a_host_without_offloads() {
    let (card, mut net) = setup(FEATURES | feature::MRG_RXBUF);
    assert_eq!((net.offloads(), net.joins()), (Offloads::default(), false));
    net.set_longest(9018).unwrap();
    let mut buf = std::vec![0; LARGE];
    for round in 0..300 {
        for len in [60, SLOT - HEADER, SLOT - HEADER + 1, 9018] {
            let sent = frame(round as u8, len);
            card.deliver_with([0; HEADER], &sent, 0);
            assert_eq!(net.receive(&mut buf), Some(Taken::frame(len)));
            assert!(buf[..len] == sent);
            net.notify();
        }
    }
    assert_eq!((net.dropped(), net.bad_entries()), (0, 0));
}

#[test]
fn a_large_packet_goes_to_the_card_in_one() {
    let (card, mut net) = setup(LARGE_FEATURES);
    for round in 0..40 {
        for v6 in [false, true] {
            for len in [0, 1, 1400, 2036 - 74, 2036 - 54, 9000 + round, 65_535 - 60] {
                let packet = tcp(v6, len);
                let cut = if len > 1400 { 1400 } else { 0 };
                assert!(net.can_send());
                net.send_with(&packet, Work::of(&packet, 14, cut).unwrap()).unwrap();
                net.notify();
                let mut s = card.state.lock().unwrap();
                assert_eq!(core::mem::take(&mut s.packets), 1);
                let sent = core::mem::take(&mut s.sent);
                assert_eq!(sent.len(), len.div_ceil(1400).max(1));
                assert!(sent.iter().all(|frame| is_sound(frame, 14)));
                let start = if v6 { 74 } else { 54 };
                let data: Vec<u8> =
                    sent.iter().flat_map(|frame| &frame[start..]).copied().collect();
                assert_eq!(data, packet[start..]);
            }
        }
    }
    // Between them, one that needs nothing.
    net.send(&frame(1, 60)).unwrap();
    net.notify();
    assert_eq!(card.state.lock().unwrap().sent, [frame(1, 60)]);
}

#[test]
fn frames_are_as_long_as_the_card_is_told() {
    let whole = LARGE_FEATURES | feature::MTU;
    // A frame needs several slots, and no offload. Without them its frames
    // stay as they are, and so does what the host is told.
    let plain = FEATURES | feature::MTU;
    let pieces = plain | feature::MRG_RXBUF;
    for (features, mtu, longest) in [
        (LARGE_FEATURES, 9000, LARGE),
        (whole, 9000, 9018),
        (whole, 1400, 1418),
        (whole, 65_535, LARGE),
        (whole, 1279, LARGE),
        (FEATURES | feature::MRG_RXBUF, 9000, LARGE),
        (pieces, 9000, 9018),
        (plain, 1400, 1418),
        (plain, 1500, 1518),
        (plain, 9000, 1518),
    ] {
        let (card, mut net) = setup_on(features, mtu);
        let believed = features & feature::MTU != 0 && longest == usize::from(mtu) + 18;
        assert_eq!(net.info().mtu, believed.then_some(mtu));
        let told = card.state.lock().unwrap().driver_features & feature::MTU != 0;
        assert_eq!((told, net.longest()), (believed, longest), "{mtu}");
        for now in [longest, 1298, longest.min(1518)] {
            net.set_longest(now).unwrap();
            assert_eq!(net.send(&frame(0, now + 1)), Err(Error::BadRequest));
            assert_eq!(net.send(&frame(0, now)), Ok(()));
            net.notify();
            let sent = core::mem::take(&mut card.state.lock().unwrap().sent);
            assert_eq!(sent, [frame(0, now)]);
        }
        let error = radix_nic::Error::Unsupported("such long frames");
        assert_eq!(net.set_longest(longest + 1), Err(error));
    }
}

#[test]
fn a_large_packet_waits_for_room_for_the_whole_of_it() {
    let (card, mut net) = setup(LARGE_FEATURES);
    card.state.lock().unwrap().stalled = true;
    let packet = tcp(false, 65_000);
    let work = Work::of(&packet, 14, 1400).unwrap();
    let mut count = 0;
    while net.can_send() {
        net.send_with(&packet, work).unwrap();
        count += 1;
    }
    assert_eq!(count, 7, "of 32 descriptors each");
    assert_eq!(net.send_with(&packet, work), Ok(()), "the last 32");
    assert_eq!(net.send_with(&packet, work), Err(Error::Full));
    net.notify();
    let mut s = card.state.lock().unwrap();
    s.stalled = false;
    Card::transmit(&mut s);
    assert_eq!((s.packets, s.sent.len()), (8, 8 * 47));
    drop(s);
    assert!(net.can_send());
}

#[test]
fn work_the_card_did_not_offer_is_refused() {
    let packet = tcp(false, 3000);
    let work = Work::of(&packet, 14, 1400).unwrap();
    for features in [FEATURES, FEATURES | feature::CSUM] {
        let (_card, mut net) = setup(features);
        assert_eq!(net.send_with(&packet, work), Err(Error::BadRequest));
    }
    let (_card, mut net) = setup(LARGE_FEATURES);
    let whole = Work { cut: 0, ..work };
    assert_eq!(net.send_with(&packet, whole), Err(Error::BadRequest), "too long for a frame");
}

#[test]
fn a_large_packet_comes_in_several_buffers() {
    let (card, mut net) = setup(LARGE_FEATURES);
    let mut buf = std::vec![0; LARGE];
    for n in 0..100 {
        for v6 in [false, true] {
            let packet = tcp(v6, 1500 + 641 * n);
            let work = Work::of(&packet, 14, 1400).unwrap();
            let start = work.headers.transport;
            card.deliver_with(header(1, if v6 { 4 } else { 1 }, 1400, (start, 16)), &packet, 0);
            card.deliver_with(header(2, 0, 0, (0, 0)), &frame(1, 60), 0);
            let note = Note { checked: true, work: Some(work) };
            assert_eq!(net.receive(&mut buf), Some(Taken { len: packet.len(), note }));
            assert!(buf[..packet.len()] == packet);
            let note = Note { checked: true, work: None };
            assert_eq!(net.receive(&mut buf), Some(Taken { len: 60, note }), "checked");
            assert_eq!(net.receive(&mut buf), None);
            net.notify();
        }
    }
    assert_eq!((net.dropped(), net.bad_entries()), (0, 0));
}

#[test]
fn a_checksum_that_was_not_made_is_noted_or_made() {
    let (card, mut net) = setup(LARGE_FEATURES);
    let mut buf = std::vec![0; LARGE];
    let packet = tcp(false, 100);
    card.deliver_with(header(1, 0, 0, (34, 16)), &packet, 0);
    let taken = net.receive(&mut buf).unwrap();
    assert_eq!(taken.note, Note { checked: true, work: Work::of(&packet, 14, 0) });
    // SCTP's, or any other's, is made as the header says.
    let mut other = tcp(false, 101);
    other[14 + 9] = 132;
    let sum = !radix_packet::sum::of(&other[34..]);
    card.deliver_with(header(1, 0, 0, (34, 2)), &other, 0);
    let taken = net.receive(&mut buf).unwrap();
    assert_eq!(taken, Taken::frame(other.len()));
    assert_eq!(buf[36..38], sum.to_be_bytes());
}

#[test]
fn a_packet_that_is_not_what_the_card_says_is_dropped() {
    let (card, mut net) = setup(LARGE_FEATURES);
    let mut buf = std::vec![0; LARGE];
    let packet = tcp(false, 5000);
    let mut dropped = 0;
    let mut wrong = |header: [u8; HEADER], packet: &[u8], more: u16| {
        card.deliver_with(header, packet, more);
        assert_eq!(net.receive(&mut buf), None);
        net.notify();
        dropped += 1;
        assert_eq!(net.dropped(), dropped);
    };
    wrong(header(1, 4, 1400, (34, 16)), &packet, 0);
    wrong(header(1, 1, 0, (34, 16)), &packet, 0);
    wrong(header(1, 1, 1400, (30, 16)), &packet, 0);
    wrong(header(1, 3, 1400, (34, 6)), &packet, 0);
    wrong(header(1, 1, 1400, (34, 16)), &frame(3, 3000), 0);
    // A checksum outside the packet, and more buffers than there are.
    wrong(header(1, 0, 0, (60, 0)), &frame(3, 60), 0);
    wrong(header(1, 0, 0, (0xffff, 0xffff)), &frame(3, 60), 0);
    wrong(header(1, 1, 1400, (34, 16)), &packet, 1);
    wrong(header(1, 1, 1400, (34, 16)), &packet, 0xfff0);
    wrong(header(2, 0, 0, (0, 0)), &frame(1, 13), 0);
    card.deliver_with(header(1, 1, 1400, (34, 16)), &packet, 0);
    assert_eq!(net.receive(&mut buf).map(|taken| taken.len), Some(packet.len()));
}
