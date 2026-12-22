// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The open files of a checkpoint: each descriptor of each process
//! described (radix-process(2)'s `describe`), and each file in flight on a
//! Unix socket's queues after the socket, one entry for each open file
//! description however many descriptors hold it, as its token says.
//!
//! What each record cannot carry alone is refused here, before the memory
//! is written: an established TCP connection without `--tcp-established`,
//! a lock without `--file-locks`, a deleted file larger than
//! [`CONTENT_MAX`], a file whose path the kernel did not keep but a
//! netlink socket's, which linuxd's state names, a Unix socket named by no
//! absolute path, a socket in flight that carries files in flight itself,
//! and a pipe, socket or terminal whose other end is outside the
//! container, but for process 1's standard descriptors. Those, and a file
//! process 1 holds as one by a path that names another file in the
//! container's view, are carried as the standard descriptors they are.

use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::AsFd;

use radix_abi::checkpoint::RecordKind;
use radix_abi::process::IN_FLIGHT;
use radix_abi::startup::SLOT_FD_BASE;
use radix_checkpoint::file::{FileKind, FileRecord, Phase, Way};
use radix_checkpoint::socket::SocketRecord;

use super::{Data, Found};
use crate::hull::assemble::Failed;
use crate::hull::checkpoint::image::{
    CONTENT_MAX, Connection, Extent, FILES, Files, Folder, Holder, MEMORY_FILE_MAX, OpenFile,
    SOCKETS, Sockets, proc_self_as, record_error,
};
use crate::hull::checkpoint::linuxd::{self, NODE_BASE};
use crate::hull::checkpoint::log::Log;
use crate::hull::checkpoint::save::Request;
use crate::hull::checkpoint::{Calls, Described};

/// The open files a walk found.
#[derive(Debug, Default)]
pub struct Walked {
    pub files: Vec<OpenFile>,
    pub sockets: Vec<Connection>,
    /// The tokens of the pages of the memory files among them, whose
    /// mappings their content carries.
    pub memory_files: BTreeSet<u64>,
}

impl Walked {
    /// Writes `files.json` and `sockets.json`.
    ///
    /// # Errors
    ///
    /// What the image folder refused.
    pub fn write(&self, image: &Folder) -> Result<(), String> {
        image.json(FILES, &Files { files: self.files.clone() })?;
        image.json(SOCKETS, &Sockets { sockets: self.sockets.clone() })
    }
}

/// Describes the open files of `found`'s processes, their bytes in
/// `data`, with `linuxd` the state of linuxd's netlink sockets, which the
/// files on them are joined to.
///
/// # Errors
///
/// The first file no image carries, named by its process and descriptor.
pub fn walk(
    calls: &mut dyn Calls,
    request: &Request<'_>,
    linuxd: &linuxd::State,
    data: &mut Data,
    found: &[Found],
    log: &mut Log,
) -> Result<Walked, String> {
    let walked = Walked::default();
    let mut walk = Walk { calls, request, linuxd, data, walked, seen: BTreeMap::new() };
    for process in found.iter().filter(|process| process.space.is_some()) {
        for fd in walk.calls.descriptors(process.slot)? {
            let slot = SLOT_FD_BASE.checked_add(fd).ok_or("a descriptor past the last slot")?;
            let holder = Holder { process: process.pid, fd };
            walk.describe(process, slot, Some(holder))?;
        }
    }
    let Walk { calls, data, mut walked, .. } = walk;
    standard(&mut walked.files)?;
    from_the_machine(calls, &mut walked.files, log)?;
    openers(calls, &mut walked.files, found)?;
    let (files, len) = (walked.files.len(), data.len);
    log.line(format_args!("described {files} open files, {len} bytes of them"));
    Ok(walked)
}

/// The walk of the open files under way.
struct Walk<'a, 'b> {
    calls: &'a mut dyn Calls,
    request: &'a Request<'b>,
    linuxd: &'a linuxd::State,
    data: &'a mut Data,
    walked: Walked,
    /// The place in `walked.files` of each token seen.
    seen: BTreeMap<u64, usize>,
}

