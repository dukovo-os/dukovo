// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The fetch of one picture from the web, as web-picture(8) does it for an
//! app that DukUI runs, so that no app carries the code for TLS.
//!
//! An address is often somebody else's: a picture in a message, a feed, a
//! client's argument. So it is fetched only over `https`, from addresses on
//! the internet alone, checked on the addresses the connection is made to,
//! at each redirect again, with bounds on bytes and time, and with nothing
//! that names the person or the computer. The process has the sandbox of
//! the app that started it, so the kernel holds it to the app's own right
//! to the network. As a program of its own it keeps less than that: what it
//! needs from files is in [`Web`] before it reads the address, and then it
//! lets go of all but the internet (`main.rs`).
//!
//! One line with the address comes in. One line goes out, `ok LENGTH` with
//! that many bytes after it, or a [`Failure`]'s word. DukUI reads it in
//! `image/web.rs`.

#![forbid(unsafe_code)]

use std::io::{self, BufRead, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::time::{Duration, Instant};

use tuf::http;
use tuf::url::Url;

mod lookup;

/// The longest address that is asked for.
const ADDRESS_MAX: usize = 2048;

/// The largest file of a picture from the web, in bytes.
pub const BYTES_MAX: u64 = 8 << 20;

/// The most redirects one picture follows.
const REDIRECTS: usize = 5;

/// How long a picture may take to come, with every redirect, however slowly
/// its servers send.
const WHOLE: Duration = Duration::from_secs(60);

/// The most addresses of one name that are tried.
const TRIED: usize = 4;

/// Why there are no bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    /// The address, or one it redirects to, is not an `https` address.
    Address,
    /// The address leads to this computer or the network it is on.
    Local,
    /// No connection, or the server gave no picture.
    Unreachable,
    /// The file has more bytes than a picture may.
    TooLarge,
}

impl Failure {
    /// The line that says it.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Failure::Address => "address",
            Failure::Local => "local",
            Failure::Unreachable => "unreachable",
            Failure::TooLarge => "too-large",
        }
    }
}

/// Reads one address from `from`, fetches it and writes what came to `to`.
///
/// # Errors
///
/// What reading the address or writing the answer fails with. A fetch that
/// gives nothing is an answer.
pub fn answer(from: impl BufRead, to: impl Write) -> io::Result<()> {
    answer_with(from, to, &|address| fetch(address, &resolve, &ask))
}

/// What a fetch needs from this computer's files: the certificates that are
/// trusted and where the resolver is.
pub struct Web {
    resolvers: lookup::Resolvers,
}

impl Web {
    /// Reads the files.
    #[must_use]
    pub fn of_system() -> Web {
        http::read_certificates();
        Web { resolvers: lookup::Resolvers::of_system() }
    }

    /// [`answer`], opening no file.
    ///
    /// # Errors
    ///
    /// As [`answer`].
    pub fn answer(&self, from: impl BufRead, to: impl Write) -> io::Result<()> {
        let resolve = |host: &str, port, until| self.resolvers.addresses(host, port, until);
        answer_with(from, to, &|address| fetch(address, &resolve, &ask))
    }
}

/// [`answer`], fetching as `fetch` does.
fn answer_with(
    from: impl BufRead,
    mut to: impl Write,
    fetch: &dyn Fn(&str) -> Result<Vec<u8>, Failure>,
) -> io::Result<()> {
    // Room for the longest address and its newline, and one byte that shows
    // a longer one.
    let mut line = Vec::new();
    from.take(ADDRESS_MAX as u64 + 2).read_until(b'\n', &mut line)?;
    let got = match line.strip_suffix(b"\n").map(std::str::from_utf8) {
        Some(Ok(address)) => fetch(address),
        _ => Err(Failure::Address),
    };
    match got {
        Ok(bytes) => {
            writeln!(to, "ok {}", bytes.len())?;
            to.write_all(&bytes)?;
        }
        Err(failure) => writeln!(to, "{}", failure.word())?,
    }
    to.flush()
}

/// `address` as one that may be fetched.
fn checked(address: &str) -> Result<Url, Failure> {
    let refused = Failure::Address;
    if address.len() > ADDRESS_MAX || !address.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(refused);
    }
    let url = Url::parse(address).map_err(|_| refused)?;
    if url.scheme() == "https" { Ok(url) } else { Err(refused) }
}

