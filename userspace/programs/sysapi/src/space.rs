// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sockets in a network space the program holds (radix-network-space(2),
//! ADR 0638), for a program that serves in a space it is not in, as
//! hull-dns(8) serves names in each network's.
//!
//! The C library makes, binds and sends from a socket through the network
//! capabilities in the program's own slots, and the kernel refuses a
//! space's socket to any other network capability (wrong_kind). So a
//! socket of a space is made here by the space's own `socket`, and bound
//! and sent from through the space's capability, which these types keep.
//! What needs no capability (receiving, listening, accepting, reading and
//! writing) is the file calls of radix-file(2), which the C library would
//! only wrap. The descriptors are made as [`new_descriptor`] makes them, so
//! that the C library holds each number, and `poll` finds them.
//!
//! Built for another system the kernel's calls fail with no_such_syscall;
//! [`address_bytes`] and [`socket_address`] are the part the unit tests
//! run.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::Arc;

use radix_abi::file::{self, SocketFlags, SocketOption};
use radix_abi::network::{Address, AddressFamily, SocketType};
use radix_abi::network_space;
use radix_abi::process::PipeFlags;

use crate::kernel::{SYS, io_error, new_descriptor, slot_of};

/// A network space the program holds, with every right, which its
/// sockets are made and bound through. Cloning shares the capability.
#[derive(Clone, Debug)]
pub struct Space(Arc<OwnedFd>);

/// A datagram socket bound in a space.
#[derive(Debug)]
pub struct Udp {
    socket: OwnedFd,
    space: Space,
}

/// A stream socket of a space that listens.
#[derive(Debug)]
pub struct Listener {
    socket: OwnedFd,
}

/// A connection a [`Listener`] took.
#[derive(Debug)]
pub struct Stream {
    socket: OwnedFd,
}

impl Space {
    /// The space whose capability is in `fd`, as `make_space` put it.
    #[must_use]
    pub fn new(fd: OwnedFd) -> Space {
        Space(Arc::new(fd))
    }

    /// A datagram socket bound to `local`.
    ///
    /// # Errors
    ///
    /// What the kernel answers, as an errno: EADDRINUSE for a port the
    /// space's sockets hold, EADDRNOTAVAIL for an address it does not have.
    pub fn udp(&self, local: SocketAddr) -> io::Result<Udp> {
        let socket = self.bound(local, SocketType::Datagram)?;
        Ok(Udp { socket, space: self.clone() })
    }

    /// A datagram socket bound to `local` on the space's link numbered
    /// `link` alone (its place's index, radix-network-space(2)'s
    /// `places`), which may send to the broadcast address: a DHCP
    /// client's, as netd makes one for each card. The link is set before
    /// the port is bound, as the kernel then looks for the port among that
    /// link's sockets alone, so that each place of a space has its own
    /// client on port 68. It goes by number, as SO_BINDTODEVICE's name
    /// would be looked up among the links of the program's own space, not
    /// this one's.
    ///
    /// # Errors
    ///
    /// As [`Space::udp`], and ENODEV for a link the space does not have.
    pub fn udp_on_link(&self, link: u32, local: SocketAddr) -> io::Result<Udp> {
        let socket = self.socket(local, SocketType::Datagram)?;
        file::socket_option(&SYS, slot_of(&socket), SocketOption::BindToDevice, true, link.into())
            .map_err(io_error)?;
        crate::net::set_int_option(&socket, libc::SOL_SOCKET, libc::SO_BROADCAST, 1)?;
        self.bind(&socket, local)?;
        Ok(Udp { socket, space: self.clone() })
    }

    /// A stream socket bound to `local`, listening with room for `backlog`
    /// connections that wait.
    ///
    /// # Errors
    ///
    /// As [`Space::udp`].
    pub fn listen(&self, local: SocketAddr, backlog: u32) -> io::Result<Listener> {
        let socket = self.bound(local, SocketType::Stream)?;
        file::listen(&SYS, slot_of(&socket), backlog).map_err(io_error)?;
        Ok(Listener { socket })
    }

