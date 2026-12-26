// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Network sockets (Phase 12, ADR 0183): TCP's stream sockets and UDP's
//! datagram sockets, over IPv4 and IPv6, on the kernel's stack
//! (`crate::net`).
//!
//! A socket is of one family, as POSIX's are: AF_INET's take IPv4 alone;
//! AF_INET6's take IPv6, and IPv4 too unless they are IPV6_V6ONLY, its
//! machines' addresses shown to them IPv4-mapped (::ffff:10.0.2.2), as on
//! Linux (ADR 0332). A socket on any address is kept to its version of
//! IP on each interface, so that one of IPv4's takes no IPv6 connection.
//!
//! A program makes one from a network capability (radix-network(2)'s
//! `socket`), and binds and connects it through one (radix-file(2)'s
//! `bind_address` and `connect_address`), whose rights and ports the
//! caller checks before it comes here: [`Authority`] is what it found.
//! Like the other sockets, a network socket is a node on the pipes'
//! detached filesystem, so its descriptions are copied, passed and
//! inherited as theirs are.
//!
//! A socket is smoltcp's sockets, its [`Part`]s, one on each interface it
//! is on: a connected stream socket's one on the interface its connection
//! goes through; a datagram socket's one on each interface its address is
//! on, every one when it is bound to any address. A listening socket has
//! a pool of smoltcp sockets on each such interface ([`ListenPool`], ADR
//! 0494), each of which becomes a connection when one comes, for `accept`
//! to take: the interface makes more listen after each poll, up to the
//! socket's backlog, and a SYN that comes faster waits for its peer to
//! send it again rather than being refused. Each part's memory is lent
//! to smoltcp and comes back when it is taken out (`net::memory`). A
//! socket bound to an interface (SO_BINDTODEVICE, ADR 0190) is on that
//! one alone, and sends through it; on one with no IPv4 address, a
//! datagram goes from 0.0.0.0, as a DHCP client's does. A link-local
//! IPv6 address is on every card's network: the scope a program gives
//! with it, an interface's number, says which, as sockaddr_in6's
//! sin6_scope_id does.
//!
//! A call that cannot go on waits for networking's count of changes to
//! move (`net::generation`), then looks again; the interfaces' threads
//! move it after a poll that may have changed what a socket can do.
//!
//! A socket that is closed takes its parts out of their stacks, all but
//! a stream socket's connection that has not ended: that one is closed,
//! its FIN sent, and left to its interface as an orphan (`net::Orphan`),
//! which goes once the connection has, or is reset after a minute. A
//! connection with bytes no one read is reset at the close instead, after
//! what the program wrote, and an orphan that receives bytes is reset
//! then, as on Linux.
//!
//! A datagram socket joins multicast groups on one interface each
//! (`socket_group`, ADR 0336): its part there takes the group's
//! datagrams, and the interface joins the group while any socket has. Its
//! datagrams to a group go out through the interface IP_MULTICAST_IF
//! names, or the one it is bound to, or the one the routes say. Datagram
//! sockets that set SO_REUSEADDR or SO_REUSEPORT share their port, and a
//! datagram to a group or a broadcast address reaches each of them.
//!
//! A ping socket (ADR 0336) sends ICMP or ICMPv6 echo requests and takes
//! the replies, as Linux's do: its parts are smoltcp's ICMP sockets,
//! bound to the echo identifier it holds as a datagram socket holds a
//! port, each made on the interface its first request through it goes
//! out of.
//!
//! A datagram or ping socket that asked for errors (IP_RECVERR), or is
//! connected, hears the ICMP and ICMPv6 errors about what it sent (ADR
//! 0345, `net::errors`): one that asked keeps them for `receive_error`,
//! and its next send or receive fails with each, once; one that did not
//! hears only those that say its other end cannot be reached at all. Each
//! datagram and echo request goes with the hop limit the socket had when
//! it was sent, for traceroute(8) and mtr(8).
//!
//! A socket of a network space is checkpointed and made again as
//! [`checkpoint`] says (ADR 0958).

mod checkpoint;
mod grown;

pub use checkpoint::restore;
pub use grown::look as look_at_long_buffers;

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::any::Any;
use core::iter;
use core::ops::{Deref, DerefMut};
use core::task::Waker;

use radix_abi::Status;
use radix_abi::errors::{File, Kernel};
use radix_abi::file::SocketOption;
use radix_abi::network::{Address, AddressFamily, SocketError, SocketType};
use radix_abi::process::PipeFlags;
use radix_cap::{ObjectKind, Rights, SlotRef};
use radix_klog::warn;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_net::Stack;
use radix_net::peers::Peers;
use radix_net::ports::Ranges;
use radix_net::smoltcp::iface::SocketHandle;
use radix_net::smoltcp::socket::{icmp, tcp, udp};
use radix_net::smoltcp::time::Duration;
use radix_net::smoltcp::wire::{IpAddress, IpEndpoint, IpListenEndpoint};
use radix_net::subnet::{self, GatewayWay};
use radix_net::{
    Across, BUFFERS_MOST, Buffer, ConnectError, IpVersion, Ipv4Address, Ipv6Address, OtherEnd,
    TcpMemory,
};
use radix_sync::{Mutex, MutexGuard, Once};
use radix_vfs::mount::Location;
use radix_vfs::{In, Kind as NodeKind, Node, NodeRef, Out, Stat, mem, next_id};

use super::{Description, FileObject, FileRef, pipe};
use crate::net::errors::{self, Heard, Sink, Watch};
use crate::net::firewall::{self, Listener, Listening, Owner};
use crate::net::memory::{self, PingLeases, TcpLeases, UdpLeases};
use crate::net::ports::{self, Held, Protocol, Tables, TablesRef, Versions};
use crate::net::space::{self, CountersRef, Entry, Routed, SpaceRef, Where};
use crate::net::waiters::{Waiters, Wakers, Way};
use crate::net::{self, Card, Interface, InterfaceRef, Orphan};
use crate::sched;
use crate::user::posix::poll::{self, Polled};
use crate::user::posix::signal::{Restart, interrupted};

/// The smoltcp sockets a listening socket keeps listening on each
/// interface, room allowing, and as many again as SYNs it held while it
/// had none (ADR 0494).
const POOL: usize = 4;
/// The most connections a listening socket holds on each interface, being
/// made or waiting for `accept`, whatever its backlog: each has its
/// buffers (ADR 0494).
const WAITING_MAX: usize = 128;
/// How long a listening socket keeps listening on the sockets it made for
/// SYNs it held, for those SYNs to come again: past the third time a
/// Linux peer sends one, 1, 3 and 7 seconds after the first.
const HELD_NS: u64 = 15_000_000_000;
/// How long a connection has to be made.
const CONNECT_NS: u64 = 60_000_000_000;
/// How long a connection waits for an answer to what it sent before it
/// is reset, as Linux's tcp_retries2 gives about.
const ANSWER_SECS: u64 = 900;
/// How long a connection with keep_alive is quiet before it is probed,
/// how long apart the probes go when unanswered, and how many before it
/// is reset, to begin with: Linux's defaults (TCP_KEEPIDLE,
/// TCP_KEEPINTVL and TCP_KEEPCNT).
const KEEP_IDLE_SECS: u16 = 7200;
const KEEP_INTERVAL_SECS: u16 = 75;
const KEEP_COUNT: u8 = 9;
/// The most seconds TCP_KEEPIDLE and TCP_KEEPINTVL take, and probes
/// TCP_KEEPCNT takes, as on Linux.
const KEEP_SECS_MAX: u64 = 32_767;
const KEEP_COUNT_MAX: u64 = 127;
/// How long a connection may wait to acknowledge what came, for an
/// answer to carry the acknowledgement, unless TCP_QUICKACK is set or it
/// is on a loopback link: smoltcp's default.
const ACK_DELAY_MS: u64 = 10;
/// The linger option's value for SO_LINGER's 0 seconds: its close resets
/// the connection (ADR 0496).
const LINGER_RESET: u32 = 1;
/// The bytes of an IPv4 header and a UDP header, which a datagram's
/// interface's MTU holds with it; and of an IPv6 header and a UDP header.
const UDP_HEADERS: usize = 28;
const UDP_HEADERS_IPV6: usize = 48;
/// The bytes of a TCP segment's IPv4 and TCP headers, with the timestamps
/// option every segment carries; and over IPv6. What a space's place
/// counts for each packet besides its payload (ADR 0943).
const TCP_HEADERS: usize = 52;
const TCP_HEADERS_IPV6: usize = 72;
/// The bytes a datagram socket's first copy of a datagram has room for, at
/// least: a DNS query's, say.
const BOUNCE_FIRST: usize = 512;
/// The most multicast groups a datagram socket joins, as Linux's
/// IP_MAX_MEMBERSHIPS.
const MEMBERSHIPS_MAX: usize = udp::GROUPS_MAX;
/// The bytes of an IPv4 header and an IPv6 header, which a ping's
/// interface's MTU holds with it.
const IPV4_HEADER: usize = 20;
const IPV6_HEADER: usize = 40;
/// The first bytes of ICMP's and ICMPv6's echo requests and replies:
/// their types, and the bytes of their headers.
const ECHO_REQUEST: u8 = 8;
const ECHO_REPLY: u8 = 0;
const ECHO_REQUEST_V6: u8 = 128;
const ECHO_REPLY_V6: u8 = 129;
const ECHO_HEADER: usize = 8;

/// What a network socket carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// TCP's stream of bytes.
    Stream,
    /// UDP's datagrams.
    Datagram,
    /// ICMP's or ICMPv6's echo requests and replies (ADR 0336).
    Ping,
}

impl Kind {
    fn protocol(self) -> Protocol {
        match self {
            Kind::Stream => Protocol::Tcp,
            Kind::Datagram => Protocol::Udp,
            Kind::Ping => Protocol::Ping,
        }
    }
}

/// What a network capability lets its holder do: its rights, and its
/// range of ports; or what a network space's sockets may use of the
/// machine, which the capabilities in its maker's network slots allow
/// together: their rights, and the range of each that has the receive
/// right (ADR 0638).
#[derive(Clone, Copy, Debug)]
pub struct Authority {
    pub rights: Rights,
    pub ports: Ranges,
}

impl Authority {
    /// Whether it has the receive right for `port`.
    pub fn receives_on(&self, port: u16) -> bool {
        self.rights.contains(Rights::RECEIVE) && self.ports.has(port)
    }
}

/// An address and a port; no address is any.
pub type Endpoint = (Option<IpAddress>, u16);

/// An address and a port to connect or send to, or that sent.
pub type Peer = (IpAddress, u16);

/// What a receive took.
#[derive(Clone, Copy, Debug)]
pub struct Received {
    /// How many bytes.
    pub count: usize,
    /// Where they came from.
    pub from: Option<Peer>,
    /// The interface they came by, by its number; a stream socket's
    /// peer's, for a link-local one.
    pub scope: u32,
    /// Where a datagram went: the address of this machine's, or the
    /// group, it was sent to.
    pub to: Option<IpAddress>,
    /// A datagram's whole size, of which `count` bytes had room: those
    /// bytes' count for a stream.
    pub size: usize,
}

impl Received {
    fn of(count: usize, from: Option<Peer>, scope: u32) -> Received {
        Received { count, from, scope, to: None, size: count }
    }
}

/// An address and port as a program gave it, radix-network(2)'s Address:
/// of its family, an IPv4-mapped one as it is.
#[derive(Clone, Copy, Debug)]
pub struct Given {
    v6: bool,
    ip: IpAddress,
    port: u16,
    scope: u32,
}

impl Given {
    /// Its address, an IPv4-mapped one as the IPv4 address it maps.
    pub fn ip(&self) -> IpAddress {
        match self.ip {
            IpAddress::Ipv6(ip) => ip.to_ipv4_mapped().map_or(self.ip, IpAddress::Ipv4),
            v4 => v4,
        }
    }

    /// Its port.
    pub fn port(&self) -> u16 {
        self.port
    }
}

/// What `bytes`, an Address, says.
pub fn given_of(bytes: &[u8; Address::SIZE]) -> Result<Given, Status> {
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let v6 = match AddressFamily::from_raw(word(Address::OFFSET_FAMILY)) {
        Some(AddressFamily::Ipv4) => false,
        Some(AddressFamily::Ipv6) => true,
        None => return Err(Kernel::InvalidArgument.status(0)),
    };
    let port = u16::from_le_bytes([bytes[Address::OFFSET_PORT], bytes[Address::OFFSET_PORT + 1]]);
    let at = Address::OFFSET_IP;
    let ip = if v6 {
        let mut octets = [0u8; 16];
        octets.copy_from_slice(&bytes[at..at + 16]);
        IpAddress::Ipv6(Ipv6Address::from(octets))
    } else {
        IpAddress::Ipv4(Ipv4Address::new(bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]))
    };
    Ok(Given { v6, ip, port, scope: word(Address::OFFSET_SCOPE) })
}

/// `endpoint` as an Address's bytes, for a socket of IPv6 when `v6`: an
/// IPv4 address mapped. `scope` goes with a link-local IPv6 address.
pub fn address_of(endpoint: Endpoint, v6: bool, scope: u32) -> [u8; Address::SIZE] {
    let mut bytes = [0; Address::SIZE];
    let family = if v6 { AddressFamily::Ipv6 } else { AddressFamily::Ipv4 };
    bytes[Address::OFFSET_FAMILY..Address::OFFSET_FAMILY + 4]
        .copy_from_slice(&family.raw().to_le_bytes());
    bytes[Address::OFFSET_PORT..Address::OFFSET_PORT + 2]
        .copy_from_slice(&endpoint.1.to_le_bytes());
    let at = Address::OFFSET_IP;
    match (endpoint.0, v6) {
        (Some(IpAddress::Ipv4(ip)), false) => bytes[at..at + 4].copy_from_slice(&ip.octets()),
        (Some(IpAddress::Ipv4(ip)), true) => {
            bytes[at..at + 16].copy_from_slice(&ip.to_ipv6_mapped().octets());
        }
        (Some(IpAddress::Ipv6(ip)), _) => {
            bytes[at..at + 16].copy_from_slice(&ip.octets());
            if radix_net::ipv6::link_local(&ip) {
                bytes[Address::OFFSET_SCOPE..Address::OFFSET_SCOPE + 4]
                    .copy_from_slice(&scope.to_le_bytes());
            }
        }
        (None, _) => {}
    }
    bytes
}

/// What `heard` says, as radix-network(2)'s SocketError, for a socket of
/// IPv6 if `v6`: its addresses IPv4-mapped for an IPv4 error, as on
/// Linux.
pub fn error_report(heard: &Heard, v6: bool) -> [u8; SocketError::SIZE] {
    let report = &heard.report;
    let mut bytes = [0; SocketError::SIZE];
    // Linux's SO_EE_ORIGIN_ICMP and SO_EE_ORIGIN_ICMP6.
    bytes[SocketError::OFFSET_ORIGIN] = if report.is_v6() { 3 } else { 2 };
    bytes[SocketError::OFFSET_KIND] = report.kind;
    bytes[SocketError::OFFSET_CODE] = report.code;
    bytes[SocketError::OFFSET_INFO..SocketError::OFFSET_INFO + 4]
        .copy_from_slice(&report.info.to_le_bytes());
    bytes[SocketError::OFFSET_ERROR..SocketError::OFFSET_ERROR + 8]
        .copy_from_slice(&heard.error.0.to_le_bytes());
    let offender = address_of((Some(report.offender), 0), v6, heard.interface);
    let at = SocketError::OFFSET_OFFENDER;
    bytes[at..at + Address::SIZE].copy_from_slice(&offender);
    let destination = address_of((Some(report.remote), report.remote_port), v6, heard.interface);
    let at = SocketError::OFFSET_DESTINATION;
    bytes[at..at + Address::SIZE].copy_from_slice(&destination);
    bytes
}

/// The memory of a part, lent.
enum Leases {
    Tcp(TcpLeases),
    Udp(UdpLeases),
    Ping(PingLeases),
}

/// One of smoltcp's sockets, of a network socket's, on one interface.
struct Part {
    interface: InterfaceRef,
    handle: SocketHandle,
    leases: Leases,
    /// Where a connection's other end was last found on its interface,
    /// when it is a socket of the same one (ADR 0186).
    other: OtherEnd,
    /// The port a part of a space's socket holds in the machine's tables,
    /// when it is on a machine stack, for what goes out through it
    /// (ADR 0638).
    held: Option<Held>,
    /// The gateway's address that a datagram that comes from the machine
    /// to a part that serves the gateway shows as from.
    shows: Option<IpAddress>,
    /// The address the part's socket is bound to, when it is on a segment's
    /// stack, where it holds one address of the space's two.
    bound: Option<IpAddress>,
    /// Before when it asks for no longer buffer, as it got none ([`grown`]).
    grows_at_ns: u64,
    /// The pool it came from, if a pool's: its [`ListenPool::id`].
    pool: u64,
    /// The publication it serves, if one (ADR 0638): its [`Entry::id`].
    publish: u64,
    /// The counters of the space's place it carries the packets of, if
    /// it is a space's on a segment or out through the machine (ADR 0943).
    counters: Option<CountersRef>,
}

impl Part {
    /// A part on `interface`, of the smoltcp socket `handle` with
    /// `leases`.
    fn new(interface: InterfaceRef, handle: SocketHandle, leases: Leases) -> Part {
        Part {
            interface,
            handle,
            leases,
            other: OtherEnd::default(),
            held: None,
            shows: None,
            bound: None,
            grows_at_ns: 0,
            pool: 0,
            publish: 0,
            counters: None,
        }
    }

    /// Counts `packets` of `bytes` in all, sent (`sent`) or received
    /// through the space's place the part carries the packets of (ADR
    /// 0943).
    fn count(&self, sent: bool, (packets, bytes): (u64, u64)) {
        match &self.counters {
            Some(counters) if sent => counters.sent(packets, bytes),
            Some(counters) => counters.received(packets, bytes),
            None => {}
        }
    }

