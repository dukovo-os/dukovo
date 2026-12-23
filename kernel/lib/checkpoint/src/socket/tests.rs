// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Socket records: each kind reads back as written, and a record with a
//! value or a field a restore refuses is refused, naming the field.

extern crate std;

use std::vec::Vec;

use radix_abi::checkpoint::RecordKind;

use super::{
    Address, BUFFER_MAX, Connection, Endpoint, Options, SocketKind, SocketRecord, TcpState,
    write_socket,
};
use crate::file::{FileKind, FileRecord, Status};
use crate::tags::{file as file_tag, socket as tag};
use crate::{MAX, RecordError, Writer, header};

/// A socket record of `write`'s fields.
fn record(write: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    let mut buf = std::vec![0u8; 4096];
    let mut writer = Writer::new(&mut buf, RecordKind::Socket);
    write(&mut writer);
    let len = writer.finish().unwrap();
    buf.truncate(len);
    buf
}

/// What reading a socket record of `write`'s fields fails with.
fn refusal(write: impl FnOnce(&mut Writer<'_>)) -> Option<RecordError> {
    SocketRecord::read(&record(write)).err()
}

fn v4(octets: [u8; 4], port: u16) -> Endpoint {
    Endpoint { address: Some(Address::V4(octets)), port }
}

fn v6(last: u8, port: u16) -> Endpoint {
    let mut octets = [0u8; 16];
    octets[0] = 0xfd;
    octets[15] = last;
    Endpoint { address: Some(Address::V6(octets)), port }
}

/// A connection in the middle of a transfer, with timestamps.
fn connection() -> Connection {
    Connection {
        state: TcpState::Established,
        local: v4([10, 88, 0, 2], 8080),
        remote: v4([10, 88, 0, 3], 41_000),
        send_unacknowledged: 0xffff_fff0,
        send_next: 0x0000_0010,
        receive_first: 77,
        ack_sent: Some(77),
        window_sent: 512,
        window_shift: 7,
        remote_window_scale: Some(7),
        remote_window: 1 << 20,
        remote_has_sack: true,
        remote_mss: 1460,
        timestamp: Some(123_456),
        remote_timestamp: 654_321,
        receive_len: 7,
        send_len: 40,
    }
}

fn options() -> Options {
    Options {
        reuse_address: true,
        reuse_port: false,
        keep_alive: true,
        keep_idle_secs: 60,
        keep_interval_secs: 10,
        keep_count: 5,
        no_delay: true,
        quick_ack: false,
        broadcast: false,
        time_to_live: 64,
        receive_timeout_ns: 5_000_000_000,
        send_timeout_ns: 0,
        device: 0,
        v6_only: false,
        multicast_interface: 0,
        multicast_hops: 1,
        multicast_loop: true,
        packet_info: false,
        receive_errors: false,
        type_of_service: 0x10,
        linger: 0,
        out_of_band_inline: false,
    }
}

#[test]
fn a_connections_record_reads_back_whole() {
    let bytes = record(|writer| {
        write_socket(writer, SocketKind::Connection, false, false, true);
        options().write(writer);
        connection().write(writer, tag::CONNECTION);
    });
    let read = SocketRecord::read(&bytes).unwrap();
    assert_eq!(read.kind, SocketKind::Connection);
    assert!(!read.v6 && !read.shut_read && read.shut_write);
    assert_eq!(read.options, Some(options()));
    assert_eq!(read.connection, Some(connection()));
    assert!(!read.own_port);
    assert_eq!(read.data_len(), 47);
}

#[test]
fn a_connection_that_connected_reads_back_holding_its_own_port() {
    let record_of = |own: u64| {
        record(|writer| {
            write_socket(writer, SocketKind::Connection, false, false, false);
            connection().write(writer, tag::CONNECTION);
            writer.u64(tag::OWN_PORT, own);
        })
    };
    assert!(SocketRecord::read(&record_of(1)).unwrap().own_port);
    assert!(!SocketRecord::read(&record_of(0)).unwrap().own_port);
    assert_eq!(SocketRecord::read(&record_of(2)).err(), Some(RecordError::Invalid(tag::OWN_PORT)));
}

#[test]
fn a_listening_sockets_record_reads_back_with_the_connections_that_wait() {
    let second = Connection {
        remote: v6(9, 50_000),
        local: v6(2, 443),
        timestamp: None,
        ack_sent: None,
        remote_window_scale: None,
        receive_len: 3,
        send_len: 0,
        state: TcpState::CloseWait,
        ..connection()
    };
    let bytes = record(|writer| {
        write_socket(writer, SocketKind::Listener, true, false, false);
        Endpoint { address: None, port: 443 }.write(writer, tag::LOCAL);
        writer.u32(tag::BACKLOG, 128);
        connection().write(writer, tag::WAITING);
        second.write(writer, tag::WAITING);
    });
    let read = SocketRecord::read(&bytes).unwrap();
    assert_eq!(read.kind, SocketKind::Listener);
    assert_eq!(read.local, Some(Endpoint { address: None, port: 443 }));
    assert_eq!(read.backlog, 128);
    assert_eq!(read.options, None);
    assert_eq!(read.waiting_count, 2);
    let waiting: Vec<Connection> = read.waiting().collect();
    assert_eq!(waiting, [connection(), second]);
    assert_eq!(read.data_len(), 47 + 3);
}

#[test]
fn a_datagram_sockets_record_reads_back_with_its_ends() {
    let bytes = record(|writer| {
        write_socket(writer, SocketKind::Datagram, true, true, false);
        v6(2, 53).write(writer, tag::LOCAL);
        v4([8, 8, 8, 8], 53).write(writer, tag::PEER);
    });
    let read = SocketRecord::read(&bytes).unwrap();
    assert_eq!(read.kind, SocketKind::Datagram);
    assert_eq!(read.local, Some(v6(2, 53)));
    assert_eq!(read.peer, Some(v4([8, 8, 8, 8], 53)));
    assert_eq!(read.data_len(), 0);
}

#[test]
fn a_socket_record_needs_what_its_kind_needs() {
    assert_eq!(refusal(|_| {}), Some(RecordError::Missing(tag::SOCKET)));
    let connection_alone = refusal(|writer| {
        write_socket(writer, SocketKind::Connection, false, false, false);
    });
    assert_eq!(connection_alone, Some(RecordError::Missing(tag::CONNECTION)));
    let listener_unbound = refusal(|writer| {
        write_socket(writer, SocketKind::Listener, false, false, false);
        writer.u32(tag::BACKLOG, 4);
    });
    assert_eq!(listener_unbound, Some(RecordError::Missing(tag::LOCAL)));
    let no_backlog = refusal(|writer| {
        write_socket(writer, SocketKind::Listener, false, false, false);
        v4([0, 0, 0, 0], 80).write(writer, tag::LOCAL);
    });
    assert_eq!(no_backlog, Some(RecordError::Missing(tag::BACKLOG)));
}

#[test]
fn a_socket_record_with_a_field_its_kind_has_not_is_refused() {
    let waiting_at_a_connection = refusal(|writer| {
        write_socket(writer, SocketKind::Connection, false, false, false);
        connection().write(writer, tag::CONNECTION);
        connection().write(writer, tag::WAITING);
    });
    assert_eq!(waiting_at_a_connection, Some(RecordError::Invalid(tag::WAITING)));
    let connected_datagrams = refusal(|writer| {
        write_socket(writer, SocketKind::Datagram, false, false, false);
        connection().write(writer, tag::CONNECTION);
    });
    assert_eq!(connected_datagrams, Some(RecordError::Invalid(tag::CONNECTION)));
    let ipv6_on_ipv4 = refusal(|writer| {
        write_socket(writer, SocketKind::Datagram, false, false, false);
        v6(1, 53).write(writer, tag::LOCAL);
    });
    assert_eq!(ipv6_on_ipv4, Some(RecordError::Invalid(tag::LOCAL)));
    let listener_owning_a_port = refusal(|writer| {
        write_socket(writer, SocketKind::Listener, false, false, false);
        v4([0, 0, 0, 0], 80).write(writer, tag::LOCAL);
        writer.u32(tag::BACKLOG, 4);
        writer.u64(tag::OWN_PORT, 0);
    });
    assert_eq!(listener_owning_a_port, Some(RecordError::Invalid(tag::OWN_PORT)));
    let datagrams_owning_a_port = refusal(|writer| {
        write_socket(writer, SocketKind::Datagram, false, false, false);
        writer.u64(tag::OWN_PORT, 1);
    });
    assert_eq!(datagrams_owning_a_port, Some(RecordError::Invalid(tag::OWN_PORT)));
}

#[test]
fn a_connection_a_restore_cannot_make_is_refused() {
    let refused = |changed: Connection| {
        refusal(|writer| {
            write_socket(writer, SocketKind::Connection, false, false, false);
            changed.write(writer, tag::CONNECTION);
        })
    };
    let invalid = Some(RecordError::Invalid(tag::CONNECTION));
    let mixed = Connection { remote: v6(3, 41_000), ..connection() };
    assert_eq!(refused(mixed), invalid);
    let any = Connection { local: Endpoint { address: None, port: 8080 }, ..connection() };
    assert_eq!(refused(any), invalid);
    let no_port = Connection { remote: v4([10, 88, 0, 3], 0), ..connection() };
    assert_eq!(refused(no_port), invalid);
    let wide = Connection { window_shift: 15, ..connection() };
    assert_eq!(refused(wide), invalid);
    let no_mss = Connection { remote_mss: 0, ..connection() };
    assert_eq!(refused(no_mss), invalid);
    // Buffers hold no more than a socket's grow to.
    let full = Connection { receive_len: BUFFER_MAX, send_len: BUFFER_MAX, ..connection() };
    assert_eq!(refused(full), None);
    for over in [BUFFER_MAX + 1, u32::MAX] {
        assert_eq!(refused(Connection { receive_len: over, ..connection() }), invalid);
        assert_eq!(refused(Connection { send_len: over, ..connection() }), invalid);
        let waits = refusal(|writer| {
            listener(writer, 0);
            Connection { receive_len: over, ..connection() }.write(writer, tag::WAITING);
        });
        assert_eq!(waits, Some(RecordError::Invalid(tag::WAITING)));
    }

    // Words a writer never writes: a state not carried, a number past 32
    // bits, a flag that is neither yes nor no.
    let raw = |at: usize, word: u64| {
        refusal(|writer| {
            write_socket(writer, SocketKind::Connection, false, false, false);
            let mut words = [0u64; super::CONNECTION_WORDS];
            let mut bytes = record(|inner| connection().write(inner, tag::CONNECTION));
            let value = &mut bytes[crate::HEADER + crate::ENTRY..];
            for (word, chunk) in words.iter_mut().zip(value.as_chunks_mut::<8>().0) {
                *word = u64::from_le_bytes(*chunk);
            }
            words[at] = word;
            writer.words(tag::CONNECTION, &words);
        })
    };
    // TIME-WAIT, Linux's 6, is not carried.
    assert_eq!(raw(0, 6), invalid);
    assert_eq!(raw(9, 1 << 32), invalid);
    assert_eq!(raw(18, 2), invalid);
    // An acknowledgement number with no acknowledgement sent.
    assert_eq!(raw(12, 0), invalid);
}

#[test]
fn options_a_socket_cannot_take_are_refused() {
    let refused = |changed: Options| {
        refusal(|writer| {
            write_socket(writer, SocketKind::Datagram, false, false, false);
            changed.write(writer);
        })
    };
    let invalid = Some(RecordError::Invalid(tag::OPTIONS));
    assert_eq!(refused(Options { keep_idle_secs: 0, ..options() }), invalid);
    assert_eq!(refused(Options { keep_count: 128, ..options() }), invalid);
    assert_eq!(refused(Options { time_to_live: 0, ..options() }), invalid);
    assert_eq!(refused(options()), None);
}

/// A network socket's file record, with a path of `filler` bytes to make
/// it longer, then the socket record of `socket`'s fields in what is left
/// of one record's room, as radix-process(2)'s `describe` writes the two:
/// both, and the file record's length.
fn pair(
    filler: usize,
    socket: impl FnOnce(&mut Writer<'_>),
) -> Result<(Vec<u8>, usize), RecordError> {
    let mut buf = std::vec![0u8; MAX];
    let mut writer = Writer::new(&mut buf, RecordKind::File);
    writer.u64(file_tag::TOKEN, 7);
    writer.u64(file_tag::KIND, FileKind::Inet.raw());
    Status { flags: 0, rights: 0x0f }.write(&mut writer);
    if filler > 0 {
        let mut path = std::vec![b'x'; filler];
        path[0] = b'/';
        writer.bytes(file_tag::PATH, &path);
    }
    let file_len = writer.finish()?;
    let mut writer = Writer::new(&mut buf[file_len..], RecordKind::Socket);
    socket(&mut writer);
    let socket_len = writer.finish()?;
    buf.truncate(file_len + socket_len);
    Ok((buf, file_len))
}

/// A listening socket's fields with `count` connections waiting.
fn listener(writer: &mut Writer<'_>, count: usize) {
    write_socket(writer, SocketKind::Listener, false, false, false);
    v4([10, 88, 0, 2], 8080).write(writer, tag::LOCAL);
    writer.u32(tag::BACKLOG, 128);
    for _ in 0..count {
        connection().write(writer, tag::WAITING);
    }
}

#[test]
fn a_socket_record_follows_its_file_record_and_each_reads_on_its_own() {
    let (bytes, file_len) = pair(0, |writer| {
        write_socket(writer, SocketKind::Connection, false, false, false);
        connection().write(writer, tag::CONNECTION);
    })
    .unwrap();
    assert_eq!(header(&bytes), Ok((RecordKind::File, file_len)));
    let file = FileRecord::read(&bytes).unwrap();
    assert_eq!(file.kind, FileKind::Inet);
    // The connection's bytes are all the data the two have.
    assert_eq!(file.data_size(), 0);
    assert_eq!(SocketRecord::read(&bytes).err(), Some(RecordError::Kind));
    let socket_bytes = &bytes[file_len..];
    assert_eq!(header(socket_bytes), Ok((RecordKind::Socket, socket_bytes.len())));
    let socket = SocketRecord::read(socket_bytes).unwrap();
    assert_eq!(socket.connection, Some(connection()));
    assert_eq!(socket.data_len(), 47);
}

#[test]
fn a_socket_record_has_only_the_room_its_file_record_leaves() {
    let mut buf = std::vec![0u8; MAX];
    let mut writer = Writer::new(&mut buf, RecordKind::Socket);
    listener(&mut writer, 300);
    let alone = writer.finish().unwrap();
    let (bytes, file_len) = pair(0, |writer| listener(writer, 300)).unwrap();
    assert_eq!(bytes.len(), file_len + alone);
    assert_eq!(SocketRecord::read(&bytes[file_len..]).unwrap().waiting_count, 300);
    // A file record longer than MAX less the socket record's size.
    let long = pair(MAX - alone, |writer| listener(writer, 300));
    assert_eq!(long.err(), Some(RecordError::Full));
}
