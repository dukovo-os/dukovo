// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An open file's record (ADR 0957): written field by field as the kernel
//! describes a file (radix-process(2)'s `describe`), and read whole as it
//! takes one back (radix-file(2)'s `restore`), each value checked on its
//! own. Hull reads the same records to know what to make.
//!
//! A record names the file's description, and everything another record
//! may share with it (a pipe, a connection's pipes, a datagram socket's
//! queue, a terminal, a memory file's pages), by token: equal tokens are
//! the same object, so a description held in several slots, or both ends
//! of a pipe, are made once. What a queue holds is not in the record but
//! in a data file beside it, in the order the fields that count it come
//! ([`FileRecord::data_size`]). Each count is held to what such a queue
//! ever holds, so that whoever reads the bytes may make room for them
//! first.
//!
//! Numbers of processes are those of the container's number space, 0 for
//! a process outside it, so that they mean the same after a restore.

use radix_abi::checkpoint::RecordKind;
use radix_abi::file::{DATAGRAM_MAX, PIPE_SIZE_MAX};
use radix_abi::process::ClockKind;
use radix_abi::terminal::Termios;

use crate::tags::file as tag;
use crate::{Field, RecordError, Writer, each_field, read};

/// What an open file is: a record's [`tag::KIND`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// A file of a filesystem, reopened by its path.
    File,
    /// A directory, reopened by its path.
    Directory,
    /// An end of a pipe that has no name.
    Pipe,
    /// An end of a named pipe, reopened by its path.
    Fifo,
    /// A Unix socket of any type.
    UnixSocket,
    /// A side of a pseudo-terminal.
    Terminal,
    /// An event counter (eventfd).
    Counter,
    /// A timer file (timerfd).
    TimerFile,
    /// A signal file (signalfd).
    SignalFile,
    /// A process file (pidfd).
    ProcessFile,
    /// A watch file (inotify).
    WatchFile,
    /// A memory file with no name in a folder (`memfd_create`).
    MemoryFile,
    /// An event queue (epoll, kqueue).
    EventQueue,
    /// A TCP or UDP socket of a network space, whose state is a socket
    /// record of its own, right after this one (ADR 0958).
    Inet,
}

impl FileKind {
    /// Every kind, in the order of its number.
    const ALL: [FileKind; 14] = [
        FileKind::File,
        FileKind::Directory,
        FileKind::Pipe,
        FileKind::Fifo,
        FileKind::UnixSocket,
        FileKind::Terminal,
        FileKind::Counter,
        FileKind::TimerFile,
        FileKind::SignalFile,
        FileKind::ProcessFile,
        FileKind::WatchFile,
        FileKind::MemoryFile,
        FileKind::EventQueue,
        FileKind::Inet,
    ];

    /// Its number in a record: from 1, in the order above.
    #[must_use]
    pub fn raw(self) -> u64 {
        // Every kind is in the list.
        FileKind::ALL.iter().position(|&kind| kind == self).map_or(0, |at| at as u64 + 1)
    }

    /// The kind numbered `raw`.
    #[must_use]
    pub fn from_raw(raw: u64) -> Option<FileKind> {
        let at = usize::try_from(raw.checked_sub(1)?).ok()?;
        FileKind::ALL.get(at).copied()
    }
}

/// A description's status flags and the rights of the slot that holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// radix-file(2)'s DescriptionFlags.
    pub flags: u32,
    /// The capability's rights.
    pub rights: u64,
}

/// What a file's node is as the description is described.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeState {
    /// radix-file(2)'s FileKind.
    pub kind: u32,
    /// Its size in bytes.
    pub size: u64,
    /// Its links: 0 for a file removed while open.
    pub links: u64,
    /// Its number on its filesystem.
    pub number: u64,
}

/// The owner a description's signals of readiness would go to
/// (F_SETOWN).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    /// radix-file(2)'s OwnerKind.
    pub kind: u32,
    /// The thread, process or group's number in the container's number
    /// space.
    pub number: u32,
}

/// Which way an end of a pipe goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// It reads the pipe.
    Reads,
    /// It writes the pipe.
    Writes,
    /// It does both: a named pipe opened to read and write.
    Both,
}

/// An end of a pipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipeEnd {
    /// The pipe's token, which its other ends share.
    pub token: u64,
    /// Which way it goes.
    pub way: Way,
    /// The pipe's size, as F_GETPIPE_SZ gives it.
    pub size: u64,
    /// How many bytes the pipe holds.
    pub bytes: u64,
}

/// Where a Unix socket is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Neither listening nor connected.
    Fresh,
    /// Taking connections.
    Listening,
    /// Connected.
    Connected,
}

/// A Unix socket's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SocketState {
    /// radix-network(2)'s SocketType: stream, datagram or sequenced
    /// packet.
    pub kind: u32,
    /// Where it is.
    pub phase: Phase,
    /// Whether it passes credentials (SO_PASSCRED).
    pub pass_credentials: bool,
    /// Whether it is shut for reading.
    pub shut_read: bool,
    /// Whether it is shut for writing.
    pub shut_write: bool,
    /// A listening socket's backlog.
    pub backlog: u64,
}

/// Whether a restore may give a Unix socket the name `recorded` from its
/// record, where `bound` is the name the socket was bound to, if any, and
/// `connected_stream` says it is a connected stream socket. A socket bound
/// already takes its own name alone. A connected stream socket, which the
/// keeper makes as one end of a pair, takes any: it connects and sends to
/// no name from then on, so its name reaches no other socket. Any other
/// socket takes none, as what it connects or sends would carry a name the
/// caller never bound. An empty name names nothing, and is always taken.
pub fn may_take_name(recorded: &[u8], bound: Option<&[u8]>, connected_stream: bool) -> bool {
    recorded.is_empty() || bound.map_or(connected_stream, |bound| bound == recorded)
}

