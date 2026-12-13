// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! System V shared memory and semaphores (ADR 0634): `shmget`, `shmat`,
//! `shmdt`, `shmctl`, `semget`, `semop`, `semtimedop` and `semctl`.
//!
//! They are answered by the native core of radix-directory(2)'s `ipc_*`
//! and `semaphore_*` methods (`crate::fs::shm::ipc`, ADR 0490), on the
//! memory filesystem that `/dev/shm` of the process's root leads to: under
//! `linux run` and in a container, the view's own, so that each has its
//! own keys, as an IPC namespace does. A root with no `/dev/shm`, that of a
//! Linux program run by its name, has the machine's `/devices/shm`, where
//! Dukovo's C library finds the objects too. A root with neither has no
//! System V IPC, and the calls answer ENOSYS, as a kernel built without
//! it. The objects' permissions are checked as the native methods check
//! them, against the name the root's capability acts for.
//!
//! Linux's records are translated ([`radix_linux::ipc`]): the owners an
//! object shows are the inside ids the process's user map gives them, and
//! its processes the numbers of the process's number space. Message
//! queues are not here: they have no native core.

use alloc::vec::Vec;

use radix_abi::Status;
use radix_abi::address_space;
use radix_abi::errors::Kernel;
use radix_abi::startup::{SLOT_ROOT, SLOT_SPACE};
use radix_cap::Rights;
use radix_hal::UserAccess;
use radix_linux::errno::{E2BIG, EACCES, EINTR, EINVAL, ENOMEM, ENOSYS, EPERM};
use radix_linux::ipc::{self as linux, Perm, Status as LinuxStatus};
use radix_mm::Kmalloc;
use radix_posix::ipc::{Caller, IPCMNI, Operation, SEMAEM, SEMMNI, SEMMSL, SEMOPM, SEMVMX};

use super::time::read_time;
use super::{Error, Result, copy_in, copy_out, fail, files, is, kmalloc, objects, results};
use crate::fs::shm::ipc::{Command, IpcRef, IpcStatus, Kind, SEMAPHORES_MAX};
use crate::sched::ThreadRef;
use crate::user::{UserRef, numbers};

/// Where the memory filesystem is, from the root: Linux's place, then
/// Dukovo's.
pub(super) const PATHS: [&[u8]; 2] = [b"dev/shm", b"devices/shm"];

/// The read and write rights, which a call that changes an object needs
/// on the root's capability.
const READ_WRITE: Rights = Rights::READ.union(Rights::WRITE);

/// Runs `f` on the System V objects of the memory filesystem [`PATHS`]
/// finds in `user`'s root, with who the call acts for, if the root's
/// capability has `needs`.
fn with<T>(
    user: &UserRef,
    needs: Rights,
    f: impl FnOnce(&IpcRef, &Caller) -> core::result::Result<T, Status>,
) -> Result<T> {
    // The place `unshare(CLONE_NEWIPC)` or `setns` gave the process, if it
    // has one, comes first.
    let own = user.process.ipc();
    let done = files::on_directory(user, SLOT_ROOT, |found| match &own {
        Some(ipc) => crate::user::files::ipc_given_to(found, needs, ipc, f),
        None => crate::user::files::ipc_given(found, needs, &PATHS, f),
    });
    match done {
        Err(Error::Native(status)) if is(status, Kernel::NotSupported) => fail(ENOSYS),
        done => done,
    }
}

/// The object number `id` a program gave, which Linux takes as an int:
/// EINVAL for a negative one.
fn id_of(id: u64) -> Result<u32> {
    u32::try_from(id as i32).map_err(|_| Error::Errno(EINVAL))
}

/// `shmget(key, size, flags)`.
pub fn shmget(user: &UserRef, key: u64, size: u64, flags: u64) -> Result<u64> {
    let get = linux::get(flags as u32);
    let needs = if get.create { READ_WRITE } else { Rights::READ };
    let pid = user.process.number();
    with(user, needs, |ipc, caller| {
        ipc.get_segment(caller, pid, key as i32, size, get.create, get.exclusive, get.mode)
    })
    .map(u64::from)
}

