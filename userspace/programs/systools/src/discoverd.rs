// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! discoverd(8): what is on the networks this machine is on, and this
//! machine's name on them (ADR 0338).
//!
//! It speaks multicast DNS (RFC 6762) and DNS-SD (RFC 6763) on each card,
//! with mdns-sd: it answers for `NAME.local`, this machine's name, with
//! the addresses of the card each question came on, as Avahi does, and
//! offers `NAME._workstation._tcp.local.`, so that a browser of the
//! network lists it. It finds `.local` names for resolved(8), and the
//! services the network's machines offer, and with WS-Discovery's Probe
//! (on 239.255.255.250, port 3702) the Windows machines, printers and
//! scanners that answer it, for discover(1). For this machine's file
//! sharing it offers what its servers ask it to.
//!
//! Its socket, `/system/live/discoverd/socket`, which a bundle reaches
//! only with the network.local permission (ADR 0337), takes one request
//! a connection, a line:
//!
//! - `resolve NAME`: a line for each address of `NAME.local`, IPv4 first;
//!   none if no machine answers within the time the request may take. One
//!   that gave IPv6 addresses alone has a moment more for an IPv4 one;
//! - `browse SECONDS [TYPE...]`: for that long, a line for each service
//!   found, of the types named or of every type the network's machines
//!   say they offer: `service`, its name, type, host, port, addresses
//!   and TXT record, by tabs; and one for each WS-Discovery answer:
//!   `device`, its endpoint, types, addresses, and where it describes
//!   itself, and its name if it is a computer that gave one;
//! - `watch [TYPE...]`: the same lines as they are found or change, and
//!   `gone` lines for what leaves, until the client ends the connection;
//! - `offer TYPE PORT`, from root: offers that service while the
//!   connection is open.
//!
//! Each connection has a thread of its own, CLIENTS_MAX at once for each
//! user; the daemon's own thread answers the network. `discover -r` shows what it
//! finds, the network-discovery boot test covers it, and its log is
//! `service discoverd log`.

mod browse;
mod devices;
mod offer;

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::os::fd::AsFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use mdns_sd::{HostnameResolutionEvent, IfKind, ScopedIp, ServiceDaemon};
use sysapi::deadline::Deadline;
use sysapi::poll::{self, PollFd};
use sysapi::{net, signal};

use crate::args::Args;
use crate::util::{self, Fail, fail};
use browse::{Hub, Subscription, There};
use devices::{Names, Prober};
use offer::Offered;

/// discoverd's folder, which a bundle with network.local sees.
pub const FOLDER: &str = "/system/live/discoverd";

/// Where it answers.
pub const SOCKET: &str = sysapi::discovery::SOCKET;

/// The service every machine running discoverd offers, as Avahi's
/// `publish-workstation` does: it says the machine is there.
const WORKSTATION: &str = "_workstation._tcp.local.";

/// The longest a browse may take, and a resolve.
const BROWSE_MAX: Duration = Duration::from_secs(30);
const RESOLVE_MAX: Duration = Duration::from_secs(5);

/// How long a machine that gave IPv6 addresses alone is waited for to give an
/// IPv4 one. What is known of a machine runs out record by record, and a
/// question goes out up to 120 ms after somebody asks. A machine that is
/// known by one address seems gone to whoever cannot reach that one.
const IPV4_WAIT: Duration = Duration::from_millis(500);

/// The most connections of one user it answers at once, so that nobody
/// keeps the others, or the servers that have it offer them, from it.
const CLIENTS_MAX: usize = 32;

/// How long a client may leave what it is told unread before it is ended.
const WRITE_WAIT: Duration = Duration::from_secs(5);

/// The longest request line.
const LINE_MAX: usize = 1024;

