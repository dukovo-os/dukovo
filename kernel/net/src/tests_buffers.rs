// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Connections whose buffers change as they go (ADR 0679), over a wire
//! that takes its time.

use core::cell::{Cell, RefCell};
use std::boxed::Box;
use std::collections::VecDeque;
use std::rc::Rc;
use std::vec::Vec;

use smoltcp::iface::SocketHandle;
use smoltcp::socket::tcp;
use smoltcp::time::Instant;

use crate::tests::memory;
use crate::{BUFFERS_MOST, Buffer, Ipv4Address, Ipv4Cidr, Link, Stack, Taken, TcpMemory};

const MS: u64 = 1_000_000;
const SHORT: usize = 65_536;

/// Frames under way one way, each with when it is there.
type Way = Rc<RefCell<VecDeque<(u64, Vec<u8>)>>>;

/// One end of a wire that carries a frame in `delay_ns`.
struct Card {
    mac: [u8; 6],
    now: Rc<Cell<u64>>,
    delay_ns: u64,
    inbox: Way,
    out: Way,
    /// Whether the next frame it sends is lost, if longer than a header's.
    loses: Rc<Cell<bool>>,
}

impl Link for Card {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn receive(&mut self, frame: &mut [u8]) -> Option<Taken> {
        let mut inbox = self.inbox.borrow_mut();
        let (_, got) = inbox.pop_front_if(|(at, _)| *at <= self.now.get())?;
        frame[..got.len()].copy_from_slice(&got);
        Some(Taken::frame(got.len()))
    }

    fn can_send(&mut self) -> bool {
        true
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        if frame.len() < 1_000 || !self.loses.replace(false) {
            self.out.borrow_mut().push_back((self.now.get() + self.delay_ns, frame.to_vec()));
        }
        true
    }

    fn flush(&mut self) {}
}

/// A connection between two machines, from `a` to `b`.
struct Pair {
    a: Stack<Card>,
    b: Stack<Card>,
    client: SocketHandle,
    server: SocketHandle,
    now: Rc<Cell<u64>>,
    loses: Rc<Cell<bool>>,
}

fn bytes(len: usize) -> &'static mut [u8] {
    Box::leak(std::vec![0u8; len].into_boxed_slice())
}

fn tcp_socket(grows: bool) -> tcp::Socket<'static> {
    let mut socket = TcpMemory { receive: bytes(SHORT), transmit: bytes(SHORT) }.socket();
    if grows {
        socket.set_buffers_most(BUFFERS_MOST);
    }
    socket
}

/// What came of `data` sent on a connection.
struct Carried {
    got: Vec<u8>,
    took_ns: u64,
}

impl Pair {
    /// Each end's socket is told that its buffers may grow if it `grows`.
    fn new(delay_ns: u64, grows: (bool, bool)) -> Pair {
        let (to_a, to_b): (Way, Way) = Default::default();
        let (now, loses) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
        let card = |last, inbox: &Way, out: &Way, loses| Card {
            mac: [2, 0, 0, 0, 0, last],
            now: now.clone(),
            delay_ns,
            inbox: inbox.clone(),
            out: out.clone(),
            loses,
        };
        let mut a = Stack::new(card(1, &to_a, &to_b, loses.clone()), memory(), 1, 0);
        let mut b = Stack::new(card(2, &to_b, &to_a, Rc::default()), memory(), 2, 0);
        let (here, there) = (Ipv4Address::new(10, 0, 0, 1), Ipv4Address::new(10, 0, 0, 2));
        a.set_ipv4(Ipv4Cidr::new(here, 24), None);
        b.set_ipv4(Ipv4Cidr::new(there, 24), None);
        let server = b.add_socket(tcp_socket(grows.1)).ok().unwrap();
        b.socket_mut::<tcp::Socket<'static>>(server).unwrap().listen(7).unwrap();
        let client = a.add_socket(tcp_socket(grows.0)).ok().unwrap();
        a.connect(client, (there.into(), 7), None, 50_000).unwrap();
        let mut pair = Pair { a, b, client, server, now, loses };
        pair.run(4 * delay_ns + 10 * MS);
        assert_eq!(pair.client().state(), tcp::State::Established);
        pair
    }

