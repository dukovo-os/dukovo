// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which programs may ask what, and what those do that mean no good.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;

use keysd::protocol::{LINE_MAX, Request, Why};
use radix_abi::process::LoginKind;

use super::world::{ALICE, BOB, World, assert, make, secret};
use crate::daemon::people::Who;

#[test]
fn a_program_asks_only_what_its_person_may_from_where_they_are() {
    let world = World::new();
    world.card();
    let requests = || {
        [
            Request::CardKeys,
            Request::Unlock { pin: secret("123456") },
            Request::Lock,
            Request::Sign { key: [1; 32], input: vec![1; 32], pin: None },
            Request::Decrypt { key: [1; 32], input: vec![1; 32], pin: None },
            Request::SetPin { name: "card0".into(), new: secret("1234") },
            Request::ChangePin { name: "card0".into(), old: secret("1"), new: secret("2") },
        ]
    };
    for (user, kind) in [
        // Alice is at the screen, but these of hers are not.
        (ALICE, LoginKind::Ssh),
        (ALICE, LoginKind::Web),
        (ALICE, LoginKind::Job),
        // Bob is nowhere at this computer.
        (BOB, LoginKind::Screen),
        (BOB, LoginKind::Console),
        (BOB, LoginKind::None),
    ] {
        let mut program = world.program(user, kind);
        for request in requests() {
            assert_eq!(program.refused(&request), Why::Refused, "{kind:?}");
        }
        assert_eq!(program.list().len(), 1, "anybody may look");
    }
    // What the system decides with is the system's to ask.
    let mut alice = world.alice();
    let prove = Request::Prove { key: [1; 32], message: vec![1], pin: secret("123456") };
    for request in [make("1234"), assert("1234", &[vec![1; 40]]), prove] {
        assert_eq!(alice.refused(&request), Why::Refused);
    }
}

#[test]
fn a_user_has_no_more_than_their_share_of_the_connections() {
    let world = World::new();
    let mut held: Vec<_> = (0..8).map(|_| world.alice()).collect();
    assert_eq!(world.alice().refused(&Request::List), Why::Busy);
    held.iter_mut().for_each(|program| assert!(program.list().is_empty()));
    for user in 2000..2005 {
        held.extend((0..8).map(|_| world.program(user, LoginKind::Ssh)));
    }
    assert_eq!(world.program(3000, LoginKind::Ssh).refused(&Request::List), Why::Busy);
    assert!(world.root().list().is_empty(), "root gets in");
    held.clear();
    // Each thread sees its connection end in its own time.
    while world.alice().ask(&Request::List).1.is_err() {
        std::thread::yield_now();
    }
}

#[test]
fn what_is_no_request_is_refused_and_a_line_without_end_hangs_up() {
    let world = World::new();
    let connect = || {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let who = Who { user: ALICE, process: 1, login: 1, kind: Some(LoginKind::Screen) };
        world.server.take(theirs, who);
        ours
    };
    let stream = connect();
    let mut answers = BufReader::new(&stream).lines();
    // Several at once are answered one after another.
    (&stream).write_all(b"list\n\nlist more\nset-pin !!\nli\xffst\nlist\n").unwrap();
    assert_eq!(answers.next().unwrap().unwrap(), "ok");
    for _ in 0..4 {
        assert!(answers.next().unwrap().unwrap().starts_with("no failed "));
    }
    assert_eq!(answers.next().unwrap().unwrap(), "ok");

    let stream = connect();
    // It may hang up before it has all of it.
    let _ = (&stream).write_all(&vec![b'a'; LINE_MAX + 1]);
    let mut answer = String::new();
    let ended = BufReader::new(&stream).read_line(&mut answer);
    assert!(ended.is_err() || answer.is_empty(), "{answer}");
}
