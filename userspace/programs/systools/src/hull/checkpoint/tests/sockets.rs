// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Unix sockets of a restore, against the fake kernel, which refuses a
//! socket a name it may not take and a file its restore once it has been
//! sent, as radix-file(2)'s `restore` does: each kind of socket takes its
//! name, and each file in flight is restored before the sockets that
//! carry it, wherever the image lists it.

use radix_abi::network::SocketType;
use radix_abi::startup::SLOT_FD_BASE;
use radix_checkpoint::Writer;
use radix_checkpoint::file::{
    DatagramState, FileKind, Flight, Peer, Phase, SocketState, Stream, Waiting,
};
use radix_checkpoint::tags;

use super::{
    Fake, KEEPERS_NAME, Options, Proc, checkpoint, counter, file_record, folder, image_by,
    image_of, request, restore_by, restore_image, restore_mapped,
};
use crate::hull::checkpoint::image::NameAccess;
use crate::hull::checkpoint::log::Log;
use crate::hull::plan::{IdMaps, IdRange};

const STREAM: u32 = SocketType::Stream.raw();
const DATAGRAM: u32 = SocketType::Datagram.raw();
/// The size of each pipe of a connection.
const PIPE: u64 = 65_536;
/// The rights a file in flight was sent with: read and write.
const SENT_RIGHTS: u64 = 3;

