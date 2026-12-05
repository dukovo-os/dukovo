// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The server's life as the host runs it: the command line, the start, a
//! reload with its answers, and the end, with the sockets of the network
//! space left out (`server.rs` serves on loopback sockets).

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sysapi::fs::{Lock, lock};

use super::files::Network;
use super::server::Bound;
use super::*;

fn read(items: &[&str]) -> Result<Action, Fail> {
    action(&mut Args::new("hull-dns", items.iter().map(OsString::from).collect()))
}

#[test]
fn the_command_line_is_the_config_folder_the_network_and_two_switches() {
    assert_eq!(
        read(&["--config", "/run/n/aardvark-dns", "-f"]).unwrap(),
        Action::Run {
            config: "/run/n/aardvark-dns".into(),
            network: None,
            foreground: true,
            resolver: RESOLVER
        }
    );
    assert_eq!(
        read(&["-c", "/x", "--network", "lab", "--resolver", "10.0.0.1:5353"]).unwrap(),
        Action::Run {
            config: "/x".into(),
            network: Some("lab".into()),
            foreground: false,
            resolver: "10.0.0.1:5353".parse().unwrap()
        }
    );
    assert_eq!(read(&["--version"]).unwrap(), Action::Version);
}

#[test]
fn a_mistake_in_the_command_line_is_told() {
    assert!(read(&[]).unwrap_err().message.contains("--config is needed"));
    assert!(read(&["--config", "/x", "--resolver", "nowhere"]).is_err());
    assert!(read(&["--config", "/x", "--port", "53"]).is_err());
    assert!(read(&["--config", "/x", "--network"]).is_err());
}

/// A segment's name with its IPv4 prefix bytes, as the binder was given them.
type Recorded = (String, Vec<u8>);

/// A binder that makes no socket and records the segments it was asked
/// for, with their prefixes; the segments in `refuse` are refused.
struct Fake {
    bound: Arc<Mutex<Vec<Recorded>>>,
    refuse: Vec<&'static str>,
}

impl Binder for Fake {
    fn bind(&mut self, network: &Network) -> io::Result<server::Bound> {
        if self.refuse.contains(&network.segment.as_str()) {
            return Err(io::Error::other("the segment has a name server already"));
        }
        let prefixes = network.prefixes().map_err(io::Error::other)?;
        self.bound.lock().unwrap().push((network.segment.clone(), prefixes.v4));
        Ok(Bound { udp: Vec::new(), tcp: Vec::new(), kept: Box::new(()) })
    }
}

