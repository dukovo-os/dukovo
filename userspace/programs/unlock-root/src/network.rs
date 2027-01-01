// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking the key servers the disks are bound to (ADR 0983), as one more of
//! the places that answer ([`crate::people`]). netd(8) is on the locked
//! disk, so this gives one network card its address itself, as the disks'
//! header says: a fixed one, or a DHCP server's. It asks each server every
//! [`EVERY`], for as long as the disks stay locked, so that a computer that
//! starts before its key server, as after a power cut, opens once that one
//! runs. In the end the card has no address, and netd starts as always.
//!
//! Nothing here is trusted: a wrong answer, from a server or from anybody
//! on the network, opens nothing, and the server learns nothing of what the
//! computer makes of a right one.
//!
//! When it does not open: the log says why each server did not help, once
//! for each reason: `unlock-root: the key server at HOST: ...`. The boot
//! test `key-server` covers it.

use std::fs;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::ops::ControlFlow;
use std::os::fd::AsFd as _;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use key_server::Binding;
use key_server::Place;
use luks::Store;
use netproto::cidr::Cidr;
use netproto::dhcp::{self, Action, Client};
use netproto::dns;
use root_encryption::members::Member;
use root_encryption::tokens::{Network, Token};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use sysapi::cards;
use sysapi::poll::{PollFd, poll_until};
use zeroize::Zeroizing;

use crate::people::{Answer, Ear, Everywhere, Reply};

/// How often a server that gave nothing is asked again.
const EVERY: Duration = Duration::from_secs(5);

/// How long a key server, and a DNS server, has to answer. Each is shorter
/// than what the places have to end in once the disk is open.
const ASKED: Duration = Duration::from_secs(3);
const LOOKED_UP: Duration = Duration::from_secs(1);

/// How long a card with no link is waited for before it is looked at again.
const NO_LINK: Duration = Duration::from_millis(250);

/// Where the kernel shows the cards.
const CARDS: &str = "/kernel/class/net";

/// Whether to go on: no longer once the disk is open.
type Goes<T = ()> = ControlFlow<(), T>;

/// The servers to ask, and the network they are on.
pub struct Servers {
    /// What each disk is bound to, each once.
    bindings: Vec<(Binding, Place)>,
    network: Option<Network>,
}

impl Servers {
    /// Those that `members` are bound to, if any.
    #[must_use]
    pub fn of<S: Store>(members: &[Member<S>]) -> Option<Servers> {
        let mut bindings: Vec<(Binding, Place)> = Vec::new();
        for (_, token) in members.iter().flat_map(Member::tokens) {
            let Token::KeyServer(_, binding) = token else { continue };
            // The disks of a mirror have the same.
            if bindings.iter().any(|(other, _)| *other == *binding) {
                continue;
            }
            match Place::of(&binding.url) {
                Ok(place) => bindings.push((*binding, place)),
                Err(why) => println!("unlock-root: the key server {}: {why}", binding.url),
            }
        }
        let network = members.iter().find_map(|member| member.root.network.clone());
        (!bindings.is_empty()).then_some(Servers { bindings, network })
    }

    /// What a person is told who is asked as well.
    #[must_use]
    pub fn said(&self) -> String {
        let mut hosts: Vec<&str> = Vec::new();
        for (_, place) in &self.bindings {
            if !hosts.contains(&place.host.as_str()) {
                hosts.push(&place.host);
            }
        }
        match hosts[..] {
            [host] => format!("The key server at {host} is asked, too."),
            _ => format!("The key servers at {} are asked, too.", hosts.join(" and ")),
        }
    }
}

/// Adds the place that asks `servers`.
pub fn add(people: &mut Everywhere, servers: Servers) {
    let added = people.add("network", move |mut ear, answers| {
        // However it ends, there is nothing left to do.
        let _ = ask(servers, &mut ear, &answers);
    });
    if let Err(err) = added {
        println!("unlock-root: cannot ask the key server: {err}");
    }
}

