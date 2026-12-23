// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A network socket's record (ADR 0958): a TCP connection, a listening TCP
//! socket with the connections waiting for its `accept`, or a UDP socket,
//! of a network space. The kernel writes it field by field as it describes
//! the socket, and reads it whole ([`SocketRecord::read`]) as
//! radix-network-space(2)'s `restore_socket` makes the socket again, each
//! value checked on its own. What a value is checked against in the live
//! system (the space's addresses, the room in a socket's buffers) the
//! kernel checks as it makes the socket.

use radix_abi::checkpoint::RecordKind;

use crate::tags::socket as tag;
use crate::{Field, RecordError, Writer, each_field, read};

/// What a socket record holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketKind {
    /// A TCP connection.
    Connection,
    /// A listening TCP socket.
    Listener,
    /// A UDP socket, bound or connected or neither.
    Datagram,
}

impl SocketKind {
    /// Its number in a record.
    fn raw(self) -> u64 {
        match self {
            SocketKind::Connection => 0,
            SocketKind::Listener => 1,
            SocketKind::Datagram => 2,
        }
    }

    /// The kind numbered `raw`, if one is.
    fn from_raw(raw: u64) -> Option<SocketKind> {
        match raw {
            0 => Some(SocketKind::Connection),
            1 => Some(SocketKind::Listener),
            2 => Some(SocketKind::Datagram),
            _ => None,
        }
    }
}

/// An IP address, its bytes in network order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Address {
    /// An IPv4 address.
    V4([u8; 4]),
    /// An IPv6 address.
    V6([u8; 16]),
}

/// An address, or none for any, and a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// Its address: none for any.
    pub address: Option<Address>,
    /// Its port: 0 for none yet.
    pub port: u16,
}

impl Endpoint {
    /// Its four words in a record.
    fn words(&self) -> [u64; 4] {
        let (version, bits) = match self.address {
            None => (0, 0),
            Some(Address::V4(octets)) => (4, u128::from(u32::from_be_bytes(octets))),
            Some(Address::V6(octets)) => (6, u128::from_be_bytes(octets)),
        };
        [version, (bits >> 64) as u64, bits as u64, u64::from(self.port)]
    }

    /// The endpoint four words of a record hold, if they hold one.
    fn of(words: &[u64]) -> Option<Endpoint> {
        let &[version, high, low, port] = words else { return None };
        let bits = (u128::from(high) << 64) | u128::from(low);
        let address = match version {
            0 if bits == 0 => None,
            4 => Some(Address::V4(u32::try_from(bits).ok()?.to_be_bytes())),
            6 => Some(Address::V6(bits.to_be_bytes())),
            _ => return None,
        };
        Some(Endpoint { address, port: u16::try_from(port).ok()? })
    }

    /// Writes it as an entry of `tag`.
    pub fn write(&self, writer: &mut Writer<'_>, tag: u32) {
        writer.words(tag, &self.words());
    }

    /// Whether an IPv4 socket may have it: one of no address or an IPv4
    /// one. An IPv6 socket may have any.
    fn fits(&self, v6: bool) -> bool {
        v6 || !matches!(self.address, Some(Address::V6(_)))
    }
}

/// A synchronized TCP connection's state, numbered as Linux numbers them
/// (`TCP_ESTABLISHED` and on). A connection being made, or in TIME-WAIT,
/// is not carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TcpState {
    /// ESTABLISHED.
    Established = 1,
    /// FIN-WAIT-1: its FIN sent, not yet acknowledged.
    FinWait1 = 4,
    /// FIN-WAIT-2: its FIN acknowledged, the remote end's yet to come.
    FinWait2 = 5,
    /// CLOSE-WAIT: the remote end's FIN came, its own not yet sent.
    CloseWait = 8,
    /// LAST-ACK: both FINs went, its own not yet acknowledged.
    LastAck = 9,
    /// CLOSING: both FINs went at once, its own not yet acknowledged.
    Closing = 11,
}

