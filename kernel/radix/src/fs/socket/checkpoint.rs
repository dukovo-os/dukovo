// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A Unix socket's part of a checkpoint and a restore (ADR 0957).
//!
//! A checkpoint writes what a socket is (its type, where it is in its
//! life, its options and names) and what its queues hold: a connected
//! stream socket's the pipe it reads, which its peer writes, a listening
//! socket's the pipes of the connections waiting for `accept`, a datagram
//! socket's its inbox. Pipes and inboxes are named by token, so that a
//! restore pairs the two ends of a connection again. The bytes go to the
//! data file in the order the record lists them, and the files in flight
//! in them to the caller, which writes their tokens.
//!
//! A restore runs on a socket the keeper made by ordinary calls (a pair, a
//! bound and listening socket, a connection to it) that nothing has read
//! or written: it gives it its names, options and the peers it had, and
//! puts back what its queues held, with their files in flight, through
//! the rule for sockets on their way. A socket keeps the name the keeper
//! bound it to, and only a connected stream socket, whose name reaches no
//! other socket, takes one it was not bound to.

use alloc::vec::Vec;
use core::sync::atomic::Ordering;

use radix_abi::Status;
use radix_abi::checkpoint::CheckpointRefusal;
use radix_abi::errors::Kernel;
use radix_abi::network::SocketType;
use radix_cap::Rights;
use radix_checkpoint::Writer;
use radix_checkpoint::file::{
    DatagramState, FileRecord, Message, NO_ID, Peer as PeerRecord, Phase as RecordPhase,
    SocketState, Stream, TimeLimits, Waiting, may_take_name,
};
use radix_checkpoint::tags::file as tag;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_vfs::KArc;
use radix_vfs::owners::UNMAPPED;

use super::{Name, Peer, Phase, Socket, flight};
use crate::fs::FileRef;
use crate::fs::pipe::{Files, Pipe, Riding};
use crate::user::checkpoint::token::{self, Named};
use crate::user::credentials::Credentials;
use crate::user::names::Identity;

/// A file in flight in one of a socket's queues.
pub struct Flown {
    /// The queue: 0 the socket's own, N the Nth connection waiting at a
    /// listening socket.
    pub queue: u64,
    /// The byte, record or datagram it rides on, counted from the
    /// queue's first.
    pub place: u64,
    /// The file, and the rights it was sent with.
    pub file: FileRef,
    pub rights: Rights,
}

/// What a restore makes of a peer's record ([`restore`]): the peer, with
/// the machine number of its process, or the refusal of a peer the caller
/// may not name.
pub type PeerOf<'a> = dyn Fn(PeerRecord) -> Result<Peer, Status> + 'a;

/// What a socket's description writes into, beside its record.
pub struct Describing<'a, 'b> {
    /// The record.
    pub writer: &'a mut Writer<'b>,
    /// The bytes its queues hold, in the order the record lists them.
    pub data: &'a mut Vec<u8, Kmalloc>,
    /// The files in flight in them.
    pub flights: &'a mut Vec<Flown, Kmalloc>,
    /// The number a machine number has in the container's number space,
    /// 0 for one outside it.
    pub local: &'a dyn Fn(u64) -> u32,
    /// The credentials of a process of the container, whose user map
    /// numbers a peer's ids in the record ([`Peer::ids_seen_by`]).
    pub member: &'a Credentials,
}

// A peer's id the container's map has none for is the record's NO_ID.
const _: () = assert!(NO_ID == UNMAPPED);

/// An empty vector with room for `count`.
fn room<T>(count: usize) -> Result<Vec<T, Kmalloc>, Status> {
    let mut made = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    made.try_reserve_exact(count).map_err(|_| Kernel::NoMemory.status(0))?;
    Ok(made)
}

/// Adds `bytes` to `data`.
fn append(data: &mut Vec<u8, Kmalloc>, bytes: &[u8]) -> Result<(), Status> {
    data.try_reserve(bytes.len()).map_err(|_| Kernel::NoMemory.status(0))?;
    for &byte in bytes {
        // Room was reserved above.
        let _ = data.push_within_capacity(byte);
    }
    Ok(())
}

