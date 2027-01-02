// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! File records: each field written and read back, and the values a
//! restore refuses.

extern crate std;

use std::vec::Vec;

use radix_abi::checkpoint::RecordKind;
use radix_abi::process::ClockKind;
use radix_abi::terminal::Termios;

use super::*;
use crate::tags::file as tag;

/// A record of `kind` with token 7, and what `more` writes.
fn record(kind: FileKind, more: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    let mut buf = std::vec![0u8; crate::MAX];
    let mut writer = Writer::new(&mut buf, RecordKind::File);
    writer.u64(tag::TOKEN, 7);
    writer.u64(tag::KIND, kind.raw());
    more(&mut writer);
    let len = writer.finish().unwrap();
    buf.truncate(len);
    buf
}

#[test]
fn kinds_number_from_one_and_back() {
    for (at, kind) in FileKind::ALL.iter().enumerate() {
        assert_eq!(kind.raw(), at as u64 + 1);
        assert_eq!(FileKind::from_raw(kind.raw()), Some(*kind));
    }
    assert_eq!(FileKind::from_raw(0), None);
    assert_eq!(FileKind::from_raw(FileKind::ALL.len() as u64 + 1), None);
}

#[test]
fn a_regular_file_reads_back() {
    let bytes = record(FileKind::File, |writer| {
        Status { flags: 2, rights: 0x13 }.write(writer);
        writer.u64(tag::OFFSET, 4096);
        writer.bytes(tag::PATH, b"/etc/passwd");
        NodeState { kind: 1, size: 9000, links: 1, number: 42 }.write(writer);
        Owner { kind: 1, number: 12 }.write(writer);
        Lock { process: 0, whole: true, exclusive: true, start: 0, end: u64::MAX }.write(writer);
        Lock { process: 12, whole: false, exclusive: false, start: 10, end: 19 }.write(writer);
    });
    let file = FileRecord::read(&bytes).unwrap();
    assert_eq!((file.token, file.kind), (7, FileKind::File));
    assert_eq!(file.status, Status { flags: 2, rights: 0x13 });
    assert_eq!(file.offset, 4096);
    assert_eq!(file.path, Some(&b"/etc/passwd"[..]));
    assert_eq!(file.node.unwrap().number, 42);
    assert_eq!(file.owner, Some(Owner { kind: 1, number: 12 }));
    let locks: Vec<_> = file.locks().collect();
    assert_eq!(locks.len(), 2);
    assert!(locks[0].whole && locks[0].exclusive);
    assert_eq!((locks[1].process, locks[1].start, locks[1].end), (12, 10, 19));
    assert_eq!(file.data_size(), 0);
}

#[test]
fn a_record_needs_its_token_and_kind() {
    let mut buf = [0u8; 64];
    let mut writer = Writer::new(&mut buf, RecordKind::File);
    writer.u64(tag::KIND, FileKind::Pipe.raw());
    let len = writer.finish().unwrap();
    assert_eq!(FileRecord::read(&buf[..len]).unwrap_err(), RecordError::Missing(tag::TOKEN));
    let mut writer = Writer::new(&mut buf, RecordKind::File);
    writer.u64(tag::TOKEN, 1);
    let len = writer.finish().unwrap();
    assert_eq!(FileRecord::read(&buf[..len]).unwrap_err(), RecordError::Missing(tag::KIND));
    let bytes = record(FileKind::File, |writer| writer.u64(tag::KIND, 99));
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Twice(tag::KIND));
    let mut writer = Writer::new(&mut buf, RecordKind::File);
    writer.u64(tag::TOKEN, 1);
    writer.u64(tag::KIND, 99);
    let len = writer.finish().unwrap();
    assert_eq!(FileRecord::read(&buf[..len]).unwrap_err(), RecordError::Invalid(tag::KIND));
}

#[test]
fn a_path_is_whole() {
    let bytes = record(FileKind::File, |writer| writer.bytes(tag::PATH, b"etc/passwd"));
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::PATH));
}