/// Asks `servers` until each gave what it is there for, or the disk is open.
fn ask(mut servers: Servers, ear: &mut Ear, answers: &Sender<Answer>) -> Goes {
    let mut said = Said::default();
    let card = loop {
        match found(Path::new(CARDS), servers.network.as_ref().map(|network| &*network.card)) {
            Ok(card) => break card,
            Err(why) => said.once(why),
        }
        rest(ear, NO_LINK)?;
    };
    let mut line = match Line::new(card, servers.network.as_ref()) {
        Ok(line) => line,
        Err(why) => {
            println!("unlock-root: cannot ask the key server: {why}");
            return ControlFlow::Break(());
        }
    };
    while !servers.bindings.is_empty() {
        line.keep(ear, Instant::now() + EVERY, true)?;
        if !line.up {
            said.once(format!("no DHCP server answers on {}", line.card.name));
            continue;
        }
        let mut left = Vec::new();
        for (binding, place) in servers.bindings {
            match line.recover(ear, &binding, &place)? {
                Ok(key) => {
                    let place = format!("by the key server at {}", place.host);
                    // Nobody hears it if the disk is open by now.
                    let _ = answers.send(Answer { place, reply: Reply::Key(key) });
                }
                Err(why) => {
                    said.once(format!("the key server at {}: {why}", place.host));
                    left.push((binding, place));
                }
            }
        }
        servers.bindings = left;
        if !servers.bindings.is_empty() {
            line.keep(ear, Instant::now() + EVERY, false)?;
        }
    }
    ControlFlow::Continue(())
}

/// What the log was told already.
#[derive(Default)]
struct Said(Vec<String>);

impl Said {
    fn once(&mut self, what: String) {
        if !self.0.contains(&what) {
            println!("unlock-root: {what}");
            self.0.push(what);
        }
    }
}

/// Waits for `time`, or until the disk is open.
fn rest(ear: &mut Ear, time: Duration) -> Goes {
    let until = Instant::now() + time;
    while !ear.is_over() {
        if Instant::now() >= until {
            return ControlFlow::Continue(());
        }
        if poll_until(&mut [PollFd::new(ear.as_fd(), libc::POLLIN)], Some(until)).is_err() {
            break;
        }
    }
    ControlFlow::Break(())
}

/// A network card.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Card {
    name: String,
    index: u32,
    mac: [u8; 6],
}

/// The card among `cards` with a link whose address is `named`; with no such
/// card in the computer, as when it was replaced, any with a link.
///
/// # Errors
///
/// Why there is none, for the log.
fn found(cards: &Path, named: Option<&str>) -> Result<Card, String> {
    let names = fs::read_dir(cards).map_err(|err| format!("the network cards: {err}"))?;
    let mut all: Vec<(Card, bool)> = names
        .filter_map(|entry| {
            let (path, name) = (entry.as_ref().ok()?.path(), entry.ok()?.file_name());
            let read = |what: &str| fs::read_to_string(path.join(what)).ok();
            let mac = hardware_address(read("address")?.trim())?;
            let card = Card {
                name: name.into_string().ok()?,
                index: read("ifindex")?.trim().parse().ok()?,
                mac,
            };
            // The loopback's is all zeros.
            (mac != [0; 6]).then(|| (card, read("carrier").is_some_and(|on| on.trim() == "1")))
        })
        .collect();
    all.sort_by_key(|(card, _)| card.index);
    let named = named.and_then(hardware_address);
    if let Some((card, linked)) = all.iter().find(|(card, _)| Some(card.mac) == named) {
        return if *linked {
            Ok(card.clone())
        } else {
            Err(format!("the network card {}, for the key server, has no link", card.name))
        };
    }
    let linked = all.into_iter().find(|(_, linked)| *linked);
    linked.map(|(card, _)| card).ok_or_else(|| "no network card has a link".to_owned())
}