/// Adds the files riding in queue `queue` to `flights`.
fn fly(
    flights: &mut Vec<Flown, Kmalloc>,
    queue: u64,
    riding: Vec<Riding, Kmalloc>,
) -> Result<(), Status> {
    flights.try_reserve(riding.len()).map_err(|_| Kernel::NoMemory.status(0))?;
    for Riding { place, file, rights } in riding {
        // Room was reserved above.
        let _ = flights.push_within_capacity(Flown { queue, place, file, rights });
    }
    Ok(())
}

/// What `pipe` holds: its bytes, its records' lengths and the files riding
/// on them.
type Held = (Vec<u8, Kmalloc>, Vec<u64, Kmalloc>, Vec<Riding, Kmalloc>);

/// Copies what `pipe` holds, with room made first.
fn snapshot(pipe: &Pipe) -> Result<Held, Status> {
    let records = if pipe.keeps_records() { crate::fs::pipe::RECORDS_MAX } else { 0 };
    let (mut bytes, mut lengths, mut riding) =
        (room(pipe.size())?, room(records)?, room(pipe.riding())?);
    pipe.snapshot(&mut bytes, &mut lengths, &mut riding)?;
    Ok((bytes, lengths, riding))
}

/// The token of `pipe`.
fn pipe_token(pipe: &Pipe) -> u64 {
    token::token(Named::Pipe, pipe.id())
}

impl Socket {
    /// Its type, as radix-network(2) names it.
    fn kind(&self) -> SocketType {
        if self.is_datagram() {
            SocketType::Datagram
        } else if self.records {
            SocketType::SequencedPacket
        } else {
            SocketType::Stream
        }
    }
}