/// A process at the other end of a connection, or a datagram's sender.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    /// Its number in the container's number space: 0 for one outside it.
    pub number: u32,
    /// The user it acts for (radix-names(2)), whom `socket_state` names.
    pub user: u32,
    /// That user's group.
    pub group: u32,
    /// Its real user and group, which a Linux program reads in
    /// SCM_CREDENTIALS, as the container's user map numbers them: inside
    /// ids, or [`NO_ID`] for one the map has none for.
    pub real: (u32, u32),
    /// Its effective user and group, which a Linux program reads in
    /// SO_PEERCRED, numbered as `real` is.
    pub effective: (u32, u32),
}

/// An id a container's user map has none for, which every program there
/// reads as Linux's overflow id: Linux's invalid id, `(uid_t)-1`, which no
/// map holds.
pub const NO_ID: u32 = u32::MAX;

impl Peer {
    /// How many words it takes.
    const WORDS: usize = 7;

    fn words(self) -> [u64; Peer::WORDS] {
        let (real, effective) = (self.real, self.effective);
        [self.number, self.user, self.group, real.0, real.1, effective.0, effective.1]
            .map(u64::from)
    }

    fn from_words(words: [u64; Peer::WORDS], tag: u32) -> Result<Peer, RecordError> {
        let mut ids = [0u32; Peer::WORDS];
        for (id, word) in ids.iter_mut().zip(words) {
            *id = u32::try_from(word).map_err(|_| RecordError::Invalid(tag))?;
        }
        let [number, user, group, real_user, real_group, user_now, group_now] = ids;
        Ok(Peer {
            number,
            user,
            group,
            real: (real_user, real_group),
            effective: (user_now, group_now),
        })
    }
}

/// A connected stream socket's connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stream {
    /// The token of the pipe it reads, which its other end writes.
    pub rx: u64,
    /// The token of the pipe it writes.
    pub tx: u64,
    /// The size of the pipe it reads.
    pub rx_size: u64,
    /// The size of the pipe it writes.
    pub tx_size: u64,
    /// How many bytes it has to read.
    pub bytes: u64,
}

/// A datagram socket's queues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DatagramState {
    /// The token of its own queue.
    pub inbox: u64,
    /// The token of the queue of the socket it is connected to, 0 for
    /// none.
    pub peer: u64,
    /// Whether it is shut for reading.
    pub shut_read: bool,
    /// Whether it is shut for writing.
    pub shut_write: bool,
}

/// An event counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counter {
    /// Its count.
    pub value: u64,
    /// Whether a read takes 1 rather than the whole count.
    pub semaphore: bool,
}

/// A timer file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timer {
    /// The clock it counts.
    pub clock: ClockKind,
    /// Whether it is set.
    pub set: bool,
    /// The nanoseconds until it expires next.
    pub left_ns: u64,
    /// How long after expiring it expires again, 0 for never.
    pub interval_ns: u64,
    /// The expiries not yet read.
    pub ticks: u64,
    /// Whether setting the wall clock cancels it.
    pub cancel_on_set: bool,
    /// Whether that happened since it was last read.
    pub canceled: bool,
}

/// A process file's process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessTarget {
    /// Its number in the container's number space: 0 for one outside it.
    pub number: u32,
    /// Whether it has ended.
    pub ended: bool,
}

/// A side of a pseudo-terminal, and the terminal's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terminal {
    /// The terminal's token, which its sides share.
    pub token: u64,
    /// Whether this side is the master.
    pub master: bool,
    /// Its number in its folder of terminals.
    pub number: u32,
    /// Whether the terminal side may not be opened (TIOCSPTLCK).
    pub locked: bool,
    /// The session it controls, in the container's number space: 0 for
    /// none.
    pub session: u32,
    /// That session's foreground group, likewise.
    pub foreground: u32,
    /// Its window size: rows, columns, and their pixels.
    pub window: [u16; 4],
}

/// The most line lengths a terminal's [`Line`] holds.
pub const LINES_MAX: usize = 64;

/// A terminal's queues and line state, as its line discipline keeps them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// The bytes typed and not read: complete lines, then the line being
    /// edited.
    pub input: u64,
    /// The bytes written for the master to read.
    pub output: u64,
    /// How many of the input's bytes are in complete lines.
    pub complete: u64,
    /// Whether the next byte typed is taken as it is (after LNEXT).
    pub literal: bool,
    /// The cursor's column.
    pub column: u64,
    /// The column the line being edited started at.
    pub edit_column: u64,
    /// Whether output is stopped (IXON's STOP character).
    pub output_stopped: bool,
    /// The lengths of the complete lines, oldest first, in canonical mode.
    pub lines: [u16; LINES_MAX],
    /// How many of `lines` there are.
    pub line_count: usize,
}

/// The most bytes a terminal holds typed and not read, and written and
/// not read by the master.
pub const LINE_QUEUES_MAX: (usize, usize) = (4096, 16_384);

/// The words of a [`Line`] before its line lengths.
const LINE_HEAD: usize = 7;

/// A file of a memory filesystem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    /// The token of its pages.
    pub pages: u64,
    /// Its seals: radix-file(2)'s Seals.
    pub seals: u32,
    /// Its size in bytes.
    pub size: u64,
}

