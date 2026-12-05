// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The real [`Binder`]: a network space of the program's own that takes
//! the place of the name server on the network's segment
//! (`network_space serve_names`, radix-network-space(2)), with a UDP
//! socket and a TCP listener on port 53 of each gateway address in it.
//!
//! The sockets are the space's (`sysapi::space`), made and bound through
//! its capability, since the kernel gives a space's sockets to no other
//! network capability. The segment is opened with no prefixes, which the
//! kernel allows for a segment that is live: the name server asks nothing
//! of its addresses, the segment's gateways are its own. Built for another
//! system every call fails with no_such_syscall.

use std::io;
use std::net::{IpAddr, SocketAddr};

use radix_abi::{network, network_space};
use sysapi::kernel::{SYS, io_error, new_descriptor, slot_of};
use sysapi::space::Space;

use super::server::{Acceptor, Binder, Bound, Datagrams, PORT};
use crate::ip::through_slots;

/// How many connections a listener keeps waiting.
const BACKLOG: u32 = 16;

/// Makes the sockets in network spaces.
pub struct KernelBinder;

impl Binder for KernelBinder {
    fn bind(&mut self, segment: &str, gateways: &[IpAddr]) -> io::Result<Bound> {
        let space = new_descriptor(|to| through_slots(|slot| network::make_space(&SYS, slot, to)))
            .map_err(io_error)?;
        let place = new_descriptor(|to| {
            through_slots(|slot| {
                network::open_segment(&SYS, slot, segment.as_bytes(), &[], &[], to)
            })
        })
        .map_err(|status| {
            let error = io_error(status);
            io::Error::new(error.kind(), format!("the segment cannot be opened: {error}"))
        })?;
        network_space::serve_names(&SYS, slot_of(&space), slot_of(&place)).map_err(|status| {
            let error = io_error(status);
            io::Error::new(error.kind(), format!("the name server's place is not given: {error}"))
        })?;
        let space = Space::new(space);
        let mut udp: Vec<std::sync::Arc<dyn Datagrams>> = Vec::new();
        let mut tcp: Vec<std::sync::Arc<dyn Acceptor>> = Vec::new();
        for gateway in gateways {
            let at = SocketAddr::new(*gateway, PORT);
            udp.push(std::sync::Arc::new(space.udp(at)?));
            tcp.push(std::sync::Arc::new(space.listen(at, BACKLOG)?));
        }
        // The space leaves with the last socket, and with it the place on
        // the segment; the segment's capability is kept as long.
        Ok(Bound { udp, tcp, kept: Box::new((space, place)) })
    }
}
