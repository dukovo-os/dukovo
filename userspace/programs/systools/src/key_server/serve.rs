// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `key-server --serve`: a thread for each connection, which are few and
//! short. Anybody on the network may ask, so the number of connections, their
//! time and the log are bounded.
//!
//! The keys are read again when the folder's key files change, which is how
//! `rotate` and `forget` reach the running server. When each key was last
//! asked for is kept in memory and in `uses`, written at most once a minute:
//! losing it costs nothing but what `status` shows.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use key_server::{Keys, Reply, Request, answer, http};
use serde::{Deserialize, Serialize};

use super::{FOLDER, PORT, port_asked, prepare, write_private};
use crate::args::Args;
use crate::util::{self, Fail, fail};

/// Connections answered at once; more are closed at once.
const AT_ONCE: usize = 32;
/// Of those, from one address, so that one computer cannot shut out the rest.
const FROM_ONE: usize = 4;
/// What a client has in all to ask and to be answered.
const TIME: Duration = Duration::from_secs(10);
/// The least time between two log lines about one address.
const LOG_GAP: Duration = Duration::from_secs(1);
/// The most addresses whose last log line is remembered.
const LOGGED_MAX: usize = 1024;
/// How often `uses` is written at most.
const WRITE_GAP: Duration = Duration::from_secs(60);
/// The name of the file of the uses, in the keys' folder.
const USES: &str = "uses";

/// When a key was last asked for, and how often today.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Used {
    /// Seconds since 1970.
    pub last: u64,
    /// The day of `today`, in days since 1970 in UTC.
    day: u64,
    today: u32,
}

impl Used {
    /// How many times it was asked for on the day of `now`.
    pub fn today(&self, now: u64) -> u32 {
        if self.day == now / 86400 { self.today } else { 0 }
    }

    fn count(&mut self, now: u64) {
        self.today = self.today(now).saturating_add(1);
        self.day = now / 86400;
        self.last = now;
    }
}

/// The uses by the thumbprint of the key.
pub type Uses = BTreeMap<String, Used>;

