// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Network sockets checkpointed and made again (ADR 0958): the record
//! radix-process(2)'s `describe` writes for a socket of a network space
//! ([`InetSocket::describe`]), right after the socket's file record
//! (`user::checkpoint::files`), and the socket radix-network-space(2)'s
//! `restore_socket` makes from it ([`restore`]), to which radix-file(2)'s
//! `restore` then gives what the file record keeps.
//!
//! A TCP connection goes as smoltcp's repair carries it (`tcp::Repair`),
//! with the bytes it has to read and to send in the data file, and comes
//! back without a handshake, as Linux's `TCP_REPAIR` has it. Its space is
//! quiet meanwhile (`NetworkSpace::set_quiet`), so that neither end hears
//! from the other, and a socket of a quiet space that closes ends at once,
//! sending neither a FIN nor a reset ([`end_quietly`]). A listening socket
//! goes with the connections waiting for its `accept`, each as a
//! connection goes, and comes back with them in its pools. A UDP socket
//! goes bound or connected, without the datagrams it holds, which a
//! network may lose as well.
//!
//! Only what is on the space's own stacks goes: its `lo`, its segments'
//! and its LAN ports'. A connection out through the machine's stacks, or
//! one being made or ended, has no record, and each is refused by a
//! reason of its own (radix-checkpoint(2)'s CheckpointRefusal), which Hull
//! names.

use alloc::vec::Vec;

use radix_abi::Status;
use radix_abi::checkpoint::{CheckpointRefusal, RecordKind};
use radix_abi::errors::Kernel;
use radix_abi::process::PipeFlags;
use radix_cap::Rights;
use radix_checkpoint::socket::{
    Address, BUFFER_MAX, Connection, Endpoint as Ends, Options as Kept, SocketKind, SocketRecord,
    TcpState, write_socket,
};
use radix_checkpoint::tags::socket as tag;
use radix_checkpoint::{RecordError, Writer};
use radix_mm::Kmalloc;
use radix_net::ports::{Protocol, Ranges, Reuse, Tables, Versions};
use radix_net::smoltcp::iface::SocketHandle;
use radix_net::smoltcp::socket::tcp;
use radix_net::smoltcp::time::Instant;
use radix_net::smoltcp::wire::{IpAddress, IpEndpoint, Ipv4Address, Ipv6Address, TcpSeqNumber};
use radix_net::{BUFFERS_MOST, Stack};
use radix_vfs::{NodeRef, SliceMut};

use super::{
    Authority, Endpoint, InetSocket, Kind, Leases, Options, Part, Phase, State, kmalloc, memory,
    new_file, stacks_for, status, tcp_socket, waits,
};
use crate::net::firewall::Owner;
use crate::net::memory::TcpLeases;
use crate::net::space::SpaceRef;
use crate::net::waiters::Wakers;
use crate::net::{Card, InterfaceRef};
use crate::sched;

impl InetSocket {
    /// Writes its record (radix-checkpoint(2)'s `socket` kind) into `out`,
    /// and adds the bytes its connections have to read and to send to
    /// `data`, for radix-process(2)'s `describe` (ADR 0958): a UDP socket,
    /// bound or connected or neither; a listening TCP socket, with the
    /// connections waiting for its `accept`; or a TCP connection. A
    /// connection, waiting ones included, is read only while its space is
    /// quiet, so that what is read is what the other end last heard.
    ///
    /// The record's size, or, with `data` as it was, the refusal of a
    /// socket no record carries: a ping socket (ping_socket); a stream
    /// socket neither listening nor connected, a connection being made,
    /// ended or reset, and a listening socket with such a connection
    /// waiting (tcp_state); a socket of no space, a connection out through
    /// the machine's stacks, and a listening socket with such a connection
    /// waiting (machine_stacks).
    ///
    /// # Errors
    ///
    /// busy for a connection of a space that is not quiet; no_room if the
    /// record does not fit in `out`; no_memory.
    pub fn describe(
        &self,
        out: &mut [u8],
        data: &mut Vec<u8, Kmalloc>,
    ) -> Result<Result<usize, CheckpointRefusal>, Status> {
        let before = data.len();
        let state = self.state.lock();
        let Some(space) = state.space.clone() else {
            return Ok(Err(CheckpointRefusal::MachineStacks));
        };
        let mut writer = Writer::new(out, RecordKind::Socket);
        let why = match (self.kind, state.phase) {
            (Kind::Datagram, _) => {
                describe_datagram(&state, &mut writer);
                CheckpointRefusal::None
            }
            (Kind::Stream, Phase::Connected) => {
                describe_connection(&state, &space, &mut writer, data)?
            }
            (Kind::Stream, Phase::Listening) => {
                describe_listener(&state, &space, &mut writer, data)?
            }
            (Kind::Ping, _) => CheckpointRefusal::PingSocket,
            (Kind::Stream, Phase::Fresh | Phase::Connecting) => CheckpointRefusal::TcpState,
        };
        if why != CheckpointRefusal::None {
            data.truncate(before);
            return Ok(Err(why));
        }
        writer.finish().map(Ok).map_err(|_| status(Kernel::NoRoom))
    }
}

