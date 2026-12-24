// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Large packets (ADR 0674), against a wire that lets no frame past that is
//! too long or whose checksum is wrong, between cards that do more or less
//! of the work themselves.

use core::cell::{Cell, RefCell};
use core::sync::atomic::AtomicBool;
use std::boxed::Box;
use std::collections::VecDeque;
use std::rc::Rc;
use std::vec::Vec;

use radix_packet::{BATCHES, Batch, Cutter, Gather, Work, is_sound};
use smoltcp::iface::SocketHandle;
use smoltcp::socket::{tcp, udp};
use smoltcp::wire::{IpAddress, IpEndpoint, Ipv6Address, Ipv6Cidr};

use crate::tests::{memory, udp_memory};
use crate::{
    FRAME, Hooks, Ipv4Address, Ipv4Cidr, LARGE, Link, Longer, Medium, Note, Offloads, STUCK_NS,
    Stack, Taken, Tap, TcpMemory, filter,
};

const MS: u64 = 1_000_000;

/// Frames on their way.
type Way = Rc<RefCell<VecDeque<Vec<u8>>>>;

/// The packets a card was handed: how long each was, and with what work.
type Handed = Rc<RefCell<Vec<(usize, Option<Work>)>>>;

/// One end of a wire.
struct Card {
    mac: [u8; 6],
    inbox: Way,
    out: Way,
    offloads: Offloads,
    /// How many frames it has room for until the test gives it more.
    room: Rc<Cell<usize>>,
    /// The packets it was handed, as they were, and with what work.
    handed: Handed,
    lane: Option<Lane>,
    /// The longest frame it can send.
    most: usize,
    /// How long the longest frame was that it sent.
    longest: usize,
}

/// What joins the frames a card received before its stack takes them, and
/// the batch the stack is reading.
#[derive(Default)]
struct Lane {
    gather: Gather<Box<Batch>>,
    reading: Option<Box<Batch>>,
}

impl Lane {
    fn new() -> Lane {
        let mut lane = Lane::default();
        for _ in 0..BATCHES {
            let bytes = Box::leak(std::vec![0; LARGE].into_boxed_slice());
            assert!(lane.gather.give(Box::new(Batch::new(bytes))).is_ok());
        }
        lane
    }
}

impl Card {
    fn wire(&mut self, frame: &[u8]) {
        assert!(frame.len() <= self.most, "{} bytes", frame.len());
        self.longest = self.longest.max(frame.len());
        assert!(is_sound(frame, 14));
        self.out.borrow_mut().push_back(frame.to_vec());
    }
}

impl Link for Card {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn receive(&mut self, frame: &mut [u8]) -> Option<Taken> {
        let got = self.inbox.borrow_mut().pop_front()?;
        frame[..got.len()].copy_from_slice(&got);
        Some(Taken::frame(got.len()))
    }

    fn receive_into(&mut self, buffer: &mut &'static mut [u8]) -> Option<Taken> {
        let most = self.most;
        let Some(Lane { gather, reading }) = &mut self.lane else { return self.receive(buffer) };
        loop {
            if let Some(taken) = reading.as_mut().and_then(|batch| batch.take(buffer)) {
                return Some(taken);
            }
            if let Some(batch) = reading.take() {
                assert!(gather.give(batch).is_ok());
            }
            let mut inbox = self.inbox.borrow_mut();
            while !inbox.is_empty()
                && let Some(room) = gather.room(most)
            {
                let frame = inbox.pop_front().unwrap();
                room[..frame.len()].copy_from_slice(&frame);
                gather.put(Taken::frame(frame.len()));
            }
            gather.finish();
            *reading = Some(gather.next_ready()?);
        }
    }

    fn joins(&self) -> bool {
        self.lane.is_some()
    }

    fn can_send(&mut self) -> bool {
        self.room.get() > 0
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        self.room.set(self.room.get() - 1);
        self.handed.borrow_mut().push((frame.len(), None));
        self.wire(frame);
        true
    }

    fn offloads(&self) -> Offloads {
        self.offloads
    }

    fn send_with(&mut self, packet: &[u8], work: Work) -> bool {
        assert!(self.offloads.checksums);
        self.room.set(self.room.get() - 1);
        self.handed.borrow_mut().push((packet.len(), Some(work)));
        if work.cut == 0 {
            let mut frame = packet.to_vec();
            work.finish(&mut frame);
            self.wire(&frame);
            return true;
        }
        assert!(packet.len() <= self.offloads.cut);
        let mut cutter = Cutter::new(packet, work).unwrap();
        let mut frame = std::vec![0; self.most];
        while let Some(len) = cutter.next(packet, &mut frame, true) {
            self.wire(&frame[..len]);
        }
        true
    }

