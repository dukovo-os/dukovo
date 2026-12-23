// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The netlink sockets as a checkpoint carries them (ADR 0952).
//!
//! The kernel's checkpoint holds the file a program has open on
//! `.netlink/<id>` and nothing of the socket behind it, which is linuxd's:
//! its number, options, queued answers and the list it is giving out.
//! [`Table::describe`] writes that down as [`State`], which Hull keeps in
//! the image as JSON, and [`Table::adopt`] makes the sockets again in a new
//! linuxd before any program runs. Each socket is named by `<id>`, the
//! number in its file's name; the node number of the file in the kernel's
//! record of an open file is `NODE_BASE + id` (`netlink::node_of`), which
//! is how Hull knows which descriptor holds which socket.
//!
//! A process is named by its number in the container's space, which a
//! restore keeps, never by its machine number, which it does not. A
//! datagram is hexadecimal text, since JSON has no bytes.
//!
//! The space a socket was made in is a capability the kernel gives with
//! each call, so a restored socket cannot have it back at once: it
//! records only whether the socket may change the space, and takes the
//! space of the first process that calls on it (`Table::bind_space`).

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use super::super::NODE_BASE;
use super::super::calls::{SOCK_DGRAM, SOCK_RAW};
use super::{Dump, GROUPS, NETLINK_FLAGS, Origin, RCVBUF_MIN, SNDBUF_MIN, Socket, Table};

/// Every netlink socket of one linuxd.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    /// The number the last socket made was given; the next is one more,
    /// so that no number is used twice.
    pub last: u64,
    /// The open sockets, by the number in the name of their files.
    pub sockets: BTreeMap<u64, SocketRecord>,
}

/// One socket, as `Socket` holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocketRecord {
    /// SOCK_RAW (3) or SOCK_DGRAM (2).
    pub kind: i32,
    /// Its own number, once it is bound.
    pub portid: u32,
    /// Whether it is bound.
    pub bound: bool,
    /// The multicast groups it joined: bit n is group n + 1.
    pub groups: u64,
    /// SO_SNDBUF as `getsockopt` shows it.
    pub sndbuf: i32,
    /// SO_RCVBUF as `getsockopt` shows it.
    pub rcvbuf: i32,
    /// SO_PASSCRED.
    pub pass_cred: bool,
    /// The NETLINK_ options that are flags, a bit by each option's number.
    pub options: u32,
    /// The datagrams queued for the program, oldest first, in
    /// hexadecimal.
    pub queue: Vec<String>,
    /// The list being given out, if one is.
    pub dump: Option<DumpRecord>,
    /// The longest buffer a receive offered.
    pub max_receive: u64,
    /// Whether an answer was dropped for want of room.
    pub overrun: bool,
    /// Where it was made.
    pub origin: OriginRecord,
}

/// The rest of a list that is being given out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DumpRecord {
    /// The messages not given out yet, in hexadecimal.
    pub pending: Vec<String>,
    /// The NLMSG_DONE, in hexadecimal, if it is not given out yet.
    pub done: Option<String>,
}

impl DumpRecord {
    fn to_dump(&self) -> Result<Dump, String> {
        let pending =
            self.pending.iter().map(|message| unhex(message)).collect::<Result<_, _>>()?;
        let done = self.done.as_deref().map(unhex).transpose()?;
        Ok(Dump::from_parts(pending, done))
    }
}

/// Where a socket was made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OriginRecord {
    /// The number in the container's space of the process that made it,
    /// 0 if it has none.
    pub process: u64,
    /// The network space it was made in, none for the machine's network.
    pub space: Option<SpaceRecord>,
}

/// What a socket keeps of its network space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceRecord {
    /// Whether the socket may change the space: whether the program had
    /// CAP_NET_ADMIN when it made the socket.
    pub control: bool,
}

/// The bits of `Socket::options` that name an option.
fn option_bits() -> u32 {
    NETLINK_FLAGS.iter().fold(0, |bits, &option| bits | 1 << option)
}

/// `bytes` as hexadecimal text.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    text
}