/// Writes a UDP socket's record: what it is, where it is bound and
/// connected, and its options.
fn describe_datagram(state: &State, writer: &mut Writer<'_>) {
    write_socket(writer, SocketKind::Datagram, state.v6, state.shut_read, state.shut_write);
    if let Some(local) = state.local {
        ends_of(local).write(writer, tag::LOCAL);
    }
    if state.phase == Phase::Connected
        && let Some((address, port)) = state.peer
    {
        ends_of((Some(address), port)).write(writer, tag::PEER);
    }
    kept_of(&state.options).write(writer);
}

/// Writes a TCP connection's record, and adds its bytes to `data`: the
/// refusal of one no record carries.
fn describe_connection(
    state: &State,
    space: &SpaceRef,
    writer: &mut Writer<'_>,
    data: &mut Vec<u8, Kmalloc>,
) -> Result<CheckpointRefusal, Status> {
    let Some(part) = state.parts.first() else { return Ok(CheckpointRefusal::TcpState) };
    if matches!(part.interface, InterfaceRef::Machine(_)) {
        return Ok(CheckpointRefusal::MachineStacks);
    }
    if !space.is_quiet() {
        return Err(status(Kernel::Busy));
    }
    let Some(connection) = save(&part.interface.stack.lock(), part.handle, data)? else {
        return Ok(CheckpointRefusal::TcpState);
    };
    write_socket(writer, SocketKind::Connection, state.v6, state.shut_read, state.shut_write);
    kept_of(&state.options).write(writer);
    connection.write(writer, tag::CONNECTION);
    writer.u64(tag::OWN_PORT, u64::from(state.held.is_some()));
    Ok(CheckpointRefusal::None)
}

/// Writes a listening socket's record, and adds the bytes of the
/// connections waiting for its `accept` to `data`: the refusal of one of
/// them that no record carries.
fn describe_listener(
    state: &State,
    space: &SpaceRef,
    writer: &mut Writer<'_>,
    data: &mut Vec<u8, Kmalloc>,
) -> Result<CheckpointRefusal, Status> {
    let Some(local) = state.local else { return Ok(CheckpointRefusal::TcpState) };
    let backlog = state.pools.first().map_or(1, |pool| pool.members.lock().backlog);
    write_socket(writer, SocketKind::Listener, state.v6, state.shut_read, state.shut_write);
    ends_of(local).write(writer, tag::LOCAL);
    // At most WAITING_MAX, which fits.
    writer.u32(tag::BACKLOG, backlog as u32);
    kept_of(&state.options).write(writer);
    for pool in &state.pools {
        let stack = pool.interface.stack.lock();
        let members = pool.members.lock();
        for part in members.parts.iter().filter(|part| waits(&stack, part)) {
            if matches!(pool.interface, InterfaceRef::Machine(_)) {
                return Ok(CheckpointRefusal::MachineStacks);
            }
            if !space.is_quiet() {
                return Err(status(Kernel::Busy));
            }
            let Some(connection) = save(&stack, part.handle, data)? else {
                return Ok(CheckpointRefusal::TcpState);
            };
            connection.write(writer, tag::WAITING);
        }
    }
    Ok(CheckpointRefusal::None)
}

