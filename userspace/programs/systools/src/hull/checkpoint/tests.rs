// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Checkpoint and restore against a fake kernel that records each call in
//! words, through the fake system of `assemble`'s tests, which makes the
//! objects: the order of the calls, every refusal, the image written and
//! read back, and the stats files. The fake refuses a file's restore as
//! the kernel does once the file has been sent, and a Unix socket's for a
//! name it may not take, so the tests see the order a restore needs.

mod sockets;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::os::fd::BorrowedFd;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use radix_abi::address_space::PAGE_SIZE;
use radix_abi::capability::Rights;
use radix_abi::checkpoint::{PageRun, PageRunKind, RecordKind, RegionFlags, RegionKind};
use radix_abi::directory::OpenFlags;
use radix_abi::file::Seals;
use radix_abi::network::SocketType;
use radix_abi::process::IN_FLIGHT;
use radix_abi::startup::{self, SLOT_FD_BASE};
use radix_checkpoint::Writer;
use radix_checkpoint::check::{FS_BASE, REGISTERS, RIP, RSP};
use radix_checkpoint::file::{
    Counter, FileKind, FileRecord, Lock, NodeState, PipeEnd, QueueWatch, Status, Terminal, Way,
    may_take_name,
};
use radix_checkpoint::ipc::{SegmentState, write_pages};
use radix_checkpoint::process::{Numbers, write_numbers};
use radix_checkpoint::socket::{Address, Connection, Endpoint, SocketKind, TcpState, write_socket};
use radix_checkpoint::tags;
use radix_checkpoint::thread::Seccomp;
use sysapi::dir::Dir;

use super::image::{self, Clocks, Folder, Image, Mapping, NameAccess, Options, Run, Source};
use super::log::{self, Log};
use super::restore::{self, Restored};
use super::save::{self, Done};
use super::stats;
use super::{Area, Calls, Described, Make, Map, Pair, Saved};
use super::{kernel, linuxd};
use crate::hull::assemble::tests::Fake as System;
use crate::hull::assemble::{Failed, Joined};
use crate::hull::plan::{IdMaps, Membership, Namespaces, Setting};

/// The keeper's slot of process 1, which it made.
const FIRST: u32 = 900;
/// The keeper's own process, process 1's parent at a restore.
const KEEPER: u32 = 901;
/// The keeper's slots of the new runtime's standard descriptors.
const STDIO: [u32; 3] = [910, 911, 912];
/// The keeper's slots of its end of linuxd's control socket, and of
/// linuxd's filesystem's root.
const CONTROL: u32 = 920;
const LINUXD_ROOT: u32 = 921;
/// Where the fake's programs are mapped.
const TEXT: u64 = 0x40_0000;
const HEAP: u64 = 0x80_0000;
/// Where memory `mremap` moved goes in them.
const MOVED: u64 = 0x90_0000;
/// The SHA-256 the fake's `digest` gives every file.
const DIGEST: &str = "5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed";

/// A record of `kind` with what `write` writes.
fn record(kind: RecordKind, write: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    let mut buf = vec![0u8; radix_checkpoint::MAX];
    let mut writer = Writer::new(&mut buf, kind);
    write(&mut writer);
    let len = writer.finish().unwrap();
    buf.truncate(len);
    buf
}

/// The record of process `pid`, as the kernel writes it for a container
/// whose process 1 stays in the keeper's group and session, which are
/// outside its numbers and so 0: process 3 leads a group of its own there.
fn process_record(pid: u32, parent: u32) -> Vec<u8> {
    let group = if pid == 3 { 3 } else { 0 };
    record(RecordKind::Process, |writer| {
        write_numbers(writer, &Numbers { pid, parent, group, session: 0 });
    })
}

/// The record of process `pid`, a zombie that exited with `code`, as
/// `process_record` has it otherwise.
fn zombie_record(pid: u32, parent: u32, code: u64) -> Vec<u8> {
    record(RecordKind::Process, |writer| {
        write_numbers(writer, &Numbers { pid, parent, group: 0, session: 0 });
        // Exited, not killed, with no CPU time.
        writer.words(tags::process::ENDED, &[0, code, 0, 0]);
    })
}

fn thread_record(tid: u32) -> Vec<u8> {
    record(RecordKind::Thread, |writer| {
        writer.u64(tags::thread::NUMBER, u64::from(tid));
        let mut registers: [u64; REGISTERS] = std::array::from_fn(|at| at as u64);
        registers[RIP] = TEXT + 0x1000;
        registers[RSP] = 0x7fff_0000;
        registers[FS_BASE] = 0x7000_0000;
        writer.words(tags::thread::REGISTERS, &registers);
        // Every thread of a container runs under its seccomp filter.
        Seccomp { mode: Seccomp::FILTER, no_new_privs: true, head: Some(0), chain: 1 }
            .write(writer);
    })
}

/// A file record of `token` and `kind`, read and write, with what `more`
/// writes.
fn file_record(token: u64, kind: FileKind, more: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    record(RecordKind::File, |writer| {
        writer.u64(tags::file::TOKEN, token);
        writer.u64(tags::file::KIND, kind.raw());
        Status { flags: 0, rights: 3 }.write(writer);
        more(writer);
    })
}

/// A file of the machine's at `path`, which has `links` names.
fn plain_file(token: u64, path: &[u8], links: u64) -> Vec<u8> {
    file_record(token, FileKind::File, |writer| {
        writer.bytes(tags::file::PATH, path);
        NodeState { kind: 1, size: 4, links, number: 7 }.write(writer);
    })
}

fn pipe_end(token: u64, pipe: u64, way: Way) -> Vec<u8> {
    file_record(token, FileKind::Pipe, |writer| {
        PipeEnd { token: pipe, way, size: 65_536, bytes: 0 }.write(writer);
    })
}

/// The terminal side of terminal `terminal`, which controls `session`.
fn terminal_side(token: u64, terminal: u64, session: u32) -> Vec<u8> {
    file_record(token, FileKind::Terminal, |writer| {
        writer.bytes(tags::file::PATH, b"/dev/tty");
        Terminal {
            token: terminal,
            master: false,
            number: 4,
            locked: false,
            session,
            foreground: session,
            window: [24, 80, 0, 0],
        }
        .write(writer);
    })
}

/// `container()`, whose process 1 has terminal 0x99 as its standard input
/// and holds the pipe as descriptor 9.
fn container_with_a_terminal(session: u32) -> Vec<Proc> {
    let mut processes = container();
    processes[1].files[0].0 = 9;
    processes[1].files.push((0, terminal_side(0x70, 0x99, session)));
    processes
}

/// The file of linuxd's netlink socket `id`, which linuxd opened beneath
/// its root, by no path the kernel keeps.
fn netlink_file(token: u64, id: u64) -> Vec<u8> {
    file_record(token, FileKind::File, |writer| {
        NodeState { kind: 1, size: 0, links: 1, number: linuxd::NODE_BASE + id }.write(writer);
    })
}

/// linuxd's state with netlink socket `id`, the last it made, which
/// process 1 made and which has an answer queued, as linuxd describes it.
fn netlink_state(id: u64) -> serde_json::Value {
    let socket = serde_json::json!({
        "kind": 3, "portid": 0, "bound": false, "groups": 0, "sndbuf": 212_992,
        "rcvbuf": 212_992, "pass_cred": false, "options": 0, "queue": ["1400000003000200"],
        "dump": null, "max_receive": 0, "overrun": false,
        "origin": {"process": 1, "space": {"control": false}}
    });
    serde_json::json!({"version": 1, "netlink": {"last": id, "sockets": {id.to_string(): socket}}})
}

/// A UDP socket's open file: its socket's record after its file's, as
/// `describe` writes them.
fn udp_socket(token: u64) -> Vec<u8> {
    inet_socket(token, |writer| write_socket(writer, SocketKind::Datagram, false, false, false))
}

/// A network socket's open file, its socket's record what `write` writes.
fn inet_socket(token: u64, write: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    let mut bytes = file_record(token, FileKind::Inet, |_| {});
    bytes.extend(record(RecordKind::Socket, write));
    bytes
}

/// A TCP socket that is connected, or that listens with that connection
/// waiting for its `accept`.
fn tcp_socket(token: u64, waiting: bool) -> Vec<u8> {
    let end = |last, port| Endpoint { address: Some(Address::V4([10, 88, 0, last])), port };
    let connection = Connection {
        state: TcpState::Established,
        local: end(2, 8080),
        remote: end(3, 41_000),
        send_unacknowledged: 16,
        send_next: 16,
        receive_first: 77,
        ack_sent: Some(77),
        window_sent: 512,
        window_shift: 7,
        remote_window_scale: Some(7),
        remote_window: 1 << 20,
        remote_has_sack: true,
        remote_mss: 1460,
        timestamp: None,
        remote_timestamp: 0,
        receive_len: 0,
        send_len: 0,
    };
    inet_socket(token, |writer| {
        if waiting {
            write_socket(writer, SocketKind::Listener, false, false, false);
            end(2, 8080).write(writer, tags::socket::LOCAL);
            writer.u32(tags::socket::BACKLOG, 128);
            connection.write(writer, tags::socket::WAITING);
        } else {
            write_socket(writer, SocketKind::Connection, false, false, false);
            connection.write(writer, tags::socket::CONNECTION);
        }
    })
}

fn counter(token: u64) -> Vec<u8> {
    file_record(token, FileKind::Counter, |writer| {
        Counter { value: 3, semaphore: false }.write(writer);
    })
}

/// A process of the fake container.
#[derive(Debug, Clone)]
struct Proc {
    pid: u32,
    machine: u64,
    parent: u32,
    threads: Vec<u32>,
    /// Its descriptors, and the record of the file each holds.
    files: Vec<(u32, Vec<u8>)>,
    areas: Vec<Area>,
    /// The kernel's refusal of it.
    refused: Option<&'static str>,
    /// Whether it holds itself with the copy right, which `process_of`
    /// needs: a fork's child does, a process the keeper made does not.
    holds_itself: bool,
    /// Whether its heap's pages are still its parent's, as a fork left
    /// them.
    forked: bool,
    /// Whether its space notes the pages written, as one a pre-dump saved
    /// does, but not one an exec made since.
    notes: bool,
    /// The exit code of a zombie.
    ended: Option<u64>,
}

impl Proc {
    /// Process `pid`, a child of `parent`, with one thread, a program and
    /// a heap.
    fn new(pid: u32, parent: u32) -> Proc {
        Proc {
            pid,
            machine: 4000 + u64::from(pid),
            parent,
            threads: vec![pid],
            files: Vec::new(),
            areas: vec![
                area(TEXT, 2, RegionKind::PrivateFile, b"/bin/app"),
                area(HEAP, 3, RegionKind::PrivateAnonymous, b""),
            ],
            refused: None,
            holds_itself: parent != 0,
            forked: false,
            notes: true,
            ended: None,
        }
    }

    /// Process `pid`, a child of `parent` that exited with `code` and
    /// waits for it: its threads, memory and files went with its end, and
    /// so did the capability it held to itself.
    fn zombie(pid: u32, parent: u32, code: u64) -> Proc {
        Proc {
            threads: Vec::new(),
            areas: Vec::new(),
            holds_itself: false,
            ended: Some(code),
            ..Proc::new(pid, parent)
        }
    }
}

/// A mapping of `pages` pages at `start`.
fn area(start: u64, pages: u64, kind: RegionKind, path: &[u8]) -> Area {
    Area {
        start,
        end: start + pages * PAGE_SIZE,
        rights: 3,
        offset: 0,
        token: start,
        kind: kind as u32,
        flags: 0,
        path: path.to_vec(),
        name: Vec::new(),
    }
}

/// What a name the keeper binds a socket to shows: the inside ids the
/// container's map gives the person, 0, and the mode its file mode mask
/// of 022 leaves.
const KEEPERS_NAME: NameAccess = NameAccess { owner: 0, group: 0, mode: 0o755 };

/// A kernel that records each call in the words of the fake system of
/// `assemble`'s tests, which makes the objects.
struct Fake {
    system: System,
    processes: Vec<Proc>,
    /// Whether `pause` froze the domain already.
    paused: bool,
    /// Whether a freeze holds every thread.
    freezes: bool,
    /// How many threads do not settle.
    unsettled: u32,
    /// Whether `freeze` froze the domain, and no thaw has let it go.
    frozen_now: bool,
    /// Whether its threads settled since it was frozen.
    settled_now: bool,
    /// The process each slot the fake gave holds, by number.
    slots: BTreeMap<u32, u32>,
    /// The process of each space, by number.
    spaces: BTreeMap<u32, u32>,
    /// The threads a restore made, by process slot.
    made_threads: BTreeMap<u32, u64>,
    /// The System V objects' records.
    ipc: Vec<Vec<u8>>,
    /// The node each path names in the view; any other names none.
    nodes: BTreeMap<Vec<u8>, u64>,
    /// The records of the files in flight that no process holds.
    flying: Vec<Vec<u8>>,
    /// The SocketType of each Unix socket made alone, by slot.
    socket_kinds: BTreeMap<u32, u32>,
    /// The name each Unix socket was bound to, by slot.
    bound: BTreeMap<u32, Vec<u8>>,
    /// What each socket's name in the view shows.
    names: BTreeMap<Vec<u8>, NameAccess>,
    /// The connected stream sockets, by slot: the ends of a stream pair,
    /// and a stream socket that connected.
    connected_streams: BTreeSet<u32>,
    /// The files a restore has put in flight, by slot.
    sent: BTreeSet<u32>,
}

