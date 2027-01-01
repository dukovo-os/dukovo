// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests plug in, who is at the computer, and the programs that
//! ask.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use keysd::client::Client;
use keysd::protocol::{CardState, Done, KeyId, Line, No, Person, Request, Why};
use radix_abi::process::LoginKind;
use security_key::hid::{REPORT, Reports};
use sha2::{Digest as _, Sha256};
use smart_card::ccid::{Pipe, SlotChange, slot_change};
use sysapi::fd;
use virtual_key::{Options, VirtualKey};
use zeroize::Zeroizing;

use crate::daemon::bus::{Bus, KeyLink, Kind, Plugged, ReaderLink};
use crate::daemon::connection::Times;
use crate::daemon::people::{People, Present, Seat, Who};
use crate::daemon::server::Server;
use crate::daemon::worker::{Around, lock};

/// Long enough that what a test waits for has come, or never does.
const LONG: Duration = Duration::from_secs(20);

pub const ALICE: u32 = 1000;
pub const BOB: u32 = 1001;

/// What a key does about a touch.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Finger {
    /// It is touched as soon as it asks.
    Ready,
    /// Nobody touches it.
    Away,
}

struct Inside {
    key: VirtualKey,
    finger: Finger,
    unplugged: bool,
    /// Whether it takes reports and never answers.
    silent: bool,
    /// Whether the card is out of the reader.
    card_out: bool,
    /// How often the card lost its power.
    powered_off: usize,
    reports: VecDeque<[u8; REPORT]>,
    messages: VecDeque<Vec<u8>>,
    slot: VecDeque<Vec<u8>>,
}

/// A key or a card reader in software.
pub struct Fake {
    inside: Mutex<Inside>,
    changed: Condvar,
    /// A pipe that holds a byte for each report or word on the slot.
    ready: (OwnedFd, OwnedFd),
}

impl Fake {
    pub fn new(options: Options) -> Arc<Fake> {
        let ready = fd::pipe().unwrap();
        fd::set_nonblocking(&ready.0, true).unwrap();
        let inside = Inside {
            key: VirtualKey::new(options),
            finger: Finger::Ready,
            unplugged: false,
            silent: false,
            card_out: false,
            powered_off: 0,
            reports: VecDeque::new(),
            messages: VecDeque::new(),
            slot: VecDeque::new(),
        };
        Arc::new(Fake { inside: Mutex::new(inside), changed: Condvar::new(), ready })
    }

    fn with<T>(&self, act: impl FnOnce(&mut Inside) -> T) -> T {
        let done = act(&mut lock(&self.inside));
        self.changed.notify_all();
        done
    }

    /// Has one more thing to read.
    fn tell(&self) {
        fd::write(&self.ready.1, &[1]).unwrap();
    }

    fn heard(&self) {
        let _ = fd::read(&self.ready.0, &mut [0]);
    }

    pub fn finger(&self, finger: Finger) {
        self.with(|inside| inside.finger = finger);
    }

    pub fn silent(&self) {
        self.with(|inside| inside.silent = true);
    }

    /// Waits until the key blinks, or no longer does.
    pub fn until_it_blinks(&self, blinks: bool) {
        let inside = lock(&self.inside);
        let waited = self
            .changed
            .wait_timeout_while(inside, LONG, |inside| inside.key.wants_touch() != blinks);
        assert!(!waited.unwrap().1.timed_out(), "it {}blinks", if blinks { "never " } else { "" });
    }

    pub fn power_cuts(&self) -> usize {
        lock(&self.inside).powered_off
    }

    /// Takes the card out of the reader, or puts it in.
    pub fn card_out(&self, out: bool) {
        self.with(|inside| {
            inside.card_out = out;
            inside.key.replug();
            inside.slot.push_back(vec![0x50, if out { 2 } else { 3 }]);
            self.tell();
        });
    }

    fn unplug(&self) {
        self.with(|inside| inside.unplugged = true);
        self.tell();
    }

    /// Makes it fit to be plugged in again.
    pub fn replug(&self) {
        self.with(|inside| {
            inside.key.replug();
            inside.unplugged = false;
            inside.reports.clear();
            inside.messages.clear();
            inside.slot.clear();
        });
        while fd::read(&self.ready.0, &mut [0; 64]).is_ok_and(|count| count > 0) {}
    }

    fn take_reports(&self, inside: &mut Inside) {
        while let Some(report) = inside.key.report_to_host() {
            inside.reports.push_back(report);
            self.tell();
        }
    }
}

fn unplugged() -> io::Error {
    io::Error::from_raw_os_error(libc::ENXIO)
}

/// An open file of a fake.
struct Link(Arc<Fake>);

impl AsFd for Link {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.ready.0.as_fd()
    }
}

