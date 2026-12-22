// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The memory of programs' TCP, UDP and ping sockets (ADR 0183), lent to
//! smoltcp from the heap through leases, and taken back when the socket
//! comes out of its stack (ADR 0182).
//!
//! The memory comes back as the return value of `Stack::remove_tcp` or
//! `Stack::remove_udp`, and is turned into raw pointers ([`TcpPlaces`],
//! [`UdpPlaces`]) before the leases end: a call that has the slices as
//! arguments must not free them, as a lease's end says.
//!
//! Buffers of sockets that closed are kept to make new sockets with
//! ([`SPARES`]), so that a program that opens and closes connections does
//! not have the heap make and zero 128 KiB for each (ADR 0185). What a
//! closed socket left in a buffer stays out of reach: smoltcp reads only
//! the bytes written to a buffer since it was lent.
//!
//! A connection that goes faster than its buffers let it gets longer ones
//! ([`grow_tcp`]), up to an eighth of memory for all of them, and gives
//! them back when it is quiet ([`shorten_tcp`], ADR 0679).

use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicUsize, Ordering};

use radix_klog::warn;
use radix_mm::lease::{self, Lease};
use radix_mm::{FRAMES, Kmalloc, PAGE_SIZE};
use radix_net::smoltcp::iface::SocketHandle;
use radix_net::smoltcp::socket::tcp;
use radix_net::smoltcp::socket::{icmp, udp};
use radix_net::smoltcp::time::{Duration, Instant};
use radix_net::{BUFFERS_MOST, Buffer, PingMemory, Stack, TcpMemory, UdpMemory};
use radix_sync::Mutex;

use super::{Card, StackLock, kmalloc, values};

/// The bytes a TCP socket holds each way as it is made: the most it offers
/// the other end, and the most it sends before an answer, until its
/// connection shows that it goes faster than that ([`grow_tcp`]).
pub const TCP_BUFFER: usize = 65_536;
/// The bytes of datagrams a UDP socket holds each way: the longest the
/// loopback interface carries fits, 65,507 bytes, as on Linux.
pub const UDP_BUFFER: usize = TCP_BUFFER;
/// How many datagrams a UDP socket holds that its program has not read:
/// enough that its bytes fill before its count does, for datagrams of 256
/// bytes or more, as Linux counts only bytes. What does not fit is lost,
/// for the sender cannot be made to wait (ADR 1060).
pub const UDP_RECEIVE_DATAGRAMS: usize = UDP_BUFFER / 256;
/// How many datagrams a UDP socket holds that the stack has not sent yet:
/// a program that sends more waits for room, so this paces it and loses
/// nothing.
pub const UDP_SEND_DATAGRAMS: usize = 16;

/// The bytes of messages a ping socket holds each way on an interface,
/// and how many: the longest it sends is a quarter of them, an echo
/// request of 4,096 bytes with its header (ADR 0336).
pub const PING_BUFFER: usize = 16_384;
pub const PING_MESSAGES: usize = 16;
pub const PING_MAX: usize = PING_BUFFER / 4;

/// How many buffers of [`TCP_BUFFER`] bytes are kept once their sockets
/// closed: 32 sockets' worth, 4 MiB. A server's connections end in
/// bursts, each taking four buffers with it, its socket's and the one its
/// listening socket made to take the next; with fewer kept, most of the
/// next burst's were made again from the heap and zeroed, 128 KiB a
/// connection (ADR 0653).
const SPARES: usize = 64;

/// The buffers kept, from sockets that closed. A leaf lock: taken last,
/// and with the stack's lock held as a socket comes out of its stack.
static SPARE: Mutex<[Option<Vec<u8, Kmalloc>>; SPARES]> = Mutex::new([const { None }; SPARES]);

/// A buffer of [`TCP_BUFFER`] bytes for a new socket: a spare one, or one
/// made from the heap, zeroed.
fn buffer() -> Option<Vec<u8, Kmalloc>> {
    let spare = SPARE.lock().iter_mut().find_map(Option::take);
    spare.or_else(|| radix_mm::bytes::zeroed(TCP_BUFFER, kmalloc()).ok())
}