/// A lock held on a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lock {
    /// The process it belongs to, in the container's number space: 0 for
    /// the description's own lock (`flock`, or an open file description
    /// lock).
    pub process: u32,
    /// Whether it covers the whole file, as `flock` takes, rather than a
    /// range.
    pub whole: bool,
    /// Whether it is exclusive.
    pub exclusive: bool,
    /// Its first byte.
    pub start: u64,
    /// Its last byte.
    pub end: u64,
}

/// A watch of an event queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueWatch {
    /// Its ident: the descriptor's number, or a user event's.
    pub ident: u64,
    /// radix-event-queue(2)'s QueueFilter.
    pub filter: u16,
    /// The token of the description it watches, 0 for a user event.
    pub target: u64,
    /// Its `oneshot`, `clear` and `dispatch` (QueueFlags).
    pub options: u32,
    /// The events a `poll` watch asks for.
    pub asked: u32,
    /// Whether it may be reported.
    pub enabled: bool,
    /// The program's own value.
    pub udata: u64,
    /// Whether a user event is triggered.
    pub triggered: bool,
    /// A user event's flags.
    pub fflags: u32,
    /// A user event's value.
    pub value: i64,
    /// Whether it is exclusive (EPOLLEXCLUSIVE).
    pub exclusive: bool,
}

/// The words of a [`QueueWatch`].
const QUEUE_WATCH_WORDS: usize = 11;

/// `value` as a `u32`, or the field's invalid.
fn fit_u32(value: u64, tag: u32) -> Result<u32, RecordError> {
    u32::try_from(value).map_err(|_| RecordError::Invalid(tag))
}

/// `value` as a yes or no, or the field's invalid.
fn yes(value: u64, tag: u32) -> Result<bool, RecordError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(RecordError::Invalid(tag)),
    }
}

impl Status {
    /// Writes it as a [`tag::STATUS`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        writer.words(tag::STATUS, &[u64::from(self.flags), self.rights]);
    }
}

impl NodeState {
    /// Writes it as a [`tag::NODE`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        writer.words(tag::NODE, &[u64::from(self.kind), self.size, self.links, self.number]);
    }
}

impl Owner {
    /// Writes it as a [`tag::OWNER`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        writer.words(tag::OWNER, &[u64::from(self.kind), u64::from(self.number)]);
    }
}

impl PipeEnd {
    /// Writes it as a [`tag::PIPE`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        let way = match self.way {
            Way::Reads => 0,
            Way::Writes => 1,
            Way::Both => 2,
        };
        writer.words(tag::PIPE, &[self.token, way, self.size, self.bytes]);
    }

    fn read(field: &Field<'_>) -> Result<PipeEnd, RecordError> {
        let [token, way, size, bytes] = field.words::<4>()?;
        let way = match way {
            0 => Way::Reads,
            1 => Way::Writes,
            2 => Way::Both,
            _ => return Err(RecordError::Invalid(field.tag)),
        };
        if bytes > size || size > PIPE_SIZE_MAX {
            return Err(RecordError::Invalid(field.tag));
        }
        Ok(PipeEnd { token, way, size, bytes })
    }
}

impl SocketState {
    /// Writes it as a [`tag::SOCKET`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        let phase = match self.phase {
            Phase::Fresh => 0,
            Phase::Listening => 1,
            Phase::Connected => 2,
        };
        writer.words(
            tag::SOCKET,
            &[
                u64::from(self.kind),
                phase,
                u64::from(self.pass_credentials),
                u64::from(self.shut_read),
                u64::from(self.shut_write),
                self.backlog,
            ],
        );
    }

    fn read(field: &Field<'_>) -> Result<SocketState, RecordError> {
        let [kind, phase, pass, shut_read, shut_write, backlog] = field.words::<6>()?;
        let phase = match phase {
            0 => Phase::Fresh,
            1 => Phase::Listening,
            2 => Phase::Connected,
            _ => return Err(RecordError::Invalid(field.tag)),
        };
        Ok(SocketState {
            kind: fit_u32(kind, field.tag)?,
            phase,
            pass_credentials: yes(pass, field.tag)?,
            shut_read: yes(shut_read, field.tag)?,
            shut_write: yes(shut_write, field.tag)?,
            backlog,
        })
    }
}

/// The most time a Unix socket's calls wait, in nanoseconds: 0 for no
/// limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimeLimits {
    /// A receive or an `accept` (SO_RCVTIMEO).
    pub receive_ns: u64,
    /// A send or a `connect` (SO_SNDTIMEO).
    pub send_ns: u64,
}

impl TimeLimits {
    /// Writes them as a [`tag::TIME_LIMITS`] entry, if there is one.
    pub fn write(self, writer: &mut Writer<'_>) {
        if self != TimeLimits::default() {
            writer.words(tag::TIME_LIMITS, &[self.receive_ns, self.send_ns]);
        }
    }

    fn read(field: &Field<'_>) -> Result<TimeLimits, RecordError> {
        let [receive_ns, send_ns] = field.words::<2>()?;
        Ok(TimeLimits { receive_ns, send_ns })
    }
}

impl Peer {
    /// Writes it as a [`tag::PEER`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        writer.words(tag::PEER, &self.words());
    }
}