    /// Whether it carries what goes by `way`: on its stack, serving the
    /// gateway if the way does and the publication the way answers, and
    /// for the address of the way's version if it is bound to one.
    fn serves(&self, way: &Egress) -> bool {
        self.interface.is(&way.interface)
            && self.shows == way.gateway
            && way.answers.is_none_or(|publication| publication == self.publish)
            && self.bound.is_none_or(|bound| {
                matches!(
                    (bound, way.to.0),
                    (IpAddress::Ipv4(_), IpAddress::Ipv4(_))
                        | (IpAddress::Ipv6(_), IpAddress::Ipv6(_))
                )
            })
    }

    /// `from`, a datagram's sender, as the program sees it: the gateway for
    /// the machine's addresses when the part serves the gateway.
    fn seen(&self, from: Peer) -> Peer {
        match self.shows {
            Some(gateway) if carried_from(from.0) => (gateway, from.1),
            _ => from,
        }
    }
}

/// Where a packet of a space's socket bound to `port`, if it is bound,
/// to `to` goes through `place`, a place on a LAN segment (ADR 0944): on
/// its port's stack, from its address of `to`'s version. One with no IPv4
/// address yet sends from a DHCP client's port to a DHCP server's alone,
/// from 0.0.0.0, until its lease comes; none sends to a group, or to a
/// loopback address, which is no place's of the network.
fn on_lan(place: &Where, port: Option<u16>, to: Peer) -> Result<Egress, Status> {
    let unreachable = status(Kernel::Unreachable);
    if to.0.is_multicast() || to.0.is_unspecified() || subnet::is_loopback(to.0) {
        return Err(unreachable);
    }
    let from = match to.0 {
        IpAddress::Ipv4(_) if !place.has_v4() => {
            if port != Some(space::DHCP_CLIENT_PORT) || to.1 != space::DHCP_SERVER_PORT {
                return Err(unreachable);
            }
            IpAddress::Ipv4(Ipv4Address::UNSPECIFIED)
        }
        IpAddress::Ipv6(_) if !place.has_v6() => return Err(unreachable),
        _ => place.address_for(to.0),
    };
    Ok(Egress {
        interface: InterfaceRef::Space(place.interface.clone()),
        to,
        outside: false,
        gateway: None,
        from: Some(from),
        answers: None,
        // Its port's stack counts its frames.
        counters: None,
    })
}

/// Whether `address` is where the gateway carries what is sent to it: the
/// resolver's, or the machine's own.
fn carried_from(address: IpAddress) -> bool {
    match address {
        IpAddress::Ipv4(ip) => {
            ip == net::RESOLVER || net::first_ipv4().is_some_and(|first| first == ip.octets())
        }
        IpAddress::Ipv6(ip) => net::first_ipv6() == Some(ip),
    }
}

/// The ports a connection goes by (ADR 0638).
struct Ports {
    /// The socket's own, if it had none and took one now.
    held: Option<Held>,
    /// The socket's port.
    port: u16,
    /// The machine's, if the connection goes out through the machine.
    machine: Option<Held>,
    /// The port the connection is on: the machine's, or the socket's.
    from: u16,
}

/// Where a packet of a socket goes (ADR 0638).
struct Egress {
    /// The stack the part it goes through is on.
    interface: InterfaceRef,
    /// Where it is addressed on that stack: what the program gave, or for
    /// the gateway where it carries it.
    to: Peer,
    /// Whether it goes out through the machine's stack, for a socket of a
    /// space.
    outside: bool,
    /// The gateway's address the program gave, if it carries the packet.
    gateway: Option<IpAddress>,
    /// The address of the space's on its segment that it goes from, when
    /// the part there is bound to it or the program sees it so.
    from: Option<IpAddress>,
    /// The publication whose port it goes from, as its [`Entry::id`], when
    /// it answers a program of the machine heard through it.
    answers: Option<u64>,
    /// The counters of the space's place it goes through (ADR 0943).
    counters: Option<CountersRef>,
}

/// A connection a listening socket took for [`accept`], with its ends.
struct Taken {
    part: Part,
    local: Option<Endpoint>,
    peer: Option<Peer>,
    /// The listening socket's options, which the connection has.
    options: Options,
    /// The listening socket's family, which the connection's has.
    v6: bool,
}

/// Where a socket is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Neither connected nor listening: maybe bound.
    Fresh,
    /// A stream socket whose connection is being made.
    Connecting,
    /// Connected: for a datagram socket, with where its datagrams go.
    Connected,
    /// Listening: it has pools of smoltcp's listening sockets, not parts.
    Listening,
}

/// A socket's options, as `socket_option` sets them.
#[derive(Clone, Copy)]
struct Options {
    reuse_address: bool,
    keep_alive: bool,
    keep_idle_secs: u16,
    keep_interval_secs: u16,
    keep_count: u8,
    no_delay: bool,
    broadcast: bool,
    time_to_live: u8,
    receive_timeout_ns: u64,
    send_timeout_ns: u64,
    /// The interface it is bound to, by its number (`ifindex`): 0 for
    /// none.
    device: u32,
    /// An IPv6 socket's IPV6_V6ONLY.
    v6_only: bool,
    /// The interface its datagrams to groups go out through, by its
    /// number: 0 for the one it is bound to, or the routes'.
    multicast_interface: u32,
    /// Their hop limit: 0 keeps them on this machine, which sends none.
    multicast_hops: u8,
    multicast_loop: bool,
    /// SO_REUSEPORT: a datagram socket shares its port.
    reuse_port: bool,
    /// IP_PKTINFO and IPV6_RECVPKTINFO.
    packet_info: bool,
    /// IP_RECVERR and IPV6_RECVERR (ADR 0345).
    receive_errors: bool,
    /// IP_TOS and IPV6_TCLASS: the type of service its packets would
    /// carry. Taken and read back, though every packet still goes with 0
    /// (ADR 0345, ADR 0410).
    type_of_service: u8,
    /// SO_LINGER, as radix-file(2)'s `linger` option: 0 for off, 1 to
    /// reset the connection on close, 1 plus the seconds otherwise, which
    /// are kept and change nothing (ADR 0496).
    linger: u32,
    /// TCP_QUICKACK: its connection acknowledges at once (ADR 0496).
    quick_ack: bool,
    /// SO_OOBINLINE: taken and read back; urgent data always comes
    /// inline (ADR 0496).
    out_of_band_inline: bool,
}

impl Options {
    const DEFAULT: Options = Options {
        reuse_address: false,
        keep_alive: false,
        keep_idle_secs: KEEP_IDLE_SECS,
        keep_interval_secs: KEEP_INTERVAL_SECS,
        keep_count: KEEP_COUNT,
        no_delay: false,
        broadcast: false,
        time_to_live: 64,
        receive_timeout_ns: 0,
        send_timeout_ns: 0,
        device: 0,
        v6_only: false,
        multicast_interface: 0,
        multicast_hops: 1,
        multicast_loop: true,
        reuse_port: false,
        packet_info: false,
        receive_errors: false,
        type_of_service: 0,
        linger: 0,
        quick_ack: false,
        out_of_band_inline: false,
    };

    /// Whether a datagram socket shares its port (ADR 0336).
    fn reuses(&self) -> ports::Reuse {
        ports::Reuse { address: self.reuse_address, port: self.reuse_port }
    }

    /// Sets what they say on `socket`, a datagram socket's part.
    fn apply_udp(&self, socket: &mut udp::Socket<'static>) {
        socket.set_hop_limit(Some(self.time_to_live));
        // None go when it is 0: see `send_datagram`.
        socket.set_multicast_hop_limit(Some(self.multicast_hops.max(1)));
    }

    /// Sets what they say on `socket`, a stream socket's connection, of
    /// `interface`'s stack.
    fn apply(&self, socket: &mut tcp::Socket<'static>, interface: &Interface, connected: bool) {
        socket.set_nagle_enabled(!self.no_delay);
        socket.set_hop_limit(Some(self.time_to_live));
        // On a loopback link an ACK goes in the poll that delivers what it
        // answers, and saves nothing by waiting. One that waited held up a
        // sender whose next packet was not of the longest, which there is
        // as long as a window, so that nearly none is: Nagle's algorithm
        // sends one only once all before it is acknowledged (ADR 0186).
        let waits = !self.quick_ack && !interface.polled_here();
        socket.set_ack_delay(waits.then(|| Duration::from_millis(ACK_DELAY_MS)));
        // Probes that go unanswered reset the connection after their count,
        // as on Linux; the wait for an answer to data is the timeout's.
        if self.keep_alive {
            socket.set_keep_alive(Some(Duration::from_secs(self.keep_idle_secs.into())));
            let interval = Duration::from_secs(self.keep_interval_secs.into());
            socket.set_keep_alive_probes(Some((interval, self.keep_count)));
        } else {
            socket.set_keep_alive(None);
        }
        let answer = if connected {
            Duration::from_secs(ANSWER_SECS)
        } else {
            Duration::from_micros(CONNECT_NS / 1_000)
        };
        socket.set_timeout(Some(answer));
    }
}

/// A multicast group a datagram socket joined, on one interface.
#[derive(Clone, Copy)]
struct Membership {
    group: IpAddress,
    interface: &'static Interface,
}

/// A publication a socket of a space serves, and its place among the
/// firewall's listeners, which lets in what other machines start (ADR
/// 0334).
struct Served {
    id: u64,
    #[expect(dead_code, reason = "held to keep the listener noted")]
    listening: Option<Listening>,
}

/// What a socket keeps under its lock.
struct State {
    /// The network space it is of (ADR 0638), if it is made in one.
    space: Option<SpaceRef>,
    /// What `socket_name` shows as its address and port when its part
    /// goes out through the machine's stack, which has its own.
    shown: Option<Endpoint>,
    /// The publications it serves.
    served: Vec<Served, Kmalloc>,
    /// The programs of the machine it answers through those: a datagram
    /// socket of a space alone has any.
    heard: Peers,
    phase: Phase,
    /// The address and port it is bound to, once it is.
    local: Option<Endpoint>,
    /// The port it holds while it is bound, or connected from a port the
    /// kernel picked.
    held: Option<Held>,
    /// Whether the kernel picked that port when it connected, not bound:
    /// it goes if the connection fails.
    picked: bool,
    /// Whether it was bound through a capability with the receive right
    /// for its port, as listening needs.
    may_listen: bool,
    /// Whether that capability has the inbound right for its port too,
    /// so that what other machines start reaches it (ADR 0334).
    inbound: bool,
    /// Who bound it, for the firewall's rules for programs.
    owner: Owner,
    /// Its place among the firewall's listeners, while it listens or is
    /// a datagram socket bound to a port of its own.
    listening: Option<Listening>,
    /// Where it is connected, or for a datagram socket where its
    /// datagrams go.
    peer: Option<Peer>,
    /// The interface a link-local peer is on, by its number: 0 for none.
    scope: u32,
    /// Whether it is an IPv6 socket.
    v6: bool,
    parts: Vec<Part, Kmalloc>,
    /// A listening socket's pools, one on each interface it listens on.
    pools: Vec<Arc<ListenPool, Kmalloc>, Kmalloc>,
    /// When its connection began to be made.
    connect_started_ns: u64,
    /// Whether it is noted as one with longer buffers ([`grown`]).
    noted: bool,
    /// Why its last connection failed, for SO_ERROR: 0 for none.
    error: u64,
    shut_read: bool,
    shut_write: bool,
    options: Options,
    /// Where a datagram socket's datagram is copied from the program before
    /// it goes, made when it first sends one.
    bounce: Option<Vec<u8, Kmalloc>>,
    /// The multicast groups a datagram socket joined.
    memberships: Vec<Membership, Kmalloc>,
    /// The ICMP errors a datagram or ping socket heard (ADR 0345), once
    /// it has been watched.
    errors: Option<Arc<Sink, Kmalloc>>,
    /// Whether it is watched for them now.
    watched: bool,
    /// Its waiters' wakers, which each smoltcp socket it makes has.
    wakers: Wakers,
}

impl State {
    /// Takes the error an ICMP error left for its next call, if one.
    fn take_error(&self) -> Option<Status> {
        self.errors.as_ref()?.take_error()
    }

    /// The versions of IP it takes: an IPv4 socket's, or an IPv6 one's
    /// that is v6-only, one alone; else both.
    fn versions(&self) -> Versions {
        match (self.v6, self.options.v6_only) {
            (false, _) => Versions::Ipv4,
            (true, true) => Versions::Ipv6,
            (true, false) => Versions::Both,
        }
    }

    /// The bytes its connection's buffer that `option` names holds, or a new
    /// connection's would.
    fn stream_buffer(&self, option: SocketOption) -> u64 {
        let way = match option {
            SocketOption::ReceiveBuffer => Buffer::Receive,
            _ => Buffer::Transmit,
        };
        let leases = self.parts.iter().find_map(|part| match &part.leases {
            Leases::Tcp(leases) => Some(leases),
            _ => None,
        });
        leases.map_or(memory::TCP_BUFFER, |leases| leases.capacity(way)) as u64
    }

    /// The version of IP its parts on any address are kept to, if one.
    fn version(&self) -> Option<IpVersion> {
        only(self.versions())
    }

    /// `given` as an endpoint of its own and its scope: of its family,
    /// and for an IPv6 socket an IPv4-mapped address the IPv4 machine's,
    /// unless it is v6-only. All zeros is no address.
    fn endpoint(&self, given: Given) -> Result<(Endpoint, u32), Status> {
        // An address of the other family, as Linux's EAFNOSUPPORT.
        if given.v6 != self.v6 {
            return Err(status(Kernel::NotSupported));
        }
        let ip = match given.ip {
            IpAddress::Ipv6(ip) => match ip.to_ipv4_mapped() {
                Some(_) if self.options.v6_only => return Err(status(Kernel::Unreachable)),
                Some(v4) => IpAddress::Ipv4(v4),
                None => IpAddress::Ipv6(ip),
            },
            v4 => v4,
        };
        Ok((((!ip.is_unspecified()).then_some(ip), given.port), given.scope))
    }

    /// `given` as a place to connect or send to, and its scope: as
    /// [`State::endpoint`], but all zeros is this machine, as on Linux and
    /// the BSDs, which programs that dial a listener's address rely on:
    /// the address it is bound to, else its version's loopback address.
    fn destination(&self, given: Given) -> Result<(Peer, u32), Status> {
        let ((ip, port), scope) = self.endpoint(given)?;
        let own = || match given.ip() {
            IpAddress::Ipv4(_) => IpAddress::Ipv4(net::LOOPBACK),
            IpAddress::Ipv6(_) => IpAddress::Ipv6(net::LOOPBACK_IPV6),
        };
        let bound = self.local.and_then(|(address, _)| address);
        Ok(((ip.or(bound).unwrap_or_else(own), port), scope))
    }

    /// The tables of ports `protocol` takes its ports in: the space's, or
    /// the machine's; an echo identifier is the machine's alone, which a
    /// ping that goes out through it needs to be free there.
    fn tables(&self, protocol: Protocol) -> TablesRef {
        match &self.space {
            Some(space) if protocol != Protocol::Ping => TablesRef::Space(space.ports().clone()),
            _ => TablesRef::machine(),
        }
    }

    /// Puts a UDP socket bound to `address` and `port` on each interface
    /// it is on, as its parts.
    fn datagram_parts(&mut self, address: Option<IpAddress>, port: u16) -> Result<(), Status> {
        self.parts.try_reserve_exact(net::MAX_INTERFACES).map_err(|_| status(Kernel::NoMemory))?;
        let version = self.version();
        let (device, versions) = (self.options.device, self.versions());
        let stacks = stacks_for(self.space.as_deref(), address, device, versions, port);
        for (interface, bound) in stacks {
            let target = core::ptr::from_ref::<Interface>(&interface);
            let groups = self.memberships.iter().filter(|m| core::ptr::eq(m.interface, target));
            let own = self.space.is_some().then_some(bound).flatten().filter(|_| address.is_none());
            // A part on a segment is bound to the place's address there.
            let counters = self.space.as_ref().zip(bound).and_then(|(space, at)| {
                matches!(interface, InterfaceRef::Space(_)).then(|| space.counters_at(at))?
            });
            match udp_part(interface, bound, port, version, &self.options, groups, &self.wakers) {
                // Room was reserved for every interface.
                Ok(mut part) => {
                    part.bound = own;
                    part.counters = counters;
                    let _ = self.parts.push_within_capacity(part);
                }
                Err(err) => {
                    release_parts(&mut self.parts, false, None);
                    return Err(err);
                }
            }
        }
        Ok(())
    }