    fn flush(&mut self) {}
}

/// Two machines on a wire, and the test's hands on their cards.
struct Pair {
    a: Stack<Card>,
    b: Stack<Card>,
    room: Rc<Cell<usize>>,
    handed: Handed,
    to_a: Way,
    to_b: Way,
    now: u64,
}

const A: Ipv4Address = Ipv4Address::new(10, 0, 0, 1);
const B: Ipv4Address = Ipv4Address::new(10, 0, 0, 2);
const A6: Ipv6Address = Ipv6Address::new(0xfd00, 0, 0, 0, 0, 0, 0, 1);
const B6: Ipv6Address = Ipv6Address::new(0xfd00, 0, 0, 0, 0, 0, 0, 2);

fn pair(offloads: Offloads) -> Pair {
    let to_a: Way = Rc::default();
    let to_b: Way = Rc::default();
    let room = Rc::new(Cell::new(usize::MAX));
    let handed = Rc::default();
    let a = Card {
        mac: [2, 0, 0, 0, 0, 1],
        inbox: to_a.clone(),
        out: to_b.clone(),
        offloads,
        room: room.clone(),
        handed: Rc::clone(&handed),
        lane: None,
        most: FRAME,
        longest: 0,
    };
    let b = Card {
        mac: [2, 0, 0, 0, 0, 2],
        inbox: to_b.clone(),
        out: to_a.clone(),
        offloads,
        room: Rc::new(Cell::new(usize::MAX)),
        handed: Rc::default(),
        lane: None,
        most: FRAME,
        longest: 0,
    };
    let mut a = Stack::new(a, memory(), 1, 0);
    let mut b = Stack::new(b, memory(), 2, 0);
    a.set_ipv4(Ipv4Cidr::new(A, 24), None);
    b.set_ipv4(Ipv4Cidr::new(B, 24), None);
    a.set_ipv6_addresses(&[Ipv6Cidr::new(A6, 64)]);
    b.set_ipv6_addresses(&[Ipv6Cidr::new(B6, 64)]);
    Pair { a, b, room, handed, to_a, to_b, now: 0 }
}

fn tcp_socket() -> tcp::Socket<'static> {
    let buffer = || Box::leak(std::vec![0u8; 65_536].into_boxed_slice());
    TcpMemory { receive: buffer(), transmit: buffer() }.socket()
}

impl Pair {
    fn run(&mut self, rounds: usize) {
        for _ in 0..rounds {
            self.now += MS;
            self.a.poll(self.now);
            self.b.poll(self.now);
        }
    }

    /// A connection from port `from` of `a` to port 7 of `b`.
    fn connect(&mut self, from: u16) -> (SocketHandle, SocketHandle) {
        self.connect_to(B.into(), from)
    }

    /// The same, to `to`, one of `b`'s addresses.
    fn connect_to(&mut self, to: IpAddress, from: u16) -> (SocketHandle, SocketHandle) {
        let server = self.b.add_socket(tcp_socket()).ok().unwrap();
        self.b.socket_mut::<tcp::Socket<'static>>(server).unwrap().listen(7).unwrap();
        let client = self.a.add_socket(tcp_socket()).ok().unwrap();
        self.a.connect(client, (to, 7), None, from).unwrap();
        self.run(10);
        (client, server)
    }

    /// Sends `data` on `client` and returns what came to `server`, `each`
    /// running between the polls.
    fn carry(
        &mut self,
        (client, server): (SocketHandle, SocketHandle),
        data: &[u8],
        mut each: impl FnMut(&mut Pair),
    ) -> Vec<u8> {
        let (mut sent, mut got) = (0, Vec::new());
        for _ in 0..20_000 {
            let socket = self.a.socket_mut::<tcp::Socket<'static>>(client).unwrap();
            sent += socket.send_slice(&data[sent..]).unwrap();
            self.run(1);
            let socket = self.b.socket_mut::<tcp::Socket<'static>>(server).unwrap();
            let mut part = std::vec![0; 65_536];
            while let Ok(len @ 1..) = socket.recv_slice(&mut part) {
                got.extend(&part[..len]);
            }
            if got.len() >= data.len() {
                break;
            }
            each(self);
        }
        got
    }
}

