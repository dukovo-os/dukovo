// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! ssh-agent-keyring(1): authd(8) starts it as a person, with the socket
//! that `SSH_AUTH_SOCK` names as its descriptor 3, at the first connection
//! (ADR 0987). It serves the person's own programs alone, and ends by
//! itself when nobody has used it for a while and it holds no key, or when
//! its socket is no longer the one at its path.
//!
//! The keys of a smart card (ADR 0989) are for programs at the computer
//! alone: one in a session over SSH, in the web console or in a job of this
//! person's is not told of them, as the card would work for somebody who is
//! not there.

#![forbid(unsafe_code)]

mod authd;

use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use accounts::request::{Answer, Request};
use keysd::client::Client;
use ssh_agent::agent::{Agent, Wanted};
use ssh_agent::cards::{self, CardKey};
use ssh_agent::protocol;
use sysapi::lineage::{self, LoginKind};
use zeroize::Zeroizing;

/// The most connections at once.
const CONNECTIONS_MAX: usize = 64;
/// How long it runs with no connection and no key in memory.
const IDLE: Duration = Duration::from_secs(600);
/// How often it looks whether to end.
const LOOK: Duration = Duration::from_secs(60);

/// How long keysd has to name the cards' keys: a list is not to take longer
/// for it. A card that is read for the first time is then in the next one.
const CARDS_LISTED: Duration = Duration::from_millis(900);
/// How long a card has to sign. Some wait for a touch.
const CARD_SIGNS: Duration = Duration::from_secs(60);

const HELP: &str = "Usage: ssh-agent-keyring\n\nThe SSH agent of your session, which the system \
                    starts when a program first asks it.\nAdd and list keys with ssh-add; make one \
                    with `keyring ssh new NAME`.";

#[derive(Default)]
struct State {
    agent: Agent,
    connections: usize,
    /// When the last connection closed.
    last: Option<Instant>,
}

type Shared = Arc<Mutex<State>>;