/// Writes `socket`'s part of its file record, its queues' bytes and files
/// in flight to `into`; the refusal of a socket the record cannot carry:
/// a sequenced packet socket's connections waiting with records, whose
/// bounds no entry keeps.
pub fn describe(
    socket: &Socket,
    into: &mut Describing<'_, '_>,
) -> Result<CheckpointRefusal, Status> {
    let (phase, name) = {
        let state = socket.state.lock();
        (state.phase, state.name)
    };
    let (local, member) = (into.local, into.member);
    let peer_record = |peer: Peer| PeerRecord {
        number: local(peer.process),
        user: peer.user,
        group: peer.group,
        real: peer.ids_seen_by(member, peer.ids.real),
        effective: peer.ids_seen_by(member, peer.ids.effective),
    };
    let mut state = SocketState {
        kind: socket.kind().raw(),
        phase: RecordPhase::Fresh,
        pass_credentials: socket.passes_credentials(),
        shut_read: false,
        shut_write: false,
        backlog: 0,
    };
    let limits = TimeLimits {
        receive_ns: socket.receive_timeout_ns.load(Ordering::Relaxed),
        send_ns: socket.send_timeout_ns.load(Ordering::Relaxed),
    };
    limits.write(into.writer);
    if !name.bytes().is_empty() {
        into.writer.bytes(tag::NAME, name.bytes());
    }
    if let Some(datagram) = &socket.datagram {
        let inbox = datagram.inbox_ref();
        state.shut_read = inbox.is_shut_for_reading();
        state.shut_write = datagram.is_shut_for_writing();
        state.write(into.writer);
        let address = |inbox: &KArc<super::Inbox>| KArc::as_ptr(inbox).addr();
        let peer = datagram.peer_inbox();
        let queues = DatagramState {
            inbox: token::of_address(Named::Inbox, address(inbox)),
            peer: peer.as_ref().map_or(0, |peer| token::of_address(Named::Inbox, address(peer))),
            shut_read: state.shut_read,
            shut_write: state.shut_write,
        };
        queues.write(into.writer);
        if let Ok(peer_name) = datagram.peer_name()
            && !peer_name.bytes().is_empty()
        {
            into.writer.bytes(tag::PEER_NAME, peer_name.bytes());
        }
        let maker = datagram.pair_maker();
        if maker != Peer::NONE {
            peer_record(maker).write(into.writer);
        }
        let (count, bytes, files) = inbox.held();
        let (mut waiting, mut kept, mut riding) = (room(count)?, room(bytes)?, room(files)?);
        inbox.snapshot(&mut waiting, &mut kept, &mut riding)?;
        for one in &waiting {
            // Credentials of a process outside the container's numbers.
            if one.sender.process != 0 && local(one.sender.process) == 0 {
                return Ok(CheckpointRefusal::ForeignCredentials);
            }
            let sender = peer_record(one.sender);
            let length = one.length as u64;
            Message { length, sender, from: one.from.bytes() }.write(into.writer);
        }
        append(into.data, &kept)?;
        fly(into.flights, 0, riding)?;
        return Ok(CheckpointRefusal::None);
    }
    match phase {
        Phase::Connected => {
            let end = socket.end.get().ok_or(Kernel::Busy.status(0))?;
            state.phase = RecordPhase::Connected;
            state.shut_read = end.shut_read.load(Ordering::Acquire);
            state.shut_write = end.shut_write.load(Ordering::Acquire);
            state.write(into.writer);
            let (peer_name, peer) = *end.peer.lock();
            if !peer_name.bytes().is_empty() {
                into.writer.bytes(tag::PEER_NAME, peer_name.bytes());
            }
            peer_record(peer).write(into.writer);
            let (bytes, lengths, riding) = snapshot(&end.rx)?;
            let stream = Stream {
                rx: pipe_token(&end.rx),
                tx: pipe_token(&end.tx),
                rx_size: end.rx.size() as u64,
                tx_size: end.tx.size() as u64,
                bytes: bytes.len() as u64,
            };
            stream.write(into.writer);
            // The other end neither writes what this end reads nor reads
            // what it writes once it is closed or shut both ways, which
            // this end cannot tell apart: either way it reads what is
            // left, then the end, and its writes fail.
            if end.rx.writers() == 0 && end.tx.readers() == 0 {
                Stream::write_peer_closed(into.writer);
            }
            if end.rx.keeps_records() {
                into.writer.word_iter(tag::RECORDS, lengths.len(), lengths.iter().copied());
            }
            append(into.data, &bytes)?;
            fly(into.flights, 0, riding)?;
        }
        Phase::Listening => {
            let listener = socket.listener.get().ok_or(Kernel::Busy.status(0))?;
            state.phase = RecordPhase::Listening;
            state.backlog = listener.backlog.load(Ordering::Acquire) as u64;
            state.write(into.writer);
            peer_record(listener.process.lock().0).write(into.writer);
            // The pipes and peers of the connections waiting, held, with
            // room made first.
            let mut ends = room(listener.waiting.load(Ordering::Acquire))?;
            {
                let queue = listener.queue.lock();
                if queue.len() > ends.capacity() {
                    return Err(Kernel::Busy.status(0));
                }
                for end in queue.iter() {
                    // Room was looked for above.
                    let (name, peer) = *end.peer.lock();
                    let _ = ends.push_within_capacity((end.rx.clone(), end.tx.clone(), name, peer));
                }
            }
            for (at, (rx, tx, name, peer)) in ends.iter().enumerate() {
                let (bytes, lengths, riding) = snapshot(rx)?;
                if !lengths.is_empty() {
                    return Ok(CheckpointRefusal::FileKind);
                }
                let waiting = Waiting {
                    rx: pipe_token(rx),
                    tx: pipe_token(tx),
                    bytes: bytes.len() as u64,
                    peer: peer_record(*peer),
                    name: name.bytes(),
                };
                waiting.write(into.writer);
                append(into.data, &bytes)?;
                fly(into.flights, at as u64 + 1, riding)?;
            }
        }
        Phase::Fresh | Phase::Busy | Phase::Accepting => state.write(into.writer),
    }
    Ok(CheckpointRefusal::None)
}