#[test]
fn a_pipe_counts_its_bytes() {
    let end = PipeEnd { token: 9, way: Way::Writes, size: 65536, bytes: 300 };
    let bytes = record(FileKind::Pipe, |writer| end.write(writer));
    let file = FileRecord::read(&bytes).unwrap();
    assert_eq!(file.pipe, Some(end));
    assert_eq!(file.data_size(), 300);
    // A pipe holds no more than its size.
    let over = PipeEnd { bytes: 65537, ..end };
    let bytes = record(FileKind::Pipe, |writer| over.write(writer));
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::PIPE));
    let bytes = record(FileKind::Pipe, |writer| writer.words(tag::PIPE, &[9, 3, 10, 0]));
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::PIPE));
}

#[test]
fn a_listening_socket_keeps_its_waiting_connections_and_flights() {
    let state = SocketState {
        kind: 1,
        phase: Phase::Listening,
        pass_credentials: true,
        shut_read: false,
        shut_write: false,
        backlog: 128,
    };
    let peer = Peer { number: 3, user: 1000, group: 100, real: (33, 0), effective: (0, 0) };
    let bytes = record(FileKind::UnixSocket, |writer| {
        state.write(writer);
        writer.bytes(tag::NAME, b"/run/app.sock");
        Waiting { rx: 11, tx: 12, bytes: 5, peer, name: b"" }.write(writer);
        Waiting { rx: 13, tx: 14, bytes: 0, peer, name: b"/run/client" }.write(writer);
        Flight::write(writer, (1, 2), 2, [(21, 0x3), (22, 0x1)].into_iter());
    });
    let file = FileRecord::read(&bytes).unwrap();
    assert_eq!(file.socket, Some(state));
    assert_eq!(file.name, b"/run/app.sock");
    let waiting: Vec<_> = file.waiting().collect();
    assert_eq!(waiting.len(), 2);
    assert_eq!((waiting[0].rx, waiting[0].tx, waiting[0].bytes), (11, 12, 5));
    assert_eq!(waiting[0].peer, peer);
    assert_eq!(waiting[1].name, b"/run/client");
    let flights: Vec<_> = file.flights().collect();
    assert_eq!(flights.len(), 1);
    assert_eq!((flights[0].queue, flights[0].place, flights[0].count()), (1, 2, 2));
    assert_eq!(flights[0].files().collect::<Vec<_>>(), [(21, 0x3), (22, 0x1)]);
    assert_eq!(file.data_size(), 5);
}

#[test]
fn a_socket_keeps_the_most_time_its_calls_wait() {
    let state = SocketState {
        kind: 1,
        phase: Phase::Fresh,
        pass_credentials: false,
        shut_read: false,
        shut_write: false,
        backlog: 0,
    };
    let limits = TimeLimits { receive_ns: 5_000_000_000, send_ns: 0 };
    let limited = record(FileKind::UnixSocket, |writer| {
        state.write(writer);
        limits.write(writer);
    });
    assert_eq!(FileRecord::read(&limited).unwrap().time_limits, limits);
    // None is as a record made before sockets had them.
    let plain = record(FileKind::UnixSocket, |writer| state.write(writer));
    let without = record(FileKind::UnixSocket, |writer| {
        state.write(writer);
        TimeLimits::default().write(writer);
    });
    assert_eq!(plain, without);
    assert_eq!(FileRecord::read(&plain).unwrap().time_limits, TimeLimits::default());
    // Only a Unix socket has them.
    let alone = record(FileKind::Pipe, |writer| limits.write(writer));
    assert_eq!(FileRecord::read(&alone).unwrap_err(), RecordError::Invalid(tag::TIME_LIMITS));
}

#[test]
fn a_flight_carries_a_file() {
    let bytes = record(FileKind::UnixSocket, |writer| writer.words(tag::FLIGHT, &[0, 0]));
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::FLIGHT));
    let bytes = record(FileKind::UnixSocket, |writer| writer.words(tag::FLIGHT, &[0, 0, 1]));
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Size(tag::FLIGHT));
}

