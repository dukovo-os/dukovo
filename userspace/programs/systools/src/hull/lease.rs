// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The DHCP client the keeper runs for a container's place on a macvlan
//! network whose addresses a DHCP server gives (`--ipam-driver dhcp`).
//!
//! The state machine is netd's [`Client`](crate::dhcp::Client); this module
//! gives it the place's socket and the keeper's clock and turns what it
//! decides into [`Change`]s of the place's address, which the keeper makes
//! with `set_place_address`. Its I/O is the [`Wire`]'s, so that the tests
//! drive it with a fake socket and clock, and [`Resolv`]'s. The keeper's
//! log (`hull keeper: eth1: ...`) says what the kernel refused of a lease;
//! a lease that never comes fails the container's start.
//!
//! The lease's DNS servers go to the container's resolv.conf ([`Resolv`]),
//! which [`resolv_with`] edits: the lines it added before are taken out and
//! the servers now leased go in, so that a lease that ends leaves no server
//! that is not there.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::net::Ipv4Addr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::places::Link;
use crate::dhcp::{Action, Client};

/// How long a start waits for the first lease of each network.
pub const FIRST_LEASE: Duration = Duration::from_secs(10);

/// The socket of one place: DHCP messages to port 67 of a server or the
/// broadcast address, and the messages that came to port 68.
pub trait Wire {
    /// Sends `message` to port 67 of `to`, or says why it could not. The
    /// client sends again when no answer comes; a start that gets no lease
    /// says why the last message that failed did.
    fn send(&mut self, to: Ipv4Addr, message: &[u8]) -> Result<(), String>;

    /// The next message that came, if one waits.
    fn receive(&mut self) -> Option<Vec<u8>>;
}

/// A change of a place's address that the keeper makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// The place has this address and prefix length, and this router.
    Bind { address: Ipv4Addr, prefix: u8, router: Option<Ipv4Addr> },
    /// The place has no address: its lease ended or was refused.
    Unbind,
}

/// One place's DHCP client with its socket.
#[derive(Debug)]
pub struct Lessee<W> {
    /// The place's link number, which `set_place_address` names it by.
    pub index: u32,
    /// Its link's name: `eth1`.
    pub interface: String,
    /// The segment it is on.
    pub segment: String,
    client: Client,
    wire: W,
    servers: Vec<Ipv4Addr>,
    /// How many messages it sent and how many came to it, and why the last
    /// one that could not be sent was not: what a start that gets no lease
    /// says of the place.
    sent: u32,
    came: u32,
    unsent: Option<String>,
}

impl<W: Wire> Lessee<W> {
    /// A client for the place `link`, by its MAC address, which asks at
    /// once and names the container `host_name`; `seed` makes its numbers.
    pub fn new(link: &Link, wire: W, host_name: &str, seed: u64, now: Instant) -> Lessee<W> {
        Lessee {
            index: link.index,
            interface: link.name.clone(),
            segment: link.segment.clone(),
            client: Client::new(link.mac, seed, now).with_host_name(host_name),
            wire,
            servers: Vec::new(),
            sent: 0,
            came: 0,
            unsent: None,
        }
    }

    /// The socket.
    pub fn wire(&self) -> &W {
        &self.wire
    }

    /// Whether the place has an address from a lease.
    pub fn bound(&self) -> bool {
        self.client.lease().is_some()
    }

    /// The DNS servers of the lease, none without one.
    pub fn servers(&self) -> &[Ipv4Addr] {
        &self.servers
    }

    /// What became of its messages, for a place that has no lease: none
    /// sent and why, none answered, or answers that gave no lease.
    pub fn heard(&self) -> String {
        let unsent = self.unsent.as_deref();
        match (self.sent, self.came) {
            (0, _) => format!("no request could be sent: {}", unsent.unwrap_or("none was made")),
            (sent, 0) => {
                let mut said = format!("{sent} {} sent, no answer came", plural(sent, "request"));
                if let Some(why) = unsent {
                    said.push_str(&format!("; one could not be sent: {why}"));
                }
                said
            }
            (sent, came) => format!(
                "{sent} {} sent, {came} {} came, none with a lease for it",
                plural(sent, "request"),
                plural(came, "answer")
            ),
        }
    }