fn folder(name: &str) -> Directory {
    let path = std::env::temp_dir().join(format!("hull-dns-run-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(path.join(".segments")).unwrap();
    Directory::new(path)
}

/// A network with one container, as `hull-network` writes it.
fn put(directory: &Directory, name: &str, segment: &str, third: u8) {
    let path = directory.path();
    fs::write(path.join(".segments").join(name), format!("{segment}\n10.89.{third}.0/24\n"))
        .unwrap();
    fs::write(path.join(name), format!("10.89.{third}.1\nab12 10.89.{third}.2  web\n")).unwrap();
}

fn relay() -> Relay {
    Relay { resolver: RESOLVER, port: server::PORT, total: Duration::from_millis(200) }
}

fn start(
    directory: &Directory,
    network: Option<&str>,
    refuse: &[&'static str],
) -> Result<Daemon<Fake>, String> {
    let binder = Fake { bound: Arc::default(), refuse: refuse.to_vec() };
    Daemon::start(directory, network, relay(), binder)
}

fn served(daemon: &Daemon<Fake>) -> Vec<&str> {
    daemon.servers.names()
}

#[test]
fn a_network_that_cannot_be_served_fails_the_start_only_if_it_is_the_one_being_set_up() {
    let directory = folder("start");
    put(&directory, "lab", "podman1", 1);
    put(&directory, "blue", "podman2", 2);
    let why = start(&directory, Some("lab"), &["podman1"]).err().unwrap();
    assert!(why.contains("network lab is not served on segment podman1"), "{why}");
    assert!(why.contains("name server already"), "{why}");
    // The start that failed leaves no server behind.
    assert_eq!(control::running(&directory).unwrap(), None);
    assert!(!directory.path().join(PID_FILE).exists());
    let daemon = start(&directory, Some("blue"), &["podman1"]).unwrap();
    assert_eq!(served(&daemon), ["blue"]);
    daemon.finish(None);
    let daemon = start(&directory, None, &["podman1"]).unwrap();
    assert_eq!(served(&daemon), ["blue"]);
    daemon.finish(None);
    fs::remove_dir_all(directory.path()).unwrap();
}

#[test]
fn the_segment_is_opened_with_the_prefixes_the_file_names() {
    let directory = folder("prefixes");
    put(&directory, "lab", "podman1", 7);
    let bound = Arc::new(Mutex::new(Vec::new()));
    let binder = Fake { bound: bound.clone(), refuse: Vec::new() };
    Daemon::start(&directory, Some("lab"), relay(), binder).unwrap().finish(None);
    assert_eq!(*bound.lock().unwrap(), [("podman1".to_string(), vec![10, 89, 7, 0, 24])]);
    // A file whose gateway is not the first host of its prefix is refused,
    // and its network is not served.
    fs::write(directory.path().join("lab"), "10.89.7.9\nab12 10.89.7.2  web\n").unwrap();
    let why = start(&directory, Some("lab"), &[]).err().unwrap();
    assert!(why.contains("not the first hosts of the prefixes 10.89.7.0/24"), "{why}");
    fs::remove_dir_all(directory.path()).unwrap();
}

#[test]
fn a_second_server_for_the_folder_is_refused() {
    let directory = folder("twice");
    put(&directory, "lab", "podman1", 1);
    let first = start(&directory, None, &[]).unwrap();
    let why = start(&directory, None, &[]).err().unwrap();
    assert!(why.contains("a name server runs for"), "{why}");
    // The refused start left the first one's pid file as it was.
    assert_eq!(control::running(&directory).unwrap(), Some(std::process::id().cast_signed()));
    first.finish(None);
    fs::remove_dir_all(directory.path()).unwrap();
}

#[test]
fn a_reload_answers_each_request_and_fails_only_for_the_network_that_cannot_be_served() {
    let directory = folder("answers");
    put(&directory, "blue", "podman2", 2);
    let mut daemon = start(&directory, None, &["podman1"]).unwrap();
    // A network that was put on the folder since, which cannot be served,
    // and two processes that changed one network each.
    put(&directory, "lab", "podman1", 1);
    fs::write(directory.path().join(".reload-111"), "lab").unwrap();
    fs::write(directory.path().join(".reload-222"), "blue").unwrap();
    assert!(matches!(daemon.reload(), Next::Serve));
    let reply = |pid: u32| fs::read_to_string(directory.path().join(format!(".reply-{pid}")));
    let lab = reply(111).unwrap();
    assert!(lab.contains("network lab is not served on segment podman1"), "{lab}");
    assert_eq!(reply(222).unwrap(), "");
    assert!(directory.requests().unwrap().is_empty());
    assert_eq!(served(&daemon), ["blue"]);
    daemon.finish(None);
    fs::remove_dir_all(directory.path()).unwrap();
}

/// Whether the folder's lock is held: a try for it that fails.
fn lock_is_held(directory: &Directory) -> bool {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.path().join(".lock"))
        .unwrap();
    lock(&file, Lock::Exclusive, false).is_err()
}

#[test]
fn a_reload_that_finds_no_container_ends_the_server_with_the_lock_held_until_it_has() {
    let directory = folder("idle");
    put(&directory, "lab", "podman1", 1);
    let mut daemon = start(&directory, None, &[]).unwrap();
    assert!(matches!(daemon.reload(), Next::Serve));
    assert_eq!(served(&daemon), ["lab"]);
    directory.remove("lab", "ab12").unwrap();
    let Next::Stop(held) = daemon.reload() else { panic!("a server with no container goes on") };
    // The pid file is the server's, and the folder is locked, until it ends.
    assert!(control::running(&directory).unwrap().is_some());
    assert!(lock_is_held(&directory));
    daemon.finish(Some(held));
    assert_eq!(control::running(&directory).unwrap(), None);
    assert!(!directory.path().join(PID_FILE).exists());
    assert!(!lock_is_held(&directory));
    fs::remove_dir_all(directory.path()).unwrap();
}

#[test]
fn a_container_put_while_the_server_decides_to_end_keeps_it_serving() {
    let directory = folder("race");
    put(&directory, "lab", "podman1", 1);
    let mut daemon = start(&directory, None, &[]).unwrap();
    directory.remove("lab", "ab12").unwrap();
    // A process puts a container on the network: it holds the lock, so the
    // server that finds the folder empty waits for it.
    let writer = directory.lock().unwrap();
    let handle = std::thread::spawn(move || {
        let ends = matches!(daemon.reload(), Next::Stop(_));
        (daemon, ends)
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(!handle.is_finished(), "the server decides without the lock");
    put(&directory, "lab", "podman1", 1);
    drop(writer);
    let (mut daemon, ends) = handle.join().unwrap();
    assert!(!ends, "the server ended with a container on its network");
    // The signal that process sends makes the next reload serve it.
    assert!(matches!(daemon.reload(), Next::Serve));
    assert_eq!(served(&daemon), ["lab"]);
    daemon.finish(None);
    fs::remove_dir_all(directory.path()).unwrap();
}