    fn bound(&self, local: SocketAddr, kind: SocketType) -> io::Result<OwnedFd> {
        let socket = self.socket(local, kind)?;
        self.bind(&socket, local)?;
        Ok(socket)
    }

    /// A socket of the space of the family of `local`, not yet bound.
    fn socket(&self, local: SocketAddr, kind: SocketType) -> io::Result<OwnedFd> {
        let family = if local.is_ipv4() { AddressFamily::Ipv4 } else { AddressFamily::Ipv6 };
        let space = slot_of(&*self.0);
        new_descriptor(|to| network_space::socket(&SYS, space, to, family, kind, PipeFlags::NONE))
            .map_err(io_error)
    }

    fn bind(&self, socket: &OwnedFd, local: SocketAddr) -> io::Result<()> {
        file::bind_address(&SYS, slot_of(socket), slot_of(&*self.0), &address_bytes(local))
            .map_err(io_error)
    }
}

impl Udp {
    /// Sends `bytes` as one datagram to `to`, from the address the socket
    /// is bound to.
    ///
    /// # Errors
    ///
    /// What the kernel answers, as an errno.
    pub fn send_to(&self, bytes: &[u8], to: SocketAddr) -> io::Result<usize> {
        let sent = file::send_to(
            &SYS,
            slot_of(&self.socket),
            slot_of(&*self.space.0),
            &address_bytes(to),
            bytes,
            SocketFlags::NONE,
        )
        .map_err(io_error)?;
        Ok(count(sent.count))
    }

    /// Waits for a datagram and reads it into `buffer`: how many bytes
    /// came, and from where. The bytes of one that does not fit are lost.
    ///
    /// # Errors
    ///
    /// What the kernel answers, as an errno.
    pub fn receive_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        let mut from = [0; Address::SIZE];
        let got =
            file::receive_from(&SYS, slot_of(&self.socket), buffer, &mut from, SocketFlags::NONE)
                .map_err(io_error)?;
        let from = socket_address(&from).ok_or_else(|| io::Error::from_raw_os_error(libc::EIO))?;
        Ok((count(got.count), from))
    }
}

impl Listener {
    /// Waits for a connection and takes it, with the address it came from.
    ///
    /// # Errors
    ///
    /// What the kernel answers, as an errno.
    pub fn accept(&self) -> io::Result<(Stream, SocketAddr)> {
        let slot = slot_of(&self.socket);
        let socket =
            new_descriptor(|to| file::accept(&SYS, slot, to, PipeFlags::NONE)).map_err(io_error)?;
        let mut name = [0; Address::SIZE];
        file::socket_name(&SYS, slot_of(&socket), true, &mut name).map_err(io_error)?;
        let peer = socket_address(&name).ok_or_else(|| io::Error::from_raw_os_error(libc::EIO))?;
        Ok((Stream { socket }, peer))
    }
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let got = file::receive(&SYS, slot_of(&self.socket), buffer, SocketFlags::NONE)
            .map_err(io_error)?;
        Ok(count(got.count))
    }
}

impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let sent =
            file::send(&SYS, slot_of(&self.socket), bytes, SocketFlags::NONE).map_err(io_error)?;
        Ok(count(sent.count))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

macro_rules! as_fd {
    ($($socket:ty),*) => {$(
        impl AsFd for $socket {
            fn as_fd(&self) -> BorrowedFd<'_> {
                self.socket.as_fd()
            }
        }
    )*};
}

as_fd!(Udp, Listener, Stream);

/// A byte count the kernel returned, which fits the buffer it was for.
fn count(bytes: u64) -> usize {
    usize::try_from(bytes).unwrap_or(usize::MAX)
}