impl Stream {
    /// Writes it as a [`tag::STREAM`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        writer.words(tag::STREAM, &[self.rx, self.tx, self.rx_size, self.tx_size, self.bytes]);
    }

    /// Writes the [`tag::PEER_CLOSED`] entry of a connection whose other
    /// end is closed.
    pub fn write_peer_closed(writer: &mut Writer<'_>) {
        writer.u64(tag::PEER_CLOSED, 1);
    }

    fn read(field: &Field<'_>) -> Result<Stream, RecordError> {
        let [rx, tx, rx_size, tx_size, bytes] = field.words::<5>()?;
        if bytes > rx_size || rx_size > PIPE_SIZE_MAX || tx_size > PIPE_SIZE_MAX {
            return Err(RecordError::Invalid(field.tag));
        }
        Ok(Stream { rx, tx, rx_size, tx_size, bytes })
    }
}

impl DatagramState {
    /// Writes it as a [`tag::DATAGRAM`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        let words = [self.inbox, self.peer, u64::from(self.shut_read), u64::from(self.shut_write)];
        writer.words(tag::DATAGRAM, &words);
    }

    fn read(field: &Field<'_>) -> Result<DatagramState, RecordError> {
        let [inbox, peer, shut_read, shut_write] = field.words::<4>()?;
        Ok(DatagramState {
            inbox,
            peer,
            shut_read: yes(shut_read, field.tag)?,
            shut_write: yes(shut_write, field.tag)?,
        })
    }
}

impl Counter {
    /// Writes it as a [`tag::COUNTER`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        writer.words(tag::COUNTER, &[self.value, u64::from(self.semaphore)]);
    }

    fn read(field: &Field<'_>) -> Result<Counter, RecordError> {
        let [value, semaphore] = field.words::<2>()?;
        // A count never reaches u64::MAX, which a read could not tell from
        // a full one (eventfd(2)).
        if value == u64::MAX {
            return Err(RecordError::Invalid(field.tag));
        }
        Ok(Counter { value, semaphore: yes(semaphore, field.tag)? })
    }
}

impl Timer {
    /// Writes it as a [`tag::TIMER`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        writer.words(
            tag::TIMER,
            &[
                u64::from(self.clock.raw()),
                u64::from(self.set),
                self.left_ns,
                self.interval_ns,
                self.ticks,
                u64::from(self.cancel_on_set),
                u64::from(self.canceled),
            ],
        );
    }

    fn read(field: &Field<'_>) -> Result<Timer, RecordError> {
        let [clock, set, left_ns, interval_ns, ticks, cancel_on_set, canceled] =
            field.words::<7>()?;
        let invalid = RecordError::Invalid(field.tag);
        // The clocks `timer_file` takes.
        let clock = ClockKind::from_raw(fit_u32(clock, field.tag)?)
            .filter(|clock| {
                matches!(clock, ClockKind::Realtime | ClockKind::Monotonic | ClockKind::Boottime)
            })
            .ok_or(invalid)?;
        let timer = Timer {
            clock,
            set: yes(set, field.tag)?,
            left_ns,
            interval_ns,
            ticks,
            cancel_on_set: yes(cancel_on_set, field.tag)?,
            canceled: yes(canceled, field.tag)?,
        };
        // Only a realtime timer is canceled by setting the clock, and an
        // unset one has no time left.
        if (timer.cancel_on_set && clock != ClockKind::Realtime) || (!timer.set && left_ns != 0) {
            return Err(invalid);
        }
        Ok(timer)
    }
}

impl ProcessTarget {
    /// Writes it as a [`tag::PROCESS`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        writer.words(tag::PROCESS, &[u64::from(self.number), u64::from(self.ended)]);
    }

    fn read(field: &Field<'_>) -> Result<ProcessTarget, RecordError> {
        let [number, ended] = field.words::<2>()?;
        Ok(ProcessTarget { number: fit_u32(number, field.tag)?, ended: yes(ended, field.tag)? })
    }
}

impl Terminal {
    /// Writes it as a [`tag::TERMINAL`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        let [rows, columns, x, y] = self.window.map(u64::from);
        writer.words(
            tag::TERMINAL,
            &[
                self.token,
                u64::from(self.master),
                u64::from(self.number),
                u64::from(self.locked),
                u64::from(self.session),
                u64::from(self.foreground),
                rows,
                columns,
                x,
                y,
            ],
        );
    }

    fn read(field: &Field<'_>) -> Result<Terminal, RecordError> {
        let words = field.words::<10>()?;
        let [token, master, number, locked, session, foreground, ..] = words;
        let mut window = [0u16; 4];
        for (size, &word) in window.iter_mut().zip(&words[6..]) {
            *size = u16::try_from(word).map_err(|_| RecordError::Invalid(field.tag))?;
        }
        Ok(Terminal {
            token,
            master: yes(master, field.tag)?,
            number: fit_u32(number, field.tag)?,
            locked: yes(locked, field.tag)?,
            session: fit_u32(session, field.tag)?,
            foreground: fit_u32(foreground, field.tag)?,
            window,
        })
    }
}

impl Line {
    /// No input, no output, and nothing typed: a new terminal's.
    pub const EMPTY: Line = Line {
        input: 0,
        output: 0,
        complete: 0,
        literal: false,
        column: 0,
        edit_column: 0,
        output_stopped: false,
        lines: [0; LINES_MAX],
        line_count: 0,
    };

    /// The lengths of its complete lines, oldest first.
    #[must_use]
    pub fn lines(&self) -> &[u16] {
        &self.lines[..self.line_count]
    }

