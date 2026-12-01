// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! User maps (Phase 18, ADR 0632): the user and group ids a container's
//! processes and files show, every one of which is in truth the person
//! who made the map (radix-user-map(2)).
//!
//! A map ([`UserMap`]) is made by radix-process(2)'s `make_user_map`
//! from ranges of inside ids, each with the outside ids it stands for,
//! which are shown and checked against nothing. It goes on a directory
//! capability with radix-directory(2)'s `map_owners`
//! ([`crate::user::names::Identity::map`]), through which the files show
//! the owners and modes their records keep, and a second gate checks
//! what they show ([`radix_vfs::owners`]); and a process in a map
//! ([`Inside`], which radix-process(2)'s `join` gives, [`join`]) has Linux
//! credentials inside it, part of its credentials' record
//! ([`super::credentials`]), which the Linux table's credential calls
//! replace by Linux's rules ([`radix_linux::credentials`]) and
//! `set_credentials` sets.
//!
//! Who a call through a mapped capability acts for inside the map is
//! copied once per call ([`Caller`]): the record as it was when the call
//! began, as Linux checks with the credentials a call started with.
//! A process in no map acts as the inside ids the map gives its real
//! user and group, as Linux has a caller outside a user namespace use an
//! idmapped mount: the person's own, or for anyone else an id the map
//! gives none, which matches no owner and no group, with no capabilities
//! inside ([`InsideWho::outside`]). One in another map acts as such an id
//! with none.

use core::cell::OnceCell;

