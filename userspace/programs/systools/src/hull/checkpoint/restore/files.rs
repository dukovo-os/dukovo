// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The open files of a restore. Each open file description of the image
//! is made with the ordinary call that makes one of its kind, in a slot of
//! the keeper's, then given what its record says beyond that (radix-file
//! (2)'s `restore`), then given to every descriptor that held it.
//!
//! A pipe is made once for both its ends; connected Unix sockets as a
//! pair; a listening one bound to its name, with a socket connected to it
//! for each connection it had not yet accepted, which becomes the
//! connecting process's, or is closed if that process had closed it; a
//! datagram socket bound to its name, and connected after every one is.
//! Each name a socket is bound to is given back the mode, and where the
//! kernel lets the keeper the owner and group, it showed at the
//! checkpoint.
//! The kernel gives a Unix socket its record's name only if it is bound
//! to that name or is a connected stream socket, so each end of a
//! datagram pair is bound to its name too. A file of a filesystem is
//! opened again by its path in the container's view, one through
//! `/proc/self` by its opener's own folder there, a deleted one made
//! again from its content, nameless, and a netlink socket's as
//! `.netlink/<id>` beneath linuxd's root, once linuxd has adopted the
//! socket (`super::super::linuxd`); a terminal's master is opened on the
//! container's own `ptmx` and takes its number back as it is restored,
//! and only then is its other side opened. The kernel restores no file
//! once it has been sent, so each file in flight in a socket's queues,
//! held or not, is restored before every socket that carries it, and
//! passed to them in the order the record lists them. An event queue is
//! made empty and takes no restore: its watches are added last.
//!
//! A file the checkpoint marked as one of process 1's standard
//! descriptors, whose other end was outside the container, is the new
//! runtime's descriptor of that number, given as it is.

use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use radix_abi::address_space::PAGE_SIZE;
use radix_abi::capability::Rights;
use radix_abi::checkpoint::RegionFlags;
use radix_abi::file::Seals;
use radix_abi::startup::SLOT_FD_BASE;
use radix_checkpoint::file::{FileKind, FileRecord, Phase, QueueWatch, Way};
use radix_checkpoint::ipc::IpcRecord;

use super::{Request, ipc};
use crate::hull::checkpoint::image::{
    self, Connection, Image, Mapping, NameAccess, OpenFile, Source, proc_self_as,
};
use crate::hull::checkpoint::log::Log;
use crate::hull::checkpoint::{Calls, Make, Pair};
use crate::hull::plan::{IdMaps, IdRange};
use crate::util::strip_os_error;

/// Why a mapping of a memory file is refused whose offset puts its end
/// past the largest file.
const PAST_FILE: &str = "its offset in its memory file is past the largest file";

/// The files of a restore under way.
pub struct Files<'a> {
    image: &'a Image,
    stdio: [u32; 3],
    /// linuxd's filesystem's root.
    linuxd_root: u32,
    frozen: bool,
    /// The container's user and group maps.
    id_maps: &'a IdMaps,
    /// `files.img`, and the image's folder.
    data: OwnedFd,
    folder: &'a sysapi::dir::Dir,
    /// The keeper's slot of each file made, by token.
    made: BTreeMap<u64, u32>,
    /// The keeper's slots of the other ends of connections whose other
    /// end was closed, closed once the sockets they connect to are
    /// restored.
    closing: Vec<u32>,
    /// The memory file of each token of shared pages.
    memory: BTreeMap<u64, u32>,
    /// The Unix sockets bound to their names, by token.
    bound: Vec<u64>,
}

impl<'a> Files<'a> {
    /// The files of `request`'s image, with its `files.img` open.
    ///
    /// # Errors
    ///
    /// When `files.img` cannot be opened.
    pub fn new(request: &Request<'a>) -> Result<Files<'a>, String> {
        let folders: &'a [sysapi::dir::Dir] = request.folders;
        let folder = folders.first().ok_or("the image's folder is not open")?;
        let data = folder
            .open_at(image::FILES_DATA, false)
            .map_err(|error| format!("{}: {}", image::FILES_DATA, strip_os_error(&error)))?;
        Ok(Files {
            image: request.image,
            stdio: request.stdio,
            linuxd_root: request.linuxd_root,
            frozen: request.frozen,
            id_maps: request.id_maps,
            data,
            folder,
            made: BTreeMap::new(),
            closing: Vec::new(),
            memory: BTreeMap::new(),
            bound: Vec::new(),
        })
    }

    /// `files.img`.
    fn data(&self) -> BorrowedFd<'_> {
        self.data.as_fd()
    }

    /// The memory file of the shared pages `token`.
    #[must_use]
    pub fn memory_file(&self, token: u64) -> Option<u32> {
        self.memory.get(&token).copied()
    }