/// Runs discoverd.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    if let Some(arg) = args.next()? {
        return Err(args.unknown(&arg));
    }
    let daemon = ServiceDaemon::new().map_err(|e| fail(format!("mDNS: {e}")))?;
    // Not on lo: it carries no other machine's questions, and its
    // addresses would be offered as this machine's.
    daemon
        .disable_interface(vec![IfKind::LoopbackV4, IfKind::LoopbackV6])
        .map_err(|e| fail(format!("mDNS: {e}")))?;
    // A client that ends while it is written to must not end discoverd.
    signal::ignore(libc::SIGPIPE).map_err(|e| util::failed(&"its signals", e))?;
    let name = label(&util::hostname());
    // Never withdrawn: it is offered for as long as discoverd runs.
    let _withdraw = offer::announce(&daemon, &name, WORKSTATION.trim_end_matches(".local."), 9)
        .map_err(fail)?;
    let listener = listen().map_err(|e| util::failed(&SOCKET, e))?;
    let clients = Arc::new(Clients::default());
    let discoverd = Arc::new(Discoverd {
        hub: Hub::new(daemon.clone()),
        daemon,
        names: Arc::default(),
        offered: Offered::default(),
        name,
    });
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let Ok(user) = net::peer_user(&stream) else { continue };
        let Some(client) = Clients::admit(&clients, user) else { continue };
        let discoverd = Arc::clone(&discoverd);
        // Without a thread the connection ends.
        let _ = thread::Builder::new().name("client".into()).spawn(move || {
            // A client that ended or does not read is no failure of
            // discoverd's.
            let _ = discoverd.serve(&stream, client.0);
        });
    }
    Ok(0)
}

/// How many connections each user has.
#[derive(Default)]
struct Clients(Mutex<HashMap<u32, usize>>);

/// One of a user's connections, which ends when it is dropped.
struct Client(u32, Arc<Clients>);

impl Clients {
    fn lock(&self) -> MutexGuard<'_, HashMap<u32, usize>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One more connection of `user`, unless they have CLIENTS_MAX.
    fn admit(this: &Arc<Clients>, user: u32) -> Option<Client> {
        let mut clients = this.lock();
        let count = clients.entry(user).or_default();
        if *count >= CLIENTS_MAX {
            return None;
        }
        *count += 1;
        Some(Client(user, Arc::clone(this)))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let mut clients = self.1.lock();
        if let Entry::Occupied(mut count) = clients.entry(self.0) {
            *count.get_mut() -= 1;
            if *count.get() == 0 {
                count.remove();
            }
        }
    }
}

/// What the clients' threads share.
struct Discoverd {
    daemon: ServiceDaemon,
    hub: Hub,
    names: Arc<Names>,
    offered: Offered,
    /// This machine's name, as a DNS label.
    name: String,
}

/// The socket, made anew, which anyone may connect to.
fn listen() -> io::Result<UnixListener> {
    fs::create_dir_all(FOLDER)?;
    match fs::remove_file(SOCKET) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(SOCKET)?;
    fs::set_permissions(SOCKET, fs::Permissions::from_mode(0o666))?;
    Ok(listener)
}

/// `hostname` as a DNS label for `.local`: its first label, letters,
/// digits and hyphens, at most 63 of them, or `dukovo` if none are left.
fn label(hostname: &str) -> String {
    let first = hostname.split('.').next().unwrap_or_default();
    let label: String = first
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .take(63)
        .collect();
    let label = label.trim_matches('-');
    if label.is_empty() { "dukovo".into() } else { label.into() }
}

/// How long a client has to send its request.
const REQUEST_WAIT: Duration = Duration::from_secs(5);

