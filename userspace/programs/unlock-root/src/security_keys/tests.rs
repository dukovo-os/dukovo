// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys in software, plugged into ports that the place looks at, and volumes
//! in memory.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use luks::{Hash, Kdf, KdfChoice, Memory, Options, Secret, Volume};
use root_encryption::tokens::{Root, Token};
use security_key::ctap::Make;
use virtual_key::VirtualKey;

use super::*;
use crate::opening::{By, Opening, Standing, Tries};
use crate::people::{People, Question, Tell, What};

const PIN: &str = "4711";

/// A key in a port.
struct Port {
    key: Mutex<VirtualKey>,
    /// Whether somebody touches it when it blinks.
    finger: AtomicBool,
    unplugged: AtomicBool,
}

impl Port {
    fn new() -> Arc<Port> {
        let options =
            virtual_key::Options { pin: Some(PIN), card: false, ..virtual_key::Options::default() };
        let key = Mutex::new(VirtualKey::new(options));
        Arc::new(Port { key, finger: true.into(), unplugged: false.into() })
    }

    /// Carries reports between the key and `line` until either end is gone.
    /// A tenth of a second passes for the key in each thousandth here.
    fn carry(&self, mut line: UnixStream) -> io::Result<()> {
        while !self.unplugged.load(Ordering::Relaxed) {
            let until = Instant::now() + Duration::from_millis(1);
            let mut waited = [PollFd::new(line.as_fd(), libc::POLLIN)];
            let mut report = [0; REPORT];
            let came = poll_until(&mut waited, Some(until))? > 0;
            if came {
                line.read_exact(&mut report)?;
            }
            let mut key = self.key.lock().unwrap();
            if came {
                key.report_from_host(&report);
            }
            while let Some(report) = key.report_to_host() {
                line.write_all(&report)?;
            }
            let blinks = key.wants_touch();
            key.tick(100);
            if blinks && self.finger.load(Ordering::Relaxed) {
                key.touch();
            }
        }
        Ok(())
    }

    fn open(self: &Arc<Port>) -> Key<Wire> {
        Key::open(self.wire()).unwrap()
    }

    fn wire(self: &Arc<Port>) -> Wire {
        let (ours, line) = UnixStream::pair().unwrap();
        let port = self.clone();
        thread::spawn(move || port.carry(line));
        Wire(ours)
    }

    /// Takes `times` wrong PINs, with the key's power off after each.
    fn spend(self: &Arc<Port>, times: usize) {
        for _ in 0..times {
            let pin = self.open().assert(&ask(&[vec![1]]), Some("0000"), &mut |_| {});
            assert!(matches!(pin, Err(Error::WrongPin(Some(_)))), "{pin:?}");
            self.key.lock().unwrap().replug();
        }
    }
}

fn ask(allow: &[Vec<u8>]) -> Ask<'_> {
    Ask { rp: RP, client_hash: &[0; 32], allow, salt: None, uv: false }
}

/// The host's end of the line to a key.
struct Wire(UnixStream);

impl AsFd for Wire {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl Reports for Wire {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        self.0.write_all(report)
    }

    fn receive(&mut self, until: Instant) -> io::Result<Option<[u8; REPORT]>> {
        let mut waited = [PollFd::new(self.0.as_fd(), libc::POLLIN)];
        if poll_until(&mut waited, Some(until))? == 0 {
            return Ok(None);
        }
        let mut report = [0; REPORT];
        self.0.read_exact(&mut report)?;
        Ok(Some(report))
    }
}

/// The computer's ports, and the count of what is plugged in.
struct Ports {
    keys: Arc<Mutex<BTreeMap<String, Arc<Port>>>>,
    changes: UnixStream,
}

impl Sockets for Ports {
    type Device = Wire;

    fn plugged(&self) -> Vec<String> {
        self.keys.lock().unwrap().keys().cloned().collect()
    }

    fn open(&self, name: &str) -> io::Result<Wire> {
        let keys = self.keys.lock().unwrap();
        keys.get(name).map(Port::wire).ok_or(io::ErrorKind::NotFound.into())
    }

    fn changes(&self) -> Option<BorrowedFd<'_>> {
        Some(self.changes.as_fd())
    }

    fn note(&mut self) {
        // None came if it would block.
        let _ = self.changes.read(&mut [0; 32]);
    }
}

