// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::io::{Read as _, Write as _};

use key_server::{Advertisement, Place, Use};

use super::*;

/// A folder of its own, removed with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path =
            std::env::temp_dir().join(format!("key-server-cmd-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A server of keys in `folder` on a port of loopback.
fn started(folder: &Folder) -> (Arc<Server>, u16) {
    let keys = prepare(&folder.0).unwrap();
    let server = Arc::new(Server::new(&folder.0, keys));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepting = Arc::clone(&server);
    thread::spawn(move || accepting.accept(&listener));
    (server, port)
}

#[test]
fn a_secret_is_bound_and_recovered_over_the_network_also_after_a_rotation() {
    let folder = Folder::new("exchange");
    let (server, port) = started(&folder);
    let place = Place::of(&format!("127.0.0.1:{port}")).unwrap();
    let ask = |request: Request| place.ask(Ipv4Addr::LOCALHOST.into(), &request, TIME);
    let list = ask(Advertisement::request(None)).unwrap();
    let binding = Advertisement::read(&list).unwrap().bind(&place.url(), b"a secret").unwrap();

    let mut keys = Keys::open(&folder.0).unwrap();
    keys.rotate().unwrap();
    let secret = binding.recover(|request| ask(request.clone())).unwrap();
    assert_eq!(&secret[..], b"a secret");
    assert_eq!(server.keys().advertised(Use::Exchange).count(), 1);
    assert_eq!(server.keys().all().len(), 4, "the new keys are read");
    let uses = read_uses(&folder.0);
    assert_eq!(uses.len(), 1, "the first use is written at once");
    assert_eq!(uses.values().next().unwrap().today(now()), 1);
}

#[test]
fn one_address_gets_four_connections_and_all_get_thirty_two() {
    let mut open = Open::default();
    let address = |n: u8| IpAddr::from([10, 0, 0, n]);
    for _ in 0..FROM_ONE {
        assert!(open.admit(address(1)));
    }
    assert!(!open.admit(address(1)));
    for n in 0..AT_ONCE - FROM_ONE {
        assert!(open.admit(address(2 + u8::try_from(n).unwrap())));
    }
    assert!(!open.admit(address(200)), "the server is full");
    open.leave(address(1));
    assert!(open.admit(address(200)));
}

#[test]
fn a_client_over_the_limit_is_closed_without_an_answer() {
    let folder = Folder::new("limit");
    let (_server, port) = started(&folder);
    let connect = || TcpStream::connect(("127.0.0.1", port)).unwrap();
    let _held: Vec<TcpStream> = (0..FROM_ONE).map(|_| connect()).collect();
    let mut fifth = connect();
    fifth.set_read_timeout(Some(TIME / 2)).unwrap();
    let _ = fifth.write_all(b"GET /adv HTTP/1.1\r\n\r\n");
    let mut answer = Vec::new();
    // The close may come as a reset, which is as good.
    let _ = fifth.read_to_end(&mut answer);
    assert!(answer.is_empty(), "{answer:?}");
}

#[test]
fn an_address_is_logged_once_a_second_and_every_use_counted() {
    let folder = Folder::new("log");
    let server = Server::new(&folder.0, prepare(&folder.0).unwrap());
    let name = server.keys().all()[0].key.thumbprint();
    let address = IpAddr::from([10, 0, 0, 7]);
    let line = server.note(address, &name).unwrap();
    assert_eq!(line, format!("key-server: gave 10.0.0.7 its answer for the key {name}"));
    assert_eq!(server.note(address, &name), None);
    assert!(server.note(IpAddr::from([10, 0, 0, 8]), &name).is_some());
    assert_eq!(lock(&server.uses).uses[&name].today(now()), 3);
    assert_eq!(read_uses(&folder.0)[&name].today(now()), 1, "written once a minute at most");
}

#[test]
fn a_count_starts_over_with_the_day_and_a_torn_file_is_no_uses() {
    let mut used = Used::default();
    used.count(86_400 + 5);
    used.count(86_400 + 6);
    assert_eq!((used.today(86_400 + 7), used.today(2 * 86_400)), (2, 0));
    used.count(2 * 86_400 + 1);
    assert_eq!((used.today(2 * 86_400 + 1), used.last), (1, 2 * 86_400 + 1));

    let folder = Folder::new("torn");
    fs::create_dir_all(&folder.0).unwrap();
    fs::write(folder.0.join(USES), "{\"a\":{\"la").unwrap();
    assert!(read_uses(&folder.0).is_empty());
}