    /// When [`Lessee::poll`] next has something to do without a message.
    pub fn next(&self) -> Instant {
        self.client.next()
    }

    /// Takes the messages that came and what is due at `now`: renewing at
    /// T1, rebinding at T2, and starting again when the lease ended.
    pub fn poll(&mut self, now: Instant) -> Vec<Change> {
        let mut changes = Vec::new();
        while let Some(bytes) = self.wire.receive() {
            self.came = self.came.saturating_add(1);
            let actions = self.client.receive(&bytes, now);
            self.apply(actions, &mut changes);
        }
        let actions = self.client.tick(now);
        self.apply(actions, &mut changes);
        changes
    }

    /// Gives the lease back to its server, as a container that stops does.
    pub fn release(&mut self, now: Instant) -> Vec<Change> {
        let mut changes = Vec::new();
        let actions = self.client.release(now);
        self.apply(actions, &mut changes);
        changes
    }

    fn apply(&mut self, actions: Vec<Action>, changes: &mut Vec<Change>) {
        for action in actions {
            match action {
                Action::Send { to, message } => match self.wire.send(to, &message) {
                    Ok(()) => self.sent = self.sent.saturating_add(1),
                    Err(why) => self.unsent = Some(why),
                },
                Action::Bind(lease) => {
                    self.servers.clone_from(&lease.dns);
                    changes.push(Change::Bind {
                        address: lease.address.ip,
                        prefix: lease.address.prefix,
                        router: lease.router,
                    });
                }
                Action::Unbind => {
                    self.servers.clear();
                    changes.push(Change::Unbind);
                }
            }
        }
    }
}

/// Polls `lessees` until each has a lease, or [`FIRST_LEASE`] has gone by
/// since the first look. `apply` makes each change of a lessee, by its
/// number in `lessees`; `pause` waits a little for a message.
///
/// # Errors
///
/// What `apply` says, and "no DHCP lease for eth1 on SEGMENT within 10 s"
/// for the first place that has none, with what became of its messages
/// ([`Lessee::heard`]).
pub fn first_leases<W: Wire>(
    lessees: &mut [Lessee<W>],
    clock: &mut dyn FnMut() -> Instant,
    pause: &mut dyn FnMut(),
    apply: &mut dyn FnMut(usize, &Change) -> Result<(), String>,
) -> Result<(), String> {
    let began = clock();
    loop {
        let now = clock();
        for (number, lessee) in lessees.iter_mut().enumerate() {
            for change in lessee.poll(now) {
                apply(number, &change)?;
            }
        }
        let Some(waiting) = lessees.iter().find(|lessee| !lessee.bound()) else { return Ok(()) };
        if now.saturating_duration_since(began) >= FIRST_LEASE {
            return Err(format!(
                "no DHCP lease for {} on {} within {} s: {}",
                waiting.interface,
                waiting.segment,
                FIRST_LEASE.as_secs(),
                waiting.heard()
            ));
        }
        pause();
    }
}

/// `noun`, with an s for any `count` but one.
fn plural(count: u32, noun: &str) -> String {
    if count == 1 { noun.to_owned() } else { format!("{noun}s") }
}

/// The most of a resolv.conf that is read: the container's programs may
/// have made theirs as long as they like.
const RESOLV_MAX: u64 = 64 << 10;

/// The file a container reads as `/etc/resolv.conf`, which its leases' DNS
/// servers go in, held open since before its program ran: what a program
/// puts at the file's name later is never opened.
#[derive(Debug)]
pub struct Resolv {
    path: PathBuf,
    file: io::Result<File>,
}