impl TcpState {
    /// The state numbered `raw`, if a connection carried in one.
    fn from_raw(raw: u64) -> Option<TcpState> {
        Some(match raw {
            1 => TcpState::Established,
            4 => TcpState::FinWait1,
            5 => TcpState::FinWait2,
            8 => TcpState::CloseWait,
            9 => TcpState::LastAck,
            11 => TcpState::Closing,
            _ => return None,
        })
    }
}

/// The most bytes one of a connection's two buffers holds: the longest a
/// TCP socket's grow to (ADR 0679).
pub const BUFFER_MAX: u32 = 4 * 1024 * 1024;

/// The words of a [`tag::CONNECTION`] or [`tag::WAITING`] entry.
const CONNECTION_WORDS: usize = 25;

/// A TCP connection, as smoltcp's repair carries it (`tcp::Repair`):
/// sequence numbers are the 32 bits a segment carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connection {
    /// Its state.
    pub state: TcpState,
    /// Its own end, with an address of the remote end's version.
    pub local: Endpoint,
    /// The remote end.
    pub remote: Endpoint,
    /// The first octet sent and not acknowledged (SND.UNA).
    pub send_unacknowledged: u32,
    /// The next octet to send (SND.NXT).
    pub send_next: u32,
    /// The sequence number of the first octet it has to read.
    pub receive_first: u32,
    /// The last acknowledgement number it sent, if any.
    pub ack_sent: Option<u32>,
    /// The window field that went with it.
    pub window_sent: u16,
    /// The scale of the windows it sends (RFC 7323).
    pub window_shift: u8,
    /// The scale of the remote end's windows, if it scales them.
    pub remote_window_scale: Option<u8>,
    /// The window the remote end offers, scaled.
    pub remote_window: u32,
    /// Whether the remote end takes SACK blocks.
    pub remote_has_sack: bool,
    /// The most octets the remote end takes in a segment.
    pub remote_mss: u16,
    /// The timestamp it sends now, if it sends them.
    pub timestamp: Option<u32>,
    /// The last timestamp the remote end sent: 0 for none.
    pub remote_timestamp: u32,
    /// The bytes it has to read, first in the data file.
    pub receive_len: u32,
    /// The bytes it has to send or have acknowledged, after them.
    pub send_len: u32,
}

impl Connection {
    /// Writes it as an entry of `tag`: [`tag::CONNECTION`] or
    /// [`tag::WAITING`].
    pub fn write(&self, writer: &mut Writer<'_>, tag: u32) {
        let [l0, l1, l2, l3] = self.local.words();
        let [r0, r1, r2, r3] = self.remote.words();
        let words: [u64; CONNECTION_WORDS] = [
            self.state as u64,
            l0,
            l1,
            l2,
            l3,
            r0,
            r1,
            r2,
            r3,
            u64::from(self.send_unacknowledged),
            u64::from(self.send_next),
            u64::from(self.receive_first),
            u64::from(self.ack_sent.is_some()),
            u64::from(self.ack_sent.unwrap_or(0)),
            u64::from(self.window_sent),
            u64::from(self.window_shift),
            self.remote_window_scale.map_or(0, |scale| u64::from(scale) + 1),
            u64::from(self.remote_window),
            u64::from(self.remote_has_sack),
            u64::from(self.remote_mss),
            u64::from(self.timestamp.is_some()),
            u64::from(self.timestamp.unwrap_or(0)),
            u64::from(self.remote_timestamp),
            u64::from(self.receive_len),
            u64::from(self.send_len),
        ];
        writer.words(tag, &words);
    }

