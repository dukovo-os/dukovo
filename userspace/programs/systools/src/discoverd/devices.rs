// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The devices that answer WS-Discovery's Probe, for one client: the
//! probe goes out at its start and every PROBE_EVERY, and a device that
//! answered none of the last MISSED_MAX probes is gone. A Windows
//! computer is asked for its name, once while it is there, by whichever
//! client finds it first. The messages are netproto's `wsd`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use netproto::wsd::{self, Match};
use sysapi::random;

use super::browse::Key;
use crate::util;

/// WS-Discovery's group and port, for IPv4.
const WSD_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const WSD_PORT: u16 = 3702;

/// How often the probe goes out, and how many in a row a device may leave
/// unanswered before the next one finds it gone.
const PROBE_EVERY: Duration = Duration::from_secs(30);
const MISSED_MAX: u8 = 3;

/// The most devices kept, the most of them at one address, and the most
/// answers read in one look.
const DEVICES_MAX: usize = 256;
const AT_ONE_MAX: usize = 8;
const ANSWERS_MAX: usize = 64;

/// The most addresses asked for a name at once, each for one, how long it has
/// to answer, and the most it may send.
const ASKING_MAX: usize = 4;
const ASK_WAIT: Duration = Duration::from_secs(2);
const ANSWER_MAX: usize = 64 * 1024;

/// A computer's name once it was asked: empty if it gave none.
type Name = OnceLock<String>;

/// The names asked for, each for as long as a client's device holds it.
#[derive(Default)]
pub(super) struct Names {
    asked: Mutex<HashMap<(Ipv4Addr, String), Weak<Name>>>,
    asking: Mutex<BTreeSet<Ipv4Addr>>,
}

impl Names {
    fn asking(&self) -> MutexGuard<'_, BTreeSet<Ipv4Addr>> {
        self.asking.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The name of `device`, which answered from `from`, asking for it if
    /// no one has; None if it cannot be asked, or not yet.
    fn of(self: &Arc<Self>, from: Ipv4Addr, device: &Match) -> Option<Arc<Name>> {
        let (address, path) = wsd::description_at(&device.xaddrs, from)?;
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        asked.retain(|_, name| name.strong_count() > 0);
        let key = (from, device.endpoint.clone());
        if let Some(name) = asked.get(&key).and_then(Weak::upgrade) {
            return Some(name);
        }
        {
            let mut asking = self.asking();
            if asking.len() >= ASKING_MAX || !asking.insert(from) {
                return None;
            }
        }
        let name = Arc::new(Name::new());
        let (names, answer) = (Arc::clone(self), Arc::clone(&name));
        let (path, endpoint) = (path.to_string(), device.endpoint.clone());
        let asking = move || {
            // The only one to set it.
            let _ = answer.set(ask(address, &path, &endpoint, ASK_WAIT).unwrap_or_default());
            names.asking().remove(&from);
        };
        if thread::Builder::new().name("wsd-name".into()).spawn(asking).is_err() {
            self.asking().remove(&from);
            return None;
        }
        asked.insert(key, Arc::downgrade(&name));
        Some(name)
    }
}

/// Asks the device `endpoint` for its name at `address` and `path`,
/// within `wait` in all.
fn ask(address: SocketAddrV4, path: &str, endpoint: &str, wait: Duration) -> Option<String> {
    let until = Instant::now() + wait;
    let left = || Some(until.saturating_duration_since(Instant::now())).filter(|l| !l.is_zero());
    let mut stream = TcpStream::connect_timeout(&address.into(), left()?).ok()?;
    let request = wsd::get_request(address, path, endpoint, &message_id(), &message_id());
    stream.set_write_timeout(Some(left()?)).ok()?;
    stream.write_all(request.as_bytes()).ok()?;
    let mut answer = Vec::new();
    let mut buffer = [0; 4096];
    while answer.len() < ANSWER_MAX {
        stream.set_read_timeout(Some(left()?)).ok()?;
        let room = buffer.len().min(ANSWER_MAX - answer.len());
        let read = stream.read(&mut buffer[..room]).ok()?;
        if read == 0 {
            break;
        }
        answer.extend_from_slice(&buffer[..read]);
        // The device may keep the connection open after its answer.
        if let Some(name) = wsd::computer_name(&answer) {
            return Some(name);
        }
    }
    None
}

/// A message identifier: a random UUID's URN.
fn message_id() -> String {
    let mut bytes = [0u8; 16];
    if random::fill(&mut bytes).is_err() {
        // Unique enough to tell one message's answers from another's.
        let seed = u128::from(util::now_ns()) ^ (u128::from(std::process::id()) << 64);
        bytes = seed.to_le_bytes();
    }
    // Version 4, variant 1 (RFC 9562).
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = bytes.iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    });
    format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// A device that answers.
struct Device {
    /// The address its answer came from.
    from: Ipv4Addr,
    said: Match,
    /// The probes sent since its last answer.
    missed: u8,
    name: Option<Arc<Name>>,
}