impl Resolv {
    /// Opens the file at `path`. One that cannot be opened is an error
    /// only once it is to be written.
    #[must_use]
    pub fn open(path: &Path) -> Resolv {
        let opened = || {
            // Without a wait for the other end of a pipe, and without
            // taking a terminal as this process's own.
            let flags = libc::O_NONBLOCK | libc::O_NOCTTY;
            let file = File::options().read(true).write(true).custom_flags(flags).open(path)?;
            if file.metadata()?.is_file() {
                Ok(file)
            } else {
                Err(io::Error::other("not a regular file"))
            }
        };
        Resolv { path: path.to_path_buf(), file: opened() }
    }

    /// Puts the servers `new` in the file in place of `old`
    /// ([`resolv_with`]).
    ///
    /// # Errors
    ///
    /// Why the file could not be opened, read or written, with its path.
    pub fn replace(&mut self, old: &[Ipv4Addr], new: &[Ipv4Addr]) -> Result<(), String> {
        let failed = |why: &dyn fmt::Display| format!("{}: {why}", self.path.display());
        let file = self.file.as_mut().map_err(|error| failed(error))?;
        let mut written = || {
            let mut text = String::new();
            file.rewind()?;
            if file.take(RESOLV_MAX + 1).read_to_string(&mut text)? as u64 > RESOLV_MAX {
                return Err(io::Error::other(format!("longer than {RESOLV_MAX} bytes")));
            }
            file.rewind()?;
            file.set_len(0)?;
            file.write_all(resolv_with(&text, old, new).as_bytes())
        };
        written().map_err(|error| failed(&error))
    }
}