    /// Where a packet to `to`, through the interface numbered `scope` if
    /// it is link-local, goes: through the stack the routes give a
    /// machine's socket, and a space's socket through its own `lo`, the
    /// segment of the place its routes choose, that place's gateway, which
    /// carries it to the machine, or out through the machine's stacks from
    /// that place's address (ADRs 0638, 0943). The gateway's port 53 is on
    /// the segment when the segment has a name server (ADR 0643), and an
    /// internal segment's gateway takes nothing else. A place on a LAN
    /// segment sends on its network itself (ADR 0944), and a socket bound
    /// to its link sends through it alone, to the network's broadcast
    /// address too.
    fn way(&self, to: Peer, scope: u32) -> Result<Egress, Status> {
        let unreachable = status(Kernel::Unreachable);
        let own = |interface, answers: Option<u64>| Egress {
            interface,
            to,
            outside: answers.is_some(),
            gateway: None,
            from: None,
            answers,
            counters: None,
        };
        let Some(space) = &self.space else {
            return Ok(own(InterfaceRef::Machine(self.route(to.0, scope)?), None));
        };
        let port = self.local.map(|(_, port)| port);
        if self.options.device != 0
            && let Some(place) = space.lan_place(self.options.device)
        {
            return on_lan(&place, port, to);
        }
        // A space has no multicast, and no broadcast but on a LAN place's
        // link.
        if to.0.is_multicast() || to.0.is_broadcast() || to.0.is_unspecified() {
            return Err(unreachable);
        }
        // On the place's segment, from its address there of the version the
        // program sent to.
        let on_segment = |place: &Where| Egress {
            interface: InterfaceRef::Space(place.interface.clone()),
            to,
            outside: false,
            gateway: None,
            from: Some(place.address_for(to.0)),
            answers: None,
            counters: Some(place.counters.clone()),
        };
        // Out through the machine, from the place's address of the version
        // the program sent to, which the gateway may carry to another.
        let outside = |interface: Option<&'static Interface>,
                       to: Peer,
                       gateway: Option<IpAddress>,
                       place: &Where| {
            let interface = InterfaceRef::Machine(interface.ok_or(unreachable)?);
            let from = Some(place.address_for(gateway.unwrap_or(to.0)));
            let counters = Some(place.counters.clone());
            Ok(Egress { interface, to, outside: true, gateway, from, answers: None, counters })
        };
        let routed = space::route(space, to.0, to.1);
        if matches!(routed, Routed::Loopback)
            && let Some((interface, publication)) = self.reply_to_machine(space, to)
        {
            return Ok(own(interface, Some(publication)));
        }
        match routed {
            Routed::Loopback if space.is_up() => Ok(own(space.lo(), None)),
            Routed::Loopback | Routed::Unreachable => Err(unreachable),
            Routed::Segment(place) => {
                // A name server's sockets are the gateway's on the segment
                // at port 53 alone: one that is not bound is at none, and a
                // ping, which goes to port 0, has an ident and no port.
                let port = if to.1 == 0 { 0 } else { self.local.map_or(0, |(_, port)| port) };
                if !subnet::on_segment(port, place.serves_names) {
                    return Err(unreachable);
                }
                Ok(on_segment(&place))
            }
            // The name server holds the gateway's addresses on the segment:
            // what goes to it is addressed as the program gave it, and its
            // answers come from the gateway's address.
            Routed::Gateway(place, Some(GatewayWay::Segment)) => Ok(on_segment(&place)),
            Routed::Gateway(place, Some(GatewayWay::Carried)) => {
                let v6 = matches!(to.0, IpAddress::Ipv6(_));
                let first = net::first_ipv4().map(Ipv4Address::from);
                let carried =
                    subnet::carried(to.1, v6, first, net::first_ipv6()).ok_or(unreachable)?;
                outside(net::route(carried), (carried, to.1), Some(to.0), &place)
            }
            // An internal segment's gateway is its name server's port 53
            // alone.
            Routed::Gateway(_, None) => Err(unreachable),
            Routed::Outside(place) => outside(net::route_scoped(to.0, scope), to, None, &place),
            Routed::Lan(place) => on_lan(&place, port, to),
        }
    }

    /// The machine's `lo`, and the publication it goes from the port of,
    /// when a datagram of a space's socket to `to`, a loopback address,
    /// answers a program of the machine that sent to a port the space
    /// published (ADR 0638): the socket received from that program there,
    /// and no socket of the space holds `to`'s port, as each of the space's
    /// own that sends holds its own.
    fn reply_to_machine(&self, space: &SpaceRef, to: Peer) -> Option<(InterfaceRef, u64)> {
        let publication = self.heard.through(to.0, to.1)?;
        let v6 = matches!(to.0, IpAddress::Ipv6(_));
        if space.ports().held(Protocol::Udp, v6, to.1) {
            return None;
        }
        let lo = net::route(to.0)?;
        self.parts
            .iter()
            .any(|part| part.publish == publication && part.interface.is(lo))
            .then_some((InterfaceRef::Machine(lo), publication))
    }

    /// The address a datagram that goes by `way` is sent from, when the
    /// socket is bound to any: the space's on its segment, or what the
    /// interface picks.
    fn source_of(way: &Egress) -> Option<IpAddress> {
        way.from.or_else(|| way.interface.stack.lock().source_for(way.to.0))
    }

    /// The interface a packet to `to` goes out through: the one it is
    /// bound to, if it can reach `to` (any interface reaches the
    /// broadcast address), else the way the routes go, through the
    /// interface numbered `scope` for a link-local address.
    fn route(&self, to: IpAddress, scope: u32) -> Result<&'static Interface, Status> {
        if to.is_multicast() {
            return self.route_group(to, scope);
        }
        let interface = match self.options.device {
            0 => net::route_scoped(to, scope),
            device => net::by_index(device)
                .filter(|interface| to.is_broadcast() || interface.stack.lock().routes_to(to)),
        };
        interface.ok_or(status(Kernel::Unreachable))
    }

    /// The interface a datagram to the multicast group `group` goes out
    /// through, or a socket joins it on (ADR 0336): the one numbered
    /// `index`, else IP_MULTICAST_IF's, else the one the socket is bound
    /// to, else the one `scope` numbers, else the routes'.
    fn route_group(&self, group: IpAddress, scope: u32) -> Result<&'static Interface, Status> {
        let named = [self.options.multicast_interface, self.options.device, scope]
            .into_iter()
            .find(|&index| index != 0);
        let interface = match named {
            Some(index) => net::by_index(index),
            None => net::route_group(group),
        };
        interface.ok_or(status(Kernel::Unreachable))
    }

    /// The ping socket's part on `interface`, made if it has none, with
    /// its echo identifier `ident` (ADR 0336). Not inlined, as
    /// [`udp_part`] is not.
    #[inline(never)]
    fn ping_part(&mut self, way: &Egress, ident: u16) -> Result<usize, Status> {
        if let Some(at) = self.parts.iter().position(|part| part.serves(way)) {
            return Ok(at);
        }
        let interface = &way.interface;
        self.parts.try_reserve(1).map_err(|_| status(Kernel::NoMemory))?;
        let (leases, ping_memory) = memory::lend_ping().ok_or(status(Kernel::NoMemory))?;
        let mut socket = ping_memory.socket();
        socket.set_hop_limit(Some(self.options.time_to_live));
        if socket.bind(icmp::Endpoint::Ident(ident)).is_err() {
            memory::give_back_ping(leases, socket);
            return Err(status(Kernel::InvalidArgument));
        }
        let mut stack = interface.stack.lock();
        let handle = match interface.add_socket(&mut stack, socket) {
            Ok(handle) => handle,
            Err(socket) => {
                drop(stack);
                memory::give_back_ping(leases, socket);
                return Err(status(Kernel::NoBuffers));
            }
        };
        stack.set_wakers(handle, &self.wakers.receive, &self.wakers.send);
        drop(stack);
        // Room was reserved above.
        let mut part = Part::new(interface.clone(), handle, Leases::Ping(leases));
        part.shows = way.gateway;
        let _ = self.parts.push_within_capacity(part);
        Ok(self.parts.len() - 1)
    }

    /// Takes the ports a connection that goes by `way` needs: the socket's
    /// own, if it has none, and the machine's, which a connection that goes
    /// out through the machine is on too (ADR 0638). Not inlined, for
    /// [`start_connection`](Self::start_connection)'s frame's budget (ADR
    /// 0058).
    #[inline(never)]
    fn connection_ports(&self, way: &Egress) -> Result<Ports, Status> {
        let versions = self.versions();
        let (held, port) = match self.local {
            Some((_, port)) => (None, port),
            None => {
                let held = Tables::take_any(
                    self.tables(Protocol::Tcp),
                    Protocol::Tcp,
                    versions,
                    ports::Reuse::NONE,
                )
                .ok_or(status(Kernel::AddressInUse))?;
                let port = held.port();
                (Some(held), port)
            }
        };
        let (machine, from) = if way.outside {
            let held =
                Tables::take_any(TablesRef::machine(), Protocol::Tcp, versions, ports::Reuse::NONE)
                    .ok_or(status(Kernel::AddressInUse))?;
            let from = held.port();
            (Some(held), from)
        } else {
            (None, port)
        };
        Ok(Ports { held, port, machine, from })
    }

    /// Makes the TCP socket of a connection that goes by `way`, from port
    /// `from`, on the way's interface and has it connect. Not inlined: the
    /// socket is large for connect's stack (ADR 0058).
    #[inline(never)]
    fn connect_socket(&self, way: &Egress, from: u16) -> Result<(SocketHandle, TcpLeases), Status> {
        let interface = &way.interface;
        let (leases, tcp_memory) = memory::lend_tcp().ok_or(status(Kernel::NoMemory))?;
        let mut socket = tcp_socket(interface, tcp_memory);
        self.options.apply(&mut socket, interface, false);
        let mut stack = interface.stack.lock();
        let handle = match interface.add_socket(&mut stack, socket) {
            Ok(handle) => handle,
            Err(socket) => {
                drop(stack);
                memory::give_back_tcp(leases, socket);
                return Err(status(Kernel::NoBuffers));
            }
        };
        stack.set_wakers(handle, &self.wakers.receive, &self.wakers.send);
        let local =
            self.local.and_then(|(address, _)| address).or(way.from.filter(|_| !way.outside));
        if let Err(err) = stack.connect(handle, way.to, local, from) {
            memory::end_tcp(&mut stack, handle, leases, interface.name.as_str());
            return Err(match err {
                ConnectError::Unaddressable => status(Kernel::Unreachable),
                ConnectError::NotHere | ConnectError::Open => status(Kernel::Busy),
            });
        }
        Ok((handle, leases))
    }

    /// Starts its connection to `to`, through the interface numbered
    /// `scope` if it is link-local, under its lock. Not inlined: the TCP
    /// socket it makes is large for connect's stack (ADR 0058).
    #[inline(never)]
    fn start_connection(&mut self, to: Peer, scope: u32) -> Result<(), Status> {
        let way = self.way(to, scope)?;
        let interface = way.interface.clone();
        let bound = self.local;
        if !way.outside
            && let Some((Some(address), _)) = bound
        {
            let goes_from = match way.from {
                // A segment's stack takes the packets of every address, so
                // that what it holds says nothing: a socket of a space goes
                // from the space's own address there and from no other
                // member's.
                Some(own) => own == address,
                None => interface.stack.lock().has_address(address),
            };
            if !goes_from {
                // Bound to an address the way to `to` does not go from.
                return Err(status(Kernel::Unreachable));
            }
        }
        let Ports { held, port, machine, from } = self.connection_ports(&way)?;
        self.parts.try_reserve_exact(1).map_err(|_| status(Kernel::NoMemory))?;
        let (handle, leases) = self.connect_socket(&way, from)?;
        // Room was reserved above.
        let mut part = Part::new(interface.clone(), handle, Leases::Tcp(leases));
        part.held = machine;
        part.shows = way.gateway;
        part.counters.clone_from(&way.counters);
        let _ = self.parts.push_within_capacity(part);
        if held.is_some() {
            self.held = held;
            self.picked = true;
            self.local = Some((None, port));
        }
        // A part on the machine's stack is on its own address and port: the
        // program sees the space's.
        self.shown = way.outside.then_some((way.from, port));
        self.peer = Some(to);
        self.scope = interface.index();
        self.phase = Phase::Connecting;
        self.connect_started_ns = sched::now_ns();
        self.error = 0;
        interface.kick();
        Ok(())
    }

    /// Gives a datagram socket of a space a part on the machine's stack
    /// that `way` goes out through, if it has none: bound to a port of the
    /// machine's tables, which it holds as long as the part lives (ADR
    /// 0638). Not inlined, as [`udp_part`] is not.
    #[inline(never)]
    fn outside_part(&mut self, way: &Egress) -> Result<(), Status> {
        if self.parts.iter().any(|part| part.serves(way)) {
            return Ok(());
        }
        self.parts.try_reserve(1).map_err(|_| status(Kernel::NoMemory))?;
        let held = Tables::take_any(
            TablesRef::machine(),
            Protocol::Udp,
            self.versions(),
            ports::Reuse::NONE,
        )
        .ok_or(status(Kernel::AddressInUse))?;
        let (version, port) = (self.version(), held.port());
        let none = iter::empty();
        let mut part = udp_part(
            way.interface.clone(),
            None,
            port,
            version,
            &self.options,
            none,
            &self.wakers,
        )?;
        part.held = Some(held);
        part.shows = way.gateway;
        part.counters.clone_from(&way.counters);
        // Room was reserved above.
        let _ = self.parts.push_within_capacity(part);
        Ok(())
    }

    /// Whether its connection, being made, has been made, under its lock:
    /// it is connected then; one that failed fails, and the socket can
    /// connect again.
    fn settle(&mut self) -> Result<bool, Status> {
        let Some(part) = self.parts.first() else {
            self.phase = Phase::Fresh;
            return Err(status(Kernel::Refused));
        };
        let mut stack = part.interface.stack.lock();
        let Some(socket) = stack.socket_mut::<tcp::Socket<'static>>(part.handle) else {
            return Err(status(Kernel::Refused));
        };
        match socket.state() {
            tcp::State::SynSent | tcp::State::SynReceived => Ok(false),
            tcp::State::Closed => {
                drop(stack);
                let failure = connect_failure(self.connect_started_ns);
                // It is closed: it goes at once.
                release_parts(&mut self.parts, true, None);
                self.phase = Phase::Fresh;
                self.peer = None;
                if core::mem::take(&mut self.picked) {
                    // So does a port the kernel picked for the connection.
                    self.held = None;
                    self.local = None;
                }
                self.shown = None;
                Err(failure)
            }
            _ => {
                self.options.apply(socket, &part.interface, true);
                if self.shown.is_none()
                    && let Some(local) = socket.local_endpoint()
                {
                    self.local = Some((Some(local.addr), local.port));
                }
                self.phase = Phase::Connected;
                Ok(true)
            }
        }
    }

    /// Its connection's part, settling one being made first.
    fn connection(&mut self) -> Result<Option<usize>, Status> {
        match self.phase {
            Phase::Connected => Ok(Some(0)),
            Phase::Connecting => match self.settle() {
                Ok(true) => Ok(Some(0)),
                Ok(false) => Ok(None),
                Err(err) => {
                    self.error = err.0;
                    Err(err)
                }
            },
            _ => Err(status(Kernel::NotConnected)),
        }
    }
}

/// A network socket, as a node.
pub struct InetSocket {
    /// Its number, which its node shows.
    id: u64,
    kind: Kind,
    /// Taken by its calls through [`InetSocket::locked`], and by
    /// [`InetSocket::events`] alone otherwise.
    state: Mutex<State>,
    /// Who waits on it and polls it, whom its smoltcp sockets wake (ADR
    /// 0550), and what it was last found ready for (ADR 0771).
    waiters: Arc<Waiters, Kmalloc>,
    /// A weak reference to itself, set when it is made a node, for a
    /// socket of a space: its space notes it, to give it what it publishes
    /// (ADR 0638); and for a stream socket, whose buffers grow ([`grown`]).
    me: Once<Weak<InetSocket, Kmalloc>>,
    /// Whether it is of a space.
    in_space: bool,
}

/// A socket's state, taken by one of its calls ([`InetSocket::locked`]).
struct Locked<'a> {
    state: MutexGuard<'a, State>,
    waiters: &'a Waiters,
}

impl Deref for Locked<'_> {
    type Target = State;

    fn deref(&self) -> &State {
        &self.state
    }
}

impl DerefMut for Locked<'_> {
    fn deref_mut(&mut self) -> &mut State {
        &mut self.state
    }
}

impl Drop for Locked<'_> {
    /// Whatever the call changed is in the state before it is let go.
    fn drop(&mut self) {
        self.waiters.touched();
    }
}

fn kmalloc() -> Kmalloc {
    HEAP.with(Flags::MAY_SLEEP)
}

fn status(kind: Kernel) -> Status {
    kind.status(0)
}

/// A TCP socket for `interface`, made with `memory`, which sends timestamps
/// (RFC 7323), as Linux's do: in milliseconds, from a random start of its
/// own. Its buffers grow, but on the loopback interface, where the bytes go
/// from one program to the other as they are.
fn tcp_socket(interface: &Interface, memory: TcpMemory) -> tcp::Socket<'static> {
    let mut socket = memory.socket();
    if !interface.is_loopback() {
        socket.set_buffers_most(BUFFERS_MOST);
    }
    socket.set_tsval_generator(Some(tsval));
    socket.set_tsval_offset(crate::user::random::u64() as u32);
    socket
}

/// The clock of TCP's timestamps, in milliseconds since boot, wrapping.
fn tsval() -> u32 {
    (sched::now_ns() / 1_000_000) as u32
}

/// A keep-alive setting of `value`, 1 to `max`, as its field holds it.
fn keep<T: TryFrom<u64>>(value: u64, max: u64) -> Result<T, Status> {
    (1..=max)
        .contains(&value)
        .then(|| T::try_from(value).ok())
        .flatten()
        .ok_or(status(Kernel::InvalidArgument))
}

/// The one version of IP `versions` are, none for both.
fn only(versions: Versions) -> Option<IpVersion> {
    match versions {
        Versions::Ipv4 => Some(IpVersion::Ipv4),
        Versions::Ipv6 => Some(IpVersion::Ipv6),
        Versions::Both => None,
    }
}

/// The stacks a socket bound to `address` (any if none), and to the
/// interface numbered `device` if not 0, is on, each with the address its
/// part there is bound to: for a machine's socket, every interface for any
/// address, else those that have it, only `device` when it is bound to
/// one; for a space's, its `lo` and each of its places on segments, the
/// latter for any address at its own addresses there, never at another
/// member's (ADRs 0638, 0943), and for a name server's only at `port` 53
/// (ADR 0643).
fn stacks_for(
    space: Option<&space::NetworkSpace>,
    address: Option<IpAddress>,
    device: u32,
    versions: Versions,
    port: u16,
) -> impl Iterator<Item = (InterfaceRef, Option<IpAddress>)> {
    let machine = net::interfaces()
        .filter(move |interface| {
            space.is_none()
                && (device == 0 || interface.index() == device)
                && address.is_none_or(|address| interface.stack.lock().has_address(address))
        })
        .map(move |interface| (InterfaceRef::Machine(interface), address));
    let own =
        space.into_iter().flat_map(move |space| space.stacks(address, device, versions, port));
    machine.chain(own)
}

