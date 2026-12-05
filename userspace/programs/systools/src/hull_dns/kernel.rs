// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The real [`Binder`]: a network space of the program's own that takes
//! the place of the name server on the network's segment
//! (`network_space serve_names`, radix-network-space(2)), with a UDP
//! socket and a TCP listener on port 53 of each gateway address in it.
//!
//! The space and the segment are made and opened as Hull makes and opens
//! them ([`Kernel`]). The sockets are the space's (`sysapi::space`), made
//! and bound through its capability, since the kernel gives a space's
//! sockets to no other network capability. The segment is opened with the
//! prefixes the network's file names, which the kernel checks against a
//! segment that is live: a segment with other prefixes is refused, so the
//! name server never answers at a gateway that is not the segment's. Built
//! for another system every call fails with no_such_syscall.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use radix_abi::network_space;
use sysapi::space::Space;

use super::files::Network;
use super::server::{Acceptor, Binder, Bound, Datagrams, PORT};
use crate::hull::assemble::kernel::Kernel;
use crate::hull::assemble::{Spaces, System};
use crate::sys::{SYS, io_error};

/// How many connections a listener keeps waiting.
const BACKLOG: u32 = 16;

/// Makes the sockets in network spaces.
pub struct KernelBinder;

impl Binder for KernelBinder {
    fn bind(&mut self, network: &Network) -> io::Result<Bound> {
        let prefixes = network.prefixes().map_err(io::Error::other)?;
        let mut kernel = Kernel::new();
        let space = kernel.make_network_space().map_err(io::Error::other)?;
        let place = kernel
            .open_segment(&network.segment, &prefixes)
            .map_err(|why| io::Error::other(format!("the segment cannot be opened: {why}")))?;
        network_space::serve_names(&SYS, space, place).map_err(|status| {
            let error = io_error(status);
            io::Error::new(error.kind(), format!("the name server's place is not given: {error}"))
        })?;
        let space = kernel
            .take(space)
            .map(Space::new)
            .ok_or_else(|| io::Error::from_raw_os_error(libc::EBADF))?;
        let mut udp: Vec<Arc<dyn Datagrams>> = Vec::new();
        let mut tcp: Vec<Arc<dyn Acceptor>> = Vec::new();
        for gateway in &network.gateways {
            let at = SocketAddr::new(*gateway, PORT);
            udp.push(Arc::new(space.udp(at)?));
            tcp.push(Arc::new(space.listen(at, BACKLOG)?));
        }
        // The space leaves with the last socket, and with it the place on
        // the segment; the kernel keeps the segment's capability as long.
        Ok(Bound { udp, tcp, kept: Box::new((space, kernel)) })
    }
}