impl Device {
    fn line(&self) -> String {
        let Match { endpoint, types, xaddrs } = &self.said;
        let name = self.name.as_ref().and_then(|n| n.get()).map_or("", String::as_str);
        format!("device\t{endpoint}\t{types}\t{}\t{xaddrs}\t{name}", self.from)
    }
}

/// The devices that answer, by endpoint.
#[derive(Default)]
struct Devices(BTreeMap<String, Device>);

impl Devices {
    /// Counts a probe that goes out.
    fn probed(&mut self) {
        self.0.retain(|_, device| {
            device.missed += 1;
            device.missed <= MISSED_MAX
        });
    }

    /// Takes the answer `said` from `from`.
    fn answered(&mut self, from: Ipv4Addr, said: Match) {
        match self.0.get_mut(&said.endpoint) {
            Some(device) if device.from == from => {
                device.said = said;
                device.missed = 0;
            }
            // A machine with several cards answers from each: the address
            // it was found at stays while it answers there.
            Some(device) if device.missed < 2 => {}
            known => {
                let is_new = known.is_none();
                let beside = self.0.values().filter(|device| device.from == from).count();
                if !is_new || self.0.len() < DEVICES_MAX && beside < AT_ONE_MAX {
                    let endpoint = said.endpoint.clone();
                    self.0.insert(endpoint, Device { from, said, missed: 0, name: None });
                }
            }
        }
    }

    /// Each device and its line, `name_of` asking for the names of the
    /// computers without one.
    fn there(
        &mut self,
        mut name_of: impl FnMut(Ipv4Addr, &Match) -> Option<Arc<Name>>,
    ) -> impl Iterator<Item = (Key, String)> {
        for device in self.0.values_mut() {
            if device.name.is_none() && device.said.is_computer() {
                device.name = name_of(device.from, &device.said);
            }
        }
        self.0.iter().map(|(endpoint, d)| (Key::Device(endpoint.clone()), d.line()))
    }
}

/// A client's probing of the networks.
pub(super) struct Prober {
    socket: UdpSocket,
    /// The last probe's number, which its answers name.
    id: String,
    next: Instant,
    devices: Devices,
}