/// `semget(key, count, flags)`: EINVAL for a negative count.
pub fn semget(user: &UserRef, key: u64, count: u64, flags: u64) -> Result<u64> {
    let count = u64::try_from(count as i32).map_err(|_| Error::Errno(EINVAL))?;
    let get = linux::get(flags as u32);
    let needs = if get.create { READ_WRITE } else { Rights::READ };
    with(user, needs, |ipc, caller| {
        ipc.get_set(caller, key as i32, count, get.create, get.exclusive, get.mode)
    })
    .map(u64::from)
}

/// `shmat(id, address, flags)`: the address the segment is attached at,
/// in the process's address space (SLOT_SPACE), as radix-directory(2)'s
/// `ipc_attach` maps it. Shared memory is never writable and executable
/// at once: `SHM_EXEC` without `SHM_RDONLY` is EACCES, as `mmap` of such
/// memory is; and an address already mapped without `SHM_REMAP` is
/// EINVAL, as on Linux.
pub fn shmat(user: &UserRef, id: u64, address: u64, flags: u64) -> Result<u64> {
    let id = id_of(id)?;
    let attach = linux::attach(address, flags as u32).map_err(Error::Errno)?;
    let access = match (attach.read_only, attach.execute) {
        (true, false) => UserAccess::Read,
        (true, true) => UserAccess::ReadExecute,
        (false, false) => UserAccess::ReadWrite,
        (false, true) => return fail(EACCES),
    };
    let needs = if attach.read_only { Rights::READ } else { READ_WRITE };
    let (_, space) = objects::space(user.cspace, SLOT_SPACE, Rights::CONTROL)?;
    let pid = user.process.number();
    let attachment =
        with(user, needs, |ipc, caller| ipc.attach(caller, pid, id, !attach.read_only))?;
    match crate::user::files::map_segment(
        &space,
        attachment,
        access,
        attach.address,
        attach.replace,
    ) {
        Err(status) if is(status, Kernel::AlreadyMapped) => fail(EINVAL),
        mapped => Ok(mapped?),
    }
}

/// `shmdt(address)`: the address space's `detach` (radix-address-space(2)),
/// which finds the segment attached at `address`: EINVAL if none is.
pub fn shmdt(me: &ThreadRef, user: &UserRef, address: u64) -> Result<u64> {
    let args = address_space::DetachArgs { address };
    results(me, user, SLOT_SPACE, address_space::DETACH, args.encode()).map(|_| 0)
}

/// What `semop` and `semtimedop` do with `count` operations at
/// `operations`, waiting until `timeout` if one is given. A signal ends
/// the wait with EINTR, never a restart, a stop and a continue included,
/// as Linux's `do_semtimedop` ends it (signal(7)).
pub fn semtimedop(
    user: &UserRef,
    id: u64,
    operations: u64,
    count: u64,
    timeout: u64,
) -> Result<u64> {
    let id = id_of(id)?;
    if count == 0 {
        return fail(EINVAL);
    }
    if count > SEMOPM as u64 {
        return fail(E2BIG);
    }
    // A wait of 0 tries once: a deadline already past.
    let deadline = match timeout {
        0 => None,
        address => Some(crate::sched::now_ns().saturating_add(read_time(address)?.as_ns())),
    };
    let mut ops: Vec<Operation, Kmalloc> = Vec::new_in(kmalloc());
    ops.try_reserve_exact(count as usize).map_err(|_| Error::Errno(ENOMEM))?;
    let mut bytes = [0u8; Operation::SIZE];
    for index in 0..count {
        copy_in(operations.saturating_add(index * Operation::SIZE as u64), &mut bytes)?;
        // Room was reserved above.
        let _ = ops.push_within_capacity(Operation::from_bytes(bytes));
    }
    let alters = ops.iter().any(|op| op.op != 0);
    let needs = if alters { READ_WRITE } else { Rights::READ };
    let pid = user.process.number();
    let done = with(user, needs, |ipc, caller| {
        ipc.operate(caller, pid, id, &ops, deadline, || user.process.note_sem_undo())
    });
    match done {
        Err(Error::Native(status)) if is(status, Kernel::Interrupted) => fail(EINTR),
        done => done.map(|()| 0),
    }
}

