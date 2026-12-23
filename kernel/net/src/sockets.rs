// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Programs' TCP and UDP sockets, on smoltcp's (ADR 0183): the memory
//! each is made from, which comes back when it is taken out of its stack,
//! and the calls on a stack that need its interface, as connecting does.

use core::sync::atomic::{AtomicBool, Ordering};

use smoltcp::iface::SocketHandle;
use smoltcp::socket::{Socket, icmp, tcp, udp};
use smoltcp::wire::{IpAddress, IpEndpoint, IpListenEndpoint, IpVersion};

use crate::{Link, PingMemory, Stack, lent};

/// The congestion control of the TCP sockets made from then on (ADR 0476):
/// CUBIC, Linux's default, until the kernel setting `net.congestion`
/// chooses another ([`set_congestion`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Congestion {
    /// CUBIC (RFC 9438), which grows the window by a cubic function of the
    /// time since the last loss: the better on long, fast paths.
    Cubic,
    /// Reno (RFC 5681), which grows it by about a segment each round trip
    /// once past slow start: the gentler on short, shared ones.
    Reno,
}

impl Congestion {
    /// Its name, as Linux's `tcp_congestion_control` gives it.
    pub fn name(self) -> &'static str {
        match self {
            Congestion::Cubic => "cubic",
            Congestion::Reno => "reno",
        }
    }

    /// The one named `name`.
    pub fn parse(name: &str) -> Option<Congestion> {
        [Congestion::Cubic, Congestion::Reno].into_iter().find(|c| c.name() == name)
    }
}

/// Whether new TCP sockets use Reno rather than CUBIC.
static RENO: AtomicBool = AtomicBool::new(false);

/// The congestion control new TCP sockets use.
pub fn congestion() -> Congestion {
    if RENO.load(Ordering::Relaxed) { Congestion::Reno } else { Congestion::Cubic }
}

/// Makes the TCP sockets made from now on use `congestion`; those open
/// keep theirs, as on Linux.
pub fn set_congestion(congestion: Congestion) {
    RENO.store(congestion == Congestion::Reno, Ordering::Relaxed);
}

/// The longest a TCP socket's buffers grow to (ADR 0679): what a connection
/// at 10 Gb/s has under way in 3 ms, or one at 1 Gb/s in 30.
pub const BUFFERS_MOST: usize = 4 * 1024 * 1024;

/// Which of a TCP socket's two buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buffer {
    /// Of what came, until the program reads it.
    Receive,
    /// Of what the program sent, until the other end has it.
    Transmit,
}

/// The buffers of a TCP socket, lent to it for as long as it lives.
pub struct TcpMemory {
    /// The bytes that came, until the program reads them: the window it
    /// offers is this long at most.
    pub receive: &'static mut [u8],
    /// The bytes to send, until the other end has them.
    pub transmit: &'static mut [u8],
}

impl TcpMemory {
    /// A TCP socket, closed, made with this memory. smoltcp takes at most
    /// 1 GiB to receive into.
    pub fn socket(self) -> tcp::Socket<'static> {
        let TcpMemory { receive, transmit } = self;
        let mut socket =
            tcp::Socket::new(tcp::SocketBuffer::new(receive), tcp::SocketBuffer::new(transmit));
        socket.set_congestion_control(match congestion() {
            Congestion::Cubic => tcp::CongestionControl::Cubic,
            Congestion::Reno => tcp::CongestionControl::Reno,
        });
        socket
    }

    /// The memory `socket` was made with, back.
    pub fn of(socket: tcp::Socket<'static>) -> TcpMemory {
        let (receive, transmit) = socket.into_buffers();
        TcpMemory { receive: lent(receive.into_storage()), transmit: lent(transmit.into_storage()) }
    }
}

/// The buffers of a UDP socket, lent to it for as long as it lives.
pub struct UdpMemory {
    /// Room for the datagrams that came, until the program reads them.
    pub receive_meta: &'static mut [udp::PacketMetadata],
    /// Their bytes.
    pub receive: &'static mut [u8],
    /// Room for the datagrams to send.
    pub transmit_meta: &'static mut [udp::PacketMetadata],
    /// Their bytes.
    pub transmit: &'static mut [u8],
}