fn data(len: usize) -> Vec<u8> {
    (0..len).map(|at| (at * 7 + at / 251) as u8).collect()
}

const SOFTWARE: Offloads = Offloads { checksums: false, cut: 0 };
const SUMS: Offloads = Offloads { checksums: true, cut: 0 };
const CUTS: Offloads = Offloads { checksums: true, cut: LARGE };

#[test]
fn a_connection_is_carried_whatever_its_card_does_itself() {
    let data = data(1_000_000);
    for offloads in [SOFTWARE, SUMS, CUTS, Offloads { cut: 9_000, ..CUTS }] {
        // The bytes of the frame's headers before the data, by version.
        for (to, headers) in [(B.into(), 54), (B6.into(), 74)] {
            let mut pair = pair(offloads);
            let ends = pair.connect_to(to, 50_000);
            let before = (pair.a.counters(), pair.b.counters());
            assert_eq!(pair.carry(ends, &data, |_| ()), data);
            let longest = pair.handed.borrow().iter().map(|&(len, _)| len).max().unwrap();
            match offloads.cut {
                0 => assert_eq!(longest, FRAME),
                // The rest of a packet too long for the card is cut here.
                9_000 => assert!((FRAME..=9_000).contains(&longest), "{longest}"),
                _ => assert!(longest > 20_000, "{longest}"),
            }
            // Each frame is counted, however it was cut, with its headers.
            let (sent, came) = (pair.a.counters(), pair.b.counters());
            let frames = sent.sent_packets - before.0.sent_packets;
            assert!(frames >= 1_000_000_u64.div_ceil(FRAME as u64 - headers));
            assert_eq!(came.received_packets - before.1.received_packets, frames);
            let bytes = sent.sent_bytes - before.0.sent_bytes;
            assert_eq!(bytes, 1_000_000 + headers * frames);
            assert_eq!(came.received_bytes - before.1.received_bytes, bytes);
            assert_eq!((sent.send_dropped, came.received_damaged), (0, 0));
        }
    }
}

#[test]
fn packets_a_cards_lane_joined_are_taken_as_they_are() {
    let data = data(1_000_000);
    let mut pair = pair(CUTS);
    pair.a.link().lane = Some(Lane::new());
    pair.b.link().lane = Some(Lane::new());
    let ends = pair.connect(50_000);
    let before = pair.b.counters();
    assert_eq!(pair.carry(ends, &data, |_| ()), data);
    let came = pair.b.counters();
    let frames = came.received_packets - before.received_packets;
    assert!(frames >= 1_000_000_u64.div_ceil(1460), "each frame is counted");
    assert_eq!(came.received_bytes - before.received_bytes, 1_000_000 + 54 * frames);
    // A damaged one is still told apart, and sent again.
    let mut harm = 3;
    let got = pair.carry(ends, &data, |pair| {
        pair.a.poll(pair.now);
        let mut inbox = pair.to_b.borrow_mut();
        if harm > 0
            && let Some(last) = inbox.back_mut().and_then(|frame| frame.last_mut())
        {
            *last ^= 1;
            harm -= 1;
        }
    });
    assert_eq!(got, data);
    assert!(pair.b.counters().received_damaged > 0);
}

#[test]
fn what_a_card_has_no_room_for_goes_later_and_nothing_is_lost() {
    let data = data(300_000);
    for offloads in [SOFTWARE, SUMS, CUTS] {
        let mut pair = pair(offloads);
        let ends = pair.connect(50_000);
        let before = pair.a.counters();
        // Seven frames a millisecond: every packet is cut in the middle.
        pair.room.set(7);
        let got = pair.carry(ends, &data, |pair| pair.room.set(7));
        assert_eq!(got, data);
        let counters = pair.a.counters();
        assert_eq!(counters.send_dropped, 0);
        assert_eq!(
            counters.sent_bytes - before.sent_bytes,
            300_000 + 54 * (counters.sent_packets - before.sent_packets),
            "none twice"
        );
    }
}