/// The text of a resolv.conf with the `nameserver` lines of `old` taken
/// out and those of `new` put at its end, one for each server.
#[must_use]
pub fn resolv_with(text: &str, old: &[Ipv4Addr], new: &[Ipv4Addr]) -> String {
    let mut kept: Vec<&str> = text
        .lines()
        .filter(|line| {
            let mut words = line.split_whitespace();
            let leased = words.next() == Some("nameserver")
                && words
                    .next()
                    .and_then(|word| word.parse::<Ipv4Addr>().ok())
                    .is_some_and(|ip| old.contains(&ip));
            !leased
        })
        .collect();
    let lines: Vec<String> = new
        .iter()
        .filter(|ip| {
            !kept.iter().any(|line| line.split_whitespace().eq(["nameserver", &ip.to_string()]))
        })
        .map(|ip| format!("nameserver {ip}"))
        .collect();
    kept.extend(lines.iter().map(String::as_str));
    let mut out = kept.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;

    use smoltcp::wire::{DhcpMessageType, DhcpPacket, DhcpRepr};

    use super::*;

    const MAC: [u8; 6] = [2, 0, 0, 0, 0, 9];
    const SERVER: Ipv4Addr = Ipv4Addr::new(192, 168, 77, 1);
    const LEASED: Ipv4Addr = Ipv4Addr::new(192, 168, 77, 60);
    const DNS: Ipv4Addr = Ipv4Addr::new(192, 168, 77, 53);

    /// A message and where it went.
    type Sent = (Ipv4Addr, Vec<u8>);

    /// What the lessee sent and what is to come, shared with the test,
    /// and why a send fails, if it does.
    #[derive(Clone, Default)]
    struct Fake {
        sent: Rc<RefCell<Vec<Sent>>>,
        coming: Rc<RefCell<VecDeque<Vec<u8>>>>,
        refused: Rc<RefCell<Option<String>>>,
    }

    impl Wire for Fake {
        fn send(&mut self, to: Ipv4Addr, message: &[u8]) -> Result<(), String> {
            if let Some(why) = self.refused.borrow().clone() {
                return Err(why);
            }
            self.sent.borrow_mut().push((to, message.to_vec()));
            Ok(())
        }

        fn receive(&mut self) -> Option<Vec<u8>> {
            self.coming.borrow_mut().pop_front()
        }
    }

    impl Fake {
        /// The last message sent, read.
        fn last(&self) -> (Ipv4Addr, DhcpMessageType, u32) {
            let sent = self.sent.borrow();
            let (to, bytes) = sent.last().unwrap();
            let packet = DhcpPacket::new_checked(&bytes[..]).unwrap();
            let repr = DhcpRepr::parse(&packet).unwrap();
            (*to, repr.message_type, repr.transaction_id)
        }

        /// Has the server answer the last message with `kind`, for a
        /// lease of `seconds`.
        fn answer(&self, kind: DhcpMessageType, seconds: u32) {
            let id = self.last().2;
            let repr = DhcpRepr {
                message_type: kind,
                transaction_id: id,
                secs: 0,
                client_hardware_address: smoltcp::wire::EthernetAddress(MAC),
                client_ip: Ipv4Addr::UNSPECIFIED,
                your_ip: LEASED,
                server_ip: SERVER,
                router: Some(SERVER),
                subnet_mask: Some(Ipv4Addr::new(255, 255, 255, 0)),
                relay_agent_ip: Ipv4Addr::UNSPECIFIED,
                broadcast: false,
                requested_ip: None,
                client_identifier: None,
                server_identifier: Some(SERVER),
                parameter_request_list: None,
                dns_servers: Some([DNS].into_iter().collect()),
                max_size: None,
                lease_duration: Some(seconds),
                renew_duration: None,
                rebind_duration: None,
                additional_options: &[],
            };
            let mut bytes = vec![0; repr.buffer_len()];
            repr.emit(&mut DhcpPacket::new_unchecked(&mut bytes[..])).unwrap();
            self.coming.borrow_mut().push_back(bytes);
        }
    }

    fn lessee(fake: &Fake, now: Instant) -> Lessee<Fake> {
        let link = Link {
            index: 2,
            name: "eth0".into(),
            segment: "wan".into(),
            mac: MAC,
            ..Link::default()
        };
        Lessee::new(&link, fake.clone(), "web", 7, now)
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    const BOUND: Change = Change::Bind { address: LEASED, prefix: 24, router: Some(SERVER) };

    /// A lessee with a lease of an hour at `start`.
    fn leased(start: Instant) -> (Lessee<Fake>, Fake) {
        let fake = Fake::default();
        let mut lessee = lessee(&fake, start);
        assert_eq!(lessee.poll(start), []);
        assert_eq!(fake.last().1, DhcpMessageType::Discover);
        fake.answer(DhcpMessageType::Offer, 3600);
        assert_eq!(lessee.poll(start), []);
        assert_eq!(fake.last().1, DhcpMessageType::Request);
        fake.answer(DhcpMessageType::Ack, 3600);
        assert_eq!(lessee.poll(start), [BOUND]);
        (lessee, fake)
    }

    #[test]
    fn a_lease_gives_the_place_its_address_router_and_dns_servers() {
        let start = Instant::now();
        let (lessee, fake) = leased(start);
        assert!(lessee.bound());
        assert_eq!(lessee.servers(), [DNS]);
        assert_eq!(fake.sent.borrow().len(), 2);
    }

    #[test]
    fn the_lease_is_renewed_from_its_server_at_t1_and_asked_of_any_at_t2() {
        let start = Instant::now();
        let (mut lessee, fake) = leased(start);
        assert_eq!(lessee.poll(start + secs(1799)), []);
        assert_eq!(fake.sent.borrow().len(), 2);
        // T1 is half the hour: a request to the server.
        assert_eq!(lessee.poll(start + secs(1800)), []);
        let (to, kind, _) = fake.last();
        assert_eq!((to, kind), (SERVER, DhcpMessageType::Request));
        // Nobody answers; at T2, seven eighths, any server is asked.
        assert_eq!(lessee.poll(start + secs(3150)), []);
        let (to, kind, _) = fake.last();
        assert_eq!((to, kind), (Ipv4Addr::BROADCAST, DhcpMessageType::Request));
        // An acknowledgement renews the lease from then.
        fake.answer(DhcpMessageType::Ack, 3600);
        assert_eq!(lessee.poll(start + secs(3151)), [BOUND]);
        assert_eq!(lessee.poll(start + secs(3151 + 1799)), []);
        assert_eq!(fake.sent.borrow().len(), 4);
    }

    #[test]
    fn a_lease_that_ends_takes_the_address_and_the_servers_away_and_asks_again() {
        let start = Instant::now();
        let (mut lessee, fake) = leased(start);
        lessee.poll(start + secs(1800));
        lessee.poll(start + secs(3150));
        let changes = lessee.poll(start + secs(3600));
        assert_eq!(changes, [Change::Unbind]);
        assert!(!lessee.bound());
        assert!(lessee.servers().is_empty());
        assert_eq!(fake.last().1, DhcpMessageType::Discover);
    }

    #[test]
    fn a_refusal_takes_the_address_away() {
        let start = Instant::now();
        let (mut lessee, fake) = leased(start);
        lessee.poll(start + secs(1800));
        fake.answer(DhcpMessageType::Nak, 0);
        assert_eq!(lessee.poll(start + secs(1801)), [Change::Unbind]);
        assert!(lessee.servers().is_empty());
    }

    #[test]
    fn a_stopping_container_gives_the_lease_back_once() {
        let start = Instant::now();
        let (mut lessee, fake) = leased(start);
        assert_eq!(lessee.release(start + secs(60)), [Change::Unbind]);
        let (to, kind, _) = fake.last();
        assert_eq!((to, kind), (SERVER, DhcpMessageType::Release));
        assert_eq!(lessee.release(start + secs(61)), []);
        assert_eq!(fake.sent.borrow().len(), 3);
    }

    /// A clock the test sets, and a pause that moves it on a second.
    fn clock_and_pause(
        start: Instant,
    ) -> (Rc<Cell<Instant>>, impl FnMut() -> Instant, impl FnMut()) {
        let now = Rc::new(Cell::new(start));
        let (read, wait) = (now.clone(), now.clone());
        (now, move || read.get(), move || wait.set(wait.get() + secs(1)))
    }

    #[test]
    fn a_start_waits_for_the_lease_and_applies_it() {
        let start = Instant::now();
        let fake = Fake::default();
        let mut lessees = [lessee(&fake, start)];
        let (now, mut clock, mut pause) = clock_and_pause(start);
        let mut applied = Vec::new();
        let mut answered = 0;
        let mut apply = |number: usize, change: &Change| {
            applied.push((number, change.clone()));
            Ok(())
        };
        // The server answers the discover after 3 seconds, and the
        // request at once.
        let mut turns = 0;
        let mut pause = || {
            pause();
            turns += 1;
            if turns == 3 || turns == 4 {
                let kind =
                    if answered == 0 { DhcpMessageType::Offer } else { DhcpMessageType::Ack };
                fake.answer(kind, 3600);
                answered += 1;
            }
        };
        assert_eq!(first_leases(&mut lessees, &mut clock, &mut pause, &mut apply), Ok(()));
        assert_eq!(applied, [(0, BOUND)]);
        assert!(now.get() < start + FIRST_LEASE);
    }

    #[test]
    fn a_start_without_a_lease_fails_after_ten_seconds() {
        let start = Instant::now();
        let fake = Fake::default();
        let mut lessees = [lessee(&fake, start)];
        let (now, mut clock, mut pause) = clock_and_pause(start);
        let why =
            first_leases(&mut lessees, &mut clock, &mut pause, &mut |_, _| Ok(())).unwrap_err();
        // Sent again after 3 to 5 seconds, then after 7 to 9 more.
        assert_eq!(
            why,
            "no DHCP lease for eth0 on wan within 10 s: 2 requests sent, no answer came"
        );
        assert_eq!(now.get(), start + secs(10));
        assert_eq!(fake.sent.borrow().len(), 2);
        assert_eq!(fake.last().1, DhcpMessageType::Discover);
    }

    #[test]
    fn a_start_without_a_lease_says_what_became_of_the_requests() {
        let start = Instant::now();
        let without = |fake: &Fake| {
            let mut lessees = [lessee(fake, start)];
            let (_, mut clock, mut pause) = clock_and_pause(start);
            first_leases(&mut lessees, &mut clock, &mut pause, &mut |_, _| Ok(())).unwrap_err()
        };
        // None could be sent.
        let fake = Fake::default();
        *fake.refused.borrow_mut() = Some("Network unreachable".into());
        let none_sent = "no request could be sent: Network unreachable";
        assert_eq!(
            without(&fake),
            format!("no DHCP lease for eth0 on wan within 10 s: {none_sent}")
        );
        // An answer came that is for another client.
        let fake = Fake::default();
        let mut lessee = lessee(&fake, start);
        lessee.poll(start);
        fake.answer(DhcpMessageType::Offer, 3600);
        let mut other = fake.coming.borrow().front().unwrap().clone();
        other[4] ^= 1;
        *fake.coming.borrow_mut() = [other].into();
        let mut lessees = [lessee];
        let (_, mut clock, mut pause) = clock_and_pause(start);
        let why =
            first_leases(&mut lessees, &mut clock, &mut pause, &mut |_, _| Ok(())).unwrap_err();
        let other_came = "2 requests sent, 1 answer came, none with a lease for it";
        assert_eq!(why, format!("no DHCP lease for eth0 on wan within 10 s: {other_came}"));
    }

    #[test]
    fn the_leased_servers_replace_the_ones_leased_before() {
        let was = "search lab\nnameserver 192.168.77.53\nnameserver 10.0.0.1\n";
        let new = [Ipv4Addr::new(192, 168, 77, 54)];
        assert_eq!(
            resolv_with(was, &[DNS], &new),
            "search lab\nnameserver 10.0.0.1\nnameserver 192.168.77.54\n"
        );
        // A server the file has is not added twice, and none leased
        // leaves the others.
        assert_eq!(resolv_with(was, &[], &[DNS]), was);
        assert_eq!(resolv_with(was, &[DNS], &[]), "search lab\nnameserver 10.0.0.1\n");
        assert_eq!(resolv_with("", &[], &[DNS]), "nameserver 192.168.77.53\n");
        assert_eq!(resolv_with("", &[], &[]), "");
    }

    #[test]
    fn the_servers_go_in_the_file_first_opened_and_never_in_what_took_its_name() {
        let dir = std::env::temp_dir().join(format!("hull-resolv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (path, kept) = (dir.join("resolv.conf"), dir.join("kept"));
        std::fs::write(&path, "search lab\n").unwrap();
        let mut resolv = Resolv::open(&path);
        std::fs::rename(&path, &kept).unwrap();
        std::fs::write(&path, "another's\n").unwrap();
        resolv.replace(&[], &[DNS]).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "another's\n");
        let text = std::fs::read_to_string(&kept).unwrap();
        assert_eq!(text, "search lab\nnameserver 192.168.77.53\n");
        resolv.replace(&[DNS], &[]).unwrap();
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "search lab\n");

        // A file the container made too long is left as it is.
        let long = "#".repeat(usize::try_from(RESOLV_MAX).unwrap() + 1);
        std::fs::write(&kept, &long).unwrap();
        let why = resolv.replace(&[], &[DNS]).unwrap_err();
        assert_eq!(why, format!("{}: longer than 65536 bytes", path.display()));
        assert_eq!(std::fs::metadata(&kept).unwrap().len(), long.len() as u64);

        // The open of a pipe waits for no other end.
        std::fs::remove_file(&path).unwrap();
        sysapi::fs::make_fifo(&path, 0o600).unwrap();
        let why = Resolv::open(&path).replace(&[], &[DNS]).unwrap_err();
        assert!(why.ends_with("resolv.conf: not a regular file"), "{why}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
