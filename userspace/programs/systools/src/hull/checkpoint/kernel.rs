// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The real [`Calls`]: each method the keeper's call of radix-process(2),
//! radix-address-space(2), radix-resource-domain(2), radix-number-space(2),
//! radix-network-space(2), radix-directory(2), radix-file(2) or
//! radix-event-queue(2), on the objects it holds in the slots `assemble.rs`
//! names, through `radix_abi`'s wrappers. A file the keeper makes is held
//! by its [`Kernel`] as `create`'s objects are. Built for another system,
//! every call fails, which the host's tests never reach: they use the fake
//! of `tests.rs`.

use std::fs::File;
use std::io::Read;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::time::Duration;

use radix_abi::address_space::{self, MapFlags, SaveFlags};
use radix_abi::capability::Rights;
use radix_abi::checkpoint::{CheckpointRefusal, PageRun};
use radix_abi::directory::{self, AttachFlags, FileKind, FileStatus, OpenFlags, PathFlags};
use radix_abi::errors::{File as FileError, Kernel as KernelError};
use radix_abi::event_queue::{self, QueueEvent, QueueFilter, QueueFlags, QueueWaitFlags};
use radix_abi::file::{self, Seals};
use radix_abi::network::SocketType;
use radix_abi::number_space::{self, NumberPair};
use radix_abi::process::{self, ClockKind, CounterFlags, MemoryFileFlags, PipeFlags};
use radix_abi::{Status, network_space, resource_domain, startup, terminal};
use radix_checkpoint::file::QueueWatch;
use radix_checkpoint::memory::{read_region, read_run};
use sysapi::dir::Dir;
use sysapi::kernel::{new_descriptor, slot_of};

use super::image::{Clocks, NameAccess, copy_range};
use super::{Area, Calls, Described, Make, Map, Pair, Saved};
use crate::hull::assemble::kernel::{failed, relative};
use crate::hull::assemble::{Failed, KEEPER_SPACE, Kernel, System};
use crate::hull::keeper::FREEZE_TIME;
use crate::sys::SYS;
use crate::util::strip_os_error;

/// The most bytes of a record the kernel writes: a network socket's two.
const RECORD_ROOM: usize = 2 * radix_checkpoint::MAX;

/// How many mappings, runs and ipc records one call is given room for.
const BATCH: usize = 256;

/// How many bytes a copy between files moves at a time.
const COPY_CHUNK: usize = 1 << 16;

/// The keeper's calls: its [`Kernel`]; the container's view, which files
/// are opened through; and the root of the container's own memory
/// filesystem, its `/dev/shm`, if it has an IPC namespace of its own.
#[derive(Debug)]
pub struct Keeping<'a> {
    pub kernel: &'a mut Kernel,
    pub view: BorrowedFd<'a>,
    /// The capability `memory_filesystem` gave `create`, with the bypass
    /// right that radix-directory(2)'s `ipc_records`, `ipc_restore` and,
    /// for a segment whatever its mode, `ipc_attach` need: the view has
    /// the filesystem without it, as the container must not pass the
    /// objects' modes.
    pub shm: Option<BorrowedFd<'a>>,
}

/// A refusal in words.
fn refusal(why: CheckpointRefusal) -> &'static str {
    match why {
        CheckpointRefusal::None => "no refusal",
        CheckpointRefusal::Traced => "it is traced",
        CheckpointRefusal::VforkParent => "it waits for a child vfork made to exec or end",
        CheckpointRefusal::InnerNumberSpace => {
            "it is in a number space made inside the container, which no checkpoint carries"
        }
        CheckpointRefusal::NativeObject => {
            "it holds a native capability no checkpoint carries: a window, a device, a ring"
        }
        CheckpointRefusal::MappingKind => "it maps frames, a ring or a device",
        CheckpointRefusal::FileKind => {
            "a kind of file no checkpoint carries: a device file, or a FUSE file not of the \
             container's linuxd"
        }
        CheckpointRefusal::ForeignCredentials => {
            "a Unix socket's queue holds credentials of a process outside the container"
        }
        CheckpointRefusal::PingSocket => "a ping socket, which no checkpoint carries",
        CheckpointRefusal::TcpState => {
            "a TCP socket neither listening nor connected, or a connection being made, ended or \
             reset, which no checkpoint carries; a listening socket with such a connection \
             waiting is refused with it"
        }
        CheckpointRefusal::MachineStacks => {
            "a TCP connection through the machine's own stacks, not the container's network \
             space, which no checkpoint carries: one a published port took on the machine's \
             loopback, or one to the gateway that it carries to the machine"
        }
    }
}