/// Keeps `buffer`, which a socket gave back, if there is room among the
/// spares; else, or if it is a longer one, it goes back to the heap.
fn keep(buffer: Vec<u8, Kmalloc>) {
    if buffer.len() != TCP_BUFFER {
        LONG.fetch_sub(buffer.len(), Ordering::Relaxed);
        return;
    }
    let mut spare = SPARE.lock();
    if let Some(slot) = spare.iter_mut().find(|slot| slot.is_none()) {
        *slot = Some(buffer);
        return;
    }
    // Freed without the lock.
    drop(spare);
    drop(buffer);
}

/// The bytes of all TCP buffers longer than [`TCP_BUFFER`].
static LONG: AtomicUsize = AtomicUsize::new(0);

/// The most bytes the longer buffers may take, so that a server's many
/// connections leave memory for all else: an eighth of the machine's.
fn long_most() -> usize {
    FRAMES.managed_pages() as usize * PAGE_SIZE / 8
}

/// Whether the longer buffers take half of what they may or more, so that
/// quiet connections should give theirs back soon.
pub fn is_long_scarce() -> bool {
    LONG.load(Ordering::Relaxed) >= long_most() / 2
}

/// A buffer of `len` bytes, more than [`TCP_BUFFER`], counted among the
/// longer ones, of which there are no more than `most` bytes then.
fn long_buffer(len: usize, most: usize) -> Option<Vec<u8, Kmalloc>> {
    if LONG.fetch_add(len, Ordering::Relaxed) + len <= most
        && let Ok(buffer) = radix_mm::bytes::zeroed(len, kmalloc())
    {
        return Some(buffer);
    }
    LONG.fetch_sub(len, Ordering::Relaxed);
    None
}

/// The leases of a TCP socket's memory.
pub struct TcpLeases {
    receive: Lease<u8, Kmalloc>,
    transmit: Lease<u8, Kmalloc>,
}

/// The leases of a UDP socket's memory.
pub struct UdpLeases {
    receive_meta: Lease<udp::PacketMetadata, Kmalloc>,
    receive: Lease<u8, Kmalloc>,
    transmit_meta: Lease<udp::PacketMetadata, Kmalloc>,
    transmit: Lease<u8, Kmalloc>,
}

/// The leases of a ping socket's memory on one interface.
pub struct PingLeases {
    receive_meta: Lease<icmp::PacketMetadata, Kmalloc>,
    receive: Lease<u8, Kmalloc>,
    transmit_meta: Lease<icmp::PacketMetadata, Kmalloc>,
    transmit: Lease<u8, Kmalloc>,
}

/// Memory for a ping socket on one interface, lent from the heap.
pub fn lend_ping() -> Option<(PingLeases, PingMemory)> {
    let receive_meta = values(|| icmp::PacketMetadata::EMPTY, PING_MESSAGES)?;
    let transmit_meta = values(|| icmp::PacketMetadata::EMPTY, PING_MESSAGES)?;
    let receive = radix_mm::bytes::zeroed(PING_BUFFER, kmalloc()).ok()?;
    let transmit = radix_mm::bytes::zeroed(PING_BUFFER, kmalloc()).ok()?;
    let (receive_meta_lease, receive_meta) = lease::lend(receive_meta);
    let (receive_lease, receive) = lease::lend(receive);
    let (transmit_meta_lease, transmit_meta) = lease::lend(transmit_meta);
    let (transmit_lease, transmit) = lease::lend(transmit);
    Some((
        PingLeases {
            receive_meta: receive_meta_lease,
            receive: receive_lease,
            transmit_meta: transmit_meta_lease,
            transmit: transmit_lease,
        },
        PingMemory { receive_meta, receive, transmit_meta, transmit },
    ))
}

/// Memory for a TCP socket, lent from the heap.
pub fn lend_tcp() -> Option<(TcpLeases, TcpMemory)> {
    lend_tcp_for(0, 0)
}

/// Memory for a TCP socket, lent from the heap, that has room for `receive`
/// bytes that came and `transmit` to send, however long the buffers of the
/// others are: for a connection that goes on.
pub fn lend_tcp_for(receive: usize, transmit: usize) -> Option<(TcpLeases, TcpMemory)> {
    let buffer_for = |len: usize| match len {
        0..=TCP_BUFFER => buffer(),
        _ if len > BUFFERS_MOST => None,
        _ => long_buffer(len.next_power_of_two(), usize::MAX),
    };
    let receive = buffer_for(receive)?;
    let Some(transmit) = buffer_for(transmit) else {
        keep(receive);
        return None;
    };
    let (receive_lease, receive) = lease::lend(receive);
    let (transmit_lease, transmit) = lease::lend(transmit);
    Some((
        TcpLeases { receive: receive_lease, transmit: transmit_lease },
        TcpMemory { receive, transmit },
    ))
}

