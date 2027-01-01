// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A keysd that has keys in software, and volumes in memory.

use std::collections::VecDeque;
use std::io::{BufRead as _, BufReader};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use luks::{Hash, Kdf, KdfChoice, Memory};
use root_encryption::members::Member;
use root_encryption::tokens::Root;
use security_key::ctap::{Ask, Key, Make};
use security_key::hid::{REPORT, Reports, Waiting};
use virtual_key::VirtualKey;

use super::*;

const PIN: &str = "4711";

/// A key that is touched when it blinks.
#[derive(Clone)]
struct Plugged(Arc<Mutex<VirtualKey>>);

impl Plugged {
    fn new() -> Plugged {
        let options =
            virtual_key::Options { pin: Some(PIN), card: false, ..virtual_key::Options::default() };
        Plugged(Arc::new(Mutex::new(VirtualKey::new(options))))
    }
}

impl Reports for Plugged {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        self.0.lock().unwrap().report_from_host(report);
        Ok(())
    }

    fn receive(&mut self, until: Instant) -> io::Result<Option<[u8; REPORT]>> {
        loop {
            let mut key = self.0.lock().unwrap();
            if let Some(report) = key.report_to_host() {
                return Ok(Some(report));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            let blinks = key.wants_touch();
            key.tick(100);
            if blinks {
                key.touch();
            }
        }
    }
}

/// What is wrong with the keys.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    /// The second secret is another one.
    Changes,
    /// Each secret is zeros.
    Zeros,
    /// It says that it derives none.
    NoSecrets,
}

/// What keysd answers `request` with `key` plugged in.
fn answer(request: &Request, key: &Plugged, lines: &mut Vec<Line>) -> Result<Done, No> {
    let refused = |err: Error| {
        let why = match err {
            Error::WrongPin(_) => Why::PinWrong,
            Error::AlreadyRegistered => Why::Registered,
            _ => Why::Failed,
        };
        No::new(why, err)
    };
    let mut key = Key::open(key.clone()).unwrap();
    let mut touched = false;
    let mut waiting = |waiting| {
        if waiting == Waiting::Touch && !std::mem::replace(&mut touched, true) {
            lines.push(Line::Touch);
        }
    };
    match request {
        Request::List => {
            let (name, pin) = ("fido0".into(), PinState::Set);
            lines.push(Line::Fido { name, pin, finger: false });
            Ok(Done::Nothing)
        }
        Request::Make { rp, user, hash, person: Person::Pin(pin), exclude } => {
            let make = Make {
                rp,
                client_hash: hash,
                user_id: &user.0,
                user_name: &user.1,
                exclude,
                uv: false,
            };
            let made = key.make(&make, Some(pin), &mut waiting).map_err(refused)?;
            let (auth_data, credential) = (made.auth_data, made.credential);
            Ok(Done::Made { auth_data, credential, secrets: made.hmac_secret })
        }
        Request::Assert { rp, hash, person: Person::Pin(pin), salt, allow } => {
            let ask = Ask { rp, client_hash: hash, allow, salt: salt.as_ref(), uv: false };
            let asserted = key.assert(&ask, Some(pin), &mut waiting).map_err(refused)?;
            Ok(Done::Asserted {
                credential: asserted.credential,
                auth_data: asserted.auth_data,
                signature: asserted.signature,
                secret: asserted.secret,
            })
        }
        _ => Err(No::new(Why::PinNeeded, "The fingerprint was not recognized.")),
    }
}

/// A connection to a keysd that has `key`, until the connection ends.
fn keysd(key: &Plugged, fault: Fault) -> Client {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let key = key.clone();
    thread::spawn(move || {
        let mut asserted = 0u8;
        let mut reader = BufReader::new(theirs.try_clone().unwrap());
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 0 {
            let request = Request::parse(&line).unwrap();
            let mut lines = Vec::new();
            let mut done = answer(&request, &key, &mut lines);
            match &mut done {
                Ok(Done::Made { secrets, .. }) => *secrets = fault != Fault::NoSecrets,
                Ok(Done::Asserted { secret: Some(secret), .. }) => {
                    asserted += 1;
                    match fault {
                        Fault::Changes => secret[0] ^= asserted,
                        Fault::Zeros => secret.fill(0),
                        _ => {}
                    }
                }
                _ => {}
            }
            for line in lines {
                (&theirs).write_all(line.line().as_bytes()).unwrap();
            }
            let last = match &done {
                Ok(done) => done.line(),
                Err(no) => Zeroizing::new(no.line()),
            };
            (&theirs).write_all(last.as_bytes()).unwrap();
            line.clear();
        }
    });
    Client::on(ours)
}