    fn client(&mut self) -> &mut tcp::Socket<'static> {
        self.a.socket_mut(self.client).unwrap()
    }

    fn server(&mut self) -> &mut tcp::Socket<'static> {
        self.b.socket_mut(self.server).unwrap()
    }

    /// Both machines at work for `ns`, looking ten times a millisecond.
    fn run(&mut self, ns: u64) {
        for _ in 0..ns.div_ceil(MS / 10) {
            self.now.set(self.now.get() + MS / 10);
            self.a.poll(self.now.get());
            self.b.poll(self.now.get());
        }
    }

    /// Gives each end's buffers that want it twice the memory.
    fn grow(&mut self) {
        if self.client().wants_transmit_buffer() {
            let twice = self.client().send_capacity() * 2;
            assert!(self.a.exchange(self.client, Buffer::Transmit, bytes(twice)).is_ok());
        }
        if self.server().wants_receive_buffer() {
            let twice = self.server().recv_capacity() * 2;
            assert!(self.b.exchange(self.server, Buffer::Receive, bytes(twice)).is_ok());
        }
    }

    /// Sends `data` from `client` to `server`, whose program reads all that
    /// comes; the first full frame after each `lose` bytes that came is
    /// lost.
    fn carry(&mut self, data: &[u8], lose: usize) -> Carried {
        self.carry_on(data, 0, lose)
    }

    /// As [`Pair::carry`], when `sent` bytes of `data` were sent already.
    fn carry_on(&mut self, data: &[u8], mut sent: usize, lose: usize) -> Carried {
        let mut got = Vec::new();
        let (began, mut next) = (self.now.get(), lose);
        while got.len() < data.len() {
            assert!(self.now.get() - began < 300_000 * MS, "{} came", got.len());
            loop {
                sent += self.client().send_slice(&data[sent..]).unwrap();
                let had = self.client().send_capacity();
                self.grow();
                if self.client().send_capacity() == had {
                    break;
                }
            }
            self.run(MS / 10);
            let mut part = std::vec![0; SHORT];
            while let Ok(len @ 1..) = self.server().recv_slice(&mut part) {
                got.extend(&part[..len]);
                self.grow();
            }
            if got.len() >= next {
                self.loses.set(true);
                next += lose;
            }
        }
        Carried { got, took_ns: self.now.get() - began }
    }
}

fn data(len: usize) -> Vec<u8> {
    (0..len).map(|at| (at * 7 + at / 251) as u8).collect()
}

const NEVER: usize = usize::MAX;

#[test]
fn buffers_grow_until_a_long_path_is_full() {
    let data = data(20_000_000);
    let mut pair = Pair::new(10 * MS, (true, true));
    let grown = pair.carry(&data, NEVER);
    assert!(grown.got == data);
    // 64 KiB a round trip of 20 ms would take 6 seconds.
    assert!(grown.took_ns < 1_500 * MS, "{} ms", grown.took_ns / MS);
    let (send, receive) = (pair.client().send_capacity(), pair.server().recv_capacity());
    assert!(send > 1 << 20 && send <= BUFFERS_MOST, "{send}");
    assert!(receive > 1 << 20 && receive <= BUFFERS_MOST, "{receive}");
}

#[test]
fn what_is_missing_when_a_buffer_grows_is_filled_in() {
    let data = data(6_000_000);
    let mut pair = Pair::new(5 * MS, (true, true));
    let carried = pair.carry(&data, 150_000);
    assert!(carried.got == data);
    assert!(pair.server().recv_capacity() > SHORT);
}

#[test]
fn a_slow_reader_or_an_end_that_was_not_asked_keeps_its_buffers() {
    let data = data(400_000);
    let mut pair = Pair::new(5 * MS, (false, false));
    assert!(pair.carry(&data, NEVER).got == data);
    assert_eq!(pair.client().send_capacity(), SHORT);
    assert_eq!(pair.server().recv_capacity(), SHORT);
    assert!(pair.a.exchange(pair.client, Buffer::Transmit, bytes(2 * SHORT)).is_err());

    // A program that reads 1,000 bytes a round trip does not wait for the
    // window.
    let mut pair = Pair::new(5 * MS, (true, true));
    let mut sent = 0;
    for _ in 0..100 {
        sent += pair.client().send_slice(&data[sent..]).unwrap();
        pair.run(10 * MS);
        let mut part = [0; 1_000];
        pair.server().recv_slice(&mut part).unwrap();
        assert!(!pair.server().wants_receive_buffer());
    }
}

