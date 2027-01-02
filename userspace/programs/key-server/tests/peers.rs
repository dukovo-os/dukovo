// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Both halves against the programs whose protocol this is: Tang's server,
//! run for each request as its socket unit runs it, and Clevis. They are
//! GPL programs that only these tests run. Where they are missing the
//! comparison with them is left out, but not in CI.

#![forbid(unsafe_code)]

use std::io::{Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use key_server::http::{read_request, write_reply};
use key_server::{Advertisement, Binding, Keys, Place, Request, answer};
use serde_json::{Value, json};

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const WAIT: Duration = Duration::from_secs(10);

/// Whether Tang and Clevis are here to compare with.
fn peers_are_here() -> bool {
    let found = ["/usr/libexec/tangd", "/usr/bin/clevis", "/usr/bin/jose"]
        .iter()
        .all(|program| Path::new(program).exists());
    assert!(found || std::env::var_os("CI").is_none(), "tang, clevis and jose are not installed");
    if !found {
        eprintln!("tang, clevis or jose is not installed: the comparison is left out");
    }
    found
}

/// An empty folder of this test's.
fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("key-server-peers-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// What `program` writes, given `input`.
fn run(program: &str, args: &[&str], input: &[u8]) -> Vec<u8> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("{program}: {err}"));
    child.stdin.take().unwrap().write_all(input).unwrap();
    let mut output = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut output).unwrap();
    assert!(child.wait().unwrap().success(), "{program} {args:?}");
    output
}

/// Tang over the keys in `folder`, on a port of its own until the test ends.
fn tang(folder: &Path) -> Place {
    let listener = TcpListener::bind((HERE, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let folder = folder.to_owned();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = OwnedFd::from(stream.unwrap());
            Command::new("/usr/libexec/tangd")
                .arg(&folder)
                .stdin(stream.try_clone().unwrap())
                .stdout(stream)
                .stderr(Stdio::null())
                .status()
                .unwrap();
        }
    });
    Place::of(&format!("http://127.0.0.1:{port}")).unwrap()
}

/// This crate's server over the keys in `folder`.
fn ours(folder: &Path) -> Place {
    let listener = TcpListener::bind((HERE, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let folder = folder.to_owned();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let keys = Keys::open(&folder).unwrap();
            let asked = read_request(&mut stream, WAIT).unwrap();
            write_reply(&mut stream, &answer(&keys, &asked), WAIT).unwrap();
        }
    });
    Place::of(&format!("http://127.0.0.1:{port}")).unwrap()
}

/// Asks the server at `place`.
fn asks(place: &Place) -> impl Fn(&Request) -> Result<Vec<u8>, key_server::Error> + '_ {
    |request| place.ask(HERE, request, WAIT)
}

/// The JSON form of a secret that Clevis encrypted, as its token has it.
fn from_compact(compact: &[u8]) -> Value {
    let text = String::from_utf8(compact.to_vec()).unwrap();
    let parts: Vec<&str> = text.trim().split('.').collect();
    let [protected, key, iv, ciphertext, tag] = parts[..] else { panic!("{text}") };
    json!({
        "protected": protected, "encrypted_key": key, "iv": iv,
        "ciphertext": ciphertext, "tag": tag,
    })
}

#[test]
fn our_client_and_clevis_open_each_other_s_with_tang() {
    if !peers_are_here() {
        return;
    }
    let folder = folder("tang");
    // Tang reads a folder of keys made here.
    Keys::open(&folder).unwrap().make().unwrap();
    both_ways(&tang(&folder));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn our_client_and_clevis_open_each_other_s_with_our_server() {
    if !peers_are_here() {
        return;
    }
    let folder = folder("ours");
    // And keys that Tang made are read here.
    run("/usr/libexec/tangd-keygen", &[folder.to_str().unwrap()], b"");
    let mut keys = Keys::open(&folder).unwrap();
    assert!(keys.refused.is_empty() && !keys.make().unwrap(), "{:?}", keys.refused);
    both_ways(&ours(&folder));
    std::fs::remove_dir_all(folder).unwrap();
}

/// A secret bound here opens with Clevis, and one that Clevis bound opens
/// here, both with the server at `place`.
fn both_ways(place: &Place) {
    let message = asks(place)(&Advertisement::request(None)).unwrap();
    let advertisement = Advertisement::read(&message).unwrap();
    let thumbprint = advertisement.thumbprints().remove(0);
    let named = asks(place)(&Advertisement::request(Some(&thumbprint))).unwrap();
    assert_eq!(Advertisement::read(&named).unwrap().thumbprints(), [thumbprint.as_str()]);

    let binding = advertisement.bind(&place.url(), b"bound here").unwrap();
    assert_eq!(binding.recover(asks(place)).unwrap()[..], b"bound here"[..]);
    assert!(binding.newer(asks(place)).unwrap().is_none());
    let token = binding.token(1);
    // As `clevis luks unlock` does it.
    let compact = run("jose", &["jwe", "fmt", "-i-", "-c"], token["jwe"].to_string().as_bytes());
    assert_eq!(run("clevis", &["decrypt"], &compact), b"bound here");

    let config = json!({ "url": place.url(), "thp": thumbprint }).to_string();
    let compact = run("clevis", &["encrypt", "tang", &config], b"bound by Clevis");
    let token = json!({ "type": "clevis", "keyslots": ["1"], "jwe": from_compact(&compact) });
    let binding = Binding::read(&token).unwrap().unwrap();
    assert_eq!(binding.recover(asks(place)).unwrap()[..], b"bound by Clevis"[..]);
    assert!(binding.newer(asks(place)).unwrap().is_none());
}
