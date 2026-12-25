// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each call of an app went to: the file, the service or the computer
//! behind the number of a descriptor.
//!
//! A record of the kernel's trace (radix-trace(2)) has a call's words and
//! its data: a read says from which slot, not from which file. So what the
//! slots of each process hold is kept here as its calls say it: opening a
//! file fills a slot, duplicating a descriptor copies one, closing it
//! empties one, and a child has its parent's. A slot that nothing was heard
//! of, as one that came over a socket, has a kind and no name. After
//! records were lost, what a slot holds is no longer known and all is
//! forgotten: no name is better than a wrong one.

use std::collections::HashMap;
use std::sync::Arc;

use dkv::trace::To;
use radix_abi::catalog::{Param, Shape};
use radix_abi::startup::{SLOT_FD_BASE, SLOT_ROOT};
use radix_abi::trace::TRACE_DATA_MAX;
use radix_abi::{
    address_space, capability, directory, event_queue, file, network, process, syscalls,
};

use super::MARKS;
use super::telling::Telling;
use crate::bundles::advice::judge::{address, looked_up};
use crate::bundles::advice::lookups::Lookups;
use crate::rtrace::{self, Record};

/// The most slots whose things are known: many times what an app has open.
/// Past it, all are forgotten.
const HELD_MOST: usize = 1 << 16;

/// Where the services of the system are reached: each has a folder there,
/// with its sockets.
const SERVICES: &str = "/system/live/";

/// The folders there that have another name than their service.
const NAMED: [(&str, &str); 1] = [("notify", "notifyd")];

/// The folder of the desktop, which is no service to an app but what shows
/// its windows.
const DESKTOP: &str = "desktop";

/// The first word of a method's own among a call's: before it are the
/// capability and the info word.
const WORDS: usize = 2;

/// The methods that fill slots whose name nobody has to know: the words with
/// the slots, and what is in them.
const MADE: &[(u32, &[usize], To)] = &[
    (process::PIPE, &[2, 3], To::Wait),
    (process::SOCKET_PAIR, &[2, 3], To::Wait),
    (process::DATAGRAM_PAIR, &[2, 3], To::Wait),
    (process::SOCKET, &[2], To::Service),
    (process::DATAGRAM_SOCKET, &[2], To::Service),
    (process::EVENT_COUNTER, &[2], To::Wait),
    (process::TIMER_FILE, &[2], To::Wait),
    (process::SIGNAL_FILE, &[2], To::Wait),
    (process::PROCESS_FILE, &[3], To::Wait),
    (process::MEMORY_FILE, &[4], To::System),
    (process::WATCH_FILE, &[2], To::Wait),
    (process::EVENT_QUEUE, &[2], To::Wait),
    (network::SOCKET, &[2], To::Network),
];

/// The methods that wait for something else than a file or a service.
const WAITS: [u32; 14] = [
    process::POLL,
    process::WAIT,
    process::SIGNAL_SUSPEND,
    process::SIGNAL_WAIT,
    process::NOTIFY_EXIT,
    process::NOTIFY_CHILDREN,
    address_space::FUTEX_WAIT,
    address_space::FUTEX_WAIT_SET,
    address_space::FUTEX_WAKE,
    address_space::FUTEX_WAKE_SET,
    address_space::FUTEX_WAKE_OP,
    address_space::FUTEX_REQUEUE,
    event_queue::WAIT,
    process::SIGNAL_THREAD,
];

/// What a call went to, and how many bytes it moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Seen {
    pub(super) to: To,
    /// The text of it, 0 if unknown.
    pub(super) subject: u32,
    pub(super) amount: u64,
}

/// What a slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// Something, and the text of its name, 0 if it has none.
    Thing(To, u32),
    /// The way out of what the app says of itself: calls on it are of the
    /// trace, not of the app.
    Marks,
}

/// What the slots of the processes of a run hold.
#[derive(Default)]
pub(super) struct Slots {
    held: HashMap<(u64, u32), Held>,
    lookups: Lookups,
}

impl Slots {
    /// For a run whose process is `process`: it starts with the three
    /// standard descriptors and the one for its marks.
    pub(super) fn new(process: u64, tell: &mut Telling) -> Slots {
        let mut slots = Slots::default();
        for (number, name) in
            ["standard input", "standard output", "standard error"].into_iter().enumerate()
        {
            let held = Held::Thing(To::File, tell.text(name));
            slots.held.insert((process, SLOT_FD_BASE + number as u32), held);
        }
        slots.held.insert((process, SLOT_FD_BASE + MARKS), Held::Marks);
        slots
    }