/// A start whose place of the security keys runs.
struct Start {
    people: Everywhere,
    keys: Arc<Mutex<BTreeMap<String, Arc<Port>>>>,
    count: UnixStream,
}

impl Start {
    /// With the headers of `members`, and `plugged` in the first port.
    fn of(members: &[Member<Memory>], plugged: Option<&Arc<Port>>) -> Start {
        let (count, changes) = UnixStream::pair().unwrap();
        changes.set_nonblocking(true).unwrap();
        let keys = Arc::new(Mutex::new(BTreeMap::new()));
        if let Some(port) = plugged {
            keys.lock().unwrap().insert("fido0".to_owned(), port.clone());
        }
        let ports = Ports { keys: keys.clone(), changes };
        let tokens = SecurityKeys::of(members).unwrap();
        let mut people = Everywhere::new();
        people
            .add_ordered("keys", move |ear, orders, answers| {
                Place::new(ports, tokens, Ears { ear, orders, next: None }, answers).serve();
            })
            .unwrap();
        Start { people, keys, count }
    }

    fn plug(&mut self, name: &str, port: &Arc<Port>) {
        port.unplugged.store(false, Ordering::Relaxed);
        self.keys.lock().unwrap().insert(name.to_owned(), port.clone());
        self.count.write_all(&[0]).unwrap();
    }

    fn unplug(&mut self, name: &str) {
        let port = self.keys.lock().unwrap().remove(name).unwrap();
        port.unplugged.store(true, Ordering::Relaxed);
        port.key.lock().unwrap().replug();
        self.count.write_all(&[0]).unwrap();
    }

    fn pin(&mut self, pin: &str) {
        self.people.order(Order::Pin(Zeroizing::new(pin.to_owned())));
    }

    fn news(&mut self) -> News {
        match self.people.hear().unwrap().reply {
            Reply::SecurityKey(news) => news,
            reply => panic!("{reply:?}"),
        }
    }

    fn secret(&mut self) -> Zeroizing<Vec<u8>> {
        match self.people.hear().unwrap().reply {
            Reply::Key(secret) => secret,
            reply => panic!("{reply:?}"),
        }
    }
}

fn disk(name: &str) -> Member<Memory> {
    let store = Memory::from(vec![0; 32 << 20]);
    let (mut volume, key) = Volume::create(&store, &Options::default()).unwrap();
    let fast = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
    volume.add_slot(&store, &key, Secret::Passphrase(b"one"), &fast).unwrap();
    let root = Root { uuid: "0f9e7c52-8f0a-4a5d-9e8c-1f2e3d4c5b6a".into(), ..Root::default() };
    Member::made(name.into(), store, volume, key, root).unwrap()
}

/// Has the key in `port` open all of `disks`, as `encrypt security-key add`
/// and Linux do.
fn enroll(port: &Arc<Port>, disks: &mut [Member<Memory>], salt: [u8; 32]) {
    let mut key = port.open();
    let make = Make {
        rp: RP,
        client_hash: &[0; 32],
        user_id: b"disk",
        user_name: "disk",
        exclude: &[],
        uv: false,
    };
    let credential = key.make(&make, Some(PIN), &mut |_| {}).unwrap().credential;
    let allow = [credential.clone()];
    let asserted = key.assert(&Ask { salt: Some(&salt), ..ask(&allow) }, Some(PIN), &mut |_| {});
    let passphrase = fido::passphrase(&asserted.unwrap().secret.unwrap());
    for disk in disks {
        let (pin, touch, finger, added) = (true, true, false, None);
        let fido = Fido { credential: credential.clone(), salt, pin, touch, finger, added };
        disk.add(passphrase.as_bytes(), |slot| Token::SecurityKey(slot, Box::new(fido))).unwrap();
    }
}

fn wants(words: Option<&str>) -> News {
    News::Wants(Check::Pin, words.map(str::to_owned))
}