#[test]
fn a_shorter_buffer_is_taken_by_a_connection_at_rest() {
    let data = data(10_000_000);
    let mut pair = Pair::new(10 * MS, (true, true));
    assert!(pair.carry(&data, NEVER).got == data);
    pair.run(100 * MS);
    let long = pair.server().recv_capacity();
    assert!(long > SHORT);

    // Not while it holds something.
    pair.client().send_slice(&data[..100]).unwrap();
    pair.run(100 * MS);
    let refused = pair.b.exchange(pair.server, Buffer::Receive, bytes(SHORT)).unwrap_err();
    assert_eq!(refused.len(), SHORT);
    let mut part = [0; 100];
    assert_eq!(pair.server().recv_slice(&mut part), Ok(100));

    let had = pair.b.exchange(pair.server, Buffer::Receive, bytes(SHORT)).unwrap();
    assert_eq!(had.len(), long);
    // It grows again when it is used again.
    assert!(pair.carry(&data, NEVER).got == data);
    assert!(pair.server().recv_capacity() > SHORT);
}

/// What the other end sent for the longer window before it hears of the
/// shorter one is dropped where it does not fit, and comes again, soon.
#[test]
fn what_a_shorter_window_drops_comes_again() {
    // The more came before, the more the congestion window lets go at once.
    for before in [100_000, 300_000, 1_000_000, 10_000_000] {
        let data = data(before + 2_000_000);
        let mut pair = Pair::new(10 * MS, (true, true));
        assert!(pair.b.exchange(pair.server, Buffer::Receive, bytes(1 << 20)).is_ok());
        assert!(pair.a.exchange(pair.client, Buffer::Transmit, bytes(1 << 20)).is_ok());
        assert!(pair.carry(&data[..before], NEVER).got == data[..before]);
        pair.run(100 * MS);
        let sent = pair.client().send_slice(&data[before..]).unwrap();
        pair.a.poll(pair.now.get());
        assert!(pair.b.exchange(pair.server, Buffer::Receive, bytes(SHORT)).is_ok());
        let rest = pair.carry_on(&data[before..], sent, NEVER);
        assert!(rest.got == data[before..]);
        assert!(rest.took_ns < 1_500 * MS, "{before}: {} ms", rest.took_ns / MS);
    }
}

#[test]
fn the_other_end_hears_at_once_of_a_shorter_window() {
    let mut pair = Pair::new(MS, (true, true));
    assert!(pair.b.exchange(pair.server, Buffer::Receive, bytes(1 << 20)).is_ok());
    pair.run(10 * MS);
    let before = pair.b.counters().sent_packets;
    assert!(pair.b.exchange(pair.server, Buffer::Receive, bytes(SHORT)).is_ok());
    pair.run(10 * MS);
    assert_eq!(pair.b.counters().sent_packets, before + 1);
    assert!(pair.b.exchange(pair.server, Buffer::Receive, bytes(BUFFERS_MOST + 1)).is_err());
}

#[test]
fn a_connection_that_goes_on_with_a_shorter_buffer_takes_what_fits() {
    let data = data(1_000_000);
    let mut pair = Pair::new(MS, (true, true));
    assert!(pair.b.exchange(pair.server, Buffer::Receive, bytes(1 << 20)).is_ok());
    pair.run(10 * MS);
    let mut other = tcp_socket(true);
    let now = Instant::from_micros((pair.now.get() / 1_000) as i64);
    other.repair_load(&pair.server().repair_save().unwrap(), now).unwrap();
    pair.b.remove_tcp(pair.server).unwrap();
    pair.server = pair.b.add_socket(other).ok().unwrap();
    // The client still has the longer window.
    assert!(pair.carry(&data, NEVER).got == data);
}