/// `address` as radix-network(2)'s Address: the family, the port, the
/// address and, for IPv6, its scope, little-endian as the kernel reads
/// them.
#[must_use]
pub fn address_bytes(address: SocketAddr) -> [u8; Address::SIZE] {
    let mut bytes = [0; Address::SIZE];
    let (family, ip, scope) = match address.ip() {
        IpAddr::V4(ip) => {
            let mut octets = [0; 16];
            octets[..4].copy_from_slice(&ip.octets());
            (AddressFamily::Ipv4, octets, 0)
        }
        IpAddr::V6(ip) => {
            let scope = match address {
                SocketAddr::V6(v6) => v6.scope_id(),
                SocketAddr::V4(_) => 0,
            };
            (AddressFamily::Ipv6, ip.octets(), scope)
        }
    };
    let field = |at: usize, value: &[u8], bytes: &mut [u8; Address::SIZE]| {
        bytes[at..at + value.len()].copy_from_slice(value);
    };
    field(Address::OFFSET_FAMILY, &family.raw().to_le_bytes(), &mut bytes);
    field(Address::OFFSET_PORT, &address.port().to_le_bytes(), &mut bytes);
    field(Address::OFFSET_IP, &ip, &mut bytes);
    field(Address::OFFSET_SCOPE, &scope.to_le_bytes(), &mut bytes);
    bytes
}

/// The address an Address holds, or `None` for a family that is neither
/// IPv4 nor IPv6.
#[must_use]
pub fn socket_address(bytes: &[u8; Address::SIZE]) -> Option<SocketAddr> {
    let at = |offset: usize, size: usize| &bytes[offset..offset + size];
    let family = u32::from_le_bytes(at(Address::OFFSET_FAMILY, 4).try_into().ok()?);
    let port = u16::from_le_bytes(at(Address::OFFSET_PORT, 2).try_into().ok()?);
    let ip: [u8; 16] = at(Address::OFFSET_IP, 16).try_into().ok()?;
    if family == AddressFamily::Ipv4.raw() {
        let octets: [u8; 4] = ip[..4].try_into().ok()?;
        Some(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::from(octets), port)))
    } else if family == AddressFamily::Ipv6.raw() {
        let scope = u32::from_le_bytes(at(Address::OFFSET_SCOPE, 4).try_into().ok()?);
        Some(SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::from(ip), port, 0, scope)))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use radix_abi::network::{Address, AddressFamily};

    use super::{address_bytes, socket_address};

    #[test]
    fn an_ipv4_address_is_the_kernels_with_its_family_port_and_octets() {
        let address: SocketAddr = "10.89.0.1:53".parse().unwrap();
        let bytes = address_bytes(address);
        assert_eq!(
            bytes[Address::OFFSET_FAMILY..Address::OFFSET_FAMILY + 4],
            AddressFamily::Ipv4.raw().to_le_bytes()
        );
        assert_eq!(bytes[Address::OFFSET_PORT..Address::OFFSET_PORT + 2], 53u16.to_le_bytes());
        assert_eq!(bytes[Address::OFFSET_IP..Address::OFFSET_IP + 4], [10, 89, 0, 1]);
        assert_eq!(bytes[Address::OFFSET_IP + 4..Address::OFFSET_IP + 16], [0; 12]);
        assert_eq!(socket_address(&bytes), Some(address));
    }

    #[test]
    fn an_ipv6_address_keeps_its_scope() {
        let address: SocketAddr = "[fe80::1%3]:5353".parse().unwrap();
        let bytes = address_bytes(address);
        assert_eq!(
            bytes[Address::OFFSET_FAMILY..Address::OFFSET_FAMILY + 4],
            AddressFamily::Ipv6.raw().to_le_bytes()
        );
        assert_eq!(bytes[Address::OFFSET_SCOPE..Address::OFFSET_SCOPE + 4], 3u32.to_le_bytes());
        assert_eq!(socket_address(&bytes), Some(address));
        let plain: SocketAddr = "[fd00:89::1]:53".parse().unwrap();
        assert_eq!(socket_address(&address_bytes(plain)), Some(plain));
    }

    #[test]
    fn a_family_that_is_neither_is_no_address() {
        let mut bytes = address_bytes("10.0.0.1:1".parse().unwrap());
        bytes[Address::OFFSET_FAMILY..Address::OFFSET_FAMILY + 4]
            .copy_from_slice(&9u32.to_le_bytes());
        assert_eq!(socket_address(&bytes), None);
    }
}
