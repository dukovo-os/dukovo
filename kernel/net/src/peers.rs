// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whom a network space's datagram socket may answer on the machine's
//! loopback (ADR 0638).
//!
//! A program of the machine that sends to a port the space published, at
//! 127.0.0.1 or `::1`, is seen at that address, and the answer goes back
//! out of the machine's `lo` to it. To the space's programs every other
//! port there is their own loopback's: a socket that could send to any
//! would reach what the machine's services offer the machine alone. So
//! each program that a datagram was really received from is noted here,
//! with the publication it came through, and those noted are answered and
//! no other.
//!
//! [`PEERS_MAX`] are kept, and the one not heard for longest makes room
//! for the next, as Linux's connection tracking forgets the oldest of what
//! it carries. The room is made when the port is published, so that
//! receiving allocates nothing.

use alloc::vec::Vec;

use smoltcp::wire::IpAddress;

use crate::mem::{ALLOC, Alloc};

/// The most programs of the machine one socket may answer at a time.
pub const PEERS_MAX: usize = 256;

/// A program heard.
#[derive(Clone, Copy, Debug)]
struct Heard {
    address: IpAddress,
    port: u16,
    /// The publication its last datagram came through.
    through: u64,
    /// When, counted in datagrams.
    at: u64,
}

impl Heard {
    /// Whether it is the program at `address` and `port`.
    fn is(&self, address: IpAddress, port: u16) -> bool {
        self.port == port && self.address == address
    }
}

/// The programs of the machine that a socket heard through what its space
/// published.
#[derive(Debug)]
pub struct Peers {
    heard: Vec<Heard, Alloc>,
    /// The datagrams heard.
    count: u64,
}

impl Peers {
    /// None, and no room for any.
    #[expect(clippy::new_without_default, reason = "made in the kernel's heap alone")]
    pub const fn new() -> Peers {
        Peers { heard: Vec::new_in(ALLOC), count: 0 }
    }

    /// Makes room for [`PEERS_MAX`]. False if there is no memory for them.
    pub fn make_room(&mut self) -> bool {
        self.heard.try_reserve_exact(PEERS_MAX.saturating_sub(self.heard.len())).is_ok()
    }

    /// Notes that a datagram of the program at `address` and `port` came
    /// through the publication `through`.
    pub fn hear(&mut self, address: IpAddress, port: u16, through: u64) {
        self.count += 1;
        let heard = Heard { address, port, through, at: self.count };
        if let Some(again) = self.heard.iter_mut().find(|other| other.is(address, port)) {
            *again = heard;
        } else if self.heard.len() < PEERS_MAX.min(self.heard.capacity()) {
            // There is room for it.
            let _ = self.heard.push_within_capacity(heard);
        } else if let Some(oldest) = self.heard.iter_mut().min_by_key(|other| other.at) {
            *oldest = heard;
        }
    }

    /// The publication that the last datagram of the program at `address`
    /// and `port` came through, `None` for one not heard.
    pub fn through(&self, address: IpAddress, port: u16) -> Option<u64> {
        self.heard.iter().find(|heard| heard.is(address, port)).map(|heard| heard.through)
    }

    /// Forgets those heard through `publication`, which is no more.
    pub fn forget(&mut self, publication: u64) {
        self.heard.retain(|heard| heard.through != publication);
    }
}

#[cfg(test)]
mod tests {
    use smoltcp::wire::{IpAddress, Ipv6Address};

    use super::{PEERS_MAX, Peers};

    const HOME: IpAddress = IpAddress::v4(127, 0, 0, 1);

    fn peers() -> Peers {
        let mut peers = Peers::new();
        assert!(peers.make_room());
        peers
    }

    #[test]
    fn a_program_is_answered_once_it_was_heard_at_its_address_and_port() {
        let mut peers = peers();
        assert_eq!(peers.through(HOME, 7000), None);
        peers.hear(HOME, 7000, 3);
        assert_eq!(peers.through(HOME, 7000), Some(3));
        // Not another port of the machine's, nor the port at `::1`.
        assert_eq!(peers.through(HOME, 7001), None);
        assert_eq!(peers.through(IpAddress::Ipv6(Ipv6Address::LOCALHOST), 7000), None);
        // The answer goes out of the port it last sent to.
        peers.hear(HOME, 7000, 4);
        assert_eq!(peers.through(HOME, 7000), Some(4));
        peers.forget(3);
        assert_eq!(peers.through(HOME, 7000), Some(4));
        peers.forget(4);
        assert_eq!(peers.through(HOME, 7000), None);
    }

    #[test]
    fn the_one_not_heard_for_longest_makes_room() {
        let mut peers = peers();
        let all = 1000..1000 + PEERS_MAX as u16;
        for port in all.clone() {
            peers.hear(HOME, port, 1);
        }
        // The first is heard again, so the second is the oldest.
        peers.hear(HOME, 1000, 1);
        peers.hear(HOME, 9000, 1);
        assert_eq!(peers.through(HOME, 1001), None);
        for port in all.filter(|&port| port != 1001).chain([9000]) {
            assert_eq!(peers.through(HOME, port), Some(1), "{port}");
        }
    }

    #[test]
    fn with_no_room_none_is_noted() {
        let mut peers = Peers::new();
        peers.hear(HOME, 7000, 1);
        assert_eq!(peers.through(HOME, 7000), None);
    }
}