impl UdpMemory {
    /// A UDP socket, not bound, made with this memory.
    pub fn socket(self) -> udp::Socket<'static> {
        let UdpMemory { receive_meta, receive, transmit_meta, transmit } = self;
        udp::Socket::new(
            udp::PacketBuffer::new(receive_meta, receive),
            udp::PacketBuffer::new(transmit_meta, transmit),
        )
    }

    /// The memory `socket` was made with, back.
    pub fn of(socket: udp::Socket<'static>) -> UdpMemory {
        let (receive, transmit) = socket.into_buffers();
        let (receive_meta, receive) = receive.into_storage();
        let (transmit_meta, transmit) = transmit.into_storage();
        UdpMemory {
            receive_meta: lent(receive_meta),
            receive: lent(receive),
            transmit_meta: lent(transmit_meta),
            transmit: lent(transmit),
        }
    }
}

/// Why [`Stack::connect`] could not start a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectError {
    /// The stack has no TCP socket `handle`.
    NotHere,
    /// The socket is open already: connecting, connected or listening.
    Open,
    /// An address or a port is 0, or the stack has no address to connect
    /// from.
    Unaddressable,
}

impl<L: Link> Stack<L> {
    /// Takes the TCP socket `handle` out of the stack, and gives back the
    /// memory it was made with: `None` if the stack has no such socket.
    /// Another kind of socket in its slot stays.
    pub fn remove_tcp(&mut self, handle: SocketHandle) -> Option<TcpMemory> {
        self.socket_mut::<tcp::Socket<'static>>(handle)?;
        match self.remove_socket(handle)? {
            Socket::Tcp(socket) => Some(TcpMemory::of(socket)),
            // The slot held a TCP socket, looked at above.
            _ => None,
        }
    }

    /// Gives back the memory of the TCP socket `handle`, in TIME-WAIT, whose
    /// program closed it: it stays until TIME-WAIT ends, with no memory of
    /// its own, only its slot. `None` if the stack has no such socket, or
    /// it is in another state.
    pub fn shed_tcp(&mut self, handle: SocketHandle) -> Option<TcpMemory> {
        let socket = self.socket_mut::<tcp::Socket<'static>>(handle)?;
        let (receive, transmit) = socket.shed_buffers()?;
        Some(TcpMemory {
            receive: lent(receive.into_storage()),
            transmit: lent(transmit.into_storage()),
        })
    }

    /// Has the TCP socket `handle` hold what goes by `way` in `memory`, with
    /// all it holds: longer memory whenever it likes, shorter only when it
    /// holds nothing. Returns the memory it had, or `memory` if it does not
    /// take it (ADR 0679).
    pub fn exchange(
        &mut self,
        handle: SocketHandle,
        way: Buffer,
        memory: &'static mut [u8],
    ) -> Result<&'static mut [u8], &'static mut [u8]> {
        let Some(socket) = self.socket_mut::<tcp::Socket<'static>>(handle) else {
            return Err(memory);
        };
        match way {
            Buffer::Receive => socket.replace_receive_buffer(memory.into()),
            Buffer::Transmit => socket.replace_transmit_buffer(memory.into()),
        }
        .map(lent)
        .map_err(lent)
    }

    /// Takes the UDP socket `handle` out of the stack, as
    /// [`Stack::remove_tcp`] does.
    pub fn remove_udp(&mut self, handle: SocketHandle) -> Option<UdpMemory> {
        self.socket_mut::<udp::Socket<'static>>(handle)?;
        match self.remove_socket(handle)? {
            Socket::Udp(socket) => Some(UdpMemory::of(socket)),
            // The slot held a UDP socket, looked at above.
            _ => None,
        }
    }

    /// Takes the ICMP socket `handle`, a ping socket's, out of the stack,
    /// as [`Stack::remove_tcp`] does.
    pub fn remove_icmp(&mut self, handle: SocketHandle) -> Option<PingMemory> {
        self.socket_mut::<icmp::Socket<'static>>(handle)?;
        match self.remove_socket(handle)? {
            Socket::Icmp(socket) => Some(PingMemory::of(socket)),
            // The slot held an ICMP socket, looked at above.
            _ => None,
        }
    }

    /// Has the TCP socket `handle` connect to port `port` of `to`, from
    /// port `from` of `local`, or of the address the interface sends to
    /// `to` from: for IPv6, the one [`crate::ipv6::Ipv6::source`] picks.
    /// The handshake goes on as the stack polls.
    ///
    /// # Errors
    ///
    /// Why it could not start: see [`ConnectError`].
    pub fn connect(
        &mut self,
        handle: SocketHandle,
        to: (IpAddress, u16),
        local: Option<IpAddress>,
        from: u16,
    ) -> Result<(), ConnectError> {
        let remote = IpEndpoint::new(to.0, to.1);
        let local = local.or_else(|| self.source_for(to.0));
        let local = IpListenEndpoint { addr: local, port: from };
        let socket = self
            .sockets
            .try_get_mut::<tcp::Socket<'static>>(handle)
            .ok_or(ConnectError::NotHere)?;
        socket.connect(self.iface.context(), remote, local).map_err(|err| match err {
            tcp::ConnectError::InvalidState => ConnectError::Open,
            tcp::ConnectError::Unaddressable => ConnectError::Unaddressable,
        })
    }

    /// The address the interface sends to `to` from, if it has one.
    pub fn source_for(&self, to: IpAddress) -> Option<IpAddress> {
        match to {
            IpAddress::Ipv4(to) => self.iface.get_source_address_ipv4(&to).map(IpAddress::Ipv4),
            IpAddress::Ipv6(to) => self.ipv6.source(&to).map(IpAddress::Ipv6),
        }
    }
}