/// The packets, and their bytes with their headers, that a stream's
/// `bytes` go in over a link of `mtu` bytes, `headers` of each packet's
/// being headers: what a place counts for them.
fn stream_packets(bytes: usize, mtu: usize, headers: usize) -> (u64, u64) {
    let packets = bytes.div_ceil(mtu.saturating_sub(headers).max(1));
    let total = bytes.saturating_add(packets.saturating_mul(headers));
    (packets as u64, total as u64)
}

/// The packet, and its bytes with `headers`, that a datagram of `len`
/// bytes goes in.
fn datagram_packet(len: usize, headers: usize) -> (u64, u64) {
    (1, len.saturating_add(headers) as u64)
}

/// The headers of a TCP segment to or from `peer`, as a place counts them.
fn tcp_headers(peer: Option<Peer>) -> usize {
    match peer {
        Some((IpAddress::Ipv6(_), _)) => TCP_HEADERS_IPV6,
        _ => TCP_HEADERS,
    }
}

/// The headers of a UDP datagram to or from `address`, as a place counts
/// them.
fn udp_headers(address: IpAddress) -> usize {
    match address {
        IpAddress::Ipv4(_) => UDP_HEADERS,
        IpAddress::Ipv6(_) => UDP_HEADERS_IPV6,
    }
}

/// The status a failed connection gives: timed out if it was given all
/// its time, else refused.
fn connect_failure(started_ns: u64) -> Status {
    if sched::now_ns().saturating_sub(started_ns) >= CONNECT_NS {
        status(Kernel::TimedOut)
    } else {
        status(Kernel::Refused)
    }
}

impl InetSocket {
    /// A new socket, on the heap: moved no more than once, as it is large.
    fn new(
        kind: Kind,
        v6: bool,
        space: Option<SpaceRef>,
    ) -> Result<Arc<InetSocket, Kmalloc>, Status> {
        let mut parts = Vec::new_in(kmalloc());
        parts.try_reserve_exact(1).map_err(|_| status(Kernel::NoMemory))?;
        let waiters = Waiters::new().ok_or(status(Kernel::NoMemory))?;
        // SAFETY: the socket keeps `waiters` until it is dropped, which
        // takes each of its smoltcp sockets out of its stack, or leaves a
        // connection to its interface as an orphan, whose waker `adopt`
        // replaces; a listening socket's pools go the same way, and a
        // connection `accept` takes gets the new socket's waker.
        #[allow(unsafe_code)]
        let wakers = unsafe { waiters.wakers() };
        let socket = InetSocket {
            id: next_id(),
            kind,
            waiters,
            me: Once::new(),
            in_space: space.is_some(),
            state: Mutex::new(State {
                space,
                shown: None,
                served: Vec::new_in(kmalloc()),
                heard: Peers::new(),
                phase: Phase::Fresh,
                local: None,
                held: None,
                picked: false,
                may_listen: false,
                inbound: false,
                owner: Owner::default(),
                listening: None,
                peer: None,
                scope: 0,
                v6,
                parts,
                pools: Vec::new_in(kmalloc()),
                connect_started_ns: 0,
                noted: false,
                error: 0,
                shut_read: false,
                shut_write: false,
                options: Options::DEFAULT,
                bounce: None,
                memberships: Vec::new_in(kmalloc()),
                errors: None,
                watched: false,
                wakers,
            }),
        };
        mem::arc(socket).map_err(|_| status(Kernel::NoMemory))
    }

    /// What it carries.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The network space it is of, if it was made in one.
    pub fn space(&self) -> Option<SpaceRef> {
        self.locked().space.clone()
    }