/// The bytes `text` holds in hexadecimal.
fn unhex(text: &str) -> Result<Vec<u8>, String> {
    let digits = text.as_bytes();
    if !digits.len().is_multiple_of(2) {
        return Err("a datagram has an odd number of hexadecimal digits".to_string());
    }
    // `from_str_radix` would take a leading plus sign for a digit.
    let nibble = |digit: u8| char::from(digit).to_digit(16).and_then(|n| u8::try_from(n).ok());
    digits
        .chunks(2)
        .map(|pair| {
            let (high, low) = (nibble(pair[0]), nibble(pair[1]));
            high.zip(low)
                .map(|(high, low)| high << 4 | low)
                .ok_or_else(|| "a datagram has a digit that is not hexadecimal".to_string())
        })
        .collect()
}

impl Socket {
    fn record(&self, local: &dyn Fn(u64) -> Option<u64>) -> SocketRecord {
        // A socket not yet given its space still has the right it was
        // made with, which a checkpoint of the restored container keeps.
        let control =
            self.awaiting_space.or_else(|| self.origin.space.as_ref().map(|s| s.control()));
        SocketRecord {
            kind: self.kind,
            portid: self.portid,
            bound: self.bound,
            groups: self.groups,
            sndbuf: self.sndbuf,
            rcvbuf: self.rcvbuf,
            pass_cred: self.pass_cred,
            options: self.options,
            queue: self.queue.iter().map(|datagram| hex(datagram)).collect(),
            dump: self.dump.as_ref().map(|dump| {
                let (pending, done) = dump.parts();
                DumpRecord {
                    pending: pending.iter().map(|message| hex(message)).collect(),
                    done: done.map(|message| hex(message)),
                }
            }),
            max_receive: self.max_receive as u64,
            overrun: self.overrun,
            origin: OriginRecord {
                process: local(self.origin.process).unwrap_or(0),
                space: control.map(|control| SpaceRecord { control }),
            },
        }
    }

    /// The socket `record` describes, refused if no socket could have
    /// made it: a record from an image that was damaged must not make a
    /// socket that breaks what the calls on it rely on.
    fn from_record(
        record: &SocketRecord,
        machine: &dyn Fn(u64) -> Option<u64>,
    ) -> Result<Socket, String> {
        if record.kind != SOCK_RAW && record.kind != SOCK_DGRAM {
            return Err(format!("its type {} is neither SOCK_RAW nor SOCK_DGRAM", record.kind));
        }
        if record.sndbuf < SNDBUF_MIN || record.rcvbuf < RCVBUF_MIN {
            return Err("a buffer is smaller than the least a socket has".to_string());
        }
        if record.options & !option_bits() != 0 {
            return Err("it has an option that is not a flag of NETLINK_ROUTE".to_string());
        }
        if record.groups >> GROUPS != 0 {
            return Err(format!("it is in a group past the {GROUPS} NETLINK_ROUTE has"));
        }
        let queue: VecDeque<Vec<u8>> =
            record.queue.iter().map(|datagram| unhex(datagram)).collect::<Result<_, _>>()?;
        let dump = record.dump.as_ref().map(DumpRecord::to_dump).transpose()?;
        let max_receive = usize::try_from(record.max_receive)
            .map_err(|_| "the longest receive does not fit in memory".to_string())?;
        let process = machine(record.origin.process).filter(|_| record.origin.process != 0);
        let mut socket =
            Socket::new(record.kind, Origin { space: None, process: process.unwrap_or(0) });
        socket.portid = record.portid;
        socket.bound = record.bound;
        socket.groups = record.groups;
        socket.sndbuf = record.sndbuf;
        socket.rcvbuf = record.rcvbuf;
        socket.pass_cred = record.pass_cred;
        socket.options = record.options;
        socket.queued = queue.iter().map(Vec::len).sum();
        socket.queue = queue;
        // A list with nothing left to give is no list: `pump` drops one
        // when it gives the last, and a socket never holds a finished one.
        socket.dump = dump.filter(|dump| !dump.is_finished());
        socket.max_receive = max_receive;
        socket.overrun = record.overrun;
        socket.awaiting_space = record.origin.space.as_ref().map(|space| space.control);
        Ok(socket)
    }
}