    /// The connection an entry holds, each value checked: a state that is
    /// carried, two ends of one version with addresses and ports, numbers
    /// that fit, window scales of at most 14, and no more bytes than its
    /// buffers hold.
    fn read(field: &Field<'_>) -> Result<Connection, RecordError> {
        let words = field.words::<CONNECTION_WORDS>()?;
        let invalid = RecordError::Invalid(field.tag);
        let word32 = |at: usize| u32::try_from(words[at]).map_err(|_| invalid);
        let buffer = |at: usize| word32(at).ok().filter(|&len| len <= BUFFER_MAX).ok_or(invalid);
        let yes = |at: usize| match words[at] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid),
        };
        let state = TcpState::from_raw(words[0]).ok_or(invalid)?;
        let local = Endpoint::of(&words[1..5]).ok_or(invalid)?;
        let remote = Endpoint::of(&words[5..9]).ok_or(invalid)?;
        let one_version = matches!(
            (local.address, remote.address),
            (Some(Address::V4(_)), Some(Address::V4(_)))
                | (Some(Address::V6(_)), Some(Address::V6(_)))
        );
        if !one_version || local.port == 0 || remote.port == 0 {
            return Err(invalid);
        }
        let (has_ack, ack) = (yes(12)?, word32(13)?);
        let (has_timestamp, timestamp) = (yes(20)?, word32(21)?);
        let window_shift = u8::try_from(words[15]).ok().filter(|&shift| shift <= 14);
        let remote_window_scale = match words[16] {
            0 => None,
            scale @ 1..=15 => Some(scale as u8 - 1),
            _ => return Err(invalid),
        };
        let remote_mss = u16::try_from(words[19]).ok().filter(|&mss| mss > 0);
        if (!has_ack && ack != 0) || (!has_timestamp && timestamp != 0) {
            return Err(invalid);
        }
        Ok(Connection {
            state,
            local,
            remote,
            send_unacknowledged: word32(9)?,
            send_next: word32(10)?,
            receive_first: word32(11)?,
            ack_sent: has_ack.then_some(ack),
            window_sent: u16::try_from(words[14]).map_err(|_| invalid)?,
            window_shift: window_shift.ok_or(invalid)?,
            remote_window_scale,
            remote_window: word32(17)?,
            remote_has_sack: yes(18)?,
            remote_mss: remote_mss.ok_or(invalid)?,
            timestamp: has_timestamp.then_some(timestamp),
            remote_timestamp: word32(22)?,
            receive_len: buffer(23)?,
            send_len: buffer(24)?,
        })
    }

    /// Whether an IPv4 socket may have it, as [`Endpoint`]'s.
    fn fits(&self, v6: bool) -> bool {
        self.local.fits(v6)
    }

    /// The bytes of it in the data file.
    pub fn data_len(&self) -> u64 {
        u64::from(self.receive_len) + u64::from(self.send_len)
    }
}

/// The words of an [`tag::OPTIONS`] entry.
const OPTIONS_WORDS: usize = 22;

/// The most seconds TCP_KEEPIDLE and TCP_KEEPINTVL take, and the most
/// probes TCP_KEEPCNT takes, as on Linux.
const KEEP_SECS_MAX: u64 = 32_767;
const KEEP_COUNT_MAX: u64 = 127;