/// The files in flight in `socket`'s queues, in the order [`describe`]
/// gives them.
pub fn flights(socket: &Socket) -> Result<Vec<Flown, Kmalloc>, Status> {
    let mut flights = room(0)?;
    let mut data = room(0)?;
    let mut buffer = room(radix_checkpoint::MAX)?;
    for _ in 0..radix_checkpoint::MAX {
        // Room was reserved above.
        let _ = buffer.push_within_capacity(0u8);
    }
    let mut writer = Writer::new(&mut buffer, radix_abi::checkpoint::RecordKind::File);
    // The record is not kept, so its numbers may be anyone's.
    let local = |_| 0;
    let member = Credentials { identity: Identity::ROOT, inside: None };
    let mut into = Describing {
        writer: &mut writer,
        data: &mut data,
        flights: &mut flights,
        local: &local,
        member: &member,
    };
    describe(socket, &mut into)?;
    Ok(flights)
}

/// Puts `bytes` back in `pipe`, a pipe with no name and empty, as a
/// restore of one of its ends does.
pub fn fill_plain(pipe: &Pipe, bytes: &[u8]) -> Result<(), Status> {
    flight::fill(pipe, bytes, None, &mut core::iter::empty())
}

/// The bytes of a queue, taken from the front of what is left.
fn take<'a>(data: &mut &'a [u8], len: u64) -> Result<&'a [u8], Status> {
    let len = usize::try_from(len).map_err(|_| Kernel::InvalidArgument.status(0))?;
    if len > data.len() {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let (taken, rest) = data.split_at(len);
    *data = rest;
    Ok(taken)
}

/// The files in flight in queue `queue`, by place, taken out of `files`.
fn riding_in(
    files: &mut Vec<(u64, u64, Files), Kmalloc>,
    queue: u64,
) -> Result<Vec<(u64, Files), Kmalloc>, Status> {
    let mut taken = room(files.iter().filter(|(of, ..)| *of == queue).count())?;
    let mut at = 0;
    while at < files.len() {
        if files[at].0 == queue {
            let (_, place, sent) = files.remove(at);
            // Room was made for each.
            let _ = taken.push_within_capacity((place, sent));
        } else {
            at += 1;
        }
    }
    Ok(taken)
}