/// The connection of the TCP socket `handle` on `stack`, its stack, with
/// the bytes it has to read, then those it has to send, added to `data`:
/// `None` if it is in a state no record carries.
fn save(
    stack: &Stack<Card>,
    handle: SocketHandle,
    data: &mut Vec<u8, Kmalloc>,
) -> Result<Option<Connection>, Status> {
    let Some(socket) = stack.socket::<tcp::Socket<'static>>(handle) else { return Ok(None) };
    let Ok(repair) = socket.repair_save() else { return Ok(None) };
    let len = |pieces: [&[u8]; 2]| pieces[0].len() + pieces[1].len();
    let (receive_len, send_len) = (len(repair.receive), len(repair.send));
    let Some(connection) = connection_of(&repair, receive_len, send_len) else { return Ok(None) };
    data.try_reserve(receive_len + send_len).map_err(|_| status(Kernel::NoMemory))?;
    for &byte in repair.receive.iter().chain(&repair.send).copied().flatten() {
        // Room was reserved above.
        let _ = data.push_within_capacity(byte);
    }
    Ok(Some(connection))
}

/// A connection's record of `repair`, which holds `receive_len` bytes to
/// read and `send_len` to send.
fn connection_of(
    repair: &tcp::Repair<'_>,
    receive_len: usize,
    send_len: usize,
) -> Option<Connection> {
    let state = match repair.state {
        tcp::State::Established => TcpState::Established,
        tcp::State::FinWait1 => TcpState::FinWait1,
        tcp::State::FinWait2 => TcpState::FinWait2,
        tcp::State::CloseWait => TcpState::CloseWait,
        tcp::State::LastAck => TcpState::LastAck,
        tcp::State::Closing => TcpState::Closing,
        _ => return None,
    };
    let sequence = |number: TcpSeqNumber| number.0 as u32;
    Some(Connection {
        state,
        local: ends_of((Some(repair.local.addr), repair.local.port)),
        remote: ends_of((Some(repair.remote.addr), repair.remote.port)),
        send_unacknowledged: sequence(repair.send_unacknowledged),
        send_next: sequence(repair.send_next),
        receive_first: sequence(repair.receive_first),
        ack_sent: repair.ack_sent.map(sequence),
        window_sent: repair.window_sent,
        window_shift: repair.window_shift,
        remote_window_scale: repair.remote_window_scale,
        remote_window: u32::try_from(repair.remote_window).ok()?,
        remote_has_sack: repair.remote_has_sack,
        remote_mss: u16::try_from(repair.remote_mss).ok()?,
        timestamp: repair.timestamp,
        remote_timestamp: repair.remote_timestamp,
        receive_len: u32::try_from(receive_len).ok()?,
        send_len: u32::try_from(send_len).ok()?,
    })
}

/// An endpoint as a record has it.
fn ends_of((address, port): Endpoint) -> Ends {
    let address = address.map(|address| match address {
        IpAddress::Ipv4(ip) => Address::V4(ip.octets()),
        IpAddress::Ipv6(ip) => Address::V6(ip.octets()),
    });
    Ends { address, port }
}

/// An endpoint a record has.
fn endpoint_of(ends: Ends) -> Endpoint {
    let address = ends.address.map(|address| match address {
        Address::V4(octets) => IpAddress::Ipv4(Ipv4Address::from(octets)),
        Address::V6(octets) => IpAddress::Ipv6(Ipv6Address::from(octets)),
    });
    (address, ends.port)
}

/// A socket's options as a record has them.
fn kept_of(options: &Options) -> Kept {
    Kept {
        reuse_address: options.reuse_address,
        reuse_port: options.reuse_port,
        keep_alive: options.keep_alive,
        keep_idle_secs: options.keep_idle_secs,
        keep_interval_secs: options.keep_interval_secs,
        keep_count: options.keep_count,
        no_delay: options.no_delay,
        quick_ack: options.quick_ack,
        broadcast: options.broadcast,
        time_to_live: options.time_to_live,
        receive_timeout_ns: options.receive_timeout_ns,
        send_timeout_ns: options.send_timeout_ns,
        device: options.device,
        v6_only: options.v6_only,
        multicast_interface: options.multicast_interface,
        multicast_hops: options.multicast_hops,
        multicast_loop: options.multicast_loop,
        packet_info: options.packet_info,
        receive_errors: options.receive_errors,
        type_of_service: options.type_of_service,
        linger: options.linger,
        out_of_band_inline: options.out_of_band_inline,
    }
}