    /// Its state, for one of its calls: what the call changes in it, as
    /// what the socket is ready for, the next look at it finds, though
    /// smoltcp does not wake for it ([`Waiters::touched`], ADR 0771).
    fn locked(&self) -> Locked<'_> {
        Locked { state: self.state.lock(), waiters: &self.waiters }
    }

    /// Whether it is an IPv6 socket.
    pub fn is_ipv6(&self) -> bool {
        self.locked().v6
    }

    /// Waits until `attempt` gives an answer: it returns `None` when the
    /// call cannot go on yet, and is tried again after each change `way`
    /// (ADR 0550). Fails with would_block at once if `non_blocking`, and
    /// after `timeout_ns` (0: none) with `late`.
    fn wait<R>(
        &self,
        way: Way,
        non_blocking: bool,
        timeout_ns: u64,
        late: Kernel,
        reason: &'static str,
        mut attempt: impl FnMut(&mut State) -> Result<Option<R>, Status>,
    ) -> Result<R, Status> {
        let deadline = (timeout_ns > 0).then(|| sched::now_ns().saturating_add(timeout_ns));
        let _waiting = self.waiters.waiting(way);
        loop {
            let seen = self.waiters.count(way);
            if let Some(done) = attempt(&mut self.locked())? {
                return Ok(done);
            }
            if non_blocking {
                return Err(status(Kernel::WouldBlock));
            }
            let left = if !self.waiters.sleep(way, reason, seen, deadline) {
                status(late)
            } else if sched::interrupted() {
                // As on Linux, a call with a timeout is not made again.
                let restart = if timeout_ns > 0 { Restart::Never } else { Restart::Always };
                interrupted(restart)
            } else {
                continue;
            };
            // A waiter woken alone may have been woken for what is there
            // now: it takes it as it goes, as Linux's `accept` takes a
            // connection that came before its signal, so that no other
            // waiter is left asleep with it there.
            if self.waiters.wakes_one(way)
                && let Ok(Some(done)) = attempt(&mut self.locked())
            {
                return Ok(done);
            }
            return Err(left);
        }
    }

    /// Binds it to `given` through `authority` (radix-file(2)'s
    /// `bind_address`), for `owner`.
    pub fn bind(&self, given: Given, authority: &Authority, owner: Owner) -> Result<(), Status> {
        {
            let mut state = self.locked();
            if state.local.is_some() || state.phase != Phase::Fresh {
                return Err(status(Kernel::InvalidArgument));
            }
            let (endpoint, _) = state.endpoint(given)?;
            state.owner = owner;
            self.bind_locked(&mut state, endpoint, Some(authority))?;
        }
        // A datagram socket of a space serves what is published to its port.
        self.hosted();
        Ok(())
    }

    /// Notes a socket of a space that serves a port to the space, and has
    /// it serve what the space published to that port (ADR 0638): a
    /// listening stream socket, or a datagram socket bound to one. Called
    /// with no lock of the socket's held.
    fn hosted(&self) {
        let (space, port) = {
            let state = self.locked();
            let serves = match self.kind {
                Kind::Stream => state.phase == Phase::Listening,
                Kind::Datagram => true,
                Kind::Ping => false,
            };
            let Some(space) = state.space.clone().filter(|_| serves) else { return };
            let Some((_, port)) = state.local else { return };
            (space, port)
        };
        // Noted before the list of what is published is read: a publish made
        // meanwhile finds it, or this finds the publish, or both.
        if let Some(me) = self.me.get() {
            space.host(me.clone());
        }
        // And before the space's places are looked at: a leave of a segment
        // meanwhile finds it, or this finds that the place its parts and
        // pools on the segment were made for has gone, and lets go of them,
        // or both.
        let lo = space.lo();
        let left = |interface: &InterfaceRef, address: Option<IpAddress>| {
            matches!(interface, InterfaceRef::Space(_))
                && !interface.is(&lo)
                && !space.holds(interface, address)
        };
        Self::release_on(&mut self.locked(), left);
        for entry in space.entries_for(self.kind.protocol(), port).into_iter().flatten() {
            self.publish(&entry);
        }
    }

    /// Binds it, under its lock, to `endpoint`: with a port of its own
    /// through `authority`, or with port 0 to one the kernel picks, which
    /// connecting needs no authority for.
    fn bind_locked(
        &self,
        state: &mut State,
        endpoint: Endpoint,
        authority: Option<&Authority>,
    ) -> Result<(), Status> {
        let (address, port) = endpoint;
        if let Some(address) = address
            && stacks_for(state.space.as_deref(), Some(address), 0, Versions::Both, port)
                .next()
                .is_none()
        {
            return Err(status(Kernel::AddressNotAvailable));
        }
        // One bound to an address takes its version's alone, and a ping
        // socket its family's.
        let versions = match (address, self.kind) {
            (_, Kind::Ping) if state.v6 => Versions::Ipv6,
            (_, Kind::Ping) => Versions::Ipv4,
            (None, _) => state.versions(),
            (Some(IpAddress::Ipv4(_)), _) => Versions::Ipv4,
            (Some(IpAddress::Ipv6(_)), _) => Versions::Ipv6,
        };
        // Datagram sockets that reuse a port share it (ADR 0336).
        let reuse =
            if self.kind == Kind::Datagram { state.options.reuses() } else { ports::Reuse::NONE };
        let protocol = self.kind.protocol();
        let tables = state.tables(protocol);
        let held = if port == 0 {
            Tables::take_any(tables, protocol, versions, reuse)
                .ok_or(status(Kernel::AddressInUse))?
        } else if self.kind == Kind::Ping {
            // An echo identifier is no port: any free one is the socket's.
            Tables::take(tables, Protocol::Ping, versions, port)
                .ok_or(status(Kernel::AddressInUse))?
        } else {
            let authority = authority.ok_or(status(Kernel::InvalidArgument))?;
            if !authority.rights.contains(Rights::RECEIVE) {
                return Err(Kernel::MissingRights.status(u32::from(Rights::RECEIVE.bits())));
            }
            if !authority.receives_on(port) {
                return Err(status(Kernel::OutOfRange));
            }
            // A port below the space's first unprivileged one is the
            // control right's alone, as Linux's is CAP_NET_BIND_SERVICE's.
            if let Some(space) = &state.space
                && u32::from(port) < space.settings().unprivileged_start
                && !authority.rights.contains(Rights::CONTROL)
            {
                return Err(Kernel::MissingRights.status(u32::from(Rights::CONTROL.bits())));
            }
            // Sockets on other interfaces may hold it too (ADR 0191).
            Tables::take_on(tables, protocol, versions, port, state.options.device, reuse)
                .ok_or(status(Kernel::AddressInUse))?
        };
        let port = held.port();
        if self.kind == Kind::Datagram {
            // It receives from now on.
            state.datagram_parts(address, port)?;
        }
        // Listening needs the receive right for the port it holds, whether
        // the program named it or the kernel picked it: a holder granted
        // only some ports offers nothing on any other (ADR 0183, ADR 0415).
        state.may_listen = self.kind != Kind::Ping
            && authority.is_some_and(|authority| authority.receives_on(port));
        state.inbound = state.may_listen
            && authority.is_some_and(|authority| authority.rights.contains(Rights::INBOUND));
        state.local = Some((address, port));
        state.held = Some(held);
        // The machine's firewall knows the machine's sockets: a space's are
        // reached through what it published.
        if self.kind == Kind::Datagram && state.may_listen && state.space.is_none() {
            state.listening = firewall::listen(listener(state, Protocol::Udp, versions, port));
        }
        if self.kind != Kind::Stream && state.options.receive_errors {
            self.watch(state)?;
        }
        Ok(())
    }

    /// Watches it for the ICMP errors about what it sends, as it is now
    /// (ADR 0345): a datagram or ping socket with a port or identifier
    /// that asked for errors or is connected; or no longer.
    fn watch(&self, state: &mut State) -> Result<(), Status> {
        let wanted =
            self.kind != Kind::Stream && (state.options.receive_errors || state.peer.is_some());
        let Some((address, port)) = state.local.filter(|_| wanted) else {
            if state.watched {
                errors::unwatch(self.id);
                state.watched = false;
            }
            return Ok(());
        };
        let sink = match &state.errors {
            Some(sink) => sink.clone(),
            None => state.errors.insert(Sink::new(self.waiters.clone())?).clone(),
        };
        let (protocol, versions) = match (self.kind, address) {
            (Kind::Ping, _) if state.v6 => (Protocol::Ping, Versions::Ipv6),
            (Kind::Ping, _) => (Protocol::Ping, Versions::Ipv4),
            (_, None) => (Protocol::Udp, state.versions()),
            (_, Some(IpAddress::Ipv4(_))) => (Protocol::Udp, Versions::Ipv4),
            (_, Some(IpAddress::Ipv6(_))) => (Protocol::Udp, Versions::Ipv6),
        };
        errors::watch(Watch {
            socket: self.id,
            protocol,
            port,
            versions,
            local: address,
            device: state.options.device,
            peer: state.peer,
            queue: state.options.receive_errors,
            sink,
        })?;
        state.watched = true;
        Ok(())
    }

    /// Takes the oldest ICMP error it heard that waits (radix-file(2)'s
    /// `receive_error`, ADR 0345), and says whether it is an IPv6 socket.
    pub fn receive_error(&self) -> Result<(Heard, bool), Status> {
        if self.kind == Kind::Stream {
            return Err(status(Kernel::NotSupported));
        }
        let state = self.locked();
        let heard = state.errors.as_ref().and_then(|sink| sink.take());
        heard.map(|heard| (heard, state.v6)).ok_or(status(Kernel::WouldBlock))
    }

    /// Binds it, if it is not, to any address and a port the kernel picks:
    /// before it connects or sends.
    fn bind_if_not(&self, state: &mut State) -> Result<(), Status> {
        if state.local.is_none() { self.bind_locked(state, (None, 0), None) } else { Ok(()) }
    }

    /// Has it listen (radix-file(2)'s `listen`).
    pub fn listen(&self, backlog: u32) -> Result<(), Status> {
        if self.kind != Kind::Stream {
            return Err(status(Kernel::NotSupported));
        }
        let backlog = u64::from(backlog).clamp(1, radix_abi::file::BACKLOG_MAX) as usize;
        let backlog = backlog.min(WAITING_MAX);
        let mut state = self.locked();
        match state.phase {
            // Listening again changes its backlog, as on Linux.
            Phase::Listening => {
                for pool in &state.pools {
                    pool.members.lock().backlog = backlog;
                }
                return Ok(());
            }
            Phase::Connecting | Phase::Connected => return Err(status(Kernel::InvalidArgument)),
            Phase::Fresh => {}
        }
        let Some((address, port)) = state.local.filter(|_| state.may_listen) else {
            return Err(Kernel::MissingRights.status(u32::from(Rights::RECEIVE.bits())));
        };
        let mut pools = Vec::new_in(kmalloc());
        pools.try_reserve_exact(net::MAX_INTERFACES).map_err(|_| status(Kernel::NoMemory))?;
        let version = state.version();
        let (device, versions) = (state.options.device, state.versions());
        let stacks = stacks_for(state.space.as_deref(), address, device, versions, port);
        for (interface, bound) in stacks {
            let shape = Shape { address: bound, port, version, options: state.options };
            match ListenPool::start(&interface, shape, backlog, &state.wakers, None) {
                // Room was reserved for every interface's.
                Ok(pool) => {
                    let _ = pools.push_within_capacity(pool);
                }
                Err(err) => {
                    release_pools(&mut pools);
                    return Err(err);
                }
            }
        }
        if pools.is_empty() {
            return Err(status(Kernel::NoBuffers));
        }
        state.pools = pools;
        state.phase = Phase::Listening;
        // Each connection made is for one thread waiting in `accept`.
        self.waiters.accepts();
        let versions = match address {
            None => state.versions(),
            Some(IpAddress::Ipv4(_)) => Versions::Ipv4,
            Some(IpAddress::Ipv6(_)) => Versions::Ipv6,
        };
        if state.space.is_none() {
            state.listening = firewall::listen(listener(&state, Protocol::Tcp, versions, port));
        }
        drop(state);
        // A socket of a space serves what is published to its port.
        self.hosted();
        Ok(())
    }

    /// Takes a connection made to it, waiting for one unless
    /// `non_blocking`, for [`accept`]. Never inlined, for `accept`'s frame's
    /// budget (ADR 0058).
    #[inline(never)]
    fn take(&self, non_blocking: bool) -> Result<Taken, Status> {
        let timeout = self.locked().options.receive_timeout_ns;
        self.wait(Way::Receive, non_blocking, timeout, Kernel::WouldBlock, "accept", |state| {
            if state.phase != Phase::Listening {
                return Err(status(Kernel::InvalidArgument));
            }
            let Some(mut part) = state.pools.iter().find_map(|pool| pool.take()) else {
                return Ok(None);
            };
            let (local, peer) = {
                let mut stack = part.interface.stack.lock();
                let socket = stack.socket_mut::<tcp::Socket<'static>>(part.handle);
                let ends = socket.map(|socket| {
                    state.options.apply(socket, &part.interface, true);
                    (socket.local_endpoint(), socket.remote_endpoint())
                });
                ends.unwrap_or((None, None))
            };
            part.interface.kick();
            // A connection a publication took shows the space's address
            // and the container's port as its own end, and the real
            // client's as its peer.
            let container = state
                .pools
                .iter()
                .find(|pool| pool.id == part.pool)
                .and_then(|pool| pool.container);
            let shown = container
                .zip(state.space.as_ref())
                .zip(peer)
                .map(|((port, space), peer)| (Some(space.shown_for(peer.addr)), port));
            // A connection on a segment is counted by the place at its
            // address there, and one a publication took by the space's
            // first place, as Linux's container takes it on its first
            // network's link.
            part.counters = state.space.as_ref().and_then(|space| match &part.interface {
                InterfaceRef::Space(_) => local.and_then(|ip| space.counters_at(ip.addr)),
                InterfaceRef::Machine(_) => space.first_counters(),
            });
            Ok(Some(Taken {
                part,
                local: shown.or(local.map(|ip| (Some(ip.addr), ip.port))),
                peer: peer.map(|ip| (ip.addr, ip.port)),
                options: state.options,
                v6: state.v6,
            }))
        })
    }

    /// Has `taken`, a connection its listening socket took, connect it, a
    /// new stream socket that no one else has yet.
    fn have(&self, taken: Taken) {
        let mut state = self.locked();
        state.phase = Phase::Connected;
        state.local = taken.local;
        state.peer = taken.peer;
        state.scope = taken.part.interface.index();
        state.options = taken.options;
        state.v6 = taken.v6;
        // Its own waiters hear of the connection from now on.
        let Wakers { receive, send } = &state.wakers;
        taken.part.interface.stack.lock().set_wakers(taken.part.handle, receive, send);
        // Room for one part was reserved when it was made.
        let _ = state.parts.push_within_capacity(taken.part);
    }

    /// Gives up the connection [`have`](Self::have) gave it, which no one
    /// used: it is fresh again.
    fn give_up(&self) -> Option<Part> {
        let mut state = self.locked();
        let part = state.parts.pop()?;
        state.phase = Phase::Fresh;
        state.local = None;
        state.peer = None;
        Some(part)
    }

    /// Takes back `part`, a connection [`take`](Self::take) took that did
    /// not go where it was going, to the front of the connections that
    /// wait, so that the next `accept` takes it, and wakes a thread waiting
    /// in `accept` for it. One that can no longer wait, as there is no
    /// memory for it, is reset.
    fn give_back(&self, part: Part) {
        let state = self.locked();
        let pool = state.pools.iter().find(|pool| pool.id == part.pool);
        match pool {
            Some(pool) if state.phase == Phase::Listening => pool.give_back(part),
            _ => {
                drop(state);
                release_part(part, false, &mut None);
            }
        }
    }

    /// Connects it to `given` (radix-file(2)'s `connect_address`), the
    /// caller having checked the send right: waits for a stream socket's
    /// connection unless `non_blocking`.
    pub fn connect(&self, given: Given, non_blocking: bool) -> Result<(), Status> {
        let (to, scope) = {
            let state = self.locked();
            // A ping socket's address has no port, as on Linux.
            match state.destination(given)? {
                ((ip, port), scope) if port != 0 || self.kind == Kind::Ping => ((ip, port), scope),
                _ => return Err(status(Kernel::InvalidArgument)),
            }
        };
        if self.kind != Kind::Stream {
            let mut state = self.locked();
            self.bind_if_not(&mut state)?;
            state.peer = Some(to);
            state.scope = scope;
            state.phase = Phase::Connected;
            // It hears errors about what it sends there from now on.
            return self.watch(&mut state);
        }
        let timeout = {
            let mut state = self.locked();
            match state.phase {
                Phase::Fresh => {
                    state.start_connection(to, scope)?;
                    if non_blocking {
                        return Err(status(Kernel::InProgress));
                    }
                }
                // As on Linux, connecting again while the connection is
                // being made says how it went: made, failed, or not yet.
                Phase::Connecting => match state.settle() {
                    Ok(true) => return Ok(()),
                    Ok(false) if non_blocking => return Err(status(Kernel::Already)),
                    Ok(false) => {}
                    Err(err) => return Err(err),
                },
                Phase::Connected => return Err(status(Kernel::Connected)),
                Phase::Listening => return Err(status(Kernel::InvalidArgument)),
            }
            state.options.send_timeout_ns
        };
        self.wait(Way::Send, false, timeout, Kernel::InProgress, "connect", |state| {
            match state.phase {
                Phase::Connecting => state.settle().map(|done| done.then_some(())),
                Phase::Connected => Ok(Some(())),
                // Another thread saw it fail.
                _ => {
                    let error = core::mem::take(&mut state.error);
                    Err(if error == 0 { status(Kernel::Refused) } else { Status(error) })
                }
            }
        })
    }

    /// Sends `data`, waiting for room unless `non_blocking`: a stream
    /// socket's bytes, all of them unless a signal or the timeout comes
    /// after some went; or for a datagram socket, one datagram to where
    /// it is connected, or to `to`. A stream socket that cannot send any
    /// more fails with gone, raising SIGPIPE if `signal`.
    pub fn send(
        &self,
        data: &dyn In,
        to: Option<Given>,
        non_blocking: bool,
        signal: bool,
    ) -> Result<usize, Status> {
        if self.kind != Kind::Stream {
            let to = match to {
                Some(given) => Some(self.locked().destination(given)?),
                None => None,
            };
            if self.kind == Kind::Ping {
                return self.send_ping(data, to.map(|((ip, _), scope)| (ip, scope)), non_blocking);
            }
            return self.send_datagram(data, to, non_blocking);
        }
        let timeout = self.locked().options.send_timeout_ns;
        let mut sent = 0;
        let result =
            self.wait(Way::Send, non_blocking, timeout, Kernel::WouldBlock, "send", |state| {
                loop {
                    if state.shut_write {
                        return Err(status(Kernel::Gone));
                    }
                    let Some(index) = state.connection()? else { return Ok(None) };
                    let peer = state.peer;
                    let part = &mut state.parts[index];
                    let interface = &part.interface;
                    let mut stack = interface.stack.lock();
                    let Some(socket) = stack.socket_mut::<tcp::Socket<'static>>(part.handle) else {
                        return Err(status(Kernel::Gone));
                    };
                    if !socket.may_send() {
                        return Err(status(Kernel::Gone));
                    }
                    let (mut copied, mut tried) = (Ok(true), 0);
                    let mut write = |room: &mut [u8]| {
                        tried = room.len().min(data.len() - sent);
                        copied = data.get_now(sent, &mut room[..tried]);
                        if matches!(copied, Ok(true)) { (tried, tried) } else { (0, 0) }
                    };
                    // Straight into the other end's buffer, when it is a socket
                    // on the same interface, which reads them as soon as its
                    // program does (ADR 0186); else into the connection's own,
                    // for the stack to send.
                    let now = sched::now_ns();
                    // Whether it would go faster with a longer buffer.
                    let mut slow = false;
                    let (wrote, across) =
                        match stack.send_across(part.handle, &mut part.other, now, &mut write) {
                            Across::Passed(wrote, _) => (wrote, true),
                            Across::Full => (0, true),
                            Across::Packets => {
                                let socket = stack.socket_mut::<tcp::Socket<'static>>(part.handle);
                                let wrote = socket.map_or(0, |socket| {
                                    let wrote = socket.send(&mut write).unwrap_or(0);
                                    slow = socket.wants_transmit_buffer();
                                    wrote
                                });
                                (wrote, false)
                            }
                        };
                    let mtu = stack.mtu();
                    drop(stack);
                    if wrote > 0 {
                        // The other end hears of bytes in packets from the
                        // poll that delivers them; passing bytes straight
                        // across woke it already (ADR 0550).
                        if !across {
                            interface.kick();
                        }
                        part.count(true, stream_packets(wrote, mtu, tcp_headers(peer)));
                    }
                    sent += wrote;
                    // A page that was not there is made without the stack's lock,
                    // which its interface's thread needs, and the copy tried again.
                    let failed = match copied {
                        Ok(true) => None,
                        Ok(false) => data.fault_in(sent, tried).err(),
                        Err(err) => Some(err),
                    };
                    if let Some(err) = failed {
                        return if sent > 0 { Ok(Some(())) } else { Err(super::status(err)) };
                    }
                    if matches!(copied, Ok(false)) {
                        continue;
                    }
                    if slow && part.grow(Buffer::Transmit) {
                        self.note_grown(state);
                        if sent < data.len() {
                            continue;
                        }
                    }
                    if sent == data.len() || (non_blocking && sent > 0) {
                        return Ok(Some(()));
                    }
                    return Ok(None);
                }
            });
        match result {
            Ok(()) => Ok(sent),
            Err(_) if sent > 0 => Ok(sent),
            Err(err) if err == status(Kernel::Gone) => pipe::broken(0, signal),
            Err(err) => Err(err),
        }
    }

    /// Sends `data` as one datagram, to `to` (through the interface its
    /// scope numbers, for a link-local address) or where it is connected.
    fn send_datagram(
        &self,
        data: &dyn In,
        to: Option<(Peer, u32)>,
        non_blocking: bool,
    ) -> Result<usize, Status> {
        let (way, timeout) = {
            let mut state = self.locked();
            if state.shut_write {
                return pipe::broken(0, false);
            }
            if let Some(error) = state.take_error() {
                return Err(error);
            }
            let connected = state.peer.map(|peer| (peer, state.scope));
            let (to, scope) = to.or(connected).ok_or(status(Kernel::NotConnected))?;
            if to.1 == 0 {
                return Err(status(Kernel::InvalidArgument));
            }
            self.bind_if_not(&mut state)?;
            let way = state.way(to, scope)?;
            let interface = way.interface.clone();
            let (room, broadcast) = {
                let stack = interface.stack.lock();
                let (headers, broadcast) = match to.0 {
                    IpAddress::Ipv4(ip) => {
                        (UDP_HEADERS, ip.is_broadcast() || stack.is_broadcast(ip))
                    }
                    IpAddress::Ipv6(_) => (UDP_HEADERS_IPV6, false),
                };
                (stack.mtu().saturating_sub(headers), broadcast)
            };
            if broadcast && !state.options.broadcast {
                // As on Linux, a program sends to everyone only when it
                // says it means to (SO_BROADCAST).
                return Err(status(Kernel::Broadcast));
            }
            if data.len() > room.min(memory::UDP_BUFFER) {
                return Err(status(Kernel::MessageTooLong));
            }
            // A hop limit of 0 keeps a group's datagrams on this machine,
            // whose own sockets do not get them: none goes (ADR 0336).
            if to.0.is_multicast() && state.options.multicast_hops == 0 {
                return Ok(data.len());
            }
            // What goes out through the machine's stack has a part there.
            if way.outside {
                state.outside_part(&way)?;
            }
            (way, state.options.send_timeout_ns)
        };
        let endpoint = IpEndpoint::new(way.to.0, way.to.1);
        let interface = &way.interface;
        let len = data.len();
        self.wait(Way::Send, non_blocking, timeout, Kernel::WouldBlock, "send", |state| {
            // The datagram is copied in first, with only the socket's lock
            // held: smoltcp sends what it has room for once it is given it,
            // and copying may wait for a page, which must not hold up the
            // stack.
            if state.bounce.as_ref().is_none_or(|bounce| bounce.len() < len) {
                let size = len.next_power_of_two().clamp(BOUNCE_FIRST, memory::UDP_BUFFER);
                let bounce = radix_mm::bytes::zeroed(size, kmalloc());
                state.bounce = Some(bounce.map_err(|_| status(Kernel::NoMemory))?);
            }
            let bounce = state.bounce.as_mut().map_or(&mut [][..], |bounce| &mut bounce[..len]);
            data.get(0, bounce).map_err(super::status)?;
            let part = state
                .parts
                .iter()
                .find(|part| part.serves(&way))
                .ok_or(status(Kernel::Unreachable))?;
            let bounce = state.bounce.as_ref().map_or(&[][..], |bounce| &bounce[..len]);
            let bound_to_any = state.local.is_some_and(|(address, _)| address.is_none());
            let mut stack = interface.stack.lock();
            // An interface with no address of its own sends from 0.0.0.0,
            // as smoltcp would otherwise drop the datagram; to IPv6, from
            // the address the interface picks, as smoltcp's own picking
            // knows nothing of temporary addresses.
            let from = match endpoint.addr {
                // On a segment, from the space's address there, not another
                // member's.
                _ if way.from.is_some() && !way.outside => way.from,
                IpAddress::Ipv4(_) if bound_to_any && stack.ipv4().is_none() => {
                    Some(IpAddress::Ipv4(Ipv4Address::UNSPECIFIED))
                }
                IpAddress::Ipv6(_) if bound_to_any => stack.source_for(endpoint.addr),
                _ => None,
            };
            let mut meta = udp::UdpMetadata { local_address: from, ..endpoint.into() };
            // The hop limit it is sent with now, whatever the socket's is
            // when it goes.
            meta.hop_limit = Some(if endpoint.addr.is_multicast() {
                state.options.multicast_hops.max(1)
            } else {
                state.options.time_to_live
            });
            // Straight into the socket it is for, when that is another of
            // the loopback interface's, which wakes its reader (ADR 0553);
            // else in a packet, which the interface's poll sends.
            // What goes through a place of the space's is counted there
            // (ADR 0943), and what could not go as its link's error.
            let counters = way.counters.as_deref();
            let sent = || {
                if let Some(counters) = counters {
                    let (packets, bytes) = datagram_packet(len, udp_headers(endpoint.addr));
                    counters.sent(packets, bytes);
                }
            };
            if stack.send_datagram_across(part.handle, &meta, bounce) {
                sent();
                return Ok(Some(len));
            }
            let socket = stack
                .socket_mut::<udp::Socket<'static>>(part.handle)
                .ok_or(status(Kernel::Unreachable))?;
            match socket.send_slice(bounce, meta) {
                Ok(()) => {
                    drop(stack);
                    interface.kick();
                    sent();
                    Ok(Some(len))
                }
                Err(udp::SendError::BufferFull) => Ok(None),
                Err(udp::SendError::Unaddressable) => {
                    if let Some(counters) = counters {
                        counters.send_failed();
                    }
                    Err(status(Kernel::Unreachable))
                }
            }
        })
    }

    /// Receives into `out`, waiting unless `non_blocking`: a stream
    /// socket's bytes, 0 at the end; a datagram socket's next datagram,
    /// of which what `out` has no room for is lost. With `peek`, what
    /// came stays, for the next receive to take again (MSG_PEEK, ADR
    /// 0341). Returns how many bytes came, and from where.
    pub fn receive(
        &self,
        out: &mut dyn Out,
        non_blocking: bool,
        peek: bool,
    ) -> Result<Received, Status> {
        let timeout = self.locked().options.receive_timeout_ns;
        self.wait(Way::Receive, non_blocking, timeout, Kernel::WouldBlock, "receive", |state| {
            if state.shut_read {
                return Ok(Some(Received::of(0, state.peer, state.scope)));
            }
            // An ICMP error comes before what waits, as on Linux.
            if let Some(error) = state.take_error() {
                return Err(error);
            }
            match self.kind {
                Kind::Stream if peek => peek_stream(state, out),
                Kind::Stream => receive_stream(self, state, out),
                Kind::Datagram => receive_datagram(state, out, peek),
                Kind::Ping => receive_ping(state, out, peek),
            }
        })
    }

    /// Whether its packet_info option is set (`receive_message`).
    pub fn packet_info(&self) -> bool {
        self.locked().options.packet_info
    }

    /// Sends `data`, an echo request, waiting for room unless
    /// `non_blocking`, to `to` (through the interface its scope numbers,
    /// for a link-local address) or where it is connected: a ping
    /// socket's (ADR 0336). Its identifier is made the socket's, and its
    /// checksum is made as it goes.
    fn send_ping(
        &self,
        data: &dyn In,
        to: Option<(IpAddress, u32)>,
        non_blocking: bool,
    ) -> Result<usize, Status> {
        let (way, ident, timeout) = {
            let mut state = self.locked();
            if state.shut_write {
                return pipe::broken(0, false);
            }
            if let Some(error) = state.take_error() {
                return Err(error);
            }
            let connected = state.peer.map(|(ip, _)| (ip, state.scope));
            let (to, scope) = to.or(connected).ok_or(status(Kernel::NotConnected))?;
            // ICMPv6 reaches no IPv4 machine.
            if state.v6 != matches!(to, IpAddress::Ipv6(_)) {
                return Err(status(Kernel::InvalidArgument));
            }
            self.bind_if_not(&mut state)?;
            let ident = state.local.map_or(0, |(_, ident)| ident);
            let way = state.way((to, 0), scope)?;
            let interface = way.interface.clone();
            let (room, broadcast) = {
                let stack = interface.stack.lock();
                let (header, broadcast) = match to {
                    IpAddress::Ipv4(ip) => {
                        (IPV4_HEADER, ip.is_broadcast() || stack.is_broadcast(ip))
                    }
                    IpAddress::Ipv6(_) => (IPV6_HEADER, false),
                };
                (stack.mtu().saturating_sub(header), broadcast)
            };
            if broadcast && !state.options.broadcast {
                return Err(status(Kernel::Broadcast));
            }
            if data.len() < ECHO_HEADER {
                return Err(status(Kernel::InvalidArgument));
            }
            if data.len() > room.min(memory::PING_BUFFER) {
                return Err(status(Kernel::MessageTooLong));
            }
            state.ping_part(&way, ident)?;
            (way, ident, state.options.send_timeout_ns)
        };
        let (to, interface) = (way.to.0, &way.interface);
        let len = data.len();
        self.wait(Way::Send, non_blocking, timeout, Kernel::WouldBlock, "send", |state| {
            if state.bounce.as_ref().is_none_or(|bounce| bounce.len() < len) {
                let size = len.next_power_of_two().clamp(BOUNCE_FIRST, memory::PING_BUFFER);
                let bounce = radix_mm::bytes::zeroed(size, kmalloc());
                state.bounce = Some(bounce.map_err(|_| status(Kernel::NoMemory))?);
            }
            let request = if state.v6 { ECHO_REQUEST_V6 } else { ECHO_REQUEST };
            let bounce = state.bounce.as_mut().map_or(&mut [][..], |bounce| &mut bounce[..len]);
            data.get(0, bounce).map_err(super::status)?;
            // An echo request, as Linux's ping sockets take alone.
            if bounce[0] != request || bounce[1] != 0 {
                return Err(status(Kernel::InvalidArgument));
            }
            bounce[4..6].copy_from_slice(&ident.to_be_bytes());
            let part = state
                .parts
                .iter()
                .find(|part| part.serves(&way))
                .ok_or(status(Kernel::Unreachable))?;
            let bounce = state.bounce.as_ref().map_or(&[][..], |bounce| &bounce[..len]);
            let mut stack = interface.stack.lock();
            let socket = stack
                .socket_mut::<icmp::Socket<'static>>(part.handle)
                .ok_or(status(Kernel::Unreachable))?;
            // With the hop limit it has now, as a datagram goes.
            match socket.send_slice_with_hop_limit(bounce, to, state.options.time_to_live) {
                Ok(()) => {
                    drop(stack);
                    interface.kick();
                    Ok(Some(len))
                }
                Err(icmp::SendError::BufferFull) => Ok(None),
                Err(icmp::SendError::Unaddressable) => Err(status(Kernel::Unreachable)),
            }
        })
    }

    /// Shuts it for reading, writing or both (radix-file(2)'s
    /// `shutdown`): a stream socket's connection sends its FIN.
    pub fn shutdown(&self, read: bool, write: bool) -> Result<(), Status> {
        let mut state = self.locked();
        if state.phase != Phase::Connected && state.phase != Phase::Connecting {
            return Err(status(Kernel::NotConnected));
        }
        state.shut_read |= read;
        if write && !state.shut_write {
            state.shut_write = true;
            if self.kind == Kind::Stream
                && let Some(part) = state.parts.first()
            {
                if let Some(socket) =
                    part.interface.stack.lock().socket_mut::<tcp::Socket<'static>>(part.handle)
                {
                    socket.close();
                }
                part.interface.kick();
            }
        }
        drop(state);
        // Its other threads' calls may fail now.
        self.waiters.changed();
        Ok(())
    }

    /// Where it is bound, or with `peer` where it is connected, as an
    /// Address's bytes.
    pub fn name(&self, peer: bool) -> Result<[u8; Address::SIZE], Status> {
        let mut state = self.locked();
        // A connection being made may have been made since: the other end
        // may have accepted it, and asks for this end's name.
        if peer && state.phase == Phase::Connecting {
            let _ = state.connection();
        }
        // One that has ended, reset or closed both ways, has no peer any
        // more, as on Linux, though what came before is still received:
        // a TLS client finds a server that wrote and reset this way.
        if peer && self.kind == Kind::Stream && state.phase == Phase::Connected {
            let open = state.parts.first().is_some_and(|part| {
                let stack = part.interface.stack.lock();
                stack.socket::<tcp::Socket<'static>>(part.handle).is_some_and(|socket| {
                    !matches!(socket.state(), tcp::State::Closed | tcp::State::TimeWait)
                })
            });
            if !open {
                return Err(status(Kernel::NotConnected));
            }
        }
        let endpoint = if peer {
            let peer = state.peer.filter(|_| state.phase == Phase::Connected);
            peer.map(|(ip, port)| (Some(ip), port)).ok_or(status(Kernel::NotConnected))?
        } else if let Some(shown) = state.shown {
            // Its part is on the machine's stack, at an address and port of
            // the machine's: the program's are its space's.
            shown
        } else {
            match (state.local.unwrap_or((None, 0)), state.peer) {
                // A datagram socket connected from any address is at the
                // one it sends to its peer from, as on Linux.
                ((None, port), Some(to)) if state.phase == Phase::Connected => {
                    let way = state.way(to, state.scope).ok();
                    (way.and_then(|way| State::source_of(&way)), port)
                }
                (local, _) => local,
            }
        };
        Ok(address_of(endpoint, state.v6, state.scope))
    }

    /// The port it is bound to, or a ping socket's identifier: 0 if it is
    /// not bound.
    pub fn local_port(&self) -> u16 {
        self.locked().local.map_or(0, |(_, port)| port)
    }

    /// Whether it listens, and whether it is connected.
    pub fn listens_and_connected(&self) -> (bool, bool) {
        let phase = self.locked().phase;
        (phase == Phase::Listening, phase == Phase::Connected)
    }

    /// Reads, and with `set` sets, `option` (radix-file(2)'s
    /// `socket_option`), returning it as it was.
    pub fn option(&self, option: SocketOption, set: Option<u64>) -> Result<u64, Status> {
        let mut state = self.locked();
        let held = state.stream_buffer(option);
        let flag = |on: bool| u64::from(on);
        let options = &mut state.options;
        let old = match option {
            SocketOption::ReuseAddress => flag(options.reuse_address),
            SocketOption::KeepAlive => flag(options.keep_alive),
            SocketOption::KeepIdle => u64::from(options.keep_idle_secs),
            SocketOption::KeepInterval => u64::from(options.keep_interval_secs),
            SocketOption::KeepCount => u64::from(options.keep_count),
            SocketOption::NoDelay => flag(options.no_delay),
            SocketOption::Broadcast => flag(options.broadcast),
            SocketOption::TimeToLive => u64::from(options.time_to_live),
            SocketOption::TypeOfService => u64::from(options.type_of_service),
            SocketOption::ReceiveTimeout => options.receive_timeout_ns,
            SocketOption::SendTimeout => options.send_timeout_ns,
            SocketOption::MulticastInterface => u64::from(options.multicast_interface),
            SocketOption::MulticastHops => u64::from(options.multicast_hops),
            SocketOption::MulticastLoop => flag(options.multicast_loop),
            SocketOption::ReusePort => flag(options.reuse_port),
            SocketOption::PacketInfo => flag(options.packet_info),
            SocketOption::Linger => u64::from(options.linger),
            SocketOption::QuickAck => flag(options.quick_ack),
            SocketOption::OutOfBandInline => flag(options.out_of_band_inline),
            SocketOption::V6Only => {
                if !state.v6 {
                    return Err(status(Kernel::NotSupported));
                }
                let old = flag(state.options.v6_only);
                if let Some(value) = set {
                    // As on Linux, before it is bound.
                    if state.local.is_some() {
                        return Err(status(Kernel::InvalidArgument));
                    }
                    state.options.v6_only = value != 0;
                }
                return Ok(old);
            }
            SocketOption::Family => {
                if set.is_some() {
                    return Err(status(Kernel::InvalidArgument));
                }
                let family = if state.v6 { AddressFamily::Ipv6 } else { AddressFamily::Ipv4 };
                return Ok(u64::from(family.raw()));
            }
            SocketOption::BindToDevice => {
                let Some(value) = set else { return Ok(u64::from(options.device)) };
                let old = u64::from(options.device);
                return self.bind_to_device(&mut state, value).map(|()| old);
            }
            SocketOption::ReceiveBuffer | SocketOption::SendBuffer => match self.kind {
                Kind::Stream => held,
                Kind::Datagram => memory::UDP_BUFFER as u64,
                Kind::Ping => memory::PING_BUFFER as u64,
            },
            SocketOption::Error => {
                if set.is_some() {
                    return Err(status(Kernel::InvalidArgument));
                }
                let error = core::mem::replace(&mut state.error, 0);
                return Ok(if error == 0 {
                    state.take_error().map_or(0, |error| error.0)
                } else {
                    error
                });
            }
            SocketOption::ReceiveErrors => {
                let old = flag(options.receive_errors);
                let Some(value) = set else { return Ok(old) };
                if self.kind == Kind::Stream {
                    // Taken, and changing nothing: a stream socket hears
                    // no ICMP errors yet.
                    options.receive_errors = value != 0;
                    return Ok(old);
                }
                options.receive_errors = value != 0;
                // As on Linux, those that wait go when it is turned off.
                if value == 0
                    && let Some(sink) = &state.errors
                {
                    sink.clear();
                }
                self.watch(&mut state)?;
                return Ok(old);
            }
            // A Unix socket's alone (`socket`).
            SocketOption::PassCredentials | SocketOption::UnixKind => {
                return Err(status(Kernel::NotSupported));
            }
            SocketOption::Kind => {
                if set.is_some() {
                    return Err(status(Kernel::InvalidArgument));
                }
                return Ok(match self.kind {
                    Kind::Stream => u64::from(SocketType::Stream.raw()),
                    Kind::Datagram => u64::from(SocketType::Datagram.raw()),
                    Kind::Ping => u64::from(SocketType::Ping.raw()),
                });
            }
        };
        let Some(value) = set else { return Ok(old) };
        match option {
            SocketOption::ReuseAddress => options.reuse_address = value != 0,
            SocketOption::KeepAlive => options.keep_alive = value != 0,
            SocketOption::KeepIdle => options.keep_idle_secs = keep(value, KEEP_SECS_MAX)?,
            SocketOption::KeepInterval => {
                options.keep_interval_secs = keep(value, KEEP_SECS_MAX)?;
            }
            SocketOption::KeepCount => options.keep_count = keep(value, KEEP_COUNT_MAX)?,
            SocketOption::NoDelay => options.no_delay = value != 0,
            SocketOption::Broadcast => options.broadcast = value != 0,
            SocketOption::TimeToLive => {
                options.time_to_live = u8::try_from(value)
                    .ok()
                    .filter(|&ttl| ttl > 0)
                    .ok_or(status(Kernel::InvalidArgument))?;
            }
            SocketOption::ReceiveTimeout => options.receive_timeout_ns = value,
            SocketOption::SendTimeout => options.send_timeout_ns = value,
            SocketOption::MulticastInterface => {
                let index = u32::try_from(value).map_err(|_| File::NoDevice.status(0))?;
                if index != 0 && net::by_index(index).is_none() {
                    return Err(File::NoDevice.status(0));
                }
                options.multicast_interface = index;
            }
            SocketOption::MulticastHops => {
                options.multicast_hops =
                    u8::try_from(value).map_err(|_| status(Kernel::InvalidArgument))?;
            }
            SocketOption::MulticastLoop => options.multicast_loop = value != 0,
            SocketOption::ReusePort => options.reuse_port = value != 0,
            SocketOption::PacketInfo => options.packet_info = value != 0,
            SocketOption::Linger => {
                options.linger =
                    u32::try_from(value).map_err(|_| status(Kernel::InvalidArgument))?;
            }
            SocketOption::QuickAck => options.quick_ack = value != 0,
            SocketOption::OutOfBandInline => options.out_of_band_inline = value != 0,
            // Its low byte, as Linux keeps; every packet still goes with 0.
            SocketOption::TypeOfService => options.type_of_service = value as u8,
            // Taken, and changing nothing.
            _ => {}
        }
        // A connection takes them at once, and its interface looks again
        // at when its timers are due.
        let options = state.options;
        if self.kind == Kind::Stream && state.phase == Phase::Connected {
            for part in &state.parts {
                if let Some(socket) =
                    part.interface.stack.lock().socket_mut::<tcp::Socket<'static>>(part.handle)
                {
                    options.apply(socket, &part.interface, true);
                }
                part.interface.kick();
            }
        }
        for part in &state.parts {
            let mut stack = part.interface.stack.lock();
            match self.kind {
                Kind::Datagram => {
                    if let Some(socket) = stack.socket_mut::<udp::Socket<'static>>(part.handle) {
                        options.apply_udp(socket);
                    }
                }
                Kind::Ping => {
                    if let Some(socket) = stack.socket_mut::<icmp::Socket<'static>>(part.handle) {
                        socket.set_hop_limit(Some(options.time_to_live));
                    }
                }
                Kind::Stream => {}
            }
        }
        Ok(old)
    }

    /// Joins the multicast group `given`, or with `join` false leaves it,
    /// on the interface numbered `index`, or for 0 the one the routes to
    /// the group go through (radix-file(2)'s `socket_group`, ADR 0336).
    pub fn group(&self, join: bool, given: Given, index: u32) -> Result<(), Status> {
        if self.kind != Kind::Datagram {
            return Err(status(Kernel::NotSupported));
        }
        let mut state = self.locked();
        // A space has no multicast.
        if state.space.is_some() {
            return Err(status(Kernel::NotSupported));
        }
        let group = match state.endpoint(given)? {
            ((Some(group), _), _) if group.is_multicast() => group,
            _ => return Err(status(Kernel::InvalidArgument)),
        };
        // No such interface, or for 0 none the group's routes go through:
        // ENODEV, as on Linux.
        let no_device = File::NoDevice.status(0);
        let interface = match index {
            0 => state.route_group(group, 0).map_err(|_| no_device)?,
            index => net::by_index(index).ok_or(no_device)?,
        };
        let at = state
            .memberships
            .iter()
            .position(|m| m.group == group && core::ptr::eq(m.interface, interface));
        let joining = |stack: &mut radix_net::Stack<net::Card>, handle| {
            stack.socket_mut::<udp::Socket<'static>>(handle).map(|socket| {
                if join {
                    let _ = socket.join_group(group);
                } else {
                    socket.leave_group(group);
                }
            })
        };
        if !join {
            let Some(at) = at else { return Err(status(Kernel::AddressNotAvailable)) };
            state.memberships.swap_remove(at);
            let mut stack = interface.stack.lock();
            for part in state.parts.iter().filter(|part| part.interface.is(interface)) {
                joining(&mut stack, part.handle);
            }
            stack.leave(group);
            drop(stack);
            interface.kick();
            return Ok(());
        }
        if at.is_some() {
            return Err(status(Kernel::AddressInUse));
        }
        if state.memberships.len() >= MEMBERSHIPS_MAX {
            return Err(status(Kernel::NoBuffers));
        }
        state.memberships.try_reserve(1).map_err(|_| status(Kernel::NoMemory))?;
        let mut stack = interface.stack.lock();
        stack.join(group).map_err(|_| status(Kernel::NoBuffers))?;
        for part in state.parts.iter().filter(|part| part.interface.is(interface)) {
            joining(&mut stack, part.handle);
        }
        drop(stack);
        // Room was reserved above.
        let _ = state.memberships.push_within_capacity(Membership { group, interface });
        // The routers hear of it as the interface next polls.
        interface.kick();
        Ok(())
    }

    /// Binds it, under its lock, to the interface numbered `device`, or
    /// to none for 0 (SO_BINDTODEVICE): before a stream socket connects
    /// or listens; a datagram socket already bound moves its parts to
    /// that interface, the datagrams waiting in the others lost. A socket
    /// that shares its port with those on other interfaces stays on its
    /// own.
    fn bind_to_device(&self, state: &mut State, device: u64) -> Result<(), Status> {
        let no_device = File::NoDevice.status(0);
        let device = u32::try_from(device).map_err(|_| no_device)?;
        let known = match &state.space {
            Some(space) => space.has_link(device),
            None => net::by_index(device).is_some(),
        };
        if device != 0 && !known {
            return Err(no_device);
        }
        if self.kind == Kind::Stream && state.phase != Phase::Fresh {
            return Err(status(Kernel::InvalidArgument));
        }
        if device == state.options.device {
            return Ok(());
        }
        if state.held.as_ref().is_some_and(Held::shared) {
            return Err(status(Kernel::InvalidArgument));
        }
        let was = core::mem::replace(&mut state.options.device, device);
        // A ping socket's parts are made again as its requests go.
        if self.kind == Kind::Ping {
            release_parts(&mut state.parts, false, None);
        }
        if let (Kind::Datagram, Some((address, port))) = (self.kind, state.local) {
            let mut old = core::mem::replace(&mut state.parts, Vec::new_in(kmalloc()));
            if let Err(err) = state.datagram_parts(address, port) {
                // Back as it was.
                state.options.device = was;
                state.parts = old;
                return Err(err);
            }
            release_parts(&mut old, false, None);
        }
        // Its errors are those that come by that interface now.
        if state.watched {
            self.watch(state)?;
        }
        Ok(())
    }

    /// How many bytes wait to be received: a stream socket's, or a
    /// datagram socket's next datagram's.
    pub fn pending(&self) -> usize {
        let state = self.locked();
        let mut pending = 0;
        for part in &state.parts {
            let mut stack = part.interface.stack.lock();
            pending += match self.kind {
                Kind::Stream => stack
                    .socket::<tcp::Socket<'static>>(part.handle)
                    .map_or(0, tcp::Socket::recv_queue),
                Kind::Datagram => stack
                    .socket_mut::<udp::Socket<'static>>(part.handle)
                    .and_then(|socket| socket.peek().ok().map(|(data, _)| data.len()))
                    .unwrap_or(0),
                Kind::Ping => stack
                    .socket_mut::<icmp::Socket<'static>>(part.handle)
                    .and_then(|socket| socket.peek().ok().map(|(data, _)| data.len()))
                    .unwrap_or(0),
            };
            if pending > 0 && self.kind != Kind::Stream {
                break;
            }
        }
        pending
    }

    /// The events `poll` finds on it, as Linux's. A connected stream
    /// socket's are those the last look found while nothing has changed
    /// since, which takes neither its state's lock nor its stack's (ADR
    /// 0771).
    pub fn events(&self) -> u16 {
        let seen = self.waiters.seen();
        if let Some(events) = self.waiters.kept(seen) {
            return events;
        }
        let mut state = self.state.lock();
        if self.kind != Kind::Stream {
            let mut events = poll::WRITABLE;
            for part in &state.parts {
                let stack = part.interface.stack.lock();
                let can_receive = match self.kind {
                    Kind::Datagram => stack
                        .socket::<udp::Socket<'static>>(part.handle)
                        .is_some_and(udp::Socket::can_recv),
                    _ => stack
                        .socket::<icmp::Socket<'static>>(part.handle)
                        .is_some_and(icmp::Socket::can_recv),
                };
                if can_receive {
                    events |= poll::READABLE;
                }
            }
            if state.shut_read {
                events |= poll::READABLE;
            }
            if state.errors.as_ref().is_some_and(|sink| sink.has_error()) {
                events |= poll::ERROR;
            }
            return events;
        }
        match state.phase {
            Phase::Fresh => poll::WRITABLE | poll::HANG_UP,
            Phase::Listening => {
                let waiting = state.pools.iter().any(|pool| pool.has_waiting());
                if waiting { poll::READABLE } else { 0 }
            }
            Phase::Connecting => match state.settle() {
                Ok(true) => connection_events(&mut state),
                Ok(false) => 0,
                Err(err) => {
                    state.error = err.0;
                    poll::WRITABLE | poll::ERROR | poll::HANG_UP
                }
            },
            Phase::Connected => {
                let events = connection_events(&mut state);
                self.waiters.keep(seen, events);
                events
            }
        }
    }
}