/// Looks a name's addresses up, until the moment given.
type Resolve<'a> = &'a dyn Fn(&str, u16, Instant) -> io::Result<Vec<SocketAddr>>;

/// Sends one request to one of the addresses, and follows nothing. The answer
/// ends at the moment given, whole or not.
type Ask<'a> = &'a dyn Fn(&Url, &[SocketAddr], Instant) -> io::Result<Answer>;

/// What a server answered.
struct Answer {
    status: u16,
    location: Option<String>,
    body: Box<dyn Read>,
}

/// Asks the C library, which takes no end: whoever waits for the picture
/// gives up on it by themselves.
fn resolve(host: &str, port: u16, _: Instant) -> io::Result<Vec<SocketAddr>> {
    Ok((host, port).to_socket_addrs()?.collect())
}

/// One `GET` with no cookie, no referrer and no name but the system's.
fn ask(url: &Url, addresses: &[SocketAddr], until: Instant) -> io::Result<Answer> {
    let headers = [("Accept", "image/png, image/jpeg, image/gif, image/webp")];
    let answer = http::exchange_to("GET", url, (addresses, until), &headers, &[])
        .map_err(io::Error::other)?;
    let location = answer.headers.into_iter().find(|(name, _)| name == "location");
    Ok(Answer {
        status: answer.status,
        location: location.map(|(_, value)| value),
        body: Box::new(answer.body),
    })
}

/// The bytes at `address`, from the internet.
fn fetch(address: &str, resolve: Resolve<'_>, ask: Ask<'_>) -> Result<Vec<u8>, Failure> {
    let unreachable = Failure::Unreachable;
    let mut url = checked(address)?;
    let until = Instant::now() + WHOLE;
    for _ in 0..=REDIRECTS {
        let mut addresses =
            resolve(http::bare_host(&url), http::port_of(&url), until).map_err(|_| unreachable)?;
        // One address of this network among them refuses the name: which
        // of them a connection takes is not the server's to choose.
        if !addresses.iter().all(|address| is_public(address.ip())) {
            return Err(Failure::Local);
        }
        addresses.truncate(TRIED);
        let answer = ask(&url, &addresses, until).map_err(|_| unreachable)?;
        match answer.status {
            200 => return body(answer.body),
            301 | 302 | 303 | 307 | 308 => {
                let location = answer.location.ok_or(unreachable)?;
                let next = url.resolve(&location).map_err(|_| unreachable)?;
                if next.scheme() != "https" {
                    return Err(Failure::Address);
                }
                url = next;
            }
            _ => return Err(unreachable),
        }
    }
    Err(unreachable)
}

/// The whole of `from`, within the bound on bytes.
fn body(from: Box<dyn Read>) -> Result<Vec<u8>, Failure> {
    let mut bytes = Vec::new();
    from.take(BYTES_MAX + 1).read_to_end(&mut bytes).map_err(|_| Failure::Unreachable)?;
    if bytes.len() as u64 > BYTES_MAX {
        return Err(Failure::TooLarge);
    }
    Ok(bytes)
}

/// Whether `address` is one on the internet.
fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    !(address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_documentation()
        // "This network", multicast, the reserved and the broadcast.
        || a == 0
        || a >= 224
        // 100.64.0.0/10, a provider's own network.
        || (a == 100 && (64..128).contains(&b))
        // 192.0.0.0/24, 192.88.99.0/24 and 198.18.0.0/15, for protocols, old
        // relays and measuring.
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (b == 18 || b == 19)))
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    let segments = address.segments();
    let v4 = |high: u16, low: u16| {
        let [a, b] = high.to_be_bytes();
        let [c, d] = low.to_be_bytes();
        is_public_v4(Ipv4Addr::new(a, b, c, d))
    };
    if let Some(mapped) = address.to_ipv4_mapped() {
        return is_public_v4(mapped);
    }
    match segments {
        // 64:ff9b::/96 and 2002::/16 carry an IPv4 address.
        [0x64, 0xff9b, 0, 0, 0, 0, high, low] => v4(high, low),
        [0x2002, high, low, ..] => v4(high, low),
        // 2001::/23, for protocols, Teredo among them, and documentation.
        [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x3fff, 0..=0xfff, ..] => false,
        // Global unicast, 2000::/3, and nothing else.
        _ => segments[0] & 0xe000 == 0x2000,
    }
}

#[cfg(test)]
mod tests;