/// Memory for a UDP socket, lent from the heap.
pub fn lend_udp() -> Option<(UdpLeases, UdpMemory)> {
    let receive_meta = values(|| udp::PacketMetadata::EMPTY, UDP_RECEIVE_DATAGRAMS)?;
    let transmit_meta = values(|| udp::PacketMetadata::EMPTY, UDP_SEND_DATAGRAMS)?;
    let receive = buffer()?;
    let Some(transmit) = buffer() else {
        keep(receive);
        return None;
    };
    let (receive_meta_lease, receive_meta) = lease::lend(receive_meta);
    let (receive_lease, receive) = lease::lend(receive);
    let (transmit_meta_lease, transmit_meta) = lease::lend(transmit_meta);
    let (transmit_lease, transmit) = lease::lend(transmit);
    Some((
        UdpLeases {
            receive_meta: receive_meta_lease,
            receive: receive_lease,
            transmit_meta: transmit_meta_lease,
            transmit: transmit_lease,
        },
        UdpMemory { receive_meta, receive, transmit_meta, transmit },
    ))
}

/// Where a TCP socket's memory is once it came back, as raw pointers:
/// what it was lent as is not used again.
pub struct TcpPlaces {
    receive: *mut [u8],
    transmit: *mut [u8],
}

impl TcpPlaces {
    /// Where `memory` is: its slices end here.
    pub fn of(memory: TcpMemory) -> TcpPlaces {
        let TcpMemory { receive, transmit } = memory;
        TcpPlaces { receive: ptr::from_mut(receive), transmit: ptr::from_mut(transmit) }
    }
}

/// Where a UDP socket's memory is once it came back, as [`TcpPlaces`].
pub struct UdpPlaces {
    receive_meta: *mut [udp::PacketMetadata],
    receive: *mut [u8],
    transmit_meta: *mut [udp::PacketMetadata],
    transmit: *mut [u8],
}

impl UdpPlaces {
    /// Where `memory` is: its slices end here.
    pub fn of(memory: UdpMemory) -> UdpPlaces {
        let UdpMemory { receive_meta, receive, transmit_meta, transmit } = memory;
        UdpPlaces {
            receive_meta: ptr::from_mut(receive_meta),
            receive: ptr::from_mut(receive),
            transmit_meta: ptr::from_mut(transmit_meta),
            transmit: ptr::from_mut(transmit),
        }
    }
}

/// Where a ping socket's memory is once it came back, as [`TcpPlaces`].
pub struct PingPlaces {
    receive_meta: *mut [icmp::PacketMetadata],
    receive: *mut [u8],
    transmit_meta: *mut [icmp::PacketMetadata],
    transmit: *mut [u8],
}

impl PingPlaces {
    /// Where `memory` is: its slices end here.
    pub fn of(memory: PingMemory) -> PingPlaces {
        let PingMemory { receive_meta, receive, transmit_meta, transmit } = memory;
        PingPlaces {
            receive_meta: ptr::from_mut(receive_meta),
            receive: ptr::from_mut(receive),
            transmit_meta: ptr::from_mut(transmit_meta),
            transmit: ptr::from_mut(transmit),
        }
    }
}

/// Takes the bytes `lease` lent back from `place`, where they came back to,
/// and keeps them for another socket: false if they were not where they
/// were lent, and stay lent.
///
/// # Safety
///
/// As for `Lease::take_back`: `place` is where the socket's memory came
/// back to, as the return value of the call that took the socket apart.
#[allow(unsafe_code)]
unsafe fn take_back(lease: Lease<u8, Kmalloc>, place: *mut [u8]) -> bool {
    // SAFETY: as the caller says.
    match unsafe { lease.take_back(place) } {
        Ok(buffer) => {
            keep(buffer);
            true
        }
        Err(_) => false,
    }
}

impl TcpLeases {
    /// Takes the memory back from where it came back to: false if some of
    /// it was not where it was lent, and stays lent.
    #[allow(unsafe_code)]
    pub fn end(self, places: &TcpPlaces) -> bool {
        // SAFETY: `places` is where the socket's memory came back to, as
        // the return value of the call that took the socket apart, turned
        // into raw pointers by `TcpPlaces::of` and not used otherwise:
        // nothing else reaches the memory, and no call still running has
        // it as an argument. `take_back` checks each is where it was lent.
        let ended = unsafe {
            [take_back(self.receive, places.receive), take_back(self.transmit, places.transmit)]
        };
        ended.into_iter().all(|ended| ended)
    }