#[test]
fn a_packet_that_waits_has_its_stack_poll_again_and_answers_go_past_it() {
    let mut pair = pair(SOFTWARE);
    let (client, _) = pair.connect(50_000);
    pair.a.socket_mut::<tcp::Socket<'static>>(client).unwrap().send_slice(&data(8_000)).unwrap();
    pair.room.set(1);
    pair.a.poll(pair.now);
    assert_eq!(pair.to_b.borrow().len(), 1);
    assert_eq!(pair.a.poll_delay(pair.now), Some(0));
    assert_eq!(pair.a.poll_delay(pair.now + MS), Some(STUCK_NS), "the card is stuck");
    // An echo request, once there is room for one frame: its answer goes,
    // or the next frame, and neither is damaged by the other.
    let ping = {
        let mut frame = Vec::new();
        frame.extend([2, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0, 2, 0x08, 0x00]);
        frame.extend([0x45, 0, 0, 32, 0, 0, 0x40, 0, 64, 1, 0x26, 0xdb, 10, 0, 0, 2, 10, 0, 0, 1]);
        frame.extend([8, 0, 0, 0, 0x12, 0x34, 0, 1, b'p', b'i', b'n', b'g']);
        let sum = !radix_packet::sum::of(&frame[34..]);
        frame[36..38].copy_from_slice(&sum.to_be_bytes());
        frame
    };
    pair.to_a.borrow_mut().push_back(ping);
    pair.room.set(2);
    pair.run(1);
    pair.room.set(usize::MAX);
    assert_eq!(pair.a.poll_delay(pair.now), Some(0), "the rest goes at once");
    pair.run(20);
    assert_eq!(pair.a.counters().send_dropped, 1, "the answer had no room, as before");
}

#[test]
fn a_damaged_frame_reaches_no_socket_and_is_sent_again() {
    let data = data(200_000);
    let mut pair = pair(CUTS);
    let ends = pair.connect(50_000);
    let mut round = 0;
    let got = pair.carry(ends, &data, |pair| {
        // The frames are on the wire as one of them is hurt.
        pair.a.poll(pair.now);
        round += 1;
        if round % 3 == 0 {
            let mut frames = pair.to_b.borrow_mut();
            let at = frames.len() / 2;
            if let Some(frame) = frames.get_mut(at) {
                let last = frame.len() - 1;
                frame[last] ^= 0x04;
            }
        }
    });
    assert_eq!(got, data);
    assert!(pair.b.counters().received_damaged > 0);
}

#[test]
fn a_datagram_with_a_wrong_checksum_or_in_fragments_is_dropped() {
    let mut pair = pair(SOFTWARE);
    let from = pair.a.add_socket(udp_memory().socket()).ok().unwrap();
    let to = pair.b.add_socket(udp_memory().socket()).ok().unwrap();
    pair.a.socket_mut::<udp::Socket<'static>>(from).unwrap().bind(5000).unwrap();
    pair.b.socket_mut::<udp::Socket<'static>>(to).unwrap().bind(6000).unwrap();
    let send = |pair: &mut Pair, hurt: fn(&mut Vec<u8>)| {
        let to_b = IpEndpoint::new(B.into(), 6000);
        let socket = pair.a.socket_mut::<udp::Socket<'static>>(from).unwrap();
        socket.send_slice(b"datagram", to_b).unwrap();
        pair.now += MS;
        pair.a.poll(pair.now);
        pair.to_b.borrow_mut().iter_mut().filter(|f| f[12..14] == [8, 0]).for_each(hurt);
        pair.run(3);
        pair.b.socket_mut::<udp::Socket<'static>>(to).unwrap().recv().is_ok()
    };
    // The first waits for ARP, which `run` does.
    assert!(send(&mut pair, |_| ()));
    assert!(send(&mut pair, |_| ()));
    assert!(!send(&mut pair, |frame| frame[45] ^= 1));
    // The first of several fragments, its IPv4 checksum right.
    assert!(!send(&mut pair, |frame| {
        frame[20] |= 0x20;
        frame[24..26].fill(0);
        let sum = !radix_packet::sum::of(&frame[14..34]);
        frame[24..26].copy_from_slice(&sum.to_be_bytes());
    }));
    assert_eq!(pair.b.counters().received_damaged, 2);
}

/// What passed a hook: its bytes, and what was known of it.
type Seen = RefCell<VecDeque<(Vec<u8>, Note)>>;

std::thread_local! {
    static SIFTED: Seen = RefCell::default();
    static DIVERTED: Seen = RefCell::default();
    static NEXT: Seen = RefCell::default();
    static INWARD: Seen = RefCell::default();
    static TAPPED: RefCell<Vec<(bool, Vec<u8>)>> = RefCell::default();
    /// Whether the hooks take what they are shown.
    static TAKES: Cell<bool> = const { Cell::new(false) };
}