impl Reports for Link {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        self.0.with(|inside| {
            if inside.unplugged {
                return Err(unplugged());
            }
            if !inside.silent {
                inside.key.report_from_host(report);
                if inside.key.wants_touch() {
                    // Long enough that the key says what it waits for.
                    inside.key.tick(100);
                    if inside.finger == Finger::Ready {
                        inside.key.touch();
                    }
                }
                self.0.take_reports(inside);
            }
            Ok(())
        })
    }

    /// As keysd calls it, which waits by the descriptor.
    fn receive(&mut self, _until: Instant) -> io::Result<Option<[u8; REPORT]>> {
        let report = self.0.with(|inside| {
            if inside.unplugged { Err(unplugged()) } else { Ok(inside.reports.pop_front()) }
        })?;
        if report.is_some() {
            self.0.heard();
        }
        Ok(report)
    }
}

impl Pipe for Link {
    fn write(&mut self, message: &[u8]) -> io::Result<()> {
        self.0.with(|inside| {
            if inside.unplugged {
                return Err(unplugged());
            }
            inside.powered_off += usize::from(message[0] == 0x63);
            if inside.card_out {
                // Done, and no card is there.
                inside.messages.push_back(vec![0x81, 0, 0, 0, 0, 0, message[6], 2, 0, 0]);
            } else {
                inside.key.card_from_host(message);
                inside.messages.extend(std::iter::from_fn(|| inside.key.card_to_host()));
            }
            Ok(())
        })
    }

    fn read(&mut self, into: &mut [u8], _until: Instant) -> io::Result<usize> {
        let message = self.0.with(|inside| inside.messages.pop_front());
        let message = message.ok_or(io::ErrorKind::TimedOut)?;
        into[..message.len()].copy_from_slice(&message);
        Ok(message.len())
    }
}

impl ReaderLink for Link {
    fn slot_change(&mut self) -> io::Result<Option<SlotChange>> {
        let mut latest = None;
        while let Some(packet) = self.0.with(|inside| inside.slot.pop_front()) {
            self.0.heard();
            latest = slot_change(&packet);
        }
        if lock(&self.0.inside).unplugged { Err(unplugged()) } else { Ok(latest) }
    }
}

/// The USB ports.
#[derive(Default)]
struct Ports {
    plugged: Mutex<BTreeMap<String, (Plugged, Arc<Fake>)>>,
    files: AtomicU64,
}

impl Ports {
    fn fake(&self, name: &str) -> io::Result<Arc<Fake>> {
        let plugged = lock(&self.plugged);
        plugged.get(name).map(|(_, fake)| Arc::clone(fake)).ok_or_else(unplugged)
    }
}

impl Bus for Ports {
    fn list(&self) -> io::Result<Vec<Plugged>> {
        Ok(lock(&self.plugged).values().map(|(plugged, _)| plugged.clone()).collect())
    }

    fn open_key(&self, name: &str) -> io::Result<Box<dyn KeyLink>> {
        Ok(Box::new(Link(self.fake(name)?)))
    }

    fn open_reader(&self, name: &str) -> io::Result<(Box<dyn ReaderLink>, Vec<u8>)> {
        let fake = self.fake(name)?;
        let whole = lock(&fake.inside).key.configuration_descriptor();
        let at = whole.windows(2).position(|pair| pair == [54, 0x21]).unwrap();
        Ok((Box::new(Link(fake)), whole[at..at + 54].to_vec()))
    }
}

/// The people: at the screen as in the daemon itself, and at consoles each
/// of which is a pipe that closes as its session ends.
#[derive(Default)]
struct Crowd {
    present: Present,
    consoles: Mutex<BTreeMap<u32, (OwnedFd, OwnedFd)>>,
}

impl People for Crowd {
    fn at_screen(&self) -> Option<u32> {
        self.present.at_screen()
    }

    fn seat(&self, who: &Who) -> Option<Seat> {
        if who.kind != Some(LoginKind::Console) {
            return self.present.seat(who);
        }
        let consoles = lock(&self.consoles);
        Some(Seat::Console(consoles.get(&who.user)?.0.try_clone().unwrap()))
    }
}

/// A computer with keysd.
pub struct World {
    ports: Arc<Ports>,
    crowd: Arc<Crowd>,
    pub server: Arc<Server>,
}

impl World {
    /// One with Alice at its screen and nothing plugged in.
    pub fn new() -> World {
        World::with_times(Times {
            insert: Duration::from_millis(400),
            turn: Duration::from_millis(400),
            turn_of_touch: Duration::from_millis(400),
            look: Duration::from_secs(2),
            again: Duration::ZERO,
        })
    }

    pub fn with_times(times: Times) -> World {
        let (ports, crowd) = (Arc::<Ports>::default(), Arc::<Crowd>::default());
        crowd.present.front(Some(ALICE));
        let around = Around { bus: ports.clone(), people: crowd.clone() };
        World { ports, crowd, server: Server::new(around, times) }
    }