    /// Writes it as a [`tag::LINE`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let head = [
            self.input,
            self.output,
            self.complete,
            u64::from(self.literal),
            self.column,
            self.edit_column,
            u64::from(self.output_stopped),
        ];
        let lines = self.lines().iter().map(|&len| u64::from(len));
        writer.word_iter(tag::LINE, LINE_HEAD + self.line_count, head.into_iter().chain(lines));
    }

    fn read(field: &Field<'_>) -> Result<Line, RecordError> {
        let invalid = RecordError::Invalid(field.tag);
        let mut words = field.word_list()?;
        let mut head = [0u64; LINE_HEAD];
        for word in &mut head {
            *word = words.next().ok_or(RecordError::Size(field.tag))?;
        }
        let [input, output, complete, literal, column, edit_column, output_stopped] = head;
        let mut line = Line {
            input,
            output,
            complete,
            literal: yes(literal, field.tag)?,
            column,
            edit_column,
            output_stopped: yes(output_stopped, field.tag)?,
            ..Line::EMPTY
        };
        let mut sum = 0u64;
        for word in words {
            let slot = line.lines.get_mut(line.line_count).ok_or(invalid)?;
            *slot = u16::try_from(word).map_err(|_| invalid)?;
            sum += word;
            line.line_count += 1;
        }
        let (inputs, outputs) = LINE_QUEUES_MAX;
        if input > inputs as u64 || output > outputs as u64 {
            return Err(invalid);
        }
        // The complete lines are the input's first bytes, and in
        // canonical mode their lengths say where each ends.
        if complete > input || (line.line_count > 0 && sum != complete) {
            return Err(invalid);
        }
        Ok(line)
    }
}

impl Memory {
    /// Writes it as a [`tag::MEMORY`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        writer.words(tag::MEMORY, &[self.pages, u64::from(self.seals), self.size]);
    }

    fn read(field: &Field<'_>) -> Result<Memory, RecordError> {
        let [pages, seals, size] = field.words::<3>()?;
        Ok(Memory { pages, seals: fit_u32(seals, field.tag)?, size })
    }
}

impl Lock {
    /// Writes it as a [`tag::LOCK`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        writer.words(
            tag::LOCK,
            &[
                u64::from(self.process),
                u64::from(!self.whole),
                u64::from(self.exclusive),
                self.start,
                self.end,
            ],
        );
    }

    /// The lock an entry holds.
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] for an entry of another size, and
    /// [`RecordError::Invalid`] for a range that ends before it starts or
    /// a whole-file lock of a process.
    pub fn read(field: &Field<'_>) -> Result<Lock, RecordError> {
        let [process, range, exclusive, start, end] = field.words::<5>()?;
        let lock = Lock {
            process: fit_u32(process, field.tag)?,
            whole: !yes(range, field.tag)?,
            exclusive: yes(exclusive, field.tag)?,
            start,
            end,
        };
        // `flock`'s locks are a description's, and cover the whole file.
        let whole_ok = !lock.whole || (lock.process == 0 && start == 0 && end == u64::MAX);
        if end < start || !whole_ok {
            return Err(RecordError::Invalid(field.tag));
        }
        Ok(lock)
    }
}

impl QueueWatch {
    /// Writes it as a [`tag::QUEUE_WATCH`] entry.
    pub fn write(self, writer: &mut Writer<'_>) {
        writer.words(
            tag::QUEUE_WATCH,
            &[
                self.ident,
                u64::from(self.filter),
                self.target,
                u64::from(self.options),
                u64::from(self.asked),
                u64::from(self.enabled),
                self.udata,
                u64::from(self.triggered),
                u64::from(self.fflags),
                self.value as u64,
                u64::from(self.exclusive),
            ],
        );
    }

    /// The watch an entry holds.
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] for an entry of another size, and
    /// [`RecordError::Invalid`] for a value out of its range.
    pub fn read(field: &Field<'_>) -> Result<QueueWatch, RecordError> {
        let words = field.words::<QUEUE_WATCH_WORDS>()?;
        let [
            ident,
            filter,
            target,
            options,
            asked,
            enabled,
            udata,
            triggered,
            fflags,
            value,
            exclusive,
        ] = words;
        Ok(QueueWatch {
            ident,
            filter: u16::try_from(filter).map_err(|_| RecordError::Invalid(field.tag))?,
            target,
            options: fit_u32(options, field.tag)?,
            asked: fit_u32(asked, field.tag)?,
            enabled: yes(enabled, field.tag)?,
            udata,
            triggered: yes(triggered, field.tag)?,
            fflags: fit_u32(fflags, field.tag)?,
            value: value as i64,
            exclusive: yes(exclusive, field.tag)?,
        })
    }
}

/// Files in flight on one place of a queue a socket reads: a
/// [`tag::FLIGHT`] entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flight<'a> {
    /// The queue: 0 the socket's own, N the Nth connection waiting at a
    /// listening socket.
    pub queue: u64,
    /// The byte, record or datagram they ride on, counted from the
    /// queue's first.
    pub place: u64,
    /// Each file's token and rights, as words.
    files: &'a [u8],
}

impl<'a> Flight<'a> {
    /// Writes the files `files` gives, `count` of them as tokens and
    /// rights, as a [`tag::FLIGHT`] entry.
    pub fn write(
        writer: &mut Writer<'_>,
        (queue, place): (u64, u64),
        count: usize,
        files: impl Iterator<Item = (u64, u64)>,
    ) {
        let words = [queue, place].into_iter().chain(files.flat_map(|(t, r)| [t, r]));
        writer.word_iter(tag::FLIGHT, 2 + 2 * count, words);
    }