/// The bytes of `52:54:00:12:34:56`.
fn hardware_address(text: &str) -> Option<[u8; 6]> {
    let bytes: Option<Vec<u8>> =
        text.split(':').map(|byte| u8::from_str_radix(byte, 16).ok()).collect();
    bytes?.try_into().ok()
}

/// A card with its address while it has one, which goes with this.
struct Line {
    card: Card,
    /// The DHCP client and its socket, unless the address is a fixed one.
    dhcp: Option<(UdpSocket, Client)>,
    /// The DNS servers of the header, and those with the DHCP server's.
    fixed_dns: Vec<IpAddr>,
    dns: Vec<IpAddr>,
    /// Whether the card has an address.
    up: bool,
}

impl Line {
    /// Gives `card` the address `network` has for it, or a DHCP client.
    fn new(card: Card, network: Option<&Network>) -> Result<Line, String> {
        let fixed_dns = network.map_or_default(|network| network.dns.clone());
        let mut line = Line { card, dhcp: None, dns: fixed_dns.clone(), fixed_dns, up: false };
        if let Some((address, router)) = network.and_then(|network| network.address) {
            line.give(address, router)?;
        } else {
            let seed = sysapi::random::bytes().map_err(|err| format!("no random number: {err}"))?;
            let client = Client::new(line.card.mac, u64::from_le_bytes(seed), Instant::now());
            let socket = client_socket(&line.card.name);
            let socket = socket.map_err(|err| format!("no socket for DHCP: {err}"))?;
            line.dhcp = Some((socket, client));
        }
        Ok(line)
    }

    /// Gives the card `address`.
    fn give(&mut self, address: Cidr, router: Option<Ipv4Addr>) -> Result<(), String> {
        let given = cards::configure(self.card.index, &[(address.ip, address.prefix)], router);
        given.map_err(|status| {
            let err = sysapi::kernel::io_error(status);
            format!("{} takes no address: {err}", self.card.name)
        })?;
        println!("unlock-root: asking from {address} on {}", self.card.name);
        self.up = true;
        Ok(())
    }

    /// Keeps the address as the DHCP server has it until `until`, or only
    /// until there is one if `for_one`.
    fn keep(&mut self, ear: &mut Ear, until: Instant, for_one: bool) -> Goes {
        loop {
            let now = Instant::now();
            if ear.is_over() {
                return ControlFlow::Break(());
            }
            self.tend(now);
            if now >= until || (for_one && self.up) {
                return ControlFlow::Continue(());
            }
            let next = self.dhcp.as_ref().map_or(until, |(_, client)| client.next().min(until));
            let socket = self.dhcp.as_ref().map(|(socket, _)| socket.as_fd());
            let mut waits =
                [PollFd::new(ear.as_fd(), libc::POLLIN), PollFd::optional(socket, libc::POLLIN)];
            if poll_until(&mut waits, Some(next)).is_err() {
                return ControlFlow::Break(());
            }
        }
    }

    /// What the DHCP client has to do at `now`.
    fn tend(&mut self, now: Instant) {
        let Some((socket, client)) = &mut self.dhcp else { return };
        let mut actions = client.tick(now);
        let mut message = [0; dhcp::MESSAGE_MAX as usize];
        while let Ok(length) = socket.recv(&mut message) {
            actions.extend(client.receive(&message[..length], now));
        }
        for action in actions {
            match action {
                Action::Send { to, message } => {
                    let Some((socket, _)) = &self.dhcp else { return };
                    // It is sent again after a while if it got lost.
                    let _ = socket.send_to(&message, (to, 67));
                }
                Action::Bind(lease) => {
                    self.dns = lease.dns.iter().copied().map(IpAddr::V4).collect();
                    self.dns.extend(&self.fixed_dns);
                    if let Err(why) = self.give(lease.address, lease.router) {
                        println!("unlock-root: {why}");
                    }
                }
                Action::Unbind => self.take(),
            }
        }
    }