fn show(seen: &Seen, frame: &[u8], note: Note) -> bool {
    seen.borrow_mut().push_back((frame.to_vec(), note));
    TAKES.get()
}

fn give(seen: &Seen, frame: &mut [u8]) -> Option<Taken> {
    let (packet, note) = seen.borrow_mut().pop_front()?;
    frame[..packet.len()].copy_from_slice(&packet);
    Some(Taken { len: packet.len(), note })
}

fn sift(_: usize, frame: &[u8], note: Note) -> bool {
    SIFTED.with(|seen| show(seen, frame, note))
}

fn divert(_: usize, frame: &[u8], note: Note) -> bool {
    DIVERTED.with(|seen| show(seen, frame, note))
}

fn next(_: usize, frame: &mut [u8]) -> Option<Taken> {
    NEXT.with(|seen| give(seen, frame))
}

fn inward(_: usize, frame: &mut [u8]) -> Option<Taken> {
    INWARD.with(|seen| give(seen, frame))
}

fn admit(_: usize, _: &filter::Inbound, _: u64) -> bool {
    true
}

const HOOKS: Hooks = Hooks { number: 1, sift, next, admit, divert, inward };

#[test]
fn frames_are_as_long_as_an_interface_is_told() {
    let bytes = |len: usize| &mut *Box::leak(std::vec![0; len].into_boxed_slice());
    for (offloads, lanes) in [(SOFTWARE, false), (SUMS, false), (CUTS, false), (CUTS, true)] {
        let mut pair = pair(offloads);
        for (mtu, told) in [(9000, true), (1280, true), (4000, true), (9001, false)] {
            for stack in [&mut pair.a, &mut pair.b] {
                stack.link().lane = lanes.then(Lane::new);
                stack.link().most = mtu + 14;
                stack.link().longest = 0;
                let shorter = stack.shorter(mtu);
                assert_eq!(shorter.any(), mtu >= 9000, "{mtu}");
                if shorter.any() {
                    // Buffers that are long enough, but for one of them.
                    let frame = Some(bytes(9018));
                    assert!(!stack.set_mtu(mtu, Longer { frame, ahead: None }));
                    assert_ne!(stack.mtu(), mtu);
                }
                let longer = Longer { frame: None, ahead: Some(bytes(9018)) };
                assert_eq!(stack.set_mtu(mtu, longer), told);
            }
            if !told {
                assert_eq!((pair.a.mtu(), pair.b.mtu()), (4000, 4000));
                break;
            }
            let ends = pair.connect(40_000 + mtu as u16);
            let sent = data(300_000);
            assert!(pair.carry(ends, &sent, |_| {}) == sent, "{mtu}");
            assert_eq!(pair.a.link().longest, mtu + 14, "{offloads:?}");
            assert!(pair.a.remove_tcp(ends.0).is_some());
            assert!(pair.b.remove_tcp(ends.1).is_some());
        }
    }
}

/// The longest packet the hook that `seen` belongs to was shown.
fn longest(seen: &'static std::thread::LocalKey<Seen>) -> (Vec<u8>, Note) {
    seen.with(|seen| seen.borrow().iter().max_by_key(|(packet, _)| packet.len()).cloned()).unwrap()
}