/// Gives `socket`, which nothing has read or written, what its record
/// says: its options, names and peers, and what its queues held, from
/// `data`, with the files in flight in them, by queue and place, from
/// `files`; `peer_of` makes each peer of the record one of the
/// container's, or refuses it. wrong_kind for a socket of another type or
/// in another place in its life than its record's, busy for one that has
/// sent, received or accepted, or whose queue has been written, or holds
/// something already. not_permitted for a name the socket is not bound
/// to, unless it is a connected stream socket ([`may_take_name`]): the
/// server a socket connects to shows its name as the peer's, and a
/// datagram's receiver as the sender's, to which a reply goes. A datagram
/// from a process outside the container's numbers was refused as the
/// socket was described.
pub fn restore(
    socket: &Socket,
    record: &FileRecord<'_>,
    mut data: &[u8],
    files: &mut Vec<(u64, u64, Files), Kmalloc>,
    peer_of: &PeerOf<'_>,
) -> Result<(), Status> {
    let wrong = Kernel::WrongKind.status(0);
    let invalid = Kernel::InvalidArgument.status(0);
    let state = record.socket.ok_or(Kernel::InvalidArgument.status(tag::SOCKET))?;
    if state.kind != socket.kind().raw() {
        return Err(wrong);
    }
    if socket.touched() {
        return Err(Kernel::Busy.status(0));
    }
    let name_of = |bytes: &[u8]| Name::of(bytes).ok_or(invalid);
    let name = name_of(record.name)?;
    {
        let mut held = socket.state.lock();
        let bound = held.binding.is_some().then_some(held.name.bytes());
        if !may_take_name(record.name, bound, held.phase == Phase::Connected) {
            return Err(Kernel::NotPermitted.status(tag::NAME));
        }
        if !record.name.is_empty() {
            held.name = name;
        }
    }
    socket.pass_credentials.store(state.pass_credentials, Ordering::Release);
    socket.receive_timeout_ns.store(record.time_limits.receive_ns, Ordering::Relaxed);
    socket.send_timeout_ns.store(record.time_limits.send_ns, Ordering::Relaxed);
    if let Some(datagram) = &socket.datagram {
        let inbox = datagram.inbox_ref();
        if inbox.held().0 != 0 {
            return Err(Kernel::Busy.status(0));
        }
        let mut riding = riding_in(files, 0)?.into_iter().peekable();
        for (place, message) in record.messages().enumerate() {
            let bytes = take(&mut data, message.length)?;
            let sent = riding.next_if(|(at, _)| *at == place as u64).map(|(_, files)| files);
            let from = name_of(message.from)?;
            inbox.put_restored(bytes, sent, from, peer_of(message.sender)?)?;
        }
        if riding.next().is_some() {
            return Err(invalid);
        }
        datagram.shutdown(state.shut_read, state.shut_write);
        return Ok(());
    }
    match state.phase {
        RecordPhase::Connected => {
            let end = socket.end.get().ok_or(wrong)?;
            let stream = record.stream.ok_or(Kernel::InvalidArgument.status(tag::STREAM))?;
            if end.rx.touched() || end.rx.len() != 0 || end.rx.riding() != 0 {
                return Err(Kernel::Busy.status(0));
            }
            let peer_name = name_of(record.peer_name)?;
            let peer = record.peer.map_or(Ok(Peer::NONE), peer_of)?;
            *end.peer.lock() = (peer_name, peer);
            end.rx.resize(stream.rx_size)?;
            let bytes = take(&mut data, stream.bytes)?;
            let lengths: Option<Vec<u64, Kmalloc>> = match record.records() {
                Some(lengths) => {
                    let mut kept = room(crate::fs::pipe::RECORDS_MAX)?;
                    for length in lengths {
                        kept.push_within_capacity(length).map_err(|_| invalid)?;
                    }
                    Some(kept)
                }
                None => None,
            };
            flight::fill(
                &end.rx,
                bytes,
                lengths.as_deref(),
                &mut riding_in(files, 0)?.into_iter(),
            )?;
            end.shutdown(state.shut_read, state.shut_write);
        }
        RecordPhase::Listening => {
            let listener = socket.listener.get().ok_or(wrong)?;
            let process = record.peer.map(peer_of).transpose()?;
            let count = record.waiting().count();
            let mut peers = room(count)?;
            for waiting in record.waiting() {
                // Room was made for each.
                let _ = peers.push_within_capacity(peer_of(waiting.peer)?);
            }
            if let Some(process) = process {
                listener.process.lock().0 = process;
            }
            let mut pipes = room(count)?;
            {
                let queue = listener.queue.lock();
                if queue.len() != count {
                    return Err(invalid);
                }
                for ((end, waiting), peer) in queue.iter().zip(record.waiting()).zip(&peers) {
                    let name = Name::of(waiting.name).unwrap_or(Name::NONE);
                    *end.peer.lock() = (name, *peer);
                    // Room was made for each.
                    let _ = pipes.push_within_capacity(end.rx.clone());
                }
            }
            for (at, (rx, waiting)) in pipes.iter().zip(record.waiting()).enumerate() {
                let bytes = take(&mut data, waiting.bytes)?;
                if rx.touched() || rx.len() != 0 {
                    return Err(Kernel::Busy.status(0));
                }
                flight::fill(rx, bytes, None, &mut riding_in(files, at as u64 + 1)?.into_iter())?;
            }
        }
        RecordPhase::Fresh => {}
    }
    // Files on a queue no record listed.
    if !files.is_empty() {
        return Err(invalid);
    }
    Ok(())
}
