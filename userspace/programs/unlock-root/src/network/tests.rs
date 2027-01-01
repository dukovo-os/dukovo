// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cards in a folder, and servers on this computer.

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;

use key_server::{Advertisement, Keys, answer, http};
use luks::Memory;
use root_encryption::tokens::Root;

use super::*;
use crate::people::{People as _, Tell};

/// A folder of its own for the test, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("unlock-root-network-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A folder of cards: name, hardware address and whether it has a link.
fn cards(of: &[(&str, &str, bool)]) -> Folder {
    let folder = Folder::new();
    for (number, (name, address, linked)) in of.iter().enumerate() {
        let card = folder.0.join(name);
        fs::create_dir(&card).unwrap();
        fs::write(card.join("address"), format!("{address}\n")).unwrap();
        fs::write(card.join("ifindex"), format!("{}\n", number + 1)).unwrap();
        fs::write(card.join("carrier"), if *linked { "1\n" } else { "0\n" }).unwrap();
    }
    folder
}

#[test]
fn the_named_card_is_taken_or_any_with_a_link_when_it_is_gone() {
    const LO: (&str, &str, bool) = ("lo", "00:00:00:00:00:00", true);
    const FIRST: &str = "52:54:00:00:00:01";
    const SECOND: &str = "52:54:00:00:00:02";
    let two = cards(&[LO, ("eth0", FIRST, true), ("eth1", SECOND, true)]);
    let name = |cards: &Folder, named| found(&cards.0, named).map(|card| card.name);
    assert_eq!(name(&two, Some(SECOND)).unwrap(), "eth1");
    assert_eq!(name(&two, None).unwrap(), "eth0");
    assert_eq!(name(&two, Some("52:54:00:00:00:03")).unwrap(), "eth0");
    let unplugged = cards(&[LO, ("eth0", FIRST, false), ("eth1", SECOND, true)]);
    assert!(name(&unplugged, Some(FIRST)).unwrap_err().contains("eth0"));
    assert_eq!(name(&unplugged, None).unwrap(), "eth1");
    assert!(name(&cards(&[LO]), None).unwrap_err().contains("no network card"));
}

/// A key server on this computer that answers `times` requests, and a
/// binding of `secret` to it.
fn server(secret: &[u8], times: usize) -> (Binding, Place) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let folder = Folder::new();
    let mut keys = Keys::open(&folder.0).unwrap();
    keys.make().unwrap();
    let asked = Advertisement::request(None);
    let advertisement = Advertisement::read(&answer(&keys, &asked).body).unwrap();
    let wait = Duration::from_secs(10);
    thread::spawn(move || {
        for _ in 0..times {
            let mut stream = listener.accept().unwrap().0;
            let request = http::read_request(&mut stream, wait).unwrap();
            http::write_reply(&mut stream, &answer(&keys, &request), wait).unwrap();
        }
    });
    let place = Place::of(&url).unwrap();
    (advertisement.bind(&url, secret).unwrap(), place)
}

/// A card that has an address, as far as it knows.
fn line(dns: Vec<IpAddr>) -> Line {
    let card = Card { name: "lo".into(), index: 1, mac: [0; 6] };
    Line { card, dhcp: None, fixed_dns: Vec::new(), dns, up: false }
}

/// Runs `place` as one of those that are asked, for as long as `people`.
fn heard<T: Send + 'static>(place: impl FnOnce(&mut Ear) -> T + Send + 'static) -> T {
    let (told, tells) = mpsc::channel();
    let mut people = Everywhere::new();
    people.add("network", move |mut ear, _| drop(told.send(place(&mut ear)))).unwrap();
    let result = tells.recv().unwrap();
    people.tell(&Tell::Open(None));
    result
}