impl Walk<'_, '_> {
    /// Describes the file in `process`'s slot `slot`, which `holder` holds,
    /// or which is in flight there for none.
    fn describe(
        &mut self,
        process: &Found,
        slot: u32,
        holder: Option<Holder>,
    ) -> Result<(), String> {
        let (pid, fd) = (process.pid, slot.wrapping_sub(SLOT_FD_BASE));
        let named = || match holder {
            Some(_) => format!("descriptor {fd} of process {pid}"),
            None => format!("a file in flight on descriptor {} of process {pid}", slot & 0xffff),
        };
        let offset = self.data.len;
        let described = self.calls.describe(process.slot, slot, self.data.file.as_fd(), offset)?;
        let (bytes, data_size) = match described {
            Described::File { record, data_size } => (record, data_size),
            Described::Refused(why) => return Err(format!("{}: {why}", named())),
        };
        let (file, socket) = split_inet(&bytes).map_err(|why| format!("{}: {why}", named()))?;
        let record =
            FileRecord::read(file).map_err(|why| format!("{}: {}", named(), record_error(why)))?;
        if let Some(&index) = self.seen.get(&record.token) {
            if holder.is_none() && self.carries_unix_socket(&record) {
                // A restore could not send it: radix-file(2)'s restore
                // takes no file once sent, and a socket that holds a Unix
                // socket in flight is never sent (ADR 0525).
                return Err(format!(
                    "{}: a socket in flight carries a Unix socket in flight",
                    named()
                ));
            }
            self.walked.files[index].holders.extend(holder);
            return Ok(());
        }
        self.refusals(&record, socket).map_err(|why| format!("{}: {why}", named()))?;
        let own = record.data_size().ok_or_else(|| format!("{}: its queues overflow", named()))?;
        let theirs = match socket {
            Some(socket) => SocketRecord::read(socket)
                .map_err(|why| format!("{}: its socket record: {}", named(), record_error(why)))?
                .data_len(),
            None => 0,
        };
        if own.checked_add(theirs) != Some(data_size) {
            return Err(format!("{}: the kernel wrote {data_size} bytes of its queues", named()));
        }
        let extent = |at: u64, size: u64| (size > 0).then_some(Extent { offset: at, size });
        let data = extent(offset, own);
        self.data.len += data_size;
        let content =
            self.content(process, slot, &record).map_err(|why| format!("{}: {why}", named()))?;
        if let Some(memory) = record.memory {
            self.walked.memory_files.insert(memory.pages);
        }
        // A connected stream socket's name is its listener's, which it
        // takes without being bound.
        let bound = record.kind == FileKind::UnixSocket
            && !record.name.is_empty()
            && record.stream.is_none();
        let name_access = if bound {
            self.calls.name_access(record.name).map_err(|why| format!("{}: {why}", named()))?
        } else {
            None
        };
        let token = record.token;
        self.seen.insert(token, self.walked.files.len());
        self.walked.files.push(OpenFile {
            token,
            record: file.to_vec(),
            data,
            content,
            holders: holder.into_iter().collect(),
            stdio: None,
            console: false,
            name_access,
            opener: None,
        });
        if let Some(socket) = socket {
            let data = extent(offset + own, theirs);
            self.walked.sockets.push(Connection { token, record: socket.to_vec(), data });
        }
        let flying: Vec<u64> =
            record.flights().flat_map(|flight| flight.files().map(|(token, _)| token)).collect();
        for (index, _) in flying.iter().enumerate() {
            if holder.is_none() {
                return Err(format!("{}: a socket in flight carries files in flight", named()));
            }
            let index = u32::try_from(index).ok().filter(|&index| index < 1 << 15);
            let place = index.filter(|_| slot < 1 << 16).ok_or_else(|| {
                format!("{}: more files in flight than a slot number names", named())
            })?;
            self.describe(process, IN_FLIGHT | place << 16 | slot, None)?;
        }
        Ok(())
    }

    /// Whether a file in flight in the socket `record` describes is a Unix
    /// socket, of the files walked so far: a socket a process holds has its
    /// files in flight walked with it.
    fn carries_unix_socket(&self, record: &FileRecord<'_>) -> bool {
        record.flights().flat_map(|flight| flight.files().map(|(token, _)| token)).any(|token| {
            self.seen.get(&token).is_some_and(|&index| {
                FileRecord::read(&self.walked.files[index].record)
                    .is_ok_and(|carried| carried.kind == FileKind::UnixSocket)
            })
        })
    }