/// The options a record has.
fn options_of(kept: &Kept) -> Options {
    Options {
        reuse_address: kept.reuse_address,
        reuse_port: kept.reuse_port,
        keep_alive: kept.keep_alive,
        keep_idle_secs: kept.keep_idle_secs,
        keep_interval_secs: kept.keep_interval_secs,
        keep_count: kept.keep_count,
        no_delay: kept.no_delay,
        quick_ack: kept.quick_ack,
        broadcast: kept.broadcast,
        time_to_live: kept.time_to_live,
        receive_timeout_ns: kept.receive_timeout_ns,
        send_timeout_ns: kept.send_timeout_ns,
        device: kept.device,
        v6_only: kept.v6_only,
        multicast_interface: kept.multicast_interface,
        multicast_hops: kept.multicast_hops,
        multicast_loop: kept.multicast_loop,
        packet_info: kept.packet_info,
        receive_errors: kept.receive_errors,
        type_of_service: kept.type_of_service,
        linger: kept.linger,
        out_of_band_inline: kept.out_of_band_inline,
    }
}

/// invalid_argument for a record that is not one, naming its field.
fn refused(err: RecordError) -> Status {
    Kernel::InvalidArgument.status(err.tag())
}

/// Makes a socket of `space` from `record`, a socket record as
/// [`InetSocket::describe`] wrote it, with the bytes its connections have
/// to read and to send read from `data` at `offset`, and puts its file in
/// `user`'s slot `to` (radix-network-space(2)'s `restore_socket`, ADR
/// 0958). The caller checked the control right, whose `rights` the socket
/// binds with: any port of the space, as its programs' sockets may. A
/// connection comes back only while the space is quiet, and only at an
/// address the space holds.
///
/// # Errors
///
/// invalid_argument for a record that is not one, detail the field's tag,
/// or one smoltcp's repair refuses, or bytes the data file does not hold;
/// busy for a connection while the space is not quiet;
/// address_not_available for an address the space does not hold;
/// address_in_use for a port another socket of the space holds; occupied
/// for a slot `to` that is not empty; no_memory.
pub fn restore(
    user: &crate::user::UserRef,
    space: &SpaceRef,
    rights: Rights,
    record: &[u8],
    (data, offset): (&NodeRef, u64),
    to: u32,
) -> Result<(), Status> {
    let read = SocketRecord::read(record).map_err(refused)?;
    let connects = read.connection.is_some() || read.waiting_count > 0;
    if connects && !space.is_quiet() {
        return Err(status(Kernel::Busy));
    }
    let kind = match read.kind {
        SocketKind::Datagram => Kind::Datagram,
        SocketKind::Connection | SocketKind::Listener => Kind::Stream,
    };
    let made = new_file(user, kind, read.v6, PipeFlags::NONE, Some(space.clone()))?;
    let socket = made.inet().ok_or(status(Kernel::InvalidArgument))?;
    {
        let mut state = socket.locked();
        if let Some(kept) = &read.options {
            state.options = options_of(kept);
        }
        state.shut_read = read.shut_read;
        state.shut_write = read.shut_write;
    }
    let authority = Authority { rights, ports: Ranges::of(0, 65_536) };
    let mut data = Data { node: data, at: offset };
    match read.kind {
        SocketKind::Datagram => socket.restore_datagram(&read, &authority)?,
        SocketKind::Listener => socket.restore_listener(&read, &authority, &mut data)?,
        SocketKind::Connection => {
            let connection = read.connection.ok_or(status(Kernel::InvalidArgument))?;
            socket.restore_connection(&connection, read.own_port, &mut data)?;
        }
    }
    super::install(user, to, made, PipeFlags::NONE)
}

const _: () = assert!(BUFFER_MAX as usize == BUFFERS_MOST, "a record's buffers are a socket's");

/// The bytes a connection has to read, and those it has to send.
type Queued = [Vec<u8, Kmalloc>; 2];

/// The data file a restore reads, from where it is.
struct Data<'a> {
    node: &'a NodeRef,
    at: u64,
}