    /// Takes the card's address away again.
    fn take(&mut self) {
        if std::mem::take(&mut self.up) {
            // netd gives it others in place of it.
            let _ = cards::configure(self.card.index, &[], None);
        }
    }

    /// What `binding` holds, with the help of the server at `place`.
    fn recover(
        &self,
        ear: &mut Ear,
        binding: &Binding,
        place: &Place,
    ) -> Goes<Result<Zeroizing<Vec<u8>>, String>> {
        let addresses = match self.look_up(ear, &place.host)? {
            Ok(addresses) => addresses,
            Err(why) => return ControlFlow::Continue(Err(why)),
        };
        let mut why = String::new();
        for address in addresses {
            if ear.is_over() {
                return ControlFlow::Break(());
            }
            match binding.recover(|request| place.ask(address, request, ASKED)) {
                Ok(key) => return ControlFlow::Continue(Ok(key)),
                Err(err) => why = err.to_string(),
            }
        }
        ControlFlow::Continue(Err(why))
    }

    /// The addresses of `host`, which may be one itself: at least one.
    fn look_up(&self, ear: &mut Ear, host: &str) -> Goes<Result<Vec<IpAddr>, String>> {
        if let Ok(address) = host.parse() {
            return ControlFlow::Continue(Ok(vec![address]));
        }
        let mut addresses = Vec::new();
        for server in &self.dns {
            for kind in [dns::A, dns::AAAA] {
                if ear.is_over() {
                    return ControlFlow::Break(());
                }
                addresses.extend(addresses_of(*server, 53, host, kind).unwrap_or_default());
            }
            if !addresses.is_empty() {
                return ControlFlow::Continue(Ok(addresses));
            }
        }
        ControlFlow::Continue(Err("no DNS server knows its name".into()))
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.take();
    }
}

/// The socket of a DHCP client on the card `name`, as netd's.
fn client_socket(name: &str) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    sysapi::net::bind_to_device(&socket, name)?;
    socket.set_broadcast(true)?;
    socket.bind(&SockAddr::from(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 68))))?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}

/// The addresses of the type `kind` that the DNS server at `server` has for
/// `host`; none if it answers nothing.
fn addresses_of(server: IpAddr, port: u16, host: &str, kind: u16) -> Option<Vec<IpAddr>> {
    let until = Instant::now() + LOOKED_UP;
    let from: IpAddr = match server {
        IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        IpAddr::V6(_) => std::net::Ipv6Addr::UNSPECIFIED.into(),
    };
    // A socket of its own for each, on a port that nobody can guess.
    let socket = UdpSocket::bind((from, 0)).ok()?;
    socket.connect((server, port)).ok()?;
    let id = u16::from_le_bytes(sysapi::random::bytes().ok()?);
    let query = dns::query(host, kind, id, 1232)?;
    let asked = dns::question(&query)?;
    socket.send(&query).ok()?;
    let mut answer = [0; 1232];
    loop {
        let left = until.checked_duration_since(Instant::now()).filter(|left| !left.is_zero())?;
        socket.set_read_timeout(Some(left)).ok()?;
        let length = socket.recv(&mut answer).ok()?;
        let answer = &answer[..length];
        if dns::header(answer).is_some_and(|header| header.id == id) && dns::answers(answer, &asked)
        {
            return Some(listed(answer, kind));
        }
    }
}

/// The addresses of the type `kind` in `answer`, whoever's they are: a
/// server that looks a name up follows its other names itself.
fn listed(answer: &[u8], kind: u16) -> Vec<IpAddr> {
    let records = dns::records(answer).unwrap_or_default().into_iter();
    records
        .filter(|record| record.section == 0 && record.rtype == kind)
        .filter_map(|record| {
            let data = answer.get(record.data.0..record.data.1)?;
            match kind {
                dns::A => <[u8; 4]>::try_from(data).ok().map(IpAddr::from),
                _ => <[u8; 16]>::try_from(data).ok().map(IpAddr::from),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
