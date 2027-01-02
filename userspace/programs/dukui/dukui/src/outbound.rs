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
//! identifier or is `local`, and, in a chain of `Origin::App` that met a
//! mark, asks the runtime on the UI thread, which holds the marks and the
//! card that asks about them (section 8.4): the task waits for the person's
//! answer, and a no, or nobody to show the card, refuses the send. Only a
//! chain of `Origin::App` meets marks: a client's or a page's chain is held
//! to its first command's `uses` alone (sections 8.4 and 42.3). Outside a
//! task of a running app there is no chain to charge, so nothing may be
//! sent.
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
use crate::task::{self, CurrentWork, Event};
use crate::{Reason, Text, Url, log};

/// Why [`outbound`] refused a send. Its [`Reason`] is the sentence the
/// person, a script or a client reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboundError {
    identifier: &'static str,
    refusal: Refusal,
}

impl OutboundError {
    /// The identifier the refused send would have used.
    #[must_use]
    pub fn identifier(&self) -> &'static str {
        self.identifier
    }
}

impl Reason for OutboundError {
    fn reason(&self) -> Text {
        self.refusal.reason()
    }
}

impl fmt::Display for OutboundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.refusal.fmt(f)
    }
}

impl std::error::Error for OutboundError {}

/// Charges a send to `url` to the chain of the task this runs in, and
/// says whether it may go. Call it before each connection or request the
/// app's own network code makes, in a task or in the stream a
/// subscription makes.
///
/// Only a chain of `Origin::App` meets marks; a client's or a page's chain
/// is held to its first command's `uses` alone. A chain that met one waits
/// here for the person, who may take minutes to answer: ask before opening
/// what times out.
///
/// # Errors
///
/// An [`OutboundError`] when the chain may not send there: a client's or
/// a page's chain whose first command did not declare the identifier or is
/// `local`, or a chain that met a mark not allowed for it. Where no task of
/// a running app runs, no one can say for whom the send is, so it is an
/// error too: a send from a thread of the app's own is made in a task
/// instead.
pub async fn outbound(url: &Url) -> Result<(), OutboundError> {
    let identifier = identifier_of(url);
    let Some(asking) = task::current_work() else {
        log::info(format_args!(
            "Nothing is sent to {}: outbound was awaited outside a task, so its chain is lost",
            url.origin().as_str()
        ));
        return Err(OutboundError { identifier, refusal: Refusal::Unknown(identifier) });
    };
    let refusal = may_use(&asking, identifier).await.err();
    let (chain, work, inbox) = asking;
    inbox.sends.asked(url, identifier, work.id, chain.origin(), refusal.map(Refusal::reason));
    let Some(refusal) = refusal else { return Ok(()) };
    log::info(format_args!("{} sends nothing to {}", work.id, url.origin().as_str()));
    Err(OutboundError { identifier, refusal })
}

/// Whether this runs in a task of a running app, or in the stream of one of
/// its subscriptions, so that [`outbound`] has a chain to charge. A library's
/// double for a server asks, as it sends nothing and is used in a test
/// without an app too.
#[must_use]
pub fn in_task() -> bool {
    task::current_work().is_some()
}

/// Charges a use of `identifier` to the chain whose task asks for it, and
/// says whether the chain may go on to it.
///
/// # Errors
///
/// The reason it may not.
pub(crate) async fn may_use(
    (chain, work, inbox): &CurrentWork,
    identifier: &'static str,
) -> Result<(), Refusal> {
    chain.note_use(*work, identifier);
    if let Some(refusal) = chain.use_refusal(*work, identifier) {
        log::info(format_args!(
            "{} may not use {identifier} in the chain {} began: {refusal}",
            work.id,
            chain.first()
        ));
        chain.note_refused(work.id, refusal);
        return Err(refusal);
    }
    // Work that outlives its app has no one left to answer for it.
    let unknown = Refusal::Unknown(identifier);
    if inbox.has_ended() {
        return Err(unknown);
    }
    if !chain.may_meet_marks() {
        return Ok(());
    }
    let (answer, answered) = tokio::sync::oneshot::channel();
    inbox.push(Event::MayUse { chain: Arc::clone(chain), work: *work, identifier, answer });
    match answered.await {
        Ok(None) => Ok(()),
        Ok(Some(refusal)) => Err(refusal),
        // The app ended before it answered.
        Err(_) => Err(unknown),
    }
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
    use std::task::{Context, Poll, Waker};

    use super::{identifier_of, inet_aton, is_local};
    use crate::Url;
    use crate::chain::Refusal;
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
    fn nothing_is_sent_outside_a_task() {
        let url = Url::parse("http://localhost/").unwrap();
        let send = std::pin::pin!(super::outbound(&url));
        let context = &mut Context::from_waker(Waker::noop());
        let Poll::Ready(Err(refused)) = send.poll(context) else { panic!("it was not refused") };
        assert_eq!(refused.refusal, Refusal::Unknown(uses::NETWORK_LOCAL));
        assert_eq!(refused.identifier(), uses::NETWORK_LOCAL);
        assert!(!super::in_task());
    }
}
