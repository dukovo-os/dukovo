// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A conversation with a whole key in software, which is proven against the
//! library of a maker of keys.

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::time::Instant;

use security_key::Error;
use security_key::ctap::{Ask, Key, Make};
use security_key::hid::{REPORT, Reports, Waiting};
use virtual_key::{Options, VirtualKey};

/// The key as its file carries it: a key that has nothing to say lets time
/// pass, and a finger comes when it blinks.
#[derive(Clone)]
struct Plugged {
    key: Rc<RefCell<VirtualKey>>,
    finger: bool,
}

impl Plugged {
    fn new(pin: Option<&'static str>, protocols: &'static [u8]) -> Plugged {
        let options = Options { pin, protocols, card: false, ..Options::default() };
        Plugged { key: Rc::new(RefCell::new(VirtualKey::new(options))), finger: true }
    }
}

impl Reports for Plugged {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        self.key.borrow_mut().report_from_host(report);
        Ok(())
    }

    fn receive(&mut self, until: Instant) -> io::Result<Option<[u8; REPORT]>> {
        loop {
            let mut key = self.key.borrow_mut();
            if let Some(report) = key.report_to_host() {
                return Ok(Some(report));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            // It blinks for a moment first, and says so.
            let blinks = key.wants_touch();
            key.tick(100);
            if self.finger && blinks {
                key.touch();
            }
        }
    }
}

const RP: &str = "dukovo.local";

fn make(exclude: &[Vec<u8>]) -> Make<'_> {
    let (client_hash, user_id) = (&[7; 32], &[1, 2, 3, 4]);
    Make { rp: RP, client_hash, user_id, user_name: "ana", exclude, uv: false }
}

fn ask<'a>(allow: &'a [Vec<u8>], salt: Option<&'a [u8; 32]>) -> Ask<'a> {
    Ask { rp: RP, client_hash: &[9; 32], allow, salt, uv: false }
}

#[test]
fn a_key_is_registered_and_proves_itself_and_gives_the_same_secret_each_time() {
    for protocols in [&[2, 1][..], &[1]] {
        let plugged = Plugged::new(Some("4711"), protocols);
        let mut key = Key::open(plugged.clone()).unwrap();
        let mut waited = Vec::new();
        let made = key.make(&make(&[]), Some("4711"), &mut |waiting| waited.push(waiting)).unwrap();
        assert!(made.hmac_secret);
        assert!(waited.contains(&Waiting::Touch));
        let known = [vec![5; 64], made.credential.clone()];
        assert_eq!(key.knows(RP, &known).unwrap(), Some(1));
        assert_eq!(key.knows("elsewhere.example", &known).unwrap(), None);
        // The key refuses to be registered a second time.
        let again = key.make(&make(&known[1..]), Some("4711"), &mut |_| {});
        assert!(matches!(again, Err(Error::AlreadyRegistered)));

        let (salt, other) = ([3; 32], [4; 32]);
        let proof = key.assert(&ask(&known, Some(&salt)), Some("4711"), &mut |_| {}).unwrap();
        assert_eq!(proof.credential, made.credential);
        let secret = proof.secret.unwrap();
        // The same after it was unplugged, and another from another salt.
        plugged.key.borrow_mut().replug();
        let mut key = Key::open(plugged).unwrap();
        let again = key.assert(&ask(&known, Some(&salt)), Some("4711"), &mut |_| {}).unwrap();
        assert_eq!(*again.secret.unwrap(), *secret);
        let other = key.assert(&ask(&known, Some(&other)), Some("4711"), &mut |_| {}).unwrap();
        assert_ne!(*other.secret.unwrap(), *secret);
    }
}

#[test]
fn a_pin_is_set_changed_and_counted() {
    let plugged = Plugged::new(None, &[2, 1]);
    let mut key = Key::open(plugged.clone()).unwrap();
    assert_eq!(key.info().client_pin, Some(false));
    assert!(matches!(key.make(&make(&[]), None, &mut |_| {}), Err(Error::PinNeeded)));
    assert!(matches!(key.set_pin("123"), Err(Error::PinShort(4) | Error::PinLength)));
    key.set_pin("4711").unwrap();
    assert!(matches!(key.set_pin("1111"), Err(Error::PinAlreadySet)));
    assert!(matches!(key.change_pin("0000", "äöüß"), Err(Error::WrongPin(Some(7)))));
    key.change_pin("4711", "äöüß").unwrap();
    assert_eq!(key.pin_tries().unwrap(), 8);

    let wrong = |key: &mut Key<Plugged>| key.make(&make(&[]), Some("9999"), &mut |_| {});
    assert!(matches!(wrong(&mut key), Err(Error::WrongPin(Some(7)))));
    assert!(matches!(wrong(&mut key), Err(Error::WrongPin(Some(6)))));
    // Three in a row: it takes none until it was unplugged, not even the
    // right one.
    assert!(matches!(wrong(&mut key), Err(Error::PinReplug)));
    assert!(matches!(key.make(&make(&[]), Some("äöüß"), &mut |_| {}), Err(Error::PinReplug)));
    plugged.key.borrow_mut().replug();
    let mut key = Key::open(plugged).unwrap();
    key.make(&make(&[]), Some("äöüß"), &mut |_| {}).unwrap();
    assert_eq!(key.pin_tries().unwrap(), 8);
}

#[test]
fn a_key_that_nobody_touches_gives_up_and_works_again() {
    let mut plugged = Plugged::new(Some("4711"), &[2, 1]);
    plugged.finger = false;
    let key = plugged.key.clone();
    let mut open = Key::open(plugged).unwrap();
    assert!(matches!(open.make(&make(&[]), Some("4711"), &mut |_| {}), Err(Error::NoTouch)));
    let mut open = Key::open(Plugged { key, finger: true }).unwrap();
    open.make(&make(&[]), Some("4711"), &mut |_| {}).unwrap();
}
