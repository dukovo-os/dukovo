// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How long a TCP segment its way takes (ADR 0345; RFC 1191, RFC 8201).
//!
//! No packet the stack sends may be fragmented, so a router drops one
//! that is too long for its next link and says what that link takes:
//! "fragmentation needed" or "packet too big". The connection sends no
//! longer segments from then on, and what was under way again. Without
//! it, one whose handshake went through would wait for its timeout with
//! its first full segment, as on an interface of 9000 bytes whose way
//! goes on over a link of 1500.
//!
//! Anyone can send such an error. The stack takes it for a connection of
//! those addresses and ports alone, and only with the sequence number of
//! a segment under way, as RFC 5927 has it, which a machine off the path
//! would have to guess. No error makes a segment shorter than every link
//! can be asked to take.
//!
//! Each connection learns the length for itself, and keeps it for as
//! long as it lives.

use core::cell::Cell;

use smoltcp::socket::{AnySocket, tcp};
use smoltcp::wire::{IpAddress, IpVersion};

use crate::reports::TooLong;
use crate::{Link, Stack};

/// The bytes of a TCP header, and of the headers of IP before it.
const TCP_HEADER: usize = 20;
const IPV4_HEADER: usize = 20;
const IPV6_HEADER: usize = 40;

/// The least MTU a report is believed to: that of IPv4's shortest packet
/// every machine takes, RFC 1191's answer to a router that names none,
/// and IPv6's least link.
const LEAST_V4: usize = 576;
const LEAST_V6: usize = 1280;

/// How many connections' reports are kept in one poll. A connection there
/// was no room for hears the next one, as its segment is sent again.
const KEPT: usize = 8;

/// The reports a poll heard, until it gives the sockets back.
#[derive(Default)]
pub struct Reported {
    kept: [Cell<Option<TooLong>>; KEPT],
    any: Cell<bool>,
}

impl Reported {
    /// Keeps `report`, in place of one of the same connection.
    pub fn keep(&self, report: TooLong) {
        let same = |kept: &TooLong| (kept.local, kept.remote) == (report.local, report.remote);
        let taken = |slot: &&Cell<Option<TooLong>>| slot.get().is_none_or(|kept| same(&kept));
        if let Some(slot) = self.kept.iter().find(taken) {
            slot.set(Some(report));
            self.any.set(true);
        }
    }

    /// Takes what is kept.
    pub fn take(&self) -> impl Iterator<Item = TooLong> + '_ {
        let kept = if self.any.take() { &self.kept[..] } else { &[] };
        kept.iter().filter_map(Cell::take)
    }
}

/// The longest segment, options with it, for the way of `report`'s: `None`
/// if the router names no less than `mtu`, the longest packet the
/// interface sends, so that no segment of its can have been too long, or
/// less than every way of IPv6 takes (RFC 8201, section 4).
pub fn segment(report: &TooLong, mtu: usize) -> Option<usize> {
    let (least, header) = match report.local.addr {
        IpAddress::Ipv4(_) => (LEAST_V4, IPV4_HEADER),
        IpAddress::Ipv6(_) => (LEAST_V6, IPV6_HEADER),
    };
    let named = usize::try_from(report.mtu).ok()?;
    if named < least && report.local.addr.version() == IpVersion::Ipv6 {
        return None;
    }
    let takes = named.max(least);
    (takes < mtu).then(|| takes - header - TCP_HEADER)
}

impl<L: Link> Stack<L> {
    /// Has the connections the last poll heard reports for send shorter
    /// segments. Returns whether one has something to send again.
    pub(crate) fn shorten_segments(&mut self) -> bool {
        let mut again = false;
        for report in self.too_long.take() {
            let Some(segment) = segment(&report, self.mtu) else { continue };
            let ends = (Some(report.local), Some(report.remote));
            let its = |socket: &tcp::Socket<'static>| {
                (socket.local_endpoint(), socket.remote_endpoint()) == ends
            };
            let handle = self.sockets.iter().find_map(|(handle, socket)| {
                tcp::Socket::downcast(socket).is_some_and(its).then_some(handle)
            });
            if let Some(socket) =
                handle.and_then(|handle| self.sockets.try_get_mut::<tcp::Socket<'static>>(handle))
            {
                again |= socket.shorten_segments(self.iface.context(), report.sequence, segment);
            }
        }
        again
    }
}