/// Types the PINs, and keeps what it was told.
#[derive(Default)]
struct Script {
    pins: VecDeque<&'static str>,
    told: Vec<String>,
}

impl Script {
    fn typing<const N: usize>(pins: [&'static str; N]) -> Script {
        Script { pins: pins.into(), told: Vec::new() }
    }
}

impl Desk for Script {
    fn pin(&mut self) -> Result<Zeroizing<String>, Fail> {
        let pin = self.pins.pop_front().ok_or_else(|| fail("no PIN was given".into()))?;
        Ok(Zeroizing::new(pin.to_owned()))
    }

    fn say(&mut self, words: &str) {
        self.told.push(words.to_owned());
    }
}

const VOLUME: (&str, &str) = ("sdb1", "0f9e7c52-8f0a-4a5d-9e8c-1f2e3d4c5b6a");

fn disk(name: &str) -> Member<Memory> {
    let store = Memory::from(vec![0; 32 << 20]);
    let (mut volume, key) = Volume::create(&store, &luks::Options::default()).unwrap();
    let fast = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
    volume.add_slot(&store, &key, Secret::Passphrase(b"one"), &fast).unwrap();
    let root = Root { uuid: VOLUME.1.into(), ..Root::default() };
    Member::made(name.into(), store, volume, key, root).unwrap()
}

fn held(disks: &[Member<Memory>]) -> Vec<Fido> {
    fido::keys(disks.iter().map(|disk| &disk.volume))
}

fn add(disks: &mut [Member<Memory>], enrolled: &Enrolled) -> Result<(), Fail> {
    let token = |keyslot| Token::SecurityKey(keyslot, Box::new(enrolled.fido.clone()));
    add_to_all(disks, enrolled.secret.as_bytes(), token)
}

#[test]
fn a_key_is_added_to_every_disk_of_a_mirror_after_three_touches() {
    let mut disks = [disk("sda3"), disk("sdb3")];
    let (key, mut desk) = (Plugged::new(), Script::typing(["0000", PIN]));
    let enrolled =
        enroll(keysd(&key, Fault::None), &mut desk, &held(&disks), VOLUME, false).unwrap();
    assert!(desk.told[0].contains("three times"));
    assert_eq!(desk.told[1], "That PIN is wrong. 7 tries are left.");
    for (at, told) in desk.told[2..].iter().enumerate() {
        assert_eq!(*told, format!("Touch your security key when it blinks ({} of 3).", at + 1));
    }
    assert_eq!(desk.told.len(), 5);
    add(&mut disks, &enrolled).unwrap();
    for disk in &disks {
        disk.volume.open(&disk.store, Secret::Random(enrolled.secret.as_bytes()), 0).unwrap();
        disk.volume.open(&disk.store, Secret::Passphrase(b"one"), 1 << 20).unwrap();
        assert_eq!(disk.passphrases().len(), 1);
    }
    // Both have the one, which Linux's flags describe.
    let [fido] = &held(&disks)[..] else { panic!() };
    assert_eq!((fido.pin, fido.touch, fido.finger), (true, true, false));
    assert!(fido.added.is_some());
    // It is not added twice.
    let mut desk = Script::typing([PIN]);
    let again = enroll(keysd(&key, Fault::None), &mut desk, &held(&disks), VOLUME, false);
    assert_eq!(again.map(|_| ()).unwrap_err().message, "This security key is registered already.");
    for disk in &mut disks {
        disk.remove(is_it(&enrolled.fido)).unwrap();
        assert_eq!((disk.volume.slots().len(), disk.tokens().len()), (1, 1));
    }
}

#[test]
fn nothing_is_left_of_a_key_that_not_every_disk_takes() {
    let locked = disk("sdb3");
    let locked = Member::read(locked.name, locked.store).unwrap();
    let mut disks = [disk("sda3"), locked];
    let mut desk = Script::typing([PIN]);
    let enrolled =
        enroll(keysd(&Plugged::new(), Fault::None), &mut desk, &[], VOLUME, false).unwrap();
    let why = add(&mut disks, &enrolled).unwrap_err().message;
    assert!(why.starts_with("sdb3: "), "{why}");
    for disk in &disks {
        assert_eq!((disk.volume.slots().len(), disk.tokens().len()), (1, 1));
    }
}

#[test]
fn a_key_that_cannot_be_relied_on_is_not_added() {
    let why = |fault| {
        let mut desk = Script::typing([PIN]);
        let enrolled = enroll(keysd(&Plugged::new(), fault), &mut desk, &[], VOLUME, false);
        enrolled.map(|_| ()).unwrap_err().message
    };
    assert!(why(Fault::Changes).contains("two different secrets"));
    assert!(why(Fault::Zeros).contains("cannot unlock disks"));
    assert!(why(Fault::NoSecrets).contains("cannot unlock disks"));
    // Its reader is asked for, and it has none.
    let mut desk = Script::default();
    let enrolled = enroll(keysd(&Plugged::new(), Fault::None), &mut desk, &[], VOLUME, true);
    assert!(enrolled.map(|_| ()).unwrap_err().message.contains("leave --finger out"));
    // Nobody types a PIN.
    let enrolled = enroll(keysd(&Plugged::new(), Fault::None), &mut desk, &[], VOLUME, false);
    assert_eq!(enrolled.map(|_| ()).unwrap_err().message, "no PIN was given");
}

#[test]
fn either_of_two_keys_opens_the_volume_with_one_touch_and_linuxs_with_two() {
    for (other_salt, touches) in [([7; 32], 1), ([8; 32], 2)] {
        let keys = [(Plugged::new(), [7; 32]), (Plugged::new(), other_salt)];
        let mut disks = [disk("sdb1")];
        for (key, salt) in &keys {
            let (fido, secret) = credential(key, *salt);
            add(&mut disks, &Enrolled { fido, secret: fido::passphrase(&secret) }).unwrap();
        }
        let [Member { volume, store, .. }] = &disks;
        for (key, _) in &keys {
            let mut desk = Script::typing(["0000", PIN]);
            open_with(keysd(key, Fault::None), &mut desk, volume, store).unwrap();
            assert_eq!(desk.told.len(), 1 + touches, "{:?}", desk.told);
        }
        let mut desk = Script::typing([PIN]);
        let stranger = open_with(keysd(&Plugged::new(), Fault::None), &mut desk, volume, store);
        assert!(stranger.map(|_| ()).unwrap_err().message.contains("not registered"));
        let changed =
            open_with(keysd(&keys[0].0, Fault::Changes), &mut Script::typing([PIN]), volume, store);
        assert!(changed.map(|_| ()).unwrap_err().message.contains("use the passphrase"));
    }
}

#[test]
fn a_key_is_removed_by_its_number_and_one_that_checks_nobody_is_said() {
    let fido = |byte, pin, added| Fido {
        credential: vec![byte; 20],
        salt: [7; 32],
        pin,
        touch: true,
        finger: false,
        added,
    };
    let all = vec![fido(1, true, Some(1_798_804_800)), fido(2, false, None)];
    let mut disks = [disk("sdb1")];
    for (at, fido) in all.iter().enumerate() {
        add(&mut disks, &Enrolled { fido: fido.clone(), secret: at.to_string().into() }).unwrap();
    }
    assert!(has_key(&disks[0].volume));
    let listed = listed([&disks[0].volume]);
    let checks: Vec<_> = listed.iter().map(|key| (key.number, key.check)).collect();
    assert_eq!(checks, [(1, Some("pin")), (2, None)]);
    assert!(line(&listed[0]).ends_with("opens it with its PIN"));
    assert!(line(&listed[1]).contains("added by Linux, not used"));

    assert_eq!(chosen(all.clone(), Some(2), "sdb1").unwrap(), all[1]);
    assert_eq!(chosen(all[..1].to_vec(), None, "sdb1").unwrap(), all[0]);
    let why = |held: &[Fido], number| chosen(held.to_vec(), number, "sdb1").unwrap_err().message;
    assert!(why(&all, None).contains("--number N"));
    for number in [0, 3, usize::MAX] {
        assert!(why(&all, Some(number)).contains("from 1 to 2"));
    }
    assert!(why(&[], Some(1)).contains("no security key opens sdb1"));
    disks[0].remove(is_it(&all[0])).unwrap();
    assert!(!has_key(&disks[0].volume));
}

/// A credential of `key` and the secret that it has for it.
fn credential(key: &Plugged, salt: [u8; 32]) -> (Fido, Zeroizing<Vec<u8>>) {
    let mut key = Key::open(key.clone()).unwrap();
    let make = Make {
        rp: RP,
        client_hash: &NO_CHALLENGE,
        user_id: b"1",
        user_name: "sdb1",
        exclude: &[],
        uv: false,
    };
    let credential = key.make(&make, Some(PIN), &mut |_| {}).unwrap().credential;
    let allow = [credential.clone()];
    let ask =
        Ask { rp: RP, client_hash: &NO_CHALLENGE, allow: &allow, salt: Some(&salt), uv: false };
    let secret = key.assert(&ask, Some(PIN), &mut |_| {}).unwrap().secret.unwrap();
    let (pin, touch, finger, added) = (true, true, false, None);
    (Fido { credential, salt, pin, touch, finger, added }, secret)
}