    /// The files an entry holds.
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] for an entry that is not two words and pairs
    /// of words, and [`RecordError::Invalid`] for one with no file.
    pub fn read(field: &Field<'a>) -> Result<Flight<'a>, RecordError> {
        let len = field.value.len();
        if len < 32 || !(len - 16).is_multiple_of(16) {
            return Err(if len == 16 {
                RecordError::Invalid(field.tag)
            } else {
                RecordError::Size(field.tag)
            });
        }
        let word = |at: usize| u64_at(field.value, at);
        Ok(Flight { queue: word(0), place: word(8), files: &field.value[16..] })
    }

    /// How many files ride there.
    #[must_use]
    pub fn count(&self) -> usize {
        self.files.len() / 16
    }

    /// Each file's token and the rights it was sent with, in the order
    /// they were sent.
    pub fn files(&self) -> impl Iterator<Item = (u64, u64)> + 'a {
        let files = self.files;
        files.as_chunks::<16>().0.iter().map(|pair| (u64_at(pair, 0), u64_at(pair, 8)))
    }
}

/// A datagram waiting in a datagram socket's queue: a [`tag::MESSAGE`]
/// entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message<'a> {
    /// How many bytes it holds.
    pub length: u64,
    /// The process that sent it.
    pub sender: Peer,
    /// The name of the socket it came from.
    pub from: &'a [u8],
}

impl<'a> Message<'a> {
    /// Writes it as a [`tag::MESSAGE`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let head = words_bytes([self.length].into_iter().chain(self.sender.words()));
        let len = 8 * (1 + Peer::WORDS);
        writer.parts(tag::MESSAGE, len + self.from.len(), [&head[..len], self.from].into_iter());
    }

    /// The datagram an entry holds.
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] for one shorter than its numbers, and
    /// [`RecordError::Invalid`] for numbers out of range.
    pub fn read(field: &Field<'a>) -> Result<Message<'a>, RecordError> {
        let (head, from) = split_words::<{ 1 + Peer::WORDS }>(field)?;
        let (length, sender) = (head[0], peer_words(&head[1..]));
        if length > DATAGRAM_MAX {
            return Err(RecordError::Invalid(field.tag));
        }
        Ok(Message { length, sender: Peer::from_words(sender, field.tag)?, from })
    }
}

/// A connection waiting at a listening socket: a [`tag::WAITING`] entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waiting<'a> {
    /// The token of the pipe its end reads.
    pub rx: u64,
    /// The token of the pipe its end writes.
    pub tx: u64,
    /// How many bytes it has to read.
    pub bytes: u64,
    /// The process that connected.
    pub peer: Peer,
    /// The connecting socket's name.
    pub name: &'a [u8],
}

impl<'a> Waiting<'a> {
    /// Writes it as a [`tag::WAITING`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let head = words_bytes([self.rx, self.tx, self.bytes].into_iter().chain(self.peer.words()));
        let len = 8 * (3 + Peer::WORDS);
        writer.parts(tag::WAITING, len + self.name.len(), [&head[..len], self.name].into_iter());
    }

    /// The connection an entry holds.
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] for one shorter than its numbers, and
    /// [`RecordError::Invalid`] for numbers out of range.
    pub fn read(field: &Field<'a>) -> Result<Waiting<'a>, RecordError> {
        let (head, name) = split_words::<{ 3 + Peer::WORDS }>(field)?;
        let [rx, tx, bytes] = [head[0], head[1], head[2]];
        if bytes > PIPE_SIZE_MAX {
            return Err(RecordError::Invalid(field.tag));
        }
        let peer = Peer::from_words(peer_words(&head[3..]), field.tag)?;
        Ok(Waiting { rx, tx, bytes, peer, name })
    }
}

/// A watch of a watch file: a [`tag::WATCH`] entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watch<'a> {
    /// Its number, the `wd` of its events.
    pub number: u32,
    /// Its mask: Linux's bits.
    pub mask: u32,
    /// The path of what it watches, in the view.
    pub path: &'a [u8],
}

impl<'a> Watch<'a> {
    /// Writes it as a [`tag::WATCH`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let head = words_bytes([u64::from(self.number), u64::from(self.mask)].into_iter());
        writer.parts(tag::WATCH, 16 + self.path.len(), [&head[..16], self.path].into_iter());
    }

    /// The watch an entry holds.
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] for one shorter than its numbers, and
    /// [`RecordError::Invalid`] for a number Linux never gives (it counts
    /// from 1, and a `wd` is an `int`) or no path.
    pub fn read(field: &Field<'a>) -> Result<Watch<'a>, RecordError> {
        let (head, path) = split_words::<2>(field)?;
        let [number, mask] = head;
        let number = fit_u32(number, field.tag)?;
        if number == 0 || i32::try_from(number).is_err() || path.is_empty() {
            return Err(RecordError::Invalid(field.tag));
        }
        Ok(Watch { number, mask: fit_u32(mask, field.tag)?, path })
    }
}

/// The most words an entry's head takes: a [`Waiting`] entry's.
const HEAD_WORDS: usize = 3 + Peer::WORDS;