/// Takes a socket's `parts` out of their stacks: a connection that has
/// not ended is closed if the socket is `connected` through it, and left
/// to its interface to finish, holding `port`; else it is reset.
fn release_parts(parts: &mut Vec<Part, Kmalloc>, connected: bool, mut port: Option<Held>) {
    while let Some(part) = parts.pop() {
        release_part(part, connected, &mut port);
    }
}

/// Takes `part` out of its stack, as [`release_parts`] does: a
/// connection left to finish takes `port`.
fn release_part(part: Part, connected: bool, port: &mut Option<Held>) {
    let Part { interface, handle, leases, held, .. } = part;
    let mut stack = interface.stack.lock();
    match leases {
        Leases::Udp(leases) => {
            // Datagrams it sent that its interface's thread has not sent
            // yet go now, as Linux sends them in sendto: a program that
            // sends one and closes the socket at once must not lose it.
            // One that waits for its neighbour's address is still lost.
            if stack
                .socket_mut::<udp::Socket<'static>>(handle)
                .is_some_and(|socket| socket.send_queue() > 0)
            {
                drop(stack);
                interface.send_now();
                stack = interface.stack.lock();
            }
            memory::end_udp(&mut stack, handle, leases, interface.name.as_str());
        }
        Leases::Ping(leases) => {
            memory::end_ping(&mut stack, handle, leases, interface.name.as_str());
        }
        Leases::Tcp(leases) => {
            // A reset drops what the connection has yet to send. What the
            // program wrote goes first, as Linux sends it in the write: a
            // server that answers and closes with bytes unread gives its
            // answer, also when the thread of its card has not sent it yet.
            if stack.socket::<tcp::Socket<'static>>(handle).is_some_and(|socket| {
                socket.send_queue() > 0 && (!connected || socket.recv_queue() > 0)
            }) {
                drop(stack);
                interface.send_now();
                stack = interface.stack.lock();
            }
            let open = stack.socket_mut::<tcp::Socket<'static>>(handle).is_some_and(|socket| {
                match socket.state() {
                    tcp::State::Closed | tcp::State::Listen => false,
                    // Its own connection ends as connections do, but for
                    // bytes it received that no one read: they are lost,
                    // so the other end is told with a reset rather than an
                    // end, as on Linux (RFC 2525, 2.17), and a writer there
                    // learns at once that no one reads.
                    _ if connected => {
                        if socket.recv_queue() > 0 {
                            socket.abort();
                        } else {
                            socket.close();
                        }
                        true
                    }
                    // A listening socket's that no one took are reset.
                    _ => {
                        socket.abort();
                        true
                    }
                }
            });
            if open {
                // A connection out through the machine's stack holds its port
                // there; the space's own goes at once.
                let orphan = Orphan {
                    handle,
                    leases: Some(leases),
                    port: held.or_else(|| port.take()),
                    deadline_ns: sched::now_ns().saturating_add(net::ORPHAN_NS),
                };
                interface.adopt(&mut stack, orphan);
            } else {
                memory::end_tcp(&mut stack, handle, leases, interface.name.as_str());
            }
        }
    }
    drop(stack);
    interface.kick();
}