/// Calls `each` with each line `stream` sends, without its end, until it
/// ends, `each` says to stop, or `wait` passes (TimedOut), by poll: Radix's
/// Unix sockets take no SO_RCVTIMEO. A line is LINE_MAX bytes at most, or
/// cut there; with `cap`, so is all of what is read.
fn lines(
    stream: &UnixStream,
    wait: Duration,
    cap: Option<usize>,
    mut each: impl FnMut(&str) -> bool,
) -> io::Result<()> {
    let until = Instant::now() + wait;
    let mut wanted = [PollFd::new(stream.as_fd(), libc::POLLIN)];
    let mut line: Vec<u8> = Vec::new();
    let mut read = 0;
    let mut buffer = [0u8; 4096];
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if let Err(e) = poll::poll(&mut wanted, Some(left.max(Duration::from_millis(1)))) {
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if wanted[0].revents() == 0 {
            continue;
        }
        let n = match (&*stream).read(&mut buffer) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if n == 0 {
            break;
        }
        for &byte in &buffer[..n] {
            if byte != b'\n' {
                if line.len() < LINE_MAX {
                    line.push(byte);
                }
                continue;
            }
            if !each(String::from_utf8_lossy(&line).trim_end_matches('\r')) {
                return Ok(());
            }
            line.clear();
        }
        read += n;
        if cap.is_some_and(|cap| read > cap) {
            break;
        }
    }
    if !line.is_empty() {
        each(String::from_utf8_lossy(&line).trim_end_matches('\r'));
    }
    Ok(())
}

impl Discoverd {
    /// Answers `user`'s request on `stream`.
    fn serve(&self, stream: &UnixStream, user: u32) -> io::Result<()> {
        let mut line = String::new();
        lines(stream, REQUEST_WAIT, Some(LINE_MAX), |first| {
            line = first.to_string();
            false
        })?;
        let mut words = line.split_whitespace();
        let request = words.next();
        if request == Some("offer") {
            let words: Vec<&str> = words.collect();
            return offer::hold(&self.offered, user, &words, stream, |kind, port| {
                offer::announce(&self.daemon, &self.name, kind, port)
            });
        }
        let mut out = io::BufWriter::new(Deadline::each(stream, WRITE_WAIT)?);
        match request {
            Some("resolve") => {
                let Some(name) = words.next() else {
                    writeln!(out, "error: resolve NAME")?;
                    return out.flush();
                };
                let me = format!("{}.local.", self.name);
                for address in resolve_here(&self.daemon, &me, name, RESOLVE_MAX) {
                    writeln!(out, "{address}")?;
                }
            }
            Some("browse") => {
                let seconds = words.next().and_then(|w| w.parse::<f64>().ok()).unwrap_or(3.0);
                let wait =
                    Duration::try_from_secs_f64(seconds).unwrap_or(BROWSE_MAX).min(BROWSE_MAX);
                let types: Vec<String> = words.map(service_type).collect();
                browse::browse(Instant::now() + wait, self.looking(&types), &mut out)?;
            }
            Some("watch") => {
                let types: Vec<String> = words.map(service_type).collect();
                // The client says nothing more: what can be read from it
                // is its end.
                let stays = || Ok(!poll::wait_readable(stream, browse::TICK)?);
                browse::watch(self.looking(&types), stays, &mut out)?;
            }
            _ => writeln!(
                out,
                "error: resolve NAME, browse SECONDS [TYPE...], watch [TYPE...] or \
                 offer TYPE PORT"
            )?,
        }
        out.flush()
    }

    /// What is there each time it is called: the services of `types`, or
    /// of every type, and the devices that answer WS-Discovery.
    fn looking(&self, types: &[String]) -> impl FnMut() -> There {
        let mut services = Subscription::new(&self.hub, types);
        // Without a socket to probe with, there are services alone.
        let mut prober = Prober::new().ok();
        move || {
            let mut there = services.there();
            if let Some(prober) = &mut prober {
                there.extend(prober.there(&self.names));
            }
            there
        }
    }
}

/// `name` as a DNS-SD type with its domain: `_http._tcp` is
/// `_http._tcp.local.`.
fn service_type(name: &str) -> String {
    let name = name.trim_end_matches('.');
    let local = name
        .get(name.len().saturating_sub(6)..)
        .is_some_and(|end| end.eq_ignore_ascii_case(".local"));
    if local { format!("{name}.") } else { format!("{name}.local.") }
}

