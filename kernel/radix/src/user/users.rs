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
//! inside ([`InsideWho::outside`]). One in a map made below the
//! capability's acts as the ids its own map's ranges and the capability's
//! make of its own ([`InsideWho::nested`]), as Linux's ids are the
//! machine's whichever namespace shows them. One in any other map acts as
//! such an id with none.

use core::cell::OnceCell;
use core::sync::atomic::{AtomicBool, Ordering};

use radix_abi::UserBuffer;
use radix_abi::errors::Kernel;
use radix_abi::process::{MakeUserMapArgs, ProcessState, SetCredentialsArgs, UserMapPendingArgs};
use radix_abi::user_map::{
    self as abi, InfoArgs, InfoResults, LookArgs, LookResults, SetRangesArgs,
};
use radix_cap::{Capability, ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_klog::info;
use radix_linux::credentials::{
    BLOCK_SIZE, CAP_KILL, CAP_SETGID, CAP_SETUID, CAP_SYS_ADMIN, CAP_SYS_NICE, CAP_SYS_PTRACE,
    CAP_SYS_RESOURCE, Credentials, Executed, FILE_CAPS, FileCaps, Held, Ids, Reach,
};
use radix_linux::errno::{EINVAL, ENOMEM, ENOSPC, EPERM};
use radix_linux::idmap::{self, Extent, Writer};
use radix_sync::{Once, SpinLock};
use radix_vfs::mem::{self, KArc, KVec};
use radix_vfs::owners::{IdMap, IdRange, InsideWho, OVERFLOW_ID, RANGES_MAX, UNMAPPED};
use radix_vfs::{NodeRef, Who, mode, want};

use super::credentials::{self, CredentialsRef};
use super::methods::{Answer, answer};
use super::objects::{self, Object};
use super::process::{ProcessObject, ProcessRef};
use super::{Result, UserRef, cap_error, error};
use crate::Arch;
use crate::sched;

/// The bytes of one range in `make_user_map`'s and `info`'s buffers: its
/// inside id, its outside id and its count, as u32s.
const RANGE_BYTES: usize = 12;

/// How deep user maps lie, as Linux counts a user namespace's level: the
/// machine's is 0, and no map is made below one of a level above this.
const LEVEL_MAX: u32 = 32;

/// A user map.
#[derive(Debug)]
pub struct UserMap {
    /// Its ranges, and the person who made it. The outside ids of a map made
    /// below another are machine ids: [`set_ranges`] composes the lines
    /// written through its parent's.
    pub map: IdMap,
    /// Its number, which radix-user-map(2)'s `info` gives so that linuxd
    /// can tell maps apart.
    pub id: u64,
    /// The map a pending map was made in: the one its maker was in, `None`
    /// for the machine's, whose real ids its outside ids are. `None` for a
    /// map made whole too, which `make_user_map` makes below the machine's.
    pub parent: Option<UserMapRef>,
    /// How many maps lie above it: 1 for a map made whole or made pending
    /// in the machine's, and its parent's plus 1 for one made below
    /// another.
    pub level: u32,
    /// Whether it was made pending (`user_map_pending`): its ranges are
    /// set once, after, by `set_ranges`.
    pub pending: bool,
    /// The effective user, and group, that made it, as its parent's ids
    /// number them (the real ones for a parent that is the machine's): its
    /// owner is whoever has that effective user in the parent, as Linux's
    /// `ns->owner` has every capability over it from there.
    pub maker: (u32, u32),
    /// Whether `/proc/<n>/setgroups` has been given up by writing `deny`:
    /// the map's `setgroups` is refused for good.
    setgroups_denied: AtomicBool,
    /// The lines written to `uid_map` and `gid_map` of a map made below
    /// another, as written: with outside ids in the parent's. Its `map`
    /// holds them composed through the parent's lines into machine ids,
    /// which what the files show and check against are.
    written: Written,
}

/// The lines of a nested map as they were written ([`UserMap::written`]).
struct Written {
    users: Once<KVec<IdRange>>,
    groups: Once<KVec<IdRange>>,
}

impl Written {
    /// Lines not written yet.
    const fn new() -> Written {
        Written { users: Once::new(), groups: Once::new() }
    }
}

impl core::fmt::Debug for Written {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Written")
            .field("users", &self.users.get().map(|lines| &lines[..]))
            .field("groups", &self.groups.get().map(|lines| &lines[..]))
            .finish()
    }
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
    /// A map made whole by `make_user_map`, below the machine's, by real
    /// user and group `owner`.
    fn whole(map: IdMap, id: u64) -> UserMap {
        let maker = (map.owner, map.owner_group);
        UserMap {
            map,
            id,
            parent: None,
            level: 1,
            pending: false,
            maker,
            setgroups_denied: AtomicBool::new(false),
            written: Written::new(),
        }
    }

    /// Its lines of `which` kind as they were written, with outside ids in
    /// its parent's ids: its ranges themselves if it has no parent, which
    /// are the machine's already.
    pub fn written(&self, which: Which) -> &[IdRange] {
        let lines = match which {
            Which::Users => self.written.users.get(),
            Which::Groups => self.written.groups.get(),
        };
        lines.map_or_else(|| which.of(self), |lines| &lines[..])
    }

    /// Whether its ranges are machine ids that files show as the real ones
    /// they are: it and every map above it was made pending, the topmost
    /// below the machine's, so that its lines were written in machine ids.
    /// A map made whole (a container's), or below one, has outside ids that
    /// stand for no machine id.
    pub fn of_machine(&self) -> bool {
        self.topmost().pending
    }

    /// The map its parents lead to last, the one made below the machine's:
    /// itself if it has no parent.
    fn topmost(&self) -> &UserMap {
        let mut at = self;
        while let Some(parent) = &at.parent {
            at = parent;
        }
        at
    }

    /// Whose ids the outside ids of its ranges are, which compose those of
    /// every map below them into the topmost map's ([`set_ranges`]): 0 for
    /// the machine's ([`UserMap::of_machine`]), else the number of its
    /// topmost map, made whole, whose outside ids stand for no machine id
    /// and mean something only to the maps below it. Ids of the same space
    /// are one id however the maps in it show them, as Linux's kernel ids
    /// are.
    pub fn id_space(&self) -> u64 {
        let top = self.topmost();
        if top.pending { 0 } else { top.id }
    }

    /// The machine user and group that its space's outside ids give the
    /// person who made it ([`UserMap::id_space`]), as a map made whole gives
    /// that person's own ids alone: what a machine id of theirs is in that
    /// space, where every other machine id is none.
    pub fn space_maker(&self) -> (u32, u32) {
        let top = self.topmost();
        (top.map.owner, top.map.owner_group)
    }

    /// Whether it lies below `above`: `above` is one of the maps its
    /// parents lead to, at most [`LEVEL_MAX`] of them.
    pub fn lies_below(&self, above: &UserMapRef) -> bool {
        let mut up = self.parent.as_ref();
        while let Some(parent) = up {
            if KArc::ptr_eq(parent, above) {
                return true;
            }
            up = parent.parent.as_ref();
        }
        false
    }

    /// Whether `setgroups` may be called inside it, as Linux's
    /// `userns_may_setgroups` has it: once its groups are set, and unless
    /// `deny` was written to `/proc/<n>/setgroups`.
    pub fn may_setgroups(&self) -> bool {
        !self.map.groups().is_empty() && !self.setgroups_denied()
    }

    /// Whether `setgroups` has been given up.
    pub fn setgroups_denied(&self) -> bool {
        self.setgroups_denied.load(Ordering::Acquire)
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

impl Inside {
    /// The id `id`, of a group if `group`, as a process in the map sees it:
    /// Linux's overflow id for one the map holds none of, as
    /// `from_kuid_munged` gives it, which is every id until a map made by
    /// `unshare(CLONE_NEWUSER)` has its ranges.
    pub fn shown(&self, group: bool, id: u32) -> u32 {
        let held = if group { self.map.map.has_group(id) } else { self.map.map.has_user(id) };
        if held { id } else { OVERFLOW_ID }
    }
}

/// The calling process, as the mapped gate takes it ([`Caller::inside`]):
/// its credentials, copied the first time a mapped capability asks for
/// them and kept for the rest of the call. Making one costs nothing, but
/// for one of another process ([`Caller::of`]).
#[derive(Default)]
pub struct Caller {
    held: OnceCell<Option<CredentialsRef>>,
    /// Whether it asks as its real user and group ([`Caller::real`]).
    real: bool,
}

impl Caller {
    /// A caller whose credentials are not read yet.
    pub const fn new() -> Caller {
        Caller { held: OnceCell::new(), real: false }
    }

    /// `process` in the caller's place, with its credentials as they are:
    /// a process the caller made and is about to have run a program.
    pub fn of(process: &ProcessObject) -> Caller {
        Caller { held: OnceCell::from(Some(process.credentials())), real: false }
    }

    /// The calling process as its real user and group, for Linux's `access`
    /// ([`Credentials::real_access`]).
    pub const fn real() -> Caller {
        Caller { held: OnceCell::new(), real: true }
    }

    /// The user, group and capabilities of `held` that a file is checked
    /// against for this call.
    fn checked(&self, held: &Credentials) -> (u32, u32, u64) {
        if self.real { held.real_access() } else { (held.fs_user, held.fs_group, held.effective) }
    }

    /// Its credentials, as they were when they were first asked for; none
    /// if it is no process's.
    fn credentials(&self) -> &Option<CredentialsRef> {
        self.held.get_or_init(|| Some(sched::running()?.user()?.process.credentials()))
    }

    /// The map it is in, if it made it below the machine's, so that its
    /// ranges are machine ids ([`UserMap::of_machine`]): what a capability
    /// that carries no map shows it the real ids by, and takes them by
    /// (`radix_vfs::owners::lift_real`). None in no map, and in a
    /// container's or below one, whose maps the capabilities that carry
    /// none already show in the container's terms.
    pub fn machine_map(&self) -> Option<&IdMap> {
        // Most processes are in no such map, which their flag says without
        // the credentials' lock and copy: `stat` asks on every call.
        if self.held.get().is_none()
            && !sched::running()?.user().is_some_and(|user| user.process.in_machine_map())
        {
            return None;
        }
        let inside = self.credentials().as_deref()?.inside.as_ref()?;
        inside.map.of_machine().then_some(&inside.map.map)
    }

    /// Who it is inside `map`, the map of the capability a call comes
    /// through: its file-system user and group, other groups and
    /// effective capabilities if it is in that map; the inside ids the
    /// map gives its real user and group, with no capabilities, if it is
    /// in none; the ids its own map's ranges and `map`'s make of its,
    /// with capabilities that count only over the files its map has ids
    /// for, if it is in a map made below `map` ([`InsideWho::nested`]); and
    /// an id the map gives none (`UNMAPPED`), with none, if it is in any
    /// other, or is no process's.
    pub fn inside<'a>(&'a self, map: &'a UserMapRef) -> InsideWho<'a> {
        let held = self.credentials();
        let (user, group, groups, capabilities) = match held.as_deref() {
            Some(credentials::Credentials { identity, inside: None }) => {
                return InsideWho::outside(&map.map, identity.user, identity.group);
            }
            Some(credentials::Credentials { inside: Some(inside), .. })
                if KArc::ptr_eq(&inside.map, map) =>
            {
                let (user, group, capabilities) = self.checked(&inside.credentials);
                (user, group, inside.credentials.groups(), capabilities)
            }
            Some(credentials::Credentials { inside: Some(inside), .. })
                if inside.map.lies_below(map) =>
            {
                let (user, group, capabilities) = self.checked(&inside.credentials);
                return InsideWho::nested(
                    &map.map,
                    &inside.map.map,
                    user,
                    group,
                    inside.credentials.groups(),
                    capabilities,
                );
            }
            _ => (UNMAPPED, UNMAPPED, &[][..], 0),
        };
        InsideWho { map: &map.map, user, group, groups, capabilities, within: None }
    }
}

/// What a program that a process in a user map runs gets of it
/// ([`exec_credentials`]).
pub struct ExecCredentials {
    /// The credentials it runs with.
    pub credentials: CredentialsRef,
    /// Whether they are more than its runner has, for `AT_SECURE`.
    pub secure: bool,
    /// Whether they are enough of a change that its parent's end no longer
    /// sends it the signal `PR_SET_PDEATHSIG` set.
    pub leaves_parent: bool,
}

/// The credentials `target`, if it is in a user map, runs the program
/// `node` with, by Linux's rules for exec ([`Credentials::exec`]): as its
/// effective ids, the owner and group the program's record shows when it
/// has the set-user-ID or set-group-ID bit and the map holds them, unless
/// `no_new_privs`; and the file capabilities its `security.capability`
/// attribute gives. Only a program reached through the same map, which is
/// `through` if it was reached through one, has either. `node` is the file
/// whose code runs, a script's interpreter for a script: a script gives
/// nothing, as its interpreter opens it by its path afterwards, when
/// another file may be there. None for a process in no map; not_permitted
/// for a program whose file capabilities it cannot have. Out of line, and
/// in a new record of its credentials, so that exec's frame does not hold
/// them (ADR 0058).
#[inline(never)]
pub fn exec_credentials(
    target: &ProcessObject,
    node: &NodeRef,
    through: Option<&UserMapRef>,
    no_new_privs: bool,
) -> Result<Option<ExecCredentials>> {
    let now = target.credentials();
    let Some(inside) = &now.inside else { return Ok(None) };
    let through = through.is_some_and(|map| KArc::ptr_eq(map, &inside.map));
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
    let executed = inside.credentials.exec(set_user, set_group, caps, no_new_privs);
    let Executed { credentials, secure } = executed.map_err(|_| error(Kernel::NotPermitted))?;
    let leaves_parent = secure || inside.credentials.leaves_parent(&credentials);
    let inside = Inside { map: inside.map.clone(), credentials };
    let credentials = credentials::Credentials::record(now.identity.clone(), Some(inside))?;
    Ok(Some(ExecCredentials { credentials, secure, leaves_parent }))
}

/// Whether `target` may run `node`, a program that `who` may run but has
/// no right to read, for the calling thread `user`, which runs it itself or
/// has `target`, a process it made, run it (ADR 1346). `through` is the
/// user map the program was reached through.
///
/// Whoever holds the control right on a process reads its memory, and so
/// the program it runs. So a program is run unread only where nobody who
/// holds that right gains by it: in the map it was reached through, where
/// the person the map is of could read it all along, as the real gate has
/// it. That leaves what is in the map itself. A Linux program has no call
/// that gives or takes a capability to a process; a Dukovo program there
/// has `no_new_privs`, and so has all that it makes, forks and runs
/// ([`super::linux::deny_in_user_map`]): a thread with it, whichever way it
/// came by it, runs only what it may read.
#[inline(never)]
pub fn runs_unread(
    user: &UserRef,
    target: &ProcessObject,
    who: &Who<'_>,
    through: Option<&UserMapRef>,
    node: &NodeRef,
) -> bool {
    let now = target.credentials();
    let (Some(inside), Some(map)) = (&now.inside, through) else { return false };
    let persons = Who { inside: None, ..*who };
    KArc::ptr_eq(&inside.map, map)
        && !user.linux.seccomp.no_new_privs()
        && persons.check(&**node, want::READ).is_ok()
}

/// Copies the caller's `buffer` of ranges into kernel memory, as
/// `make_user_map` takes them: whole triples, at most RANGES_MAX, each
/// made into a `T` by `make` from its inside id, outside id and count.
fn read_triples<T>(buffer: UserBuffer, make: fn(u32, u32, u32) -> T) -> Result<KVec<T>> {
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
        mem::push(&mut ranges, make(word(0), word(1), word(2)))
            .map_err(|_| error(Kernel::NoMemory))?;
    }
    Ok(ranges)
}

/// [`read_triples`] for `make_user_map`'s ranges.
fn read_ranges(buffer: UserBuffer) -> Result<KVec<IdRange>> {
    read_triples(buffer, |inside, outside, count| IdRange { inside, outside, count })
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
    let made = mem::arc(UserMap::whole(map, id)).map_err(|_| error(Kernel::NoMemory))?;
    super::process::install(to, ObjectKind::UserMap, Object::UserMap(made))?;
    info!("Users: process {} made user map {id} for user {}", user.process.number(), name.user);
    answer(label, 0, [0; 8])
}

/// radix-process(2)'s `set_credentials` on the process in the caller's
/// slot `target`, which it holds with the control right: its own, or one
/// it made that has not run. The credentials a block of the caller's
/// gives, if they fit the map the process is in, and when the caller is in
/// a map itself, if Linux's calls would let the process make the change:
/// one it made has its credentials, so that it gives no process more than
/// it has.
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
    let held = own || user.process.in_user_map();
    let changed = credentials::change_inside(&target, |inside| {
        let now = &inside.credentials;
        let regroups = new.groups() != now.groups();
        if !new.fit(&*inside.map) {
            Err(radix_linux::errno::EINVAL)
        } else if held && (!now.may_become(&new) || regroups && !inside.map.may_setgroups()) {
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
/// `maker`, the caller, must be the user who made the map; and one in a map
/// itself must have CAP_SYS_ADMIN over `map`, as `setns` asks, and gives
/// no capability outside its own bounding set.
///
/// # Errors
///
/// invalid_argument if it has run or is in `map` already, or for another
/// user's map; not_permitted without CAP_SYS_ADMIN over it; no_memory.
pub fn join(maker: &ProcessObject, process: &ProcessObject, map: &UserMapRef) -> Result<()> {
    let from = maker.credentials();
    if map.map.owner != from.identity.user {
        return Err(error(Kernel::InvalidArgument));
    }
    let root = match &from.inside {
        None => Credentials::ROOT,
        Some(_) if !capable(&from, Some(map), CAP_SYS_ADMIN) => {
            return Err(error(Kernel::NotPermitted));
        }
        Some(inside) => Credentials::root_within(inside.credentials.bounding),
    };
    let joined = process.change_before_start(|now| {
        // A map it is in already is not joined again (radix-process(2)).
        if now.inside.as_ref().is_some_and(|inside| KArc::ptr_eq(&inside.map, map)) {
            return Err(error(Kernel::InvalidArgument));
        }
        let inside = Inside { map: map.clone(), credentials: root };
        credentials::Credentials::record(now.identity.clone(), Some(inside))
    })?;
    if joined { Ok(()) } else { Err(error(Kernel::InvalidArgument)) }
}

/// Which list of ranges of a map a write sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// The users: `uid_map`.
    Users,
    /// The groups: `gid_map`.
    Groups,
}

impl Which {
    /// The ranges of `map` of this kind.
    fn of(self, map: &UserMap) -> &[IdRange] {
        match self {
            Which::Users => map.map.users(),
            Which::Groups => map.map.groups(),
        }
    }

    /// The capability a write of this kind needs in the map's parent to
    /// map more than its writer's own id.
    fn setid(self) -> u32 {
        match self {
            Which::Users => CAP_SETUID,
            Which::Groups => CAP_SETGID,
        }
    }
}

/// `range` as the lines of a map file have it.
fn extent(range: &IdRange) -> Extent {
    Extent { inside: range.inside, outside: range.outside, count: range.count }
}

/// The lines `uid_map` or `gid_map` (`which`) of `map` show to a process in
/// the map `reader` (`None` for no map), as Linux's `map_show` writes them:
/// their outside ids are the ids that machine ids have in the namespace the
/// reader reads in, which is its own, or its parent's when it is in `map`
/// itself. So a reader in the map or in its parent sees the lines as they
/// were written; one in no map sees machine ids, composed; one in an
/// ancestor between sees them as its map numbers them; and an id the
/// reader's map holds none for shows as `u32::MAX`, as `from_kuid` gives.
///
/// # Errors
///
/// ENOMEM.
pub fn seen(
    map: &UserMapRef,
    which: Which,
    reader: Option<&UserMapRef>,
) -> core::result::Result<KVec<Extent>, i32> {
    let is = |other: Option<&UserMapRef>| match (reader, other) {
        (None, None) => true,
        (Some(a), Some(b)) => KArc::ptr_eq(a, b),
        _ => false,
    };
    let near = is(Some(map)) || is(map.parent.as_ref());
    let ranges = if near { map.written(which) } else { which.of(map) };
    let mut lines = mem::vec_with_capacity(ranges.len()).map_err(|_| ENOMEM)?;
    for range in ranges {
        let mut line = extent(range);
        if !near && let Some(reader) = reader {
            // Only the first id of a line is looked up, as `map_show` does.
            line.outside = idmap::lift(which.of(reader).iter().map(extent), range.outside, 1)
                .unwrap_or(u32::MAX);
        }
        mem::push(&mut lines, line).map_err(|_| ENOMEM)?;
    }
    Ok(lines)
}

/// Whether a process with `credentials` has capability `cap` in the user
/// map `target` (the machine's for `None`), by Linux's `cap_capable`: it
/// holds it in the map it is in; or the map it is in is `target` or an
/// ancestor of it, and holds it there; or it is the owner of a map on the
/// path just below its own, by the effective user that made the map. A
/// process in no map has no capability anywhere.
pub fn capable(
    credentials: &credentials::Credentials,
    target: Option<&UserMapRef>,
    cap: u32,
) -> bool {
    let mine = credentials.inside.as_ref();
    let level = mine.map_or(0, |inside| inside.map.level);
    let user = mine.map_or(credentials.identity.user, |inside| inside.credentials.effective_user);
    let same = |a: Option<&UserMapRef>, b: Option<&UserMapRef>| match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => KArc::ptr_eq(a, b),
        _ => false,
    };
    let own = mine.map(|inside| &inside.map);
    let mut at = target;
    loop {
        if same(at, own) {
            return mine.is_some_and(|inside| inside.credentials.capable(cap));
        }
        // Past the map it is in, going up: nothing more is its.
        let Some(map) = at.filter(|map| map.level > level) else { return false };
        if same(map.parent.as_ref(), own) && map.maker.0 == user {
            return true;
        }
        at = map.parent.as_ref();
    }
}

/// The real, effective and saved ids of a process at `inside`, as the
/// outside ids its map gives them, which mean the same in every map of one
/// space ([`UserMap::id_space`]).
fn outside_ids(inside: &Inside) -> Ids {
    let (map, held) = (&inside.map.map, &inside.credentials);
    Ids {
        users: [held.user, held.effective_user, held.saved_user].map(|id| map.outside_user(id)),
        groups: [held.group, held.effective_group, held.saved_group]
            .map(|id| map.outside_group(id)),
    }
}

/// The same as the ids the map itself has for them.
fn inside_ids(inside: &Inside) -> Ids {
    let held = &inside.credentials;
    Ids {
        users: [held.user, held.effective_user, held.saved_user].map(Some),
        groups: [held.group, held.effective_group, held.saved_group].map(Some),
    }
}

/// Whether the user maps let `from` do `reach` to `to`. Every process of a
/// container acts for the person who runs it, whom the calls that reach
/// another process ask for (ADR 0214), so for two processes in maps Linux's
/// own rule is asked too, of the ids they have there: the ones Linux's call
/// compares, or its capability over the map `to` is in. A process in no
/// map, a container's keeper and the person's other programs, and one in a
/// map that reaches for one in none, whose ids are the person's own, have
/// nothing to add.
pub fn may_reach(from: &ProcessObject, to: &ProcessObject, reach: Reach) -> bool {
    may_reach_with(&from.credentials(), to, reach)
}

/// As [`may_reach`], for a process that has or had the credentials `mine`.
pub fn may_reach_with(mine: &CredentialsRef, to: &ProcessObject, reach: Reach) -> bool {
    let theirs = to.credentials();
    let (Some(one), Some(other)) = (&mine.inside, &theirs.inside) else { return true };
    let by_ids = if KArc::ptr_eq(&one.map, &other.map) {
        inside_ids(one).may(&inside_ids(other), reach)
    } else {
        one.map.id_space() == other.map.id_space()
            && outside_ids(one).may(&outside_ids(other), reach)
    };
    let capability = match reach {
        Reach::Signal => CAP_KILL,
        Reach::Schedule => CAP_SYS_NICE,
        Reach::Limits => CAP_SYS_RESOURCE,
        Reach::Trace => CAP_SYS_PTRACE,
    };
    by_ids || capable(mine, Some(&other.map), capability)
}

/// Whether the user maps let `from` look into `to` through a file of
/// `/proc`, as [`may_reach`] does for [`Reach::Trace`], but by the ids it
/// opens files as, which Linux compares there (PTRACE_MODE_READ_FSCREDS) in
/// the place of its real ones.
fn may_look(from: &ProcessObject, to: &ProcessObject) -> bool {
    let (mine, theirs) = (from.credentials(), to.credentials());
    let (Some(one), Some(other)) = (&mine.inside, &theirs.inside) else { return true };
    let (user, group) = (one.credentials.fs_user, one.credentials.fs_group);
    let as_files = |user, group| Ids { users: [user; 3], groups: [group; 3] };
    let by_ids = if KArc::ptr_eq(&one.map, &other.map) {
        as_files(Some(user), Some(group)).may(&inside_ids(other), Reach::Trace)
    } else {
        let map = &one.map.map;
        one.map.id_space() == other.map.id_space()
            && as_files(map.outside_user(user), map.outside_group(group))
                .may(&outside_ids(other), Reach::Trace)
    };
    by_ids || capable(&mine, Some(&other.map), CAP_SYS_PTRACE)
}

/// Whether `process` is one of user `who`'s, or without it of `from`'s own
/// real user's: what `setpriority`'s PRIO_USER names. Outside every user map
/// that is the person a process acts for; in one, `who` is an id of the
/// map, and is compared with the real user of each process as Linux
/// compares kernel ids.
pub fn is_of_user(from: &ProcessObject, who: Option<u32>, process: &ProcessObject) -> bool {
    let (mine, theirs) = (from.credentials(), process.credentials());
    let Some(one) = &mine.inside else {
        return theirs.identity.user == who.unwrap_or(mine.identity.user);
    };
    let who = who.unwrap_or(one.credentials.user);
    let outside = one.map.map.outside_user(who);
    match &theirs.inside {
        Some(other) if KArc::ptr_eq(&one.map, &other.map) => other.credentials.user == who,
        Some(other) => {
            outside.is_some()
                && one.map.id_space() == other.map.id_space()
                && other.map.map.outside_user(other.credentials.user) == outside
        }
        None => one.map.of_machine() && outside == Some(theirs.identity.user),
    }
}

/// Makes the map a process's `unshare(CLONE_NEWUSER)` puts it in: no
/// ranges yet, below the map the process is in, or the machine's, made by
/// the person it acts for.
///
/// # Errors
///
/// ENOSPC for a process in a map 32 deep, ENOMEM.
pub fn make_pending(process: &ProcessObject) -> core::result::Result<UserMapRef, i32> {
    let credentials = process.credentials();
    let who = &credentials.identity;
    let (parent, level, maker) = match &credentials.inside {
        Some(inside) => {
            let held = &inside.credentials;
            (
                Some(inside.map.clone()),
                inside.map.level,
                (held.effective_user, held.effective_group),
            )
        }
        None => (None, 0, (who.user, who.group)),
    };
    if level > LEVEL_MAX {
        return Err(ENOSPC);
    }
    let map = UserMap {
        map: IdMap::pending(who.user, who.group),
        id: super::memberships::next_id(),
        parent,
        level: level + 1,
        pending: true,
        maker,
        setgroups_denied: AtomicBool::new(false),
        written: Written::new(),
    };
    mem::arc(map).map_err(|_| ENOMEM)
}

/// Whether a process may make a user map for `unshare(CLONE_NEWUSER)` or a
/// `clone` with it, in Linux's order (`create_user_ns`): a map no more than
/// 32 deep below the machine's; the process is not in a `chroot`
/// (`chrooted`); and the user and group it acts as have ids in the map it
/// is in, `kuid_has_mapping` for each. A process in no map always has.
///
/// # Errors
///
/// ENOSPC, EPERM.
pub fn creatable(process: &ProcessObject, chrooted: bool) -> core::result::Result<(), i32> {
    let credentials = process.credentials();
    let level = credentials.inside.as_ref().map_or(0, |inside| inside.map.level);
    if level > LEVEL_MAX {
        return Err(ENOSPC);
    }
    if chrooted {
        return Err(EPERM);
    }
    match &credentials.inside {
        Some(inside) => {
            let held = &inside.credentials;
            if inside.map.map.has_user(held.effective_user)
                && inside.map.map.has_group(held.effective_group)
            {
                Ok(())
            } else {
                Err(EPERM)
            }
        }
        None => Ok(()),
    }
}

/// radix-process(2)'s `user_map_pending`: [`make_pending`] for the caller,
/// in its slot `to`.
#[inline(never)]
pub fn user_map_pending(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = UserMapPendingArgs::decode(args)?;
    let made = make_pending(&user.process).map_err(|errno| match errno {
        ENOMEM => error(Kernel::NoMemory),
        _ => error(Kernel::InvalidArgument),
    })?;
    let id = made.id;
    super::process::install(
        SlotRef::new(user.cspace, a.to),
        ObjectKind::UserMap,
        Object::UserMap(made),
    )?;
    info!("Users: process {} made pending user map {id}", user.process.number());
    answer(label, 0, [0; 8])
}

/// The credentials record of a process that has `now` once it is in `map`
/// with every capability there, as Linux's `unshare(CLONE_NEWUSER)` and
/// `setns` give: the name it acts for stays.
///
/// # Errors
///
/// no_memory.
pub fn entering(now: &credentials::Credentials, map: &UserMapRef) -> Result<CredentialsRef> {
    let inside = Inside { map: map.clone(), credentials: Credentials::ROOT };
    credentials::Credentials::record(now.identity.clone(), Some(inside))
}

/// Puts `process`, which runs, in the map `map` with every capability in
/// it, as Linux's `unshare(CLONE_NEWUSER)` does: its credentials record is
/// replaced whole ([`entering`]).
///
/// # Errors
///
/// ENOMEM.
pub fn enter(process: &ProcessObject, map: &UserMapRef) -> core::result::Result<(), i32> {
    loop {
        let now = process.credentials();
        let new = entering(&now, map).map_err(|_| ENOMEM)?;
        if process.replace_credentials(&now, new).is_ok() {
            return Ok(());
        }
    }
}

/// Serializes the writes that set what a map has (`uid_map`, `gid_map`,
/// `setgroups`), as Linux's `userns_state_mutex` does: each decides on what
/// the others have set.
static WRITES: SpinLock<()> = SpinLock::new(());

/// The checks Linux makes of a write to the map file of `which` kind of
/// the map `map` before it reads what is written (`map_write` and
/// `proc_uid_map_write`): a process with `credentials` is in the map or in
/// its parent; the map is one a program made, with no ranges of that kind
/// yet; and the process has CAP_SYS_ADMIN over it.
///
/// # Errors
///
/// EPERM.
pub fn writable(
    credentials: &credentials::Credentials,
    map: &UserMapRef,
    which: Which,
) -> core::result::Result<(), i32> {
    let own = credentials.inside.as_ref().map(|inside| &inside.map);
    let is = |other: Option<&UserMapRef>| match (own, other) {
        (None, None) => true,
        (Some(a), Some(b)) => KArc::ptr_eq(a, b),
        _ => false,
    };
    let near = is(Some(map)) || is(map.parent.as_ref());
    if !map.pending
        || !near
        || !which.of(map).is_empty()
        || !capable(credentials, Some(map), CAP_SYS_ADMIN)
    {
        return Err(EPERM);
    }
    Ok(())
}

/// Sets the ranges `lines` of `which` kind of `map`, written by a process
/// with the credentials `writer` to a file that one with `opener` opened
/// ([`writable`] has said that both may write): each outside range lies
/// within one of the parent's inside ranges (EPERM if not), and the ids are
/// allowed by Linux's `new_idmap_permitted` ([`idmap::permitted`]). Any ids
/// need the capability of both, and the one id allowed without it is the
/// opener's: a privileged program that writes to a descriptor it was given
/// maps no more than the giver may.
/// A map made below another holds the lines composed through the parent's
/// ranges, which are machine ids already ([`idmap::compose`]), and keeps
/// them as written for its files ([`UserMap::written`]).
///
/// # Errors
///
/// EPERM; EINVAL for lines the map refuses, which [`idmap::parse`]
/// never gives; ENOMEM.
pub fn set_ranges(
    writer: &credentials::Credentials,
    opener: &credentials::Credentials,
    map: &UserMapRef,
    which: Which,
    lines: &[Extent],
) -> core::result::Result<(), i32> {
    let mut ranges = mem::vec_with_capacity(lines.len()).map_err(|_| ENOMEM)?;
    for line in lines {
        let outside = match &map.parent {
            None => line.outside,
            Some(parent) => {
                idmap::compose(which.of(parent).iter().map(extent), line).ok_or(EPERM)?
            }
        };
        let range = IdRange { inside: line.inside, outside, count: line.count };
        mem::push(&mut ranges, range).map_err(|_| ENOMEM)?;
    }
    let mut written: KVec<IdRange> = mem::vec();
    if map.parent.is_some() {
        written = mem::vec_with_capacity(lines.len()).map_err(|_| ENOMEM)?;
        for line in lines {
            let range = IdRange { inside: line.inside, outside: line.outside, count: line.count };
            mem::push(&mut written, range).map_err(|_| ENOMEM)?;
        }
        // In the order the map keeps its own, by inside id.
        written.sort_unstable_by_key(|range| range.inside);
    }
    let group = which == Which::Groups;
    let _writing = WRITES.lock();
    let setid = |who| capable(who, map.parent.as_ref(), which.setid());
    let writer = Writer {
        privileged: setid(writer) && setid(opener),
        maker: opener.identity.user == map.map.owner,
        own_id: opener_id(opener, map, group),
        groups_denied: map.setgroups_denied(),
    };
    idmap::permitted(lines, group, &writer)?;
    let set = match which {
        Which::Users => map.map.set_users(ranges),
        Which::Groups => map.map.set_groups(ranges),
    };
    set.map_err(|error| match error {
        radix_vfs::Error::NotPermitted => EPERM,
        radix_vfs::Error::NoMemory => ENOMEM,
        _ => EINVAL,
    })?;
    if map.parent.is_some() {
        let cell = match which {
            Which::Users => &map.written.users,
            Which::Groups => &map.written.groups,
        };
        // Set once, as the ranges are, under the same lock.
        let _ = cell.set(written);
    }
    Ok(())
}

/// The own effective user (group for `group`) of the opener of a map file, in
/// the ids of the map's parent, which `new_idmap_permitted` compares the one
/// id mapped without the capability with: for an opener in the parent, its
/// own effective id there (the person it acts for outside every map); for
/// one in the map itself, the one that made it, whose it still is.
fn opener_id(credentials: &credentials::Credentials, map: &UserMapRef, group: bool) -> u32 {
    match &credentials.inside {
        Some(inside) if KArc::ptr_eq(&inside.map, map) => {
            if group {
                map.maker.1
            } else {
                map.maker.0
            }
        }
        Some(inside) if group => inside.credentials.effective_group,
        Some(inside) => inside.credentials.effective_user,
        None if group => credentials.identity.group,
        None => credentials.identity.user,
    }
}

/// Writes `allow` (true) or `deny` to the map's `setgroups`, as Linux's
/// `proc_setgroups_write` does once the text is read: `allow` after `deny`
/// is refused, and so is `deny` once the groups are set.
///
/// # Errors
///
/// EPERM.
pub fn set_setgroups(map: &UserMap, allow: bool) -> core::result::Result<(), i32> {
    let _writing = WRITES.lock();
    if !map.pending {
        return Err(EPERM);
    }
    if allow {
        if map.setgroups_denied() {
            return Err(EPERM);
        }
    } else if !map.map.groups().is_empty() {
        return Err(EPERM);
    } else {
        map.setgroups_denied.store(true, Ordering::Release);
    }
    Ok(())
}

/// radix-user-map(2)'s `set_ranges`: sets the ranges of the pending map
/// `cap` designates from the caller's buffers, by the rules of a write to
/// its `uid_map` and `gid_map`, the caller being the writer.
#[inline(never)]
fn set_ranges_method(
    user: &UserRef,
    cap: &Capability,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    cap.check(ObjectKind::UserMap, Rights::WRITE).map_err(cap_error)?;
    let a = SetRangesArgs::decode(args)?;
    let map = map_of(cap)?;
    if !map.pending {
        return Err(error(Kernel::WrongKind));
    }
    let lines =
        |buffer| read_triples(buffer, |inside, outside, count| Extent { inside, outside, count });
    let users = lines(a.users)?;
    let groups = lines(a.groups)?;
    if users.is_empty() && groups.is_empty() {
        return Err(error(Kernel::InvalidArgument));
    }
    for (which, lines) in [(Which::Users, &users), (Which::Groups, &groups)] {
        if lines.is_empty() {
            continue;
        }
        // Lines the text of a map file would not give are Linux's EINVAL.
        if !idmap::valid(lines) {
            return Err(error(Kernel::InvalidArgument));
        }
        let caller = user.process.credentials();
        writable(&caller, &map, which).map_err(refusal)?;
        set_ranges(&caller, &caller, &map, which, lines).map_err(refusal)?;
    }
    answer(label, 0, [0; 8])
}

/// The error of the call that an errno of a write to a map stands for.
fn refusal(errno: i32) -> radix_abi::Status {
    error(match errno {
        EPERM => Kernel::NotPermitted,
        ENOMEM => Kernel::NoMemory,
        _ => Kernel::InvalidArgument,
    })
}

/// A method of the user map capability `cap`.
#[inline(never)]
pub fn method(user: &UserRef, cap: &Capability, label: u32, args: &[u64; 8]) -> Result<Answer> {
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
        abi::SET_RANGES => set_ranges_method(user, cap, label, args),
        abi::LOOK => {
            cap.check(ObjectKind::UserMap, Rights::READ).map_err(cap_error)?;
            let a = LookArgs::decode(args)?;
            answer(label, LookResults::WORDS, look(&map_of(cap)?, a.from, a.at)?.encode())
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// The process numbered `machine`, which may have ended and wait for its
/// parent.
fn process_numbered(machine: u64) -> Option<ProcessRef> {
    objects::process_by_number(machine).or_else(|| super::posix::member(machine))
}

/// `look`: the effective ids of process `at` as `map` has them, and whether
/// process `from` may look into it.
///
/// # Errors
///
/// no_such_process if `at` has gone, or `map` numbers none of its ids.
fn look(map: &UserMapRef, from: u64, at: u64) -> Result<LookResults> {
    let gone = error(Kernel::NoSuchProcess);
    let to = process_numbered(at).ok_or(gone)?;
    let credentials = to.credentials();
    let inside = credentials.inside.as_ref().ok_or(gone)?;
    let held = &inside.credentials;
    let (user, group) = if KArc::ptr_eq(&inside.map, map) {
        (Some(held.effective_user), Some(held.effective_group))
    } else if inside.map.id_space() == map.id_space() {
        let theirs = &inside.map.map;
        (
            theirs.outside_user(held.effective_user).and_then(|id| map.map.lift_user(id)),
            theirs.outside_group(held.effective_group).and_then(|id| map.map.lift_group(id)),
        )
    } else {
        return Err(gone);
    };
    Ok(LookResults {
        user: user.unwrap_or(OVERFLOW_ID),
        group: group.unwrap_or(OVERFLOW_ID),
        may_look: from == at || process_numbered(from).is_some_and(|from| may_look(&from, &to)),
    })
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