/// A socket's options, as radix-file(2)'s `socket_option` sets them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// SO_REUSEADDR.
    pub reuse_address: bool,
    /// SO_REUSEPORT.
    pub reuse_port: bool,
    /// SO_KEEPALIVE.
    pub keep_alive: bool,
    /// TCP_KEEPIDLE: 1 to 32,767.
    pub keep_idle_secs: u16,
    /// TCP_KEEPINTVL: 1 to 32,767.
    pub keep_interval_secs: u16,
    /// TCP_KEEPCNT: 1 to 127.
    pub keep_count: u8,
    /// TCP_NODELAY.
    pub no_delay: bool,
    /// TCP_QUICKACK.
    pub quick_ack: bool,
    /// SO_BROADCAST.
    pub broadcast: bool,
    /// IP_TTL: 1 or more.
    pub time_to_live: u8,
    /// SO_RCVTIMEO: 0 for none.
    pub receive_timeout_ns: u64,
    /// SO_SNDTIMEO: 0 for none.
    pub send_timeout_ns: u64,
    /// SO_BINDTODEVICE, by the interface's number: 0 for none.
    pub device: u32,
    /// IPV6_V6ONLY.
    pub v6_only: bool,
    /// IP_MULTICAST_IF, by the interface's number: 0 for the routes'.
    pub multicast_interface: u32,
    /// IP_MULTICAST_TTL.
    pub multicast_hops: u8,
    /// IP_MULTICAST_LOOP.
    pub multicast_loop: bool,
    /// IP_PKTINFO.
    pub packet_info: bool,
    /// IP_RECVERR.
    pub receive_errors: bool,
    /// IP_TOS.
    pub type_of_service: u8,
    /// SO_LINGER, as radix-file(2)'s `linger` option has it.
    pub linger: u32,
    /// SO_OOBINLINE.
    pub out_of_band_inline: bool,
}

impl Options {
    /// Writes them as the [`tag::OPTIONS`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let words: [u64; OPTIONS_WORDS] = [
            u64::from(self.reuse_address),
            u64::from(self.reuse_port),
            u64::from(self.keep_alive),
            u64::from(self.keep_idle_secs),
            u64::from(self.keep_interval_secs),
            u64::from(self.keep_count),
            u64::from(self.no_delay),
            u64::from(self.quick_ack),
            u64::from(self.broadcast),
            u64::from(self.time_to_live),
            self.receive_timeout_ns,
            self.send_timeout_ns,
            u64::from(self.device),
            u64::from(self.v6_only),
            u64::from(self.multicast_interface),
            u64::from(self.multicast_hops),
            u64::from(self.multicast_loop),
            u64::from(self.packet_info),
            u64::from(self.receive_errors),
            u64::from(self.type_of_service),
            u64::from(self.linger),
            u64::from(self.out_of_band_inline),
        ];
        writer.words(tag::OPTIONS, &words);
    }

    /// The options an [`tag::OPTIONS`] entry holds, each in the range its
    /// option takes.
    fn read(field: &Field<'_>) -> Result<Options, RecordError> {
        let words = field.words::<OPTIONS_WORDS>()?;
        let invalid = RecordError::Invalid(field.tag);
        let yes = |at: usize| match words[at] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid),
        };
        let within = |at: usize, max: u64| {
            (1..=max).contains(&words[at]).then_some(words[at]).ok_or(invalid)
        };
        let byte = |at: usize| u8::try_from(words[at]).map_err(|_| invalid);
        let word32 = |at: usize| u32::try_from(words[at]).map_err(|_| invalid);
        // Each fits: checked by `within` against a maximum that does.
        Ok(Options {
            reuse_address: yes(0)?,
            reuse_port: yes(1)?,
            keep_alive: yes(2)?,
            keep_idle_secs: within(3, KEEP_SECS_MAX)? as u16,
            keep_interval_secs: within(4, KEEP_SECS_MAX)? as u16,
            keep_count: within(5, KEEP_COUNT_MAX)? as u8,
            no_delay: yes(6)?,
            quick_ack: yes(7)?,
            broadcast: yes(8)?,
            time_to_live: within(9, u64::from(u8::MAX))? as u8,
            receive_timeout_ns: words[10],
            send_timeout_ns: words[11],
            device: word32(12)?,
            v6_only: yes(13)?,
            multicast_interface: word32(14)?,
            multicast_hops: byte(15)?,
            multicast_loop: yes(16)?,
            packet_info: yes(17)?,
            receive_errors: yes(18)?,
            type_of_service: byte(19)?,
            linger: word32(20)?,
            out_of_band_inline: yes(21)?,
        })
    }
}