/// The addresses of `name` (`printer.local`, its dot or not), IPv4 first:
/// this machine's own if it is this machine's name, as its own questions
/// do not come back to it, or those the machine of that name answers
/// with within `wait`. An IPv6 link-local address is left out: without
/// its interface, which a DNS answer cannot carry, it reaches nothing.
fn resolve_here(daemon: &ServiceDaemon, me: &str, name: &str, wait: Duration) -> Vec<IpAddr> {
    let name = format!("{}.", name.trim_end_matches('.').to_ascii_lowercase());
    if !name.ends_with(".local.") || name.len() > 255 {
        return Vec::new();
    }
    if name == me {
        let own = if_addrs::get_if_addrs().unwrap_or_default();
        let own = own.iter().filter(|interface| !interface.is_loopback());
        let own: BTreeSet<IpAddr> = own.map(if_addrs::Interface::ip).collect();
        return own.into_iter().filter(|address| !link_local(address)).collect();
    }
    let Ok(events) = daemon.resolve_hostname(&name, Some(millis(wait))) else { return Vec::new() };
    let found = gathered(wait, |left| match events.recv_timeout(left) {
        Ok(HostnameResolutionEvent::AddressesFound(_, addresses)) => {
            Some(addresses.iter().map(ScopedIp::to_ip_addr).collect())
        }
        Ok(HostnameResolutionEvent::SearchTimeout(_)) | Err(_) => None,
        Ok(_) => Some(Vec::new()),
    });
    let _ = daemon.stop_resolve_hostname(&name);
    found
}

/// The addresses that `next` gives within `wait`, IPv4 first and without
/// link-local ones: all that are there with the first of IPv4, or
/// [`IPV4_WAIT`] after the first of IPv6. `next` waits at most as long as it
/// is told, and gives none at the end.
fn gathered(wait: Duration, mut next: impl FnMut(Duration) -> Option<Vec<IpAddr>>) -> Vec<IpAddr> {
    let mut until = Instant::now() + wait;
    // IPv4 addresses are lower than IPv6 ones.
    let mut found: BTreeSet<IpAddr> = BTreeSet::new();
    while !found.first().is_some_and(IpAddr::is_ipv4)
        && let Some(left) = until.checked_duration_since(Instant::now())
        && let Some(addresses) = next(left)
    {
        let was_empty = found.is_empty();
        found.extend(addresses.iter().filter(|address| !link_local(address)));
        if was_empty && !found.is_empty() {
            until = until.min(Instant::now() + IPV4_WAIT);
        }
    }
    found.into_iter().collect()
}

/// Whether `address` is an IPv6 link-local one.
fn link_local(address: &IpAddr) -> bool {
    matches!(address, IpAddr::V6(v6) if v6.segments()[0] & 0xffc0 == 0xfe80)
}

/// `wait` in milliseconds, as mdns-sd takes it.
fn millis(wait: Duration) -> u64 {
    u64::try_from(wait.as_millis()).unwrap_or(u64::MAX)
}

/// The addresses discoverd finds for `name`, a `.local` name, within
/// `wait`: none if it finds none; an error if it is not running.
pub fn resolve(name: &str, wait: Duration) -> io::Result<Vec<IpAddr>> {
    let stream = UnixStream::connect(SOCKET)?;
    // No name is so long (a DNS name has 255 bytes at most).
    if name.len() > 255 || name.contains(['\n', '\r']) {
        return Ok(Vec::new());
    }
    let request = format!("resolve {name}\n");
    (&stream).write_all(request.as_bytes())?;
    let mut addresses = Vec::new();
    lines(&stream, wait + Duration::from_millis(500), None, |line| {
        if let Ok(address) = line.trim().parse() {
            addresses.push(address);
        }
        true
    })?;
    Ok(addresses)
}