impl Data<'_> {
    /// The bytes of `connection`, each buffer's on its own: the two
    /// together may be longer than the heap's longest block.
    fn queued(&mut self, connection: &Connection) -> Result<Queued, Status> {
        Ok([self.take(connection.receive_len)?, self.take(connection.send_len)?])
    }

    /// The next `len` bytes: invalid_argument if the file holds fewer.
    fn take(&mut self, len: u32) -> Result<Vec<u8, Kmalloc>, Status> {
        let len = len as usize;
        let mut bytes = Vec::new_in(kmalloc());
        bytes.try_reserve_exact(len).map_err(|_| status(Kernel::NoMemory))?;
        while bytes.len() < len {
            // Room was reserved above.
            let _ = bytes.push_within_capacity(0);
        }
        let mut done = 0;
        while done < len {
            let at = self.at.saturating_add(done as u64);
            let read =
                self.node.read(at, &mut SliceMut(&mut bytes[done..])).map_err(crate::fs::status)?;
            if read == 0 {
                return Err(status(Kernel::InvalidArgument));
            }
            done += read;
        }
        self.at = self.at.saturating_add(len as u64);
        Ok(bytes)
    }
}

/// smoltcp's repair of `connection`, with its bytes.
fn repair_of<'a>(connection: &Connection, [receive, send]: &'a Queued) -> tcp::Repair<'a> {
    let endpoint = |ends: Ends| {
        let (address, port) = endpoint_of(ends);
        // Each end has an address, as the record was checked.
        IpEndpoint::new(address.unwrap_or(IpAddress::Ipv4(Ipv4Address::UNSPECIFIED)), port)
    };
    let sequence = |number: u32| TcpSeqNumber(number as i32);
    tcp::Repair {
        state: match connection.state {
            TcpState::Established => tcp::State::Established,
            TcpState::FinWait1 => tcp::State::FinWait1,
            TcpState::FinWait2 => tcp::State::FinWait2,
            TcpState::CloseWait => tcp::State::CloseWait,
            TcpState::LastAck => tcp::State::LastAck,
            TcpState::Closing => tcp::State::Closing,
        },
        local: endpoint(connection.local),
        remote: endpoint(connection.remote),
        send_unacknowledged: sequence(connection.send_unacknowledged),
        send_next: sequence(connection.send_next),
        receive_first: sequence(connection.receive_first),
        ack_sent: connection.ack_sent.map(sequence),
        window_sent: connection.window_sent,
        window_shift: connection.window_shift,
        remote_window: connection.remote_window as usize,
        remote_window_scale: connection.remote_window_scale,
        remote_has_sack: connection.remote_has_sack,
        remote_mss: usize::from(connection.remote_mss),
        timestamp: connection.timestamp,
        remote_timestamp: connection.remote_timestamp,
        receive: [receive, &[]],
        send: [send, &[]],
    }
}

/// smoltcp's clock now.
fn now() -> Instant {
    Instant::from_micros(i64::try_from(sched::now_ns() / 1_000).unwrap_or(i64::MAX))
}

/// Has the new socket `handle` on `stack` go on with `connection`, with
/// `bytes`: false if smoltcp refuses, for numbers that do not agree or
/// bytes that do not fit. Not inlined: smoltcp's repair is large for the
/// stack of [`repaired_part`] (ADR 0058).
#[inline(never)]
fn repair(
    stack: &mut Stack<Card>,
    handle: SocketHandle,
    connection: &Connection,
    bytes: &Queued,
) -> bool {
    let Some(socket) = stack.socket_mut::<tcp::Socket<'static>>(handle) else { return false };
    socket.repair_load(&repair_of(connection, bytes), now()).is_ok()
}

/// A closed socket on `interface` with buffers for `receive` and `send`
/// bytes and `options`: in a frame of its own, as sockets are large (ADR
/// 0058).
#[inline(never)]
fn closed_socket(
    interface: &InterfaceRef,
    (receive, send): (usize, usize),
    options: &Options,
) -> Result<(SocketHandle, TcpLeases), Status> {
    let (leases, memory) = memory::lend_tcp_for(receive, send).ok_or(status(Kernel::NoMemory))?;
    let mut socket = tcp_socket(interface, memory);
    options.apply(&mut socket, interface, true);
    let added = interface.add_socket(&mut interface.stack.lock(), socket);
    match added {
        Ok(handle) => Ok((handle, leases)),
        Err(socket) => {
            memory::give_back_tcp(leases, socket);
            Err(status(Kernel::NoMemory))
        }
    }
}