/// A thread that panicked left the state whole: each change is one step.
fn lock(state: &Shared) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn main() -> ExitCode {
    if std::env::args_os().len() > 1 {
        println!("{HELP}");
        let asked = std::env::args_os().nth(1).is_some_and(|arg| arg == "--help");
        return if asked { ExitCode::SUCCESS } else { ExitCode::from(2) };
    }
    let listener = match sysapi::numbered::take(3) {
        Ok(socket) => UnixListener::from(socket),
        Err(_) => {
            eprintln!("ssh-agent-keyring: the system starts it; there is nothing to run by hand");
            return ExitCode::FAILURE;
        }
    };
    match serve(&listener) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("ssh-agent-keyring: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Which file is at `path`.
fn file_at(path: &str) -> Option<(u64, u64)> {
    std::fs::symlink_metadata(path).ok().map(|file| (file.dev(), file.ino()))
}

fn serve(listener: &UnixListener) -> io::Result<()> {
    listener.set_nonblocking(false)?;
    // authd asked for it as well, for who connected before this.
    if let Err(err) = lineage::keep(listener) {
        eprintln!("ssh-agent-keyring: no smart cards: {err}");
    }
    let state = Shared::default();
    let started = Instant::now();
    let path = std::env::var("SSH_AUTH_SOCK").unwrap_or_default();
    let ours = file_at(&path);
    let watched = Arc::clone(&state);
    std::thread::Builder::new().spawn(move || {
        loop {
            std::thread::sleep(LOOK);
            let replaced = ours.is_some() && file_at(&path) != ours;
            let mut state = lock(&watched);
            let idle = state.connections == 0
                && state.last.unwrap_or(started).elapsed() >= IDLE
                && !state.agent.holds_something((Instant::now(), SystemTime::now()));
            // The lock is held over the exit, so that no request is half
            // answered.
            if replaced || idle {
                std::process::exit(0);
            }
        }
    })?;
    loop {
        let (stream, _) = match listener.accept() {
            Ok(accepted) => accepted,
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted
                ) =>
            {
                continue;
            }
            Err(err) => return Err(err),
        };
        if let Some(counted) = Counted::new(&state) {
            // Without a thread for it, the connection is closed.
            let _ = std::thread::Builder::new().spawn(move || connection(stream, &counted.0));
        }
    }
}

/// A connection that the state counts until this is dropped: also when its
/// thread panics or never starts.
struct Counted(Shared);

impl Counted {
    /// Counts one more, if there is room.
    fn new(state: &Shared) -> Option<Counted> {
        let mut held = lock(state);
        if held.connections >= CONNECTIONS_MAX {
            return None;
        }
        held.connections += 1;
        Some(Counted(Arc::clone(state)))
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        let mut state = lock(&self.0);
        state.connections -= 1;
        state.last = Some(Instant::now());
    }
}

/// Whether the program at the other end of `stream` is the person's own,
/// and one authd lets the agent serve: not one in a help screen.
fn allowed(stream: &UnixStream) -> bool {
    let same_user = sysapi::net::peer_user(stream).is_ok_and(|user| user == sysapi::process::uid());
    let Ok(process) = sysapi::lineage::peer(stream) else { return false };
    same_user && matches!(authd::ask(&Request::SshAgentServes { process }), Ok(Answer::Done(_)))
}

/// Whether the program at the other end of `stream` is at this computer, as
/// far as its session says. keysd sees to it that the person is.
fn at_computer(stream: &UnixStream) -> bool {
    let kind = lineage::of(stream).ok().and_then(|lineage| lineage.processes.first()?.login_kind);
    matches!(kind, Some(LoginKind::None | LoginKind::Screen | LoginKind::Console))
}

/// The keys of the smart cards, none without keysd.
fn card_keys() -> Vec<CardKey> {
    let keysd = Client::connect().map(|keysd| keysd.within(CARDS_LISTED));
    keysd.map_or_default(|mut keysd| cards::keys(&mut keysd))
}

/// The answer with the signature `wanted`, if it is a card's to make.
fn signed_by_card(wanted: &Wanted) -> Option<Vec<u8>> {
    let key = card_keys().into_iter().find(|key| key.public == wanted.key)?;
    let mut keysd = Client::connect().ok()?.within(CARD_SIGNS);
    let signature = cards::sign(&mut keysd, &key, &wanted.data, wanted.flags)?;
    Some(protocol::frame(protocol::SIGN_RESPONSE, &signature))
}

/// The next message of `stream`; `None` at its end, or for one too long.
fn message(stream: &mut UnixStream) -> Option<Zeroizing<Vec<u8>>> {
    let mut length = [0u8; 4];
    stream.read_exact(&mut length).ok()?;
    let length = usize::try_from(u32::from_be_bytes(length)).ok()?;
    if !(1..=protocol::FRAME_MAX).contains(&length) {
        return None;
    }
    let mut body = Zeroizing::new(vec![0; length]);
    stream.read_exact(&mut body).ok()?;
    Some(body)
}

fn connection(mut stream: UnixStream, state: &Shared) {
    if !allowed(&stream) {
        return;
    }
    let at_computer = at_computer(&stream);
    while let Some(body) = message(&mut stream) {
        let Ok(request) = protocol::parse(&body) else { return };
        let now = (Instant::now(), SystemTime::now());
        let names_keys = matches!(
            request,
            protocol::Request::List
                | protocol::Request::Remove { .. }
                | protocol::Request::RemoveAll
        );
        let cards = if at_computer && names_keys { card_keys() } else { Vec::new() };
        let mut reply = lock(state).agent.answer(request, &mut authd::Keyring, &cards, now);
        // The state is free meanwhile: a card takes its time.
        let wanted = reply.wanted.take().filter(|_| at_computer);
        if let Some(frame) = wanted.as_ref().and_then(signed_by_card) {
            reply.frame = frame;
        }
        std::thread::sleep(reply.delay);
        if stream.write_all(&reply.frame).is_err() {
            return;
        }
    }
}