impl Table {
    /// Every socket as [`State`] holds it, its processes by their numbers
    /// in the container's space (`local` gives one from a machine
    /// number).
    pub fn describe(&self, local: &dyn Fn(u64) -> Option<u64>) -> State {
        State {
            last: self.last,
            sockets: self.sockets.iter().map(|(&id, socket)| (id, socket.record(local))).collect(),
        }
    }

    /// Makes the sockets of `state` again, in a table that has made none:
    /// `machine` gives a process's machine number from its number in the
    /// container's space.
    ///
    /// # Errors
    ///
    /// The first thing wrong with `state`, or that the table has made a
    /// socket already, which adopting would put out of its numbering. The
    /// table is then as it was.
    pub fn adopt(
        &mut self,
        state: &State,
        machine: &dyn Fn(u64) -> Option<u64>,
    ) -> Result<(), String> {
        if self.last != 0 {
            return Err("this linuxd has made netlink sockets already".to_string());
        }
        // A socket's file has the node number NODE_BASE + id.
        if state.last >= NODE_BASE {
            return Err(format!("the last socket number, {}, is too large", state.last));
        }
        let mut sockets = BTreeMap::new();
        for (&id, record) in &state.sockets {
            if id == 0 || id > state.last {
                return Err(format!(
                    "socket {id} is not between 1 and the last number, {}",
                    state.last
                ));
            }
            let socket = Socket::from_record(record, machine)
                .map_err(|why| format!("socket {id}: {why}"))?;
            sockets.insert(id, socket);
        }
        self.held = sockets.values().map(Socket::held).sum();
        self.sockets = sockets;
        self.last = state.last;
        self.lose_most();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::Caller;
    use super::*;
    use crate::netlink::space::{FakeSpace, Space};

    /// Machine numbers 100 and 200 are the container's 1 and 2; after a
    /// restore, 7 and 8 are.
    fn local(machine: u64) -> Option<u64> {
        match machine {
            100 | 7 => Some(1),
            200 | 8 => Some(2),
            _ => None,
        }
    }

    /// The machine numbers a restored container has: 7 and 8 for 1 and 2.
    fn machine(local: u64) -> Option<u64> {
        match local {
            1 => Some(7),
            2 => Some(8),
            _ => None,
        }
    }

    fn origin(space: Option<Arc<dyn Space>>) -> Origin {
        Origin { space, process: 100 }
    }

    /// A table with a bound socket that has queued answers and a list
    /// half given out, a socket of another kind made in a space, and a
    /// third that was released, so the numbers are not dense.
    fn busy_table() -> (Table, u64, u64) {
        let mut table = Table::default();
        let first = table.create(SOCK_RAW, origin(None)).unwrap();
        let space: Arc<dyn Space> = Arc::new(FakeSpace::new(true));
        let second = table.create(SOCK_DGRAM, origin(Some(space))).unwrap();
        let gone = table.create(SOCK_RAW, origin(None)).unwrap();
        table.remove(gone);
        let socket = table.get(first).unwrap();
        socket.portid = 4242;
        socket.bound = true;
        socket.groups = 0b101;
        socket.sndbuf = 10_000;
        socket.rcvbuf = 20_000;
        socket.pass_cred = true;
        socket.options = (1 << 3) | (1 << 11);
        socket.max_receive = 8192;
        socket.overrun = true;
        socket.push(vec![1, 2, 3, 0xff]);
        socket.push(vec![]);
        socket.dump =
            Some(Dump::from_parts(VecDeque::from([vec![9, 9], vec![8]]), Some(vec![0, 0, 0, 20])));
        (table, first, second)
    }

    #[test]
    fn the_state_names_each_socket_by_the_number_of_its_file() {
        let (table, first, second) = busy_table();
        let state = table.describe(&local);
        assert_eq!(state.last, 3);
        assert_eq!(state.sockets.keys().copied().collect::<Vec<_>>(), [first, second]);
        let record = &state.sockets[&first];
        assert_eq!(record.queue, ["010203ff", ""]);
        assert_eq!(record.origin, OriginRecord { process: 1, space: None });
        let dump = record.dump.as_ref().unwrap();
        assert_eq!(
            (dump.pending.as_slice(), dump.done.as_deref()),
            (&["0909".to_string(), "08".to_string()][..], Some("00000014"))
        );
        assert_eq!(state.sockets[&second].origin.space, Some(SpaceRecord { control: true }));
    }

    #[test]
    fn a_table_adopted_from_a_state_describes_the_same_state() {
        let (table, ..) = busy_table();
        let state = table.describe(&local);
        let mut adopted = Table::default();
        adopted.adopt(&state, &machine).unwrap();
        assert_eq!(adopted.describe(&local), state);
    }

    #[test]
    fn an_adopted_socket_keeps_what_the_program_set_and_was_sent() {
        let (table, first, _) = busy_table();
        let mut adopted = Table::default();
        adopted.adopt(&table.describe(&local), &machine).unwrap();
        let socket = adopted.get(first).unwrap();
        assert_eq!((socket.portid, socket.bound, socket.groups), (4242, true, 0b101));
        assert_eq!((socket.sndbuf, socket.rcvbuf, socket.pass_cred), (10_000, 20_000, true));
        assert_eq!(
            (socket.options, socket.max_receive, socket.overrun),
            (1 << 3 | 1 << 11, 8192, true)
        );
        assert_eq!(socket.queued, 4);
        assert_eq!(socket.origin.process, 7);
        // The program is told once of the answer that was dropped, then
        // reads what was queued, in order.
        assert_eq!(adopted.receive(first, 100, false), Err(libc::ENOBUFS));
        assert_eq!(adopted.receive(first, 100, false), Ok(vec![1, 2, 3, 0xff]));
        assert_eq!(adopted.receive(first, 100, false), Ok(vec![]));
    }

    #[test]
    fn numbers_given_after_an_adopt_are_not_numbers_given_before() {
        let (table, ..) = busy_table();
        let mut adopted = Table::default();
        adopted.adopt(&table.describe(&local), &machine).unwrap();
        // Socket 3 was released before the checkpoint; its number is not
        // given to another, as it was not before.
        assert_eq!(adopted.create(SOCK_RAW, Origin::default()), Ok(4));
    }

    #[test]
    fn a_process_the_container_no_longer_has_is_none() {
        let mut table = Table::default();
        let id = table.create(SOCK_RAW, Origin { space: None, process: 300 }).unwrap();
        let state = table.describe(&local);
        assert_eq!(state.sockets[&id].origin.process, 0);
        let mut adopted = Table::default();
        let mut state = state;
        state.sockets.get_mut(&id).unwrap().origin.process = 9;
        adopted.adopt(&state, &machine).unwrap();
        assert_eq!(adopted.get(id).unwrap().origin.process, 0);
    }

    #[test]
    fn an_adopted_socket_in_a_space_has_none_until_a_process_that_has_it_calls() {
        let (table, _, second) = busy_table();
        let mut adopted = Table::default();
        adopted.adopt(&table.describe(&local), &machine).unwrap();
        assert_eq!(adopted.awaiting_space(second), Some(true));
        let caller = Caller::default();
        assert_eq!(adopted.prepare_send(second, &caller, None).err(), Some(libc::ENETDOWN));
        // A capability whose right is not the socket's is refused, and the
        // socket goes on waiting.
        let without: Arc<dyn Space> = Arc::new(FakeSpace::new(false));
        assert_eq!(adopted.bind_space(second, without), Err(libc::EPERM));
        assert_eq!(adopted.awaiting_space(second), Some(true));
        let with: Arc<dyn Space> = Arc::new(FakeSpace::new(true));
        assert_eq!(adopted.bind_space(second, with), Ok(()));
        assert_eq!(adopted.awaiting_space(second), None);
        assert!(adopted.prepare_send(second, &caller, None).unwrap().sender.space.is_some());
    }

    #[test]
    fn a_socket_still_waiting_for_its_space_keeps_its_right_in_the_next_checkpoint() {
        let (table, _, second) = busy_table();
        let mut adopted = Table::default();
        adopted.adopt(&table.describe(&local), &machine).unwrap();
        assert_eq!(adopted.describe(&local), table.describe(&local));
        assert_eq!(
            adopted.describe(&local).sockets[&second].origin.space,
            Some(SpaceRecord { control: true })
        );
    }

    #[test]
    fn adopting_into_a_table_that_made_a_socket_changes_nothing() {
        let (table, ..) = busy_table();
        let state = table.describe(&local);
        let mut used = Table::default();
        let own = used.create(SOCK_RAW, Origin::default()).unwrap();
        assert!(used.adopt(&state, &machine).unwrap_err().contains("made netlink sockets"));
        assert_eq!(used.ids(), [own]);
    }

    /// The state of one socket, changed by `damage`, and what adopting it
    /// says.
    fn adopted_with(damage: impl FnOnce(&mut State)) -> Result<(), String> {
        let (table, ..) = busy_table();
        let mut state = table.describe(&local);
        damage(&mut state);
        Table::default().adopt(&state, &machine)
    }

    /// What adopting says of the busy state with socket 1 changed by
    /// `damage`.
    fn adopting_socket_1(damage: impl FnOnce(&mut SocketRecord)) -> String {
        adopted_with(|state| damage(state.sockets.get_mut(&1).unwrap())).unwrap_err()
    }

    #[test]
    fn a_damaged_socket_is_refused_with_its_number_and_the_fault_named() {
        let starts = |error: String, expected: &str| {
            assert!(error.starts_with(expected), "{error:?} does not start with {expected:?}");
        };
        starts(adopting_socket_1(|r| r.kind = 9), "socket 1: its type 9");
        starts(adopting_socket_1(|r| r.rcvbuf = 100), "socket 1: a buffer");
        starts(adopting_socket_1(|r| r.sndbuf = -1), "socket 1: a buffer");
        starts(adopting_socket_1(|r| r.options = 1 << 20), "socket 1: it has an option");
        starts(adopting_socket_1(|r| r.groups = 1 << 36), "socket 1: it is in a group");
        starts(adopting_socket_1(|r| r.queue[0] = "abc".into()), "socket 1: a datagram has an odd");
        starts(adopting_socket_1(|r| r.queue[0] = "zz".into()), "socket 1: a datagram has a digit");
        starts(adopting_socket_1(|r| r.queue[0] = "+1".into()), "socket 1: a datagram has a digit");
        starts(
            adopting_socket_1(|r| r.dump.as_mut().unwrap().pending[0] = "0".into()),
            "socket 1: a datagram has an odd",
        );
    }

    #[test]
    fn a_damaged_numbering_is_refused() {
        let numbers = |error: Result<(), String>| error.unwrap_err();
        let zero = numbers(adopted_with(|state| {
            let record = state.sockets[&1].clone();
            state.sockets.insert(0, record);
        }));
        assert!(zero.starts_with("socket 0 is not between"), "{zero}");
        let past = numbers(adopted_with(|state| state.last = 1));
        assert!(past.starts_with("socket 2 is not between"), "{past}");
        assert!(numbers(adopted_with(|state| state.last = NODE_BASE)).contains("too large"));
        assert_eq!(adopted_with(|_| {}), Ok(()));
    }

    #[test]
    fn a_list_with_nothing_left_is_no_list() {
        let (table, first, _) = busy_table();
        let mut state = table.describe(&local);
        state.sockets.get_mut(&first).unwrap().dump =
            Some(DumpRecord { pending: vec![], done: None });
        let mut adopted = Table::default();
        adopted.adopt(&state, &machine).unwrap();
        assert!(adopted.get(first).unwrap().dump.is_none());
    }

    #[test]
    fn hexadecimal_round_trips_every_byte() {
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(unhex(&hex(&bytes)), Ok(bytes));
        assert_eq!(unhex(""), Ok(vec![]));
        assert!(unhex("+1").is_err());
    }
}