/// A part on `interface` whose socket goes on with `connection`, the
/// record's `field`, with `bytes`, and `options`, waking `wakers` if any:
/// a listening socket's pool counts its connections instead.
fn repaired_part(
    interface: InterfaceRef,
    (connection, field): (&Connection, u32),
    bytes: &Queued,
    options: &Options,
    wakers: Option<&Wakers>,
) -> Result<Part, Status> {
    // Room for what it holds, and for what the other end may send for the
    // window it was told last (ADR 0679).
    let window = usize::from(connection.window_sent) << connection.window_shift.min(14);
    let receive = connection.receive_len as usize;
    let receive = receive.saturating_add(window).min(BUFFERS_MOST).max(receive);
    let (handle, leases) =
        closed_socket(&interface, (receive, connection.send_len as usize), options)?;
    let mut stack = interface.stack.lock();
    // Repaired where it is, so that the socket is not moved again: it is
    // closed until then, and sends nothing.
    if !repair(&mut stack, handle, connection, bytes) {
        memory::end_tcp(&mut stack, handle, leases, interface.name.as_str());
        return Err(Kernel::InvalidArgument.status(field));
    }
    if let Some(Wakers { receive, send }) = wakers {
        stack.set_wakers(handle, receive, send);
    }
    drop(stack);
    Ok(Part::new(interface, handle, Leases::Tcp(leases)))
}

impl InetSocket {
    /// Binds a new UDP socket as `read` says, and connects it.
    fn restore_datagram(
        &self,
        read: &SocketRecord<'_>,
        authority: &Authority,
    ) -> Result<(), Status> {
        {
            let mut state = self.locked();
            if let Some(local) = read.local {
                let local = endpoint_of(local);
                state.owner = Owner::default();
                self.bind_locked(&mut state, local, Some(authority))?;
            }
            if let Some(peer) = read.peer {
                let (Some(address), port) = endpoint_of(peer) else {
                    return Err(Kernel::InvalidArgument.status(tag::PEER));
                };
                self.bind_if_not(&mut state)?;
                state.peer = Some((address, port));
                state.phase = Phase::Connected;
                self.watch(&mut state)?;
            }
        }
        // A datagram socket of a space serves what is published to its port.
        self.hosted();
        Ok(())
    }