#[test]
fn a_server_gives_what_the_disk_is_bound_with_and_one_that_is_gone_says_so() {
    let (binding, place) = server(b"the key", 1);
    let (key, gone) = heard(move |ear| {
        let line = line(Vec::new());
        let key = line.recover(ear, &binding, &place);
        // Its one answer was given: nobody listens any more.
        (key, line.recover(ear, &binding, &place))
    });
    let ControlFlow::Continue(Ok(key)) = key else { panic!("the disk is not open yet") };
    assert_eq!(key[..], *b"the key");
    let ControlFlow::Continue(Err(why)) = gone else { panic!("nobody answers") };
    assert!(!why.is_empty());
}

#[test]
fn an_open_disk_ends_the_asking() {
    let (binding, place) = server(b"the key", 0);
    let (told, tells) = mpsc::channel();
    let mut people = Everywhere::new();
    let run = move |mut ear: Ear, _| {
        let slept = rest(&mut ear, Duration::from_secs(60));
        let asked = line(Vec::new()).keep(&mut ear, Instant::now() + ASKED, false);
        let recovered = line(Vec::new()).recover(&mut ear, &binding, &place);
        let _ = told.send((slept, asked, recovered.is_break()));
    };
    people.add("network", run).unwrap();
    people.tell(&Tell::Trying);
    people.tell(&Tell::Open(None));
    let over = ControlFlow::Break(());
    // What the first heard holds for the rest.
    assert_eq!(tells.recv().unwrap(), (over, over, true));
}

#[test]
fn a_dns_server_is_asked_for_a_name_and_a_forged_answer_passed_over() {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    thread::spawn(move || {
        let mut query = [0; 512];
        let (length, from) = socket.recv_from(&mut query).unwrap();
        let query = &query[..length];
        let asked = dns::question(query).unwrap();
        let answer = |address: [u8; 4]| dns::address_answer(query, &asked, &[address.into()], 60);
        let mut forged = answer([10, 6, 6, 6]);
        dns::set_id(&mut forged, dns::header(query).unwrap().id.wrapping_add(1));
        socket.send_to(&forged, from).unwrap();
        socket.send_to(&answer([10, 0, 0, 7]), from).unwrap();
    });
    let local = Ipv4Addr::LOCALHOST.into();
    let addresses = dns::ask(local, port, "keys.example.org", dns::A, 7, Duration::from_secs(1));
    assert_eq!(addresses, Some(vec![[10, 0, 0, 7].into()]));
    let unknown = heard(|ear| line(Vec::new()).look_up(ear, "keys.example.org"));
    assert!(matches!(unknown, ControlFlow::Continue(Err(_))));
    let itself = heard(|ear| line(Vec::new()).look_up(ear, "2001:db8::7"));
    assert_eq!(itself, ControlFlow::Continue(Ok(vec!["2001:db8::7".parse().unwrap()])));
}

#[test]
fn each_binding_of_the_disks_is_asked_once_and_named() {
    let disk = |bindings: &[&Binding]| {
        let store = Memory::from(vec![0; 32 << 20]);
        let (volume, key) = luks::Volume::create(&store, &luks::Options::default()).unwrap();
        let mut member = Member::made("sda3".into(), store, volume, key, Root::default()).unwrap();
        for binding in bindings {
            let token = |keyslot| Token::KeyServer(keyslot, Box::new((*binding).clone()));
            member.add(b"key", token).unwrap();
        }
        member
    };
    let (one, other) = (server(b"key", 0).0, server(b"key", 0).0);
    assert!(Servers::of(&[disk(&[])]).is_none());
    let servers = Servers::of(&[disk(&[&one]), disk(&[&one])]).unwrap();
    assert_eq!(servers.bindings.len(), 1);
    assert_eq!(servers.said(), "The key server at 127.0.0.1 is asked, too.");
    let servers = Servers::of(&[disk(&[&one, &other])]).unwrap();
    assert_eq!(servers.bindings.len(), 2);
    assert_eq!(servers.said(), "The key server at 127.0.0.1 is asked, too.");
}