    /// Makes the memory files, which processes map: those a process held,
    /// filled with their content and sealed, and those only a mapping
    /// kept, filled with the pages the image has of them.
    ///
    /// # Errors
    ///
    /// The file that could not be made.
    pub fn make_memory_files(&mut self, calls: &mut dyn Calls) -> Result<(), String> {
        for file in &self.image.files {
            let record = image::file_record(file)?;
            let Some(memory) = record.memory.filter(|_| record.kind == FileKind::MemoryFile) else {
                continue;
            };
            let named =
                |why: String| format!("{}: the memory file {:#x}: {why}", image::FILES, file.token);
            let slot =
                calls.make(&Make::MemoryFile { name: record.name.to_vec() }).map_err(named)?;
            if let Some(content) = file.content {
                calls
                    .write_file(slot, 0, self.data(), (content.offset, content.size))
                    .map_err(named)?;
            }
            calls.set_size(slot, memory.size).map_err(named)?;
            if memory.seals != 0 {
                calls.seal(slot, memory.seals).map_err(named)?;
            }
            self.made.insert(file.token, slot);
            self.memory.insert(memory.pages, slot);
        }
        for process in &self.image.processes {
            for region in &process.memory.regions {
                if region.kind != Mapping::MemoryFile || self.memory.contains_key(&region.token) {
                    continue;
                }
                let slot = self.unheld_memory_file(calls, region).map_err(|why| {
                    format!(
                        "{} at {:#x}: {why}",
                        image::memory_name(process.entry.pid),
                        region.start
                    )
                })?;
                self.memory.insert(region.token, slot);
            }
        }
        Ok(())
    }

    /// A memory file no process holds, which `region`, its first mapping,
    /// maps: its pages written where the mapping has them, and sealed
    /// against writing if it was. Its other seals bind those who open it,
    /// which nobody can.
    fn unheld_memory_file(
        &self,
        calls: &mut dyn Calls,
        region: &image::Region,
    ) -> Result<u32, String> {
        let name = region.path.as_deref().unwrap_or_default();
        let name = name.strip_prefix("/memfd:").unwrap_or(name);
        let name = name.strip_suffix(" (deleted)").unwrap_or(name);
        let slot = calls.make(&Make::MemoryFile { name: name.as_bytes().to_vec() })?;
        let pages_name = image::shared_name(region.token);
        let pages = self
            .folder
            .open_at(&pages_name, false)
            .map_err(|error| format!("{pages_name}: {}", strip_os_error(&error)))?;
        // The reader keeps each run within its mapping, so no place in the
        // file below `size` overflows.
        let size = region.offset.checked_add(region.size()).ok_or(PAST_FILE)?;
        for run in &region.runs {
            let Source::Image { at } = run.from else { continue };
            let file_at = region.offset + (run.address - region.start);
            let extent = (at * PAGE_SIZE, run.pages * PAGE_SIZE);
            calls.write_file(slot, file_at, pages.as_fd(), extent)?;
        }
        calls.set_size(slot, size)?;
        if RegionFlags(region.flags).contains(RegionFlags::SEALED) {
            calls.seal(slot, Seals::WRITE.bits())?;
        }
        Ok(slot)
    }

    /// Makes the System V objects, each record's processes given the
    /// machine numbers `machines` maps their old ones to: the number of
    /// each segment, by the token of its pages, which its mappings name.
    ///
    /// # Errors
    ///
    /// The object the kernel refused.
    pub fn make_ipc(
        &self,
        calls: &mut dyn Calls,
        machines: &BTreeMap<u64, u64>,
    ) -> Result<BTreeMap<u64, u32>, String> {
        let mut segments = BTreeMap::new();
        for (index, object) in self.image.ipc.iter().enumerate() {
            let named = |why: String| format!("{}: object {index}: {why}", image::IPC);
            let record = ipc::renumbered(&object.record, machines).map_err(named)?;
            let offset = object.data.map_or(0, |data| data.offset);
            calls.ipc_restore(&record, self.data(), offset).map_err(named)?;
            let read = IpcRecord::read(&record).map_err(|why| named(image::record_error(why)))?;
            if let Some(token) = read.pages {
                segments.insert(token, read.head.id);
            }
        }
        Ok(segments)
    }