    /// Has a new stream socket listen as `read` says, with the connections
    /// that wait for its `accept`, whose bytes `data` holds.
    fn restore_listener(
        &self,
        read: &SocketRecord<'_>,
        authority: &Authority,
        data: &mut Data<'_>,
    ) -> Result<(), Status> {
        {
            let mut state = self.locked();
            let local = read.local.map(endpoint_of).ok_or(status(Kernel::InvalidArgument))?;
            self.bind_locked(&mut state, local, Some(authority))?;
        }
        self.listen(read.backlog)?;
        for connection in read.waiting() {
            let bytes = data.queued(&connection)?;
            let state = self.locked();
            let (local, port) = endpoint_of(connection.local);
            let versions = state.versions();
            let stacks = stacks_for(state.space.as_deref(), local, 0, versions, port);
            let pool = stacks
                .filter_map(|(interface, _)| {
                    state.pools.iter().find(|pool| pool.interface.is(&interface))
                })
                .next()
                .ok_or(status(Kernel::AddressNotAvailable))?;
            let interface = pool.interface.clone();
            let waiting = (&connection, tag::WAITING);
            let mut part = repaired_part(interface, waiting, &bytes, &state.options, None)?;
            part.pool = pool.id;
            part.publish = pool.publish;
            let mut stack = pool.interface.stack.lock();
            let mut members = pool.members.lock();
            if let Some(socket) = stack.socket_mut::<tcp::Socket<'static>>(part.handle) {
                socket.set_pooled(true);
            }
            if members.parts.try_reserve(1).is_err() {
                drop((members, stack));
                end_part(part);
                return Err(status(Kernel::NoMemory));
            }
            // Room was reserved just now. The next refill counts it as
            // made, and wakes a thread in `accept` for it.
            let _ = members.parts.push_within_capacity(part);
            drop((members, stack));
            pool.interface.kick();
        }
        Ok(())
    }

    /// Has a new stream socket go on with `connection`, whose bytes `data`
    /// holds, at the address it had, which the space must hold, holding
    /// its port in the space's tables again if `own_port`.
    fn restore_connection(
        &self,
        connection: &Connection,
        own_port: bool,
        data: &mut Data<'_>,
    ) -> Result<(), Status> {
        let bytes = data.queued(connection)?;
        let mut state = self.locked();
        let ((local, port), (remote, remote_port)) =
            (endpoint_of(connection.local), endpoint_of(connection.remote));
        let (Some(local), Some(remote)) = (local, remote) else {
            return Err(Kernel::InvalidArgument.status(tag::CONNECTION));
        };
        let versions = state.versions();
        let device = state.options.device;
        let (interface, _) =
            stacks_for(state.space.as_deref(), Some(local), device, versions, port)
                .next()
                .ok_or(status(Kernel::AddressNotAvailable))?;
        state.parts.try_reserve_exact(1).map_err(|_| status(Kernel::NoMemory))?;
        // One that connected holds its port, so that no socket of the space
        // binds it or is given it while the connection lasts, in the
        // version of IP the connection is on. One a listening socket took
        // holds none, as the listener holds it, whether the listener is
        // made again before it or after.
        let held = if own_port {
            let version = match local {
                IpAddress::Ipv4(_) => Versions::Ipv4,
                IpAddress::Ipv6(_) => Versions::Ipv6,
            };
            let tables = state.tables(Protocol::Tcp);
            let reuse = Reuse::NONE;
            let held = Tables::take_on(tables, Protocol::Tcp, version, port, device, reuse);
            Some(held.ok_or(status(Kernel::AddressInUse))?)
        } else {
            None
        };
        let own = (connection, tag::CONNECTION);
        let wakers = Some(&state.wakers);
        let mut part = repaired_part(interface.clone(), own, &bytes, &state.options, wakers)?;
        part.counters = match (&interface, state.space.as_ref()) {
            (InterfaceRef::Space(_), Some(space)) => space.counters_at(local),
            _ => None,
        };
        // Room was reserved above.
        let _ = state.parts.push_within_capacity(part);
        state.local = Some((Some(local), port));
        state.held = held;
        state.peer = Some((remote, remote_port));
        state.scope = interface.index();
        state.phase = Phase::Connected;
        drop(state);
        interface.kick();
        Ok(())
    }
}

/// Ends the parts of `state`, a socket's of a quiet space that closes, at
/// once (ADR 0958): its connections send neither a FIN nor a reset, and
/// leave no orphan behind to send one later, as Linux's sockets in repair
/// mode close. Those on the machine's stacks, which are not quiet, close
/// as any socket's do.
pub(super) fn end_quietly(state: &mut State) {
    let quiet = |interface: &InterfaceRef| !matches!(interface, InterfaceRef::Machine(_));
    let mut at = 0;
    while let Some(part) = state.parts.get(at) {
        if quiet(&part.interface) {
            end_part(state.parts.remove(at));
        } else {
            at += 1;
        }
    }
    at = 0;
    while let Some(pool) = state.pools.get(at) {
        if !quiet(&pool.interface) {
            at += 1;
            continue;
        }
        let pool = state.pools.remove(at);
        pool.interface.forget_pool(&pool);
        let parts = core::mem::replace(&mut pool.members.lock().parts, Vec::new_in(kmalloc()));
        for part in parts {
            end_part(part);
        }
    }
}

/// Takes `part` out of its stack at once, sending nothing.
fn end_part(part: Part) {
    let Part { interface, handle, leases, .. } = part;
    let mut stack = interface.stack.lock();
    let name = interface.name.as_str();
    match leases {
        Leases::Tcp(leases) => memory::end_tcp(&mut stack, handle, leases, name),
        Leases::Udp(leases) => memory::end_udp(&mut stack, handle, leases, name),
        Leases::Ping(leases) => memory::end_ping(&mut stack, handle, leases, name),
    }
}