    /// What refuses the file `record` describes, with `socket` the record
    /// of a network socket's connection.
    fn refusals(&self, record: &FileRecord<'_>, socket: Option<&[u8]>) -> Result<(), String> {
        let options = self.request.options;
        if let Some(socket) = socket
            && !options.tcp_established
            && SocketRecord::read(socket).is_ok_and(|read| read.connection.is_some())
        {
            return Err("an established TCP connection: checkpoint with --tcp-established".into());
        }
        if !options.file_locks && record.locks().next().is_some() {
            return Err("it holds a lock: checkpoint with --file-locks".into());
        }
        if record.kind == FileKind::Inet && !self.request.in_space {
            return Err("a network socket on the person's own network, which a restore cannot \
                        make again: give the container a network namespace"
                .into());
        }
        let by_path = matches!(record.kind, FileKind::File | FileKind::Directory | FileKind::Fifo);
        let netlink = self.linuxd.socket_of(record).is_some();
        if by_path && !netlink && record.path.is_none_or(|path| path.first() != Some(&b'/')) {
            if record.node.is_some_and(|node| node.number >= NODE_BASE) {
                return Err("a netlink socket that linuxd does not hold".into());
            }
            return Err("its path was too long for the kernel to keep".into());
        }
        if record.kind == FileKind::UnixSocket
            && !record.name.is_empty()
            && record.name.first() != Some(&b'/')
        {
            return Err(format!(
                "a Unix socket named {:?}, by no absolute path",
                String::from_utf8_lossy(record.name)
            ));
        }
        Ok(())
    }

    /// The content of a deleted file or a memory file, copied to
    /// `files.img`.
    fn content(
        &mut self,
        process: &Found,
        slot: u32,
        record: &FileRecord<'_>,
    ) -> Result<Option<Extent>, String> {
        let deleted = record.kind == FileKind::File && record.node.is_some_and(|n| n.links == 0);
        let max = match record.memory {
            Some(_) => MEMORY_FILE_MAX,
            None if deleted => CONTENT_MAX,
            None => return Ok(None),
        };
        let at = self.data.len;
        let copied =
            self.calls.copy_content(process.slot, slot, max, self.data.file.as_fd(), at)?;
        let Some(size) = copied else {
            return Err(format!("it is larger than {max} bytes, which an image carries at most"));
        };
        self.data.len += size;
        Ok(Some(Extent { offset: at, size }))
    }
}

/// A file's record, and for a network socket the socket's record after
/// it, which radix-process(2)'s `describe` writes in one buffer: the
/// network socket's connection is a record of its own (ADR 0958), and its
/// bytes follow the file's own in the data file.
///
/// # Errors
///
/// A record that is not one, or a socket's record after another kind's.
pub fn split_inet(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>), Failed> {
    let (kind, len) = radix_checkpoint::header(bytes).map_err(record_error)?;
    if kind != RecordKind::File {
        return Err("its record is not of a file".into());
    }
    let (file, rest) = bytes.split_at(len);
    if rest.is_empty() {
        return Ok((file, None));
    }
    let (kind, socket_len) = radix_checkpoint::header(rest).map_err(record_error)?;
    let inet = FileRecord::read(file).is_ok_and(|record| record.kind == FileKind::Inet);
    if kind != RecordKind::Socket || socket_len != rest.len() || !inet {
        return Err("a record follows its record that is not its socket's".into());
    }
    Ok((file, Some(rest)))
}

/// Marks each pipe, socket and terminal whose other end no process of the
/// container holds as the standard descriptor of process 1's that holds
/// it, which a restore gives the new runtime's of the same number: the
/// ends hull-monitor or conmon gave `create`. A terminal that is one of
/// those descriptors is the container's console, which a program may open
/// again (`/dev/tty`): each such file is marked as one of the console.
///
/// # Errors
///
/// Any other such file, which process 1 does not hold as its 0, 1 or 2.
fn standard(files: &mut [OpenFile]) -> Result<(), String> {
    let mut ways: BTreeMap<u64, (bool, bool)> = BTreeMap::new();
    let mut reads = BTreeSet::new();
    let mut inboxes = BTreeSet::new();
    let mut masters = BTreeSet::new();
    let records: Vec<FileRecord<'_>> = files
        .iter()
        .map(|file| FileRecord::read(&file.record).map_err(record_error))
        .collect::<Result<_, _>>()?;
    for record in &records {
        if let (FileKind::Pipe, Some(pipe)) = (record.kind, record.pipe) {
            let both = ways.entry(pipe.token).or_default();
            both.0 |= pipe.way != Way::Writes;
            both.1 |= pipe.way != Way::Reads;
        }
        reads.extend(record.stream.map(|stream| stream.rx));
        reads.extend(record.waiting().map(|waiting| waiting.rx));
        inboxes.extend(record.datagram.map(|datagram| datagram.inbox));
        masters.extend(record.terminal.filter(|t| t.master).map(|terminal| terminal.token));
    }
    let consoles: BTreeSet<u64> = files
        .iter()
        .zip(&records)
        .filter(|(file, _)| standard_descriptor(file).is_some())
        .filter_map(|(_, record)| record.terminal.map(|terminal| terminal.token))
        .collect();
    let mut outside = Vec::new();
    for (index, record) in records.iter().enumerate() {
        let alone = match record.kind {
            FileKind::Pipe => {
                record.pipe.is_some_and(|pipe| ways.get(&pipe.token) != Some(&(true, true)))
            }
            FileKind::UnixSocket => {
                let connected =
                    record.socket.is_some_and(|socket| socket.phase == Phase::Connected);
                // A connection whose other end was closed is whole in the
                // container: a restore makes the other end and closes it.
                let stream = record.stream.is_some_and(|stream| !reads.contains(&stream.tx))
                    && !record.peer_closed;
                let datagram =
                    record.datagram.is_some_and(|d| d.peer != 0 && !inboxes.contains(&d.peer));
                (connected && stream) || (datagram && record.peer_name.is_empty())
            }
            FileKind::Terminal => {
                record.terminal.is_some_and(|t| !t.master && !masters.contains(&t.token))
            }
            _ => false,
        };
        if alone {
            let console = record.terminal.is_some_and(|t| consoles.contains(&t.token));
            outside.push((index, record.kind, console));
        }
    }
    drop(records);
    for (index, kind, console) in outside {
        let file = &mut files[index];
        let Some(fd) = standard_descriptor(file) else {
            if console {
                file.console = true;
                continue;
            }
            let held = file.holders.first().map_or_else(
                || "a file in flight".to_string(),
                |holder| format!("descriptor {} of process {}", holder.fd, holder.process),
            );
            return Err(format!(
                "{held}: a {} whose other end is outside the container, or closed: a \
                 checkpoint carries from outside only process 1's standard descriptors",
                kind_name(kind)
            ));
        };
        file.stdio = Some(fd);
    }
    Ok(())
}