#[test]
fn a_large_packet_passes_from_one_interface_to_another_uncut() {
    let data = data(100_000);
    let mut pair = pair(CUTS);
    pair.a.set_hooks(Some(HOOKS));
    pair.b.set_hooks(Some(HOOKS));
    let ends = pair.connect(50_000);
    assert_eq!(pair.carry(ends, &data, |_| ()), data);
    // Both ways the hooks saw it whole, with what it needs.
    for (seen, checked) in [(&DIVERTED, true), (&SIFTED, true)] {
        let (packet, note) = longest(seen);
        assert!(packet.len() > 10_000, "{}", packet.len());
        assert_eq!(note.checked, checked);
        assert_eq!(note.work.unwrap().cut, 1460);
    }
    // One an interface above has for the link goes to the card as it is.
    let whole = longest(&SIFTED);
    pair.handed.borrow_mut().clear();
    NEXT.with(|next| next.borrow_mut().push_back(whole.clone()));
    pair.a.poll(pair.now);
    assert_eq!(pair.handed.borrow()[0], (whole.0.len(), whole.1.work));
    // One whose frames are longer than the link's MTU goes no further.
    let mut jumbo = whole;
    jumbo.1.work.as_mut().unwrap().cut = 8948;
    let dropped = pair.a.counters().send_dropped;
    NEXT.with(|next| next.borrow_mut().push_back(jumbo));
    pair.a.poll(pair.now);
    assert_eq!(pair.handed.borrow().len(), 1);
    assert!(pair.a.counters().send_dropped > dropped);
    // One a LAN port has for the machine reaches its socket, its checksum
    // never made, and none is asked for.
    let (client, server) = ends;
    pair.run(20);
    TAKES.set(true);
    DIVERTED.with(|seen| seen.borrow_mut().clear());
    let more = &data[..30_000];
    pair.a.socket_mut::<tcp::Socket<'static>>(client).unwrap().send_slice(more).unwrap();
    pair.a.poll(pair.now + MS);
    let taken: Vec<_> = DIVERTED.with(|seen| seen.borrow_mut().drain(..).collect());
    assert!(taken.iter().any(|(packet, _)| packet.len() > 10_000));
    TAKES.set(false);
    INWARD.with(|inward| inward.borrow_mut().extend(taken));
    pair.b.poll(pair.now + MS);
    let mut got = std::vec![0; 40_000];
    let socket = pair.b.socket_mut::<tcp::Socket<'static>>(server).unwrap();
    let len = socket.recv_slice(&mut got).unwrap();
    assert!(len > 10_000 && got[..len] == more[..len]);
    assert_eq!(pair.b.counters().received_damaged, 0);
}

#[test]
fn a_capture_sees_large_packets_whole_with_their_checksums() {
    static WATCHED: AtomicBool = AtomicBool::new(true);
    fn see(_: usize, frame: &[u8], _: Medium, outgoing: bool) {
        TAPPED.with(|tapped| tapped.borrow_mut().push((outgoing, frame.to_vec())));
    }
    let data = data(100_000);
    for offloads in [SOFTWARE, SUMS, CUTS] {
        let mut pair = pair(offloads);
        let tap = Tap { number: 1, watched: &WATCHED, see };
        pair.a.set_tap(Some(tap));
        pair.b.set_tap(Some(tap));
        let ends = pair.connect(50_000);
        assert_eq!(pair.carry(ends, &data, |_| ()), data);
        let tapped = TAPPED.with(|tapped| core::mem::take(&mut *tapped.borrow_mut()));
        for outgoing in [true, false] {
            let seen = tapped.iter().filter(|(way, _)| *way == outgoing);
            assert!(seen.clone().all(|(_, frame)| is_sound(frame, 14)));
            assert!(seen.map(|(_, frame)| frame.len()).max().unwrap() > 10_000);
        }
    }
}

#[test]
fn the_frames_of_two_connections_are_not_mixed() {
    let mut pair = pair(SOFTWARE);
    let (one, two) = (pair.connect(50_000), pair.connect(50_001));
    let (mine, its) = (data(60_000), data(60_000).into_iter().rev().collect::<Vec<u8>>());
    for (handle, data) in [(one.0, &mine), (two.0, &its)] {
        let socket = pair.a.socket_mut::<tcp::Socket<'static>>(handle).unwrap();
        assert_eq!(socket.send_slice(data).unwrap(), 60_000);
    }
    for round in 0..200 {
        pair.now += MS;
        pair.a.poll(pair.now);
        // The two connections' frames one after the other, as a switch may
        // have them.
        let frames: Vec<_> = pair.to_b.borrow_mut().drain(..).collect();
        let (even, odd): (Vec<_>, Vec<_>) =
            frames.into_iter().partition(|frame| frame.get(35) == Some(&0x50));
        let (mut even, mut odd) = (even.into_iter(), odd.into_iter());
        let runs = 1 + round % 3;
        loop {
            let before = pair.to_b.borrow().len();
            pair.to_b.borrow_mut().extend(even.by_ref().take(runs));
            pair.to_b.borrow_mut().extend(odd.by_ref().take(1));
            if pair.to_b.borrow().len() == before {
                break;
            }
        }
        pair.b.poll(pair.now);
    }
    for (handle, data) in [(one.1, &mine), (two.1, &its)] {
        let mut got = std::vec![0; 65_536];
        let socket = pair.b.socket_mut::<tcp::Socket<'static>>(handle).unwrap();
        let len = socket.recv_slice(&mut got).unwrap();
        assert!(got[..len] == data[..]);
    }
}