impl Fake {
    fn new(processes: Vec<Proc>) -> Fake {
        Fake {
            system: System::new(),
            processes,
            paused: false,
            freezes: true,
            unsettled: 0,
            frozen_now: false,
            settled_now: false,
            slots: BTreeMap::from([(FIRST, 1)]),
            spaces: BTreeMap::new(),
            made_threads: BTreeMap::new(),
            ipc: Vec::new(),
            nodes: BTreeMap::new(),
            flying: Vec::new(),
            socket_kinds: BTreeMap::new(),
            bound: BTreeMap::new(),
            names: BTreeMap::new(),
            connected_streams: BTreeSet::new(),
            sent: BTreeSet::new(),
        }
    }

    fn call(&mut self, words: String) -> Result<(), Failed> {
        self.system.call(words)
    }

    /// Fails `what` as the kernel fails a method on a process other than
    /// the caller's: it answers only while the domain is frozen, and, for
    /// a read of what the process holds (`settled`), once its threads have
    /// settled; invalid_argument otherwise.
    fn check_held(&self, what: &str, settled: bool) -> Result<(), Failed> {
        let frozen = self.paused || self.frozen_now;
        if frozen && (self.settled_now || !settled) {
            return Ok(());
        }
        Err(format!("{what}: invalid_argument"))
    }

    /// The process in slot `slot`.
    fn process(&self, slot: u32) -> &Proc {
        let pid = self.slots[&slot];
        self.processes.iter().find(|process| process.pid == pid).unwrap()
    }

    fn calls(&self) -> &[String] {
        &self.system.calls
    }

    fn at(&self, start: &str) -> usize {
        self.system.at(start)
    }

    fn has(&self, start: &str) -> bool {
        self.system.has(start)
    }

    /// The index of the first call that starts with `start` after call
    /// `after`.
    fn after(&self, after: usize, start: &str) -> usize {
        after
            + 1
            + self.calls()[after + 1..]
                .iter()
                .position(|call| call.starts_with(start))
                .unwrap_or_else(|| panic!("no call {start} after {after}: {:#?}", self.calls()))
    }

    /// The record of the file in flight that radix-process(2)'s IN_FLIGHT
    /// slot `slot` of process `pid` names, by its place among those of the
    /// socket there: the record a process holds it by, or its own in
    /// `flying`.
    fn in_flight(&self, pid: u32, slot: u32) -> Option<Vec<u8>> {
        let (fd, place) = ((slot & 0xffff) - SLOT_FD_BASE, (slot & !IN_FLIGHT) >> 16);
        let process = self.processes.iter().find(|process| process.pid == pid)?;
        let (_, socket) = process.files.iter().find(|(n, _)| *n == fd)?;
        let socket = FileRecord::read(socket).unwrap();
        let mut flying = socket.flights().flat_map(|flight| flight.files().map(|(t, _)| t));
        let token = flying.nth(usize::try_from(place).unwrap())?;
        let held = self.processes.iter().flat_map(|process| process.files.iter().map(|(_, r)| r));
        held.chain(&self.flying)
            .find(|record| FileRecord::read(record).unwrap().token == token)
            .cloned()
    }
}

impl Calls for Fake {
    fn system(&mut self) -> &mut dyn crate::hull::assemble::System {
        &mut self.system
    }

    fn frozen(&mut self) -> Result<bool, Failed> {
        self.call("frozen".into())?;
        Ok(self.paused)
    }
    fn freeze(&mut self) -> Result<bool, Failed> {
        self.call("freeze".into())?;
        self.frozen_now = true;
        Ok(self.freezes)
    }
    fn thaw(&mut self) -> Result<(), Failed> {
        self.call("thaw".into())?;
        (self.paused, self.frozen_now, self.settled_now) = (false, false, false);
        Ok(())
    }
    fn settle(&mut self, wait: Duration) -> Result<(bool, u32), Failed> {
        self.call(format!("settle {}", wait.as_secs()))?;
        self.settled_now = (self.paused || self.frozen_now) && self.unsettled == 0;
        Ok((self.unsettled == 0, self.unsettled))
    }
    fn set_quiet(&mut self, quiet: bool) -> Result<(), Failed> {
        self.call(format!("set_quiet {quiet}"))
    }
    fn sync(&mut self, _image: &Dir) -> Result<(), Failed> {
        self.call("sync".into())
    }
    fn stop(&mut self) {
        let _ = self.call("stop".into());
    }

    fn numbers(&mut self) -> Result<Vec<(u32, u64)>, Failed> {
        self.call("numbers".into())?;
        let mut numbers: Vec<(u32, u64)> =
            self.processes.iter().map(|p| (p.pid, p.machine)).collect();
        numbers.sort_unstable();
        Ok(numbers)
    }
    fn process_of(&mut self, machine: u64) -> Result<u32, Failed> {
        let slot = self.system.make(format!("process_of {machine}"))?;
        let process = self.processes.iter().find(|p| p.machine == machine).ok_or("gone")?;
        // The kernel gives a live process only as the process holds
        // itself, and a zombie a capability made for it.
        if process.ended.is_none() && !process.holds_itself {
            return Err("no such process".into());
        }
        self.slots.insert(slot, process.pid);
        Ok(slot)
    }
    fn machine_of(&mut self, number: u32) -> Result<u64, Failed> {
        self.call(format!("machine_of {number}"))?;
        Ok(4000 + u64::from(number))
    }
    fn clock_offsets(&mut self) -> Result<(i64, i64), Failed> {
        self.call("clock_offsets".into())?;
        Ok((-100, 50))
    }
    fn set_clock_offsets(&mut self, monotonic_ns: i64, boottime_ns: i64) -> Result<(), Failed> {
        self.call(format!("set_clock_offsets {monotonic_ns} {boottime_ns}"))
    }
    fn clocks(&mut self) -> Result<Clocks, Failed> {
        self.call("clocks".into())?;
        Ok(Clocks { monotonic_ns: 1_000, boottime_ns: 2_000, realtime_ns: 3_000_000_000 })
    }
    fn setting(&mut self, name: &str) -> Result<String, Failed> {
        self.call(format!("setting {name}"))?;
        // Each as a network space's file shows it at first.
        let value = match name {
            "ip_local_port_range" => "32768\t60999",
            "ping_group_range" => "1\t0",
            "ip_unprivileged_port_start" => "0",
            _ => "1",
        };
        Ok(format!("{value}\n"))
    }
    fn set_setting(&mut self, name: &str, value: &str) -> Result<(), Failed> {
        self.call(format!("set_setting {name} {value}"))
    }