/// The status of an object as `user`'s process sees it: its owners as
/// the inside ids its user map gives them, its processes by their
/// numbers in its number space.
fn seen(user: &UserRef, status: &IpcStatus, segment: bool) -> LinuxStatus {
    let credentials = user.process.credentials();
    let map = credentials.inside.as_ref().map(|inside| &inside.map.map);
    let user_id = |real| map.map_or(real, |map| map.user_inside(real));
    let group_id = |real| map.map_or(real, |map| map.group_inside(real));
    let pid = |machine| numbers::seen_by(&user.process, machine).unwrap_or(0) as i32;
    let removed = if segment && status.removed { linux::SHM_DEST } else { 0 };
    let locked = if status.locked { linux::SHM_LOCKED } else { 0 };
    let seconds = |ns: u64| (ns / 1_000_000_000) as i64;
    LinuxStatus {
        perm: Perm {
            key: status.perm.key,
            uid: user_id(status.perm.owner),
            gid: group_id(status.perm.group),
            cuid: user_id(status.perm.creator),
            cgid: group_id(status.perm.creator_group),
            mode: u32::from(status.perm.mode) | removed | locked,
            seq: (status.id / IPCMNI) as u16,
        },
        size: status.size,
        used: seconds(status.used),
        detached: seconds(status.detached),
        changed: seconds(status.changed),
        creator_pid: pid(status.creator_pid),
        last_pid: pid(status.last_pid),
        attached: status.attached,
    }
}

/// Writes the status of object `id` of `kind` to `buffer`, as
/// `struct shmid64_ds` or `struct semid64_ds`; `any` skips the read
/// permission (`SHM_STAT_ANY`, `SEM_STAT_ANY`).
fn put_status(user: &UserRef, kind: Kind, id: u32, any: bool, buffer: u64) -> Result<()> {
    let status =
        with(user, Rights::READ, |ipc, caller| ipc.status((!any).then_some(caller), kind, id))?;
    let seen = seen(user, &status, kind == Kind::Segment);
    match kind {
        Kind::Segment => {
            let mut out = [0u8; linux::SHMID_DS_SIZE];
            linux::put_shmid_ds(&seen, &mut out);
            copy_out(buffer, &out)
        }
        Kind::Semaphores => {
            let mut out = [0u8; linux::SEMID_DS_SIZE];
            linux::put_semid_ds(&seen, &mut out);
            copy_out(buffer, &out)
        }
    }
}

/// `IPC_SET` of object `id` of `kind`, from the record at `buffer`. In a
/// user map the ids are inside ones: one the map does not hold is EINVAL.
/// The core keeps an object's real owner and group, and every inside id is
/// in truth the map's maker, so no other inside id could be shown: a change
/// of owner or group is EPERM rather than taken and not shown, and the
/// mode changes.
fn set(user: &UserRef, kind: Kind, id: u32, buffer: u64) -> Result<()> {
    let mut perm = [0u8; linux::PERM_SIZE];
    copy_in(buffer, &mut perm)?;
    let (uid, gid, mode) = linux::set_of(&perm);
    let credentials = user.process.credentials();
    let (owner, group) = match credentials.inside.as_ref() {
        None => (uid, gid),
        Some(inside) => {
            let map = &inside.map.map;
            if !map.has_user(uid) || !map.has_group(gid) {
                return fail(EINVAL);
            }
            let status = with(user, Rights::READ, |ipc, _| ipc.status(None, kind, id))?;
            let shown = (map.user_inside(status.perm.owner), map.group_inside(status.perm.group));
            if (uid, gid) != shown {
                return fail(EPERM);
            }
            (status.perm.owner, status.perm.group)
        }
    };
    with(user, READ_WRITE, |ipc, caller| ipc.set_owner(caller, kind, id, owner, group, mode))
}