#[test]
fn a_key_gives_the_secret_for_its_pin_and_a_touch() {
    let (port, mut disks) = (Port::new(), vec![disk("sda3")]);
    enroll(&port, &mut disks, [3; 32]);
    let mut start = Start::of(&disks, Some(&port));
    assert_eq!(start.news(), wants(None));
    start.pin("0000");
    assert_eq!(start.news(), wants(Some("That PIN is wrong. 7 tries are left.")));
    // What can be no PIN costs no try.
    start.pin("12");
    assert!(matches!(start.news(), News::Wants(Check::Pin, Some(why)) if why.contains("4 to 63")));
    assert_eq!(port.open().pin_tries().unwrap(), 7);
    start.pin(PIN);
    assert_eq!(start.news(), News::Touch(None));
    let secret = start.secret();
    disks[0].open(Secret::Random(&secret), 1 << 20).unwrap();
    assert_eq!(port.open().pin_tries().unwrap(), 8);
    // It did not open the disk here, and says so to whoever waits.
    assert_eq!(start.news(), News::Without(Some(NOT_ALL.into())));
    start.people.tell(&Tell::Open(None));
}

#[test]
fn a_key_is_noticed_when_it_is_plugged_in_and_when_it_goes() {
    let (port, stranger, mut disks) = (Port::new(), Port::new(), vec![disk("sda3")]);
    enroll(&port, &mut disks, [3; 32]);
    let mut start = Start::of(&disks, None);
    start.plug("fido0", &stranger);
    assert_eq!(start.news(), News::Stranger);
    start.plug("fido1", &port);
    assert_eq!(start.news(), wants(None));
    // The stranger goes unsaid.
    start.unplug("fido0");
    start.unplug("fido1");
    assert_eq!(start.news(), News::Without(None));
    start.pin(PIN);
    assert_eq!(start.news(), News::Without(None), "an answer comes in any case");
    start.plug("fido0", &port);
    assert_eq!(start.news(), wants(None));
    // Unplugged while it blinks.
    port.finger.store(false, Ordering::Relaxed);
    start.pin(PIN);
    assert_eq!(start.news(), News::Touch(None));
    start.unplug("fido0");
    assert_eq!(start.news(), News::Without(None));
    start.people.tell(&Tell::Open(None));
}

#[test]
fn the_last_try_is_not_spent_before_the_person_knows() {
    let (port, mut disks) = (Port::new(), vec![disk("sda3")]);
    enroll(&port, &mut disks, [3; 32]);
    let mut start = Start::of(&disks, Some(&port));
    assert_eq!(start.news(), wants(None));
    // Seven go elsewhere, which nobody here knows yet.
    port.spend(7);
    start.pin("0000");
    assert_eq!(start.news(), wants(Some(LAST_TRY)));
    assert_eq!(port.open().pin_tries().unwrap(), 1);

    // A start that finds it so says so first.
    start.people.tell(&Tell::Open(None));
    let mut start = Start::of(&disks, Some(&port));
    assert_eq!(start.news(), wants(Some(LAST_TRY)));
    start.pin("0000");
    assert!(matches!(start.news(), News::Without(Some(why)) if why.contains("blocked for good")));
    start.people.tell(&Tell::Open(None));
    let mut start = Start::of(&disks, Some(&port));
    assert!(matches!(start.news(), News::Without(Some(why)) if why.contains("blocked for good")));
    start.people.tell(&Tell::Open(None));
}

#[test]
fn a_touch_is_waited_for_as_long_as_somebody_wants_it() {
    let (port, mut disks) = (Port::new(), vec![disk("sda3")]);
    enroll(&port, &mut disks, [3; 32]);
    port.finger.store(false, Ordering::Relaxed);
    let mut start = Start::of(&disks, Some(&port));
    assert_eq!(start.news(), wants(None));
    start.pin(PIN);
    assert_eq!(start.news(), News::Touch(None));
    // Nobody comes, and the PIN is asked for again.
    assert!(matches!(start.news(), News::Wants(Check::Pin, Some(why)) if why.contains("in time")));
    start.pin(PIN);
    assert_eq!(start.news(), News::Touch(None));
    // The passphrase instead, and the key after all.
    start.people.order(Order::Stop);
    while port.key.lock().unwrap().wants_touch() {
        thread::sleep(Duration::from_millis(1));
    }
    start.pin(PIN);
    assert_eq!(start.news(), News::Touch(None));
    // The disk opens in another way: the key stops, and the start goes on.
    let now = Instant::now();
    start.people.tell(&Tell::Open(None));
    assert!(now.elapsed() < Duration::from_secs(2));
    assert!(!port.key.lock().unwrap().wants_touch());
}