    /// Process `child` has what `parent` had when it was forked.
    pub(super) fn forked(&mut self, parent: u64, child: u64) {
        let theirs: Vec<(u32, Held)> = self
            .held
            .iter()
            .filter(|((process, _), _)| *process == parent)
            .map(|((_, slot), held)| (*slot, *held))
            .collect();
        for (slot, held) in theirs {
            self.hold(child, slot, held);
        }
    }

    /// Process `process` ended.
    pub(super) fn ended(&mut self, process: u64) {
        self.held.retain(|(of, _), _| *of != process);
    }

    /// What `call` went to, and what it leaves in the slots; none for one
    /// that the app made only as it is traced.
    pub(super) fn call(&mut self, call: &Record, tell: &mut Telling) -> Option<Seen> {
        let by_name = rtrace::call_of(call);
        let interface = by_name.map_or("", |by_name| by_name.interface);
        if interface.is_empty() {
            // Of the system calls that are no method's, those that send,
            // receive and wait have one capability first.
            let waits = !matches!(
                u64::from(call.number),
                syscalls::MAP | syscalls::UNMAP | syscalls::YIELD | syscalls::DEBUG_LOG
            );
            return Some(Seen { to: if waits { To::Wait } else { To::System }, ..Seen::default() });
        }
        let slot = |word: usize| call.args[word] as u32;
        let first = self.held(call.process, slot(0));
        if first == Some(Held::Marks) {
            return None;
        }
        let (to, subject) = self.goes_to(call, interface, first, tell);
        let results = by_name.map_or(&[][..], |by_name| by_name.results);
        let amount = if call.status == 0 { moved(call.label, results, &call.results) } else { 0 };
        if call.status == 0 {
            self.leaves(call, first, (to, subject));
        } else if call.label == file::CONNECT_ADDRESS {
            // One that is under way goes through as well.
            self.hold(call.process, slot(0), Held::Thing(to, subject));
        }
        Some(Seen { to, subject, amount })
    }

    /// Records were lost, or there are too many slots: the marks alone are
    /// known still, as no program closes them.
    pub(super) fn forget(&mut self) {
        self.held.retain(|_, held| *held == Held::Marks);
    }

    fn held(&self, process: u64, slot: u32) -> Option<Held> {
        self.held.get(&(process, slot)).copied()
    }

    fn hold(&mut self, process: u64, slot: u32, held: Held) {
        if self.held.len() >= HELD_MOST {
            self.forget();
        }
        self.held.insert((process, slot), held);
    }

    /// What `call`, a method of `interface` on what the slot `first` holds,
    /// went to, and the text of its name.
    fn goes_to(
        &mut self,
        call: &Record,
        interface: &str,
        first: Option<Held>,
        tell: &mut Telling,
    ) -> (To, u32) {
        let known = match first {
            Some(Held::Thing(to, subject)) => Some((to, subject)),
            _ => None,
        };
        match call.label {
            directory::CONNECT_SOCKET | directory::SEND_DATAGRAM => {
                let Some(path) = path_of(call, None) else { return (To::Service, 0) };
                let (to, name) = service(&path);
                (to, tell.text(name))
            }
            file::CONNECT_ADDRESS | file::SEND_TO | file::BIND_ADDRESS => {
                if let Some(name) = looked_up(call) {
                    let subject = tell.text(&format!("look up {name}"));
                    self.lookups.note(call.thread, call.time_ns, name);
                    return (To::Network, subject);
                }
                let Some((ip, port)) = address(&call.data_in) else { return (To::Network, 0) };
                let name = self.lookups.name(call.thread, call.time_ns);
                let subject = match name.filter(|_| call.label != file::BIND_ADDRESS) {
                    Some(name) => format!("{name}:{port}"),
                    None => std::net::SocketAddr::new(ip, port).to_string(),
                };
                (To::Network, tell.text(&subject))
            }
            address_space::MAP_FILE => {
                let file = call.args[WORDS + 4] as u32;
                match self.held(call.process, file) {
                    Some(Held::Thing(to, subject)) => (to, subject),
                    _ => (To::File, 0),
                }
            }
            label if WAITS.contains(&label) => (To::Wait, 0),
            _ if interface == "directory" => {
                let folder = known.map_or_else(Arc::default, |(_, subject)| tell.text_of(subject));
                let below = (call.args[0] != u64::from(SLOT_ROOT)).then_some(&*folder);
                match path_of(call, below) {
                    Some(path) => (To::File, tell.text(&path)),
                    None => known.unwrap_or((To::File, 0)),
                }
            }
            _ if interface == "file" => known.unwrap_or((To::File, 0)),
            _ if interface == "network" => (To::Network, 0),
            // Of what is in a slot: closing it, asking what it is.
            _ => known.unwrap_or((To::System, 0)),
        }
    }

