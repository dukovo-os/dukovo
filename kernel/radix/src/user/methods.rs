// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The methods `cap_call` calls on kernel objects.
//!
//! A label is an interface number and a method number (`(interface << 16)
//! | method`, radix-ipc(7)). The methods of radix-capability(2), with
//! interface 0xffff, work on every capability; the others only on the kind
//! their interface is for. Arguments and results travel in the message's
//! data words, packed and checked by the code ridlc generates from
//! `abi/*.ridl`, so the kernel and every program agree on them.

use alloc::sync::Arc;
use alloc::vec::Vec;

use radix_abi::capability::{self as abi_cap, ObjectKind as AbiKind, Rights as AbiRights};
use radix_abi::checkpoint::PageRun;
use radix_abi::errors::Kernel;
use radix_abi::{address_space, memory, random, ring, thread};
use radix_cap::{CapError, Derivation, ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_ipc::info::Info;
use radix_klog::info;
use radix_mm::{Flags, HEAP};

use super::memory::{
    Anon, FileSource, Placement, ProgramPages, Remap, SharedFile, SharedPages, SpaceObject,
    SpaceRef, cap_rights, checkpoint, frame_made, futex,
};
use super::objects::{self, Found, Object};
use super::posix::signal;
use super::{Result, UserRef, cap_error, error};
use crate::sched::ThreadRef;
use crate::{Arch, caps};

/// What a method did.
pub enum Answer {
    /// It answered, with an info word and data words.
    Reply(u64, [u64; 8]),
    /// The caller exits, with this code: the system call ends it once it
    /// has let go of what it holds.
    Exit(u64),
    /// The calling thread exits, with this code, and once its process no
    /// longer has it, the word at this address becomes 1 and its waiters
    /// wake: radix-process(2)'s `exit_thread_waking`.
    ExitWaking(u64, u64),
    /// The caller returns from a signal handler (`signal_return`, Phase
    /// 8): the system call returns these registers in place of results.
    Restore(radix_hal::SyscallRegs),
}

/// A reply to the method `label`, with `words` of `values`.
pub(super) fn answer(label: u32, words: usize, values: [u64; 8]) -> Result<Answer> {
    Ok(Answer::Reply(Info::reply(label, words), values))
}

/// The version of the interface a kind answers, 0 for kinds whose
/// interface is still to come.
fn version(kind: ObjectKind) -> u32 {
    match kind {
        ObjectKind::Memory => memory::VERSION,
        ObjectKind::Frame => memory::frame::VERSION,
        ObjectKind::AddressSpace => address_space::VERSION,
        ObjectKind::Thread => thread::VERSION,
        ObjectKind::Process => radix_abi::process::VERSION,
        ObjectKind::Endpoint => radix_abi::endpoint::VERSION,
        ObjectKind::Notification => radix_abi::notification::VERSION,
        ObjectKind::Random => random::VERSION,
        ObjectKind::Ring => ring::VERSION,
        ObjectKind::KernelLog => radix_abi::kernel_log::VERSION,
        ObjectKind::File => radix_abi::file::VERSION,
        ObjectKind::Directory => radix_abi::directory::VERSION,
        ObjectKind::ResourceDomain => radix_abi::resource_domain::VERSION,
        ObjectKind::Power => radix_abi::power::VERSION,
        ObjectKind::Names => radix_abi::names::VERSION,
        ObjectKind::Network => radix_abi::network::VERSION,
        ObjectKind::Platform => radix_abi::platform::VERSION,
        ObjectKind::Clock => radix_abi::clock::VERSION,
        ObjectKind::Device => radix_abi::device::VERSION,
        ObjectKind::Firewall => radix_abi::firewall::VERSION,
        ObjectKind::KernelSettings => radix_abi::kernel_settings::VERSION,
        ObjectKind::EventQueue => radix_abi::event_queue::VERSION,
        ObjectKind::LinuxCall => radix_abi::linux_call::VERSION,
        ObjectKind::Jit => radix_abi::jit::VERSION,
        ObjectKind::NumberSpace => radix_abi::number_space::VERSION,
        ObjectKind::UserMap => radix_abi::user_map::VERSION,
        ObjectKind::HostName => radix_abi::host_name::VERSION,
        ObjectKind::NetworkSpace => radix_abi::network_space::VERSION,
        _ => 0,
    }
}

/// Whether the methods of a capability of `kind` take the object it
/// designates from the lookup that found it ([`objects::find`]),
/// rather than looking it up themselves: messages to an endpoint, and the
/// file, directory, process, device and event queue methods.
pub fn takes_object(kind: ObjectKind) -> bool {
    matches!(
        kind,
        ObjectKind::Endpoint
            | ObjectKind::File
            | ObjectKind::Directory
            | ObjectKind::Process
            | ObjectKind::Device
            | ObjectKind::EventQueue
    )
}

/// The arguments of a method called with `info` and the data words
/// `words`.
fn arguments(info: Info, words: &[u64; 8]) -> [u64; 8] {
    // The data words past the count are not the caller's arguments. A
    // copy of a fixed size compiles to moves; one of `info.words` words
    // would call `memcpy`, whose string moves cost more than the words.
    core::array::from_fn(|i| if i < info.words { words[i] } else { 0 })
}

/// Calls the method of radix-capability(2) that `info`'s label (a reserved
/// one) names, on the capability in `slot`, whatever its kind.
pub fn call_capability(user: &UserRef, slot: u32, info: Info, words: &[u64; 8]) -> Result<Answer> {
    let args = arguments(info, words);
    capability(user, SlotRef::new(user.cspace, slot), info.label, &args)
}

/// Calls the method `info`'s label names on `found`, what the caller has
/// just found in `slot`, with the object [`takes_object`] wants. Messages
/// to an endpoint do not come here (`syscall`), nor do the methods of
/// radix-capability(2) ([`call_capability`]).
///
/// Each kind's interface is a function kept out of line, so that this
/// frame, under every method and the deep ones like a mount's, holds only
/// what the dispatch needs: inlined, the largest of them set its size.
pub fn call(
    me: &ThreadRef,
    user: &UserRef,
    slot: u32,
    found: &Found,
    info: Info,
    words: &[u64; 8],
) -> Result<Answer> {
    let args = arguments(info, words);
    let at = SlotRef::new(user.cspace, slot);
    let cap = &found.cap;
    let kind = cap.kind();
    match (kind, info.label) {
        (ObjectKind::Memory, memory::RETYPE) => {
            let a = memory::RetypeArgs::decode(&args)?;
            let kind = match a.kind {
                AbiKind::Memory => ObjectKind::Memory,
                AbiKind::Frame => ObjectKind::Frame,
                _ => return Err(Kernel::InvalidArgument.status(0)),
            };
            retype(at, kind, a.order, SlotRef::new(user.cspace, a.to), a.count)?;
            answer(info.label, 0, [0; 8])
        }
        (ObjectKind::Memory, memory::INFO) => {
            memory::InfoArgs::decode(&args)?;
            let found = caps::store().and_then(|store| {
                let cap = store.lookup(at, ObjectKind::Memory, Rights::READ)?;
                let object = cap.id().and_then(|id| store.object(id)).ok_or(CapError::Empty)?;
                let extent = object.extent.ok_or(CapError::Empty)?;
                Ok((extent.pages, object.watermark))
            });
            let (pages, used) = found.map_err(cap_error)?;
            let results = memory::InfoResults { pages, used };
            answer(info.label, memory::InfoResults::WORDS, results.encode())
        }
        (ObjectKind::Frame, memory::frame::INFO) => {
            memory::frame::InfoArgs::decode(&args)?;
            let (_, frame) = objects::frame(user.cspace, slot, Rights::NONE)?;
            let results = memory::frame::InfoResults { pages: frame.pages() };
            answer(info.label, memory::frame::InfoResults::WORDS, results.encode())
        }
        (ObjectKind::AddressSpace, address_space::QUERY) => {
            let a = address_space::QueryArgs::decode(&args)?;
            if a.address >= address_space::USER_TOP {
                return Err(Kernel::InvalidArgument.status(0));
            }
            let (_, space) = objects::space(user.cspace, slot, Rights::READ)?;
            let (mapped, rights) = space.query(a.address);
            let results = address_space::QueryResults { mapped, rights };
            answer(info.label, address_space::QueryResults::WORDS, results.encode())
        }
        (ObjectKind::AddressSpace, _) => address_space_method(user, slot, info.label, &args),
        (ObjectKind::Thread, _) => thread_method(me, user, slot, info.label, &args),
        (ObjectKind::Process, radix_abi::process::POLL) => super::process::poll(user, found, &args),
        (ObjectKind::Process, _) => super::process::method(user, slot, found, info.label, &args),
        (ObjectKind::ResourceDomain, _) => super::domain::method(user, slot, info.label, &args),
        (ObjectKind::Power, _) => super::power::method(user, cap, info.label, &args),
        (ObjectKind::Names, _) => super::names::method(user, cap, info.label, &args),
        (ObjectKind::Network, _) => super::network::method(user, slot, cap, info.label, &args),
        (ObjectKind::Platform, _) => super::platform::method(user, cap, info.label, &args),
        (ObjectKind::Clock, _) => super::clock::method(user, cap, info.label, &args),
        (ObjectKind::Firewall, _) => super::firewall::method(user, cap, info.label, &args),
        (ObjectKind::KernelSettings, _) => super::settings::method(user, cap, info.label, &args),
        (ObjectKind::Device, _) => super::device::method(user, found, info.label, &args),
        (ObjectKind::EventQueue, _) => super::queue::method(user, found, info.label, &args),
        (ObjectKind::LinuxCall, _) => super::linux::forward::method(user, slot, info.label, &args),
        (ObjectKind::Jit, _) => super::jit::method(user, cap, info.label, &args),
        (ObjectKind::NumberSpace, _) => super::numbers::method(user, slot, info.label, &args),
        (ObjectKind::UserMap, _) => super::users::method(user, cap, info.label, &args),
        (ObjectKind::HostName, _) => super::host::method(user, slot, info.label, &args),
        (ObjectKind::NetworkSpace, _) => {
            super::network_space::method(user, slot, info.label, &args)
        }
        (ObjectKind::Directory, _) => {
            super::files::directory_method(user, found, info.label, &args)
        }
        (ObjectKind::File, _) => super::files::file_method(user, found, info.label, &args),
        (ObjectKind::Random, random::READ) => {
            let a = random::ReadArgs::decode(&args)?;
            cap.check(ObjectKind::Random, Rights::READ).map_err(cap_error)?;
            read_random(a.buffer.address, a.buffer.len)?;
            answer(info.label, 0, [0; 8])
        }
        (ObjectKind::Random, random::WORDS) => {
            random::WordsArgs::decode(&args)?;
            cap.check(ObjectKind::Random, Rights::READ).map_err(cap_error)?;
            answer(info.label, random::WordsResults::WORDS, super::random::words())
        }
        (ObjectKind::Ring, ring::INFO) => {
            ring::InfoArgs::decode(&args)?;
            let (_, object) = objects::ring(user.cspace, slot, Rights::NONE)?;
            let (entries, completions) = super::ring::info(&object);
            let results = ring::InfoResults { entries, completions };
            answer(info.label, ring::InfoResults::WORDS, results.encode())
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// The methods every capability answers, called by `user`'s thread.
fn capability(user: &UserRef, at: SlotRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let space = at.space;
    match label {
        abi_cap::INFO => {
            abi_cap::InfoArgs::decode(args)?;
            let cap = objects::capability(space, at.slot)?;
            let kind = AbiKind::from_raw(cap.kind() as u8).ok_or(error(Kernel::WrongKind))?;
            let results = abi_cap::InfoResults {
                kind,
                rights: AbiRights(u64::from(cap.rights().bits())),
                badge: cap.badge(),
                version: version(cap.kind()),
            };
            answer(label, abi_cap::InfoResults::WORDS, results.encode())
        }
        abi_cap::DERIVE => {
            let a = abi_cap::DeriveArgs::decode(args)?;
            let how = Derivation {
                rights: cap_rights(a.rights),
                badge: (a.badge != 0).then_some(a.badge),
                range: None,
            };
            let to = SlotRef::new(space, a.to);
            caps::derive(at, to, how).map_err(cap_error)?;
            answer(label, 0, [0; 8])
        }
        abi_cap::MOVE_TO => {
            let a = abi_cap::MoveToArgs::decode(args)?;
            caps::move_cap(at, SlotRef::new(space, a.to)).map_err(cap_error)?;
            answer(label, 0, [0; 8])
        }
        abi_cap::DELETE => {
            abi_cap::DeleteArgs::decode(args)?;
            // As POSIX has it, a process's record locks on a file go when
            // it closes any descriptor of the file.
            let process = &user.process;
            let file = match process.has_record_locks().then(|| caps::get(at)) {
                Some(Ok(cap)) => match objects::object_of(&cap) {
                    Ok(Object::File(file) | Object::Directory(file)) => Some(file),
                    _ => None,
                },
                _ => None,
            };
            caps::delete_by(user, at).map_err(cap_error)?;
            if let Some(file) = file {
                crate::fs::locks::process_gone(process.number(), Some(&file.at.node));
            }
            answer(label, 0, [0; 8])
        }
        abi_cap::REVOKE => {
            abi_cap::RevokeArgs::decode(args)?;
            // It may empty other processes' slots, which a call there may
            // borrow from without counting a reference: it waits for those
            // to be counted first (ADR 0414).
            objects::revoking(|| caps::revoke(at)).map_err(cap_error)?;
            answer(label, 0, [0; 8])
        }
        abi_cap::FLAGS => {
            let a = abi_cap::FlagsArgs::decode(args)?;
            let bits = u8::try_from(a.flags.0).map_err(|_| Kernel::InvalidArgument.status(1))?;
            let old =
                caps::store()
                    .and_then(|store| {
                        if a.set { store.set_slot_flags(at, bits) } else { store.slot_flags(at) }
                    })
                    .map_err(cap_error)?;
            let results = abi_cap::FlagsResults { flags: abi_cap::SlotFlags(u32::from(old)) };
            answer(label, abi_cap::FlagsResults::WORDS, results.encode())
        }
        abi_cap::SEAL | abi_cap::UNSEAL => {
            let (key, to) = if label == abi_cap::SEAL {
                let a = abi_cap::SealArgs::decode(args)?;
                (a.key, a.to)
            } else {
                let a = abi_cap::UnsealArgs::decode(args)?;
                (a.key, a.to)
            };
            let (key, to) = (SlotRef::new(space, key), SlotRef::new(space, to));
            caps::store()
                .and_then(|store| {
                    if label == abi_cap::SEAL {
                        store.seal(at, key, to)
                    } else {
                        store.unseal(at, key, to)
                    }
                })
                .map_err(cap_error)?;
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// `memory.retype`: makes memory or frame objects. Each frame is recorded
/// before its capability is placed, so no capability to one is used
/// before its object exists; frames are zeroed once the store's locks
/// have gone.
pub fn retype(
    memory: SlotRef,
    kind: ObjectKind,
    order: u32,
    to: SlotRef,
    count: u32,
) -> Result<()> {
    if !matches!(kind, ObjectKind::Memory | ObjectKind::Frame) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    if order > 20 {
        return Err(Kernel::InvalidArgument.status(1));
    }
    // Checked before room is made for `count` frames, which would
    // otherwise ask the heap for room for any number a program wrote.
    if count == 0 || count > radix_cap::MAX_RETYPE {
        return Err(Kernel::InvalidArgument.status(3));
    }
    // Room to remember the new frames, to zero them once the store's locks
    // have gone.
    let mut frames = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    if kind == ObjectKind::Frame {
        frames.try_reserve_exact(count as usize).map_err(|_| error(Kernel::NoMemory))?;
    }
    // The store hears of each new object before its capability is placed;
    // a frame's is recorded then.
    let mut record = |_, extent: radix_cap::Extent, kept: &mut Option<objects::Recorded>| {
        if kind == ObjectKind::Frame {
            let frame = frame_made(kept, extent.base, extent.pages)?;
            // Room was reserved above.
            let _ = frames.push_within_capacity(frame);
        }
        Ok(())
    };
    let retyped = caps::with_tree(&[memory.space, to.space], |tree| {
        tree.retype(memory, kind, order, to, count, &mut record)
    })
    .and_then(|retyped| retyped);
    // All or nothing: on a failure the store unmade every object, and
    // dropped the frames recorded before it; the last references to them
    // go here, once the store's locks have gone.
    retyped.map_err(cap_error)?;
    // Zeroed outside the store's locks, before the call returns. A frame
    // deleted meanwhile stops being zeroed, and is not mapped any more.
    for frame in &frames {
        frame.zero();
    }
    Ok(())
}

/// `random.read`: fills a buffer of the caller's with random bytes.
fn read_random(address: u64, len: u64) -> Result<()> {
    if len > random::READ_MAX {
        return Err(Kernel::InvalidArgument.status(0));
    }
    if !radix_ipc::range::user_bytes(address, len) {
        return Err(error(Kernel::BadAddress));
    }
    let mut chunk = [0u8; 256];
    let mut done = 0;
    while done < len {
        let n = (len - done).min(chunk.len() as u64) as usize;
        super::random::fill(&mut chunk[..n]);
        let copied =
            <crate::Arch as radix_hal::UserMode>::copy_to_user(address + done, &chunk[..n]);
        chunk.fill(0);
        if !copied {
            return Err(error(Kernel::BadAddress));
        }
        done += n as u64;
    }
    Ok(())
}

/// The access anonymous memory's `rights` ask for (Phase 8): any of read,
/// write and execute, write implying read as on x86-64, write and execute
/// together only where `jit` says the caller may have them (memory.jit,
/// ADR 0624); none keeps the memory out of reach. A process that confined
/// itself without `keep_code` gets nothing executable (ADR 1400).
fn anonymous_access(
    user: &UserRef,
    rights: AbiRights,
    jit: bool,
) -> Result<Option<radix_hal::UserAccess>> {
    use radix_hal::UserAccess;
    let known = AbiRights::READ.0 | AbiRights::WRITE.0 | AbiRights::EXECUTE.0;
    if rights.bits() & !known != 0 {
        return Err(Kernel::InvalidArgument.status(2));
    }
    let (write, execute) = (rights.contains(AbiRights::WRITE), rights.contains(AbiRights::EXECUTE));
    if execute {
        user.process.check_makes_code()?;
    }
    Ok(match (rights.contains(AbiRights::READ), write, execute) {
        (_, true, true) if jit => Some(UserAccess::ReadWriteExecute),
        (_, true, true) => return Err(Kernel::InvalidArgument.status(2)),
        (_, true, false) => Some(UserAccess::ReadWrite),
        (_, false, true) => Some(UserAccess::ReadExecute),
        (true, false, false) => Some(UserAccess::Read),
        (false, false, false) => None,
    })
}

/// Whether `user`'s process may make memory of `space` writable and
/// executable: the process whose space it is has memory.jit (ADR 0624).
/// That is the caller itself, or a process it holds the space of with the
/// control right, as a container's keeper maps a restored JIT's memory
/// before it runs (ADR 0955): such a process could have mapped it so
/// itself.
fn may_jit(user: &UserRef, space: &SpaceRef) -> bool {
    if user.process.space().is_some_and(|own| Arc::ptr_eq(&own, space)) {
        return user.process.jit();
    }
    space.owner().is_some_and(|owner| owner.jit())
}

/// Whether `rights` ask for memory both writable and executable, the only
/// request whose answer [`may_jit`] decides.
fn asks_jit(rights: AbiRights) -> bool {
    rights.contains(AbiRights::WRITE) && rights.contains(AbiRights::EXECUTE)
}

/// Notes on `user`'s process that `rights` asked for writable and
/// executable memory without memory.jit, which is refused.
fn note_refused_jit(user: &UserRef, rights: AbiRights) {
    if asks_jit(rights) && !user.process.jit() {
        user.process.refuse_jit();
    }
}

/// Where `map_anonymous` and `map_file` put what they map.
fn placement(address: u64, flags: address_space::MapFlags) -> Placement {
    if flags.contains(address_space::MapFlags::FIXED_NO_REPLACE) {
        Placement::FixedNoReplace(address)
    } else if flags.contains(address_space::MapFlags::FIXED) {
        Placement::Fixed(address)
    } else {
        Placement::Hint(address)
    }
}

/// The pages `size` bytes take.
fn pages_of(size: u64) -> Result<u64> {
    let pages = size.div_ceil(address_space::PAGE_SIZE);
    if pages == 0 || pages > address_space::USER_TOP / address_space::PAGE_SIZE {
        return Err(Kernel::InvalidArgument.status(1));
    }
    Ok(pages)
}

/// The address space interface's methods since Phase 8 (`query` is
/// answered in [`call`]): anonymous memory and futexes. Kept out of
/// line, as [`call`] says.
#[inline(never)]
fn address_space_method(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    if matches!(label, address_space::FUTEX_WAIT | address_space::FUTEX_WAKE) {
        return futex_method(user, slot, label, args);
    }
    let (_, space) = objects::space(user.cspace, slot, Rights::CONTROL)?;
    let aligned = |address: u64| address.is_multiple_of(address_space::PAGE_SIZE);
    match label {
        address_space::MAP_ANONYMOUS => {
            let a = address_space::MapAnonymousArgs::decode(args)?;
            // Shared memory is never writable and executable.
            let jit = asks_jit(a.rights)
                && !a.flags.contains(address_space::MapFlags::SHARED)
                && may_jit(user, &space);
            note_refused_jit(user, a.rights);
            let access = anonymous_access(user, a.rights, jit)?;
            let placement = placement(a.address, a.flags);
            if !matches!(placement, Placement::Hint(_)) && !aligned(a.address) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            let shared = if a.flags.contains(address_space::MapFlags::SHARED) {
                Some(SharedPages::new(&space)?)
            } else {
                None
            };
            let anon = Anon { access, shared, ..Anon::default() };
            let address = space.map_anonymous(pages_of(a.size)?, anon, placement)?;
            let results = address_space::MapAnonymousResults { address };
            answer(label, address_space::MapAnonymousResults::WORDS, results.encode())
        }
        address_space::PROTECT => {
            let a = address_space::ProtectArgs::decode(args)?;
            if !aligned(a.address) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            // The space refuses it for anything but private anonymous
            // memory.
            note_refused_jit(user, a.rights);
            let access =
                anonymous_access(user, a.rights, asks_jit(a.rights) && may_jit(user, &space))?;
            space.protect(a.address, pages_of(a.size)?, access)?;
            answer(label, 0, [0; 8])
        }
        address_space::DISCARD => {
            let a = address_space::DiscardArgs::decode(args)?;
            if !aligned(a.address) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            space.discard(a.address, pages_of(a.size)?)?;
            answer(label, 0, [0; 8])
        }
        address_space::FORGET => {
            let a = address_space::ForgetArgs::decode(args)?;
            if !aligned(a.address) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            space.forget(a.address, pages_of(a.size)?)?;
            answer(label, 0, [0; 8])
        }
        address_space::MAP_FILE => {
            let a = address_space::MapFileArgs::decode(args)?;
            // A file's pages are never writable and executable.
            let access = anonymous_access(user, a.rights, false)?;
            let shared = a.flags.contains(address_space::MapFlags::SHARED);
            let placement = placement(a.address, a.flags);
            if !a.offset.is_multiple_of(address_space::PAGE_SIZE)
                || (!matches!(placement, Placement::Hint(_)) && !aligned(a.address))
            {
                return Err(Kernel::InvalidArgument.status(5));
            }
            let (file_cap, file) = objects::file(user.cspace, a.file, Rights::READ)?;
            let writes = access == Some(radix_hal::UserAccess::ReadWrite);
            if shared && let Some(pages) = crate::fs::shm::pages_of(&file.at.node) {
                // A memory file's pages are shared ones: the mapping is
                // the file (ADR 0490), writable if the file is open for
                // writing.
                let writable = file_cap.rights().contains(Rights::WRITE);
                if writes && !writable {
                    return Err(error(Kernel::MissingRights));
                }
                let anon =
                    Anon { access, shared: Some(pages), read_only: !writable, ..Anon::default() };
                let offset = a.offset / address_space::PAGE_SIZE;
                let address = space.map_anonymous_at(pages_of(a.size)?, anon, placement, offset)?;
                let results = address_space::MapFileResults { address };
                return answer(label, address_space::MapFileResults::WORDS, results.encode());
            }
            let stat = file.at.node.stat();
            match stat.kind {
                radix_vfs::Kind::File => {}
                radix_vfs::Kind::Directory => {
                    return Err(radix_abi::errors::File::IsDirectory.status(0));
                }
                _ => return Err(Kernel::InvalidArgument.status(4)),
            }
            if shared {
                // The mapping shows the pages of the file's cache
                // (ADR 1420), and may be made writable if the file is open
                // for writing.
                let may_write = file_cap.rights().contains(Rights::WRITE);
                if writes && !may_write {
                    return Err(error(Kernel::MissingRights));
                }
                if let Some(shown) = SharedFile::of(&file, may_write)? {
                    let first = a.offset / address_space::PAGE_SIZE;
                    let pages = pages_of(a.size)?;
                    let address = space.map_shared_file(shown, first, pages, access, placement)?;
                    let results = address_space::MapFileResults { address };
                    return answer(label, address_space::MapFileResults::WORDS, results.encode());
                }
                if writes {
                    // Its filesystem keeps its data elsewhere (FUSE's, in a
                    // program): a store would not reach the file.
                    return Err(radix_abi::errors::File::NoDevice.status(3));
                }
            }
            // The mapping keeps the file's path, for crash records of a
            // mapping that runs (ADR 0530) and for `/processes/<n>/maps`;
            // with no memory for it, it has no name.
            let name = alloc::sync::Arc::try_new_in(file.opened, HEAP.with(Flags::MAY_SLEEP)).ok();
            let source = FileSource {
                node: file.at.node.clone(),
                base: a.offset,
                size: stat.size.saturating_sub(a.offset),
                name,
                // The pages of a file that cannot change are shared by
                // every space that maps them where they may not be
                // written, as a program's are (ADR 0563).
                kept: ProgramPages::of(&file.at.node),
            };
            // A read-only shared mapping of a file without such a cache is
            // a private one that stays read-only.
            let anon = Anon { access, file: Some(source), read_only: shared, ..Anon::default() };
            let address = space.map_anonymous(pages_of(a.size)?, anon, placement)?;
            let results = address_space::MapFileResults { address };
            answer(label, address_space::MapFileResults::WORDS, results.encode())
        }
        address_space::DETACH => {
            let a = address_space::DetachArgs::decode(args)?;
            if !aligned(a.address) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            let segment = space.detach(a.address)?;
            segment.detached(user.process.number());
            answer(label, 0, [0; 8])
        }
        address_space::FUTEX_WAIT_SET => {
            let a = address_space::FutexWaitSetArgs::decode(args)?;
            callers(&space, user)?;
            let deadline = futex::deadline(a.timeout_ns, a.flags, user)?;
            futex::wait(&space, a.address, a.expected, a.bits, deadline, user).inspect_err(
                |&status| {
                    if let Some(deadline) = deadline.filter(|_| futex::is_relative(a.flags)) {
                        signal::keep_deadline(user, a.timeout_ns, deadline, status);
                    }
                },
            )?;
            answer(label, 0, [0; 8])
        }
        address_space::FUTEX_WAKE_SET => {
            let a = address_space::FutexWakeSetArgs::decode(args)?;
            let woken = futex::wake(&space, a.address, a.count, a.bits)?;
            let results = address_space::FutexWakeSetResults { woken };
            answer(label, address_space::FutexWakeSetResults::WORDS, results.encode())
        }
        address_space::FUTEX_REQUEUE => {
            let a = address_space::FutexRequeueArgs::decode(args)?;
            if a.compare {
                callers(&space, user)?;
            }
            let expected = a.compare.then_some(a.expected);
            let (woken, moved) =
                futex::requeue(&space, a.address, a.count, a.to, a.moved, expected)?;
            let results = address_space::FutexRequeueResults { woken, moved };
            answer(label, address_space::FutexRequeueResults::WORDS, results.encode())
        }
        address_space::FUTEX_WAKE_OP => {
            let a = address_space::FutexWakeOpArgs::decode(args)?;
            callers(&space, user)?;
            let operation = radix_linux::futex::WakeOp::decode(a.operation)
                .ok_or(Kernel::NotSupported.status(0))?;
            let woken = futex::wake_op(&space, a.address, a.count, a.to, a.count_to, operation)?;
            let results = address_space::FutexWakeOpResults { woken };
            answer(label, address_space::FutexWakeOpResults::WORDS, results.encode())
        }
        address_space::REMAP => {
            let a = address_space::RemapArgs::decode(args)?;
            if !aligned(a.address) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            let most = address_space::USER_TOP / address_space::PAGE_SIZE;
            let pages = a.size.div_ceil(address_space::PAGE_SIZE);
            if pages > most {
                return Err(Kernel::InvalidArgument.status(1));
            }
            let new_pages = a.new_size.div_ceil(address_space::PAGE_SIZE);
            if new_pages == 0 || new_pages > most {
                return Err(Kernel::InvalidArgument.status(2));
            }
            let fixed = a.flags.contains(address_space::RemapFlags::FIXED);
            let how = Remap {
                may_move: a.flags.contains(address_space::RemapFlags::MAY_MOVE),
                to: fixed.then_some(a.to),
                keep_old: a.flags.contains(address_space::RemapFlags::KEEP_OLD),
                hint: if fixed { 0 } else { a.to },
            };
            let address = space.remap(a.address, pages, new_pages, how)?;
            let results = address_space::RemapResults { address };
            answer(label, address_space::RemapResults::WORDS, results.encode())
        }
        _ => checkpoint_method(user, &space, label, args),
    }
}

/// The address space interface's methods for a checkpoint and a restore
/// (ADR 0955, since version 6), kept out of line, as [`call`] says.
#[inline(never)]
fn checkpoint_method(
    user: &UserRef,
    space: &SpaceRef,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let aligned = |address: u64| address.is_multiple_of(address_space::PAGE_SIZE);
    match label {
        address_space::REGIONS => {
            let a = address_space::RegionsArgs::decode(args)?;
            space.check_frozen(user.space())?;
            let mut records = kernel_buffer(a.records.len, checkpoint::RECORDS_MAX)?;
            let (next, count, used) = space.region_records(a.from, &mut records)?;
            copy_out(a.records.address, &records[..used])?;
            let results = address_space::RegionsResults { next, count };
            answer(label, address_space::RegionsResults::WORDS, results.encode())
        }
        address_space::SAVE_PAGES => {
            let a = address_space::SavePagesArgs::decode(args)?;
            if !aligned(a.address) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            space.check_frozen(user.space())?;
            let (_, file) = objects::file(user.cspace, a.file, Rights::WRITE)?;
            if file.is_special() || file.at.node.stat().kind != radix_vfs::Kind::File {
                return Err(error(Kernel::WrongKind));
            }
            file.at.writable().map_err(crate::fs::status)?;
            super::files::changes_contents(&file)?;
            // Whole runs only.
            let most = checkpoint::RECORDS_MAX / PageRun::SIZE * PageRun::SIZE;
            let mut runs = kernel_buffer(a.runs.len, most)?;
            let written_only = a.flags.contains(address_space::SaveFlags::WRITTEN_ONLY);
            let saved = space.save_pages(
                a.address,
                pages_of(a.size)?,
                (&file.at.node, a.offset),
                &mut runs,
                written_only,
                space.process_number(),
            )?;
            copy_out(a.runs.address, &runs[..saved.runs_len])?;
            let count = (saved.runs_len / PageRun::SIZE) as u32;
            let results =
                address_space::SavePagesResults { pages: saved.pages, count, next: saved.next };
            answer(label, address_space::SavePagesResults::WORDS, results.encode())
        }
        address_space::LOAD_PAGES => {
            let a = address_space::LoadPagesArgs::decode(args)?;
            if !aligned(a.address) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            let (_, file) = objects::file(user.cspace, a.file, Rights::READ)?;
            if file.is_special() || file.at.node.stat().kind != radix_vfs::Kind::File {
                return Err(error(Kernel::WrongKind));
            }
            if a.pages == 0 {
                return Err(Kernel::InvalidArgument.status(3));
            }
            space.load_pages(a.address, &file.at.node, a.offset, a.pages)?;
            answer(label, 0, [0; 8])
        }
        address_space::SHARE_PAGES => {
            let a = address_space::SharePagesArgs::decode(args)?;
            if !aligned(a.from_address) || !aligned(a.at) || a.pages == 0 {
                return Err(Kernel::InvalidArgument.status(1));
            }
            let (_, from) = objects::space(user.cspace, a.from, Rights::CONTROL)?;
            space.share_pages(&from, a.from_address, a.at, a.pages)?;
            answer(label, 0, [0; 8])
        }
        address_space::MAP_SHARED_LIKE => {
            let a = address_space::MapSharedLikeArgs::decode(args)?;
            if !aligned(a.from_address) {
                return Err(Kernel::InvalidArgument.status(1));
            }
            let (_, from) = objects::space(user.cspace, a.from, Rights::CONTROL)?;
            // Shared memory is never writable and executable.
            let access = anonymous_access(user, a.rights, false)?;
            space.map_shared_like(&from, a.from_address, a.at, pages_of(a.size)?, access)?;
            answer(label, 0, [0; 8])
        }
        address_space::MAP_VDSO => {
            let a = address_space::MapVdsoArgs::decode(args)?;
            if !aligned(a.at) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            if a.build_id.len > super::vdso::BUILD_ID_MAX as u64 {
                return Err(Kernel::InvalidArgument.status(1));
            }
            let mut build_id = kernel_buffer(a.build_id.len, super::vdso::BUILD_ID_MAX)?;
            if !radix_ipc::range::user_bytes(a.build_id.address, a.build_id.len)
                || !Arch::copy_from_user(&mut build_id, a.build_id.address)
            {
                return Err(error(Kernel::BadAddress));
            }
            let same_build = super::vdso::map_at(space, a.at, &build_id, a.entries)?;
            let results = address_space::MapVdsoResults { same_build };
            answer(label, address_space::MapVdsoResults::WORDS, results.encode())
        }
        address_space::SYNC => {
            let a = address_space::SyncArgs::decode(args)?;
            if !aligned(a.address) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            let wait = a.flags.contains(address_space::SyncFlags::WAIT);
            space.sync(a.address, pages_of(a.size)?, wait)?;
            answer(label, 0, [0; 8])
        }
        address_space::TRACK_WRITES => {
            let a = address_space::TrackWritesArgs::decode(args)?;
            if a.on {
                space.check_frozen(user.space())?;
            }
            space.track_writes(a.on);
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// A buffer of zeros in kernel memory for `len` bytes of the caller's,
/// at most `most` of them.
fn kernel_buffer(len: u64, most: usize) -> Result<Vec<u8, radix_mm::Kmalloc>> {
    let len = usize::try_from(len).unwrap_or(usize::MAX).min(most);
    let mut buffer = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    buffer.try_reserve_exact(len).map_err(|_| error(Kernel::NoMemory))?;
    while buffer.len() < len {
        // Room was reserved above.
        let _ = buffer.push_within_capacity(0);
    }
    Ok(buffer)
}

/// Copies `bytes` to the caller's memory at `address`.
fn copy_out(address: u64, bytes: &[u8]) -> Result<()> {
    if radix_ipc::range::user_bytes(address, bytes.len() as u64)
        && Arch::copy_to_user(address, bytes)
    {
        Ok(())
    } else {
        Err(error(Kernel::BadAddress))
    }
}

/// Fails with invalid_argument unless `space` is the running thread's,
/// `user`'s: a futex call that reads or writes a word does it where the
/// caller runs.
fn callers(space: &SpaceObject, user: &UserRef) -> Result<()> {
    if core::ptr::eq(space, user.space()) { Ok(()) } else { Err(Kernel::InvalidArgument.status(0)) }
}

/// The futex methods of an address space, which a C library's locks call
/// on the caller's own space: found without counting a reference to it
/// when they are ([`objects::own_space`]). They wait and wake with every
/// bit (ADR 0617).
fn futex_method(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let other = objects::own_space(user.cspace, slot, Rights::CONTROL, user.space())?;
    let space = other.as_deref().unwrap_or(user.space());
    if label == address_space::FUTEX_WAIT {
        let a = address_space::FutexWaitArgs::decode(args)?;
        callers(space, user)?;
        let deadline = (a.timeout_ns != 0).then(|| signal::relative_deadline(user, a.timeout_ns));
        futex::wait(space, a.address, a.expected, address_space::FUTEX_ALL, deadline, user)
            .inspect_err(|&status| {
                if let Some(deadline) = deadline {
                    signal::keep_deadline(user, a.timeout_ns, deadline, status);
                }
            })?;
        answer(label, 0, [0; 8])
    } else {
        let a = address_space::FutexWakeArgs::decode(args)?;
        let woken = futex::wake(space, a.address, a.count, address_space::FUTEX_ALL)?;
        let results = address_space::FutexWakeResults { woken };
        answer(label, address_space::FutexWakeResults::WORDS, results.encode())
    }
}

/// The thread interface, kept out of line, as [`call`] says.
#[inline(never)]
fn thread_method(
    me: &ThreadRef,
    user: &UserRef,
    slot: u32,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let needs = if label == thread::INFO { Rights::READ } else { Rights::CONTROL };
    let (_, target) = objects::thread(user.cspace, slot, needs)?;
    let mine = ThreadRef::ptr_eq(&target, me);
    match label {
        thread::EXIT => {
            let a = thread::ExitArgs::decode(args)?;
            if !mine {
                // It ends at its next return to user mode.
                target.request_stop();
                crate::sched::interrupt(&target);
                return answer(label, 0, [0; 8]);
            }
            if a.code != 0 {
                info!("User: thread {} ({}) exited with code {:#x}", me.id(), me.name(), a.code);
            }
            Ok(Answer::Exit(a.code))
        }
        thread::SET_TLS => {
            let a = thread::SetTlsArgs::decode(args)?;
            if a.base >= address_space::USER_TOP {
                return Err(Kernel::InvalidArgument.status(0));
            }
            target.set_thread_pointer(a.base);
            answer(label, 0, [0; 8])
        }
        thread::SET_RECEIVE_WINDOW => {
            let a = thread::SetReceiveWindowArgs::decode(args)?;
            if a.count > 4096 || a.first.checked_add(a.count).is_none() {
                return Err(Kernel::InvalidArgument.status(1));
            }
            let window = target.user().ok_or(error(Kernel::WrongKind))?;
            let word = (u64::from(a.first) << 32) | u64::from(a.count);
            window.window.store(word, core::sync::atomic::Ordering::Relaxed);
            answer(label, 0, [0; 8])
        }
        thread::INFO => {
            thread::InfoArgs::decode(args)?;
            let results = thread::InfoResults { id: target.id(), cpu: target.cpu() as u32 };
            answer(label, thread::InfoResults::WORDS, results.encode())
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}