/// The lowest of process 1's standard descriptors that holds `file`.
fn standard_descriptor(file: &OpenFile) -> Option<u32> {
    let own = file.holders.iter().filter(|holder| holder.process == 1 && holder.fd <= 2);
    own.map(|holder| holder.fd).min()
}

/// Marks each file process 1 holds as its 0, 1 or 2 by a path that names
/// another file in the container's view, or none, as that standard
/// descriptor, which a restore gives the new runtime's of the same number,
/// as it does an outside pipe's end: a file of the machine's that `create`
/// was given, such as one a shell's `>` opened, whose path is the
/// machine's. A restore opens each other file again by its path.
///
/// # Errors
///
/// A path whose file the kernel would not look up in the view.
fn from_the_machine(
    calls: &mut dyn Calls,
    files: &mut [OpenFile],
    log: &mut Log,
) -> Result<(), String> {
    for file in files.iter_mut().filter(|file| file.stdio.is_none()) {
        let Some(fd) = standard_descriptor(file) else { continue };
        let record = FileRecord::read(&file.record).map_err(record_error)?;
        if !matches!(record.kind, FileKind::File | FileKind::Directory | FileKind::Fifo) {
            continue;
        }
        // A deleted file is carried by its content, not opened by a path.
        let (Some(path), Some(node)) = (record.path, record.node) else { continue };
        if node.links == 0 {
            continue;
        }
        let named = |why| format!("descriptor {fd} of process 1: {why}");
        if calls.node_at(path).map_err(named)? != Some(node.number) {
            let path = String::from_utf8_lossy(path);
            log.line(format_args!(
                "descriptor {fd} of process 1 is {path} of the machine, not of the container: \
                 a restore gives it the runtime's"
            ));
            file.stdio = Some(fd);
        }
    }
    Ok(())
}

/// Names the opener of each file opened through `/proc/self` or
/// `/proc/thread-self`: the process of `found` whose own folder there
/// leads to the file's node. None does if the opener has ended, and a
/// restore takes the first holder's folder then.
///
/// # Errors
///
/// A path whose file the kernel would not look up in the view.
fn openers(calls: &mut dyn Calls, files: &mut [OpenFile], found: &[Found]) -> Result<(), String> {
    for file in files.iter_mut() {
        let record = FileRecord::read(&file.record).map_err(record_error)?;
        let (Some(path), Some(node)) = (record.path, record.node) else { continue };
        for process in found {
            // A path through neither link is no process's own.
            let Some(own) = proc_self_as(path, process.pid) else { break };
            if calls.node_at(&own)? == Some(node.number) {
                file.opener = Some(process.pid);
                break;
            }
        }
    }
    Ok(())
}

/// What a kind of file is called in a refusal.
fn kind_name(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Pipe => "pipe",
        FileKind::UnixSocket => "Unix socket",
        FileKind::Terminal => "terminal",
        _ => "file",
    }
}