#[test]
fn a_connected_stream_socket_reads_back() {
    let stream = Stream { rx: 31, tx: 32, rx_size: 4096, tx_size: 4096, bytes: 12 };
    let bytes = record(FileKind::UnixSocket, |writer| {
        stream.write(writer);
        Peer { number: 0, user: 1000, group: 100, real: (0, 0), effective: (0, NO_ID) }
            .write(writer);
        writer.bytes(tag::PEER_NAME, b"\0abstract");
        writer.word_iter(tag::RECORDS, 2, [5u64, 7].into_iter());
    });
    let file = FileRecord::read(&bytes).unwrap();
    assert_eq!(file.stream, Some(stream));
    let peer = file.peer.unwrap();
    assert_eq!((peer.user, peer.real, peer.effective), (1000, (0, 0), (0, NO_ID)));
    assert_eq!(file.peer_name, b"\0abstract");
    assert_eq!(file.records().unwrap().collect::<Vec<_>>(), [5, 7]);
    assert_eq!(file.data_size(), 12);
    // Records add up to the bytes.
    let bytes = record(FileKind::UnixSocket, |writer| {
        stream.write(writer);
        writer.word_iter(tag::RECORDS, 1, [5u64].into_iter());
    });
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::RECORDS));
}

#[test]
fn a_connection_whose_other_end_is_closed_says_so_and_only_a_connection_does() {
    let stream = Stream { rx: 31, tx: 32, rx_size: 4096, tx_size: 4096, bytes: 5 };
    let open = record(FileKind::UnixSocket, |writer| stream.write(writer));
    assert!(!FileRecord::read(&open).unwrap().peer_closed);
    let closed = record(FileKind::UnixSocket, |writer| {
        stream.write(writer);
        Stream::write_peer_closed(writer);
    });
    let file = FileRecord::read(&closed).unwrap();
    assert!(file.peer_closed);
    assert_eq!(file.data_size(), 5);
    let alone = record(FileKind::UnixSocket, Stream::write_peer_closed);
    assert_eq!(FileRecord::read(&alone).unwrap_err(), RecordError::Invalid(tag::PEER_CLOSED));
    let neither = record(FileKind::UnixSocket, |writer| {
        stream.write(writer);
        writer.u64(tag::PEER_CLOSED, 2);
    });
    assert_eq!(FileRecord::read(&neither).unwrap_err(), RecordError::Invalid(tag::PEER_CLOSED));
}

#[test]
fn a_datagram_socket_keeps_its_messages() {
    let state = DatagramState { inbox: 41, peer: 42, shut_read: false, shut_write: true };
    let sender = Peer { number: 9, user: 1, group: 2, real: (33, 33), effective: (0, 33) };
    let bytes = record(FileKind::UnixSocket, |writer| {
        state.write(writer);
        Message { length: 3, sender, from: b"/run/log" }.write(writer);
        Message { length: 0, sender, from: b"" }.write(writer);
        Message { length: 10, sender, from: b"x" }.write(writer);
    });
    let file = FileRecord::read(&bytes).unwrap();
    assert_eq!(file.datagram, Some(state));
    let messages: Vec<_> = file.messages().collect();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0].from, b"/run/log");
    assert_eq!(messages[0].sender, sender);
    assert_eq!(messages[2].length, 10);
    assert_eq!(file.data_size(), 13);
}

#[test]
fn a_counter_never_holds_the_most() {
    let bytes = record(FileKind::Counter, |writer| {
        Counter { value: 5, semaphore: true }.write(writer);
    });
    assert_eq!(
        FileRecord::read(&bytes).unwrap().counter,
        Some(Counter { value: 5, semaphore: true })
    );
    let bytes = record(FileKind::Counter, |writer| writer.words(tag::COUNTER, &[u64::MAX, 0]));
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::COUNTER));
    let bytes = record(FileKind::Counter, |writer| writer.words(tag::COUNTER, &[1, 2]));
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::COUNTER));
}

#[test]
fn a_timer_file_takes_its_clocks_alone() {
    let timer = Timer {
        clock: ClockKind::Realtime,
        set: true,
        left_ns: 5_000,
        interval_ns: 1_000,
        ticks: 2,
        cancel_on_set: true,
        canceled: false,
    };
    let bytes = record(FileKind::TimerFile, |writer| timer.write(writer));
    assert_eq!(FileRecord::read(&bytes).unwrap().timer, Some(timer));
    for bad in [
        Timer { clock: ClockKind::Thread, ..timer },
        Timer { clock: ClockKind::Monotonic, ..timer },
        Timer { set: false, ..timer },
    ] {
        let bytes = record(FileKind::TimerFile, |writer| bad.write(writer));
        assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::TIMER));
    }
}