/// The uses that `folder` keeps; none if the file is not there or torn.
pub fn read_uses(folder: &Path) -> Uses {
    let text = fs::read(folder.join(USES)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

/// Seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// The connections that are open.
#[derive(Default)]
struct Open {
    all: usize,
    of: HashMap<IpAddr, usize>,
}

impl Open {
    /// Counts one more from `address`, if the limits let it in.
    fn admit(&mut self, address: IpAddr) -> bool {
        let of = self.of.get(&address).copied().unwrap_or(0);
        if self.all >= AT_ONCE || of >= FROM_ONE {
            return false;
        }
        self.all += 1;
        self.of.insert(address, of + 1);
        true
    }

    fn leave(&mut self, address: IpAddr) {
        self.all -= 1;
        if let Some(of) = self.of.get_mut(&address) {
            *of -= 1;
            if *of == 0 {
                self.of.remove(&address);
            }
        }
    }
}

/// A connection that [`Open`] counts, until this is dropped: also when its
/// thread panics or never starts.
struct Counted {
    server: Arc<Server>,
    address: IpAddr,
}

impl Drop for Counted {
    fn drop(&mut self) {
        lock(&self.server.open).leave(self.address);
    }
}

/// What the threads share.
struct Server {
    folder: PathBuf,
    open: Mutex<Open>,
    /// The keys, with the names of the files they were read from.
    keys: Mutex<(Vec<OsString>, Arc<Keys>)>,
    uses: Mutex<Kept>,
    logged: Mutex<HashMap<IpAddr, Instant>>,
}

/// The uses in memory, and what of them is on disk.
struct Kept {
    uses: Uses,
    changed: bool,
    written: Option<Instant>,
}

/// A thread that panics leaves nothing half done that the next would trip on.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The key files of `folder`, by name.
fn key_files(folder: &Path) -> Vec<OsString> {
    let entries = fs::read_dir(folder).into_iter().flatten().filter_map(Result::ok);
    let mut names: Vec<OsString> = entries
        .map(|entry| entry.file_name())
        .filter(|name| name.as_encoded_bytes().ends_with(b".jwk"))
        .collect();
    names.sort();
    names
}

impl Server {
    fn new(folder: &Path, keys: Keys) -> Server {
        let kept = Kept { uses: read_uses(folder), changed: false, written: None };
        Server {
            folder: folder.to_owned(),
            open: Mutex::default(),
            keys: Mutex::new((key_files(folder), Arc::new(keys))),
            uses: Mutex::new(kept),
            logged: Mutex::default(),
        }
    }

    /// The keys as the folder holds them now.
    fn keys(&self) -> Arc<Keys> {
        let names = key_files(&self.folder);
        let mut held = lock(&self.keys);
        if held.0 != names {
            match Keys::open(&self.folder) {
                Ok(keys) => *held = (names, Arc::new(keys)),
                Err(why) => println!("key-server: cannot read the keys again: {why}"),
            }
        }
        Arc::clone(&held.1)
    }

    /// Notes that `address` was helped with the key `name`: counts it, and
    /// answers the line to log, unless one for the address was just logged.
    fn note(&self, address: IpAddr, name: &str) -> Option<String> {
        {
            let mut kept = lock(&self.uses);
            kept.uses.entry(name.to_owned()).or_default().count(now());
            kept.changed = true;
        }
        self.write_uses();
        self.may_log(address)
            .then(|| format!("key-server: gave {address} its answer for the key {name}"))
    }

    /// Whether a line about `address` may be logged now, as none just was.
    fn may_log(&self, address: IpAddr) -> bool {
        let mut logged = lock(&self.logged);
        let at = Instant::now();
        if logged.get(&address).is_some_and(|before| at.duration_since(*before) < LOG_GAP) {
            return false;
        }
        if logged.len() >= LOGGED_MAX {
            logged.retain(|_, before| at.duration_since(*before) < LOG_GAP);
        }
        logged.insert(address, at);
        true
    }

    /// Writes `uses` if it changed and was not just written.
    fn write_uses(&self) {
        let mut kept = lock(&self.uses);
        if !kept.changed || kept.written.is_some_and(|at| at.elapsed() < WRITE_GAP) {
            return;
        }
        // Keys that were removed are forgotten here too.
        let keys = Arc::clone(&lock(&self.keys).1);
        let held: Vec<String> = keys.all().iter().map(|held| held.key.thumbprint()).collect();
        kept.uses.retain(|name, _| held.contains(name));
        let text = serde_json::to_string(&kept.uses).unwrap_or_default();
        kept.written = Some(Instant::now());
        match write_private(&self.folder.join(USES), &text) {
            Ok(()) => kept.changed = false,
            Err(why) => println!("key-server: cannot write when keys were used: {why}"),
        }
    }

    /// Reads one request from `stream` and answers it, within [`TIME`].
    fn talk(&self, mut stream: TcpStream, address: IpAddr) {
        let until = Instant::now() + TIME;
        let reply = match http::read_request(&mut stream, TIME) {
            Ok(request) => self.answer(&request, address),
            Err(Some(status)) => Reply { status, kind: "", body: Vec::new(), used: None },
            Err(None) => return,
        };
        let left = until.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
        // A client that is gone takes nothing; it asks again if it wants.
        let _ = http::write_reply(&mut stream, &reply, left);
    }

    fn answer(&self, request: &Request, address: IpAddr) -> Reply {
        let reply = answer(&self.keys(), request);
        if let Some(line) = reply.used.as_deref().and_then(|name| self.note(address, name)) {
            println!("{line}");
        }
        reply
    }

    /// Answers each connection to `listener` on a thread of its own, until
    /// it fails.
    fn accept(self: &Arc<Server>, listener: &TcpListener) {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                // No descriptors or memory for the moment.
                thread::sleep(Duration::from_millis(100));
                continue;
            };
            let Ok(peer) = stream.peer_addr() else { continue };
            let address = peer.ip().to_canonical();
            if !lock(&self.open).admit(address) {
                continue;
            }
            let counted = Counted { server: Arc::clone(self), address };
            let talk = move || counted.server.talk(stream, address);
            // Without a thread for it, the connection is closed.
            if let Err(why) = thread::Builder::new().spawn(talk)
                && self.may_log(address)
            {
                let why = util::strip_os_error(&why);
                println!("key-server: cannot answer {address}: no thread for it: {why}");
            }
        }
    }
}

/// `key-server --serve [--port N]`.
pub fn run(args: &mut Args) -> Result<i32, Fail> {
    let port = port_asked(args)?.unwrap_or(PORT);
    let folder = Path::new(FOLDER);
    let keys = prepare(folder)?;
    for why in &keys.refused {
        println!("key-server: a key file is left out: {why}");
    }
    let cannot = |why: &io::Error| {
        let why = util::strip_os_error(why);
        fail(format!("cannot listen on port {port}: {why}"))
    };
    let ipv4 = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).map_err(|why| cannot(&why))?;
    let server = Arc::new(Server::new(folder, keys));
    if let Ok(ipv6) = TcpListener::bind((Ipv6Addr::UNSPECIFIED, port)) {
        let server = Arc::clone(&server);
        thread::Builder::new()
            .spawn(move || server.accept(&ipv6))
            .map_err(|why| fail(format!("cannot start a thread: {why}")))?;
    }
    let writer = Arc::clone(&server);
    thread::Builder::new()
        .spawn(move || {
            loop {
                thread::sleep(WRITE_GAP);
                writer.write_uses();
            }
        })
        .map_err(|why| fail(format!("cannot start a thread: {why}")))?;
    println!("key-server: answering on port {port}");
    server.accept(&ipv4);
    Ok(0)
}

#[cfg(test)]
mod tests;