/// Up to [`HEAD_WORDS`] words as bytes, little-endian.
fn words_bytes(words: impl Iterator<Item = u64>) -> [u8; 8 * HEAD_WORDS] {
    let mut bytes = [0u8; 8 * HEAD_WORDS];
    for (at, word) in words.take(HEAD_WORDS).enumerate() {
        bytes[at * 8..at * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

/// A [`Peer`]'s words from the words of an entry's head that hold them.
fn peer_words(head: &[u64]) -> [u64; Peer::WORDS] {
    core::array::from_fn(|at| head[at])
}

/// An entry's first `N` words, and the bytes after them.
fn split_words<'a, const N: usize>(field: &Field<'a>) -> Result<([u64; N], &'a [u8]), RecordError> {
    if field.value.len() < N * 8 {
        return Err(RecordError::Size(field.tag));
    }
    let words = core::array::from_fn(|at| u64_at(field.value, at * 8));
    Ok((words, &field.value[N * 8..]))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut word = [0u8; 8];
    word.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(word)
}

/// An open file's record, read and checked.
#[derive(Clone, Copy, Debug)]
pub struct FileRecord<'a> {
    /// The record, for the fields that repeat.
    bytes: &'a [u8],
    /// The description's token.
    pub token: u64,
    /// What it is.
    pub kind: FileKind,
    /// Its status flags and rights.
    pub status: Status,
    /// Its offset.
    pub offset: u64,
    /// The path it was opened by, if the kernel knew it whole.
    pub path: Option<&'a [u8]>,
    /// Its node.
    pub node: Option<NodeState>,
    /// Its owner, if it has one.
    pub owner: Option<Owner>,
    /// A pipe's end.
    pub pipe: Option<PipeEnd>,
    /// A Unix socket's state.
    pub socket: Option<SocketState>,
    /// The most time a Unix socket's calls wait.
    pub time_limits: TimeLimits,
    /// A socket's or memory file's name, empty for none.
    pub name: &'a [u8],
    /// A socket's peer's name, empty for none.
    pub peer_name: &'a [u8],
    /// A socket's peer.
    pub peer: Option<Peer>,
    /// A connected stream socket's connection.
    pub stream: Option<Stream>,
    /// Whether that connection's other end is closed.
    pub peer_closed: bool,
    /// A sequenced packet socket's record lengths, as words.
    records: Option<&'a [u8]>,
    /// A datagram socket's queues.
    pub datagram: Option<DatagramState>,
    /// An event counter.
    pub counter: Option<Counter>,
    /// A timer file.
    pub timer: Option<Timer>,
    /// A signal file's mask.
    pub signals: Option<u64>,
    /// A process file's process.
    pub process: Option<ProcessTarget>,
    /// The number a watch file's next watch gets.
    pub watch_next: Option<u32>,
    /// A terminal's side and state.
    pub terminal: Option<Terminal>,
    /// A terminal's settings: a Termios's bytes.
    pub termios: Option<&'a [u8]>,
    /// A terminal's queues and line state.
    pub line: Option<Line>,
    /// A memory filesystem's file.
    pub memory: Option<Memory>,
}

impl<'a> FileRecord<'a> {
    /// Reads the file record at the start of `bytes`, checking each value
    /// on its own.
    ///
    /// # Errors
    ///
    /// What makes the bytes no file record, a field of the wrong size,
    /// one twice, [`RecordError::Missing`] without its token or kind, and
    /// [`RecordError::Invalid`] for a value no file has.
    pub fn read(bytes: &'a [u8]) -> Result<FileRecord<'a>, RecordError> {
        let mut record = FileRecord {
            bytes,
            token: 0,
            kind: FileKind::File,
            status: Status::default(),
            offset: 0,
            path: None,
            node: None,
            owner: None,
            pipe: None,
            socket: None,
            time_limits: TimeLimits::default(),
            name: &[],
            peer_name: &[],
            peer: None,
            stream: None,
            peer_closed: false,
            records: None,
            datagram: None,
            counter: None,
            timer: None,
            signals: None,
            process: None,
            watch_next: None,
            terminal: None,
            termios: None,
            line: None,
            memory: None,
        };
        let (mut token, mut kind) = (false, false);
        each_field(bytes, RecordKind::File, |field| {
            let invalid = RecordError::Invalid(field.tag);
            match field.tag {
                tag::TOKEN => {
                    record.token = field.u64()?;
                    token = true;
                }
                tag::KIND => {
                    record.kind = FileKind::from_raw(field.u64()?).ok_or(invalid)?;
                    kind = true;
                }
                tag::STATUS => {
                    let [flags, rights] = field.words::<2>()?;
                    record.status = Status { flags: fit_u32(flags, field.tag)?, rights };
                }
                tag::OFFSET => record.offset = field.u64()?,
                tag::PATH if field.value.first() == Some(&b'/') => record.path = Some(field.value),
                tag::PATH => return Err(invalid),
                tag::NODE => {
                    let [kind, size, links, number] = field.words::<4>()?;
                    let kind = fit_u32(kind, field.tag)?;
                    record.node = Some(NodeState { kind, size, links, number });
                }
                tag::OWNER => {
                    let [kind, number] = field.words::<2>()?;
                    let (kind, number) = (fit_u32(kind, field.tag)?, fit_u32(number, field.tag)?);
                    record.owner = Some(Owner { kind, number });
                }
                tag::PIPE => record.pipe = Some(PipeEnd::read(&field)?),
                tag::SOCKET => record.socket = Some(SocketState::read(&field)?),
                tag::TIME_LIMITS => record.time_limits = TimeLimits::read(&field)?,
                tag::NAME => record.name = field.value,
                tag::PEER_NAME => record.peer_name = field.value,
                tag::PEER => {
                    let words = field.words::<{ Peer::WORDS }>()?;
                    record.peer = Some(Peer::from_words(words, field.tag)?);
                }
                tag::STREAM => record.stream = Some(Stream::read(&field)?),
                tag::PEER_CLOSED if field.yes_or_no()? => record.peer_closed = true,
                tag::PEER_CLOSED => return Err(RecordError::Invalid(field.tag)),
                tag::RECORDS if field.value.len().is_multiple_of(8) => {
                    record.records = Some(field.value);
                }
                tag::RECORDS => return Err(RecordError::Size(field.tag)),
                tag::FLIGHT => {
                    Flight::read(&field)?;
                }
                tag::DATAGRAM => record.datagram = Some(DatagramState::read(&field)?),
                tag::MESSAGE => {
                    Message::read(&field)?;
                }
                tag::WAITING => {
                    Waiting::read(&field)?;
                }
                tag::COUNTER => record.counter = Some(Counter::read(&field)?),
                tag::TIMER => record.timer = Some(Timer::read(&field)?),
                tag::SIGNALS => record.signals = Some(field.u64()?),
                tag::PROCESS => record.process = Some(ProcessTarget::read(&field)?),
                tag::WATCH => {
                    Watch::read(&field)?;
                }
                tag::WATCH_NEXT => record.watch_next = Some(fit_u32(field.u64()?, field.tag)?),
                tag::TERMINAL => record.terminal = Some(Terminal::read(&field)?),
                tag::TERMIOS if field.value.len() == Termios::SIZE => {
                    record.termios = Some(field.value);
                }
                tag::TERMIOS => return Err(RecordError::Size(field.tag)),
                tag::LINE => record.line = Some(Line::read(&field)?),
                tag::MEMORY => record.memory = Some(Memory::read(&field)?),
                tag::LOCK => {
                    Lock::read(&field)?;
                }
                tag::QUEUE_WATCH => {
                    QueueWatch::read(&field)?;
                }
                other => return Err(RecordError::Tag(other)),
            }
            Ok(())
        })?;
        if !token {
            return Err(RecordError::Missing(tag::TOKEN));
        }
        if !kind {
            return Err(RecordError::Missing(tag::KIND));
        }
        if record.peer_closed && record.stream.is_none() {
            return Err(RecordError::Invalid(tag::PEER_CLOSED));
        }
        if record.time_limits != TimeLimits::default() && record.socket.is_none() {
            return Err(RecordError::Invalid(tag::TIME_LIMITS));
        }
        record.check_records()?;
        Ok(record)
    }

    /// Checks that a sequenced packet socket's records are the bytes its
    /// connection holds.
    fn check_records(&self) -> Result<(), RecordError> {
        let Some(records) = self.records else { return Ok(()) };
        let mut lengths = records.as_chunks::<8>().0.iter().map(|word| u64::from_le_bytes(*word));
        // `None` past `u64::MAX`, which no connection holds.
        let sum = lengths.try_fold(0u64, u64::checked_add);
        if self.stream.is_none_or(|stream| Some(stream.bytes) != sum) {
            return Err(RecordError::Invalid(tag::RECORDS));
        }
        Ok(())
    }

    /// The entries of `tag`, which repeats, in order: read once already,
    /// so each is whole.
    fn each(&self, tag: u32) -> impl Iterator<Item = Field<'a>> + 'a {
        read(self.bytes, RecordKind::File)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(move |field| field.tag == tag)
    }

    /// A sequenced packet socket's record lengths, oldest first: none for
    /// another socket, whose bytes are a stream.
    pub fn records(&self) -> Option<impl Iterator<Item = u64> + 'a> {
        let records = self.records?;
        Some(records.as_chunks::<8>().0.iter().map(|word| u64::from_le_bytes(*word)))
    }

    /// The files in flight in the queues the socket reads.
    pub fn flights(&self) -> impl Iterator<Item = Flight<'a>> + 'a {
        self.each(tag::FLIGHT).filter_map(|field| Flight::read(&field).ok())
    }

    /// The datagrams waiting in a datagram socket's queue, oldest first.
    pub fn messages(&self) -> impl Iterator<Item = Message<'a>> + 'a {
        self.each(tag::MESSAGE).filter_map(|field| Message::read(&field).ok())
    }

    /// The connections waiting at a listening socket, in the order
    /// `accept` takes them.
    pub fn waiting(&self) -> impl Iterator<Item = Waiting<'a>> + 'a {
        self.each(tag::WAITING).filter_map(|field| Waiting::read(&field).ok())
    }

    /// A watch file's watches, in order of number.
    pub fn watches(&self) -> impl Iterator<Item = Watch<'a>> + 'a {
        self.each(tag::WATCH).filter_map(|field| Watch::read(&field).ok())
    }

    /// The locks held on the file.
    pub fn locks(&self) -> impl Iterator<Item = Lock> + 'a {
        self.each(tag::LOCK).filter_map(|field| Lock::read(&field).ok())
    }

    /// An event queue's watches.
    pub fn queue_watches(&self) -> impl Iterator<Item = QueueWatch> + 'a {
        self.each(tag::QUEUE_WATCH).filter_map(|field| QueueWatch::read(&field).ok())
    }

    /// How many bytes of the data file the record's queues take, in the
    /// order they are there: a pipe's bytes; a stream socket's bytes, each
    /// waiting connection's, then each datagram's; a terminal's input,
    /// then its output.
    #[must_use]
    pub fn data_size(&self) -> u64 {
        // Each is at most PIPE_SIZE_MAX, as it was read, and a record's
        // length bounds how many there are.
        let stream = self.stream.map_or(0, |stream| stream.bytes);
        let waiting: u64 = self.waiting().map(|waiting| waiting.bytes).sum();
        let messages: u64 = self.messages().map(|message| message.length).sum();
        let line = self.line.map_or(0, |line| line.input + line.output);
        self.pipe.map_or(0, |pipe| pipe.bytes) + stream + waiting + messages + line
    }
}

#[cfg(test)]
mod tests;