/// A UDP socket on `interface`, bound to `address` and `port`, kept to
/// `version` of IP when it is any address, with `options`, in the
/// multicast `groups` the socket joined there, waking `wakers`. Not inlined: the socket
/// it makes, with its groups, is large for its callers' stacks (ADR 0058).
#[inline(never)]
fn udp_part<'a>(
    interface: InterfaceRef,
    address: Option<IpAddress>,
    port: u16,
    version: Option<IpVersion>,
    options: &Options,
    groups: impl Iterator<Item = &'a Membership>,
    wakers: &Wakers,
) -> Result<Part, Status> {
    let (leases, udp_memory) = memory::lend_udp().ok_or(status(Kernel::NoMemory))?;
    let mut socket = udp_memory.socket();
    socket.set_version(version);
    options.apply_udp(&mut socket);
    for membership in groups {
        // At most MEMBERSHIPS_MAX, each once.
        let _ = socket.join_group(membership.group);
    }
    let endpoint = IpListenEndpoint { addr: address, port };
    if socket.bind(endpoint).is_err() {
        memory::give_back_udp(leases, socket);
        return Err(status(Kernel::InvalidArgument));
    }
    let mut stack = interface.stack.lock();
    match interface.add_socket(&mut stack, socket) {
        Ok(handle) => {
            stack.set_wakers(handle, &wakers.receive, &wakers.send);
            drop(stack);
            Ok(Part::new(interface, handle, Leases::Udp(leases)))
        }
        Err(socket) => {
            drop(stack);
            memory::give_back_udp(leases, socket);
            Err(status(Kernel::NoBuffers))
        }
    }
}

/// What a listening socket's smoltcp sockets are made as: where they
/// listen, kept to `version` of IP when that is any address, and with the
/// options the socket had when it began to listen.
#[derive(Clone, Copy)]
struct Shape {
    address: Option<IpAddress>,
    port: u16,
    version: Option<IpVersion>,
    options: Options,
}

/// A listening socket's smoltcp sockets on one interface (ADR 0494): those
/// that listen, and those whose connections are being made or wait for
/// `accept`. Its interface has it make more listen after each poll in
/// which connections came, up to the backlog; a SYN that comes while none
/// listens is held, not refused, and as many more listen until its peer
/// sends it again.
///
/// Its sockets have no wakers: each step of a handshake, and each segment
/// that comes before `accept`, would wake every thread in `accept` and
/// every poller. It counts the connections made after each poll instead,
/// and wakes one thread for each new one (ADR 0651).
struct ListenPool {
    /// Which pool it is, which the connections it made carry
    /// ([`Part::pool`]).
    id: u64,
    interface: InterfaceRef,
    shape: Shape,
    /// The publication it serves (ADR 0638), as its [`Entry::id`], or 0.
    publish: u64,
    /// The port of the space's socket that listens, which a connection
    /// made through the publication shows as its own.
    container: Option<u16>,
    members: Mutex<Members>,
    /// The listening socket's wakers, whose receive waker it wakes once
    /// for each connection made: one thread in `accept` looks, and its
    /// pollers do.
    wakers: Wakers,
}

/// A [`ListenPool`]'s sockets, under its lock, which is taken with its
/// interface's stack's lock held.
struct Members {
    /// Its sockets, oldest first.
    parts: Vec<Part, Kmalloc>,
    /// The most connections it holds, being made or waiting for `accept`:
    /// its socket's backlog, up to [`WAITING_MAX`].
    backlog: usize,
    /// Until when it keeps more than [`POOL`] sockets listening, for the
    /// SYNs it held to come again.
    held_until_ns: u64,
    /// How many of its connections were made, as it last counted them
    /// ([`was_made`]): `accept` was told of each.
    made: usize,
}

impl ListenPool {
    /// Makes a pool on `interface` with as many sockets listening as it
    /// keeps, and has the interface refill it.
    fn start(
        interface: &InterfaceRef,
        shape: Shape,
        backlog: usize,
        wakers: &Wakers,
        publication: Option<&Entry>,
    ) -> Result<Arc<ListenPool, Kmalloc>, Status> {
        let mut parts = Vec::new_in(kmalloc());
        parts.try_reserve(POOL).map_err(|_| status(Kernel::NoMemory))?;
        let members = Mutex::new(Members { parts, backlog, held_until_ns: 0, made: 0 });
        let pool = ListenPool {
            id: next_id(),
            interface: interface.clone(),
            shape,
            publish: publication.map_or(0, |entry| entry.id),
            container: publication.map(|entry| entry.container),
            members,
            wakers: wakers.clone(),
        };
        let pool = Arc::try_new_in(pool, kmalloc()).map_err(|_| status(Kernel::NoMemory))?;
        let made = {
            let mut stack = interface.stack.lock();
            let mut members = pool.members.lock();
            (0..backlog.min(POOL)).try_for_each(|_| pool.add(&mut members, &mut stack))
        };
        let added = made
            .and_then(|()| interface.add_pool(pool.clone()).map_err(|_| status(Kernel::NoMemory)));
        match added {
            Ok(()) => Ok(pool),
            Err(err) => {
                let mut parts =
                    core::mem::replace(&mut pool.members.lock().parts, Vec::new_in(kmalloc()));
                release_parts(&mut parts, false, None);
                Err(err)
            }
        }
    }

    /// Makes one more of its sockets listen, on `stack`, its interface's.
    /// Never inlined: the socket it makes is large, and the frames of the
    /// calls it is made in, `accept`'s among them, have a budget (ADR
    /// 0058).
    #[inline(never)]
    fn add(&self, members: &mut Members, stack: &mut Stack<Card>) -> Result<(), Status> {
        members.parts.try_reserve(1).map_err(|_| status(Kernel::NoMemory))?;
        let Shape { address, port, version, options } = self.shape;
        let (leases, tcp_memory) = memory::lend_tcp().ok_or(status(Kernel::NoMemory))?;
        let mut socket = tcp_socket(&self.interface, tcp_memory);
        // Its handshake has a minute, as a connection being made has:
        // `accept` gives it the connected socket's timeout.
        options.apply(&mut socket, &self.interface, false);
        socket.set_listen_version(version);
        if socket.listen(IpListenEndpoint { addr: address, port }).is_err() {
            memory::give_back_tcp(leases, socket);
            return Err(status(Kernel::InvalidArgument));
        }
        socket.set_pooled(true);
        match self.interface.add_socket(stack, socket) {
            Ok(handle) => {
                let leases = Leases::Tcp(leases);
                let mut part = Part::new(self.interface.clone(), handle, leases);
                part.pool = self.id;
                part.publish = self.publish;
                // Room was reserved above.
                let _ = members.parts.push_within_capacity(part);
                Ok(())
            }
            Err(socket) => {
                memory::give_back_tcp(leases, socket);
                Err(status(Kernel::NoBuffers))
            }
        }
    }

    /// Wakes a thread in `accept` for each connection made since it last
    /// counted them, and has [`POOL`] of its sockets listen on `stack`, its
    /// interface's, and one more for each SYN they held since it last
    /// looked, as its backlog allows; lets go of those past [`POOL`] that
    /// still listen once the SYNs held had time to come again, at `now_ns`.
    fn top_up(&self, members: &mut Members, stack: &mut Stack<Card>, now_ns: u64) {
        let (mut listening, mut held, mut made) = (0, 0, 0);
        for part in &members.parts {
            if let Some(socket) = stack.socket_mut::<tcp::Socket<'static>>(part.handle) {
                listening += usize::from(socket.state() == tcp::State::Listen);
                held += usize::from(socket.take_held_syns());
                made += usize::from(was_made(socket));
            }
        }
        // `take` took one if there are fewer: no one is woken for that.
        for _ in members.made..made {
            self.wakers.receive.wake_by_ref();
        }
        members.made = made;
        if held > 0 {
            members.held_until_ns = now_ns.saturating_add(HELD_NS);
        }
        let waiting = members.parts.len() - listening;
        let wanted = (POOL + held).min(members.backlog.saturating_sub(waiting));
        while listening < wanted && self.add(members, stack).is_ok() {
            listening += 1;
        }
        if listening <= POOL || now_ns < members.held_until_ns {
            return;
        }
        // The newest go first.
        let mut extra = listening - POOL;
        let mut index = members.parts.len();
        while extra > 0 && index > 0 {
            index -= 1;
            let handle = members.parts[index].handle;
            let socket = stack.socket_mut::<tcp::Socket<'static>>(handle);
            if socket.is_some_and(|socket| socket.state() == tcp::State::Listen) {
                let part = members.parts.remove(index);
                if let Leases::Tcp(leases) = part.leases {
                    memory::end_tcp(stack, handle, leases, self.interface.name.as_str());
                }
                extra -= 1;
            }
        }
    }

    /// Takes its oldest connection that was made, for `accept`, and has
    /// another socket listen if that makes room for one. Never inlined,
    /// for `accept`'s frame's budget (ADR 0058).
    #[inline(never)]
    fn take(&self) -> Option<Part> {
        let mut stack = self.interface.stack.lock();
        let mut members = self.members.lock();
        let index = members.parts.iter().position(|part| waits(&stack, part))?;
        let part = members.parts.remove(index);
        if let Some(socket) = stack.socket_mut::<tcp::Socket<'static>>(part.handle) {
            socket.set_pooled(false);
        }
        self.top_up(&mut members, &mut stack, sched::now_ns());
        Some(part)
    }

    /// Takes `part` back, a connection [`take`](Self::take) took that did
    /// not go where it was going, to the front, so that the next `accept`
    /// takes it, and wakes a thread in `accept` for it; resets it if there
    /// is no memory for that.
    fn give_back(&self, part: Part) {
        {
            let mut stack = self.interface.stack.lock();
            let mut members = self.members.lock();
            if members.parts.try_reserve(1).is_ok() {
                if let Some(socket) = stack.socket_mut::<tcp::Socket<'static>>(part.handle) {
                    socket.set_pooled(true);
                }
                // The socket it was to be no longer hears of it.
                stack.set_wakers(part.handle, Waker::noop(), Waker::noop());
                // Room was reserved just now.
                let _ = members.parts.push_within_capacity(part);
                members.parts.rotate_right(1);
                self.top_up(&mut members, &mut stack, sched::now_ns());
                return;
            }
        }
        release_part(part, false, &mut None);
    }

    /// Whether a connection was made that waits for `accept`.
    fn has_waiting(&self) -> bool {
        let stack = self.interface.stack.lock();
        self.members.lock().parts.iter().any(|part| waits(&stack, part))
    }
}

impl net::Pool for ListenPool {
    fn refill(&self, stack: &mut Stack<Card>, now_ns: u64) {
        self.top_up(&mut self.members.lock(), stack, now_ns);
    }
}

/// Whether `part`, a listening socket's on `stack`, has a connection that
/// was made and waits for `accept`.
fn waits(stack: &Stack<Card>, part: &Part) -> bool {
    stack.socket::<tcp::Socket<'static>>(part.handle).is_some_and(was_made)
}

/// Whether `socket`, one of a listening socket's, has a connection that was
/// made, even one closed since: it neither listens nor is being connected.
fn was_made(socket: &tcp::Socket<'static>) -> bool {
    !matches!(socket.state(), tcp::State::Listen | tcp::State::SynReceived)
}

/// Takes a listening socket's `pools` away: their interfaces refill them
/// no more, and their sockets are taken out of their stacks, those with a
/// connection that was not taken reset.
fn release_pools(pools: &mut Vec<Arc<ListenPool, Kmalloc>, Kmalloc>) {
    while let Some(pool) = pools.pop() {
        release_pool(&pool);
    }
}

/// Takes `pool` away, as [`release_pools`] does each.
fn release_pool(pool: &Arc<ListenPool, Kmalloc>) {
    pool.interface.forget_pool(pool);
    let mut parts = core::mem::replace(&mut pool.members.lock().parts, Vec::new_in(kmalloc()));
    release_parts(&mut parts, false, None);
}

/// What a stream socket's connection is ready for.
fn connection_events(state: &mut State) -> u16 {
    let shut_read = state.shut_read;
    let Some(part) = state.parts.first_mut() else {
        return poll::HANG_UP | poll::READ_HANG_UP;
    };
    let mut stack = part.interface.stack.lock();
    // A connection whose bytes go straight across can send as many as the
    // other end has room for (ADR 0186).
    let across = stack.room_across(part.handle, &mut part.other);
    let Some(socket) = stack.socket::<tcp::Socket<'static>>(part.handle) else {
        return poll::HANG_UP | poll::READ_HANG_UP;
    };
    let mut events = 0;
    if socket.can_recv() {
        events |= poll::READABLE;
    }
    // Its peer's FIN came, or it shut its own reading side: Linux's
    // RCV_SHUTDOWN, which epoll reports as EPOLLRDHUP.
    if !socket.may_recv() || shut_read {
        events |= poll::READABLE | poll::READ_HANG_UP;
    }
    if across.map_or_else(|| socket.can_send(), |room| room > 0) || !socket.may_send() {
        events |= poll::WRITABLE;
    }
    if !socket.is_open() || (!socket.may_recv() && !socket.may_send()) {
        events |= poll::HANG_UP;
    }
    events
}

/// One try at receiving from a stream socket's connection into `out`.
fn receive_stream(
    socket: &InetSocket,
    state: &mut State,
    out: &mut dyn Out,
) -> Result<Option<Received>, Status> {
    loop {
        let Some(index) = state.connection()? else { return Ok(None) };
        let (peer, scope) = (state.peer, state.scope);
        let part = &mut state.parts[index];
        let interface = &part.interface;
        let mut stack = interface.stack.lock();
        let Some(connection) = stack.socket_mut::<tcp::Socket<'static>>(part.handle) else {
            return Err(status(Kernel::Reset));
        };
        if out.is_empty() {
            return Ok(Some(Received::of(0, peer, scope)));
        }
        // Whether the window it offers had shut to half its buffer or less.
        let narrow = connection.recv_queue() * 2 >= connection.recv_capacity();
        let (mut copied, mut tried) = (Ok(true), 0);
        let read = connection.recv(|bytes| {
            tried = bytes.len().min(out.len());
            copied = out.put_now(0, &bytes[..tried]);
            if matches!(copied, Ok(true)) { (tried, tried) } else { (0, 0) }
        });
        // Whether it would go faster with a longer buffer.
        let slow = connection.wants_receive_buffer();
        // The window the read opened goes straight to the other end when
        // it is a socket on the same interface (ADR 0186), in no packet:
        // whether it has bytes to send, which a poll sends.
        let told = match read {
            Ok(n) if n > 0 => stack.window_across(part.handle, &mut part.other, sched::now_ns()),
            _ => None,
        };
        let mtu = stack.mtu();
        drop(stack);
        match copied {
            Ok(true) => {}
            // As in `send`: the page is made without the stack's lock.
            Ok(false) => {
                out.fault_in(0, tried).map_err(super::status)?;
                continue;
            }
            Err(err) => return Err(super::status(err)),
        }
        return match read {
            Ok(0) => Ok(None),
            Ok(n) => {
                part.count(false, stream_packets(n, mtu, tcp_headers(peer)));
                // The window it offers grew. The other end hears of it at
                // once only if it had shut to half the buffer or less, as on
                // Linux, which sends a window by itself only when it opens
                // that much: until then the other end has half the buffer
                // to send into, and the next ACK carries the window. One
                // told straight has gone already; the other end's program
                // may be waiting for it.
                match told {
                    // The other end's sends that waited for room woke when
                    // it was told (ADR 0550).
                    Some(waiting) => {
                        if waiting {
                            interface.kick();
                        }
                    }
                    None if narrow => interface.kick(),
                    None => {}
                }
                if slow && part.grow(Buffer::Receive) {
                    // The window doubled.
                    part.interface.kick();
                    socket.note_grown(state);
                }
                Ok(Some(Received::of(n, peer, scope)))
            }
            // The other end sent its FIN, and all it sent has been read.
            Err(tcp::RecvError::Finished) => Ok(Some(Received::of(0, peer, scope))),
            Err(tcp::RecvError::InvalidState) => Err(status(Kernel::Reset)),
        };
    }
}