    fn of(&mut self, way: Buffer) -> &mut Lease<u8, Kmalloc> {
        match way {
            Buffer::Receive => &mut self.receive,
            Buffer::Transmit => &mut self.transmit,
        }
    }

    /// Whether a buffer of the socket is longer than it was made with.
    pub fn is_long(&self) -> bool {
        self.receive.len().max(self.transmit.len()) > TCP_BUFFER
    }

    /// The bytes the socket holds of what goes by `way`.
    pub fn capacity(&self, way: Buffer) -> usize {
        match way {
            Buffer::Receive => self.receive.len(),
            Buffer::Transmit => self.transmit.len(),
        }
    }
}

/// Has the TCP socket `handle` of `stack` hold what goes by `way` in
/// `buffer`, in place of the memory lent through `leases`. Returns whether
/// it does, and the buffer it had then, or else `buffer`, to give back
/// without the stack's lock.
#[allow(unsafe_code)]
fn exchange(
    stack: &mut Stack<Card>,
    handle: SocketHandle,
    leases: &mut TcpLeases,
    way: Buffer,
    buffer: Vec<u8, Kmalloc>,
) -> (bool, Option<Vec<u8, Kmalloc>>) {
    let (lease, memory) = lease::lend(buffer);
    let (ended, place, taken) = match stack.exchange(handle, way, memory) {
        Ok(had) => (core::mem::replace(leases.of(way), lease), ptr::from_mut(had), true),
        Err(same) => (lease, ptr::from_mut(same), false),
    };
    // SAFETY: `place` is what came back as the return value of the stack's
    // `exchange`: what the socket had, or what it did not take. It is a raw
    // pointer since, and nothing else reaches the memory.
    let back = unsafe { ended.take_back(place) }.ok();
    if back.is_none() {
        warn!("Net: a TCP socket's memory did not come back as its buffer changed");
    }
    (taken, back)
}

/// Has the TCP socket `handle` of the stack under `lock` hold twice as much
/// of what goes by `way` as it does, in memory lent through `leases`: false
/// if it has the most, or there is no memory for it (ADR 0679). The lock is
/// held for one copy of what the socket holds, and not while the heap makes
/// a buffer or frees one.
pub fn grow_tcp(
    lock: &StackLock,
    handle: SocketHandle,
    leases: &mut TcpLeases,
    way: Buffer,
) -> bool {
    let twice = leases.capacity(way) * 2;
    if twice > BUFFERS_MOST {
        return false;
    }
    let Some(buffer) = long_buffer(twice, long_most()) else { return false };
    let mut stack = lock.lock();
    let (taken, back) = exchange(&mut stack, handle, leases, way, buffer);
    drop(stack);
    back.into_iter().for_each(keep);
    taken
}

/// Has the TCP socket `handle` of the stack under `lock` give back the
/// memory lent through `leases` that is longer than it was made with, if it
/// holds nothing and nothing came for `quiet_ns` at `now_ns`. Waits for no
/// lock: whoever holds one may wait for the memory this gives back.
pub fn shorten_tcp(
    lock: &StackLock,
    handle: SocketHandle,
    leases: &mut TcpLeases,
    (now_ns, quiet_ns): (u64, u64),
) {
    let now = Instant::from_micros((now_ns / 1_000) as i64);
    let quiet = lock.try_lock().is_some_and(|stack| {
        stack
            .socket::<tcp::Socket<'static>>(handle)
            .is_some_and(|socket| socket.is_quiet(now, Duration::from_micros(quiet_ns / 1_000)))
    });
    if !quiet {
        return;
    }
    for way in [Buffer::Receive, Buffer::Transmit] {
        if leases.capacity(way) == TCP_BUFFER {
            continue;
        }
        let Some(short) = buffer() else { return };
        let back = match lock.try_lock() {
            Some(mut stack) => exchange(&mut stack, handle, leases, way, short).1,
            None => Some(short),
        };
        back.into_iter().for_each(keep);
    }
}