/// A TCP or UDP socket of a stack's, as `/proc/net/tcp` and
/// `/proc/net/udp` show one, and `tcp6` and `udp6`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Whether it is TCP's, or UDP's.
    pub tcp: bool,
    /// The address and port it is at: no address for any.
    pub local: (Option<IpAddress>, u16),
    /// Where it is connected, if it is.
    pub remote: Option<(IpAddress, u16)>,
    /// For one at any address, the version of IP it takes alone, if one.
    pub version: Option<IpVersion>,
    /// A TCP socket's state; for UDP's, Closed.
    pub state: tcp::State,
    /// The bytes it has to send, not yet acknowledged for TCP.
    pub send_queue: usize,
    /// The bytes that came, not yet read.
    pub receive_queue: usize,
}

impl Shown {
    /// Whether it is of IPv6, for `tcp6` and `udp6`, or of IPv4: by its
    /// address, or for one at any address whether it takes IPv6.
    pub fn is_ipv6(&self) -> bool {
        match self.local.0 {
            Some(address) => address.version() == IpVersion::Ipv6,
            None => self.version != Some(IpVersion::Ipv4),
        }
    }
}

impl Shown {
    /// What `socket` shows: `None` for an ICMP socket, or a UDP or TCP
    /// one not bound yet.
    pub(crate) fn of(socket: &Socket<'_>) -> Option<Shown> {
        match socket {
            Socket::Tcp(socket) => {
                let state = socket.state();
                let (local, remote) = match (socket.local_endpoint(), socket.remote_endpoint()) {
                    (Some(local), remote) => (
                        (Some(local.addr), local.port),
                        remote.map(|remote| (remote.addr, remote.port)),
                    ),
                    (None, _) if state == tcp::State::Listen => {
                        let listen = socket.listen_endpoint();
                        ((listen.addr, listen.port), None)
                    }
                    (None, _) => return None,
                };
                Some(Shown {
                    tcp: true,
                    local,
                    remote,
                    version: socket.listen_version(),
                    state,
                    send_queue: socket.send_queue(),
                    receive_queue: socket.recv_queue(),
                })
            }
            Socket::Udp(socket) => {
                let IpListenEndpoint { addr, port } = socket.endpoint();
                (port != 0).then(|| Shown {
                    tcp: false,
                    local: (addr, port),
                    remote: None,
                    version: socket.version(),
                    state: tcp::State::Closed,
                    send_queue: socket.send_queue(),
                    receive_queue: socket.recv_queue(),
                })
            }
            Socket::Icmp(_) => None,
        }
    }
}