/// A Unix socket of SocketType `kind` in `phase`, named `name`, with what
/// `more` writes.
fn unix_socket(
    token: u64,
    (kind, phase): (u32, Phase),
    name: &[u8],
    more: impl FnOnce(&mut Writer<'_>),
) -> Vec<u8> {
    file_record(token, FileKind::UnixSocket, |writer| {
        let backlog = if phase == Phase::Listening { 8 } else { 0 };
        let state = SocketState {
            kind,
            phase,
            pass_credentials: false,
            shut_read: false,
            shut_write: false,
            backlog,
        };
        state.write(writer);
        if !name.is_empty() {
            writer.bytes(tags::file::NAME, name);
        }
        more(writer);
    })
}

/// A connected stream socket named `name`, which reads the pipe `rx` and
/// writes `tx`, with the files `flying` in flight on the one byte it has
/// to read, if there are any.
fn stream_socket(token: u64, (rx, tx): (u64, u64), name: &[u8], flying: &[u64]) -> Vec<u8> {
    unix_socket(token, (STREAM, Phase::Connected), name, |writer| {
        let bytes = u64::from(!flying.is_empty());
        Stream { rx, tx, rx_size: PIPE, tx_size: PIPE, bytes }.write(writer);
        if !flying.is_empty() {
            let files = flying.iter().map(|&token| (token, SENT_RIGHTS));
            Flight::write(writer, (0, 0), flying.len(), files);
        }
    })
}

/// A datagram socket named `name`, whose queue is `inbox`, connected to
/// the socket whose queue is `peer`, or to none for 0.
fn datagram_socket(token: u64, (inbox, peer): (u64, u64), name: &[u8]) -> Vec<u8> {
    unix_socket(token, (DATAGRAM, Phase::Fresh), name, |writer| {
        DatagramState { inbox, peer, shut_read: false, shut_write: false }.write(writer);
    })
}

/// A stream socket listening on `name`, with process 2's connection,
/// which reads the pipe `rx` and writes `tx`, waiting to be accepted.
fn listening_socket(token: u64, name: &[u8], (rx, tx): (u64, u64)) -> Vec<u8> {
    unix_socket(token, (STREAM, Phase::Listening), name, |writer| {
        let peer = Peer { number: 2, ..Peer::default() };
        Waiting { rx, tx, bytes: 0, peer, name: b"" }.write(writer);
    })
}

/// The keeper's slot of the file `token`, as its restore names it.
fn slot_of(fake: &Fake, token: u64) -> String {
    let restore = format!(" {token:#x} at ");
    let call = fake
        .calls()
        .iter()
        .find(|call| call.starts_with("restore_file ") && call.contains(&restore));
    let call = call.unwrap_or_else(|| panic!("no restore of {token:#x}: {:#?}", fake.calls()));
    call.split(' ').nth(1).unwrap().to_string()
}

#[test]
fn each_named_end_of_a_datagram_pair_is_bound_before_it_is_restored() {
    let mut first = Proc::new(1, 0);
    first.files = vec![
        (3, datagram_socket(0x60, (0x601, 0x602), b"/run/a.socket")),
        (4, datagram_socket(0x61, (0x602, 0x601), b"")),
    ];
    let (image, dir) = image_of("datagram-pair", vec![first]);
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let made = fake.at(&format!("make_pair Sockets {{ kind: {DATAGRAM} }}"));
    let (named, unnamed) = (slot_of(&fake, 0x60), slot_of(&fake, 0x61));
    let bound = fake.after(made, &format!("bind {named} /run/a.socket"));
    fake.after(bound, &format!("restore_file {named} 0x60 "));
    assert!(!fake.has(&format!("bind {unnamed} ")), "{:#?}", fake.calls());
    assert_eq!(fake.system.all("bind ").len(), 1);
}

#[test]
fn every_other_unix_socket_takes_its_name_as_it_is_made() {
    let mut first = Proc::new(1, 0);
    first.files = vec![
        (3, listening_socket(0x70, b"/run/l.socket", (0x701, 0x702))),
        // Accepted from the listener, whose name it has.
        (4, stream_socket(0x71, (0x711, 0x712), b"/run/l.socket", &[])),
        (5, unix_socket(0x72, (STREAM, Phase::Fresh), b"/run/f.socket", |_| {})),
        (6, datagram_socket(0x73, (0x731, 0), b"/run/d.socket")),
        (7, datagram_socket(0x74, (0x741, 0x751), b"/run/p.socket")),
        (8, datagram_socket(0x75, (0x751, 0x741), b"/run/q.socket")),
        // Connected to one end of that pair, which is not connected back.
        (9, datagram_socket(0x76, (0x761, 0x741), b"")),
    ];
    let mut second = Proc::new(2, 1);
    second.files = vec![
        // Waiting to be accepted.
        (3, stream_socket(0x77, (0x702, 0x701), b"", &[])),
        // Bound before it connected, to the socket accepted.
        (4, stream_socket(0x78, (0x712, 0x711), b"/run/k.socket", &[])),
    ];
    let (image, dir) = image_of("unix-names", vec![first, second]);
    let (restored, fake) = restore_image(&image, dir, false, None);
    // The fake refuses any name a socket was not bound to but a connected
    // stream socket's, so each restore took its name.
    restored.unwrap();
    for (token, name) in [(0x70, "l"), (0x72, "f"), (0x73, "d"), (0x74, "p"), (0x75, "q")] {
        let slot = slot_of(&fake, token);
        let bound = fake.at(&format!("bind {slot} /run/{name}.socket"));
        fake.after(bound, &format!("restore_file {slot} {token:#x} "));
    }
    // A connected stream socket takes its name unbound: it sends to no
    // name, so its name reaches no other socket.
    assert!(!fake.has(&format!("bind {} ", slot_of(&fake, 0x71))), "{:#?}", fake.calls());
    assert!(!fake.has(&format!("bind {} ", slot_of(&fake, 0x78))), "{:#?}", fake.calls());
    let paired = fake.at(&format!("bind {} /run/p.socket", slot_of(&fake, 0x74)));
    fake.after(paired, &format!("connect {} /run/p.socket", slot_of(&fake, 0x76)));
}

#[test]
fn a_file_held_and_in_flight_is_restored_before_the_socket_that_carries_it() {
    let mut first = Proc::new(1, 0);
    first.files = vec![
        (3, stream_socket(0x80, (0x801, 0x802), b"", &[])),
        (4, stream_socket(0x81, (0x802, 0x801), b"", &[0x40])),
        (5, counter(0x40)),
    ];
    let (image, dir) = image_of("held-in-flight", vec![first]);
    // The walk met the counter in flight first.
    let listed: Vec<u64> = image.files.iter().map(|file| file.token).collect();
    assert_eq!(listed, [0x80, 0x81, 0x40]);
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let counter = slot_of(&fake, 0x40);
    let carried = fake.at(&format!("restore_file {counter} 0x40 "));
    let carrier = fake.after(carried, &format!("restore_file {} 0x81 ", slot_of(&fake, 0x81)));
    assert!(fake.calls()[carrier].ends_with(&format!("passing [{counter}]")));
    // And given to the descriptor that held it.
    let given = format!(" {counter} {} ", SLOT_FD_BASE + 5);
    assert!(fake.calls().iter().any(|call| call.starts_with("share ") && call.contains(&given)));
}

#[test]
fn a_socket_in_flight_has_the_files_it_carries_restored_first_wherever_listed() {
    // Process 1 holds both ends of two connections, and has sent one end
    // of the second, with a counter in flight in it, through the first.
    let mut first = Proc::new(1, 0);
    first.files = vec![
        (3, stream_socket(0x93, (0x931, 0x921), b"", &[0x40])),
        (4, stream_socket(0x92, (0x921, 0x931), b"", &[])),
        (5, stream_socket(0x90, (0x901, 0x911), b"", &[])),
        (6, stream_socket(0x91, (0x911, 0x901), b"", &[0x93])),
    ];
    let mut fake = Fake::new(vec![first]);
    fake.flying = vec![counter(0x40)];
    let (mut image, dir) = image_by("socket-in-flight", fake);
    // A restore takes no order from the image's list.
    image.files.reverse();
    let (restored, fake) = restore_by(&image, dir, false, Fake::new(Vec::new()));
    restored.unwrap();
    let (counter, inner) = (slot_of(&fake, 0x40), slot_of(&fake, 0x93));
    let carried = fake.at(&format!("restore_file {counter} 0x40 "));
    let middle = fake.after(carried, &format!("restore_file {inner} 0x93 "));
    assert!(fake.calls()[middle].ends_with(&format!("passing [{counter}]")));
    let outer = fake.after(middle, &format!("restore_file {} 0x91 ", slot_of(&fake, 0x91)));
    assert!(fake.calls()[outer].ends_with(&format!("passing [{inner}]")));
}

#[test]
fn files_in_flight_in_each_other_are_refused_before_any_is_restored() {
    let mut first = Proc::new(1, 0);
    first.files = vec![
        (3, stream_socket(0xa0, (0xa01, 0xa02), b"", &[0x40])),
        (4, stream_socket(0xa1, (0xa02, 0xa01), b"", &[0x41])),
        (5, counter(0x40)),
        (6, counter(0x41)),
    ];
    let (mut image, dir) = image_of("in-each-other", vec![first]);
    // Each end carries the other in place of its counter, on the same byte.
    for file in &mut image.files {
        file.record = match file.token {
            0xa0 => stream_socket(0xa0, (0xa01, 0xa02), b"", &[0xa1]),
            0xa1 => stream_socket(0xa1, (0xa02, 0xa01), b"", &[0xa0]),
            _ => continue,
        };
    }
    let (restored, fake) = restore_image(&image, dir, false, None);
    assert_eq!(
        restored.unwrap_err(),
        "files.json: the files in flight go round (0xa0 carries 0xa1 carries 0xa0), which no \
         kernel lets sockets do: a file is restored before it is sent, so none of them can be"
    );
    assert!(!fake.has("restore_file"), "{:#?}", fake.calls());
    assert_eq!(fake.calls().last().unwrap(), "stop");
}

#[test]
fn a_held_socket_that_carries_a_unix_socket_is_refused_in_flight() {
    // Process 1 holds a connection's end that carries a Unix socket in
    // flight, and has sent that end through another connection: a restore
    // could not send it again once it holds the socket.
    let mut first = Proc::new(1, 0);
    first.files = vec![
        (3, stream_socket(0x93, (0x931, 0x921), b"", &[0x95])),
        (4, stream_socket(0x92, (0x921, 0x931), b"", &[])),
        (5, stream_socket(0x90, (0x901, 0x911), b"", &[])),
        (6, stream_socket(0x91, (0x911, 0x901), b"", &[0x93])),
    ];
    let mut fake = Fake::new(vec![first]);
    fake.flying = vec![stream_socket(0x95, (0x951, 0x952), b"", &[])];
    let (done, _) = checkpoint(&mut fake, &request(Options::default()), "unix-in-flight");
    let why = done.unwrap_err();
    assert!(why.contains("a socket in flight carries a Unix socket in flight"), "{why}");
}

#[test]
fn a_connection_whose_other_end_was_closed_is_made_whole_and_that_end_closed_after() {
    // What a child that inherited a client's socket holds once the server
    // has closed the connection it accepted: bytes it has yet to read.
    let closed = |token: u64, peer_closed: bool| {
        unix_socket(token, (STREAM, Phase::Connected), b"", |writer| {
            Stream { rx: 0xc01, tx: 0xc02, rx_size: PIPE, tx_size: PIPE, bytes: 3 }.write(writer);
            if peer_closed {
                Stream::write_peer_closed(writer);
            }
        })
    };
    let mut first = Proc::new(1, 0);
    first.files = vec![(3, closed(0xc0, true))];
    let (image, dir) = image_of("peer-closed", vec![first]);
    let file = image.files.iter().find(|file| file.token == 0xc0).unwrap();
    assert_eq!(file.stdio, None);
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let pair = format!("make_pair Sockets {{ kind: {STREAM} }}");
    let made = fake.at(&format!("{pair} other -> "));
    let theirs = fake.calls()[made].rsplit(' ').next().unwrap().to_string();
    let restore = fake.after(made, &format!("restore_file {} 0xc0 ", slot_of(&fake, 0xc0)));
    fake.after(restore, &format!("close {theirs}"));
    assert!(!fake.calls()[..restore].contains(&format!("close {theirs}")), "{:#?}", fake.calls());
    // One whose other end is open, outside the container, is still refused.
    let mut first = Proc::new(1, 0);
    first.files = vec![(3, closed(0xc0, false))];
    let mut fake = Fake::new(vec![first]);
    let (done, _) = checkpoint(&mut fake, &request(Options::default()), "peer-outside");
    let why = done.unwrap_err();
    assert!(why.contains("whose other end is outside the container"), "{why}");
}

/// An image of process 1 listening on `/state/listen.sock`, whose name
/// showed `access`, with a stream socket accepted from it, which has the
/// listener's name without being bound to it.
fn listening_with_name(name: &str, access: NameAccess) -> (super::Image, sysapi::dir::Dir) {
    let mut first = Proc::new(1, 0);
    first.files = vec![
        (3, listening_socket(0xa0, b"/state/listen.sock", (0xa01, 0xa02))),
        (4, stream_socket(0xa1, (0xa11, 0xa12), b"/state/listen.sock", &[])),
        (5, stream_socket(0xa2, (0xa12, 0xa11), b"", &[])),
    ];
    let mut second = Proc::new(2, 1);
    second.files = vec![(3, stream_socket(0xa3, (0xa02, 0xa01), b"", &[]))];
    let mut fake = Fake::new(vec![first, second]);
    fake.names.insert(b"/state/listen.sock".to_vec(), access);
    image_by(name, fake)
}

/// Maps of 65,536 ids from 0, as Podman gives a person's container.
fn podman_maps() -> IdMaps {
    let all = vec![IdRange { inside: 0, outside: 1000, size: 65_536 }];
    IdMaps { users: all.clone(), groups: all, namespace: true }
}

#[test]
fn a_bound_name_is_given_back_the_mode_and_owner_it_showed() {
    let shown = NameAccess { owner: 0, group: 0, mode: 0o777 };
    let (image, dir) = listening_with_name("name-access", shown);
    let access: Vec<_> = image.files.iter().map(|file| (file.token, file.name_access)).collect();
    // The accepted socket takes the listener's name unbound, so its own
    // is not looked at.
    assert_eq!(access[..2], [(0xa0, Some(shown)), (0xa1, None)]);
    let (restored, fake) = restore_mapped(&image, dir, &podman_maps(), &mut Log::none());
    restored.unwrap();
    let bound = fake.at(&format!("bind {} /state/listen.sock", slot_of(&fake, 0xa0)));
    fake.after(bound, "give_name_access /state/listen.sock 0:0 777");
    assert_eq!(fake.names[b"/state/listen.sock".as_slice()], shown);
    assert_eq!(fake.system.all("give_name_access ").len(), 1);
}

#[test]
fn a_name_keeps_the_keepers_owner_the_kernel_refuses_it_and_the_log_says_so() {
    let shown = NameAccess { owner: 1000, group: 1000, mode: 0o777 };
    let (image, dir) = listening_with_name("name-access-owner", shown);
    let logged = folder("name-access-owner-log").join("restore.log");
    let mut log = Log::to(std::fs::File::create(&logged).unwrap());
    let (restored, fake) = restore_mapped(&image, dir, &podman_maps(), &mut log);
    restored.unwrap();
    // The mode a connect needs is given whatever the owner.
    let name = fake.names[b"/state/listen.sock".as_slice()];
    assert_eq!(name, NameAccess { mode: 0o777, ..KEEPERS_NAME });
    let text = std::fs::read_to_string(&logged).unwrap();
    assert!(
        text.contains(
            "the socket's name /state/listen.sock shows 0:0 mode 0777, not the checkpoint's \
             1000:1000 mode 0777"
        ),
        "{text}"
    );
}

#[test]
fn a_name_owner_or_group_outside_the_containers_maps_is_refused() {
    let only_root = IdMaps {
        users: vec![IdRange { inside: 0, outside: 1000, size: 1 }],
        groups: vec![IdRange { inside: 0, outside: 1000, size: 1 }],
        namespace: true,
    };
    let cases = [
        (
            NameAccess { owner: 1000, group: 0, mode: 0o755 },
            "its owner 1000 is not in the container's user map",
        ),
        (
            NameAccess { owner: 0, group: 1, mode: 0o755 },
            "its group 1 is not in the container's group map",
        ),
        (
            NameAccess { owner: 0, group: 0, mode: 0o10755 },
            "its mode 10755 has more than permission bits",
        ),
    ];
    for (at, (shown, why)) in cases.into_iter().enumerate() {
        let (image, dir) = listening_with_name(&format!("name-access-refused-{at}"), shown);
        let (restored, fake) = restore_mapped(&image, dir, &only_root, &mut Log::none());
        let error = restored.unwrap_err();
        assert!(error.contains("the socket 0xa0: its name /state/listen.sock: "), "{error}");
        assert!(error.ends_with(why), "{error}");
        assert!(!fake.has("give_name_access "), "{:#?}", fake.calls());
    }
}