    /// Makes every other file, restores each, gives each to its holders in
    /// `processes`, the keeper's slots of the processes by number, and adds
    /// the event queues' watches: what waits for `resume`.
    ///
    /// # Errors
    ///
    /// The file that could not be made, named by its token.
    pub fn make_all(
        mut self,
        calls: &mut dyn Calls,
        processes: &BTreeMap<u32, u32>,
        log: &mut Log,
    ) -> Result<Deferred, String> {
        let image = self.image;
        let records: Vec<FileRecord<'_>> =
            image.files.iter().map(image::file_record).collect::<Result<_, _>>()?;
        let sockets: BTreeMap<u64, &Connection> =
            image.sockets.iter().map(|socket| (socket.token, socket)).collect();
        for file in &image.files {
            if let Some(n) = file.stdio {
                let slot = self.stdio.get(n as usize).copied().ok_or("no standard descriptor")?;
                self.made.insert(file.token, slot);
            }
        }
        self.make_pipes(calls, &records)?;
        self.make_unix_sockets(calls, &records)?;
        self.give_names_access(calls, &records, log)?;
        let mut deferred = Deferred::default();
        for (file, record) in image.files.iter().zip(&records) {
            if self.made.contains_key(&file.token) || is_slave(record) {
                continue;
            }
            let named =
                |why: String| format!("{}: the file {:#x}: {why}", image::FILES, file.token);
            if record.kind == FileKind::Inet {
                let socket =
                    sockets.get(&file.token).ok_or_else(|| named("no socket record".into()))?;
                if self.frozen {
                    deferred.sockets.push(Waiting::of(file, socket, processes)?);
                    continue;
                }
                let slot = make_inet(calls, file, socket, self.data()).map_err(named)?;
                self.made.insert(file.token, slot);
                continue;
            }
            let slot = self.make_one(calls, file, record).map_err(named)?;
            self.made.insert(file.token, slot);
        }
        let waiting: BTreeSet<u64> = deferred.sockets.iter().map(|socket| socket.token).collect();
        self.restore_each(calls, &records, &waiting)?;
        // Closed after the restore, which takes only a socket nothing has
        // read or written: the end then reads what it had and then the end,
        // and its writes fail as they did.
        for slot in self.closing.drain(..) {
            calls.system().close(slot);
        }
        for (file, record) in image.files.iter().zip(&records) {
            if waiting.contains(&file.token) {
                continue;
            }
            give(calls, file, record.status.rights, self.made[&file.token], processes)?;
        }
        for (file, record) in image.files.iter().zip(&records) {
            if record.kind != FileKind::EventQueue {
                continue;
            }
            let queue = self.made[&file.token];
            for watch in record.queue_watches() {
                let target = match watch.target {
                    0 => None,
                    token if waiting.contains(&token) => {
                        deferred.watches.push((queue, watch));
                        continue;
                    }
                    token => Some(*self.made.get(&token).ok_or_else(|| {
                        format!(
                            "{}: the event queue {:#x} watches a file it lacks",
                            image::FILES,
                            file.token
                        )
                    })?),
                };
                calls.queue_add(queue, target, &watch).map_err(|why| {
                    format!("{}: the event queue {:#x}: {why}", image::FILES, file.token)
                })?;
            }
        }
        log.line(format_args!(
            "made {} open files; {} network sockets wait for resume",
            self.made.len(),
            deferred.sockets.len()
        ));
        if !deferred.is_empty() {
            let data = self.data.try_clone().map_err(|error| strip_os_error(&error))?;
            deferred.data = Some(data);
        }
        let queues = deferred.watches.iter().map(|&(queue, _)| queue);
        self.let_go(calls, queues.collect());
        Ok(deferred)
    }

    /// Lets go of the keeper's slots of the files, but for the new
    /// runtime's standard descriptors, which the keeper's caller holds,
    /// and the `kept` event queues: the processes hold the files now, and
    /// a pipe's reader is to see its end once the last of them closes it.
    fn let_go(&self, calls: &mut dyn Calls, mut kept: BTreeSet<u32>) {
        kept.extend(self.stdio);
        let made = self.made.values().chain(self.memory.values()).copied();
        let made: BTreeSet<u32> = made.filter(|slot| !kept.contains(slot)).collect();
        for slot in made {
            calls.system().close(slot);
        }
    }