impl UdpLeases {
    /// Takes the memory back from where it came back to, as
    /// [`TcpLeases::end`] does.
    #[allow(unsafe_code)]
    pub fn end(self, places: &UdpPlaces) -> bool {
        // SAFETY: as in `TcpLeases::end`, from `UdpPlaces::of`.
        let ended = unsafe {
            [
                self.receive_meta.end(places.receive_meta).is_ok(),
                take_back(self.receive, places.receive),
                self.transmit_meta.end(places.transmit_meta).is_ok(),
                take_back(self.transmit, places.transmit),
            ]
        };
        ended.into_iter().all(|ended| ended)
    }
}

impl PingLeases {
    /// Takes the memory back from where it came back to, as
    /// [`TcpLeases::end`] does; its buffers go back to the heap.
    #[allow(unsafe_code)]
    pub fn end(self, places: &PingPlaces) -> bool {
        // SAFETY: as in `TcpLeases::end`, from `PingPlaces::of`.
        let ended = unsafe {
            [
                self.receive_meta.end(places.receive_meta).is_ok(),
                self.receive.end(places.receive).is_ok(),
                self.transmit_meta.end(places.transmit_meta).is_ok(),
                self.transmit.end(places.transmit).is_ok(),
            ]
        };
        ended.into_iter().all(|ended| ended)
    }
}

/// Takes the TCP socket `handle` out of `stack`, the interface `name`'s,
/// and its memory back through `leases`. Memory that does not come back
/// stays lent, which leaks it, and is said.
pub fn end_tcp(stack: &mut Stack<Card>, handle: SocketHandle, leases: TcpLeases, name: &str) {
    let ended = match stack.remove_tcp(handle) {
        Some(memory) => leases.end(&TcpPlaces::of(memory)),
        None => false,
    };
    if !ended {
        warn!("Net: {name}: a TCP socket's memory did not come back");
    }
}

/// Takes back the memory of the TCP socket `handle` of `stack`, the
/// interface `name`'s, in TIME-WAIT, through `leases`: the socket stays in
/// its slot, with none, until TIME-WAIT ends (ADR 0188). Memory that does
/// not come back stays lent, which leaks it, and is said.
pub fn shed_tcp(stack: &mut Stack<Card>, handle: SocketHandle, leases: TcpLeases, name: &str) {
    let ended = match stack.shed_tcp(handle) {
        Some(memory) => leases.end(&TcpPlaces::of(memory)),
        None => false,
    };
    if !ended {
        warn!("Net: {name}: a TCP socket's memory did not come back from TIME-WAIT");
    }
}

/// Takes the UDP socket `handle` out of `stack`, as [`end_tcp`] does.
pub fn end_udp(stack: &mut Stack<Card>, handle: SocketHandle, leases: UdpLeases, name: &str) {
    let ended = match stack.remove_udp(handle) {
        Some(memory) => leases.end(&UdpPlaces::of(memory)),
        None => false,
    };
    if !ended {
        warn!("Net: {name}: a UDP socket's memory did not come back");
    }
}

/// Takes the ping socket `handle` out of `stack`, as [`end_tcp`] does.
pub fn end_ping(stack: &mut Stack<Card>, handle: SocketHandle, leases: PingLeases, name: &str) {
    let ended = match stack.remove_icmp(handle) {
        Some(memory) => leases.end(&PingPlaces::of(memory)),
        None => false,
    };
    if !ended {
        warn!("Net: {name}: a ping socket's memory did not come back");
    }
}

/// Takes back the memory of `socket`, a ping socket no stack took.
pub fn give_back_ping(leases: PingLeases, socket: icmp::Socket<'static>) {
    if !leases.end(&PingPlaces::of(PingMemory::of(socket))) {
        warn!("Net: a ping socket's memory did not come back");
    }
}

/// Takes back the memory of `socket`, a TCP socket no stack took.
pub fn give_back_tcp(leases: TcpLeases, socket: radix_net::smoltcp::socket::tcp::Socket<'static>) {
    if !leases.end(&TcpPlaces::of(TcpMemory::of(socket))) {
        warn!("Net: a TCP socket's memory did not come back");
    }
}

/// Takes back the memory of `socket`, a UDP socket no stack took.
pub fn give_back_udp(leases: UdpLeases, socket: udp::Socket<'static>) {
    if !leases.end(&UdpPlaces::of(UdpMemory::of(socket))) {
        warn!("Net: a UDP socket's memory did not come back");
    }
}