    /// Plugs `fake` in as `name`.
    pub fn plug(&self, name: &str, fake: &Arc<Fake>) {
        let kind = if name.starts_with("fido") { Kind::Key } else { Kind::Reader };
        let file = self.ports.files.fetch_add(1, Ordering::SeqCst);
        let plugged = Plugged { name: name.into(), kind, file };
        lock(&self.ports.plugged).insert(name.into(), (plugged, Arc::clone(fake)));
        self.server.look();
    }

    pub fn unplug(&self, name: &str) {
        let (_, fake) = lock(&self.ports.plugged).remove(name).unwrap();
        fake.unplug();
        self.server.look();
    }

    /// Plugs in a card of its own, in a reader named `card0`.
    pub fn card(&self) -> Arc<Fake> {
        let fake = Fake::new(Options { fido: false, signature_key: true, ..Options::default() });
        self.plug("card0", &fake);
        fake
    }

    /// Plugs in a security key with the PIN `1234`.
    pub fn key(&self, name: &str) -> Arc<Fake> {
        let fake = Fake::new(Options { card: false, pin: Some("1234"), ..Options::default() });
        self.plug(name, &fake);
        fake
    }

    /// Has `user` be at the screen, as sessiond would.
    pub fn at_screen(&self, user: Option<u32>) {
        self.crowd.present.front(user);
        self.server.people_changed();
    }

    pub fn sign_in_at_console(&self, user: u32) {
        lock(&self.crowd.consoles).insert(user, fd::pipe().unwrap());
    }

    pub fn sign_out_of_console(&self, user: u32) {
        lock(&self.crowd.consoles).remove(&user);
    }

    /// A program of `user`'s in a session of `kind`.
    pub fn program(&self, user: u32, kind: LoginKind) -> Program {
        let (ours, theirs) = UnixStream::pair().unwrap();
        self.server.take(theirs, Who { user, process: 50, login: 40, kind: Some(kind) });
        Program(Client::on(ours))
    }

    pub fn alice(&self) -> Program {
        self.program(ALICE, LoginKind::Screen)
    }

    pub fn root(&self) -> Program {
        self.program(0, LoginKind::None)
    }

    /// Waits until the reader `card0` is in `state` for Alice's agent.
    pub fn until_card_is(&self, state: CardState) {
        let line = Line::Card { name: "card0".into(), state };
        let started = Instant::now();
        // An agent is in no session, so that it may ask whoever is there.
        while !self.program(ALICE, LoginKind::None).list().contains(&line) {
            assert!(started.elapsed() < LONG, "the card is never {state:?}");
            std::thread::yield_now();
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.server.stop();
    }
}

/// A program that is connected.
pub struct Program(Client);

impl Program {
    /// What came of `request`, with the lines before the end.
    pub fn ask(&mut self, request: &Request) -> (Vec<Line>, Result<Done, No>) {
        let mut lines = Vec::new();
        let end = self.0.ask(request, &mut |line| lines.push(line));
        (lines, end)
    }

    /// Why `request` was refused.
    pub fn refused(&mut self, request: &Request) -> Why {
        match self.ask(request).1 {
            Ok(_) => panic!("it was done"),
            Err(no) => no.why,
        }
    }

    /// Asks `request`, which is done and gives nothing.
    pub fn done(&mut self, request: &Request) {
        if let Err(no) = self.ask(request).1 {
            panic!("{no:?}");
        }
    }

    pub fn list(&mut self) -> Vec<Line> {
        self.0.lines(&Request::List).unwrap()
    }

    pub fn unlock(&mut self, pin: &str) -> Result<(), No> {
        self.ask(&Request::Unlock { pin: secret(pin) }).1.map(drop)
    }

    /// The names of the card's keys, by their slots.
    pub fn card_keys(&mut self) -> BTreeMap<String, KeyId> {
        let lines = self.0.lines(&Request::CardKeys).unwrap();
        let keys = lines.into_iter().map(|line| match line {
            Line::Key { slot, public, .. } => (slot, Sha256::digest(public).into()),
            other => panic!("{other:?}"),
        });
        keys.collect()
    }

    /// Signs a digest with the key `id`.
    pub fn sign(&mut self, id: KeyId, pin: Option<&str>) -> Result<Vec<u8>, No> {
        let request = Request::Sign { key: id, input: vec![7; 32], pin: pin.map(secret) };
        match self.ask(&request).1? {
            Done::Signed(signature) => Ok(signature),
            _ => panic!("no signature"),
        }
    }
}

pub fn secret(pin: &str) -> Zeroizing<String> {
    Zeroizing::new(pin.to_owned())
}

pub fn make(pin: &str) -> Request {
    Request::Make {
        rp: "dukovo:test".into(),
        user: (vec![1, 2, 3], "alice".into()),
        hash: [7; 32],
        person: Person::Pin(secret(pin)),
        exclude: Vec::new(),
    }
}

pub fn assert(pin: &str, allow: &[Vec<u8>]) -> Request {
    Request::Assert {
        rp: "dukovo:test".into(),
        hash: [8; 32],
        person: Person::Pin(secret(pin)),
        salt: None,
        allow: allow.to_vec(),
    }
}