    /// Makes each pipe, once for both its ends.
    fn make_pipes(
        &mut self,
        calls: &mut dyn Calls,
        records: &[FileRecord<'_>],
    ) -> Result<(), String> {
        let mut ends: BTreeMap<u64, (Option<u64>, Option<u64>)> = BTreeMap::new();
        for (file, record) in self.image.files.iter().zip(records) {
            let (FileKind::Pipe, Some(pipe)) = (record.kind, record.pipe) else { continue };
            if file.stdio.is_some() {
                continue;
            }
            let pair = ends.entry(pipe.token).or_default();
            let end = if pipe.way == Way::Writes { &mut pair.1 } else { &mut pair.0 };
            if end.replace(file.token).is_some() || pipe.way == Way::Both {
                return Err(format!(
                    "{}: the pipe {:#x} has an end as two open files, which no call makes",
                    image::FILES,
                    pipe.token
                ));
            }
        }
        for (pipe, (reads, writes)) in ends {
            let (read, write) = calls
                .make_pair(Pair::Pipe)
                .map_err(|why| format!("{}: the pipe {pipe:#x}: {why}", image::FILES))?;
            match (reads, writes) {
                (Some(reads), Some(writes)) => {
                    self.made.insert(reads, read);
                    self.made.insert(writes, write);
                }
                _ => {
                    return Err(format!(
                        "{}: the pipe {pipe:#x} has one end in the container and the other \
                         outside it",
                        image::FILES
                    ));
                }
            }
        }
        Ok(())
    }

    /// Makes the Unix sockets: the listening ones and the connections they
    /// had not accepted, the connected pairs, the datagram sockets, then
    /// the rest.
    fn make_unix_sockets(
        &mut self,
        calls: &mut dyn Calls,
        records: &[FileRecord<'_>],
    ) -> Result<(), String> {
        let files = &self.image.files;
        let unix: Vec<(&OpenFile, &FileRecord<'_>)> = files
            .iter()
            .zip(records)
            .filter(|(file, record)| record.kind == FileKind::UnixSocket && file.stdio.is_none())
            .collect();
        let sockets = Sockets {
            by_rx: unix
                .iter()
                .filter_map(|(file, record)| record.stream.map(|stream| (stream.rx, file.token)))
                .collect(),
            by_inbox: unix
                .iter()
                .filter_map(|(file, r)| r.datagram.map(|d| (d.inbox, (file.token, r.name))))
                .collect(),
            records,
        };
        for &(file, record) in &unix {
            self.make_listening(calls, &sockets, file, record)?;
        }
        for &(file, record) in &unix {
            if !self.made.contains_key(&file.token) {
                self.make_unix(calls, &sockets, file, record)?;
            }
        }
        // A datagram socket connects once every one it may connect to is
        // bound.
        for &(file, record) in &unix {
            self.connect_datagram(calls, &sockets, file, record)?;
        }
        Ok(())
    }

    /// Makes `file` if it listens, bound to its name, with a socket
    /// connected to it for each connection it had not accepted.
    fn make_listening(
        &mut self,
        calls: &mut dyn Calls,
        sockets: &Sockets<'_, '_>,
        file: &OpenFile,
        record: &FileRecord<'_>,
    ) -> Result<(), String> {
        let Some(state) = record.socket.filter(|state| state.phase == Phase::Listening) else {
            return Ok(());
        };
        let named = |why: String| format!("{}: the socket {:#x}: {why}", image::FILES, file.token);
        if record.name.is_empty() {
            return Err(named("it listens with no name".into()));
        }
        let kind = state.kind;
        let slot = calls.make(&Make::Socket { kind }).map_err(named)?;
        self.made.insert(file.token, slot);
        calls.bind(slot, record.name).map_err(named)?;
        self.bound.push(file.token);
        let backlog = u32::try_from(state.backlog).unwrap_or(u32::MAX);
        calls.listen(slot, backlog).map_err(named)?;
        for waiting in record.waiting() {
            let client = calls.make(&Make::Socket { kind }).map_err(named)?;
            calls.connect(client, record.name).map_err(named)?;
            match sockets.by_rx.get(&waiting.tx) {
                Some(&token) if !self.made.contains_key(&token) => {
                    self.made.insert(token, client);
                }
                // The process that connected has closed its end.
                _ => calls.system().close(client),
            }
        }
        Ok(())
    }

    /// Makes the Unix socket `file`, which does not listen: as a pair with
    /// its peer, if that is in the image and not made yet, each end of a
    /// datagram pair bound to its name; as a pair whose other end is closed
    /// once it is restored, for a connection whose other end was closed;
    /// else alone and bound to its name.
    fn make_unix(
        &mut self,
        calls: &mut dyn Calls,
        sockets: &Sockets<'_, '_>,
        file: &OpenFile,
        record: &FileRecord<'_>,
    ) -> Result<(), String> {
        let named = |why: String| format!("{}: the socket {:#x}: {why}", image::FILES, file.token);
        let Some(state) = record.socket else { return Err(named("no socket state".into())) };
        let peer = if let Some(stream) = record.stream {
            sockets.by_rx.get(&stream.tx).copied()
        } else if let Some(datagram) = record.datagram {
            sockets.datagram_peer(datagram.peer, datagram.inbox)
        } else {
            None
        };
        if let Some(peer) = peer.filter(|peer| !self.made.contains_key(peer) && *peer != file.token)
        {
            let (ours, theirs) =
                calls.make_pair(Pair::Sockets { kind: state.kind }).map_err(named)?;
            self.made.insert(file.token, ours);
            self.made.insert(peer, theirs);
            // A datagram pair's ends are not connected stream sockets, which
            // alone take a name they are not bound to.
            if let Some(datagram) = record.datagram
                && let Some(&(_, their_name)) = sockets.by_inbox.get(&datagram.peer)
            {
                self.bind_named(calls, file.token, ours, record.name)?;
                self.bind_named(calls, peer, theirs, their_name)?;
            }
            return Ok(());
        }
        if state.phase == Phase::Connected && record.stream.is_some() {
            if !record.peer_closed {
                return Err(named("its other end is not in the image".into()));
            }
            let (ours, theirs) =
                calls.make_pair(Pair::Sockets { kind: state.kind }).map_err(named)?;
            self.made.insert(file.token, ours);
            self.closing.push(theirs);
            return Ok(());
        }
        let slot = calls.make(&Make::Socket { kind: state.kind }).map_err(named)?;
        self.made.insert(file.token, slot);
        self.bind_named(calls, file.token, slot, record.name)
    }

    /// Binds the Unix socket `token`, in the keeper's slot `slot`, to
    /// `name`, unless it has none.
    fn bind_named(
        &mut self,
        calls: &mut dyn Calls,
        token: u64,
        slot: u32,
        name: &[u8],
    ) -> Result<(), String> {
        if name.is_empty() {
            return Ok(());
        }
        calls
            .bind(slot, name)
            .map_err(|why| format!("{}: the socket {token:#x}: {why}", image::FILES))?;
        self.bound.push(token);
        Ok(())
    }

    /// Gives each name a socket was bound to the owner, group and mode it
    /// showed at the checkpoint, as CRIU does, of `records`, the image's
    /// files' in order: the keeper made it, so it shows the keeper's. The
    /// image is not trusted, so an owner or group the container's maps do
    /// not hold is refused. The kernel gives the keeper only the mode and
    /// the inside ids the map gives its own ([`Calls::give_name_access`]):
    /// a name that shows other than the checkpoint's is said in the log.
    fn give_names_access(
        &self,
        calls: &mut dyn Calls,
        records: &[FileRecord<'_>],
        log: &mut Log,
    ) -> Result<(), String> {
        for (file, record) in self.image.files.iter().zip(records) {
            let Some(access) = file.name_access else { continue };
            if !self.bound.contains(&file.token) {
                continue;
            }
            let named =
                |why: String| format!("{}: the socket {:#x}: {why}", image::FILES, file.token);
            let path = String::from_utf8_lossy(record.name);
            held_by_maps(access, self.id_maps)
                .map_err(|why| named(format!("its name {path}: {why}")))?;
            let shown = calls.give_name_access(record.name, access).map_err(named)?;
            if shown != access {
                log.line(format_args!(
                    "the socket's name {path} shows {}:{} mode {:04o}, not the checkpoint's {}:{} \
                     mode {:04o}: the keeper has no capabilities in the container's user map",
                    shown.owner, shown.group, shown.mode, access.owner, access.group, access.mode
                ));
            }
        }
        Ok(())
    }

    /// Connects the datagram socket `file` to the socket it was connected
    /// to, by name, unless the two were made as a pair.
    fn connect_datagram(
        &self,
        calls: &mut dyn Calls,
        sockets: &Sockets<'_, '_>,
        file: &OpenFile,
        record: &FileRecord<'_>,
    ) -> Result<(), String> {
        let Some(datagram) = record.datagram.filter(|datagram| datagram.peer != 0) else {
            return Ok(());
        };
        if sockets.datagram_peer(datagram.peer, datagram.inbox).is_some() {
            return Ok(());
        }
        let name = sockets.by_inbox.get(&datagram.peer).map_or(record.peer_name, |&(_, name)| name);
        let named = |why: String| format!("{}: the socket {:#x}: {why}", image::FILES, file.token);
        if name.is_empty() {
            return Err(named("it is connected to a socket with no name".into()));
        }
        let slot = *self.made.get(&file.token).ok_or_else(|| named("it is not made".into()))?;
        calls.connect(slot, name).map_err(named)
    }

    /// Makes a file of any other kind but a terminal's other side, which
    /// is opened as it is restored.
    fn make_one(
        &self,
        calls: &mut dyn Calls,
        file: &OpenFile,
        record: &FileRecord<'_>,
    ) -> Result<u32, String> {
        if let Some(id) = self.image.linuxd.socket_of(record) {
            let path = format!(".netlink/{id}");
            return calls.system().open(self.linuxd_root, &path, false, true);
        }
        let rights = record.status.rights;
        // An image without the opener takes the first holder's folder.
        let opener = file.opener.or_else(|| file.holders.first().map(|holder| holder.process));
        let path = || {
            let path = record.path.ok_or("its path is not in its record")?;
            let own = opener.and_then(|pid| proc_self_as(path, pid));
            Ok::<_, &str>(own.unwrap_or_else(|| path.to_vec()))
        };
        let how = match record.kind {
            FileKind::File if file.content.is_some() => Make::Ghost { path: path()?, rights },
            FileKind::File | FileKind::Fifo | FileKind::Terminal => {
                Make::Open { path: path()?, rights, directory: false }
            }
            FileKind::Directory => Make::Open { path: path()?, rights, directory: true },
            FileKind::Counter => {
                let counter = record.counter.ok_or("no counter in its record")?;
                Make::Counter { semaphore: counter.semaphore }
            }
            FileKind::TimerFile => {
                let timer = record.timer.ok_or("no timer in its record")?;
                Make::Timer { clock: timer.clock.raw() }
            }
            FileKind::SignalFile => Make::Signals { mask: record.signals.unwrap_or_default() },
            FileKind::ProcessFile => {
                let target = record.process.ok_or("no process in its record")?;
                if target.number == 0 {
                    return Err("a process file of a process outside the container".into());
                }
                Make::ProcessFile { machine: calls.machine_of(target.number)? }
            }
            FileKind::WatchFile => Make::Watches,
            FileKind::EventQueue => Make::Queue,
            FileKind::Pipe | FileKind::UnixSocket | FileKind::MemoryFile | FileKind::Inet => {
                return Err("its kind is made elsewhere, and was not".into());
            }
        };
        let slot = calls.make(&how)?;
        if let Some(content) = file.content {
            calls.write_file(slot, 0, self.data(), (content.offset, content.size))?;
        }
        for watch in record.watches() {
            calls.watch_add(slot, watch.path, watch.mask)?;
        }
        Ok(slot)
    }

    /// The container's console: the keeper's slot of the new one, a standard
    /// descriptor of the new runtime's, and the place in the image's files of
    /// the old one, that standard descriptor of process 1's.
    fn console(&self, records: &[FileRecord<'_>]) -> Option<(u32, usize)> {
        let mut files = self.image.files.iter().zip(records).enumerate();
        files.find_map(|(index, (file, record))| {
            let n = file.stdio.filter(|_| is_slave(record))?;
            Some((*self.stdio.get(n as usize)?, index))
        })
    }

    /// Gives the new console the old one's settings and window, and has it
    /// control the session the old one did, which process 1 leads (ADR 1158).
    /// The kernel takes that from the terminal's record on a file that no one
    /// else holds, so the console is opened again for it.
    fn restore_console(
        &self,
        calls: &mut dyn Calls,
        records: &[FileRecord<'_>],
    ) -> Result<(), String> {
        let Some((side, index)) = self.console(records) else { return Ok(()) };
        // One that controls no session of the container's is the terminal of
        // whoever ran the container, which has settings of its own.
        if records[index].terminal.is_none_or(|terminal| terminal.session == 0) {
            return Ok(());
        }
        let file = &self.image.files[index];
        let named = |why: String| format!("the container's console: {why}");
        let rights = Rights::READ.bits() | Rights::WRITE.bits();
        let slot = calls.make(&Make::Console { side, rights }).map_err(named)?;
        let data = (self.data(), file.data.map_or(0, |data| data.offset));
        let restored = calls.restore_file(slot, &file.record, data, &[]).map_err(named);
        calls.system().close(slot);
        restored
    }

    /// Restores each file made, in [`restore_order`]: a file in flight
    /// before the sockets that carry it, and a terminal's master before its
    /// other side, which is opened then.
    fn restore_each(
        &mut self,
        calls: &mut dyn Calls,
        records: &[FileRecord<'_>],
        waiting: &BTreeSet<u64>,
    ) -> Result<(), String> {
        let files = &self.image.files;
        self.restore_console(calls, records)?;
        for index in restore_order(files, records)? {
            let (file, record) = (&files[index], &records[index]);
            // An event queue is no file, and takes no restore: what its
            // record holds is its watches, which are added last.
            let skip = file.stdio.is_some()
                || matches!(record.kind, FileKind::Inet | FileKind::EventQueue);
            if skip || waiting.contains(&file.token) {
                continue;
            }
            let named =
                |why: String| format!("{}: the file {:#x}: {why}", image::FILES, file.token);
            if is_slave(record) {
                let rights = record.status.rights;
                let open = if file.console {
                    let (side, _) = self.console(records).ok_or_else(|| {
                        named("no standard descriptor of process 1 is a terminal".into())
                    })?;
                    Make::Console { side, rights }
                } else {
                    let path = record.path.ok_or_else(|| named("no path".into()))?.to_vec();
                    Make::Open { path, rights, directory: false }
                };
                let slot = calls.make(&open).map_err(named)?;
                self.made.insert(file.token, slot);
            }
            let mut passed = Vec::new();
            for flight in record.flights() {
                for (token, _) in flight.files() {
                    let slot = self.made.get(&token).ok_or_else(|| {
                        named(format!("the file {token:#x} in flight on it is not made, or waits"))
                    })?;
                    passed.push(*slot);
                }
            }
            let offset = file.data.map_or(0, |data| data.offset);
            calls
                .restore_file(self.made[&file.token], &file.record, (self.data(), offset), &passed)
                .map_err(named)?;
        }
        Ok(())
    }
}

/// The image's Unix sockets, found by their queues.
struct Sockets<'f, 'r> {
    /// The token of the socket that reads each stream queue.
    by_rx: BTreeMap<u64, u64>,
    /// The token and name of the datagram socket of each inbox.
    by_inbox: BTreeMap<u64, (u64, &'r [u8])>,
    records: &'f [FileRecord<'r>],
}

impl Sockets<'_, '_> {
    /// The token of the datagram socket whose inbox is `peer`, if it is
    /// connected back to `inbox`: the two are a pair.
    fn datagram_peer(&self, peer: u64, inbox: u64) -> Option<u64> {
        let &(token, _) = self.by_inbox.get(&peer)?;
        let back = self.records.iter().find(|record| record.token == token)?;
        back.datagram.is_some_and(|theirs| theirs.peer == inbox).then_some(token)
    }
}

/// Whether `record` is of a terminal's other side, which its master's
/// restore numbers.
fn is_slave(record: &FileRecord<'_>) -> bool {
    record.kind == FileKind::Terminal && record.terminal.is_some_and(|terminal| !terminal.master)
}

/// Checks that `maps` hold `access`'s owner and group, and that its mode
/// is permission bits alone. A map the container joined by its path has
/// no ranges here, and the kernel holds a change of owner to that map.
fn held_by_maps(access: NameAccess, maps: &IdMaps) -> Result<(), String> {
    let holds = |ranges: &[IdRange], id: u32| {
        ranges.is_empty()
            || ranges
                .iter()
                .any(|range| id.checked_sub(range.inside).is_some_and(|n| n < range.size))
    };
    if !holds(&maps.users, access.owner) {
        return Err(format!("its owner {} is not in the container's user map", access.owner));
    }
    if !holds(&maps.groups, access.group) {
        return Err(format!("its group {} is not in the container's group map", access.group));
    }
    if access.mode & !0o7777 != 0 {
        return Err(format!("its mode {:o} has more than permission bits", access.mode));
    }
    Ok(())
}

/// The order to restore `files` in, as their places in the image: each
/// after every file it must follow ([`restored_after`]), and otherwise as
/// the image lists them.
///
/// # Errors
///
/// Files in flight in each other, which no order restores, as each must
/// be restored before it is sent.
fn restore_order(files: &[OpenFile], records: &[FileRecord<'_>]) -> Result<Vec<usize>, String> {
    let after = restored_after(files, records);
    let mut placed = vec![false; files.len()];
    // The files on `path`, whose files to follow are still being placed.
    let mut open = vec![false; files.len()];
    let mut order = Vec::with_capacity(files.len());
    for first in 0..files.len() {
        if placed[first] {
            continue;
        }
        open[first] = true;
        let mut path = vec![(first, after[first].iter())];
        while let Some((index, follows)) = path.last_mut() {
            let index = *index;
            let Some(&before) = follows.next() else {
                open[index] = false;
                placed[index] = true;
                order.push(index);
                path.pop();
                continue;
            };
            if open[before] {
                let round = path.iter().map(|&(index, _)| index).skip_while(|&at| at != before);
                return Err(cycle(files, round.chain([before])));
            }
            if !placed[before] {
                open[before] = true;
                path.push((before, after[before].iter()));
            }
        }
    }
    Ok(order)
}

/// The places in `files` of the files each one is restored after: those
/// in flight in it, as the kernel restores no file once it has been sent
/// (radix-file(2)'s `restore`), and for a terminal's other side, its
/// master, which numbers it. A file in flight that the image lacks is
/// refused as the socket that carries it is restored.
fn restored_after(files: &[OpenFile], records: &[FileRecord<'_>]) -> Vec<Vec<usize>> {
    let place: BTreeMap<u64, usize> =
        files.iter().enumerate().map(|(index, file)| (file.token, index)).collect();
    let masters: BTreeMap<u64, usize> = records
        .iter()
        .enumerate()
        .filter(|(_, record)| record.kind == FileKind::Terminal)
        .filter_map(|(index, record)| {
            let terminal = record.terminal.filter(|terminal| terminal.master)?;
            Some((terminal.token, index))
        })
        .collect();
    records
        .iter()
        .map(|record| {
            let flying = record.flights().flat_map(|flight| flight.files().map(|(token, _)| token));
            let master =
                record.terminal.filter(|_| is_slave(record)).map(|terminal| terminal.token);
            let follows = flying.filter_map(|token| place.get(&token));
            follows.chain(master.and_then(|token| masters.get(&token))).copied().collect()
        })
        .collect()
}

/// The refusal of files in flight in each other, whose places `round`
/// gives, each file carrying the next, the last the first again. The
/// kernel lets no Unix socket be sent where it would come to carry itself
/// (ADR 0525), so only a damaged image holds such files.
fn cycle(files: &[OpenFile], round: impl Iterator<Item = usize>) -> String {
    let tokens: Vec<String> = round.map(|index| format!("{:#x}", files[index].token)).collect();
    format!(
        "{}: the files in flight go round ({}), which no kernel lets sockets do: a file is \
         restored before it is sent, so none of them can be",
        image::FILES,
        tokens.join(" carries ")
    )
}

/// Gives the file in the keeper's slot `slot` to each descriptor that held
/// `file`, with the rights it held it with.
fn give(
    calls: &mut dyn Calls,
    file: &OpenFile,
    rights: u64,
    slot: u32,
    processes: &BTreeMap<u32, u32>,
) -> Result<(), String> {
    for holder in &file.holders {
        let process = processes.get(&holder.process).ok_or("a holder that is not made")?;
        let to = SLOT_FD_BASE + holder.fd;
        calls.system().share(*process, slot, to, Rights(rights)).map_err(|why| {
            format!("descriptor {} of process {}: {why}", holder.fd, holder.process)
        })?;
    }
    Ok(())
}

/// Makes a network socket from its records: the socket of the container's
/// network space from its socket record (radix-network-space(2)'s
/// `restore_socket`), then the open file it is given its file record
/// (radix-file(2)'s `restore`), each with its bytes in `files.img`.
///
/// # Errors
///
/// The kernel's refusal of either.
pub fn make_inet(
    calls: &mut dyn Calls,
    file: &OpenFile,
    socket: &Connection,
    data: BorrowedFd<'_>,
) -> Result<u32, String> {
    let offset = socket.data.map_or(0, |data| data.offset);
    let slot = calls.restore_socket(&socket.record, data, offset)?;
    let own = file.data.map_or(0, |data| data.offset);
    calls.restore_file(slot, &file.record, (data, own), &[])?;
    Ok(slot)
}

/// A network socket a `--frozen` restore leaves for `resume`, with what it
/// is to be given to.
#[derive(Debug)]
struct Waiting {
    token: u64,
    file: OpenFile,
    socket: Connection,
    /// The keeper's slot of each process that holds it, with the
    /// descriptor and the rights.
    holders: Vec<(u32, u32, u64)>,
}

impl Waiting {
    fn of(
        file: &OpenFile,
        socket: &Connection,
        processes: &BTreeMap<u32, u32>,
    ) -> Result<Waiting, String> {
        let rights = image::file_record(file)?.status.rights;
        let holders = file
            .holders
            .iter()
            .map(|holder| {
                let process = processes.get(&holder.process).copied();
                process.map(|slot| (slot, holder.fd, rights)).ok_or("a holder that is not made")
            })
            .collect::<Result<_, _>>()?;
        Ok(Waiting { token: file.token, file: file.clone(), socket: socket.clone(), holders })
    }
}

/// What a `--frozen` restore leaves for `resume`: the network sockets,
/// which a space Podman has not yet put on its network could not bind,
/// and the event queues' watches of them.
#[derive(Debug, Default)]
pub struct Deferred {
    /// `files.img`, which holds their bytes.
    data: Option<OwnedFd>,
    sockets: Vec<Waiting>,
    /// The keeper's slot of each event queue, and its watch of one of them.
    watches: Vec<(u32, QueueWatch)>,
}

impl Deferred {
    /// Whether nothing waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sockets.is_empty()
    }

    /// Makes the network sockets, gives them to their descriptors, and adds
    /// the watches of them.
    ///
    /// # Errors
    ///
    /// The socket that could not be made.
    pub fn make(self, calls: &mut dyn Calls) -> Result<(), String> {
        let Some(data) = &self.data else { return Ok(()) };
        let mut made = BTreeMap::new();
        let made_all = self.make_sockets(calls, data.as_fd(), &mut made).and_then(|()| {
            for (queue, watch) in &self.watches {
                calls.queue_add(*queue, made.get(&watch.target).copied(), watch)?;
            }
            Ok(())
        });
        // The processes hold the sockets and the queues now.
        let queues = self.watches.iter().map(|&(queue, _)| queue);
        for slot in made.into_values().chain(queues).collect::<BTreeSet<_>>() {
            calls.system().close(slot);
        }
        made_all
    }

    /// Makes each network socket and gives it to its descriptors, noting
    /// the keeper's slot of each in `made`, by token.
    fn make_sockets(
        &self,
        calls: &mut dyn Calls,
        data: BorrowedFd<'_>,
        made: &mut BTreeMap<u64, u32>,
    ) -> Result<(), String> {
        for waiting in &self.sockets {
            let named =
                |why: String| format!("{}: the socket {:#x}: {why}", image::SOCKETS, waiting.token);
            let slot = make_inet(calls, &waiting.file, &waiting.socket, data).map_err(named)?;
            made.insert(waiting.token, slot);
            for &(process, fd, rights) in &waiting.holders {
                calls
                    .system()
                    .share(process, slot, SLOT_FD_BASE + fd, Rights(rights))
                    .map_err(named)?;
            }
        }
        Ok(())
    }
}
