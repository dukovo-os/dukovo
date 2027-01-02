// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Security keys: which one is asked, the touch, and the PIN.

use std::thread;
use std::time::{Duration, Instant};

use keysd::protocol::{Done, Line, PinState, Request, Why};
use virtual_key::Options;

use super::world::{Fake, Finger, Program, World, assert, make, secret};
use crate::daemon::connection::Times;

/// The credential that `program` has the key that is plugged in make.
fn registered(program: &mut Program) -> Vec<u8> {
    let (lines, end) = program.ask(&make("1234"));
    assert_eq!(lines, [Line::Touch]);
    match end {
        Ok(Done::Made { credential, .. }) => credential,
        Ok(_) => panic!("no credential"),
        Err(no) => panic!("{no:?}"),
    }
}

fn proven_by(end: Done) -> Vec<u8> {
    match end {
        Done::Asserted { credential, .. } => credential,
        _ => panic!("no proof"),
    }
}

#[test]
fn of_two_keys_the_registered_one_is_asked_and_neither_is_registered() {
    let world = World::new();
    let first = world.key("fido0");
    let mut root = world.root();
    let credential = registered(&mut root);
    let second = Fake::new(Options { card: false, pin: Some("9999"), ..Options::default() });
    world.plug("fido1", &second);

    assert_eq!(root.refused(&make("1234")), Why::Refused);
    let (lines, end) = root.ask(&assert("1234", &[vec![5; 40], credential.clone()]));
    assert_eq!(lines, [Line::Touch]);
    assert_eq!(proven_by(end.ok().unwrap()), credential);

    // Where both are registered, the PIN goes to neither.
    world.unplug("fido0");
    let Ok(Done::Made { credential: other, .. }) = root.ask(&make("9999")).1 else {
        panic!("no credential")
    };
    first.replug();
    world.plug("fido0", &first);
    let both = [credential.clone(), other];
    assert_eq!(root.refused(&assert("1234", &both)), Why::Refused);
    assert!(root.ask(&assert("1234", &[credential])).1.is_ok(), "no try was spent");
}

#[test]
fn a_disks_credential_that_a_key_hides_is_found_once_it_has_the_pin() {
    let world = World::new();
    let key =
        Fake::new(Options { card: false, pin: Some("1234"), hides: true, ..Options::default() });
    world.plug("fido0", &key);
    let mut root = world.root();
    let Request::Make { user, hash, person, exclude, .. } = make("1234") else { panic!() };
    let disk = || "io.systemd.cryptsetup".to_string();
    let made = root.ask(&Request::Make { rp: disk(), user, hash, person, exclude }).1;
    let Ok(Done::Made { credential, .. }) = made else { panic!("no credential") };
    let Request::Assert { hash, person, allow, .. } =
        assert("1234", std::slice::from_ref(&credential))
    else {
        panic!()
    };
    let end = root.ask(&Request::Assert { rp: disk(), hash, person, salt: None, allow }).1;
    assert_eq!(proven_by(end.ok().unwrap()), credential);
}

#[test]
fn a_person_is_told_to_plug_the_key_in_and_has_time_for_it() {
    let world = World::with_times(Times { insert: Duration::from_secs(20), ..Times::default() });
    let mut root = world.root();
    let fake = Fake::new(Options { card: false, pin: Some("1234"), ..Options::default() });
    let credential = thread::scope(|scope| {
        let asks = scope.spawn(|| root.ask(&make("1234")));
        world.plug("fido0", &fake);
        let (lines, end) = asks.join().unwrap();
        assert_eq!(lines.last(), Some(&Line::Touch));
        match end {
            Ok(Done::Made { credential, .. }) => credential,
            _ => panic!("no credential"),
        }
    });
    drop(world);

    let world = World::new();
    let mut root = world.root();
    let (lines, end) = root.ask(&assert("1234", std::slice::from_ref(&credential)));
    assert_eq!(lines, [Line::Insert]);
    assert_eq!(end.err().unwrap().why, Why::Timeout);
    // A key that is not registered is waited past.
    world.key("fido0");
    let (lines, end) = root.ask(&assert("1234", &[credential]));
    assert_eq!(lines, [Line::Insert]);
    assert_eq!(end.err().unwrap().why, Why::Absent);
}