/// As Linux enrolls them, one after the other.
#[test]
fn disks_with_a_credential_each_want_a_touch_each() {
    let (port, mut disks) = (Port::new(), vec![disk("sda3"), disk("sdb3")]);
    enroll(&port, &mut disks[..1], [3; 32]);
    enroll(&port, &mut disks[1..], [4; 32]);
    let mut start = Start::of(&disks, Some(&port));
    assert_eq!(start.news(), wants(None));
    start.pin(PIN);
    assert_eq!(start.news(), News::Touch(None));
    let first = start.secret();
    assert_eq!(start.news(), News::Touch(Some(ONCE_MORE.into())));
    let second = start.secret();
    assert!(disks[1].open(Secret::Random(&first), 1 << 20).is_err());
    disks[0].open(Secret::Random(&first), 1 << 20).unwrap();
    disks[1].open(Secret::Random(&second), 1 << 20).unwrap();
}

#[test]
fn a_token_whose_key_checks_nobody_asks_nobody_and_a_fingers_takes_the_pin() {
    let mut disks = vec![disk("sda3")];
    let port = Port::new();
    enroll(&port, &mut disks, [3; 32]);
    let [(id, Token::SecurityKey(keyslot, fido))] = &disks[0].tokens()[1..] else { panic!() };
    let with = |pin, finger| {
        let fido = Fido { pin, finger, ..(**fido).clone() };
        Token::SecurityKey(*keyslot, Box::new(fido)).write()
    };
    let (nobody, finger) = (with(false, false), with(false, true));
    let (id, disk) = (*id, &mut disks[0]);
    disk.volume.set_token(&disk.store, Some(id), nobody).unwrap();
    assert!(SecurityKeys::of(&disks).is_none());
    // This key has no reader, and its PIN gives the same secret.
    let disk = &mut disks[0];
    disk.volume.set_token(&disk.store, Some(id), finger).unwrap();
    let mut start = Start::of(&disks, Some(&port));
    assert_eq!(start.news(), wants(None));
    start.pin(PIN);
    assert_eq!(start.news(), News::Touch(None));
    let secret = start.secret();
    disks[0].open(Secret::Random(&secret), 1 << 20).unwrap();
}

struct NoTries;

impl Tries for NoTries {
    fn waiting(&mut self) {}
    fn going_on(&mut self) {}
}

/// Everything but the screens: whoever types knows the PIN alone, and one
/// touch opens both disks of a mirror.
#[test]
fn a_mirror_opens_with_one_pin_and_one_touch() {
    let (port, mut disks) = (Port::new(), vec![disk("sda3"), disk("sdb3")]);
    enroll(&port, &mut disks, [3; 32]);
    let read = |member: Member<Memory>| Member::read(member.name, member.store).unwrap();
    let mut disks: Vec<Member<Memory>> = disks.into_iter().map(read).collect();
    let mut start = Start::of(&disks, None);
    let (asks, asked) = std::sync::mpsc::channel();
    let typing = move |mut ear: Ear, answers: Sender<Answer>| {
        loop {
            match ear.next() {
                Ok(Some(Tell::Ask(Question { what, .. }))) => {
                    asks.send(what).unwrap();
                    if what == What::KeyPin {
                        let reply = Reply::Secret(what, Zeroizing::new(PIN.to_owned()));
                        answers.send(Answer { place: "here".into(), reply }).unwrap();
                    }
                }
                Ok(Some(Tell::Trying)) => {}
                Ok(None) => drop(poll(&mut [PollFd::new(ear.as_fd(), libc::POLLIN)], None)),
                Ok(Some(Tell::Open(_))) | Err(_) => return,
            }
        }
    };
    start.people.add("typing", typing).unwrap();
    start.plug("fido0", &port);
    let mut opening = Opening {
        people: &mut start.people,
        tries: &mut NoTries,
        memory_kib: 1 << 20,
        delays: (Duration::ZERO, Duration::ZERO),
        also: None,
        security_key: Some(Standing::Absent),
        asked: false,
    };
    let by = opening.open(&mut disks, Err(&tpm2::Error::Absent)).unwrap();
    assert_eq!(by, By::Person(PLACE.into()));
    assert!(disks.iter().all(Member::is_open));
    let asked: Vec<What> = asked.iter().collect();
    assert_eq!(asked, [What::Passphrase, What::KeyPin, What::Touch]);
}