    fn save(&mut self, process: u32) -> Result<Saved, Failed> {
        let found = self.process(process).clone();
        self.call(format!("save {}", found.pid))?;
        self.check_held("saving it", true)?;
        Ok(match (found.refused, found.ended) {
            (Some(why), _) => Saved::Refused(why),
            (None, Some(code)) => Saved::Record(zombie_record(found.pid, found.parent, code)),
            (None, None) => Saved::Record(process_record(found.pid, found.parent)),
        })
    }
    fn save_thread(&mut self, process: u32, index: u32) -> Result<Option<Saved>, Failed> {
        let found = self.process(process).clone();
        self.call(format!("save_thread {} {index}", found.pid))?;
        self.check_held("saving its thread", true)?;
        let tid = found.threads.get(index as usize);
        Ok(tid.map(|&tid| Saved::Record(thread_record(tid))))
    }
    fn descriptors(&mut self, process: u32) -> Result<Vec<u32>, Failed> {
        let found = self.process(process).clone();
        self.call(format!("descriptors {}", found.pid))?;
        self.check_held("its slots", true)?;
        Ok(found.files.iter().map(|(fd, _)| *fd).collect())
    }
    fn describe(
        &mut self,
        process: u32,
        slot: u32,
        data: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<Described, Failed> {
        let pid = self.process(process).pid;
        self.check_held("describing it", true)?;
        let record = if slot & IN_FLIGHT == 0 {
            let fd = slot - SLOT_FD_BASE;
            self.call(format!("describe {pid} {fd} at {offset}"))?;
            let found = self.process(process).files.iter().find(|(n, _)| *n == fd);
            found.ok_or("no such file")?.1.clone()
        } else {
            self.call(format!("describe {pid} in flight {slot:#x} at {offset}"))?;
            self.in_flight(pid, slot).ok_or("no such file in flight")?
        };
        let data_size = FileRecord::read(&record).unwrap().data_size();
        // The queues' bytes, as many as the record counts.
        let bytes = vec![0x5a; usize::try_from(data_size).unwrap()];
        File::from(data.try_clone_to_owned().unwrap()).write_all_at(&bytes, offset).unwrap();
        Ok(Described::File { record, data_size })
    }
    fn copy_content(
        &mut self,
        process: u32,
        slot: u32,
        max: u64,
        to: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<Option<u64>, Failed> {
        let pid = self.process(process).pid;
        self.call(format!("copy_content {pid} {} {max} at {offset}", slot - SLOT_FD_BASE))?;
        self.check_held("reading its content", false)?;
        File::from(to.try_clone_to_owned().unwrap()).write_all_at(b"gone", offset).unwrap();
        Ok(Some(4))
    }
    fn ipc_records(&mut self) -> Result<Vec<Vec<u8>>, Failed> {
        self.call("ipc_records".into())?;
        Ok(self.ipc.clone())
    }
    fn digest(&mut self, path: &[u8]) -> Result<String, Failed> {
        self.call(format!("digest {}", String::from_utf8_lossy(path)))?;
        Ok(DIGEST.into())
    }
    fn node_at(&mut self, path: &[u8]) -> Result<Option<u64>, Failed> {
        self.call(format!("node_at {}", String::from_utf8_lossy(path)))?;
        Ok(self.nodes.get(path).copied())
    }
    fn name_access(&mut self, path: &[u8]) -> Result<Option<NameAccess>, Failed> {
        self.call(format!("name_access {}", String::from_utf8_lossy(path)))?;
        Ok(self.names.get(path).copied())
    }

    fn space_of(&mut self, process: u32) -> Result<u32, Failed> {
        let space = self.system.make(format!("space_of {process}"))?;
        if let Some(&pid) = self.slots.get(&process) {
            self.spaces.insert(space, pid);
        }
        Ok(space)
    }
    fn regions(&mut self, space: u32) -> Result<Vec<Area>, Failed> {
        let pid = self.spaces[&space];
        self.call(format!("regions {pid}"))?;
        Ok(self.processes.iter().find(|p| p.pid == pid).unwrap().areas.clone())
    }
    fn save_pages(
        &mut self,
        space: u32,
        range: (u64, u64),
        file: BorrowedFd<'_>,
        offset: u64,
        written_only: bool,
    ) -> Result<Option<Vec<PageRun>>, Failed> {
        let pid = self.spaces[&space];
        let (start, size) = range;
        self.call(format!("save_pages {pid} {start:#x} {size:#x} {written_only}"))?;
        let pages = size / PAGE_SIZE;
        let run = |kind: PageRunKind| PageRun {
            address: start,
            pages,
            from_process: 0,
            from_address: 0,
            kind: kind as u32,
            reserved: 0,
        };
        let process = self.processes.iter().find(|process| process.pid == pid).unwrap();
        if written_only {
            return Ok(process.notes.then(|| vec![run(PageRunKind::Unchanged)]));
        }
        if process.forked && start == HEAP {
            let from_process = 4000 + u64::from(process.parent);
            return Ok(Some(vec![PageRun {
                from_process,
                from_address: HEAP,
                ..run(PageRunKind::Shared)
            }]));
        }
        let file = File::from(file.try_clone_to_owned().unwrap());
        let fill = u8::try_from(pid).unwrap();
        file.write_all_at(&vec![fill; usize::try_from(size).unwrap()], offset).unwrap();
        Ok(Some(vec![run(PageRunKind::Written)]))
    }
    fn track_writes(&mut self, space: u32) -> Result<(), Failed> {
        let pid = self.spaces[&space];
        self.call(format!("track_writes {pid}"))
    }

    fn restore(
        &mut self,
        process: u32,
        record: &[u8],
        parent: u32,
        base_filter: &[u8],
    ) -> Result<(), Failed> {
        let pid = radix_checkpoint::process::ProcessRecord::read(record).unwrap().numbers.pid;
        self.slots.insert(process, pid);
        self.call(format!(
            "restore {pid} in {process} parent {parent} filter {}",
            base_filter.len()
        ))?;
        self.check_held("restoring it", false)
    }
    fn restore_thread(&mut self, process: u32, record: &[u8]) -> Result<u64, Failed> {
        let tid = radix_checkpoint::thread::ThreadRecord::read(record).unwrap().number;
        self.call(format!("restore_thread {} {tid}", self.slots[&process]))?;
        self.check_held("restoring the thread", false)?;
        *self.made_threads.entry(process).or_default() += 1;
        Ok(u64::from(tid))
    }
    fn map(&mut self, space: u32, map: &Map) -> Result<(), Failed> {
        self.call(format!("map {space} {map:?}"))
    }
    fn map_vdso(
        &mut self,
        space: u32,
        at: u64,
        build_id: &[u8],
        entries: u32,
    ) -> Result<bool, Failed> {
        self.call(format!("map_vdso {space} {at:#x} {} {entries}", build_id.len()))?;
        Ok(false)
    }
    fn load_pages(
        &mut self,
        space: u32,
        at: u64,
        _file: BorrowedFd<'_>,
        offset: u64,
        pages: u64,
    ) -> Result<(), Failed> {
        self.call(format!("load_pages {space} {at:#x} from {offset} {pages}"))
    }
    fn share_pages(
        &mut self,
        space: u32,
        from: (u32, u64),
        at: u64,
        pages: u64,
    ) -> Result<(), Failed> {
        self.call(format!("share_pages {space} {at:#x} from {} {:#x} {pages}", from.0, from.1))
    }

    fn make(&mut self, how: &Make) -> Result<u32, Failed> {
        let words = match how {
            Make::Open { path, .. } => format!("open {}", String::from_utf8_lossy(path)),
            Make::Ghost { path, .. } => format!("ghost {}", String::from_utf8_lossy(path)),
            other => format!("{other:?}"),
        };
        let slot = self.system.make(format!("make {words}"))?;
        if let Make::Socket { kind } = how {
            self.socket_kinds.insert(slot, *kind);
        }
        Ok(slot)
    }
    fn make_pair(&mut self, pair: Pair) -> Result<(u32, u32), Failed> {
        let first = self.system.make(format!("make_pair {pair:?}"))?;
        let second = self.system.make(format!("make_pair {pair:?} other"))?;
        // A datagram pair's ends are connected to each other, but neither
        // is a connected stream socket.
        if let Pair::Sockets { kind } = pair
            && kind != SocketType::Datagram.raw()
        {
            self.connected_streams.extend([first, second]);
        }
        Ok((first, second))
    }
    fn bind(&mut self, socket: u32, path: &[u8]) -> Result<(), Failed> {
        self.call(format!("bind {socket} {}", String::from_utf8_lossy(path)))?;
        self.bound.insert(socket, path.to_vec());
        self.names.insert(path.to_vec(), KEEPERS_NAME);
        Ok(())
    }
    /// As the kernel through the container's view: the keeper, in no user
    /// map, has no capabilities in it, so it changes the mode of a name
    /// that shows its own inside ids, and is refused any other owner or
    /// group, which leaves the name as it was.
    fn give_name_access(&mut self, path: &[u8], access: NameAccess) -> Result<NameAccess, Failed> {
        let text = String::from_utf8_lossy(path).into_owned();
        self.call(format!(
            "give_name_access {text} {}:{} {:o}",
            access.owner, access.group, access.mode
        ))?;
        let name = self.names.get_mut(path).ok_or_else(|| format!("{text}: not_found"))?;
        name.mode = access.mode;
        Ok(*name)
    }
    fn listen(&mut self, socket: u32, backlog: u32) -> Result<(), Failed> {
        self.call(format!("listen {socket} {backlog}"))
    }
    fn connect(&mut self, socket: u32, path: &[u8]) -> Result<(), Failed> {
        self.call(format!("connect {socket} {}", String::from_utf8_lossy(path)))?;
        if self.socket_kinds.get(&socket).is_some_and(|&k| k != SocketType::Datagram.raw()) {
            self.connected_streams.insert(socket);
        }
        Ok(())
    }
    fn write_file(
        &mut self,
        file: u32,
        at: u64,
        _from: BorrowedFd<'_>,
        extent: (u64, u64),
    ) -> Result<(), Failed> {
        self.call(format!("write_file {file} {at} {} {}", extent.0, extent.1))
    }
    fn set_size(&mut self, file: u32, size: u64) -> Result<(), Failed> {
        self.call(format!("set_size {file} {size}"))
    }
    fn seal(&mut self, file: u32, seals: u32) -> Result<(), Failed> {
        self.call(format!("seal {file} {seals}"))
    }
    fn watch_add(&mut self, file: u32, path: &[u8], mask: u32) -> Result<(), Failed> {
        self.call(format!("watch_add {file} {} {mask}", String::from_utf8_lossy(path)))
    }
    fn restore_file(
        &mut self,
        file: u32,
        record: &[u8],
        data: (BorrowedFd<'_>, u64),
        passed: &[u32],
    ) -> Result<(), Failed> {
        let record = FileRecord::read(record).unwrap();
        let token = record.token;
        self.call(format!("restore_file {file} {token:#x} at {} passing {passed:?}", data.1))?;
        if self.sent.contains(&file) {
            return Err("restoring it: busy, as it has been sent".into());
        }
        let bound = self.bound.get(&file).map(Vec::as_slice);
        let unix = record.kind == FileKind::UnixSocket;
        if unix && !may_take_name(record.name, bound, self.connected_streams.contains(&file)) {
            return Err("restoring it: not permitted to take its name".into());
        }
        self.sent.extend(passed);
        Ok(())
    }
    fn restore_socket(
        &mut self,
        record: &[u8],
        _data: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<u32, Failed> {
        self.system.make(format!("restore_socket {} at {offset}", record.len()))
    }
    fn ipc_restore(
        &mut self,
        record: &[u8],
        _data: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<(), Failed> {
        self.call(format!("ipc_restore {} at {offset}", record.len()))
    }
    fn queue_add(
        &mut self,
        queue: u32,
        target: Option<u32>,
        watch: &QueueWatch,
    ) -> Result<(), Failed> {
        self.call(format!("queue_add {queue} {target:?} {}", watch.ident))
    }
}

/// A new empty folder for a test.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hull-checkpoint-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn open(path: &Path) -> Dir {
    Dir::open(path.to_str().unwrap()).unwrap()
}

/// A container of process 1, its child 2 with a counter, a file and a
/// pipe to 1, and 3, a child of 2, with two threads.
fn container() -> Vec<Proc> {
    let mut first = Proc::new(1, 0);
    first.files =
        vec![(0, pipe_end(0x21, 0x20, Way::Reads)), (4, plain_file(0x30, b"/etc/hosts", 1))];
    let mut second = Proc::new(2, 1);
    second.files = vec![(3, pipe_end(0x22, 0x20, Way::Writes)), (5, counter(0x40))];
    let mut third = Proc::new(3, 2);
    third.threads = vec![3, 8];
    third.files = vec![(5, counter(0x40))];
    // The numbers list them out of tree order.
    vec![third, first, second]
}

/// The namespaces of a container with one of its own of every type.
fn own_namespaces() -> Namespaces {
    let new = Membership::New;
    Namespaces { pid: new, ipc: new, uts: new, mount: new, cgroup: new, user: new }
}

/// A checkpoint request of the container `checkpoint-test`.
fn request(options: Options) -> save::Request<'static> {
    save::Request {
        id: "checkpoint-test",
        options,
        parent: None,
        noted_since: None,
        first: (FIRST, 4001),
        exec: &[],
        own_space: true,
        in_space: true,
        namespaces: own_namespaces(),
        linuxd: CONTROL,
    }
}

/// Checkpoints `fake` with `request` to a new folder `name`: the result,
/// and the folder.
fn checkpoint(
    fake: &mut Fake,
    request: &save::Request<'_>,
    name: &str,
) -> (Result<Done, String>, PathBuf) {
    let dir = folder(name);
    (checkpoint_to(fake, request, &dir), dir)
}

/// Checkpoints `fake` with `request` to the folder `dir`, whatever it
/// holds.
fn checkpoint_to(fake: &mut Fake, request: &save::Request<'_>, dir: &Path) -> Result<Done, String> {
    let (image, work) = (Folder::new(open(dir)), Folder::new(open(dir)));
    save::checkpoint(fake, request, &image, &work)
}

/// A pre-dump of `processes` in a new folder `name`, read.
fn pre_dump_of(name: &str, processes: Vec<Proc>) -> (Image, PathBuf) {
    let options = Options { pre_dump: true, ..Options::default() };
    let (done, dir) = checkpoint(&mut Fake::new(processes), &request(options), name);
    let image = Image::read(&open(&dir)).unwrap();
    assert_eq!(done.unwrap().noted_since, Some(image.header.clocks));
    (image, dir)
}

/// The checkpoint after the pre-dump `parent`, in the folder `path`.
fn request_since<'a>(options: Options, path: &'a str, parent: &'a Image) -> save::Request<'a> {
    save::Request {
        parent: Some((path, parent)),
        noted_since: Some(parent.header.clocks),
        ..request(options)
    }
}

#[test]
fn a_checkpoint_freezes_settles_and_quiets_before_it_saves_then_stops() {
    let mut fake = Fake::new(container());
    let (done, _) = checkpoint(&mut fake, &request(Options::default()), "order");
    let done = done.unwrap();
    assert!(done.stopped);
    let frozen = fake.at("freeze");
    let settled = fake.after(frozen, "settle 5");
    let quiet = fake.after(settled, "set_quiet true");
    let saved = fake.after(quiet, "save ");
    let described = fake.after(saved, "describe ");
    let memory = fake.after(described, "save_pages ");
    // The image is on its disk before the container is gone: its files,
    // then `hull.json`.
    let synced = fake.after(*places_of(&fake, &["save_pages "]).last().unwrap(), "sync");
    let stopped = fake.after(fake.after(synced, "sync"), "stop");
    assert!(stopped > memory);
    assert!(stopped == fake.calls().len() - 1, "{:#?}", fake.calls());
    // Stopped with the space quiet, so no peer hears of it; never thawed.
    assert!(!fake.has("thaw") && !fake.has("set_quiet false"), "{:#?}", fake.calls());
    // Process 1 is the keeper's own; the rest come from their numbers.
    assert_eq!(fake.system.all("process_of").len(), 2);
    assert!(!fake.has("track_writes"));
    assert_eq!(done.stats.pages_written, 3 * 5);
    assert_eq!(done.stats.pages_scanned, 3 * 5);
}

#[test]
fn leave_running_lets_the_space_speak_and_thaws() {
    let mut fake = Fake::new(container());
    let options = Options { leave_running: true, ..Options::default() };
    let (done, _) = checkpoint(&mut fake, &request(options), "leave");
    assert!(!done.unwrap().stopped);
    let spoke = fake.at("set_quiet false");
    fake.after(spoke, "thaw");
    assert!(!fake.has("stop") && !fake.has("sync"));
}

#[test]
fn a_checkpoint_that_fails_leaves_no_image_and_none_of_its_files() {
    // Over an older image, whose `hull.json` would name files that are the
    // failed one's.
    for failing in ["save_pages", "clocks", "sync"] {
        let (_, dir) = image_dir("failed-over", container());
        let mut fake = Fake::new(container());
        fake.system.failing = Some(failing);
        checkpoint_to(&mut fake, &request(Options::default()), &dir).unwrap_err();
        assert!(fake.has("thaw") && !fake.has("stop"), "{failing}");
        assert!(!dir.join(image::HEADER).exists(), "{failing}");
        assert!(!dir.join(image::pages_name(1)).exists(), "{failing}");
        assert!(!dir.join(image::FILES_DATA).exists(), "{failing}");
        assert!(dir.join(log::DUMP).exists());
    }
}

#[test]
fn a_checkpoint_refused_before_it_writes_leaves_an_older_image_whole() {
    let (older, dir) = image_dir("refused-over", container());
    let mut fake = Fake::new(container());
    fake.processes[2].refused = Some("it is traced");
    checkpoint_to(&mut fake, &request(Options::default()), &dir).unwrap_err();
    assert_eq!(Image::read(&open(&dir)).unwrap().header, older.header);
}

#[test]
fn a_checkpoint_whose_times_cannot_be_written_is_done_all_the_same() {
    let dir = folder("no-stats");
    // A folder in the file's place.
    std::fs::create_dir(dir.join(stats::DUMP)).unwrap();
    let mut fake = Fake::new(container());
    let done = checkpoint_to(&mut fake, &request(Options::default()), &dir).unwrap();
    assert!(done.stopped);
    Image::read(&open(&dir)).unwrap();
    let log = std::fs::read_to_string(dir.join(log::DUMP)).unwrap();
    assert!(log.contains("the times and counts are not written: stats-dump: "), "{log}");
}

/// The places among `fake`'s calls of those that start with one of
/// `starts`.
fn places_of(fake: &Fake, starts: &[&str]) -> Vec<usize> {
    let calls = fake.calls().iter().enumerate();
    calls
        .filter(|(_, call)| starts.iter().any(|start| call.starts_with(start)))
        .map(|(n, _)| n)
        .collect()
}

#[test]
fn every_read_of_a_containers_processes_comes_while_they_are_frozen_and_settled() {
    // The fake answers a method on another process than the keeper's only
    // then, as the kernel does: `slots_used` answered no other process
    // at all, and every checkpoint failed at its first descriptor.
    let mut fake = Fake::new(container());
    let options = Options { leave_running: true, ..Options::default() };
    let (done, _) = checkpoint(&mut fake, &request(options), "held");
    done.unwrap();
    let (settled, thawed) = (fake.at("settle"), fake.at("thaw"));
    let reads = places_of(&fake, &["save ", "save_thread ", "descriptors ", "describe "]);
    assert!(reads.iter().all(|&n| settled < n && n < thawed), "{:#?}", fake.calls());
    let descriptors = fake.system.all("descriptors");
    assert_eq!(descriptors, ["descriptors 1", "descriptors 2", "descriptors 3"]);
}

#[test]
fn a_paused_container_is_left_frozen() {
    let mut fake = Fake::new(container());
    fake.paused = true;
    let options = Options { leave_running: true, ..Options::default() };
    let (done, _) = checkpoint(&mut fake, &request(options), "paused");
    done.unwrap();
    assert!(!fake.has("freeze") && !fake.has("thaw"), "{:#?}", fake.calls());
    assert!(fake.has("settle"));
}

#[test]
fn threads_that_do_not_settle_are_counted_and_the_container_thawed() {
    let mut fake = Fake::new(container());
    fake.unsettled = 3;
    let (done, dir) = checkpoint(&mut fake, &request(Options::default()), "unsettled");
    assert_eq!(done.unwrap_err(), "3 of the container's threads did not settle within 5 s");
    assert!(fake.has("thaw") && !fake.has("save ") && !fake.has("stop"));
    assert!(!fake.has("set_quiet"), "{:#?}", fake.calls());
    let log = std::fs::read_to_string(dir.join(log::DUMP)).unwrap();
    assert!(log.contains("did not settle"), "{log}");
}

#[test]
fn a_freeze_that_does_not_hold_thaws_and_says_so() {
    let mut fake = Fake::new(container());
    fake.freezes = false;
    let (done, _) = checkpoint(&mut fake, &request(Options::default()), "unfrozen");
    assert_eq!(done.unwrap_err(), "could not freeze the container's processes within 10 s");
    assert!(fake.has("thaw") && !fake.has("settle"));
}

#[test]
fn each_refusal_names_what_and_leaves_the_container_running() {
    // What each case changes in the container.
    type Change = fn(&mut Vec<Proc>);
    let cases: [(&str, Change, &str); 9] = [
        (
            "stray",
            |p| {
                // A process whose parent is outside the container, which the
                // kernel gives though the keeper names no session of it.
                let mut stray = Proc::new(9, 0);
                stray.holds_itself = true;
                p.push(stray);
            },
            "process 9 was started by `hull exec`",
        ),
        ("traced", |p| p[2].refused = Some("it is traced"), "process 2: it is traced"),
        (
            "lock",
            |p| {
                let locked = file_record(0x50, FileKind::File, |writer| {
                    writer.bytes(tags::file::PATH, b"/data/db");
                    NodeState { kind: 1, size: 4, links: 1, number: 9 }.write(writer);
                    Lock { process: 0, whole: true, exclusive: true, start: 0, end: u64::MAX }
                        .write(writer);
                });
                p[1].files.push((7, locked));
            },
            "descriptor 7 of process 1: it holds a lock: checkpoint with --file-locks",
        ),
        (
            "outside",
            |p| p[0].files.push((6, pipe_end(0x60, 0x61, Way::Writes))),
            "descriptor 6 of process 3: a pipe whose other end is outside the container",
        ),
        (
            "device",
            |p| p[1].areas.push(area(0x100_0000, 1, RegionKind::Other, b"")),
            "process 1 maps frames, a ring or a device at 0x1000000",
        ),
        (
            "segment",
            |p| p[2].areas.push(area(0x100_0000, 1, RegionKind::Segment, b"")),
            "process 2 maps a System V segment at 0x1000000 that is not of an IPC namespace",
        ),
        (
            "removed",
            |p| {
                let flags = RegionFlags::DELETED.bits() | RegionFlags::MAY_WRITE.bits();
                let region = area(0x100_0000, 1, RegionKind::SharedFile, b"/data/old.db");
                p[1].areas.push(Area { flags, ..region });
            },
            "process 1 maps /data/old.db at 0x1000000, a file that was removed",
        ),
        (
            // The fake has no file there.
            "moved",
            |p| p[1].areas.push(area(0x100_0000, 1, RegionKind::SharedFile, b"/data/new.db")),
            "process 1 maps /data/new.db at 0x1000000, a file that is no longer at that path",
        ),
        (
            "vdso",
            |p| p[1].areas.push(area(TEXT, 2, RegionKind::Vdso, b"")),
            "process 1's thread 1 is inside the vDSO, where a restore cannot let it go on",
        ),
    ];
    for (name, change, said) in cases {
        let mut processes = container();
        change(&mut processes);
        let mut fake = Fake::new(processes);
        let (done, _) = checkpoint(&mut fake, &request(Options::default()), name);
        let why = done.unwrap_err();
        assert!(why.starts_with(said), "{name}: {why}");
        assert!(fake.has("thaw") && fake.has("set_quiet false"), "{name}: {:#?}", fake.calls());
        assert!(!fake.has("stop"), "{name}");
    }
}

#[test]
fn a_container_in_its_makers_or_anothers_ipc_namespace_or_numbers_is_refused_before_freezing() {
    let cases = [
        (
            "maker-ipc",
            Namespaces { ipc: Membership::Maker, ..own_namespaces() },
            "the container is in its maker's IPC namespace, whose System V objects are",
        ),
        (
            "joined-ipc",
            Namespaces { ipc: Membership::Of(77), ..own_namespaces() },
            "the container is in the IPC namespace of process 77, whose System V objects",
        ),
        (
            "joined-pid",
            Namespaces { pid: Membership::Of(77), ..own_namespaces() },
            "the container shares the process numbers of process 77,",
        ),
    ];
    for (name, namespaces, said) in cases {
        let mut fake = Fake::new(container());
        let asked = save::Request { namespaces, ..request(Options::default()) };
        let (done, _) = checkpoint(&mut fake, &asked, name);
        let why = done.unwrap_err();
        assert!(why.starts_with(said), "{name}: {why}");
        assert!(!fake.has("frozen") && !fake.has("freeze"), "{name}: {:#?}", fake.calls());
    }
}

#[test]
fn a_network_socket_on_the_persons_own_network_is_refused_and_the_container_goes_on() {
    let mut processes = container();
    processes[2].files.push((7, udp_socket(0xa0)));
    let mut fake = Fake::new(processes);
    let asked = save::Request { own_space: false, in_space: false, ..request(Options::default()) };
    let (done, _) = checkpoint(&mut fake, &asked, "host-udp");
    assert_eq!(
        done.unwrap_err(),
        "descriptor 7 of process 2: a network socket on the person's own network, which a \
         restore cannot make again: give the container a network namespace"
    );
    assert!(fake.has("thaw") && !fake.has("stop") && !fake.has("set_quiet"));
}

#[test]
fn a_process_hull_exec_started_is_refused_by_name_before_it_is_asked_for() {
    let mut processes = container();
    // The keeper made it, so it does not hold itself as `process_of` needs.
    processes.push(Proc::new(9, 0));
    let unnamed = request(Options::default());
    let (done, _) = checkpoint(&mut Fake::new(processes.clone()), &unnamed, "exec-unnamed");
    assert_eq!(done.unwrap_err(), "no such process");
    let mut fake = Fake::new(processes);
    let named = save::Request { exec: &[4009], ..request(Options::default()) };
    let (done, _) = checkpoint(&mut fake, &named, "exec");
    assert_eq!(
        done.unwrap_err(),
        "process 9 was started by `hull exec`, whose processes are the keeper's children: a \
         checkpoint carries none"
    );
    assert!(!fake.has("process_of 4009"), "{:#?}", fake.calls());
    assert!(fake.has("thaw") && fake.has("set_quiet false") && !fake.has("stop"));
}

#[test]
fn a_pre_dump_writes_memory_alone_tracks_writes_and_goes_on() {
    let mut fake = Fake::new(container());
    let options = Options { pre_dump: true, ..Options::default() };
    let (done, dir) = checkpoint(&mut fake, &request(options), "pre-dump");
    assert!(!done.unwrap().stopped);
    assert!(!fake.has("save_thread") && !fake.has("describe") && !fake.has("set_quiet"));
    assert_eq!(fake.system.all("track_writes").len(), 3);
    assert!(fake.has("thaw") && !fake.has("stop"));
    let image = Image::read(&open(&dir)).unwrap();
    assert!(image.header.options.pre_dump && image.files.is_empty());
    assert!(!dir.join(image::process_name(1)).exists());
}

#[test]
fn a_checkpoint_with_a_parent_writes_only_what_changed() {
    let (parent, _) = pre_dump_of("parent", container());
    let mut fake = Fake::new(container());
    // Process 3 is another process of the same number now.
    fake.processes[0].machine = 7003;
    let asked = request_since(Options::default(), "../parent", &parent);
    let (done, child) = checkpoint(&mut fake, &asked, "child");
    let done = done.unwrap();
    assert_eq!(done.stats.pages_skipped_parent, 2 * 5);
    assert_eq!(done.stats.pages_written, 5);
    assert!(fake.has("save_pages 3 0x400000 0x2000 false"), "{:#?}", fake.calls());
    assert!(fake.has("save_pages 1 0x400000 0x2000 true"));
    let image = Image::read(&open(&child)).unwrap();
    assert_eq!(image.header.parent.as_deref(), Some("../parent"));

    // A full image is no parent.
    let mut asked = request(Options::default());
    let full = Image::read(&open(&child)).unwrap();
    asked.parent = Some(("../full", &full));
    let (done, _) = checkpoint(&mut Fake::new(container()), &asked, "not-parent");
    assert_eq!(done.unwrap_err(), "--parent-path ../full: the parent image is no pre-dump");
}

#[test]
fn a_checkpoint_writes_every_page_when_none_are_noted_since_its_parent() {
    let (parent, _) = pre_dump_of("noted-parent", container());
    let leave = Options { leave_running: true, ..Options::default() };
    let since = Some(parent.header.clocks);
    // One without a parent leaves the notes as they are.
    let asked = save::Request { noted_since: since, ..request(leave) };
    let (done, _) = checkpoint(&mut Fake::new(container()), &asked, "noted-alone");
    assert_eq!(done.unwrap().noted_since, since);
    // One with it writes what is noted, which is noted anew since.
    let asked = request_since(leave, "../noted-parent", &parent);
    let (done, _) = checkpoint(&mut Fake::new(container()), &asked, "noted-first");
    let done = done.unwrap();
    assert_eq!((done.stats.pages_written, done.noted_since), (0, None));
    // So the next one with the same parent, as after one that failed.
    let other = Clocks { monotonic_ns: 1, ..parent.header.clocks };
    for noted_since in [None, Some(other)] {
        let asked = save::Request { noted_since, ..asked.clone() };
        let mut fake = Fake::new(container());
        let (done, dir) = checkpoint(&mut fake, &asked, "noted-second");
        assert_eq!(done.unwrap().stats.pages_written, 3 * 5);
        let log = std::fs::read_to_string(dir.join(log::DUMP)).unwrap();
        assert!(log.contains("since ../noted-parent are not known: every page is written"));
    }
}

#[test]
fn a_process_whose_space_an_exec_made_since_the_parent_is_written_whole() {
    let (parent, _) = pre_dump_of("exec-parent", container());
    let mut fake = Fake::new(container());
    fake.processes[2].notes = false;
    let asked = request_since(Options::default(), "../exec-parent", &parent);
    let (done, dir) = checkpoint(&mut fake, &asked, "exec-child");
    let done = done.unwrap();
    assert_eq!((done.stats.pages_written, done.stats.pages_skipped_parent), (5, 2 * 5));
    let image = Image::read(&open(&dir)).unwrap();
    let from: Vec<Source> = runs_of(&image, 2).into_iter().map(|run| run.from).collect();
    assert_eq!(from, [Source::Image { at: 0 }, Source::Image { at: 2 }]);
}

#[test]
fn a_run_the_parent_does_not_cover_is_written_whole() {
    let (parent, parent_dir) = pre_dump_of("cover-parent", vec![Proc::new(1, 0)]);
    let mut first = Proc::new(1, 0);
    // Anonymous memory where the program was, two pages on at the heap's
    // end, and a mapping of its own: the kernel says of each that no write
    // changed it.
    first.areas = vec![
        area(TEXT, 2, RegionKind::PrivateAnonymous, b""),
        area(HEAP, 5, RegionKind::PrivateAnonymous, b""),
        area(MOVED, 4, RegionKind::PrivateAnonymous, b""),
    ];
    let mut fake = Fake::new(vec![first]);
    let asked = request_since(Options::default(), "../cover-parent", &parent);
    let (done, dir) = checkpoint(&mut fake, &asked, "cover");
    let done = done.unwrap();
    assert_eq!((done.stats.pages_written, done.stats.pages_skipped_parent), (8, 3));
    let image = Image::read(&open(&dir)).unwrap();
    let run = |address, pages, from| Run { address, pages, from };
    assert_eq!(
        runs_of(&image, 1),
        [
            run(TEXT, 2, Source::Image { at: 0 }),
            run(HEAP, 3, Source::Parent),
            run(HEAP + 3 * PAGE_SIZE, 2, Source::Image { at: 2 }),
            run(MOVED, 4, Source::Image { at: 4 }),
        ]
    );
    read_and_restore(&dir, Some(&parent_dir)).unwrap();
}

#[test]
fn a_run_across_two_mappings_of_the_parent_or_the_other_process_is_one_of_each() {
    // The heap in two mappings, as `mprotect` of its last page leaves it.
    let split = || {
        let mut heap = area(HEAP, 2, RegionKind::PrivateAnonymous, b"");
        let mut last = area(HEAP + 2 * PAGE_SIZE, 1, RegionKind::PrivateAnonymous, b"");
        (heap.rights, last.rights) = (3, 1);
        [heap, last]
    };
    let mut first = Proc::new(1, 0);
    first.areas = split().into();
    let mut second = Proc::new(2, 1);
    second.forked = true;
    let (parent, _) = pre_dump_of("split-parent", vec![first.clone(), second.clone()]);
    let address = HEAP + 2 * PAGE_SIZE;
    let shared = [
        Run { address: HEAP, pages: 2, from: Source::Process { process: 1, address: HEAP } },
        Run { address, pages: 1, from: Source::Process { process: 1, address } },
    ];
    assert_eq!(runs_of(&parent, 2)[1..], shared);
    // And back in one, unchanged.
    first.areas = vec![area(HEAP, 3, RegionKind::PrivateAnonymous, b"")];
    let asked = request_since(Options::default(), "../split-parent", &parent);
    let (done, dir) = checkpoint(&mut Fake::new(vec![first, second]), &asked, "split");
    done.unwrap();
    let unchanged = [
        Run { address: HEAP, pages: 2, from: Source::Parent },
        Run { address, pages: 1, from: Source::Parent },
    ];
    assert_eq!(runs_of(&Image::read(&open(&dir)).unwrap(), 1), unchanged);
}

#[test]
fn the_image_reads_back_as_written_with_the_stats_and_log() {
    let mut fake = Fake::new(container());
    let (done, dir) = checkpoint(&mut fake, &request(Options::default()), "image");
    let done = done.unwrap();
    let image = Image::read(&open(&dir)).unwrap();
    let header = &image.header;
    assert_eq!(header.id, "checkpoint-test");
    let order: Vec<(u32, u32)> = header.processes.iter().map(|p| (p.pid, p.parent)).collect();
    assert_eq!(order, [(1, 0), (2, 1), (3, 2)]);
    assert_eq!(header.processes[2].threads, [3, 8]);
    let groups: Vec<(u32, u32)> = image
        .processes
        .iter()
        .map(|process| radix_checkpoint::process::ProcessRecord::read(&process.record).unwrap())
        .map(|record| (record.numbers.group, record.numbers.session))
        .collect();
    assert_eq!(groups, [(0, 0), (0, 0), (3, 0)]);
    // The container's clocks are the machine's moved by its offsets.
    assert_eq!((header.clocks.monotonic_ns, header.clocks.boottime_ns), (900, 2_050));
    assert_eq!(header.settings.len(), image::SETTINGS.len());
    assert_eq!(image.mapped["/bin/app"], DIGEST);
    // The counter two processes hold is one open file, held twice.
    let counter = image.files.iter().find(|file| file.token == 0x40).unwrap();
    assert_eq!(counter.holders.len(), 2);
    // The pipe is whole inside the container: no standard descriptor.
    assert!(image.files.iter().all(|file| file.stdio.is_none()));
    let pages = std::fs::read(dir.join(image::pages_name(3))).unwrap();
    assert_eq!(pages.len() as u64, 5 * PAGE_SIZE);
    assert!(pages.iter().all(|&byte| byte == 3));
    let dump = std::fs::read(dir.join(stats::DUMP)).unwrap();
    assert_eq!(dump[..8], [0x40, 0x59, 0x10, 0x55, 0x06, 0x33, 0x09, 0x57]);
    assert_eq!(dump, done.stats.bytes());
    let log = std::fs::read_to_string(dir.join(log::DUMP)).unwrap();
    assert!(log.contains("stopped the container"), "{log}");
}

#[test]
fn an_outside_end_held_as_process_1s_standard_descriptor_is_carried_as_it() {
    let mut processes = container();
    processes[1].files.push((1, pipe_end(0x70, 0x71, Way::Writes)));
    let mut fake = Fake::new(processes);
    let (done, dir) = checkpoint(&mut fake, &request(Options::default()), "stdio");
    done.unwrap();
    let image = Image::read(&open(&dir)).unwrap();
    let out = image.files.iter().find(|file| file.token == 0x70).unwrap();
    assert_eq!(out.stdio, Some(1));
}

#[test]
fn a_shell_s_own_opening_of_its_console_is_the_new_console_s_and_its_session_too() {
    // The terminal create was given, and /dev/tty as a shell opens it,
    // which a program it started holds too.
    let mut processes = container_with_a_terminal(1);
    processes[1].files.push((1, terminal_side(0x70, 0x99, 1)));
    processes[1].files.push((10, terminal_side(0x71, 0x99, 1)));
    processes[2].files.push((11, terminal_side(0x71, 0x99, 1)));
    let (image, dir) = image_of("console", processes);
    let marks = |token| {
        let file = image.files.iter().find(|file| file.token == token).unwrap();
        (file.stdio, file.console)
    };
    assert_eq!((marks(0x70), marks(0x71)), ((Some(0), false), (None, true)));

    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let open = format!("make Console {{ side: {}, rights: 3 }} -> ", STDIO[0]);
    let slot = |call: usize| fake.calls()[call].rsplit(' ').next().unwrap().to_string();
    // First the session, on a file of the keeper's own, then the shell's.
    let first = fake.at(&open);
    let given = fake.after(first, &format!("restore_file {} 0x70 ", slot(first)));
    let closed = fake.after(given, &format!("close {}", slot(first)));
    let again = fake.after(closed, &open);
    let shells = fake.after(again, &format!("restore_file {} 0x71 ", slot(again)));
    let process = fake.calls()[fake.at("restore 1 in")].split(' ').nth(3).unwrap().to_string();
    fake.after(shells, &format!("share {process} {} {} ", slot(again), SLOT_FD_BASE + 10));
    assert!(fake.has(&format!("share {process} {} {} ", STDIO[0], SLOT_FD_BASE)));
    assert!(!fake.has("make open /dev/tty"), "{:#?}", fake.calls());
}

#[test]
fn a_terminal_that_is_no_console_of_the_container_s_is_not_taken_for_it() {
    // One that controls no session of the container's is the terminal of
    // whoever ran it, whose settings stay as they are.
    let (image, dir) = image_of("console-outside", container_with_a_terminal(0));
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    assert!(!fake.has("make Console"), "{:#?}", fake.calls());
    // Another terminal from outside is still refused.
    let mut processes = container_with_a_terminal(1);
    processes[1].files.push((10, terminal_side(0x71, 0x98, 0)));
    let mut fake = Fake::new(processes);
    let (done, _) = checkpoint(&mut fake, &request(Options::default()), "console-other");
    let why = done.unwrap_err();
    assert!(why.contains("descriptor 10 of process 1: a terminal whose other end"), "{why}");
}

#[test]
fn a_file_of_the_machines_held_as_process_1s_standard_descriptor_is_carried_as_it() {
    let mut processes = container();
    // A shell's `>` opened the first for `create`, by the machine's path,
    // which names nothing in the view; the second by a path that names
    // another file there; the third is the container's own. Process 2's is
    // no standard descriptor of process 1's, and is opened by its path.
    processes[1].files.push((1, plain_file(0x71, b"/home/person/out.log", 1)));
    processes[1].files.push((2, plain_file(0x72, b"/etc/motd", 1)));
    processes[1].files.push((6, plain_file(0x72, b"/etc/motd", 1)));
    processes[1].files.push((7, plain_file(0x73, b"/var/log/app.log", 1)));
    processes[2].files.push((1, plain_file(0x74, b"/home/person/other.log", 1)));
    let mut fake = Fake::new(processes);
    fake.nodes.insert(b"/etc/motd".to_vec(), 8);
    fake.nodes.insert(b"/var/log/app.log".to_vec(), 7);
    let (done, dir) = checkpoint(&mut fake, &request(Options::default()), "stdio-file");
    done.unwrap();
    assert!(fake.has("node_at /home/person/out.log") && fake.has("node_at /etc/motd"));
    assert!(!fake.has("node_at /home/person/other.log"), "{:#?}", fake.calls());
    let log = std::fs::read_to_string(dir.join(log::DUMP)).unwrap();
    assert!(
        log.contains(
            "descriptor 1 of process 1 is /home/person/out.log of the machine, not of the \
             container: a restore gives it the runtime's"
        ),
        "{log}"
    );
    let image = Image::read(&open(&dir)).unwrap();
    let stdio = |token| image.files.iter().find(|file| file.token == token).unwrap().stdio;
    assert_eq!(
        [stdio(0x71), stdio(0x72), stdio(0x73), stdio(0x74)],
        [Some(1), Some(2), None, None]
    );

    let (restored, fake) = restore_image(&image, open(&dir), false, None);
    restored.unwrap();
    let process = fake.calls()[fake.at("restore 1 in")].split(' ').nth(3).unwrap().to_string();
    for (slot, fd) in [(STDIO[1], 1), (STDIO[2], 2), (STDIO[2], 6)] {
        assert!(fake.has(&format!("share {process} {slot} {} ", SLOT_FD_BASE + fd)), "{fd}");
    }
    assert!(fake.has("make open /var/log/app.log") && fake.has("make open /home/person/other.log"));
    assert!(!fake.has("make open /home/person/out.log") && !fake.has("make open /etc/motd"));
}

#[test]
fn a_failed_look_at_a_standard_descriptors_path_fails_the_checkpoint_by_name() {
    let mut processes = container();
    processes[1].files.push((1, plain_file(0x71, b"/home/person/out.log", 1)));
    let mut fake = Fake::new(processes);
    fake.system.failing = Some("node_at");
    let (done, _) = checkpoint(&mut fake, &request(Options::default()), "stdio-file-failed");
    let error = done.unwrap_err();
    assert!(error.contains("descriptor 1 of process 1: "), "{error}");
}

/// The folder `name` with an image of a container of process 1 alone,
/// which holds a counter and netlink socket 1: the image the reader's tests
/// change.
pub(super) fn small_image(name: &str) -> PathBuf {
    let mut first = Proc::new(1, 0);
    first.files = vec![(3, counter(0x40)), (4, netlink_file(0x50, 1))];
    let mut fake = Fake::new(vec![first]);
    fake.system.linuxd_state = netlink_state(1);
    let (done, dir) = checkpoint(&mut fake, &request(Options::default()), name);
    done.unwrap();
    dir
}

/// Where [`sharing`] maps its shared memory and its memory file, and the
/// tokens of their pages.
const SHARED: u64 = 0x100_0000;
const MEMORY_FILE: u64 = 0x200_0000;
const SHARED_TOKEN: u64 = 0x5000;
const MEMORY_FILE_TOKEN: u64 = 0x6000;

/// A container of process 1, which maps four pages of shared memory and
/// two of a memory file no process holds, and its child 2, which maps the
/// last two pages of that shared memory again and whose heap is still
/// process 1's, as a fork left it.
fn sharing() -> Vec<Proc> {
    let mut first = Proc::new(1, 0);
    let mut shared = area(SHARED, 4, RegionKind::SharedAnonymous, b"");
    shared.token = SHARED_TOKEN;
    let mut memory_file = area(MEMORY_FILE, 2, RegionKind::MemoryFile, b"/memfd:cache (deleted)");
    memory_file.token = MEMORY_FILE_TOKEN;
    memory_file.rights = 1;
    memory_file.flags = RegionFlags::SEALED.bits();
    first.areas.extend([shared, memory_file]);
    let mut second = Proc::new(2, 1);
    second.forked = true;
    let mut again = area(0x300_0000, 2, RegionKind::SharedAnonymous, b"");
    again.token = SHARED_TOKEN;
    again.offset = 2 * PAGE_SIZE;
    second.areas.push(again);
    vec![first, second]
}

/// A pre-dump of [`sharing`] in the folder `name-parent`, and a
/// checkpoint on it in `name`: the folders of a chain whose restore takes
/// the private pages from the parent, those a fork shared too.
pub(super) fn chain_image(name: &str) -> (PathBuf, PathBuf) {
    let (parent_image, parent) = pre_dump_of(&format!("{name}-parent"), sharing());
    let path = format!("../{}", parent.file_name().unwrap().to_string_lossy());
    let asked = request_since(Options::default(), &path, &parent_image);
    let (done, dir) = checkpoint(&mut Fake::new(sharing()), &asked, name);
    done.unwrap();
    (dir, parent)
}

/// Reads the image in `dir`, on its parent in `parent`, and restores it
/// through a fake: what failed, if anything did.
pub(super) fn read_and_restore(dir: &Path, parent: Option<&Path>) -> Result<(), String> {
    read_and_restore_by(dir, parent).0.map(drop)
}

/// Reads the image in `dir`, on its parent in `parent`, and restores it
/// through a fake: what came of it, and the fake if the image read.
fn read_and_restore_by(
    dir: &Path,
    parent: Option<&Path>,
) -> (Result<Restored, String>, Option<Fake>) {
    let read = || -> Result<(Image, Vec<Image>), String> {
        let parents = parent.map(|parent| Image::read(&open(parent))).transpose()?;
        Ok((Image::read(&open(dir))?, parents.into_iter().collect()))
    };
    let (image, parents) = match read() {
        Ok(read) => read,
        Err(why) => return (Err(why), None),
    };
    let folders: Vec<Dir> = std::iter::once(dir).chain(parent).map(open).collect();
    let fake = Fake::new(Vec::new());
    let (restored, fake) = restore_with(&image, &folders, &parents, false, fake, &[]);
    (restored, Some(fake))
}

/// Changes the JSON file `path` by `change`.
fn change_json(path: &Path, change: impl FnOnce(&mut serde_json::Value)) {
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    change(&mut value);
    std::fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}

/// What each process is put in at a restore.
fn joined() -> Joined {
    Joined {
        domain: 10,
        view: 11,
        numbers: 12,
        users: 13,
        host: None,
        network: Some(14),
        ipc: None,
        cgroup: None,
        endpoint: 15,
    }
}

/// An image of a container of `processes`, in a new folder `name`.
fn image_of(name: &str, processes: Vec<Proc>) -> (Image, Dir) {
    image_by(name, Fake::new(processes))
}

/// An image of a container of `processes`, and the new folder `name` it
/// is in.
fn image_dir(name: &str, processes: Vec<Proc>) -> (Image, PathBuf) {
    let (done, dir) = checkpoint(&mut Fake::new(processes), &request(Options::default()), name);
    done.unwrap();
    (Image::read(&open(&dir)).unwrap(), dir)
}

/// The runs of the mappings of process `pid` of `image`, in order.
fn runs_of(image: &Image, pid: u32) -> Vec<Run> {
    let process = image.process(pid).unwrap();
    process.memory.regions.iter().flat_map(|region| region.runs.clone()).collect()
}

/// An image of `fake`'s container, in a new folder `name`.
fn image_by(name: &str, mut fake: Fake) -> (Image, Dir) {
    let (done, dir) = checkpoint(&mut fake, &request(Options::default()), name);
    done.unwrap();
    (Image::read(&open(&dir)).unwrap(), open(&dir))
}

/// Restores `image` from `dir` with `frozen`, and a fake with nothing
/// made.
fn restore_image(
    image: &Image,
    dir: Dir,
    frozen: bool,
    failing: Option<&'static str>,
) -> (Result<Restored, String>, Fake) {
    let mut fake = Fake::new(Vec::new());
    fake.system.failing = failing;
    restore_by(image, dir, frozen, fake)
}

/// Restores `image` from `dir` with `frozen` by `fake`, made ready
/// beforehand.
fn restore_by(
    image: &Image,
    dir: Dir,
    frozen: bool,
    fake: Fake,
) -> (Result<Restored, String>, Fake) {
    restore_with(image, &[dir], &[], frozen, fake, &[])
}

/// Restores `image` from `folders`, its own and then its parents', on
/// `parents`, with `frozen` by `fake`, from a bundle whose `linux.sysctl`
/// names `sysctl`.
fn restore_with(
    image: &Image,
    folders: &[Dir],
    parents: &[Image],
    frozen: bool,
    mut fake: Fake,
    sysctl: &[Setting],
) -> (Result<Restored, String>, Fake) {
    let joined = joined();
    let plan = crate::hull::assemble::tests::plan();
    let request = restore::Request {
        image,
        folders,
        parents,
        joined: &joined,
        process: &plan.process,
        id_maps: &plan.id_maps,
        base_filter: b"filter",
        sysctl,
        keeper: KEEPER,
        stdio: STDIO,
        frozen,
        own_space: true,
        namespaces: own_namespaces(),
        tcp_established: false,
        file_locks: false,
        linuxd: CONTROL,
        linuxd_root: LINUXD_ROOT,
    };
    let restored = restore::restore(&mut fake, &request, &mut Log::none());
    (restored, fake)
}

/// Restores `image` from `dir` by a fake with nothing made, in a
/// container whose maps are `id_maps`, writing its log to `log`.
fn restore_mapped(
    image: &Image,
    dir: Dir,
    id_maps: &IdMaps,
    log: &mut Log,
) -> (Result<Restored, String>, Fake) {
    let mut fake = Fake::new(Vec::new());
    let joined = joined();
    let plan = crate::hull::assemble::tests::plan();
    let request = restore::Request {
        image,
        folders: &[dir],
        parents: &[],
        joined: &joined,
        process: &plan.process,
        id_maps,
        base_filter: b"filter",
        sysctl: &[],
        keeper: KEEPER,
        stdio: STDIO,
        frozen: false,
        own_space: true,
        namespaces: own_namespaces(),
        tcp_established: false,
        file_locks: false,
        linuxd: CONTROL,
        linuxd_root: LINUXD_ROOT,
    };
    let restored = restore::restore(&mut fake, &request, log);
    (restored, fake)
}

#[test]
fn a_restore_gives_records_only_while_the_new_domain_is_frozen() {
    let (image, dir) = image_of("restore-held", container());
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let (frozen, thawed) = (fake.at("freeze"), fake.at("thaw"));
    let given = places_of(&fake, &["restore ", "restore_thread "]);
    assert_eq!(given.len(), 3 + 4, "{:#?}", fake.calls());
    assert!(given.iter().all(|&n| frozen < n && n < thawed), "{:#?}", fake.calls());
}

#[test]
fn a_restore_makes_processes_parents_first_then_memory_threads_and_files() {
    let (image, dir) = image_of("restore", container());
    let (restored, fake) = restore_image(&image, dir, false, None);
    let restored = restored.unwrap();
    let frozen = fake.at("freeze");
    let quiet = fake.after(frozen, "set_quiet true");
    let clocks = fake.after(quiet, "set_clock_offsets");
    let made = fake.after(clocks, "create_process_in");
    // The bounds the record must lie within come first.
    let bounded = fake.after(made, "set_credentials");
    let first = fake.after(bounded, "restore 1 in");
    let filtered = &fake.calls()[first];
    assert!(filtered.ends_with(&format!("parent {KEEPER} filter 6")), "{filtered}");
    let second = fake.after(first, "restore 2 in");
    let third = fake.after(second, "restore 3 in");
    let mapped = fake.after(third, "map ");
    let loaded = fake.after(mapped, "load_pages");
    let thread = fake.after(loaded, "restore_thread");
    let pipe = fake.after(thread, "make_pair Pipe");
    let file = fake.after(pipe, "restore_file");
    let given = fake.after(file, "share ");
    let let_go = fake.after(given, "close ");
    let spoke = fake.after(let_go, "set_quiet false");
    let thawed = fake.after(spoke, "thaw");
    // Then the spaces and mapped files go too.
    assert!(fake.calls()[thawed + 1..].iter().all(|call| call.starts_with("close ")));
    // Process 2's parent is the process 1 just made.
    let parent_slot = fake.calls()[first].split(' ').nth(3).unwrap().to_string();
    assert!(fake.calls()[second].contains(&format!("parent {parent_slot} ")));
    assert_eq!(fake.system.all("restore_thread").len(), 4);
    assert_eq!(restored.first.local, 1);
    assert_eq!(restored.others.len(), 2);
    assert!(restored.deferred.is_empty());
    assert!(restored.stats.restore_time >= restored.stats.forking_time);
    // The counter two processes held is made once and given to both.
    assert_eq!(fake.system.all("make Counter").len(), 1);
    assert!(fake.has("make open /etc/hosts"));
}

#[test]
fn a_restored_process_holds_itself_and_its_space_as_a_fork_leaves_them() {
    let (image, dir) = image_of("own-slots", container());
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let all = Rights::ALL.bits();
    // Process 1 holds itself as the keeper's `start` leaves it, without the
    // copy right; the others as a fork leaves them, with it, so that the
    // next checkpoint's `process_of` gives them.
    let first = Rights::READ.union(Rights::CONTROL).bits();
    for (pid, rights) in [(1, first), (2, all), (3, all)] {
        let made = fake.at(&format!("restore {pid} in "));
        let slot = fake.calls()[made].split(' ').nth(3).unwrap().to_string();
        let own = format!("share {slot} {slot} {} {rights}", startup::SLOT_PROCESS);
        let held = fake.after(made, &own);
        let space = fake.after(held, &format!("space_of {slot}"));
        let space = fake.calls()[space].rsplit(' ').next().unwrap().to_string();
        let given =
            fake.after(held, &format!("share {slot} {space} {} {all}", startup::SLOT_SPACE));
        // Before any of its memory is mapped, or a thread runs.
        let mapped = fake.after(held, &format!("map {space} "));
        assert!(given < mapped, "{pid}: {:#?}", fake.calls());
    }
}

/// The container of `container`, with process 4, a child of 2 that exited
/// with status 7 and that 2 has not waited for.
fn with_zombie() -> Vec<Proc> {
    let mut processes = container();
    processes.push(Proc::zombie(4, 2, 7));
    processes
}

#[test]
fn a_zombie_is_reached_by_its_number_and_written_with_its_end_alone() {
    let mut fake = Fake::new(with_zombie());
    let (done, dir) = checkpoint(&mut fake, &request(Options::default()), "zombie");
    done.unwrap();
    // It holds no capability to itself, and `process_of` gives it anyway.
    let reached = fake.at("process_of 4004");
    let slot = fake.calls()[reached].rsplit(' ').next().unwrap().to_string();
    fake.after(reached, "save 4");
    assert!(!fake.has(&format!("space_of {slot}")), "{:#?}", fake.calls());
    assert!(!fake.has("save_thread 4 ") && !fake.has("descriptors 4"), "{:#?}", fake.calls());
    let image = Image::read(&open(&dir)).unwrap();
    let zombie = image.process(4).unwrap();
    assert!(zombie.ended && zombie.threads.is_empty() && zombie.memory.regions.is_empty());
    let read = radix_checkpoint::process::ProcessRecord::read(&zombie.record).unwrap();
    assert!(read.ended.is_some());
    assert!(!image.process(2).unwrap().ended);
}

#[test]
fn a_zombie_is_restored_from_its_record_under_its_parent_and_never_holds_itself() {
    let (image, dir) = image_of("zombie-restore", with_zombie());
    let (restored, fake) = restore_image(&image, dir, false, None);
    let restored = restored.unwrap();
    let parent = fake.at("restore 2 in ");
    let parent_slot = fake.calls()[parent].split(' ').nth(3).unwrap().to_string();
    let made = fake.after(parent, "restore 4 in ");
    assert!(fake.calls()[made].contains(&format!("parent {parent_slot} ")));
    // Its capability space went with its end: nothing is given to it, and
    // nothing of its memory or threads is made.
    let slot = fake.calls()[made].split(' ').nth(3).unwrap().to_string();
    let given = format!("share {slot} ");
    assert!(fake.calls()[made..].iter().all(|call| !call.starts_with(&given)));
    assert!(!fake.has(&format!("space_of {slot}")) && !fake.has("restore_thread 4 "));
    // Its number is read as any process's, and the keeper lets go of it.
    fake.after(made, &format!("number {slot}"));
    assert!(restored.others.contains_key(&4));
}

#[test]
fn a_zombie_the_image_gives_memory_is_refused() {
    let dir = {
        let mut fake = Fake::new(with_zombie());
        let (done, dir) = checkpoint(&mut fake, &request(Options::default()), "zombie-memory");
        done.unwrap();
        dir
    };
    std::fs::copy(dir.join(image::memory_name(2)), dir.join(image::memory_name(4))).unwrap();
    let refused = Image::read(&open(&dir)).unwrap_err();
    assert!(refused.contains("process-4.rec: it had ended"), "{refused}");
}

#[test]
fn a_chain_restores_shared_pages_a_forks_heap_and_a_memory_file_no_process_holds() {
    let (dir, parent) = chain_image("chain");
    let (restored, fake) = read_and_restore_by(&dir, Some(&parent));
    restored.unwrap();
    let fake = fake.unwrap();
    // Both heaps are process 1's pages in the parent, after its program's
    // two.
    let heaps = fake.system.all("load_pages ");
    let heap = format!("{HEAP:#x} from {} 3", 2 * PAGE_SIZE);
    assert_eq!(heaps.iter().filter(|call| call.ends_with(&heap)).count(), 2, "{heaps:#?}");
    // Process 2 maps the last two shared pages from process 1's mapping.
    let size = 2 * PAGE_SIZE;
    let like = format!("from_address: {}, at: {}, size: {size},", SHARED + size, 0x300_0000);
    let maps = fake.system.all("map ");
    assert!(maps.iter().any(|call| call.contains("Like {") && call.contains(&like)), "{maps:#?}");
    let made = fake.at("make MemoryFile");
    let slot = fake.calls()[made].rsplit(' ').next().unwrap().to_string();
    fake.after(made, &format!("write_file {slot} 0 0 {size}"));
    let sized = fake.after(made, &format!("set_size {slot} {size}"));
    fake.after(sized, &format!("seal {slot} {}", Seals::WRITE.bits()));
}

#[test]
fn a_shared_mapping_of_a_file_is_made_again_from_the_file_at_its_path() {
    const DATABASE: u64 = 0x100_0000;
    const PATH: &[u8] = b"/data/app.db";
    // Process 1 maps a database to write and, with one of its pages, only
    // to read; process 2 has it open to read alone.
    let mut processes = container();
    let writes = RegionFlags::MAY_WRITE.bits();
    let database = Area { token: 7, ..area(DATABASE, 4, RegionKind::SharedFile, PATH) };
    let read = Area {
        rights: 1,
        offset: 2 * PAGE_SIZE,
        ..area(DATABASE + 8 * PAGE_SIZE, 1, RegionKind::SharedFile, PATH)
    };
    processes[1].areas.push(Area { flags: writes, ..database.clone() });
    processes[1].areas.push(Area { flags: writes, token: 7, ..read.clone() });
    processes[2].areas.push(Area { token: 7, ..read });
    // One that leads elsewhere is refused, and says where it was.
    let mut fake = Fake::new(processes);
    fake.nodes.insert(PATH.to_vec(), 8);
    let (done, _) = checkpoint(&mut fake, &request(Options::default()), "shared-file-other");
    let why = done.unwrap_err();
    assert!(why.contains("maps /data/app.db at 0x1000000, a file that is no longer"), "{why}");

    fake.nodes.insert(PATH.to_vec(), 7);
    let (done, dir) = checkpoint(&mut fake, &request(Options::default()), "shared-file");
    done.unwrap();
    // Its pages are the file's: none is saved, nor is the file's digest.
    assert!(!fake.has(&format!("save_pages 1 {DATABASE:#x}")), "{:#?}", fake.calls());
    assert!(!fake.has("digest /data/app.db"), "{:#?}", fake.calls());
    let image = Image::read(&open(&dir)).unwrap();
    let region = image.processes[0].memory.regions.iter().find(|r| r.start == DATABASE).unwrap();
    assert_eq!((region.kind, region.runs.len()), (Mapping::SharedFile, 0));

    let (restored, fake) = restore_image(&image, open(&dir), false, None);
    restored.unwrap();
    let opened = fake.system.all("make open /data/app.db");
    assert_eq!(opened.len(), 2, "{opened:#?}");
    let mut maps = fake.system.all("map ");
    maps.retain(|call| call.contains("shared: true"));
    assert_eq!(maps.len(), 3, "{maps:#?}");
    let slot = |call: &str| call.rsplit(' ').next().unwrap().to_string();
    let to_write = format!("shared: true, file: {}, offset: ", slot(opened[0]));
    let to_read = format!("shared: true, file: {}, offset: {}", slot(opened[1]), 2 * PAGE_SIZE);
    assert!(maps[0].contains(&format!("{to_write}0")), "{maps:#?}");
    assert!(maps[1].contains(&format!("{to_write}{}", 2 * PAGE_SIZE)), "{maps:#?}");
    assert!(maps[2].contains(&to_read), "{maps:#?}");
    for file in &opened {
        assert!(fake.has(&format!("close {}", slot(file))), "{file}");
    }
}

#[test]
fn numbers_of_a_chain_past_the_end_of_memory_or_a_file_are_refused() {
    let past = u64::MAX - PAGE_SIZE + 1;
    // What each case changes in which folder's memory file of which
    // process, and the end of the refusal.
    type Change = fn(&mut serde_json::Value, u64);
    let cases: [(&str, bool, u32, Change, &str); 3] = [
        (
            "chain-beyond",
            false,
            2,
            |memory, past| memory["regions"][2]["offset"] = past.into(),
            "memory-2.json at 0x3000000: it maps shared memory beyond the first mapping of it",
        ),
        (
            "chain-file",
            false,
            1,
            |memory, past| memory["regions"][3]["offset"] = past.into(),
            "its offset in its memory file is past the largest file",
        ),
        (
            "chain-fork",
            true,
            2,
            |memory, past| {
                memory["regions"][1]["runs"][0]["from"]["process"]["address"] = past.into();
            },
            "a run of the parent image names pages past the end of memory",
        ),
    ];
    for (name, in_parent, pid, change, said) in cases {
        let (dir, parent) = chain_image(name);
        let folder = if in_parent { &parent } else { &dir };
        change_json(&folder.join(image::memory_name(pid)), |memory| change(memory, past));
        let why = read_and_restore(&dir, Some(&parent)).unwrap_err();
        assert!(why.ends_with(said), "{name}: {why}");
    }
}

#[test]
fn runs_of_a_parent_that_name_the_same_pages_again_and_again_are_refused() {
    const PAGES: u64 = 64;
    let page = |n: u64| HEAP + n * PAGE_SIZE;
    let heaps = |pid, parent| {
        let mut process = Proc::new(pid, parent);
        process.areas = vec![area(HEAP, PAGES * PAGES, RegionKind::PrivateAnonymous, b"")];
        process
    };
    let processes = || vec![heaps(1, 0), heaps(2, 1), heaps(3, 1)];
    let (mut parent, parent_dir) = pre_dump_of("again-parent", processes());
    let asked = request_since(Options::default(), "../again-parent", &parent);
    let (done, dir) = checkpoint(&mut Fake::new(processes()), &asked, "again");
    done.unwrap();
    let image = Image::read(&open(&dir)).unwrap();
    let restored = |parent: &Image| {
        let folders = [open(&dir), open(&parent_dir)];
        let parents = std::slice::from_ref(parent);
        restore_with(&image, &folders, parents, false, Fake::new(Vec::new()), &[]).0.map(drop)
    };
    let set = |parent: &mut Image, index: usize, runs: Vec<Run>| {
        parent.processes[index].memory.regions[0].runs = runs;
    };
    // Process 1's first pages lie one by one in its file, last page first,
    // and process 2 shares them, once each: a run for each at the restore.
    let one_by_one = (0..PAGES)
        .map(|n| Run { address: page(n), pages: 1, from: Source::Image { at: PAGES - 1 - n } })
        .collect();
    set(&mut parent, 0, one_by_one);
    let shares = |n: u64, pages: u64| Run {
        address: page(n * pages),
        pages,
        from: Source::Process { process: 1, address: HEAP },
    };
    set(&mut parent, 1, vec![shares(0, PAGES)]);
    restored(&parent).unwrap();
    // Each of its runs all of them again: as many pieces as pages.
    set(&mut parent, 1, (0..PAGES).map(|n| shares(n, PAGES)).collect());
    let why = restored(&parent).unwrap_err();
    assert!(why.contains("name the same pages again and again"), "{why}");
    // Process 3's from process 2, which has them from process 1.
    set(&mut parent, 1, vec![shares(0, PAGES)]);
    let through = Source::Process { process: 2, address: HEAP };
    set(&mut parent, 2, vec![Run { address: HEAP, pages: 1, from: through }]);
    let why = restored(&parent).unwrap_err();
    assert!(why.contains("a process that has them from elsewhere"), "{why}");
}

#[test]
fn a_network_setting_the_bundle_names_keeps_the_bundles_value() {
    let (image, dir) = image_of("settings", container());
    let named = [Setting { name: "ip_forward", value: "0".into() }];
    let fake = Fake::new(Vec::new());
    let (restored, fake) = restore_with(&image, &[dir], &[], false, fake, &named);
    restored.unwrap();
    assert!(!fake.has("set_setting ip_forward"), "{:#?}", fake.calls());
    assert!(fake.has("set_setting ip_local_port_range 32768\t60999"));
    assert_eq!(fake.system.all("set_setting ").len(), image::SETTINGS.len() - 1);
}

#[test]
fn a_restore_lets_go_of_every_file_once_the_processes_hold_it() {
    let (image, dir) = image_of("let-go", container());
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    for made in fake.system.all("make_pair Pipe").iter().chain(&fake.system.all("make Counter")) {
        let slot = made.rsplit(' ').next().unwrap();
        assert!(fake.has(&format!("close {slot}")), "{made}: {:#?}", fake.calls());
    }
}

#[test]
fn the_thread_numbered_as_its_process_is_restored_first() {
    let mut processes = container();
    // Process 3's threads, as the kernel listed them.
    processes[0].threads = vec![8, 3];
    let (image, dir) = image_of("leader", processes);
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let threads = fake.system.all("restore_thread 3 ");
    assert_eq!(threads, ["restore_thread 3 3", "restore_thread 3 8"]);
}

/// A vDSO the kernel names, of build `abcd0123`, at `at` in pages after
/// the fake's others, whose table the process calls `entries` entries of.
fn vdso_area(at: u64, entries: u64) -> Area {
    Area {
        offset: entries,
        name: vec![0xab, 0xcd, 0x01, 0x23],
        ..area(at, 1, RegionKind::Vdso, b"")
    }
}

#[test]
fn a_thread_inside_a_named_vdso_is_carried_and_the_build_mapped_again() {
    let mut processes = container();
    // Process 1's thread is at TEXT + 0x1000 (`thread_record`), in the
    // vDSO after one page of its program.
    processes[1].areas[0].end = TEXT + PAGE_SIZE;
    processes[1].areas.insert(1, vdso_area(TEXT + PAGE_SIZE, 12));
    // Process 2 was restored from a build whose table had more entries.
    processes[2].areas.push(vdso_area(HEAP + 3 * PAGE_SIZE, 20));
    let (image, dir) = image_of("vdso-named", processes);
    let vdso = image.header.vdso.clone().unwrap();
    assert_eq!((vdso.build_id.as_str(), vdso.entries), ("abcd0123", 20));
    let first = image.processes.iter().find(|process| process.entry.pid == 1).unwrap();
    let region = first.memory.regions.iter().find(|region| region.kind == Mapping::Vdso).unwrap();
    assert_eq!((region.name.as_deref(), region.offset), (None, 0));
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let mapped = fake.system.all("map_vdso ");
    assert_eq!(mapped.len(), 2, "{mapped:#?}");
    assert!(mapped.iter().any(|call| call.ends_with(" 0x401000 4 20")), "{mapped:#?}");
    assert!(mapped.iter().any(|call| call.ends_with(" 0x803000 4 20")), "{mapped:#?}");
}

/// Where the fake's processes attach System V segment 3, whose pages'
/// token this is too.
const SEGMENT: u64 = 0x200_0000;

/// The record of System V segment 3, of two pages, made by process 2.
fn segment_record() -> Vec<u8> {
    record(RecordKind::Ipc, |writer| {
        // A segment, numbered 3; key 9, owned by root, mode 0600.
        writer.words(tags::ipc::OBJECT, &[0, 3]);
        writer.words(tags::ipc::PERM, &[9, 0, 0, 0, 0, 0o600]);
        writer.u64(tags::ipc::SIZE, 2 * PAGE_SIZE);
        writer.words(tags::ipc::TIMES, &[0, 0, 0]);
        SegmentState { creator_pid: 4002, last_pid: 4002, locked: false, removed: false }
            .write(writer);
        write_pages(writer, SEGMENT);
    })
}

#[test]
fn a_segment_is_written_whole_beside_its_record_and_attached_again() {
    let mut processes = container();
    processes[2].areas.push(area(SEGMENT, 2, RegionKind::Segment, b""));
    let mut fake = Fake::new(processes);
    fake.ipc = vec![segment_record()];
    let (done, dir) = checkpoint(&mut fake, &request(Options::default()), "segment");
    done.unwrap();
    let image = Image::read(&open(&dir)).unwrap();
    let data = image.ipc[0].data.unwrap();
    assert_eq!((data.offset % PAGE_SIZE, data.size), (0, 2 * PAGE_SIZE));
    let bytes = std::fs::read(dir.join(image::FILES_DATA)).unwrap();
    assert_eq!(bytes.len() as u64, data.offset + data.size);
    // The fake writes each of process 2's pages full of 2s.
    assert!(bytes[usize::try_from(data.offset).unwrap()..].iter().all(|&byte| byte == 2));
    let regions = &image.process(2).unwrap().memory.regions;
    let region = regions.iter().find(|region| region.kind == Mapping::Segment).unwrap();
    assert!(region.runs.is_empty());
    let (restored, fake) = restore_image(&image, open(&dir), false, None);
    restored.unwrap();
    let last = fake.at("restore 3 in");
    let made = fake.after(last, "ipc_restore");
    assert!(fake.calls()[made].ends_with(&format!("at {}", data.offset)));
    let attach = format!("Segment {{ id: 3, at: {SEGMENT}, rights: 3 }}");
    let attached = fake.calls().iter().position(|call| call.ends_with(&attach)).unwrap();
    assert!(attached > made, "{:#?}", fake.calls());
}

#[test]
fn a_segment_no_process_attaches_whole_is_refused_before_anything_is_written() {
    let cases = [
        ("unattached", None, "System V segment 3 is attached by no process"),
        (
            "part",
            Some(area(SEGMENT, 1, RegionKind::Segment, b"")),
            "process 2 maps part of System V segment 3",
        ),
    ];
    for (name, mapping, said) in cases {
        let mut processes = container();
        processes[2].areas.extend(mapping);
        let mut fake = Fake::new(processes);
        fake.ipc = vec![segment_record()];
        let (done, _) = checkpoint(&mut fake, &request(Options::default()), name);
        let why = done.unwrap_err();
        assert!(why.starts_with(said), "{name}: {why}");
        assert!(!fake.has("describe") && !fake.has("save_pages"), "{name}");
    }
}

#[test]
fn a_frozen_restore_stays_frozen_and_quiet() {
    let (image, dir) = image_of("frozen", container());
    let (restored, fake) = restore_image(&image, dir, true, None);
    restored.unwrap();
    assert!(fake.has("set_quiet true"));
    assert!(!fake.has("thaw") && !fake.has("set_quiet false"), "{:#?}", fake.calls());
}

#[test]
fn a_frozen_restore_leaves_its_network_sockets_and_quiet_space_to_resume() {
    let mut processes = container();
    // Process 2's UDP socket, which a space Podman has not yet put on its
    // network could not bind.
    processes[2].files.push((7, udp_socket(0xa0)));
    let (image, dir) = image_of("frozen-udp", processes);
    let (restored, mut fake) = restore_image(&image, dir, true, None);
    let restored = restored.unwrap();
    assert!(fake.has("set_quiet true"), "{:#?}", fake.calls());
    assert!(!fake.has("restore_socket") && !fake.has("thaw") && !fake.has("set_quiet false"));
    let process = fake.calls()[fake.at("restore 2 in")].split(' ').nth(3).unwrap().to_string();
    let resumed = fake.calls().len();
    let others: Vec<u32> = restored.others.values().copied().collect();
    let thawing =
        restore::Thawing { deferred: restored.deferred, others: restored.others, quiet: true };
    thawing.finish(&mut fake).unwrap();
    let made = fake.after(resumed - 1, "restore_socket");
    let slot = fake.calls()[made].rsplit(' ').next().unwrap().to_string();
    let file = fake.after(made, &format!("restore_file {slot} 0xa0 "));
    let given = fake.after(file, &format!("share {process} {slot} {} ", SLOT_FD_BASE + 7));
    let spoke = fake.after(given, "set_quiet false");
    for other in others {
        fake.after(spoke, &format!("close {other}"));
    }
    // The keeper thaws the domain itself, once the container's DHCP
    // clients have started.
    assert!(!fake.has("thaw"));
}

/// Restores `image` from `dir`, by a fake with nothing made, into a
/// container whose objects are `joined` and namespaces `namespaces`.
fn restore_into(
    image: &Image,
    dir: Dir,
    joined: &Joined,
    namespaces: Namespaces,
) -> (Result<Restored, String>, Fake) {
    let mut fake = Fake::new(Vec::new());
    let plan = crate::hull::assemble::tests::plan();
    let request = restore::Request {
        image,
        folders: &[dir],
        parents: &[],
        joined,
        process: &plan.process,
        id_maps: &plan.id_maps,
        base_filter: b"filter",
        sysctl: &[],
        keeper: KEEPER,
        stdio: STDIO,
        frozen: false,
        own_space: joined.network.is_some(),
        namespaces,
        tcp_established: false,
        file_locks: false,
        linuxd: CONTROL,
        linuxd_root: LINUXD_ROOT,
    };
    let restored = restore::restore(&mut fake, &request, &mut Log::none());
    (restored, fake)
}

#[test]
fn a_restore_into_anothers_numbers_or_of_sockets_onto_the_persons_network_is_refused() {
    let mut processes = container();
    processes[2].files.push((7, udp_socket(0xa0)));
    let (image, dir) = image_of("refused-pid", processes.clone());
    let joined_pid = Namespaces { pid: Membership::Of(77), ..own_namespaces() };
    let (restored, fake) = restore_into(&image, dir, &joined(), joined_pid);
    assert_eq!(
        restored.unwrap_err(),
        "the container shares the process numbers of process 77, and a restore numbers \
         processes only in a number space of the container's own"
    );
    assert!(!fake.has("freeze") && !fake.has("restore "), "{:#?}", fake.calls());
    let (image, dir) = image_of("refused-host", processes);
    let host = Joined { network: None, ..joined() };
    let (restored, fake) = restore_into(&image, dir, &host, own_namespaces());
    assert_eq!(
        restored.unwrap_err(),
        "the image holds network sockets, and the container is on the person's own network, \
         where a restore makes none"
    );
    assert!(!fake.has("freeze") && !fake.has("restore_socket"), "{:#?}", fake.calls());
}

#[test]
fn a_restore_that_fails_stops_the_domain_and_names_the_record() {
    let (image, dir) = image_of("fails", container());
    let (restored, fake) = restore_image(&image, dir, false, Some("restore_thread"));
    assert_eq!(restored.unwrap_err(), "thread-1-1.rec: restore_thread: refused");
    assert_eq!(fake.calls().last().unwrap(), "stop");
    assert!(!fake.has("thaw"));
}

#[test]
fn a_restore_refuses_what_it_was_not_asked_to_take() {
    let (image, dir) = image_of("pre-dump-restore", container());
    let mut pre_dump = image.clone();
    pre_dump.header.options.pre_dump = true;
    let (restored, fake) = restore_image(&pre_dump, dir, false, None);
    assert_eq!(restored.unwrap_err(), "the image is a pre-dump, which holds memory alone");
    assert!(!fake.has("freeze"));

    let mut locked = image;
    locked.files.push(image::OpenFile {
        token: 0x51,
        record: file_record(0x51, FileKind::File, |writer| {
            writer.bytes(tags::file::PATH, b"/data/db");
            Lock { process: 0, whole: true, exclusive: false, start: 0, end: u64::MAX }
                .write(writer);
        }),
        data: None,
        content: None,
        holders: Vec::new(),
        stdio: None,
        console: false,
        name_access: None,
        opener: None,
    });
    let dir = open(&folder("pre-dump-restore"));
    let (restored, _) = restore_image(&locked, dir, false, None);
    assert_eq!(restored.unwrap_err(), "the image holds a lock: restore with --file-locks");
}

#[test]
fn a_connection_waiting_for_its_accept_is_an_established_one() {
    for waiting in [false, true] {
        let mut processes = container();
        processes[2].files.push((7, tcp_socket(0xa0, waiting)));
        let asked = request(Options::default());
        let (done, _) = checkpoint(&mut Fake::new(processes.clone()), &asked, "tcp-refused");
        assert_eq!(
            done.unwrap_err(),
            "descriptor 7 of process 2: an established TCP connection: checkpoint with \
             --tcp-established"
        );
        let carry = request(Options { tcp_established: true, ..Options::default() });
        let (done, dir) = checkpoint(&mut Fake::new(processes), &carry, "tcp-carried");
        done.unwrap();
        let image = Image::read(&open(&dir)).unwrap();
        let (restored, _) = restore_image(&image, open(&dir), false, None);
        assert_eq!(
            restored.unwrap_err(),
            "the image holds an established TCP connection: restore with --tcp-established"
        );
    }
}

#[test]
fn a_deleted_file_is_carried_whole_and_made_without_a_name() {
    let mut processes = container();
    processes[1].files.push((8, plain_file(0x80, b"/tmp/scratch", 0)));
    let (image, dir) = image_of("deleted", processes);
    let file = image.files.iter().find(|file| file.token == 0x80).unwrap();
    assert_eq!(file.content.map(|content| content.size), Some(4));
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let ghost = fake.at("make ghost /tmp/scratch");
    fake.after(ghost, "write_file");
}

#[test]
fn a_file_mapped_by_a_path_through_folders_is_checked_by_that_whole_path() {
    let library = b"/usr/lib/x86_64-linux-gnu/libz.so.1";
    let mut processes = container();
    processes[1].areas.push(area(0x90_0000, 1, RegionKind::PrivateFile, library));
    let (image, dir) = image_of("nested", processes);
    let text = String::from_utf8_lossy(library);
    assert_eq!(image.mapped[text.as_ref()], DIGEST);
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let checked = fake.at(&format!("digest {text}"));
    fake.after(checked, &format!("make open {text}"));
}

#[test]
fn a_deleted_file_stands_in_its_own_folder_while_it_is_made() {
    let stamp = 0x1234;
    assert_eq!(
        kernel::ghost_name("/state/logs/old", stamp),
        "state/logs/.hull-restore-0000000000001234"
    );
    assert_eq!(kernel::ghost_name("/scratch", stamp), ".hull-restore-0000000000001234");
}

#[test]
fn a_directory_is_opened_again_to_be_written_through_for_its_user_alone() {
    let kept = OpenFlags::ABSOLUTE_LINKS_LEAVE.union(OpenFlags::WRITES_BY_USER);
    let directory = kernel::opening_flags(true);
    assert!(directory.contains(kept.union(OpenFlags::DIRECTORY)));
    assert!(!kernel::opening_flags(false).contains(OpenFlags::DIRECTORY));
}

#[test]
fn linuxd_describes_its_sockets_once_the_container_is_settled_and_the_image_keeps_them() {
    let mut processes = container();
    processes[1].files.push((6, netlink_file(0x90, 4)));
    let mut fake = Fake::new(processes);
    fake.system.linuxd_state = netlink_state(4);
    let (done, dir) = checkpoint(&mut fake, &request(Options::default()), "linuxd");
    done.unwrap();
    let settled = fake.at("settle 5");
    let described = fake.after(settled, &format!("ask_linuxd {CONTROL} describe"));
    fake.after(described, "describe 1 ");
    assert_eq!(fake.system.all("ask_linuxd").len(), 1);
    let image = Image::read(&open(&dir)).unwrap();
    assert_eq!(serde_json::to_value(&image.linuxd).unwrap(), netlink_state(4));
    // The file is joined to the socket by its node number, not refused
    // for the path the kernel did not keep.
    let file = image.files.iter().find(|file| file.token == 0x90).unwrap();
    assert_eq!(image.linuxd.socket_of(&image::file_record(file).unwrap()), Some(4));
}

#[test]
fn a_netlink_socket_linuxd_does_not_hold_is_refused_before_anything_is_written() {
    let mut processes = container();
    processes[1].files.push((6, netlink_file(0x90, 4)));
    let mut fake = Fake::new(processes);
    let (done, _) = checkpoint(&mut fake, &request(Options::default()), "linuxd-lacks");
    let why = done.unwrap_err();
    assert_eq!(why, "descriptor 6 of process 1: a netlink socket that linuxd does not hold");
    assert!(!fake.has("save_pages") && fake.has("thaw"), "{:#?}", fake.calls());
}

#[test]
fn linuxd_adopts_the_sockets_once_the_processes_are_made_before_their_files() {
    let mut processes = container();
    processes[1].files.push((6, netlink_file(0x90, 4)));
    let mut fake = Fake::new(processes);
    fake.system.linuxd_state = netlink_state(4);
    let (done, dir) = checkpoint(&mut fake, &request(Options::default()), "linuxd-adopt");
    done.unwrap();
    let image = Image::read(&open(&dir)).unwrap();
    let (restored, fake) = restore_image(&image, open(&dir), false, None);
    restored.unwrap();
    // linuxd names a socket's process by its number in the container,
    // which it finds the machine's number of as it adopts: every process
    // is made first, and no thread runs or file is opened before.
    let last = fake.at("restore 3 in");
    let adopted = fake.after(last, &format!("ask_linuxd {CONTROL} adopt"));
    let thread = fake.after(adopted, "restore_thread");
    let opened = fake.after(thread, &format!("open {LINUXD_ROOT} .netlink/4 "));
    assert_eq!(fake.system.adopted, [netlink_state(4)]);
    // The file opened is restored as the image has it and given to
    // process 1's descriptor 6.
    let slot = fake.calls()[opened].rsplit(' ').next().unwrap().to_string();
    let restored = fake.after(opened, &format!("restore_file {slot} 0x90 "));
    let process = fake.calls()[fake.at("restore 1 in")].split(' ').nth(3).unwrap().to_string();
    fake.after(restored, &format!("share {process} {slot} {} ", SLOT_FD_BASE + 6));
}

#[test]
fn a_refused_adopt_fails_the_restore_before_any_thread_or_file_is_made() {
    let (image, dir) = image_of("linuxd-refused", container());
    let mut fake = Fake::new(Vec::new());
    fake.system.adopt_refusal = Some("this linuxd has made netlink sockets already");
    let (restored, fake) = restore_by(&image, dir, false, fake);
    assert_eq!(
        restored.unwrap_err(),
        "linuxd.json: linuxd refused: this linuxd has made netlink sockets already"
    );
    assert_eq!(fake.calls().last().unwrap(), "stop");
    assert!(!fake.has("restore_thread") && !fake.has("make ") && !fake.has("thaw"));
}

#[test]
fn the_stats_files_are_criu_s() {
    let dump = stats::Dump { frozen_time: 5, pages_written: 9, ..stats::Dump::default() }.bytes();
    let restore = stats::Restore { pages_restored: 9, ..stats::Restore::default() }.bytes();
    for bytes in [&dump, &restore] {
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), stats::IMAGE_MAGIC);
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), stats::STATS_MAGIC);
        let size = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        assert_eq!(size as usize, bytes.len() - 12);
    }
    // StatsEntry's dump is field 1, its restore field 2, each a message.
    assert_eq!(dump[12], 1 << 3 | 2);
    assert_eq!(restore[12], 2 << 3 | 2);
}