/// The highest place in use in `kind`'s table, which `IPC_INFO`,
/// `SHM_INFO` and `SEM_INFO` return, 0 for none, as Linux.
fn highest(user: &UserRef, kind: Kind) -> Result<u64> {
    let summary = with(user, Rights::READ, |ipc, _| Ok(ipc.summary(kind)))?;
    Ok(summary.highest.map_or(0, u64::from))
}

/// `shmctl(id, command, buffer)`.
pub fn shmctl(user: &UserRef, id: u64, command: u64, buffer: u64) -> Result<u64> {
    let command = linux::command(command);
    match command {
        linux::IPC_INFO => {
            let limits = with(user, Rights::READ, |ipc, _| Ok(ipc.limits()))?;
            let mut out = [0u8; linux::SHMINFO_SIZE];
            let limits = linux::ShmLimits {
                max: limits.segment_bytes,
                count: radix_posix::ipc::SHMMNI as u64,
                pages: limits.pages,
            };
            linux::put_shminfo(&limits, &mut out);
            copy_out(buffer, &out)?;
            highest(user, Kind::Segment)
        }
        linux::SHM_INFO => {
            let summary = with(user, Rights::READ, |ipc, _| Ok(ipc.summary(Kind::Segment)))?;
            let mut out = [0u8; linux::SHM_INFO_SIZE];
            linux::put_shm_info(summary.count, summary.units, &mut out);
            copy_out(buffer, &out)?;
            Ok(summary.highest.map_or(0, u64::from))
        }
        linux::SHM_STAT | linux::SHM_STAT_ANY => {
            let place = id_of(id)?;
            let found = with(user, Rights::READ, |ipc, _| Ok(ipc.id_at(Kind::Segment, place)))?;
            let id = found.ok_or(Error::Errno(EINVAL))?;
            put_status(user, Kind::Segment, id, command == linux::SHM_STAT_ANY, buffer)?;
            Ok(u64::from(id))
        }
        linux::IPC_STAT => {
            put_status(user, Kind::Segment, id_of(id)?, false, buffer)?;
            Ok(0)
        }
        linux::IPC_SET => set(user, Kind::Segment, id_of(id)?, buffer).map(|()| 0),
        linux::IPC_RMID => {
            let id = id_of(id)?;
            with(user, READ_WRITE, |ipc, caller| ipc.remove(caller, Kind::Segment, id))?;
            Ok(0)
        }
        // Segments are never swapped out: locking one changes what its
        // status shows alone.
        linux::SHM_LOCK | linux::SHM_UNLOCK => {
            let id = id_of(id)?;
            let locked = command == linux::SHM_LOCK;
            with(user, READ_WRITE, |ipc, caller| ipc.lock_segment(caller, id, locked))?;
            Ok(0)
        }
        _ => fail(EINVAL),
    }
}