#[test]
fn signal_and_process_files_read_back() {
    let target = ProcessTarget { number: 77, ended: true };
    let bytes = record(FileKind::ProcessFile, |writer| target.write(writer));
    assert_eq!(FileRecord::read(&bytes).unwrap().process, Some(target));
    let bytes = record(FileKind::SignalFile, |writer| writer.u64(tag::SIGNALS, 1 << 9));
    assert_eq!(FileRecord::read(&bytes).unwrap().signals, Some(1 << 9));
}

#[test]
fn a_watch_file_keeps_its_watches_in_order() {
    let bytes = record(FileKind::WatchFile, |writer| {
        Watch { number: 1, mask: 0x100, path: b"/tmp" }.write(writer);
        Watch { number: 4, mask: 0x2, path: b"/etc/hosts" }.write(writer);
        writer.u64(tag::WATCH_NEXT, 5);
    });
    let file = FileRecord::read(&bytes).unwrap();
    let watches: Vec<_> = file.watches().collect();
    assert_eq!(watches.len(), 2);
    assert_eq!((watches[1].number, watches[1].mask, watches[1].path), (4, 2, &b"/etc/hosts"[..]));
    assert_eq!(file.watch_next, Some(5));
    let bytes = record(FileKind::WatchFile, |writer| {
        Watch { number: 0, mask: 1, path: b"/tmp" }.write(writer);
    });
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::WATCH));
    let bytes = record(FileKind::WatchFile, |writer| {
        Watch { number: 1, mask: 1, path: b"" }.write(writer);
    });
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::WATCH));
}

#[test]
fn a_terminal_keeps_its_queues_and_lines() {
    let terminal = Terminal {
        token: 51,
        master: true,
        number: 3,
        locked: false,
        session: 1,
        foreground: 4,
        window: [24, 80, 0, 0],
    };
    let mut line = Line { input: 9, output: 20, complete: 6, column: 3, ..Line::EMPTY };
    line.lines[..2].copy_from_slice(&[4, 2]);
    line.line_count = 2;
    let termios = [0x5au8; Termios::SIZE];
    let bytes = record(FileKind::Terminal, |writer| {
        terminal.write(writer);
        writer.bytes(tag::TERMIOS, &termios);
        line.write(writer);
    });
    let file = FileRecord::read(&bytes).unwrap();
    assert_eq!(file.terminal, Some(terminal));
    assert_eq!(file.termios, Some(&termios[..]));
    assert_eq!(file.line, Some(line));
    assert_eq!(file.line.unwrap().lines(), [4, 2]);
    assert_eq!(file.data_size(), 29);
    // Lines are the complete bytes.
    let mut bad = line;
    bad.complete = 5;
    let bytes = record(FileKind::Terminal, |writer| bad.write(writer));
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::LINE));
    // Termios is whole.
    let bytes = record(FileKind::Terminal, |writer| writer.bytes(tag::TERMIOS, &termios[1..]));
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Size(tag::TERMIOS));
    // No more lines than the line discipline keeps.
    let bytes = record(FileKind::Terminal, |writer| {
        let head = [65u64, 0, 65, 0, 0, 0, 0];
        let lines = core::iter::repeat_n(1u64, LINES_MAX + 1);
        writer.word_iter(tag::LINE, LINE_HEAD + LINES_MAX + 1, head.into_iter().chain(lines));
    });
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::LINE));
}

#[test]
fn a_memory_file_and_an_event_queue_read_back() {
    let memory = Memory { pages: 61, seals: 0x3, size: 8192 };
    let bytes = record(FileKind::MemoryFile, |writer| {
        memory.write(writer);
        writer.bytes(tag::NAME, b"memfd:jit");
    });
    let file = FileRecord::read(&bytes).unwrap();
    assert_eq!(file.memory, Some(memory));
    assert_eq!(file.name, b"memfd:jit");
    let watch = QueueWatch {
        ident: 5,
        filter: 0xffff,
        target: 7,
        options: 0x20,
        asked: 1,
        enabled: true,
        udata: 0xdead,
        triggered: false,
        fflags: 0,
        value: -3,
        exclusive: false,
    };
    let bytes = record(FileKind::EventQueue, |writer| {
        watch.write(writer);
        QueueWatch { ident: 6, target: 0, filter: 0xfff5, ..watch }.write(writer);
    });
    let file = FileRecord::read(&bytes).unwrap();
    let watches: Vec<_> = file.queue_watches().collect();
    assert_eq!(watches, [watch, QueueWatch { ident: 6, target: 0, filter: 0xfff5, ..watch }]);
}