use radix_abi::UserBuffer;
use radix_abi::errors::Kernel;
use radix_abi::process::{MakeUserMapArgs, ProcessState, SetCredentialsArgs};
use radix_abi::user_map::{self as abi, InfoArgs, InfoResults};
use radix_cap::{Capability, ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_klog::info;
use radix_linux::credentials::{BLOCK_SIZE, Credentials, FILE_CAPS, FileCaps, Held};
use radix_vfs::mem::{self, KArc, KVec};
use radix_vfs::mode;
use radix_vfs::owners::{IdMap, IdRange, InsideWho, RANGES_MAX, UNMAPPED};

use super::credentials::{self, CredentialsRef};
use super::methods::{Answer, answer};
use super::objects::{self, Object};
use super::process::{ProcessObject, ProcessRef};
use super::{Result, UserRef, cap_error, error};
use crate::Arch;
use crate::fs::FileObject;
use crate::sched;

/// The bytes of one range in `make_user_map`'s and `info`'s buffers: its
/// inside id, its outside id and its count, as u32s.
const RANGE_BYTES: usize = 12;

/// A user map.
#[derive(Debug)]
pub struct UserMap {
    /// Its ranges, and the person who made it.
    pub map: IdMap,
    /// Its number, which radix-user-map(2)'s `info` gives so that linuxd
    /// can tell maps apart.
    pub id: u64,
}

/// A map, shared by its capabilities, the directory capabilities it is on
/// and the processes in it.
pub type UserMapRef = KArc<UserMap>;

impl Held for UserMap {
    fn has_user(&self, id: u32) -> bool {
        self.map.has_user(id)
    }

    fn has_group(&self, id: u32) -> bool {
        self.map.has_group(id)
    }
}

impl UserMap {
    /// Whether `setgroups` may be called inside it: once its groups are
    /// set, as Linux has it. `/proc/self/setgroups`, which may deny it
    /// after, is linuxd's.
    pub fn groups_set(&self) -> bool {
        !self.map.groups().is_empty()
    }
}

/// A process's place in a map: the map and its Linux credentials there,
/// part of the process's credentials ([`super::credentials`]).
#[derive(Clone)]
pub struct Inside {
    /// The map.
    pub map: UserMapRef,
    /// Its Linux credentials inside the map.
    pub credentials: Credentials,
}

/// The calling process, as the mapped gate takes it ([`Caller::inside`]):
/// its credentials, copied the first time a mapped capability asks for
/// them and kept for the rest of the call. Making one costs nothing.
#[derive(Default)]
pub struct Caller {
    held: OnceCell<Option<CredentialsRef>>,
}

impl Caller {
    /// A caller whose credentials are not read yet.
    pub const fn new() -> Caller {
        Caller { held: OnceCell::new() }
    }

    /// Who it is inside `map`, the map of the capability a call comes
    /// through: its file-system user and group, other groups and
    /// effective capabilities if it is in that map; the inside ids the
    /// map gives its real user and group, with no capabilities, if it is
    /// in none; and an id the map gives none (`UNMAPPED`), with none, if
    /// it is in another, or is no process's.
    pub fn inside<'a>(&'a self, map: &'a UserMapRef) -> InsideWho<'a> {
        let held = self.held.get_or_init(|| Some(sched::running()?.user()?.process.credentials()));
        let (user, group, groups, capabilities) = match held.as_deref() {
            Some(credentials::Credentials { identity, inside: None }) => {
                return InsideWho::outside(&map.map, identity.user, identity.group);
            }
            Some(credentials::Credentials { inside: Some(inside), .. })
                if KArc::ptr_eq(&inside.map, map) =>
            {
                let held = &inside.credentials;
                (held.fs_user, held.fs_group, held.groups(), held.effective)
            }
            _ => (UNMAPPED, UNMAPPED, &[][..], 0),
        };
        InsideWho { map: &map.map, user, group, groups, capabilities }
    }
}

/// The credentials `target`, if it is in a user map, runs the program
/// `file` with, by Linux's rules for exec ([`Credentials::exec`]): as its
/// effective ids, the owner and group the program's record shows when it
/// has the set-user-ID or set-group-ID bit and the map holds them, unless
/// `no_new_privs`; and the file capabilities its `security.capability`
/// attribute gives. Only a program reached through the same map has
/// either. None for a process in no map; not_permitted for a program
/// whose file capabilities it cannot have. Out of line, and in a new
/// record of its credentials, so that exec's frame does not hold them
/// (ADR 0058).
#[inline(never)]
pub fn exec_credentials(
    target: &ProcessObject,
    file: &FileObject,
    no_new_privs: bool,
) -> Result<Option<CredentialsRef>> {
    let now = target.credentials();
    let Some(inside) = &now.inside else { return Ok(None) };
    let node = &file.at.node;
    let through = file.name.map.as_ref().is_some_and(|map| KArc::ptr_eq(map, &inside.map));
    let (mut set_user, mut set_group) = (None, None);
    if through
        && !no_new_privs
        && let Some(record) = node.owner_record()
    {
        if record.mode & mode::SET_USER != 0 && inside.map.has_user(record.uid) {
            set_user = Some(record.uid);
        }
        let set_gid = mode::SET_GROUP | mode::GROUP_EXECUTE;
        if record.mode & set_gid == set_gid && inside.map.has_group(record.gid) {
            set_group = Some(record.gid);
        }
    }
    let caps = if through {
        node.get_attribute(FILE_CAPS).ok().and_then(|value| FileCaps::parse(&value))
    } else {
        None
    };
    let credentials = inside.credentials.exec(set_user, set_group, caps, no_new_privs);
    let credentials = credentials.map_err(|_| error(Kernel::NotPermitted))?;
    let inside = Inside { map: inside.map.clone(), credentials };
    credentials::Credentials::record(now.identity.clone(), Some(inside)).map(Some)
}

/// Copies the caller's `buffer` of ranges into kernel memory, as
/// `make_user_map` takes them: whole triples, at most RANGES_MAX.
fn read_ranges(buffer: UserBuffer) -> Result<KVec<IdRange>> {
    let len = buffer.len as usize;
    if !len.is_multiple_of(RANGE_BYTES) || len / RANGE_BYTES > RANGES_MAX {
        return Err(error(Kernel::InvalidArgument));
    }
    // Up to 4080 bytes, which go on the heap rather than the stack (ADR
    // 0058).
    let heap = radix_mm::HEAP.with(radix_mm::Flags::MAY_SLEEP);
    let mut bytes = radix_mm::bytes::zeroed(len, heap).map_err(|_| error(Kernel::NoMemory))?;
    if len > 0
        && (!radix_ipc::range::user_bytes(buffer.address, buffer.len)
            || !Arch::copy_from_user(&mut bytes, buffer.address))
    {
        return Err(error(Kernel::BadAddress));
    }
    let mut ranges =
        mem::vec_with_capacity(len / RANGE_BYTES).map_err(|_| error(Kernel::NoMemory))?;
    for triple in bytes.as_chunks::<RANGE_BYTES>().0 {
        let word = |n: usize| {
            u32::from_le_bytes([
                triple[4 * n],
                triple[4 * n + 1],
                triple[4 * n + 2],
                triple[4 * n + 3],
            ])
        };
        let range = IdRange { inside: word(0), outside: word(1), count: word(2) };
        mem::push(&mut ranges, range).map_err(|_| error(Kernel::NoMemory))?;
    }
    Ok(ranges)
}

/// radix-process(2)'s `make_user_map`: a map of the caller's own user
/// from the ranges it gives, in slot `to`. Kept out of line, as the
/// process methods are.
#[inline(never)]
pub fn make_user_map(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = MakeUserMapArgs::decode(args)?;
    let to = SlotRef::new(user.cspace, a.to);
    let users = read_ranges(a.users)?;
    let groups = read_ranges(a.groups)?;
    let name = user.process.identity();
    let map = IdMap::new(users, groups, name.user, name.group)
        .map_err(|_| error(Kernel::InvalidArgument))?;
    let id = super::memberships::next_id();
    let made = mem::arc(UserMap { map, id }).map_err(|_| error(Kernel::NoMemory))?;
    super::process::install(to, ObjectKind::UserMap, Object::UserMap(made))?;
    info!("Users: process {} made user map {id} for user {}", user.process.number(), name.user);
    answer(label, 0, [0; 8])
}

/// radix-process(2)'s `set_credentials` on the process in the caller's
/// slot `target`, which it holds with the control right: its own, or one
/// it made that has not run. The credentials a block of the caller's
/// gives, if they fit the map the process is in, and when it is the
/// caller, if Linux's calls would let it make the change.
#[inline(never)]
pub fn set_credentials(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = SetCredentialsArgs::decode(args)?;
    let (_, Object::Process(target)) =
        objects::lookup(user.cspace, a.target, ObjectKind::Process, Rights::CONTROL)?
    else {
        return Err(error(Kernel::Gone));
    };
    let own = ProcessRef::ptr_eq(&target, &user.process);
    if !own && target.state().0 != ProcessState::Created {
        return Err(error(Kernel::InvalidArgument));
    }
    if a.block.len != BLOCK_SIZE as u64 {
        return Err(error(Kernel::InvalidArgument));
    }
    let mut block = [0u8; BLOCK_SIZE];
    if !radix_ipc::range::user_bytes(a.block.address, a.block.len)
        || !Arch::copy_from_user(&mut block, a.block.address)
    {
        return Err(error(Kernel::BadAddress));
    }
    let new = Credentials::read(&block);
    let changed = credentials::change_inside(&target, |inside| {
        if !new.fit(&*inside.map) {
            Err(radix_linux::errno::EINVAL)
        } else if own && !inside.credentials.may_become(&new) {
            Err(radix_linux::errno::EPERM)
        } else {
            Ok(((), new))
        }
    });
    match changed {
        Ok(()) => answer(label, 0, [0; 8]),
        Err(radix_linux::errno::EINVAL) => Err(error(Kernel::InvalidArgument)),
        Err(radix_linux::errno::EPERM) => Err(error(Kernel::NotPermitted)),
        Err(_) => Err(error(Kernel::NoMemory)),
    }
}

/// Puts `process`, which has not run, in `map` as the map's root with
/// every capability, as Linux gives the first process of a user namespace:
/// the user-map half of radix-process(2)'s `join`, whose
/// `set_credentials` then narrows them. The name it acts for stays.
///
/// # Errors
///
/// invalid_argument if it has run or is in `map` already; no_memory.
pub fn join(process: &ProcessObject, map: &UserMapRef) -> Result<()> {
    let joined = process.change_before_start(|now| {
        // A map it is in already is not joined again (radix-process(2)).
        if now.inside.as_ref().is_some_and(|inside| KArc::ptr_eq(&inside.map, map)) {
            return Err(error(Kernel::InvalidArgument));
        }
        let inside = Inside { map: map.clone(), credentials: Credentials::ROOT };
        credentials::Credentials::record(now.identity.clone(), Some(inside))
    })?;
    if joined { Ok(()) } else { Err(error(Kernel::InvalidArgument)) }
}

/// A method of the user map capability `cap`.
#[inline(never)]
pub fn method(cap: &Capability, label: u32, args: &[u64; 8]) -> Result<Answer> {
    match label {
        abi::INFO => {
            cap.check(ObjectKind::UserMap, Rights::READ).map_err(cap_error)?;
            let a = InfoArgs::decode(args)?;
            let map = map_of(cap)?;
            put_ranges(map.map.users(), a.users)?;
            put_ranges(map.map.groups(), a.groups)?;
            let results = InfoResults {
                user_ranges: map.map.users().len() as u32,
                group_ranges: map.map.groups().len() as u32,
                owner: map.map.owner,
                id: map.id,
            };
            answer(label, InfoResults::WORDS, results.encode())
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// The map `cap` designates.
fn map_of(cap: &Capability) -> Result<UserMapRef> {
    let id = cap.id().ok_or(error(Kernel::Gone))?;
    match objects::get(id) {
        Some(Object::UserMap(map)) => Ok(map),
        _ => Err(error(Kernel::Gone)),
    }
}

/// The map in the caller's slot `slot`, whose capability has `needs`.
pub fn map_in(user: &UserRef, slot: u32, needs: Rights) -> Result<UserMapRef> {
    match objects::lookup(user.cspace, slot, ObjectKind::UserMap, needs)? {
        (_, Object::UserMap(map)) => Ok(map),
        _ => Err(error(Kernel::Gone)),
    }
}

/// Writes as many of `ranges` as `buffer` holds whole, as triples.
fn put_ranges(ranges: &[IdRange], buffer: UserBuffer) -> Result<()> {
    let fit = (buffer.len as usize / RANGE_BYTES).min(ranges.len());
    if fit == 0 {
        return Ok(());
    }
    let len = fit * RANGE_BYTES;
    if !radix_ipc::range::user_bytes(buffer.address, len as u64) {
        return Err(error(Kernel::BadAddress));
    }
    let mut bytes = [0u8; RANGE_BYTES * 16];
    for (n, chunk) in ranges[..fit].chunks(16).enumerate() {
        for (at, range) in chunk.iter().enumerate() {
            let out = &mut bytes[at * RANGE_BYTES..(at + 1) * RANGE_BYTES];
            out[..4].copy_from_slice(&range.inside.to_le_bytes());
            out[4..8].copy_from_slice(&range.outside.to_le_bytes());
            out[8..].copy_from_slice(&range.count.to_le_bytes());
        }
        let to = buffer.address + (n * 16 * RANGE_BYTES) as u64;
        if !Arch::copy_to_user(to, &bytes[..chunk.len() * RANGE_BYTES]) {
            return Err(error(Kernel::BadAddress));
        }
    }
    Ok(())
}