#[test]
fn a_key_that_is_pulled_out_while_it_blinks_ends_the_request() {
    let world = World::new();
    let fake = world.key("fido0");
    fake.finger(Finger::Away);
    let mut root = world.root();
    thread::scope(|scope| {
        let asks = scope.spawn(|| root.ask(&make("1234")));
        fake.until_it_blinks(true);
        world.unplug("fido0");
        assert!(asks.join().unwrap().1.is_err());
    });
    assert_eq!(root.list(), []);
}

#[test]
fn a_program_that_hangs_up_stops_the_blinking_and_the_next_one_is_served() {
    let world = World::new();
    let fake = world.key("fido0");
    fake.finger(Finger::Away);
    let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    let who = crate::daemon::people::Who { user: 0, process: 1, login: 0, kind: None };
    world.server.take(theirs, who);
    std::io::Write::write_all(&mut &ours, make("1234").line().as_bytes()).unwrap();
    fake.until_it_blinks(true);

    // Meanwhile the list does not wait, and another request only its time.
    let started = Instant::now();
    let line = Line::Fido { name: "fido0".into(), pin: PinState::Set, finger: false };
    assert_eq!(world.alice().list(), [line]);
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(world.root().refused(&make("1234")), Why::Busy);

    drop(ours);
    fake.until_it_blinks(false);
    fake.finger(Finger::Ready);
    registered(&mut world.root());
}

#[test]
fn a_key_that_never_answers_holds_up_nobody() {
    let times = Times { look: Duration::from_millis(300), ..Times::default() };
    let world = World::with_times(times);
    world.key("fido0").silent();
    world.key("fido1");
    let started = Instant::now();
    let pin = |name: &str, pin| Line::Fido { name: name.into(), pin, finger: false };
    let listed = world.alice().list();
    assert_eq!(listed, [pin("fido0", PinState::Never), pin("fido1", PinState::Set)]);
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_pin_is_set_once_and_changed_with_the_old_one() {
    let world = World::new();
    world.plug("fido0", &Fake::new(Options { card: false, ..Options::default() }));
    let mut alice = world.alice();
    let state = |pin| Line::Fido { name: "fido0".into(), pin, finger: false };
    assert_eq!(alice.list(), [state(PinState::Unset)]);
    assert_eq!(world.root().refused(&make("1234")), Why::PinUnset);
    let set = |new: &str| Request::SetPin { name: "fido0".into(), new: secret(new) };
    let change = |old: &str, new: &str| Request::ChangePin {
        name: "fido0".into(),
        old: secret(old),
        new: secret(new),
    };
    assert_eq!(alice.refused(&set("123")), Why::Failed);
    alice.done(&set("1234"));
    assert_eq!(alice.list(), [state(PinState::Set)]);
    assert_eq!(alice.refused(&set("5678")), Why::Failed);
    assert_eq!(alice.refused(&change("0000", "5678")), Why::PinWrong);
    alice.done(&change("1234", "5678"));
    assert_eq!(world.root().refused(&make("1234")), Why::PinWrong);
    assert_eq!(
        alice.refused(&Request::SetPin { name: "fido7".into(), new: secret("1234") }),
        Why::Absent
    );
}

#[test]
fn the_last_try_of_a_keys_pin_goes_only_to_somebody_who_was_told() {
    let world = World::new();
    let fake = world.key("fido0");
    let mut root = world.root();
    let credential = registered(&mut root);
    let wrong = assert("0000", std::slice::from_ref(&credential));
    // Eight tries, of which three in a row need the key plugged in again.
    for number in 1..=6 {
        root.refused(&wrong);
        if number % 3 == 0 {
            world.unplug("fido0");
            fake.replug();
            world.plug("fido0", &fake);
        }
    }
    let words = |root: &mut Program, request: &Request| root.ask(request).1.err().unwrap();
    assert!(words(&mut root, &wrong).words.contains("One try is left"));
    // The key is plugged in again, and what was said of it is forgotten.
    world.unplug("fido0");
    fake.replug();
    world.plug("fido0", &fake);
    let right = assert("1234", &[credential]);
    let told = words(&mut root, &right);
    assert_eq!(told.why, Why::PinWrong);
    assert!(told.words.starts_with("One PIN try is left"), "{}", told.words);
    assert!(root.ask(&right).1.is_ok(), "it was not spent, and now it may be");
}