#[test]
fn a_lock_covers_what_it_says() {
    let bytes = record(FileKind::File, |writer| {
        Lock { process: 0, whole: false, exclusive: false, start: 9, end: 3 }.write(writer);
    });
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::LOCK));
    let bytes = record(FileKind::File, |writer| {
        Lock { process: 4, whole: true, exclusive: false, start: 0, end: u64::MAX }.write(writer);
    });
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::LOCK));
}

#[test]
fn a_queue_holds_no_more_than_one_ever_does() {
    let refused = |kind, write: &dyn Fn(&mut Writer<'_>)| {
        FileRecord::read(&record(kind, |writer| write(writer))).map(|file| file.data_size())
    };
    let socket = FileKind::UnixSocket;
    let peer = Peer::default();
    let most = PIPE_SIZE_MAX;
    for (over, bytes) in [(0, Ok(most)), (1, Err(RecordError::Invalid(tag::PIPE)))] {
        let end = PipeEnd { token: 1, way: Way::Reads, size: most + over, bytes: most + over };
        assert_eq!(refused(FileKind::Pipe, &|writer| end.write(writer)), bytes);
    }
    for (rx_size, tx_size) in [(most + 1, 4096), (4096, most + 1), (u64::MAX, 4096)] {
        let stream = Stream { rx: 1, tx: 2, rx_size, tx_size, bytes: 0 };
        let invalid = Err(RecordError::Invalid(tag::STREAM));
        assert_eq!(refused(socket, &|writer| stream.write(writer)), invalid);
    }
    for (bytes, size) in [(most, Ok(most)), (most + 1, Err(RecordError::Invalid(tag::WAITING)))] {
        let waiting = Waiting { rx: 1, tx: 2, bytes, peer, name: b"" };
        assert_eq!(refused(socket, &|writer| waiting.write(writer)), size);
    }
    for (length, size) in [
        (DATAGRAM_MAX, Ok(DATAGRAM_MAX)),
        (DATAGRAM_MAX + 1, Err(RecordError::Invalid(tag::MESSAGE))),
    ] {
        let message = Message { length, sender: peer, from: b"" };
        assert_eq!(refused(socket, &|writer| message.write(writer)), size);
    }
    let (input, output) = (LINE_QUEUES_MAX.0 as u64, LINE_QUEUES_MAX.1 as u64);
    for line in
        [Line { input: input + 1, ..Line::EMPTY }, Line { output: output + 1, ..Line::EMPTY }]
    {
        let invalid = Err(RecordError::Invalid(tag::LINE));
        assert_eq!(refused(FileKind::Terminal, &|writer| line.write(writer)), invalid);
    }
}

#[test]
fn record_lengths_that_wrap_around_are_no_connections() {
    let stream = Stream { rx: 1, tx: 2, rx_size: 4096, tx_size: 4096, bytes: 12 };
    let bytes = record(FileKind::UnixSocket, |writer| {
        stream.write(writer);
        // 12 past the most, which a sum that wraps would take for 12.
        writer.word_iter(tag::RECORDS, 2, [u64::MAX, 13].into_iter());
    });
    assert_eq!(FileRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::RECORDS));
}

#[test]
fn a_socket_neither_bound_nor_connected_takes_no_name() {
    let name: &[u8] = b"/system/run/authd.socket";
    assert!(!may_take_name(name, None, false));
    assert!(may_take_name(b"", None, false));
}

#[test]
fn a_bound_socket_takes_its_own_name_alone() {
    let name: &[u8] = b"/run/app.socket";
    assert!(may_take_name(name, Some(name), false));
    assert!(may_take_name(name, Some(name), true));
    assert!(!may_take_name(b"/system/run/authd.socket", Some(name), false));
    assert!(!may_take_name(b"/system/run/authd.socket", Some(name), true));
    assert!(may_take_name(b"", Some(name), false));
}

#[test]
fn a_connected_stream_socket_takes_any_name() {
    assert!(may_take_name(b"/run/app.socket", None, true));
}