/// Nanoseconds, as the kernel takes them.
fn nanoseconds(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

/// Whether `status` is `error`.
fn is(status: Status, error: KernelError) -> bool {
    KernelError::from_status(status) == Some(error)
}

/// The owner, group and permission bits of a FileStatus's bytes.
fn access_of(status: &[u8; FileStatus::SIZE]) -> NameAccess {
    let u32_at = |at: usize| {
        u32::from_le_bytes([status[at], status[at + 1], status[at + 2], status[at + 3]])
    };
    let mode =
        u16::from_le_bytes([status[FileStatus::OFFSET_MODE], status[FileStatus::OFFSET_MODE + 1]]);
    NameAccess {
        owner: u32_at(FileStatus::OFFSET_OWNER),
        group: u32_at(FileStatus::OFFSET_GROUP),
        mode: u32::from(mode),
    }
}

impl Keeping<'_> {
    /// The view's slot.
    fn view_slot(&self) -> u32 {
        slot_of(&self.view)
    }

    /// The slot of the container's own memory filesystem, whose System V
    /// objects the ipc calls name by the empty path, its root.
    fn shm_slot(&self) -> Result<u32, Failed> {
        self.shm.map(|fd| slot_of(&fd)).ok_or_else(|| {
            "the container has no IPC namespace of its own, whose System V objects the keeper \
             holds"
                .into()
        })
    }

    /// The file the keeper holds in `slot`, to read and write.
    fn file(&self, slot: u32) -> Result<File, Failed> {
        let fd = self.kernel.held(slot).ok_or("a file the keeper does not hold")?;
        fd.try_clone_to_owned().map(File::from).map_err(|error| strip_os_error(&error))
    }

    /// Keeps `fd`: its slot.
    fn keep(&mut self, fd: OwnedFd) -> u32 {
        self.kernel.hold(fd)
    }

    /// A record of up to [`RECORD_ROOM`] bytes that `call` writes into
    /// the buffer it is given, answering its size: asked again with room
    /// for a larger one.
    fn record(
        mut call: impl FnMut(&mut [u8]) -> Result<(u64, CheckpointRefusal), Status>,
        what: &str,
    ) -> Result<Result<Vec<u8>, &'static str>, Failed> {
        let mut buffer = vec![0u8; 4096];
        loop {
            let (size, why) = call(&mut buffer).map_err(failed(what))?;
            if why != CheckpointRefusal::None {
                return Ok(Err(refusal(why)));
            }
            let size = usize::try_from(size).unwrap_or(usize::MAX);
            if size <= buffer.len() {
                buffer.truncate(size);
                return Ok(Ok(buffer));
            }
            if size > RECORD_ROOM {
                return Err(format!("{what}: a record of {size} bytes"));
            }
            buffer.resize(size, 0);
        }
    }
}