/// `semctl(id, number, command, argument)`: `argument` is the value for
/// SETVAL, and the address of the record or the values otherwise.
pub fn semctl(user: &UserRef, id: u64, number: u64, command: u64, argument: u64) -> Result<u64> {
    let command = linux::command(command);
    let pid = user.process.number();
    let one = |command: Command, needs: Rights| -> Result<u64> {
        let id = id_of(id)?;
        let number = number as u32;
        with(user, needs, |ipc, caller| ipc.control(caller, pid, id, number, command))
    };
    match command {
        linux::IPC_INFO | linux::SEM_INFO => {
            let summary = with(user, Rights::READ, |ipc, _| Ok(ipc.summary(Kind::Semaphores)))?;
            let in_use = command == linux::SEM_INFO;
            let total = SEMAPHORES_MAX as u32;
            let info = linux::SemInfo {
                map: total,
                sets: SEMMNI as u32,
                total,
                undo_records: total,
                per_set: SEMMSL,
                operations: SEMOPM as u32,
                undo_entries: SEMOPM as u32,
                size: if in_use { summary.count } else { linux::SEMUSZ },
                value_max: SEMVMX as u32,
                adjust: if in_use { summary.units as u32 } else { SEMAEM as u32 },
            };
            let mut out = [0u8; linux::SEMINFO_SIZE];
            linux::put_seminfo(&info, &mut out);
            copy_out(argument, &out)?;
            Ok(summary.highest.map_or(0, u64::from))
        }
        linux::SEM_STAT | linux::SEM_STAT_ANY => {
            let place = id_of(id)?;
            let found = with(user, Rights::READ, |ipc, _| Ok(ipc.id_at(Kind::Semaphores, place)))?;
            let id = found.ok_or(Error::Errno(EINVAL))?;
            put_status(user, Kind::Semaphores, id, command == linux::SEM_STAT_ANY, argument)?;
            Ok(u64::from(id))
        }
        linux::IPC_STAT => {
            put_status(user, Kind::Semaphores, id_of(id)?, false, argument)?;
            Ok(0)
        }
        linux::IPC_SET => set(user, Kind::Semaphores, id_of(id)?, argument).map(|()| 0),
        linux::IPC_RMID => {
            let id = id_of(id)?;
            with(user, READ_WRITE, |ipc, caller| ipc.remove(caller, Kind::Semaphores, id))?;
            Ok(0)
        }
        linux::GETVAL => one(Command::Value, Rights::READ),
        linux::GETNCNT => one(Command::Waiting, Rights::READ),
        linux::GETZCNT => one(Command::ZeroWaiting, Rights::READ),
        linux::GETPID => {
            let machine = one(Command::Pid, Rights::READ)?;
            Ok(numbers::seen_by(&user.process, machine).unwrap_or(0))
        }
        linux::SETVAL => one(Command::SetValue(argument as u32), READ_WRITE),
        linux::GETALL => values(user, id_of(id)?, argument).map(|()| 0),
        linux::SETALL => set_values(user, id_of(id)?, argument).map(|()| 0),
        _ => fail(EINVAL),
    }
}

/// GETALL: the values of set `id` to the program's array at `address`.
fn values(user: &UserRef, id: u32, address: u64) -> Result<()> {
    let count = with(user, Rights::READ, |ipc, _| ipc.count(id))?;
    let mut values = zeroed::<u16>(count)?;
    let count = with(user, Rights::READ, |ipc, caller| ipc.values(caller, id, &mut values))?;
    for (index, value) in values.iter().take(count).enumerate() {
        copy_out(address.saturating_add(index as u64 * 2), &value.to_le_bytes())?;
    }
    Ok(())
}

/// `count` zeros, on the heap.
fn zeroed<T: Copy + Default>(count: usize) -> Result<Vec<T, Kmalloc>> {
    let mut values = Vec::new_in(kmalloc());
    values.try_reserve_exact(count).map_err(|_| Error::Errno(ENOMEM))?;
    while values.len() < count {
        // Room was reserved above.
        let _ = values.push_within_capacity(T::default());
    }
    Ok(values)
}

/// SETALL: the values of set `id` from the program's array at `address`,
/// one for each of its semaphores.
fn set_values(user: &UserRef, id: u32, address: u64) -> Result<()> {
    let count = with(user, Rights::READ, |ipc, _| ipc.count(id))?;
    let mut values = zeroed::<u16>(count)?;
    let mut pair = [0u8; 2];
    for (index, value) in values.iter_mut().enumerate() {
        copy_in(address.saturating_add(index as u64 * 2), &mut pair)?;
        *value = u16::from_le_bytes(pair);
    }
    let pid = user.process.number();
    with(user, READ_WRITE, |ipc, caller| ipc.set_values(caller, pid, id, &values))
}
