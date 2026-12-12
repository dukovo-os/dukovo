// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The check an app's own network code makes before it sends (section
//! 18.7 of the design).
//!
//! DukUI cannot see what an app's own sockets send, so before each
//! connection or request the app's network code awaits [`outbound`]. It
//! charges the send to the chain of the task it runs in: it records the
//! identifier the send uses (`network.local` for this machine and the
//! local network, `network.outbound` for anything else), refuses it in a
//! client's or a page's chain whose first command did not declare that
//! identifier, and, in any chain but the person's that met a mark, asks
//! the runtime on the UI thread, which holds the marks and the card that
//! asks about them (section 8.4). Until that card comes (PR 23b), a mark
//! that would need it refuses, as DukUI's own sending calls do.
//!
//! "Local" is decided from the address as written, with no lookup: a
//! literal loopback, link-local, private or unique-local address, and
//! `localhost`, names under `localhost` and `local`, and names of one
//! label. The identifier states what the app means to reach; the bundle's
//! network rights are what the system enforces.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::chain::Refusal;
use crate::command::uses;
use crate::task::{self, Event};
use crate::{Reason, Text, Url, log};

/// Why [`outbound`] refused a send. Its [`Reason`] is the sentence the
/// person, a script or a client reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboundError {
    refusal: Refusal,
}

impl OutboundError {
    /// The identifier the refused send would have used.
    #[must_use]
    pub fn identifier(&self) -> &'static str {
        match self.refusal {
            Refusal::Undeclared(identifier) | Refusal::Marked(identifier) => identifier,
            Refusal::NotScriptable => uses::NETWORK_OUTBOUND,
        }
    }
}

impl Reason for OutboundError {
    fn reason(&self) -> Text {
        self.refusal.reason()
    }
}

impl fmt::Display for OutboundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.refusal {
            Refusal::Undeclared(identifier) => {
                write!(f, "the chain's first command does not declare {identifier}")
            }
            Refusal::Marked(identifier) => {
                write!(f, "a mark the chain met was not allowed for {identifier}")
            }
            Refusal::NotScriptable => f.write_str("the chain may not send"),
        }
    }
}

impl std::error::Error for OutboundError {}

/// Charges a send to `url` to the chain of the task this runs in, and
/// says whether it may go. Call it before each connection or request the
/// app's own network code makes, in a task or in the stream a
/// subscription makes.
///
/// # Errors
///
/// An [`OutboundError`] when the chain may not send there: a client's or
/// a page's chain whose first command did not declare the identifier, or
/// a chain that met a mark not allowed for it.
pub async fn outbound(url: &Url) -> Result<(), OutboundError> {
    let identifier = identifier_of(url);
    let Some(chain) = task::current_chain() else {
        log::debug(format_args!(
            "outbound({}) was called outside a task, so nothing is charged",
            url.as_str()
        ));
        return Ok(());
    };
    chain.note_use(identifier);
    if let Some(refusal) = chain.refusal(&attributes_of(identifier)) {
        log::info(format_args!(
            "{} may not reach {} ({identifier}): its chain's first command does not declare it",
            chain.first(),
            url.origin().as_str()
        ));
        return Err(OutboundError { refusal });
    }
    if !chain.may_meet_marks() {
        return Ok(());
    }
    let Some(inbox) = task::current_inbox() else { return Ok(()) };
    let (answer, answered) = tokio::sync::oneshot::channel();
    inbox.push(Event::Outbound { chain, identifier, answer });
    match answered.await {
        Ok(None) => Ok(()),
        Ok(Some(refusal)) => Err(OutboundError { refusal }),
        // The runtime ended before it answered: nothing may be sent for a
        // chain no one can vouch for.
        Err(_) => Err(OutboundError { refusal: Refusal::Marked(identifier) }),
    }
}

/// The command attributes that say a command uses `identifier`.
pub(crate) fn attributes_of(identifier: &'static str) -> crate::Attributes {
    const LOCAL: &[&str] = &[uses::NETWORK_LOCAL];
    const OUTBOUND: &[&str] = &[uses::NETWORK_OUTBOUND];
    crate::Attributes::new().uses(if identifier == uses::NETWORK_LOCAL { LOCAL } else { OUTBOUND })
}

/// `network.local` for an address on this machine or the local network,
/// as written, and `network.outbound` for every other.
fn identifier_of(url: &Url) -> &'static str {
    if is_local(url.host()) { uses::NETWORK_LOCAL } else { uses::NETWORK_OUTBOUND }
}

fn is_local(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let literal = host.strip_prefix('[').and_then(|inner| inner.strip_suffix(']')).unwrap_or(&host);
    match literal.parse::<IpAddr>() {
        Ok(IpAddr::V4(address)) => is_local_v4(address),
        Ok(IpAddr::V6(address)) => is_local_v6(address),
        // A name of one label (`localhost`, a search-domain name), or one
        // under `.localhost` or the link-local `.local`.
        Err(_) => match host.rsplit_once('.') {
            None => !host.is_empty(),
            Some((_, last)) => last == "localhost" || last == "local",
        },
    }
}

fn is_local_v4(address: Ipv4Addr) -> bool {
    address.is_loopback()
        || address.is_link_local()
        || address.is_private()
        || address.is_unspecified()
}

fn is_local_v6(address: Ipv6Addr) -> bool {
    if let Some(mapped) = address.to_ipv4_mapped() {
        return is_local_v4(mapped);
    }
    let first = address.segments()[0];
    address.is_loopback()
        || address.is_unspecified()
        // fe80::/10, link-local.
        || first & 0xffc0 == 0xfe80
        // fc00::/7, unique-local.
        || first & 0xfe00 == 0xfc00
}

#[cfg(test)]
mod tests {
    use super::{identifier_of, is_local};
    use crate::Url;
    use crate::command::uses;

    #[test]
    fn local_addresses_are_told_from_the_address_alone() {
        for host in [
            "127.0.0.1",
            "127.8.9.10",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.20",
            "169.254.3.4",
            "0.0.0.0",
            "[::1]",
            "[fe80::1]",
            "[febf::1]",
            "[fc00::1]",
            "[fd12:3456::1]",
            "[::ffff:192.168.0.1]",
            "localhost",
            "LocalHost.",
            "notes.localhost",
            "printer.local",
            "nas",
        ] {
            assert!(is_local(host), "{host} is local");
        }
        for host in [
            "8.8.8.8",
            "172.32.0.1",
            "100.64.0.1",
            "192.169.0.1",
            "[2001:db8::1]",
            "[fec0::1]",
            "[::ffff:8.8.8.8]",
            "example.org",
            "local.example.org",
            "localhost.example.org",
        ] {
            assert!(!is_local(host), "{host} is not local");
        }
    }

    #[test]
    fn a_url_s_host_names_its_identifier() {
        let identifier = |text| identifier_of(&Url::parse(text).unwrap());
        assert_eq!(identifier("https://example.org/feed"), uses::NETWORK_OUTBOUND);
        assert_eq!(identifier("http://localhost:8080/"), uses::NETWORK_LOCAL);
        assert_eq!(identifier("http://[::1]:9000/"), uses::NETWORK_LOCAL);
    }
}