    /// What `call`, which went well, leaves in the slots: it was on what
    /// the slot `first` holds and went to `went`.
    fn leaves(&mut self, call: &Record, first: Option<Held>, went: (To, u32)) {
        let (process, slot) = (call.process, |word: usize| call.args[word] as u32);
        let thing = Held::Thing(went.0, went.1);
        match call.label {
            directory::OPEN => self.hold(process, slot(WORDS + 4), thing),
            directory::CONNECT_SOCKET => self.hold(process, slot(WORDS + 2), thing),
            file::CONNECT_ADDRESS | file::BIND_ADDRESS => self.hold(process, slot(0), thing),
            // What comes back is of who it was sent to first.
            file::SEND_TO if !matches!(first, Some(Held::Thing(_, 1..))) => {
                self.hold(process, slot(0), thing);
            }
            file::ACCEPT => self.hold(process, slot(WORDS), thing),
            capability::DERIVE | capability::MOVE_TO => {
                match first {
                    Some(held) => self.hold(process, slot(WORDS), held),
                    None => drop(self.held.remove(&(process, slot(WORDS)))),
                }
                if call.label == capability::MOVE_TO {
                    self.held.remove(&(process, slot(0)));
                }
            }
            capability::DELETE => drop(self.held.remove(&(process, slot(0)))),
            label => {
                for (_, words, to) in MADE.iter().filter(|(made, ..)| *made == label) {
                    for &word in *words {
                        self.hold(process, slot(word), Held::Thing(*to, 0));
                    }
                }
            }
        }
    }
}

/// How many bytes the method `label`, which has `results`, moved, with the
/// result registers `words`: the count that those of a file give, and those
/// of a folder that list it or send to a socket in it.
fn moved(label: u32, results: &[Param], words: &[u64; 10]) -> u64 {
    let named = match label {
        // Its count is of the names in it.
        directory::LIST => "used",
        directory::SEND_DATAGRAM => "count",
        _ if label >> 16 == file::READ >> 16 => "count",
        _ => return 0,
    };
    let at = results.iter().position(|param| param.name == named);
    let word = at.map(|at| results[..at].iter().map(|param| param.shape.words()).sum::<usize>());
    word.and_then(|word| words.get(WORDS + word)).copied().unwrap_or(0)
}

/// The data that `call` gave to be written or sent, as far as its record has
/// it: a record has the bytes of all its arguments, one after another.
pub(super) fn data_in(call: &Record) -> &[u8] {
    let params = rtrace::call_of(call).map_or(&[][..], |by_name| by_name.args);
    let (mut word, mut at) = (WORDS, 0);
    for param in params {
        if matches!(param.shape, Shape::BytesIn) {
            let length = call.args.get(word + 1).map_or(0, |&length| length.min(TRACE_DATA_MAX));
            let bytes = call.data_in.get(at..).unwrap_or_default();
            if param.name == "data" {
                return &bytes[..bytes.len().min(length as usize)];
            }
            at += length as usize;
        }
        word += param.shape.words();
    }
    &[]
}

/// The path that `call`, a method of a folder's, has as its first argument,
/// from the root: below `folder`, for one that is not of the root itself. A
/// path that the record does not have whole ends in `…`. None for a method
/// without one.
fn path_of(call: &Record, folder: Option<&str>) -> Option<String> {
    let param = rtrace::call_of(call)?.args.first()?;
    if param.name != "path" && param.name != "from" || !matches!(param.shape, Shape::BytesIn) {
        return None;
    }
    let length = usize::try_from(call.args[WORDS + 1]).ok()?;
    let had = &call.data_in[..length.min(call.data_in.len())];
    let text = String::from_utf8_lossy(had);
    let more = if had.len() < length { "…" } else { "" };
    let text = text.trim_start_matches('/');
    Some(match folder {
        // A folder whose own path is not known, with what is below it.
        Some("") => format!("{text}{more}"),
        Some(folder) => format!("{}/{text}{more}", folder.trim_end_matches('/')),
        None => format!("/{text}{more}"),
    })
}

/// The service that is reached at `path`, or the path itself for a socket
/// that is no service's.
fn service(path: &str) -> (To, &str) {
    let Some(below) = path.strip_prefix(SERVICES) else { return (To::Service, path) };
    let folder = below.split('/').next().unwrap_or(below);
    if folder == DESKTOP {
        return (To::Desktop, DESKTOP);
    }
    let named = NAMED.iter().find(|(at, _)| *at == folder);
    (To::Service, named.map_or(folder, |(_, name)| name))
}
