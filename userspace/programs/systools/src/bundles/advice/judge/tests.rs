// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of what each refused and allowed call says.

use std::path::{Path, PathBuf};

use manifest::bundle::Need;
use manifest::service::Ports;
use radix_abi::capability::Rights;
use radix_abi::directory::OpenFlags;
use radix_abi::errors::{File as FileError, Kernel};

use super::super::lookups::question;
use super::super::tests::{Call, at, connect, connect_socket, judge, not_found};
use super::*;

/// A person's home with folders in it, gone with this.
struct Alex(PathBuf);

impl Alex {
    fn new(name: &str) -> Alex {
        let home = std::env::temp_dir().join(format!("advice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        for folder in ["pictures", "documents", "app-data/notes", "letters"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        std::fs::write(home.join("pictures/cat.png"), "").unwrap();
        // Where the home is, whatever links lead to it.
        Alex(std::fs::canonicalize(home).unwrap())
    }

    fn path(&self, rest: &str) -> String {
        // As the C library gives a path to the root's folder.
        self.0.join(rest).to_str().unwrap().trim_start_matches('/').to_string()
    }
}

impl Drop for Alex {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An open of `path` that fails: to read, or with `write` to change.
fn open(path: &str, write: bool, flags: OpenFlags) -> Call {
    let rights = if write { Rights::READ.union(Rights::WRITE) } else { Rights::READ };
    let words = [0x7000, path.len() as u64, u64::from(flags.bits()), rights.bits(), 80, 0];
    Call::new(directory::OPEN, SLOT_ROOT, &words, path.as_bytes()).status(not_found())
}

fn missing_right(right: Rights) -> Status {
    Kernel::MissingRights.status(right.bits() as u32)
}

/// The permission and the words that `call` is refused with, and whether
/// the manifest asks.
fn refused(judge: &mut Judge, call: &Call) -> Option<(String, String, bool)> {
    match judge.hear(&call.record()) {
        Some(Said::Refused(refused)) => {
            Some((refused.permission.unwrap(), refused.what, refused.asked))
        }
        Some(Said::Used(used)) => panic!("used {used:?}"),
        None => None,
    }
}

fn says(judge: &mut Judge, call: &Call, permission: &str, what: &str) {
    let expected = Some((permission.to_string(), what.to_string(), false));
    assert_eq!(refused(judge, call), expected);
}

fn asks(need: Need) -> Request {
    Request { need, why: None, folders: Vec::new(), ports: Vec::new(), apps: Vec::new() }
}

#[test]
fn a_file_is_said_by_the_folder_its_permission_is_for() {
    let alex = Alex::new("folders");
    let mut judge = judge(&alex.0);
    let read = OpenFlags::NONE;
    says(
        &mut judge,
        &open(&alex.path("pictures/cat.png"), false, read),
        "files.folder",
        "read ~/pictures",
    );
    says(&mut judge, &open(&alex.path("pictures"), false, read), "files.folder", "read ~/pictures");
    says(
        &mut judge,
        &open(&alex.path("pictures/cat.png"), true, read),
        "files.folder",
        "change ~/pictures",
    );
    says(&mut judge, &open(&alex.path("letters"), false, read), "files.home", "read ~/letters");
    says(&mut judge, &open(&alex.path(""), false, read), "files.home", "read ~");
    // Through `..`, and by a file made in a folder that is there.
    says(
        &mut judge,
        &open(&alex.path("letters/../pictures"), false, read),
        "files.folder",
        "read ~/pictures",
    );
    let new = open(&alex.path("documents/new.txt"), true, OpenFlags::CREATE);
    says(&mut judge, &new, "files.folder", "change ~/documents");
}

#[test]
fn what_is_not_there_or_no_permission_shows_is_never_said() {
    let alex = Alex::new("probes");
    let mut judge = judge(&alex.0);
    for path in [
        alex.path("pictures/dog.png"),
        alex.path("documents/none/new.txt"),
        // Its own data, where it looks for settings it has not written.
        alex.path("app-data/notes"),
        // There, and nobody's to give.
        "etc/hostname".into(),
        "etc".into(),
        "usr/share/locale".into(),
        "proc/self/maps".into(),
        String::new(),
    ] {
        assert_eq!(refused(&mut judge, &open(&path, false, OpenFlags::NONE)), None, "{path}");
    }
    // A path longer than the record holds.
    let long = "a/".repeat(400) + "b";
    assert_eq!(refused(&mut judge, &open(&long, false, OpenFlags::NONE)), None);
    // A method on another folder than the root.
    let mut elsewhere = open(&alex.path("pictures"), false, OpenFlags::NONE);
    elsewhere.slot = 80;
    assert_eq!(refused(&mut judge, &elsewhere), None);
}

#[test]
fn a_link_in_its_own_folder_leads_to_what_was_refused() {
    let alex = Alex::new("links");
    let mut judge = judge(&alex.0);
    std::os::unix::fs::symlink(alex.0.join("pictures"), alex.0.join("app-data/notes/pictures"))
        .unwrap();
    let through = open(&alex.path("app-data/notes/pictures/cat.png"), false, OpenFlags::NONE);
    says(&mut judge, &through, "files.folder", "read ~/pictures");
}

#[test]
fn what_the_app_was_given_is_refused_by_something_else() {
    let alex = Alex::new("given");
    let mut judge = judge(&alex.0);
    judge.given.names = vec!["files.folder".into()];
    judge.given.folders = vec![("pictures".into(), false)];
    let path = alex.path("pictures/cat.png");
    // The file's own mode, say.
    let denied = open(&path, false, OpenFlags::NONE).status(FileError::Denied.status(0));
    assert_eq!(refused(&mut judge, &denied), None);
    // To change it takes more than it was given.
    says(&mut judge, &open(&path, true, OpenFlags::NONE), "files.folder", "change ~/pictures");
    says(
        &mut judge,
        &open(&alex.path("documents"), false, OpenFlags::NONE),
        "files.folder",
        "read ~/documents",
    );
    judge.given.names.push("files.home".into());
    judge.given.home = true;
    assert_eq!(refused(&mut judge, &open(&path, true, OpenFlags::NONE)), None);
}

#[test]
fn a_refusal_by_a_person_is_said_as_one() {
    let alex = Alex::new("asked");
    let mut judge = judge(&alex.0);
    let folders = vec![("pictures".to_string(), Access::Read)];
    judge.asks = vec![("files.folder".into(), Request { folders, ..asks(Need::Optional) })];
    judge.given.without = vec!["files.folder".into()];
    let asked = |judge: &mut Judge, path: &str, write: bool| {
        refused(judge, &open(&alex.path(path), write, OpenFlags::NONE)).unwrap().2
    };
    assert!(asked(&mut judge, "pictures", false));
    // The manifest does not ask for these.
    assert!(!asked(&mut judge, "pictures", true));
    assert!(!asked(&mut judge, "documents", false));
    // A person was not asked for what the program itself does without.
    judge.given.without.clear();
    assert!(!asked(&mut judge, "pictures", false));
}

#[test]
fn a_connection_is_said_by_the_right_it_lacks() {
    let mut judge = judge(Path::new("/nowhere"));
    let out = connect([192, 0, 2, 1], 443).status(missing_right(Rights::SEND));
    says(&mut judge, &out, "network.outbound", "connect to 192.0.2.1, port 443");
    let near = connect([192, 168, 1, 9], 445).status(missing_right(Rights::LOCAL));
    says(&mut judge, &near, "network.local", "connect to 192.168.1.9, port 445");
    // Looking a name up asks the way to each of its addresses first.
    let way = connect([192, 0, 2, 1], 65535).status(missing_right(Rights::SEND));
    assert_eq!(refused(&mut judge, &way), None);
    // The C library's next slots say nothing more.
    let mut second = connect([192, 0, 2, 1], 443).status(Kernel::EmptySlot.status(0));
    second.words[0] += 1;
    assert_eq!(refused(&mut judge, &second), None);
    // What it was given is refused by something else, as a firewall.
    judge.given.names = vec!["network.outbound".into()];
    judge.given.outbound = true;
    assert_eq!(refused(&mut judge, &out), None);
}

#[test]
fn a_connection_is_said_by_the_name_looked_up_before_it() {
    let mut judge = judge(Path::new("/nowhere"));
    judge.given.names = vec!["network.outbound".into()];
    judge.given.outbound = true;
    let data = [at([127, 0, 0, 53], 53), question("nas.example.org")].concat();
    let words = [u64::from(SLOT_NETWORK), 0x7000, 28, 0x7100, 40, 0];
    let lookup = Call::new(file::SEND_TO, 70, &words, &data);
    assert_eq!(judge.hear(&lookup.record()), Some(Said::Used(vec!["network.outbound"])));
    let near = connect([192, 168, 1, 9], 445).status(missing_right(Rights::LOCAL));
    says(&mut judge, &near, "network.local", "connect to nas.example.org, port 445");
}

#[test]
fn a_socket_is_said_by_what_made_it() {
    let judge = judge(Path::new("/nowhere"));
    let made = |judge: &Judge, by: &str| judge.socket_made(&["main".into(), by.into()]).unwrap();
    let connection = ("network.outbound", "open a network connection".to_string(), false);
    assert_eq!(made(&judge, "std::net::tcp::TcpStream::connect"), connection);
    let lookup = ("network.outbound", "look up a name on the network".to_string(), false);
    assert_eq!(made(&judge, "getaddrinfo"), lookup);
    let listener = ("network.listen", "listen for connections".to_string(), false);
    for by in [
        "std::net::tcp::TcpListener::bind",
        "<std::net::tcp::TcpListener>::bind::<&str>",
        "mio::net::tcp::listener::TcpListener::bind",
    ] {
        assert_eq!(made(&judge, by), listener, "{by}");
    }
}

#[test]
fn a_socket_refused_by_a_person_is_said_as_that_whichever_permission_it_was() {
    let mut judge = judge(Path::new("/nowhere"));
    judge.asks = vec![("network.local".into(), asks(Need::Optional))];
    judge.given.without = vec!["network.local".into()];
    let socket = Call::new(network::SOCKET, SLOT_NETWORK, &[80, 4, 1, 0], &[]);
    let (permission, _, asked) =
        refused(&mut judge, &socket.status(Kernel::EmptySlot.status(0))).unwrap();
    assert_eq!((permission.as_str(), asked), ("network.local", true));
}

#[test]
fn a_name_that_cannot_be_looked_up_is_said() {
    let mut judge = judge(Path::new("/nowhere"));
    let data = [at([127, 0, 0, 53], 53), question("sync.example.org")].concat();
    let words = [u64::from(SLOT_NETWORK), 0x7000, 28, 0x7100, 40, 0];
    let lookup = Call::new(file::SEND_TO, 70, &words, &data).status(missing_right(Rights::SEND));
    says(&mut judge, &lookup, "network.outbound", "look up sync.example.org");
}

#[test]
fn a_port_is_said_unless_its_range_was_given() {
    let mut judge = judge(Path::new("/nowhere"));
    let bind = |port: u16| {
        let words = [u64::from(SLOT_NETWORK), 0x7000, 28];
        Call::new(file::BIND_ADDRESS, 70, &words, &at([0, 0, 0, 0], port))
    };
    let refused_port = bind(8080).status(missing_right(Rights::RECEIVE));
    says(&mut judge, &refused_port, "network.listen", "listen on port 8080");
    let ports = Ports { first: 8000, last: 8100 };
    judge.given.names = vec!["network.listen".into()];
    judge.given.listen = vec![(ports, true)];
    judge.asks =
        vec![("network.listen".into(), Request { ports: vec![ports], ..asks(Need::Required) })];
    let outside = bind(9000).status(Kernel::OutOfRange.status(0));
    says(&mut judge, &outside, "network.listen", "listen on port 9000");
    // Its first slot holds another range than the port's.
    assert_eq!(refused(&mut judge, &bind(8080).status(Kernel::OutOfRange.status(0))), None);
    assert_eq!(judge.hear(&bind(8080).record()), Some(Said::Used(vec!["network.listen"])));
    assert_eq!(judge.hear(&bind(0).record()), None);
}

#[test]
fn memory_to_write_and_run_and_a_serial_port_have_their_permissions() {
    let mut judge = judge(Path::new("/nowhere"));
    let map = Call::new(address_space::MAP_ANONYMOUS, 3, &[0, 4096, 7, 0], &[]);
    let map = map.status(Kernel::InvalidArgument.status(2));
    says(&mut judge, &map, "memory.jit", "make memory that is writable and executable");
    let port = judge.place_at(Path::new("/devices/ttyUSB0"), true);
    assert_eq!(port, Some(("devices.serial", "open /devices/ttyUSB0".into(), false)));
    assert_eq!(judge.place_at(Path::new("/devices/ttyS0"), true), None);
    let volume = judge.place_at(Path::new("/volumes/stick/a/b"), false);
    assert_eq!(volume, Some(("files.volumes", "read /volumes/stick".into(), false)));
    let shared = judge.place_at(Path::new("/shared/team/plan"), true);
    assert_eq!(shared, Some(("files.shared", "change /shared/team".into(), false)));
}

#[test]
fn a_notification_is_said_only_where_notifyd_would_have_taken_it() {
    let mut judge = judge(Path::new("/nowhere"));
    let notify = || connect_socket("system/live/notify/socket");
    let lost = notify().status(not_found());
    // Where every socket's folder is outside.
    let all_are_at = |judge: &mut Judge, place| {
        for row in &mut judge.table {
            for opens in &mut row.refused {
                if let Opens::Socket { outside, .. } = opens {
                    *outside = place;
                }
            }
        }
    };
    all_are_at(&mut judge, "/nowhere");
    assert_eq!(refused(&mut judge, &lost), None);
    all_are_at(&mut judge, "/");
    says(&mut judge, &lost, "notifications", "1 notification not shown");
    judge.given.names = vec!["notifications".into(), "display".into()];
    assert_eq!(refused(&mut judge, &lost), None);
    assert_eq!(judge.hear(&notify().record()), Some(Said::Used(vec!["notifications"])));
    let desktop = connect_socket("system/live/desktop/wayland-0");
    assert_eq!(judge.hear(&desktop.record()), Some(Said::Used(vec!["display"])));
}

#[test]
fn an_app_that_may_reach_near_and_far_uses_what_the_address_says() {
    let mut judge = judge(Path::new("/nowhere"));
    judge.given.names = vec!["network.outbound".into(), "network.local".into()];
    (judge.given.outbound, judge.given.local) = (true, true);
    let mut used = |ip: [u8; 4], port: u16| judge.hear(&connect(ip, port).record());
    assert_eq!(used([192, 0, 2, 1], 443), Some(Said::Used(vec!["network.outbound"])));
    let both = Some(Said::Used(vec!["network.outbound", "network.local"]));
    assert_eq!(used([192, 168, 1, 9], 445), both);
    assert_eq!(used([127, 0, 0, 1], 8080), Some(Said::Used(vec!["network.outbound"])));
    assert_eq!(used([127, 0, 0, 53], 53), None);
    // A connection on its way went through.
    let waiting = connect([192, 0, 2, 1], 443).status(Kernel::InProgress.status(0));
    assert!(matches!(judge.hear(&waiting.record()), Some(Said::Used(_))));
}

#[test]
fn what_is_said_of_a_path_is_short_and_has_no_control_character() {
    assert_eq!(plain(Path::new("a\u{1b}[31mb\n")), "a\u{fffd}[31mb\u{fffd}");
    assert_eq!(plain(Path::new(&"é".repeat(500))).chars().count(), SHOWN_MOST + 1);
}