impl Calls for Keeping<'_> {
    fn system(&mut self) -> &mut dyn System {
        self.kernel
    }

    fn frozen(&mut self) -> Result<bool, Failed> {
        resource_domain::freezing(&SYS, startup::SLOT_DOMAIN)
            .map(|now| now.effective)
            .map_err(failed("its freezer"))
    }

    fn freeze(&mut self) -> Result<bool, Failed> {
        resource_domain::set_frozen(&SYS, startup::SLOT_DOMAIN, true, nanoseconds(FREEZE_TIME))
            .map(|done| done.all_held)
            .map_err(failed("freezing"))
    }

    fn thaw(&mut self) -> Result<(), Failed> {
        resource_domain::set_frozen(&SYS, startup::SLOT_DOMAIN, false, 0)
            .map(drop)
            .map_err(failed("thawing"))
    }

    fn settle(&mut self, wait: Duration) -> Result<(bool, u32), Failed> {
        resource_domain::settle(&SYS, startup::SLOT_DOMAIN, nanoseconds(wait))
            .map(|done| (done.settled, done.unsettled))
            .map_err(failed("settling"))
    }

    fn set_quiet(&mut self, quiet: bool) -> Result<(), Failed> {
        network_space::set_quiet(&SYS, KEEPER_SPACE, quiet).map_err(failed("quieting its network"))
    }

    fn sync(&mut self, image: &Dir) -> Result<(), Failed> {
        image.sync().map_err(|error| format!("the image's disk: {}", strip_os_error(&error)))
    }
    fn stop(&mut self) {
        // It ends what it holds; a domain that has stopped already says so.
        let _ = resource_domain::stop(&SYS, startup::SLOT_DOMAIN);
    }

    fn numbers(&mut self) -> Result<Vec<(u32, u64)>, Failed> {
        let mut buffer = vec![0u8; 64 * NumberPair::SIZE];
        loop {
            let count = number_space::list(&SYS, startup::SLOT_NUMBERS, &mut buffer)
                .map_err(failed("its processes"))?
                .count as usize;
            // A process made since the list was sized asks for a larger one.
            if count * NumberPair::SIZE > buffer.len() {
                buffer.resize(count * NumberPair::SIZE, 0);
                continue;
            }
            let (pairs, _) = buffer[..count * NumberPair::SIZE].as_chunks::<{ NumberPair::SIZE }>();
            // NumberPair: the number, 4 bytes reserved, the machine number.
            let pair = |&[a, b, c, d, _, _, _, _, machine @ ..]: &[u8; NumberPair::SIZE]| {
                (u32::from_le_bytes([a, b, c, d]), u64::from_le_bytes(machine))
            };
            return Ok(pairs.iter().map(pair).collect());
        }
    }

    fn process_of(&mut self, machine: u64) -> Result<u32, Failed> {
        self.kernel.make(&format!("process {machine}"), |to| {
            resource_domain::process_of(&SYS, startup::SLOT_DOMAIN, machine, to)
        })
    }

    fn machine_of(&mut self, number: u32) -> Result<u64, Failed> {
        number_space::machine(&SYS, startup::SLOT_NUMBERS, number.into())
            .map(|found| found.machine)
            .map_err(failed(&format!("process {number}")))
    }

    fn clock_offsets(&mut self) -> Result<(i64, i64), Failed> {
        number_space::clock_offsets(&SYS, startup::SLOT_NUMBERS)
            .map(|offsets| (offsets.monotonic_ns, offsets.boottime_ns))
            .map_err(failed("its clocks"))
    }

    fn set_clock_offsets(&mut self, monotonic_ns: i64, boottime_ns: i64) -> Result<(), Failed> {
        number_space::set_clock_offsets(&SYS, startup::SLOT_NUMBERS, monotonic_ns, boottime_ns)
            .map_err(failed("moving its clocks"))
    }

    fn clocks(&mut self) -> Result<Clocks, Failed> {
        let read = |kind| {
            process::clock(&SYS, startup::SLOT_PROCESS, kind)
                .map(|now| now.ns)
                .map_err(failed("reading the clocks"))
        };
        Ok(Clocks {
            monotonic_ns: read(ClockKind::Monotonic)?,
            boottime_ns: read(ClockKind::Boottime)?,
            realtime_ns: read(ClockKind::Realtime)?,
        })
    }

    fn setting(&mut self, name: &str) -> Result<String, Failed> {
        let mut text = [0u8; 64];
        let len = network_space::setting(&SYS, KEEPER_SPACE, name.as_bytes(), &[], false, &mut text)
            .map_err(failed(&format!("its setting {name}")))?
            .len as usize;
        Ok(String::from_utf8_lossy(&text[..len.min(text.len())]).into_owned())
    }

    fn set_setting(&mut self, name: &str, value: &str) -> Result<(), Failed> {
        self.kernel.set_setting(KEEPER_SPACE, name, value)
    }

    fn save(&mut self, process: u32) -> Result<Saved, Failed> {
        let saved = Keeping::record(
            |buffer| process::save(&SYS, process, buffer).map(|done| (done.size, done.refused)),
            "saving it",
        )?;
        Ok(saved.map_or_else(Saved::Refused, Saved::Record))
    }

    fn save_thread(&mut self, process: u32, index: u32) -> Result<Option<Saved>, Failed> {
        let mut past = false;
        let saved = Keeping::record(
            |buffer| match process::save_thread(&SYS, process, index, buffer) {
                Err(status) if is(status, KernelError::OutOfRange) => {
                    past = true;
                    Ok((0, CheckpointRefusal::None))
                }
                done => done.map(|done| (done.size, done.refused)),
            },
            "saving its thread",
        )?;
        Ok((!past).then(|| saved.map_or_else(Saved::Refused, Saved::Record)))
    }

    fn descriptors(&mut self, process: u32) -> Result<Vec<u32>, Failed> {
        let mut numbers = Vec::new();
        let mut first = startup::SLOT_FD_BASE;
        loop {
            let used = process::slots_used(&SYS, process, first).map_err(failed("its slots"))?;
            let mut bits = used.used;
            while bits != 0 {
                numbers.push(first - startup::SLOT_FD_BASE + bits.trailing_zeros());
                bits &= bits - 1;
            }
            first = match first.checked_add(64) {
                Some(next) if next < used.slots => next,
                _ => return Ok(numbers),
            };
        }
    }

    fn describe(
        &mut self,
        process: u32,
        slot: u32,
        data: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<Described, Failed> {
        let data_slot = slot_of(&data);
        let mut data_size = 0;
        let described = Keeping::record(
            |buffer| {
                let done = process::describe(&SYS, process, slot, buffer, data_slot, offset)?;
                data_size = done.data_size;
                Ok((done.size, done.refused))
            },
            "describing it",
        )?;
        Ok(match described {
            Ok(record) => Described::File { record, data_size },
            Err(why) => Described::Refused(why),
        })
    }

    fn copy_content(
        &mut self,
        process: u32,
        slot: u32,
        max: u64,
        to: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<Option<u64>, Failed> {
        let fd = new_descriptor(|to| process::copy_out(&SYS, process, slot, to))
            .map_err(failed("reading its content"))?;
        let to = to.try_clone_to_owned().map(File::from).map_err(|e| strip_os_error(&e))?;
        let said =
            |error: std::io::Error| format!("copying its content: {}", strip_os_error(&error));
        let mut from = File::from(fd).take(max.saturating_add(1));
        let mut chunk = vec![0u8; COPY_CHUNK];
        let mut copied = 0;
        loop {
            let read = from.read(&mut chunk).map_err(said)?;
            if read == 0 {
                return Ok(Some(copied));
            }
            if copied + read as u64 > max {
                return Ok(None);
            }
            to.write_all_at(&chunk[..read], offset + copied).map_err(said)?;
            copied += read as u64;
        }
    }

    fn ipc_records(&mut self) -> Result<Vec<Vec<u8>>, Failed> {
        let mut records = Vec::new();
        let mut buffer = vec![0u8; BATCH * 256];
        let mut from = 0;
        let shm = self.shm_slot()?;
        loop {
            let done = directory::ipc_records(&SYS, shm, b"", from, &mut buffer)
                .map_err(failed("its System V objects"))?;
            let mut rest = buffer.as_slice();
            for _ in 0..done.count {
                let (_, len) = radix_checkpoint::header(rest)
                    .map_err(|_| "its System V objects: a record that is not one")?;
                records.push(rest[..len].to_vec());
                rest = &rest[len..];
            }
            if done.next == 0 {
                return Ok(records);
            }
            from = done.next;
        }
    }

    fn digest(&mut self, path: &[u8]) -> Result<String, Failed> {
        let text = std::str::from_utf8(path).map_err(|_| "a path that is no text")?;
        let said = |error: std::io::Error| format!("{text}: {}", strip_os_error(&error));
        // The path is the one the file was opened by, which names a link
        // when a library is mapped by its soname: the walk follows a link
        // at its end, as the restore's reopening by path does, and stays
        // in the view. A pipe or a device left at the name is refused
        // rather than read, as a read of it might never end.
        let view = self.view_slot();
        let flags = OpenFlags(OpenFlags::NO_TERMINAL.bits() | OpenFlags::NON_BLOCKING.bits());
        let mut kind = None;
        let fd = new_descriptor(|to| {
            let opened = directory::open(&SYS, view, relative(text), flags, Rights::READ, to, 0)?;
            kind = Some(opened.kind);
            Ok(())
        })
        .map_err(failed(text))?;
        if kind != Some(FileKind::File) {
            return Err(format!("{text}: not a plain file, as a mapped one is"));
        }
        let mut file = File::from(fd);
        let mut context = ring::digest::Context::new(&ring::digest::SHA256);
        let mut chunk = vec![0u8; COPY_CHUNK];
        loop {
            let read = file.read(&mut chunk).map_err(said)?;
            if read == 0 {
                break;
            }
            context.update(&chunk[..read]);
        }
        Ok(super::image::hex(context.finish().as_ref()))
    }

    fn node_at(&mut self, path: &[u8]) -> Result<Option<u64>, Failed> {
        let text = String::from_utf8_lossy(path);
        let mut status = [0u8; FileStatus::SIZE];
        let view = self.view_slot();
        match directory::stat(&SYS, view, relative(&text), PathFlags::NONE, &mut status) {
            Ok(()) => {
                let id = FileStatus::OFFSET_ID;
                let bytes = status.get(id..id + 8).and_then(|bytes| bytes.try_into().ok());
                Ok(bytes.map(u64::from_le_bytes))
            }
            Err(status)
                if matches!(
                    FileError::from_status(status),
                    Some(FileError::NotFound | FileError::NotDirectory | FileError::Outside)
                ) =>
            {
                Ok(None)
            }
            Err(status) => Err(failed(&format!("looking at {text}"))(status)),
        }
    }

    fn name_access(&mut self, path: &[u8]) -> Result<Option<NameAccess>, Failed> {
        let text = String::from_utf8_lossy(path);
        let mut status = [0u8; FileStatus::SIZE];
        let view = self.view_slot();
        match directory::stat(&SYS, view, relative(&text), PathFlags::NO_FOLLOW, &mut status) {
            Ok(()) if status[FileStatus::OFFSET_KIND] == FileKind::Socket as u8 => {
                Ok(Some(access_of(&status)))
            }
            Ok(()) => Ok(None),
            Err(status)
                if matches!(
                    FileError::from_status(status),
                    Some(FileError::NotFound | FileError::NotDirectory | FileError::Outside)
                ) =>
            {
                Ok(None)
            }
            Err(status) => Err(failed(&format!("looking at {text}"))(status)),
        }
    }

    fn space_of(&mut self, process: u32) -> Result<u32, Failed> {
        self.kernel.make("its address space", |to| process::address_space(&SYS, process, to))
    }

    fn regions(&mut self, space: u32) -> Result<Vec<Area>, Failed> {
        let mut areas = Vec::new();
        let mut buffer = vec![0u8; BATCH * 128];
        let mut from = 0;
        loop {
            let done = address_space::regions(&SYS, space, from, &mut buffer)
                .map_err(failed("its mappings"))?;
            let mut rest = buffer.as_slice();
            for _ in 0..done.count {
                let (region, len) = read_region(rest).map_err(|_| "its mappings: no record")?;
                let record = region.record;
                areas.push(Area {
                    start: record.start,
                    end: record.end,
                    rights: record.rights,
                    offset: record.offset,
                    token: record.token,
                    kind: record.kind,
                    flags: record.flags,
                    path: region.path.to_vec(),
                    name: region.name.to_vec(),
                });
                rest = &rest[len..];
            }
            if done.next == 0 {
                return Ok(areas);
            }
            from = done.next;
        }
    }

    fn save_pages(
        &mut self,
        space: u32,
        (start, size): (u64, u64),
        file: BorrowedFd<'_>,
        offset: u64,
        written_only: bool,
    ) -> Result<Option<Vec<PageRun>>, Failed> {
        let flags = if written_only { SaveFlags::WRITTEN_ONLY } else { SaveFlags::NONE };
        let (end, file) = (start + size, slot_of(&file));
        let mut runs = Vec::new();
        let mut buffer = vec![0u8; BATCH * PageRun::SIZE];
        let (mut at, mut offset) = (start, offset);
        while at < end {
            let size = end - at;
            let done =
                address_space::save_pages(&SYS, space, at, size, file, offset, &mut buffer, flags);
            // What it answers of its flags alone.
            if written_only && done == Err(KernelError::InvalidArgument.status(5)) {
                return Ok(None);
            }
            let done = done.map_err(failed(&format!("saving its pages at {at:#x}")))?;
            for run in buffer.as_chunks::<{ PageRun::SIZE }>().0.iter().take(done.count as usize) {
                runs.push(read_run(run).map_err(|_| "saving its pages: a run that is not one")?);
            }
            offset += done.pages * address_space::PAGE_SIZE;
            if done.next <= at {
                return Err(format!("saving its pages at {at:#x}: the kernel went no further"));
            }
            at = done.next;
        }
        Ok(Some(runs))
    }

    fn track_writes(&mut self, space: u32) -> Result<(), Failed> {
        address_space::track_writes(&SYS, space, true).map_err(failed("noting its writes"))
    }

    fn restore(
        &mut self,
        process: u32,
        record: &[u8],
        parent: u32,
        base_filter: &[u8],
    ) -> Result<(), Failed> {
        process::restore(&SYS, process, record, startup::SLOT_NUMBERS, parent, base_filter)
            .map_err(failed("restoring it"))
    }

    fn restore_thread(&mut self, process: u32, record: &[u8]) -> Result<u64, Failed> {
        process::restore_thread(&SYS, process, record)
            .map(|made| made.number)
            .map_err(failed("restoring the thread"))
    }

    fn map(&mut self, space: u32, map: &Map) -> Result<(), Failed> {
        let flags = |shared: bool| {
            let shared = if shared { MapFlags::SHARED.bits() } else { 0 };
            MapFlags(MapFlags::FIXED.bits() | shared)
        };
        match *map {
            Map::Anonymous { at, size, rights, shared } => {
                address_space::map_anonymous(&SYS, space, at, size, Rights(rights), flags(shared))
                    .map(drop)
            }
            Map::File { at, size, rights, shared, file, offset } => address_space::map_file(
                &SYS,
                space,
                at,
                size,
                Rights(rights),
                flags(shared),
                file,
                offset,
            )
            .map(drop),
            Map::Like { from, from_address, at, size, rights } => address_space::map_shared_like(
                &SYS,
                space,
                from,
                from_address,
                at,
                size,
                Rights(rights),
            ),
            Map::Segment { id, at, rights } => {
                // A segment attached without the write right is SHM_RDONLY,
                // which SHM_EXEC may join.
                let mut flags = AttachFlags::NONE.bits();
                if rights & Rights::WRITE.bits() == 0 {
                    flags |= AttachFlags::READ_ONLY.bits();
                    if rights & Rights::EXECUTE.bits() != 0 {
                        flags |= AttachFlags::EXECUTE.bits();
                    }
                }
                let shm = self.shm_slot()?;
                directory::ipc_attach(&SYS, shm, b"", id, space, at, AttachFlags(flags)).map(drop)
            }
        }
        .map_err(failed("mapping it"))
    }

    fn map_vdso(
        &mut self,
        space: u32,
        at: u64,
        build_id: &[u8],
        entries: u32,
    ) -> Result<bool, Failed> {
        address_space::map_vdso(&SYS, space, at, build_id, entries)
            .map(|done| done.same_build)
            .map_err(failed("mapping the vDSO"))
    }

    fn load_pages(
        &mut self,
        space: u32,
        at: u64,
        file: BorrowedFd<'_>,
        offset: u64,
        pages: u64,
    ) -> Result<(), Failed> {
        address_space::load_pages(&SYS, space, at, slot_of(&file), offset, pages)
            .map_err(failed(&format!("loading its pages at {at:#x}")))
    }

    fn share_pages(
        &mut self,
        space: u32,
        (from, from_address): (u32, u64),
        at: u64,
        pages: u64,
    ) -> Result<(), Failed> {
        address_space::share_pages(&SYS, space, from, from_address, at, pages)
            .map_err(failed(&format!("sharing its pages at {at:#x}")))
    }

    fn make(&mut self, how: &Make) -> Result<u32, Failed> {
        let me = startup::SLOT_PROCESS;
        let none = PipeFlags::NONE;
        match how {
            Make::Open { path, rights, directory } => {
                let flags = opening_flags(*directory);
                let text = String::from_utf8_lossy(path);
                let view = self.view_slot();
                self.kernel.make(&format!("opening {text}"), |to| {
                    let path = relative(&text);
                    directory::open(&SYS, view, path, flags, Rights(*rights), to, 0).map(drop)
                })
            }
            Make::Console { side, rights } => {
                let mut number = [0u8; 4];
                let (at, size) = (number.as_mut_ptr() as u64, number.len() as u64);
                let opening = "opening the console again";
                file::control(&SYS, *side, terminal::GET_PTY_NUMBER, 0, at, size)
                    .map_err(failed(opening))?;
                let path = format!("devices/pts/{}", u32::from_le_bytes(number));
                let flags = OpenFlags::NO_TERMINAL.bits() | OpenFlags::NON_BLOCKING.bits();
                self.kernel.make(opening, |to| {
                    let (flags, rights) = (OpenFlags(flags), Rights(*rights));
                    directory::open(&SYS, startup::SLOT_ROOT, path.as_bytes(), flags, rights, to, 0)
                        .map(drop)
                })
            }
            Make::Ghost { path, rights } => self.ghost(path, *rights),
            Make::Socket { kind } => {
                self.kernel.make("making a socket", |to| match SocketType::from_raw(*kind) {
                    Some(SocketType::Datagram) => process::datagram_socket(&SYS, me, to, none),
                    Some(SocketType::SequencedPacket) => {
                        process::socket(&SYS, me, to, PipeFlags::RECORDS)
                    }
                    _ => process::socket(&SYS, me, to, none),
                })
            }
            Make::Counter { semaphore } => {
                let flags = if *semaphore { CounterFlags::SEMAPHORE } else { CounterFlags::NONE };
                self.kernel
                    .make("making a counter", |to| process::event_counter(&SYS, me, to, 0, flags))
            }
            Make::Timer { clock } => {
                let clock = ClockKind::from_raw(*clock).ok_or("a timer on no clock")?;
                self.kernel.make("making a timer file", |to| {
                    process::timer_file(&SYS, me, to, clock, none)
                })
            }
            Make::Signals { mask } => self
                .kernel
                .make("making a signal file", |to| process::signal_file(&SYS, me, to, *mask, none)),
            Make::ProcessFile { machine } => self.kernel.make("making a process file", |to| {
                process::process_file(&SYS, me, *machine, to, none)
            }),
            Make::Watches => self
                .kernel
                .make("making a watch file", |to| process::watch_file(&SYS, me, to, none)),
            Make::Queue => self
                .kernel
                .make("making an event queue", |to| process::event_queue(&SYS, me, to, none)),
            // Charged to the container, as the one its process made was.
            Make::MemoryFile { name } => self.kernel.make("making a memory file", |to| {
                let flags = MemoryFileFlags::ALLOW_SEALING;
                process::memory_file(&SYS, me, name, to, flags, startup::SLOT_DOMAIN)
            }),
        }
    }

    fn make_pair(&mut self, pair: Pair) -> Result<(u32, u32), Failed> {
        let me = startup::SLOT_PROCESS;
        let mut second = None;
        let first = new_descriptor(|a| {
            let made = new_descriptor(|b| match pair {
                Pair::Pipe => process::pipe(&SYS, me, a, b, PipeFlags::NONE),
                Pair::Sockets { kind } => match SocketType::from_raw(kind) {
                    Some(SocketType::Datagram) => {
                        process::datagram_pair(&SYS, me, a, b, PipeFlags::NONE)
                    }
                    Some(SocketType::SequencedPacket) => {
                        process::socket_pair(&SYS, me, a, b, PipeFlags::RECORDS)
                    }
                    _ => process::socket_pair(&SYS, me, a, b, PipeFlags::NONE),
                },
            })?;
            second = Some(made);
            Ok(())
        })
        .map_err(failed("making a pair"))?;
        let second = second.ok_or("making a pair: no second end")?;
        Ok((self.keep(first), self.keep(second)))
    }

    fn bind(&mut self, socket: u32, path: &[u8]) -> Result<(), Failed> {
        let text = String::from_utf8_lossy(path).into_owned();
        let bind =
            || directory::bind_socket(&SYS, slot_of(&self.view), relative(&text), socket, path);
        match bind() {
            Err(status) if FileError::from_status(status) == Some(FileError::Exists) => {
                // The node the checkpointed socket left, which its own close
                // would not have removed either.
                let view = self.view_slot();
                let mut status = [0u8; FileStatus::SIZE];
                directory::stat(&SYS, view, relative(&text), PathFlags::NO_FOLLOW, &mut status)
                    .map_err(failed(&format!("looking at {text}")))?;
                if status[FileStatus::OFFSET_KIND] != FileKind::Socket as u8 {
                    return Err(format!("binding {text}: something else is there now"));
                }
                directory::remove(&SYS, view, relative(&text))
                    .map_err(failed(&format!("removing {text}")))?;
                bind().map_err(failed(&format!("binding {text}")))
            }
            done => done.map_err(failed(&format!("binding {text}"))),
        }
    }

    fn give_name_access(&mut self, path: &[u8], access: NameAccess) -> Result<NameAccess, Failed> {
        let text = String::from_utf8_lossy(path).into_owned();
        let view = self.view_slot();
        let keep = directory::KEEP;
        let set = |what: &str, (owner, group, mode): (u32, u32, u32)| {
            let at = relative(&text);
            match directory::set_access(&SYS, view, at, PathFlags::NO_FOLLOW, owner, group, mode) {
                Ok(()) => Ok(()),
                // The keeper has no capabilities in the container's map:
                // the name keeps what it shows, which the restore logs.
                Err(status) if is(status, KernelError::NotPermitted) => Ok(()),
                Err(status) => Err(failed(&format!("changing the {what} of {text}"))(status)),
            }
        };
        // The mode first: the keeper may change it only while the name
        // shows the inside ids it made it with.
        set("mode", (keep, keep, access.mode))?;
        let shown =
            self.name_access(path)?.ok_or_else(|| format!("{text}: no socket's name is there"))?;
        if (shown.owner, shown.group) == (access.owner, access.group) {
            return Ok(shown);
        }
        set("owner", (access.owner, access.group, keep))?;
        self.name_access(path)?.ok_or_else(|| format!("{text}: no socket's name is there"))
    }

    fn listen(&mut self, socket: u32, backlog: u32) -> Result<(), Failed> {
        file::listen(&SYS, socket, backlog).map_err(failed("listening"))
    }

    fn connect(&mut self, socket: u32, path: &[u8]) -> Result<(), Failed> {
        let text = String::from_utf8_lossy(path);
        directory::connect_socket(&SYS, self.view_slot(), relative(&text), socket)
            .map_err(failed(&format!("connecting to {text}")))
    }

    fn write_file(
        &mut self,
        file: u32,
        at: u64,
        from: BorrowedFd<'_>,
        (offset, size): (u64, u64),
    ) -> Result<(), Failed> {
        let to = self.file(file)?;
        let from = from.try_clone_to_owned().map(File::from).map_err(|e| strip_os_error(&e))?;
        copy_range(&from, offset, &to, at, size)
            .map_err(|error| format!("filling a file: {}", strip_os_error(&error)))
    }

    fn set_size(&mut self, file: u32, size: u64) -> Result<(), Failed> {
        self.file(file)?.set_len(size).map_err(|error| strip_os_error(&error))
    }

    fn seal(&mut self, file: u32, seals: u32) -> Result<(), Failed> {
        file::seal(&SYS, file, Seals(seals)).map(drop).map_err(failed("sealing it"))
    }

    fn watch_add(&mut self, file: u32, path: &[u8], mask: u32) -> Result<(), Failed> {
        let text = String::from_utf8_lossy(path);
        file::watch_add(&SYS, file, self.view_slot(), relative(&text), mask)
            .map(drop)
            .map_err(failed(&format!("watching {text}")))
    }

    fn restore_file(
        &mut self,
        file: u32,
        record: &[u8],
        (data, offset): (BorrowedFd<'_>, u64),
        passed: &[u32],
    ) -> Result<(), Failed> {
        let passed: Vec<u8> = passed.iter().flat_map(|slot| slot.to_le_bytes()).collect();
        file::restore(&SYS, file, record, slot_of(&data), offset, &passed, startup::SLOT_NUMBERS)
            .map_err(failed("restoring it"))
    }

    fn restore_socket(
        &mut self,
        record: &[u8],
        data: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<u32, Failed> {
        let data = slot_of(&data);
        self.kernel.make("restoring a network socket", |to| {
            network_space::restore_socket(&SYS, KEEPER_SPACE, record, data, offset, to)
        })
    }

    fn ipc_restore(
        &mut self,
        record: &[u8],
        data: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<(), Failed> {
        let (shm, numbers) = (self.shm_slot()?, startup::SLOT_NUMBERS);
        directory::ipc_restore(&SYS, shm, b"", record, slot_of(&data), offset, numbers)
            .map_err(failed("restoring it"))
    }

    fn queue_add(
        &mut self,
        queue: u32,
        target: Option<u32>,
        watch: &QueueWatch,
    ) -> Result<(), Failed> {
        let mut flags = QueueFlags::ADD.bits() | watch.options;
        if !watch.enabled {
            flags |= QueueFlags::DISABLE.bits();
        }
        if watch.exclusive {
            flags |= QueueFlags::EXCLUSIVE.bits();
        }
        let user = QueueFilter::from_raw(watch.filter) == Some(QueueFilter::User);
        let fflags = match (user, watch.triggered) {
            (true, true) => watch.fflags | event_queue::USER_TRIGGER,
            (true, false) => watch.fflags,
            (false, _) => watch.asked,
        };
        let change = [QueueEvent {
            ident: watch.ident,
            filter: watch.filter,
            flags: u16::try_from(flags).map_err(|_| "a watch with flags no change has")?,
            fflags,
            data: watch.value,
            udata: watch.udata,
        }];
        // A descriptor's ident is its slot less `base`: the keeper's slot
        // of the file stands for the descriptor the process had.
        let base = match target {
            Some(slot) => {
                u64::from(slot).checked_sub(watch.ident).and_then(|b| u32::try_from(b).ok())
            }
            None => Some(0),
        }
        .ok_or("a watch whose descriptor is past the keeper's slots")?;
        let address = change.as_ptr() as u64;
        event_queue::wait(&SYS, queue, address, 1, 0, 0, base, 0, 0, QueueWaitFlags::NONE)
            .map(drop)
            .map_err(failed("adding its watch"))
    }
}

impl Keeping<'_> {
    /// A file made anew in the folder of `path` in the view, then without a
    /// name: a deleted file's, held with `rights` and the write right that
    /// filling it needs.
    fn ghost(&mut self, path: &[u8], rights: u64) -> Result<u32, Failed> {
        let text = String::from_utf8_lossy(path);
        let name = ghost_name(&text, crate::util::now_ns());
        let view = self.view_slot();
        let flags = OpenFlags(
            OpenFlags::CREATE.bits() | OpenFlags::EXCLUSIVE.bits() | OpenFlags::NO_FOLLOW.bits(),
        );
        let rights = Rights(rights | Rights::WRITE.bits());
        let fd = new_descriptor(|to| {
            directory::open(&SYS, view, name.as_bytes(), flags, rights, to, 0o600).map(drop)
        })
        .map_err(failed(&format!("remaking {text}")))?;
        directory::remove(&SYS, view, name.as_bytes())
            .map_err(failed(&format!("remaking {text}")))?;
        Ok(self.keep(fd))
    }
}

/// The name, relative to the view, of the file that stands in for the
/// deleted file at `path` while it is made: in the same folder, as a
/// deleted file's folder is the one its filesystem is known by, and
/// unlike any name a program gives, by the time `stamp`.
pub(super) fn ghost_name(path: &str, stamp: u64) -> String {
    let folder = path.trim_start_matches('/').rsplit_once('/').map_or("", |(folder, _)| folder);
    if folder.is_empty() {
        format!(".hull-restore-{stamp:016x}")
    } else {
        format!("{folder}/.hull-restore-{stamp:016x}")
    }
}

/// The flags a file, or a `directory`, the container had open is opened
/// with again: a directory with those its C library and the Linux table
/// open every directory with, or whoever the program sends it to could
/// write through it for the program's user.
pub(super) fn opening_flags(directory: bool) -> OpenFlags {
    let flags = OpenFlags::NO_TERMINAL.union(OpenFlags::NON_BLOCKING);
    if directory {
        flags
            .union(OpenFlags::DIRECTORY)
            .union(OpenFlags::ABSOLUTE_LINKS_LEAVE)
            .union(OpenFlags::WRITES_BY_USER)
    } else {
        flags
    }
}