/// Writes what a socket is as the [`tag::SOCKET`] entry: its kind, whether
/// it is an IPv6 socket, and whether it is shut for reading and for
/// writing.
pub fn write_socket(
    writer: &mut Writer<'_>,
    kind: SocketKind,
    v6: bool,
    shut_read: bool,
    shut_write: bool,
) {
    writer.words(
        tag::SOCKET,
        &[kind.raw(), u64::from(v6), u64::from(shut_read), u64::from(shut_write)],
    );
}

/// A socket record, read and checked.
#[derive(Clone, Copy, Debug)]
pub struct SocketRecord<'a> {
    /// The record, for the connections that wait.
    bytes: &'a [u8],
    /// What it is.
    pub kind: SocketKind,
    /// Whether it is an IPv6 socket.
    pub v6: bool,
    /// Whether it is shut for reading.
    pub shut_read: bool,
    /// Whether it is shut for writing.
    pub shut_write: bool,
    /// The endpoint it is bound to, if it is.
    pub local: Option<Endpoint>,
    /// The endpoint a UDP socket is connected to, if it is.
    pub peer: Option<Endpoint>,
    /// Its options, if the record has them: a new socket's otherwise.
    pub options: Option<Options>,
    /// A connection's state.
    pub connection: Option<Connection>,
    /// Whether a connection holds its port in the space's tables.
    pub own_port: bool,
    /// A listening socket's backlog.
    pub backlog: u32,
    /// How many connections wait at a listening socket.
    pub waiting_count: usize,
}