impl Prober {
    pub(super) fn new() -> io::Result<Prober> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.set_multicast_ttl_v4(1)?;
        socket.set_nonblocking(true)?;
        Ok(Prober { socket, id: String::new(), next: Instant::now(), devices: Devices::default() })
    }

    /// Sends the probe when it is due, takes what has answered, and gives
    /// the devices there are.
    pub(super) fn there(&mut self, names: &Arc<Names>) -> impl Iterator<Item = (Key, String)> {
        if Instant::now() >= self.next {
            self.next = Instant::now() + PROBE_EVERY;
            self.devices.probed();
            self.probe();
        }
        let mut buffer = vec![0; 65_535];
        for _ in 0..ANSWERS_MAX {
            let Ok((len, from)) = self.socket.recv_from(&mut buffer) else { break };
            let SocketAddr::V4(from) = from else { continue };
            let text = String::from_utf8_lossy(&buffer[..len]);
            for said in wsd::probe_matches(&text, &self.id) {
                self.devices.answered(*from.ip(), said);
            }
        }
        self.devices.there(|from, said| names.of(from, said))
    }

    /// Sends the probe out of each card, as Avahi sends (a group has no
    /// route of its own), twice as the protocol asks for UDP.
    fn probe(&mut self) {
        self.id = message_id();
        let message = wsd::probe(&self.id);
        let sending = socket2::SockRef::from(&self.socket);
        for interface in if_addrs::get_if_addrs().unwrap_or_default() {
            let IpAddr::V4(card) = interface.ip() else { continue };
            if interface.is_loopback() || sending.set_multicast_if_v4(&card).is_err() {
                continue;
            }
            for _ in 0..2 {
                // A card that cannot send now has the next probe.
                let _ = self.socket.send_to(message.as_bytes(), (WSD_GROUP, WSD_PORT));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    const PC: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 5);
    const OTHER: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 6);

    fn said(endpoint: &str, types: &str) -> Match {
        Match { endpoint: endpoint.into(), types: types.into(), xaddrs: "http://x/".into() }
    }

    fn lines(devices: &mut Devices) -> Vec<String> {
        devices.there(|_, _| None).map(|(_, line)| line).collect()
    }

    #[test]
    fn a_device_is_a_line_of_its_endpoint_types_address_xaddrs_and_name() {
        let mut devices = Devices::default();
        devices.answered(PC, said("urn:1", "pub:Computer"));
        assert_eq!(lines(&mut devices), ["device\turn:1\tpub:Computer\t192.168.1.5\thttp://x/\t"]);
        let name = Arc::new(Name::from("DESKTOP".to_string()));
        let named: Vec<_> = devices.there(|_, _| Some(Arc::clone(&name))).collect();
        assert_eq!(named[0].1, "device\turn:1\tpub:Computer\t192.168.1.5\thttp://x/\tDESKTOP");
    }

    #[test]
    fn only_a_computer_is_asked_its_name() {
        let mut devices = Devices::default();
        devices.answered(PC, said("urn:printer", "wsdp:Device"));
        devices.answered(OTHER, said("urn:pc", "wsdp:Device pub:Computer"));
        let mut asked = Vec::new();
        devices
            .there(|from, _| {
                asked.push(from);
                None
            })
            .count();
        assert_eq!(asked, [OTHER]);
    }

    #[test]
    fn one_address_leaves_room_for_the_others() {
        let mut devices = Devices::default();
        for number in 0..DEVICES_MAX {
            devices.answered(OTHER, said(&format!("urn:{number}"), "pub:Computer"));
        }
        devices.answered(PC, said("urn:pc", "pub:Computer"));
        let lines = lines(&mut devices);
        assert_eq!(lines.len(), AT_ONE_MAX + 1);
        assert!(lines.iter().any(|line| line.contains("urn:pc")));
    }

    #[test]
    fn one_address_is_asked_for_one_name_at_a_time() {
        let names = Arc::new(Names::default());
        // A private address that no machine here is likely to have.
        let from = Ipv4Addr::new(10, 255, 255, 2);
        let device =
            Match { xaddrs: "http://10.255.255.2:9/".into(), ..said("urn:1", "pub:Computer") };
        names.asking().insert(from);
        assert!(names.of(from, &device).is_none());
        names.asking().remove(&from);
        assert!(names.of(from, &device).is_some());
    }

    #[test]
    fn a_device_is_gone_after_three_probes_without_an_answer() {
        let mut devices = Devices::default();
        devices.probed();
        devices.answered(PC, said("urn:1", ""));
        for _ in 0..3 {
            devices.probed();
            assert_eq!(lines(&mut devices).len(), 1);
        }
        devices.probed();
        assert!(lines(&mut devices).is_empty());
    }

    #[test]
    fn an_answer_starts_the_count_of_missed_probes_again() {
        let mut devices = Devices::default();
        for _ in 0..10 {
            devices.probed();
            devices.probed();
            devices.answered(PC, said("urn:1", ""));
        }
        assert_eq!(lines(&mut devices).len(), 1);
    }

    #[test]
    fn a_device_keeps_its_address_while_it_answers_there() {
        let mut devices = Devices::default();
        devices.probed();
        devices.answered(PC, said("urn:1", ""));
        devices.probed();
        devices.answered(OTHER, said("urn:1", ""));
        devices.answered(PC, said("urn:1", ""));
        assert!(lines(&mut devices)[0].contains("192.168.1.5"));
        devices.probed();
        devices.probed();
        devices.answered(OTHER, said("urn:1", ""));
        assert!(lines(&mut devices)[0].contains("192.168.1.6"));
    }

    #[test]
    fn no_more_devices_are_kept_than_the_most() {
        let mut devices = Devices::default();
        for i in 0..DEVICES_MAX + 5 {
            let from = Ipv4Addr::from_bits(PC.to_bits() + i as u32);
            devices.answered(from, said(&format!("urn:{i}"), ""));
        }
        assert_eq!(lines(&mut devices).len(), DEVICES_MAX);
    }

    #[test]
    fn a_name_is_asked_once_while_the_device_is_there() {
        let names = Arc::new(Names::default());
        let mut computer = said("urn:1", "pub:Computer");
        // A private address that no machine here is likely to have.
        computer.xaddrs = "http://10.255.255.1:9/".into();
        let from = Ipv4Addr::new(10, 255, 255, 1);
        let first = names.of(from, &computer).unwrap();
        let again = names.of(from, &computer).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        computer.xaddrs = "http://10.0.0.9/".into();
        assert!(names.of(from, &computer).is_none(), "an XAddrs elsewhere is not asked");
    }

    /// A device that reads one Get and answers `answer`, keeping the
    /// connection open until the asker ends it.
    fn device(answer: &'static [u8]) -> (SocketAddrV4, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let SocketAddr::V4(address) = listener.local_addr().unwrap() else { unreachable!() };
        let serving = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            while !request.ends_with(b"</soap:Envelope>") {
                let read = stream.read(&mut buffer).unwrap();
                assert!(read > 0);
                request.extend_from_slice(&buffer[..read]);
            }
            stream.write_all(answer).unwrap();
            let _ = stream.read(&mut buffer);
            String::from_utf8(request).unwrap()
        });
        (address, serving)
    }

    #[test]
    fn a_computer_is_asked_over_http_for_its_name() {
        let (address, serving) =
            device(b"HTTP/1.1 200 OK\r\n\r\n<pub:Computer>PC/Workgroup:W</pub:Computer>");
        let name = ask(address, "/uuid", "urn:1", Duration::from_secs(10));
        assert_eq!(name.as_deref(), Some("PC"));
        let request = serving.join().unwrap();
        assert!(request.starts_with("POST /uuid HTTP/1.1\r\n"));
    }

    #[test]
    fn a_computer_that_says_nothing_has_no_name_after_the_wait() {
        let (address, serving) = device(b"");
        assert_eq!(ask(address, "/", "urn:1", Duration::from_millis(200)), None);
        serving.join().unwrap();
    }
}