/// Asks discoverd to browse for `wait`, for `types` or all of them, and
/// calls `each` with each line it gives.
pub fn browse_lines(
    wait: Duration,
    types: &[String],
    mut each: impl FnMut(&str),
) -> io::Result<()> {
    let stream = UnixStream::connect(SOCKET)?;
    let request = format!("browse {} {}\n", wait.as_secs_f64(), types.join(" "));
    (&stream).write_all(request.as_bytes())?;
    lines(&stream, wait + Duration::from_secs(5), None, |line| {
        each(line);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_come_until_the_end_a_stop_or_the_time() {
        let (mut a, b) = UnixStream::pair().unwrap();
        a.write_all(b"one\r\ntwo\nthree").unwrap();
        drop(a);
        let mut got = Vec::new();
        lines(&b, Duration::from_secs(5), None, |line| {
            got.push(line.to_string());
            true
        })
        .unwrap();
        assert_eq!(got, ["one", "two", "three"]);
        let (mut a, b) = UnixStream::pair().unwrap();
        a.write_all(b"first\nsecond\n").unwrap();
        let mut first = String::new();
        lines(&b, Duration::from_secs(5), Some(LINE_MAX), |line| {
            first = line.to_string();
            false
        })
        .unwrap();
        assert_eq!(first, "first");
        // A client that sends nothing, and keeps its end open.
        let (_a, b) = UnixStream::pair().unwrap();
        let quiet = lines(&b, Duration::from_millis(50), None, |_| true).unwrap_err();
        assert_eq!(quiet.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn a_hostname_is_a_label_of_its_own() {
        assert_eq!(label("Alice-Laptop.example.com"), "alice-laptop");
        assert_eq!(label("my_box"), "my-box");
        assert_eq!(label("..."), "dukovo");
        assert_eq!(label(&"x".repeat(80)).len(), 63);
    }

    #[test]
    fn types_are_given_their_domain() {
        assert_eq!(service_type("_http._tcp"), "_http._tcp.local.");
        assert_eq!(service_type("_ipp._tcp.local."), "_ipp._tcp.local.");
    }

    #[test]
    fn a_user_with_many_connections_takes_none_from_another() {
        let clients = Arc::new(Clients::default());
        let mut held: Vec<Client> =
            (0..CLIENTS_MAX).map(|_| Clients::admit(&clients, 1000).unwrap()).collect();
        assert!(Clients::admit(&clients, 1000).is_none());
        assert!(Clients::admit(&clients, 0).is_some());
        held.pop();
        assert!(Clients::admit(&clients, 1000).is_some());
        drop(held);
        assert!(clients.lock().is_empty());
    }

    #[test]
    fn an_ipv4_address_is_waited_for_after_ipv6_ones() {
        let address = |text: &str| text.parse::<IpAddr>().unwrap();
        let (v4, v6) = (address("10.0.2.16"), address("2001:db8::1"));
        let gathered = |answers: &[&[IpAddr]], wait: Duration| {
            let mut answers = answers.iter();
            gathered(wait, |left| {
                assert!(left <= wait);
                answers.next().map(|answer| answer.to_vec())
            })
        };
        let long = Duration::from_secs(60);
        assert_eq!(gathered(&[&[], &[v6], &[], &[v6, v4]], long), [v4, v6]);
        // A link-local address is no answer.
        assert_eq!(gathered(&[&[address("fe80::1")], &[v4], &[v6]], long), [v4]);
        assert_eq!(gathered(&[&[v6]], long), [v6]);
        assert!(gathered(&[], long).is_empty());
    }

    #[test]
    fn a_machine_of_ipv6_alone_is_not_waited_for_long() {
        let v6: IpAddr = "2001:db8::1".parse().unwrap();
        let began = Instant::now();
        let mut answers = 0;
        let found = gathered(Duration::from_secs(60), |left| {
            answers += 1;
            if answers > 1 {
                assert!(left <= IPV4_WAIT);
                thread::sleep(left);
            }
            Some(vec![v6])
        });
        assert_eq!(found, [v6]);
        assert!(began.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn link_local_addresses_are_told_apart() {
        assert!(link_local(&"fe80::1".parse().unwrap()));
        assert!(!link_local(&"2001:db8::1".parse().unwrap()));
        assert!(!link_local(&"10.0.0.1".parse().unwrap()));
    }
}
