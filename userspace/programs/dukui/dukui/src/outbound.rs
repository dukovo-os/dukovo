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
//! identifier, and, in a chain of `Origin::App` that met a mark, asks the
//! runtime on the UI thread, which holds the marks and the card that asks
//! about them (section 8.4). Only a chain of `Origin::App` meets marks: a
//! client's or a page's chain is held to its first command's `uses` alone
//! (sections 8.4 and 42.3). Until that card comes (PR 23b), a mark that
//! would need it refuses, as DukUI's own sending calls do.
//!
//! "Local" is decided from the address as written, with no lookup: a
//! literal loopback, link-local, private or unique-local address, and
//! `localhost`, names under `localhost` and `local`, and names of one
//! label. A host made only of numbers is read as `getaddrinfo` reads it,
//! as an IPv4 address in the forms of `inet_aton` (`127.1`, `0x7f.1`,
//! `2130706433`), and is local only if that address is. The identifier
//! states what the app means to reach; the bundle's network rights are
//! what the system enforces.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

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
            Refusal::Undeclared(identifier)
            | Refusal::Marked(identifier)
            | Refusal::Unknown(identifier) => identifier,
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
            Refusal::Unknown(identifier) => {
                write!(f, "no chain can be told for a use of {identifier}")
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
/// Only a chain of `Origin::App` meets marks; a client's or a page's chain
/// is held to its first command's `uses` alone.
///
/// # Panics
///
/// In a debug build, when it is awaited where no task runs: the chain the
/// send belongs to was lost on the way.
///
/// # Errors
///
/// An [`OutboundError`] when the chain may not send there: a client's or
/// a page's chain whose first command did not declare the identifier, or
/// a chain that met a mark not allowed for it; and, in a release build,
/// where no task runs, since no one can say for whom the send is.
pub async fn outbound(url: &Url) -> Result<(), OutboundError> {
    let identifier = identifier_of(url);
    let Some((chain, work, inbox)) = task::current_work() else {
        log::bug(format_args!(
            "outbound({}) was called outside a task, so its chain was lost",
            url.as_str()
        ));
        return Err(OutboundError { refusal: Refusal::Unknown(identifier) });
    };
    chain.note_use(work, identifier);
    let told = |refused: Option<&Refusal>| {
        let refused = refused.map(|refused| refused.reason());
        inbox.sends.asked(url, identifier, work.id, chain.origin(), refused);
    };
    if let Some(refusal) = chain.refusal(&attributes_of(identifier)) {
        told(Some(&refusal));
        log::info(format_args!(
            "{} may not reach {} ({identifier}): {}, its chain's first command, does not declare \
             it",
            work.id,
            url.origin().as_str(),
            chain.first()
        ));
        return Err(OutboundError { refusal });
    }
    if !chain.may_meet_marks() {
        told(None);
        return Ok(());
    }
    let (answer, answered) = tokio::sync::oneshot::channel();
    inbox.push(Event::Outbound { chain: Arc::clone(&chain), work, identifier, answer });
    let refusal = match answered.await {
        Ok(refusal) => refusal,
        // The runtime ended before it answered: nothing may be sent for a
        // chain no one can vouch for.
        Err(_) => Some(Refusal::Marked(identifier)),
    };
    told(refusal.as_ref());
    refusal.map_or(Ok(()), |refusal| Err(OutboundError { refusal }))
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
        // `getaddrinfo` reads a host of numbers as an IPv4 address, so a
        // host that is not one is never a name on the local network.
        Err(_) if host.split('.').all(|label| label.starts_with(|c: char| c.is_ascii_digit())) => {
            inet_aton(&host).is_some_and(is_local_v4)
        }
        // A name of one label (`localhost`, a search-domain name), or one
        // under `.localhost` or the link-local `.local`.
        Err(_) => match host.rsplit_once('.') {
            None => !host.is_empty(),
            Some((_, last)) => last == "localhost" || last == "local",
        },
    }
}

/// An IPv4 address as `inet_aton` reads it: one to four parts split by
/// dots, each decimal, octal (a leading 0) or hex (`0x`), the last part
/// filling the bytes the others leave.
fn inet_aton(text: &str) -> Option<Ipv4Addr> {
    let parts = text.split('.').map(number_part).collect::<Option<Vec<u64>>>()?;
    let (last, leading) = parts.split_last()?;
    if leading.len() > 3 || leading.iter().any(|&part| part > 0xff) {
        return None;
    }
    let last_bytes = 4 - u32::try_from(leading.len()).ok()?;
    if *last >= 1 << (8 * last_bytes) {
        return None;
    }
    let high = leading.iter().fold(0u64, |address, &part| address << 8 | part);
    let address = high << (8 * last_bytes) | last;
    Some(Ipv4Addr::from(u32::try_from(address).ok()?))
}

/// One part of an `inet_aton` address, `None` when it is empty, has a
/// digit its base lacks, or does not fit in 32 bits.
fn number_part(part: &str) -> Option<u64> {
    let (digits, base) =
        if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
            (hex, 16)
        } else if part.len() > 1 && part.starts_with('0') {
            (&part[1..], 8)
        } else {
            (part, 10)
        };
    // `from_str_radix` accepts a leading `+`, which `inet_aton` does not.
    if !digits.chars().all(|c| c.is_digit(base)) {
        return None;
    }
    u32::from_str_radix(digits, base).ok().map(u64::from)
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
    use std::future::Future;

    use super::{identifier_of, inet_aton, is_local};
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
            "2130706433",
            "0x7f.1",
            "127.1",
            "017700000001",
            "0x7f000001",
            "0177.0.0.1",
            "10.1",
            "192.168.257",
            "0xA.0.0.1",
            "127.1.",
            "127.256",
            "0",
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
            "16843009",
            "0x01010101",
            "1.1.1",
            "1.0x10101",
            "01.01.01.01",
            "010.1.1.1",
            "1.1.1.1.",
            "4294967295",
            "4294967296",
            "256.1.1.1",
            "127.0.0.256",
            "127.16777216",
            "1.2.3.4.5",
            "1..2",
            "0x",
            "08.1",
            "0xg",
            "+1.1.1.1",
            "127.0.0.1x",
            "1e100",
            "1e100.net",
            "3com.com",
            "1.example.org",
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

    #[test]
    fn inet_aton_reads_one_to_four_parts_in_three_bases() {
        let read = |text| inet_aton(text).map(|address| address.to_string());
        assert_eq!(read("16843009").as_deref(), Some("1.1.1.1"));
        assert_eq!(read("0x7f.1").as_deref(), Some("127.0.0.1"));
        assert_eq!(read("0X7F.0.1").as_deref(), Some("127.0.0.1"));
        assert_eq!(read("127.1").as_deref(), Some("127.0.0.1"));
        assert_eq!(read("017700000001").as_deref(), Some("127.0.0.1"));
        assert_eq!(read("0177.0.0.1").as_deref(), Some("127.0.0.1"));
        assert_eq!(read("1.2.65535").as_deref(), Some("1.2.255.255"));
        assert_eq!(read("1.2.65536"), None);
        assert_eq!(read("1.2.3.256"), None);
        assert_eq!(read("4294967295").as_deref(), Some("255.255.255.255"));
        assert_eq!(read("4294967296"), None);
        assert_eq!(read(""), None);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "its chain was lost")]
    fn a_send_outside_a_task_is_a_bug() {
        let url = Url::parse("http://localhost/").unwrap();
        let mut send = std::pin::pin!(super::outbound(&url));
        let _ = send.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop()));
    }
}