impl<'a> SocketRecord<'a> {
    /// Reads the socket record at the start of `bytes`, checking each value
    /// as [`Connection`] and [`Options`] say, and that it has the fields
    /// its kind has and no other: a connection its [`tag::CONNECTION`]
    /// alone of the endpoints, and only it [`tag::OWN_PORT`]; a listening
    /// socket its [`tag::LOCAL`] and [`tag::BACKLOG`], and only it
    /// [`tag::WAITING`] connections; an IPv4 socket's addresses are IPv4
    /// ones.
    ///
    /// # Errors
    ///
    /// What makes the bytes no socket record, a field of the wrong size, one
    /// twice, [`RecordError::Missing`] without a field its kind needs, and
    /// [`RecordError::Invalid`] for a value a restore refuses or a field
    /// its kind has not.
    pub fn read(bytes: &'a [u8]) -> Result<SocketRecord<'a>, RecordError> {
        let mut record = SocketRecord {
            bytes,
            kind: SocketKind::Datagram,
            v6: false,
            shut_read: false,
            shut_write: false,
            local: None,
            peer: None,
            options: None,
            connection: None,
            own_port: false,
            backlog: 0,
            waiting_count: 0,
        };
        let (mut has_socket, mut has_backlog, mut has_own_port) = (false, false, false);
        each_field(bytes, RecordKind::Socket, |field| {
            let invalid = RecordError::Invalid(field.tag);
            match field.tag {
                tag::SOCKET => {
                    let [kind, v6, shut_read, shut_write] = field.words::<4>()?;
                    let yes = |word: u64| match word {
                        0 => Ok(false),
                        1 => Ok(true),
                        _ => Err(invalid),
                    };
                    record.kind = SocketKind::from_raw(kind).ok_or(invalid)?;
                    record.v6 = yes(v6)?;
                    record.shut_read = yes(shut_read)?;
                    record.shut_write = yes(shut_write)?;
                    has_socket = true;
                }
                tag::LOCAL => {
                    record.local = Some(Endpoint::of(&field.words::<4>()?).ok_or(invalid)?);
                }
                tag::PEER => {
                    let peer = Endpoint::of(&field.words::<4>()?).ok_or(invalid)?;
                    if peer.address.is_none() || peer.port == 0 {
                        return Err(invalid);
                    }
                    record.peer = Some(peer);
                }
                tag::OPTIONS => record.options = Some(Options::read(&field)?),
                tag::CONNECTION => record.connection = Some(Connection::read(&field)?),
                tag::BACKLOG => {
                    record.backlog = field.u32()?;
                    if record.backlog == 0 {
                        return Err(invalid);
                    }
                    has_backlog = true;
                }
                tag::WAITING => {
                    Connection::read(&field)?;
                    record.waiting_count += 1;
                }
                tag::OWN_PORT => {
                    record.own_port = field.yes_or_no()?;
                    has_own_port = true;
                }
                other => return Err(RecordError::Tag(other)),
            }
            Ok(())
        })?;
        if !has_socket {
            return Err(RecordError::Missing(tag::SOCKET));
        }
        record.check(has_backlog, has_own_port)?;
        Ok(record)
    }

    /// Checks that it has the fields its kind has and no other, and that
    /// an IPv4 socket's addresses are IPv4 ones.
    fn check(&self, has_backlog: bool, has_own_port: bool) -> Result<(), RecordError> {
        let fits = |endpoint: Option<Endpoint>| endpoint.is_none_or(|ends| ends.fits(self.v6));
        if !fits(self.local) {
            return Err(RecordError::Invalid(tag::LOCAL));
        }
        if !fits(self.peer) {
            return Err(RecordError::Invalid(tag::PEER));
        }
        let waits = self.waiting_count > 0;
        match self.kind {
            SocketKind::Connection => {
                let connection = self.connection.ok_or(RecordError::Missing(tag::CONNECTION))?;
                let extra = [
                    (self.local.is_some(), tag::LOCAL),
                    (self.peer.is_some(), tag::PEER),
                    (has_backlog, tag::BACKLOG),
                    (waits, tag::WAITING),
                ];
                if let Some(&(_, tag)) = extra.iter().find(|(has, _)| *has) {
                    return Err(RecordError::Invalid(tag));
                }
                if !connection.fits(self.v6) {
                    return Err(RecordError::Invalid(tag::CONNECTION));
                }
            }
            SocketKind::Listener => {
                if self.local.is_none() {
                    return Err(RecordError::Missing(tag::LOCAL));
                }
                if !has_backlog {
                    return Err(RecordError::Missing(tag::BACKLOG));
                }
                if self.peer.is_some() {
                    return Err(RecordError::Invalid(tag::PEER));
                }
                if self.connection.is_some() {
                    return Err(RecordError::Invalid(tag::CONNECTION));
                }
                if has_own_port {
                    return Err(RecordError::Invalid(tag::OWN_PORT));
                }
                if self.waiting().any(|waiting| !waiting.fits(self.v6)) {
                    return Err(RecordError::Invalid(tag::WAITING));
                }
            }
            SocketKind::Datagram => {
                let extra = [
                    (self.connection.is_some(), tag::CONNECTION),
                    (has_backlog, tag::BACKLOG),
                    (waits, tag::WAITING),
                    (has_own_port, tag::OWN_PORT),
                ];
                if let Some(&(_, tag)) = extra.iter().find(|(has, _)| *has) {
                    return Err(RecordError::Invalid(tag));
                }
            }
        }
        Ok(())
    }

    /// Whether it holds an established connection: its own, or one that
    /// waits at a listening socket.
    pub fn holds_connections(&self) -> bool {
        self.connection.is_some() || self.waiting_count > 0
    }

    /// The connections that wait at a listening socket, in the order
    /// `accept` takes them.
    pub fn waiting(&self) -> impl Iterator<Item = Connection> + 'a {
        read(self.bytes, RecordKind::Socket)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|field| field.tag == tag::WAITING)
            .filter_map(|field| Connection::read(&field).ok())
    }

    /// The bytes of it in the data file: a connection's, or those of the
    /// connections that wait.
    pub fn data_len(&self) -> u64 {
        let own = self.connection.map_or(0, |connection| connection.data_len());
        self.waiting().fold(own, |len, waiting| len.saturating_add(waiting.data_len()))
    }
}

#[cfg(test)]
mod tests;