#[test]
fn an_event_queue_is_made_empty_and_takes_its_watches_without_a_restore() {
    let mut processes = container();
    let watch = QueueWatch {
        ident: 5,
        filter: 3,
        target: 0x40,
        options: 0,
        asked: 1,
        enabled: true,
        udata: 0xfeed_0042,
        triggered: false,
        fflags: 0,
        value: 0,
        exclusive: false,
    };
    let queue = file_record(0x70, FileKind::EventQueue, |writer| watch.write(writer));
    processes[2].files.push((6, queue));
    let (image, dir) = image_of("event-queue", processes);
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let made = fake.at("make Queue");
    let slot = fake.calls()[made].rsplit(' ').next().unwrap().to_string();
    // radix-file(2)'s restore is no method of an event queue's.
    assert!(!fake.has(&format!("restore_file {slot} ")), "{:#?}", fake.calls());
    let counter = fake.at("make Counter");
    let counted = fake.calls()[counter].rsplit(' ').next().unwrap().to_string();
    fake.after(made, &format!("queue_add {slot} Some({counted}) 5"));
}

#[test]
fn a_file_opened_through_proc_self_is_opened_again_as_the_process_that_opened_it() {
    let mut processes = container();
    // Process 2's /proc/self/status, which process 3 holds too, and whose
    // first holder is process 1, which took it from process 2: the
    // keeper, outside the container, has no folder of its own in its
    // /proc, and only the node says whose it was.
    let status = plain_file(0x71, b"/proc/self/status", 1);
    processes[1].files.push((6, status.clone()));
    processes[2].files.push((6, status.clone()));
    processes[0].files.push((6, status));
    processes[2].files.push((7, plain_file(0x72, b"/proc/thread-self/comm", 1)));
    processes[2].files.push((8, plain_file(0x73, b"/proc/selfish", 1)));
    // A file whose opener has ended has no folder that leads to it.
    processes[1].files.push((9, plain_file(0x74, b"/proc/self/stat", 1)));
    let mut fake = Fake::new(processes);
    for (path, node) in [("/proc/1/status", 5), ("/proc/2/status", 7), ("/proc/3/status", 6)] {
        fake.nodes.insert(path.as_bytes().to_vec(), node);
    }
    fake.nodes.insert(b"/proc/2/task/2/comm".to_vec(), 7);
    let (image, dir) = image_by("proc-self", fake);
    let opener = |token| image.files.iter().find(|file| file.token == token).unwrap().opener;
    assert_eq!([0x71, 0x72, 0x73, 0x74].map(opener), [Some(2), Some(2), None, None]);
    let (restored, fake) = restore_image(&image, dir, false, None);
    restored.unwrap();
    let opened = ["/proc/2/status", "/proc/2/task/2/comm", "/proc/selfish", "/proc/1/stat"];
    for opened in opened.map(|path| format!("make open {path} ")) {
        assert!(fake.has(&opened), "{opened}: {:#?}", fake.calls());
    }
}