/// One try at peeking at a stream socket's bytes into `out`, as
/// [`receive_stream`] receives them but leaving them in its buffer, so
/// that no window opens. They may lie in two pieces of the buffer's
/// storage, which are copied in turn.
fn peek_stream(state: &mut State, out: &mut dyn Out) -> Result<Option<Received>, Status> {
    loop {
        let Some(index) = state.connection()? else { return Ok(None) };
        let (peer, scope) = (state.peer, state.scope);
        let part = &state.parts[index];
        let mut stack = part.interface.stack.lock();
        let Some(connection) = stack.socket_mut::<tcp::Socket<'static>>(part.handle) else {
            return Err(status(Kernel::Reset));
        };
        if out.is_empty() {
            return Ok(Some(Received::of(0, peer, scope)));
        }
        let (mut at, mut copied, mut tried, mut finished) = (0, Ok(true), 0, false);
        while at < out.len() {
            let bytes = match connection.peek_at(at, out.len() - at) {
                Ok(bytes) => bytes,
                // The other end sent its FIN, and all it sent has been read.
                Err(tcp::RecvError::Finished) => {
                    finished = true;
                    break;
                }
                Err(tcp::RecvError::InvalidState) => return Err(status(Kernel::Reset)),
            };
            if bytes.is_empty() {
                break;
            }
            tried = bytes.len();
            copied = out.put_now(at, bytes);
            if !matches!(copied, Ok(true)) {
                break;
            }
            at += tried;
        }
        drop(stack);
        return match copied {
            // What one piece copied is the answer, as a short receive is
            // one, and a page for the first is made without the stack's
            // lock, as in `receive_stream`.
            _ if at > 0 => Ok(Some(Received::of(at, peer, scope))),
            Ok(true) if finished => Ok(Some(Received::of(0, peer, scope))),
            Ok(true) => Ok(None),
            Ok(false) => {
                out.fault_in(0, tried).map_err(super::status)?;
                continue;
            }
            Err(err) => Err(super::status(err)),
        };
    }
}

/// One try at receiving a datagram from any of a datagram socket's parts
/// into `out`: datagrams from elsewhere than where a connected one is
/// connected are dropped. A datagram is taken only once it is copied,
/// and with `peek` not even then.
fn receive_datagram(
    state: &mut State,
    out: &mut dyn Out,
    peek: bool,
) -> Result<Option<Received>, Status> {
    let peer = (state.phase == Phase::Connected).then_some(state.peer).flatten();
    let mut index = 0;
    while let Some(part) = state.parts.get(index) {
        let mut stack = part.interface.stack.lock();
        let Some(socket) = stack.socket_mut::<udp::Socket<'static>>(part.handle) else {
            index += 1;
            continue;
        };
        let Ok((data, meta)) = socket.peek() else {
            index += 1;
            continue;
        };
        let from = part.seen((meta.endpoint.addr, meta.endpoint.port));
        let scope = part.interface.index();
        if peer.is_some_and(|peer| peer != from) {
            // It came over the place's link all the same.
            part.count(false, datagram_packet(data.len(), udp_headers(meta.endpoint.addr)));
            let _ = socket.recv();
            continue;
        }
        let size = data.len();
        let n = size.min(out.len());
        let to = meta.local_address;
        let headers = udp_headers(meta.endpoint.addr);
        match out.put_now(0, &data[..n]) {
            Ok(true) => {
                if !peek {
                    let _ = socket.recv();
                    part.count(false, datagram_packet(size, headers));
                }
                // A program of the machine that is answered at its loopback
                // address: one that came by the machine's `lo`, as a card
                // may bring any address.
                if part.publish != 0 && part.interface.is_loopback() && subnet::is_loopback(from.0)
                {
                    state.heard.hear(from.0, from.1, part.publish);
                }
                return Ok(Some(Received { count: n, from: Some(from), scope, to, size }));
            }
            // As in `receive_stream`, and this part is looked at again.
            Ok(false) => {
                drop(stack);
                out.fault_in(0, n).map_err(super::status)?;
            }
            Err(err) => return Err(super::status(err)),
        }
    }
    Ok(None)
}

/// One try at receiving an echo reply from any of a ping socket's parts
/// into `out`, its header and all, as [`receive_datagram`] does: the echo
/// requests its parts take too, with its identifier, as when it pings
/// its own machine, are dropped, and so are replies from elsewhere than
/// where a connected one is connected.
fn receive_ping(
    state: &mut State,
    out: &mut dyn Out,
    peek: bool,
) -> Result<Option<Received>, Status> {
    let peer = (state.phase == Phase::Connected).then_some(state.peer).flatten();
    let reply = if state.v6 { ECHO_REPLY_V6 } else { ECHO_REPLY };
    let mut index = 0;
    while let Some(part) = state.parts.get(index) {
        let mut stack = part.interface.stack.lock();
        let Some(socket) = stack.socket_mut::<icmp::Socket<'static>>(part.handle) else {
            index += 1;
            continue;
        };
        let Ok((data, &from)) = socket.peek() else {
            index += 1;
            continue;
        };
        let from = part.seen((from, 0)).0;
        let scope = part.interface.index();
        if data.first() != Some(&reply) || peer.is_some_and(|(ip, _)| ip != from) {
            let _ = socket.recv();
            continue;
        }
        let size = data.len();
        let n = size.min(out.len());
        match out.put_now(0, &data[..n]) {
            Ok(true) => {
                if !peek {
                    let _ = socket.recv();
                }
                return Ok(Some(Received { size, ..Received::of(n, Some((from, 0)), scope) }));
            }
            Ok(false) => {
                drop(stack);
                out.fault_in(0, n).map_err(super::status)?;
            }
            Err(err) => return Err(super::status(err)),
        }
    }
    Ok(None)
}

/// What the firewall knows of `state`'s socket, listening for
/// `protocol` on `port` of `versions`.
fn listener(state: &State, protocol: Protocol, versions: Versions, port: u16) -> Listener {
    Listener {
        protocol,
        port,
        versions,
        address: None,
        device: state.options.device,
        owner: state.owner,
        inbound: state.inbound,
    }
}

impl Drop for InetSocket {
    fn drop(&mut self) {
        let state = self.state.get_mut();
        // A socket of a quiet space ends at once, saying nothing (ADR 0958).
        if state.space.as_ref().is_some_and(|space| space.is_quiet()) {
            checkpoint::end_quietly(state);
        }
        // A connection that is still closing keeps its port until it has;
        // one with a linger of 0 seconds is reset instead, as on Linux.
        let connected = matches!(state.phase, Phase::Connecting | Phase::Connected)
            && state.options.linger != LINGER_RESET;
        let port = state.held.take_if(|_| connected && self.kind == Kind::Stream);
        release_parts(&mut state.parts, connected, port);
        release_pools(&mut state.pools);
        state.served.clear();
        if state.watched {
            errors::unwatch(self.id);
        }
        while let Some(membership) = state.memberships.pop() {
            membership.interface.stack.lock().leave(membership.group);
            membership.interface.kick();
        }
    }
}

impl Node for InetSocket {
    fn stat(&self) -> Stat {
        Stat {
            kind: NodeKind::Socket,
            size: 0,
            allocated: 0,
            id: self.id,
            created: 0,
            modified: 0,
            accessed: 0,
            changed: 0,
            links: 1,
            device: 0,
        }
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Socket
    }

    // Reads and writes through the node itself (the kernel's own) never
    // wait.
    fn read(&self, _offset: u64, out: &mut dyn Out) -> radix_vfs::Result<usize> {
        self.receive(out, true, false).map(|r| r.count).map_err(|_| radix_vfs::Error::NotSupported)
    }

    fn write(&self, _offset: u64, data: &dyn In) -> radix_vfs::Result<usize> {
        self.send(data, None, true, false).map_err(|_| radix_vfs::Error::NotSupported)
    }

    fn set_size(&self, _size: u64) -> radix_vfs::Result<()> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A description of `socket`, with `flags`, acting for `user`'s process's
/// name.
pub fn file(
    user: &crate::user::UserRef,
    socket: Arc<InetSocket, Kmalloc>,
    flags: PipeFlags,
) -> Result<FileRef, Status> {
    let mount = pipe::mount().map_err(super::status)?;
    let found = socket.in_space || socket.kind == Kind::Stream;
    if found {
        // Its space finds it through this, to give it what it publishes, and
        // the reclaim thread, to have it give longer buffers back.
        let _ = socket.me.set(Arc::downgrade(&socket));
    }
    let node: NodeRef = socket;
    let description = Description {
        non_blocking: flags.contains(PipeFlags::NON_BLOCKING),
        ..Description::default()
    };
    FileObject::with(Location::new(mount, node), description, user.process.identity())
        .ok_or(status(Kernel::NoMemory))
}

/// A new network socket of `kind`, IPv6's if `v6`, as a description for
/// `user`'s process: in a frame of its own, as the socket is built on the
/// stack before it goes to the heap, which accept's frame then need not
/// hold (ADR 0058).
#[inline(never)]
fn new_file(
    user: &crate::user::UserRef,
    kind: Kind,
    v6: bool,
    flags: PipeFlags,
    space: Option<SpaceRef>,
) -> Result<FileRef, Status> {
    InetSocket::new(kind, v6, space).and_then(|socket| file(user, socket, flags))
}

/// Makes a network socket of `kind`, IPv6's if `v6`, for `user`'s
/// process, in slot `to`, with `flags` (radix-network(2)'s `socket`).
pub fn make(
    user: &crate::user::UserRef,
    to: u32,
    kind: Kind,
    v6: bool,
    flags: PipeFlags,
    space: Option<SpaceRef>,
) -> Result<(), Status> {
    install(user, to, new_file(user, kind, v6, flags, space)?, flags)
}

/// Takes a connection made to `listener`, waiting for one unless
/// `non_blocking` (radix-file(2)'s `accept`), and puts a description of a
/// new socket, connected through it, in `user`'s slot `to`, with `flags`.
/// A connection that cannot go in the slot, as another thread filled it
/// while this one waited, goes back to the front of those that wait, so
/// none is lost, as with a Unix-domain socket's.
pub fn accept(
    user: &crate::user::UserRef,
    listener: &InetSocket,
    to: u32,
    flags: PipeFlags,
    non_blocking: bool,
) -> Result<(), Status> {
    let taken = listener.take(non_blocking)?;
    let v6 = listener.is_ipv6();
    let made = match new_file(user, Kind::Stream, v6, flags, listener.space()) {
        Ok(made) => made,
        Err(err) => {
            listener.give_back(taken.part);
            return Err(err);
        }
    };
    // A network socket's file, as it was made just now.
    let Some(socket) = made.inet() else {
        listener.give_back(taken.part);
        return Err(status(Kernel::InvalidArgument));
    };
    socket.have(taken);
    if let Err(err) = install(user, to, made.clone(), flags) {
        if let Some(part) = socket.give_up() {
            listener.give_back(part);
        }
        return Err(err);
    }
    Ok(())
}

/// Puts a capability to `file`, a network socket's description, in
/// `user`'s slot `slot`, closed by exec if `flags` say so.
pub fn install(
    user: &crate::user::UserRef,
    slot: u32,
    file: FileRef,
    flags: PipeFlags,
) -> Result<(), Status> {
    let rights = Rights::COPY.union(Rights::TRANSFER).union(Rights::READ).union(Rights::WRITE);
    crate::user::files::install_file(
        user,
        SlotRef::new(user.process.cspace(), slot),
        ObjectKind::File,
        rights,
        file,
        flags.contains(PipeFlags::CLOSE_ON_EXEC),
    )
}

/// The network socket `node` is, if it is one.
pub fn socket_of(node: &NodeRef) -> Option<&InetSocket> {
    radix_vfs::downcast::<InetSocket>(&**node)
}

impl InetSocket {
    /// Calls `each` with what its pollers count themselves in: its own
    /// (ADR 0550).
    pub fn polled(&self, each: &mut dyn FnMut(&Polled)) {
        each(self.waiters.polled());
    }
}

impl InetSocket {
    /// Has it serve `entry`, a publication of its space (ADR 0638): a
    /// listening stream socket makes pools on the machine's interfaces, at
    /// the host port, and a datagram socket bound to the container's port
    /// makes parts there, which the machine's firewall lets what comes
    /// from other machines reach only when the space's authority has the
    /// inbound right (the machine itself reaches them always). One that is
    /// not listening yet does when
    /// it listens. It serves the versions of IP that both take, and none
    /// if there is none. Serving what it serves already changes nothing.
    pub fn publish(&self, entry: &Entry) {
        let mut state = self.locked();
        let Some((_, port)) = state.local else { return };
        if state.space.is_none()
            || entry.protocol != self.kind.protocol()
            || port != entry.container
            || state.served.iter().any(|served| served.id == entry.id)
            || state.served.try_reserve(1).is_err()
        {
            return;
        }
        let (address, versions) = entry.serves();
        let Some(versions) = versions.common(state.versions()) else { return };
        let made = match self.kind {
            Kind::Stream if state.phase == Phase::Listening => {
                Self::publish_pools(&mut state, entry, versions)
            }
            Kind::Datagram => Self::publish_parts(&mut state, entry, versions),
            Kind::Stream | Kind::Ping => return,
        };
        if let Err(err) = made {
            warn!("Net: a socket could not serve port {}: {err:?}", entry.host);
            Self::unserve(&mut state, entry.id);
            return;
        }
        let owner = state.owner;
        // Other machines reach the port only where the firewall's rules
        // allow, unless the space was made with the inbound right, as for
        // a socket `bind` makes through the same capability.
        let inbound = state
            .space
            .as_ref()
            .is_some_and(|space| space.authority().rights.contains(Rights::INBOUND));
        let listening = firewall::listen(Listener {
            protocol: entry.protocol,
            port: entry.host,
            versions,
            address,
            device: 0,
            owner,
            inbound,
        });
        // Room was reserved above.
        let _ = state.served.push_within_capacity(Served { id: entry.id, listening });
    }

    /// Makes the pools of `entry`, on each machine interface it is for,
    /// taking `versions`.
    fn publish_pools(state: &mut State, entry: &Entry, versions: Versions) -> Result<(), Status> {
        let backlog = state.pools.first().map_or(1, |pool| pool.members.lock().backlog);
        state.pools.try_reserve(net::MAX_INTERFACES).map_err(|_| status(Kernel::NoMemory))?;
        let (address, _) = entry.serves();
        let version = only(versions);
        for (interface, bound) in stacks_for(None, address, 0, versions, entry.host) {
            let shape = Shape { address: bound, port: entry.host, version, options: state.options };
            let pool = ListenPool::start(&interface, shape, backlog, &state.wakers, Some(entry))?;
            // Room was reserved above.
            let _ = state.pools.push_within_capacity(pool);
        }
        Ok(())
    }

    /// Makes the parts of `entry`, on each machine interface it is for,
    /// taking `versions`.
    fn publish_parts(state: &mut State, entry: &Entry, versions: Versions) -> Result<(), Status> {
        state.parts.try_reserve(net::MAX_INTERFACES).map_err(|_| status(Kernel::NoMemory))?;
        if !state.heard.make_room() {
            return Err(status(Kernel::NoMemory));
        }
        let (address, _) = entry.serves();
        let version = only(versions);
        for (interface, bound) in stacks_for(None, address, 0, versions, entry.host) {
            let none = iter::empty();
            let mut part = udp_part(
                interface,
                bound,
                entry.host,
                version,
                &state.options,
                none,
                &state.wakers,
            )?;
            part.publish = entry.id;
            // Replies to a client go out of the port it sent to: this part
            // is found before another on the same stack.
            let _ = state.parts.push_within_capacity(part);
            state.parts.rotate_right(1);
        }
        Ok(())
    }

    /// Lets go of its pools and parts on `segment`'s stack, a segment its
    /// space has left (ADR 0638), so that they take nothing sent there to
    /// the addresses the space had, which another space may take.
    pub fn leave_segment(&self, segment: &Interface) {
        Self::release_on(&mut self.locked(), |interface, _| interface.is(segment));
    }

    /// Takes its pools and parts away whose stack and address there `gone`
    /// names.
    fn release_on(state: &mut State, gone: impl Fn(&InterfaceRef, Option<IpAddress>) -> bool) {
        let local = state.local.and_then(|(address, _)| address);
        while let Some(at) =
            state.pools.iter().position(|pool| gone(&pool.interface, pool.shape.address))
        {
            let pool = state.pools.swap_remove(at);
            release_pool(&pool);
        }
        while let Some(at) =
            state.parts.iter().position(|part| gone(&part.interface, part.bound.or(local)))
        {
            let part = state.parts.remove(at);
            release_part(part, false, &mut None);
        }
    }

    /// Takes what `id` made away: its pools and parts.
    fn unserve(state: &mut State, id: u64) {
        while let Some(at) = state.pools.iter().position(|pool| pool.publish == id) {
            let pool = state.pools.swap_remove(at);
            release_pool(&pool);
        }
        while let Some(at) = state.parts.iter().position(|part| part.publish == id) {
            let part = state.parts.remove(at);
            release_part(part, false, &mut None);
        }
        state.served.retain(|served| served.id != id);
        state.heard.forget(id);
    }

    /// Stops serving the publication `id`: the connections already made
    /// through it go on, those that waited are reset.
    pub fn unpublish(&self, id: u64) {
        let mut state = self.locked();
        Self::unserve(&mut state, id);
    }
}
