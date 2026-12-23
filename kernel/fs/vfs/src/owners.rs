// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Owner records and the mapped gate (ADR 0632): the owners and modes a
//! container's files show, and the second check made against them.
//!
//! Every id inside a container is, in truth, the person who runs it. A
//! directory capability given a user map (radix-directory(2)'s
//! `map_owners`) acts for the person, and the second gate ([`Who::check`]
//! and the rest) sees the person's name and the files' real owners and
//! modes, as for any capability: a container never reaches what the
//! person cannot. Each file reached through it shows what its record
//! says, the attribute [`RECORD`] in containers/storage's format
//! ([`OwnerRecord`]), or with none its real owner and group as the map
//! shows them ([`IdMap::user_inside`]) and its real mode. A call that
//! passed the gate is checked again against what the file shows, with
//! the caller's credentials inside the map ([`InsideWho`]), as Linux's
//! `generic_permission` checks a process in a user namespace: the
//! mapped gate, which only ever narrows. A caller in a map made below
//! the capability's is who its own ids stand for in the capability's, by
//! the machine ids both maps' ranges are in ([`InsideWho::nested`]): it
//! owns what its ids stand for, its capabilities count only over files it
//! has ids for, it sees owners and groups by its own ids
//! ([`InsideWho::seen`]), and names the ids it asks `chown` for by them
//! ([`InsideWho::lowered`]). A caller in a map it made below the machine's,
//! through a capability that carries no map, sees the real ids by its own
//! ([`lift_real`]) and names them by its own ([`lower_real`]), and the real
//! gate decides what it may do.
//!
//! A change of owner, group or mode through such a capability
//! ([`set_access`]) writes the record and never the real owner, and sets
//! the real mode to [`forced_mode`], which keeps the person able to read
//! and write the file whatever the container asks. A node made through
//! one gets a record of the caller's inside ids
//! ([`crate::mount::made_with`]). Through such a capability the record's
//! own attribute is hidden ([`crate::attributes`]).
//!
//! A change of a file's contents through such a capability takes the
//! set-ID bits off its record, and the file's `security.capability` away
//! ([`remove_privileges`]), as Linux's `file_remove_privs` does: who may
//! write a program does not write one that runs as its owner.
//!
//! Filesystems that read records from a disk keep the last one in an
//! [`OwnerCell`], which a change of the attribute forgets. A record that
//! does not parse shows the real values, and the cell tells the function
//! [`set_bad_record`] registered, once: the kernel logs it as `Files: the
//! owner record of node N does not parse`. To see a record as it is,
//! read the attribute through a capability without the map. The boot
//! test `posix` covers this (`userspace/posix/users.c`).

use core::fmt::{self, Write};
use core::sync::atomic::{AtomicU64, Ordering};

use radix_sync::{Mutex, Once, SpinLock};

use crate::mem::KVec;
use crate::{Access, AccessChange, Error, Kind, Node, Result, Setting, Who, mode, want};

/// The attribute that keeps a node's owner record, as containers/storage
/// names it.
pub const RECORD: &[u8] = b"user.containers.override_stat";

/// The attribute that keeps the capabilities a program runs with, as
/// Linux names it.
pub const CAPABILITY: &[u8] = b"security.capability";

/// The id a file shows for an owner or group the map gives no inside id:
/// Linux's overflow id.
pub const OVERFLOW_ID: u32 = 65534;

/// An owner or group the map gives no inside id, as the mapped gate's
/// checks hold it ([`InsideWho`], [`InsideWho::checked`]): Linux's invalid
/// id, `(uid_t)-1`, which no map holds ([`IdMap::new`]), and which shows
/// as [`OVERFLOW_ID`]. It matches no owner and no group, as Linux's
/// unmapped ids match nothing; an inside id of 65534 that a map gives is a
/// real owner and group like any other.
pub const UNMAPPED: u32 = u32::MAX;

/// The most ranges of users, or of groups, a map has: Linux's limit.
pub const RANGES_MAX: usize = 340;

/// The longest record [`OwnerRecord::format`] writes: two ids, a mode
/// and a device's type with its numbers.
pub const RECORD_MAX: usize = 64;

/// Linux's capabilities that the mapped gate looks at, as bit numbers of
/// a capability set (capabilities(7)).
pub mod capability {
    /// Change a file's owner and group as it likes.
    pub const CHOWN: u32 = 0;
    /// Pass every check of a file's read, write and execute bits, but
    /// executing a file that no execute bit lets anyone run.
    pub const DAC_OVERRIDE: u32 = 1;
    /// Pass every check of a file's read bits, and a directory's read and
    /// search bits.
    pub const DAC_READ_SEARCH: u32 = 2;
    /// Do what only a file's owner may: change its mode and times.
    pub const FOWNER: u32 = 3;
    /// Keep a file's set-group-ID bit when its group is not one of the
    /// caller's.
    pub const FSETID: u32 = 4;
}

/// What a node's record says it is and who it belongs to, in
/// containers/storage's format: `uid:gid:mode:type`, decimal ids, the
/// mode in octal with the set-user-ID, set-group-ID and sticky bits, and
/// the type `file`, `dir`, `symlink`, `pipe`, `socket`, `block-MAJ-MIN`
/// or `char-MAJ-MIN`. The type may be left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnerRecord {
    /// The user it shows as its owner.
    pub uid: u32,
    /// The group it shows.
    pub gid: u32,
    /// The mode it shows, [`mode::ALL`] at most.
    pub mode: u16,
    /// What it shows it is; `None` for a record of three parts, whose
    /// node shows its own kind.
    pub kind: Option<Kind>,
    /// A device's major number.
    pub major: u32,
    /// A device's minor number.
    pub minor: u32,
}

impl OwnerRecord {
    /// The record `value` holds, if it parses as containers/storage's
    /// `parseOverrideXattr` takes it: at least three parts separated by
    /// `:`, of which only the first four are read; a type is known by how
    /// it starts, and a device's numbers come after two `-`.
    pub fn parse(value: &[u8]) -> Option<OwnerRecord> {
        let text = core::str::from_utf8(value).ok()?;
        let mut parts = text.split(':');
        let uid = number(parts.next()?, 10)?;
        let gid = number(parts.next()?, 10)?;
        // Bits past the permissions and set-ID bits are taken and dropped,
        // as containers/storage drops them.
        let mode = (number(parts.next()?, 8)? & u32::from(mode::ALL)) as u16;
        let (kind, major, minor) = match parts.next() {
            None => (None, 0, 0),
            Some(kind) => {
                let (kind, major, minor) = parse_kind(kind)?;
                (Some(kind), major, minor)
            }
        };
        Some(OwnerRecord { uid, gid, mode, kind, major, minor })
    }

    /// Writes the record to `out` as containers/storage's
    /// `FormatContainersOverrideXattrDevice` does, `%d:%d:%04o:%s`, and
    /// gives its length. A record of no kind is written in three parts.
    pub fn format(&self, out: &mut [u8; RECORD_MAX]) -> usize {
        let mut text = Text { bytes: out, len: 0 };
        // A record is at most 54 bytes, which RECORD_MAX holds.
        let _ = write!(text, "{}:{}:{:04o}", self.uid, self.gid, self.mode);
        let _ = match self.kind {
            None => Ok(()),
            Some(Kind::File) => text.write_str(":file"),
            Some(Kind::Directory) => text.write_str(":dir"),
            Some(Kind::Symlink) => text.write_str(":symlink"),
            Some(Kind::Pipe) => text.write_str(":pipe"),
            Some(Kind::Socket) => text.write_str(":socket"),
            Some(Kind::BlockDevice) => write!(text, ":block-{}-{}", self.major, self.minor),
            Some(Kind::CharDevice) => write!(text, ":char-{}-{}", self.major, self.minor),
        };
        text.len
    }

    /// The owner, group and mode it shows.
    pub fn access(&self) -> Access {
        Access { owner: self.uid, group: self.gid, mode: self.mode }
    }
}

/// The unsigned 32-bit number `text` holds in `radix`, digits alone, as
/// Go's `strconv.ParseUint(text, radix, 32)` reads it.
fn number(text: &str, radix: u32) -> Option<u32> {
    if text.is_empty() || !text.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    u32::from_str_radix(text, radix).ok()
}

/// The kind a record's type names, with a device's numbers.
fn parse_kind(text: &str) -> Option<(Kind, u32, u32)> {
    let simple = [
        ("file", Kind::File),
        ("dir", Kind::Directory),
        ("symlink", Kind::Symlink),
        ("pipe", Kind::Pipe),
        ("socket", Kind::Socket),
    ];
    if let Some(&(_, kind)) = simple.iter().find(|(name, _)| text.starts_with(name)) {
        return Some((kind, 0, 0));
    }
    let kind = if text.starts_with("block") {
        Kind::BlockDevice
    } else if text.starts_with("char") {
        Kind::CharDevice
    } else {
        return None;
    };
    // `block-MAJ-MIN`; parts past the third are left for later formats.
    let mut parts = text.split('-');
    if !matches!(parts.next(), Some("block" | "char")) {
        return None;
    }
    let major = number(parts.next()?, 10)?;
    let minor = number(parts.next()?, 10)?;
    Some((kind, major, minor))
}

/// [`OwnerRecord::format`]'s place to write.
struct Text<'a> {
    bytes: &'a mut [u8; RECORD_MAX],
    len: usize,
}

impl Write for Text<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len + s.len();
        let room = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        room.copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// A range of a user map: `count` ids from `inside`, which stand for as
/// many from `outside`, as a line of Linux's `uid_map` has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdRange {
    /// The first id inside.
    pub inside: u32,
    /// The first id outside, which is shown and checked against nothing.
    pub outside: u32,
    /// How many.
    pub count: u32,
}

impl IdRange {
    /// Whether `id` is one of its inside ids.
    fn holds(&self, id: u32) -> bool {
        id.checked_sub(self.inside).is_some_and(|at| at < self.count)
    }

    /// The inside id of outside id `id`, if it is one of its.
    fn inside_of(&self, id: u32) -> Option<u32> {
        let at = id.checked_sub(self.outside).filter(|&at| at < self.count)?;
        Some(self.inside + at)
    }

    /// The outside id of inside id `id`, if it is one of its inside ids.
    fn outside_of(&self, id: u32) -> Option<u32> {
        let at = id.checked_sub(self.inside).filter(|&at| at < self.count)?;
        Some(self.outside + at)
    }
}

/// The ranges of one kind of id of a map: the ones it was made with, or,
/// for a map made pending ([`IdMap::pending`]), those set once after.
struct Ranges(Once<KVec<IdRange>>);

impl Ranges {
    /// Ranges not set yet.
    const fn pending() -> Ranges {
        Ranges(Once::new())
    }

    /// Ranges already set to `ranges`.
    fn set_to(ranges: KVec<IdRange>) -> Ranges {
        let made = Ranges::pending();
        // A cell nobody has seen yet takes its value.
        let _ = made.0.set(ranges);
        made
    }

    /// The ranges, none until they are set.
    fn get(&self) -> &[IdRange] {
        self.0.get().map_or(&[][..], |ranges| &ranges[..])
    }

    /// Sets them, once, sorted and checked as [`IdMap::new`] says.
    fn set(&self, mut ranges: KVec<IdRange>) -> Result<()> {
        if ranges.is_empty() {
            return Err(Error::InvalidArgument);
        }
        sort_ranges(&mut ranges)?;
        self.0.set(ranges).map(drop).map_err(|_| Error::NotPermitted)
    }
}

impl fmt::Debug for Ranges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.get()).finish()
    }
}

impl PartialEq for Ranges {
    fn eq(&self, other: &Ranges) -> bool {
        self.get() == other.get()
    }
}

impl Eq for Ranges {}

/// The ranges of a user map (radix-user-map(2)): the user and group ids a
/// container shows, all of which stand for the one real user who made it.
#[derive(Debug, PartialEq, Eq)]
pub struct IdMap {
    users: Ranges,
    groups: Ranges,
    /// The real user who made it, whom every inside id is.
    pub owner: u32,
    /// That user's real group.
    pub owner_group: u32,
}

impl IdMap {
    /// The map of the ranges `users` and `groups`, in any order, made by
    /// real user `owner` of group `owner_group`. Fails with
    /// [`Error::InvalidArgument`] for no range of users, more than
    /// [`RANGES_MAX`] of either, a count of 0, a range that reaches
    /// 2^32 - 1 inside or outside (Linux's invalid id, which no map
    /// holds), or ranges that overlap inside, as Linux refuses such a
    /// `uid_map`.
    pub fn new(
        mut users: KVec<IdRange>,
        mut groups: KVec<IdRange>,
        owner: u32,
        owner_group: u32,
    ) -> Result<IdMap> {
        if users.is_empty() {
            return Err(Error::InvalidArgument);
        }
        sort_ranges(&mut users)?;
        sort_ranges(&mut groups)?;
        Ok(IdMap {
            users: Ranges::set_to(users),
            groups: Ranges::set_to(groups),
            owner,
            owner_group,
        })
    }

    /// A map of no ranges yet, made by real user `owner` of group
    /// `owner_group`, as a Linux program's `unshare(CLONE_NEWUSER)` makes
    /// one: it holds no id, and every id shows as [`OVERFLOW_ID`], until
    /// [`IdMap::set_users`] and [`IdMap::set_groups`] have set its ranges,
    /// each once.
    pub const fn pending(owner: u32, owner_group: u32) -> IdMap {
        IdMap { users: Ranges::pending(), groups: Ranges::pending(), owner, owner_group }
    }

    /// Sets the ranges of users, which a pending map has none of.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for no range, or ranges [`IdMap::new`]
    /// refuses; [`Error::NotPermitted`] if they are set already.
    pub fn set_users(&self, users: KVec<IdRange>) -> Result<()> {
        self.users.set(users)
    }

    /// Sets the ranges of groups, as [`IdMap::set_users`] sets the users'.
    ///
    /// # Errors
    ///
    /// As [`IdMap::set_users`].
    pub fn set_groups(&self, groups: KVec<IdRange>) -> Result<()> {
        self.groups.set(groups)
    }

    /// Its ranges of users, by their inside ids; none while a pending map
    /// has none.
    pub fn users(&self) -> &[IdRange] {
        self.users.get()
    }

    /// Its ranges of groups, by their inside ids.
    pub fn groups(&self) -> &[IdRange] {
        self.groups.get()
    }

    /// Whether `id` is one of its inside users.
    pub fn has_user(&self, id: u32) -> bool {
        self.users().iter().any(|range| range.holds(id))
    }

    /// Whether `id` is one of its inside groups.
    pub fn has_group(&self, id: u32) -> bool {
        self.groups().iter().any(|range| range.holds(id))
    }

    /// The inside id of real user `real`: for the map's maker, the inside
    /// id whose outside id is theirs, and for anyone else, or a maker the
    /// map gives none, none.
    pub fn user_of(&self, real: u32) -> Option<u32> {
        if real != self.owner {
            return None;
        }
        self.users().iter().find_map(|range| range.inside_of(real))
    }

    /// The inside group of real group `real`, as [`IdMap::user_of`] for
    /// the maker's group.
    pub fn group_of(&self, real: u32) -> Option<u32> {
        if real != self.owner_group {
            return None;
        }
        self.groups().iter().find_map(|range| range.inside_of(real))
    }

    /// The outside id of inside user `id`: for a map made below another,
    /// the machine id it stands for, as the ranges are composed. `None` if
    /// the map holds no such id, or if its outside id is another's too
    /// ([`IdMap::lift_user`]).
    pub fn outside_user(&self, id: u32) -> Option<u32> {
        let outside = self.users().iter().find_map(|range| range.outside_of(id))?;
        (self.lift_user(outside) == Some(id)).then_some(outside)
    }

    /// The outside id of inside group `id`, as [`IdMap::outside_user`].
    pub fn outside_group(&self, id: u32) -> Option<u32> {
        let outside = self.groups().iter().find_map(|range| range.outside_of(id))?;
        (self.lift_group(outside) == Some(id)).then_some(outside)
    }

    /// The inside user that outside id `outside` is, whoever made the map
    /// (unlike [`IdMap::user_of`]): the inside id of the one range that
    /// holds it. `None` if no range does, or if more than one does, as
    /// Linux's `from_kuid` has no id for what its lines give twice, which
    /// it never lets a map do: no id is then taken for another.
    pub fn lift_user(&self, outside: u32) -> Option<u32> {
        lifted(self.users(), outside)
    }

    /// The inside group that outside id `outside` is, as
    /// [`IdMap::lift_user`].
    pub fn lift_group(&self, outside: u32) -> Option<u32> {
        lifted(self.groups(), outside)
    }

    /// The inside id a file owned by real user `real` shows: its
    /// [`IdMap::user_of`], or [`OVERFLOW_ID`] if it has none.
    pub fn user_inside(&self, real: u32) -> u32 {
        self.user_of(real).unwrap_or(OVERFLOW_ID)
    }

    /// The inside group a file of real group `real` shows, as
    /// [`IdMap::user_inside`] for the maker's group.
    pub fn group_inside(&self, real: u32) -> u32 {
        self.group_of(real).unwrap_or(OVERFLOW_ID)
    }

    /// What a node with real access `real` and no record shows: its owner
    /// and group mapped back, and its real mode.
    pub fn shown(&self, real: Access) -> Access {
        Access {
            owner: self.user_inside(real.owner),
            group: self.group_inside(real.group),
            mode: real.mode,
        }
    }

    /// [`IdMap::shown`] as the mapped gate checks it: an owner or group the
    /// map gives no inside id is [`UNMAPPED`].
    pub fn checked(&self, real: Access) -> Access {
        Access {
            owner: self.user_of(real.owner).unwrap_or(UNMAPPED),
            group: self.group_of(real.group).unwrap_or(UNMAPPED),
            mode: real.mode,
        }
    }
}

/// The inside id of the one of `ranges` that holds outside id `outside`:
/// [`IdMap::lift_user`].
fn lifted(ranges: &[IdRange], outside: u32) -> Option<u32> {
    let mut holding = ranges.iter().filter_map(|range| range.inside_of(outside));
    let id = holding.next()?;
    if holding.next().is_some() { None } else { Some(id) }
}

/// How `id`, an owner or group the mapped gate holds, shows: [`UNMAPPED`]
/// as [`OVERFLOW_ID`].
fn shown_id(id: u32) -> u32 {
    if id == UNMAPPED { OVERFLOW_ID } else { id }
}

/// Sorts `ranges` by their inside ids and checks them as [`IdMap::new`]
/// says.
fn sort_ranges(ranges: &mut [IdRange]) -> Result<()> {
    let past_end = |first: u32, count: u32| u64::from(first) + u64::from(count) >= 1 << 32;
    if ranges.len() > RANGES_MAX
        || ranges
            .iter()
            .any(|r| r.count == 0 || past_end(r.inside, r.count) || past_end(r.outside, r.count))
    {
        return Err(Error::InvalidArgument);
    }
    ranges.sort_unstable_by_key(|range| range.inside);
    let overlap = ranges.windows(2).any(|pair| {
        u64::from(pair[0].inside) + u64::from(pair[0].count) > u64::from(pair[1].inside)
    });
    if overlap { Err(Error::InvalidArgument) } else { Ok(()) }
}

/// Who a call through a mapped capability acts for inside its map: the
/// caller's file-system user and group there, its other groups and its
/// effective capabilities, copied for the call, and the map. A process in
/// no map acts as [`InsideWho::outside`] has it, and one in a map made
/// below the capability's as [`InsideWho::nested`] has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsideWho<'a> {
    /// The map the capability carries.
    pub map: &'a IdMap,
    /// The file-system user, as `map` numbers it; [`UNMAPPED`] if `map`
    /// gives it none.
    pub user: u32,
    /// The file-system group, as `map` numbers it; [`UNMAPPED`] if `map`
    /// gives it none.
    pub group: u32,
    /// The other groups: `map`'s ids, or, for a caller below it (`within`),
    /// the ids of its own map, which [`InsideWho::in_group`] puts in
    /// `map`'s before it compares.
    pub groups: &'a [u32],
    /// The effective capabilities, a bit for each of [`capability`]'s.
    pub capabilities: u64,
    /// The caller's own map, if it lies below `map`: its capabilities count
    /// only over what it has ids for, and the owners and groups it sees and
    /// names are its.
    pub within: Option<&'a IdMap>,
}

impl<'a> InsideWho<'a> {
    /// Who a caller in no user map, of real user `user` and group `group`,
    /// acts for through a capability with `map`, as Linux has a caller
    /// outside a user namespace use an idmapped mount: the inside ids the
    /// map gives its real ones (the maker's own, and [`UNMAPPED`] for
    /// anyone else), with no other groups and no capabilities inside.
    pub fn outside(map: &'a IdMap, user: u32, group: u32) -> InsideWho<'a> {
        InsideWho {
            map,
            user: map.user_of(user).unwrap_or(UNMAPPED),
            group: map.group_of(group).unwrap_or(UNMAPPED),
            groups: &[],
            capabilities: 0,
            within: None,
        }
    }

    /// Who a caller in `within`, a map made below `map` (whose ranges are
    /// in machine ids), acts for through a capability with `map`, as Linux
    /// compares kernel ids: the file-system user `user` and group `group`
    /// it has in `within` are made into machine ids by `within`'s ranges
    /// and into `map`'s ids by `map`'s, [`UNMAPPED`] if either gives none.
    /// Its other groups, `groups`, are its own ids, which
    /// [`InsideWho::in_group`] has go the same way, and its effective
    /// capabilities, `capabilities`, count only over files `within` has ids
    /// for ([`InsideWho::capable_over`]).
    pub fn nested(
        map: &'a IdMap,
        within: &'a IdMap,
        user: u32,
        group: u32,
        groups: &'a [u32],
        capabilities: u64,
    ) -> InsideWho<'a> {
        InsideWho {
            map,
            user: within.outside_user(user).and_then(|id| map.lift_user(id)).unwrap_or(UNMAPPED),
            group: within
                .outside_group(group)
                .and_then(|id| map.lift_group(id))
                .unwrap_or(UNMAPPED),
            groups,
            capabilities,
            within: Some(within),
        }
    }

    /// Whether it is the owner `owner`, as [`InsideWho::checked`] holds
    /// it. [`UNMAPPED`] matches no one, as Linux's unmapped ids match
    /// nothing: a caller the map gives no inside id owns no file, and a
    /// file whose owner it gives none is no caller's.
    fn is_owner(&self, owner: u32) -> bool {
        owner == self.user && owner != UNMAPPED
    }

    /// Whether it is in `group`, an id of `map`; never in [`UNMAPPED`], as
    /// [`InsideWho::is_owner`] has it for owners. One of the other groups of
    /// a caller below `map` is the group it has in `map` if its own map and
    /// `map` stand for it by the same machine id.
    pub fn in_group(&self, group: u32) -> bool {
        if group == UNMAPPED {
            return false;
        }
        if self.group == group {
            return true;
        }
        match self.within {
            None => self.groups.contains(&group),
            Some(within) => {
                let own = self.seen_group(within, group);
                own.is_some_and(|own| self.groups.contains(&own))
            }
        }
    }

    /// Whether it has capability `bit` over a node that shows `access`:
    /// it has it, and the map it has it in holds the node's owner and
    /// group, as Linux's `capable_wrt_inode_uidgid` has it with the
    /// capability in the caller's own user namespace. A caller in `map`
    /// needs `map` to hold them; one below it, its own map to have ids for
    /// what `map` gives them (`map` to machine ids, its own from them). A
    /// file whose owner or group that map gives no id is no one's to
    /// override.
    fn capable_over(&self, access: Access, bit: u32) -> bool {
        self.capabilities & (1 << bit) != 0
            && match self.within {
                None => self.map.has_user(access.owner) && self.map.has_group(access.group),
                Some(within) => {
                    self.seen_user(within, access.owner).is_some()
                        && self.seen_group(within, access.group).is_some()
                }
            }
    }

    /// The id user `id` of `map` is in `within`, a map made below it: `map`
    /// makes it a machine id and `within` an id of its own.
    fn seen_user(&self, within: &IdMap, id: u32) -> Option<u32> {
        within.lift_user(self.map.outside_user(id)?)
    }

    /// The id group `id` of `map` is in `within`, as [`InsideWho::seen_user`].
    fn seen_group(&self, within: &IdMap, id: u32) -> Option<u32> {
        within.lift_group(self.map.outside_group(id)?)
    }

    /// What `node` shows through the map: its record's owner, group and
    /// mode, or its real ones mapped back.
    pub fn shown(&self, node: &dyn Node) -> Access {
        match node.owner_record() {
            Some(record) => record.access(),
            None => self.map.shown(node.access()),
        }
    }

    /// [`InsideWho::shown`] as its checks take it: an owner or group the
    /// map gives no inside id is [`UNMAPPED`], and a record's ids are as
    /// it says, 65534 among them.
    pub fn checked(&self, node: &dyn Node) -> Access {
        match node.owner_record() {
            Some(record) => record.access(),
            None => self.map.checked(node.access()),
        }
    }

    /// What `stat` shows the caller of `node`: [`InsideWho::shown`], and
    /// for a caller below `map`, its owner and group as the caller's own
    /// map numbers them, [`OVERFLOW_ID`] for one it has no id for, as
    /// Linux's `from_kuid_munged` in the caller's user namespace has it.
    pub fn seen(&self, node: &dyn Node) -> Access {
        let Some(within) = self.within else { return self.shown(node) };
        let access = self.checked(node);
        Access {
            owner: self.seen_user(within, access.owner).unwrap_or(OVERFLOW_ID),
            group: self.seen_group(within, access.group).unwrap_or(OVERFLOW_ID),
            mode: access.mode,
        }
    }

    /// `change`, which names ids as the caller's own map numbers them, as
    /// `map` numbers them, which is what a record keeps: for a caller
    /// below `map`, each id is made a machine id by its own map and an id
    /// of `map` by `map`'s ranges, as Linux's `make_kuid` and the record's
    /// ids have it.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] for an id that either map gives none, as
    /// Linux's chown(2) has it for an id it cannot map.
    pub fn lowered(&self, change: AccessChange) -> Result<AccessChange> {
        let Some(within) = self.within else { return Ok(change) };
        let user = |id: u32| {
            within
                .outside_user(id)
                .and_then(|id| self.map.lift_user(id))
                .ok_or(Error::InvalidArgument)
        };
        let group = |id: u32| {
            within
                .outside_group(id)
                .and_then(|id| self.map.lift_group(id))
                .ok_or(Error::InvalidArgument)
        };
        Ok(AccessChange {
            owner: change.owner.map(user).transpose()?,
            group: change.group.map(group).transpose()?,
            ..change
        })
    }

    /// Whether it may do `want` to a node of `kind` that shows `access`,
    /// as Linux's `generic_permission` without access lists: the owner's
    /// bits if it owns the node, else the group's if it is in the node's
    /// group, else the others'; then CAP_DAC_READ_SEARCH for reading a
    /// file, or reading and searching a directory, and CAP_DAC_OVERRIDE
    /// for anything but running a file that no execute bit lets anyone
    /// run.
    pub fn may(&self, access: Access, kind: Kind, want: u16) -> bool {
        let shift = if self.is_owner(access.owner) {
            6
        } else if self.in_group(access.group) {
            3
        } else {
            0
        };
        if (access.mode >> shift) & want == want {
            return true;
        }
        let reads =
            if kind == Kind::Directory { want & want::WRITE == 0 } else { want == want::READ };
        if reads && self.capable_over(access, capability::DAC_READ_SEARCH) {
            return true;
        }
        let runs_unrunnable =
            kind != Kind::Directory && want & want::EXECUTE != 0 && access.mode & 0o111 == 0;
        !runs_unrunnable && self.capable_over(access, capability::DAC_OVERRIDE)
    }

    /// [`InsideWho::may`] for `node`, as it shows, failing with
    /// [`Error::Denied`].
    pub fn check(&self, node: &dyn Node, want: u16) -> Result<()> {
        if self.may(self.checked(node), node.kind(), want) { Ok(()) } else { Err(Error::Denied) }
    }

    /// Whether it owns a node that shows `access`, or has CAP_FOWNER over
    /// it: who may change its mode and times, as Linux's
    /// `inode_owner_or_capable`.
    pub fn owns(&self, access: Access) -> bool {
        self.is_owner(access.owner) || self.capable_over(access, capability::FOWNER)
    }

    /// The part of `change` to a node that shows `access` that it may
    /// make, as Linux's `chown_ok`, `chgrp_ok` and `setattr_prepare` have
    /// it with the capabilities: [`Error::InvalidArgument`] for an owner
    /// or group the map does not hold, as Linux refuses an id it cannot
    /// map; [`Error::NotPermitted`] for a new owner without CAP_CHOWN, a
    /// group that is not one of its without it, and a mode change, or a
    /// chown that takes a set-ID bit away, by one who does not own the
    /// node. A new mode loses its set-group-ID bit unless the node's group
    /// is one of its or it has CAP_FSETID.
    pub fn may_change(&self, access: Access, change: AccessChange) -> Result<AccessChange> {
        let held = change.owner.is_none_or(|owner| self.map.has_user(owner))
            && change.group.is_none_or(|group| self.map.has_group(group));
        if !held {
            return Err(Error::InvalidArgument);
        }
        let owner = self.is_owner(access.owner);
        let chown = self.capable_over(access, capability::CHOWN);
        let owns = self.owns(access);
        let refused = change.owner.is_some_and(|new| !(chown || owner && new == access.owner))
            || change.group.is_some_and(|new| {
                !(chown || owner && (new == access.group || self.in_group(new)))
            })
            || (change.mode.is_some() && !owns)
            || (!owns && change.apply(access).mode != access.mode);
        if refused {
            return Err(Error::NotPermitted);
        }
        let mut allowed = change;
        if let Some(mode) = &mut allowed.mode
            && !self.in_group(change.group.unwrap_or(access.group))
            && !self.capable_over(access, capability::FSETID)
        {
            *mode &= !mode::SET_GROUP;
        }
        Ok(allowed)
    }

    /// Whether it may set the times of `node`: to times it gives
    /// (`given`) as their owner, and to now as their owner or one who may
    /// write it, as utimensat(2) has it.
    pub fn may_set_times(&self, node: &dyn Node, given: bool) -> Result<()> {
        let access = self.checked(node);
        if self.owns(access) {
            Ok(())
        } else if given {
            Err(Error::NotPermitted)
        } else if self.may(access, node.kind(), want::WRITE) {
            Ok(())
        } else {
            Err(Error::Denied)
        }
    }

    /// Whether it may remove `node` from `dir`, as it shows: in a
    /// directory with the sticky bit, only if it owns the node or the
    /// directory, or has CAP_FOWNER over the node, as Linux's
    /// `__check_sticky`.
    pub fn may_remove(&self, dir: &dyn Node, node: &dyn Node) -> Result<()> {
        let parent = self.checked(dir);
        if parent.mode & mode::STICKY == 0 || self.is_owner(parent.owner) {
            return Ok(());
        }
        let shown = self.checked(node);
        if self.is_owner(shown.owner) || self.capable_over(shown, capability::FOWNER) {
            Ok(())
        } else {
            Err(Error::NotPermitted)
        }
    }

    /// Whether it may make another name for `node`, as Linux's
    /// `may_linkat` with `fs.protected_hardlinks`: it owns the node, or the
    /// node is a regular file it may read and write.
    pub fn may_link(&self, node: &dyn Node) -> Result<()> {
        let access = self.checked(node);
        let kind = node.kind();
        let usable = kind == Kind::File && self.may(access, kind, want::READ | want::WRITE);
        if self.owns(access) || usable { Ok(()) } else { Err(Error::NotPermitted) }
    }

    /// Whether it is the map's maker standing as themselves (ADR 1157):
    /// its file-system user and group are the inside ids the map gives the
    /// maker's real ones, that user is not the map's root, and it acts from
    /// no map below `map`. What it makes is then the maker's own file, as
    /// one made outside: no record, and the mode it asked for. Under
    /// Podman's keep-id the person runs as their own id inside; in a
    /// rootless container's default map the maker is the container's root,
    /// whose files are the container's and keep their records.
    pub fn is_maker(&self) -> bool {
        self.user != 0
            && self.within.is_none()
            && self.map.user_of(self.map.owner) == Some(self.user)
            && self.map.group_of(self.map.owner_group) == Some(self.group)
    }

    /// The record of a node of `kind` it makes in `dir` with the mode
    /// `mode` (its file mode mask already taken away): its own user and
    /// group, or in a directory that shows the set-group-ID bit, the
    /// directory's group, which a directory takes the bit of too, as
    /// Linux's `inode_init_owner` has it.
    pub fn made(&self, dir: &dyn Node, kind: Kind, mode: u16) -> OwnerRecord {
        let parent = self.checked(dir);
        let mut record = OwnerRecord {
            uid: shown_id(self.user),
            gid: shown_id(self.group),
            mode,
            kind: Some(kind),
            major: 0,
            minor: 0,
        };
        if parent.mode & mode::SET_GROUP != 0 {
            record.gid = shown_id(parent.group);
            if kind == Kind::Directory {
                record.mode |= mode::SET_GROUP;
            } else if !self.in_group(parent.group) && !self.capable_over(parent, capability::FSETID)
            {
                record.mode &= !mode::SET_GROUP;
            }
        }
        record
    }
}

/// What a node with real access `real` shows a caller in `map`, a map the
/// caller made below the machine's whose ranges are machine ids, through a
/// capability that carries no map: its real owner and group are machine
/// ids, and the map shows each as its own id, [`OVERFLOW_ID`] for one it
/// has none for, as Linux's `from_kuid_munged` has it for a process in its
/// own user namespace. The mode is as it is, and the checks of the call are
/// the real gate's alone.
pub fn lift_real(map: &IdMap, real: Access) -> Access {
    Access {
        owner: map.lift_user(real.owner).unwrap_or(OVERFLOW_ID),
        group: map.lift_group(real.group).unwrap_or(OVERFLOW_ID),
        mode: real.mode,
    }
}

/// `change`, whose owner and group are ids of `map` (a map the caller made
/// below the machine's, [`lift_real`]), as real ids: what the real gate
/// then checks, and a node then keeps, through a capability that carries no
/// map.
///
/// # Errors
///
/// [`Error::InvalidArgument`] for an id the map holds none for, as Linux's
/// chown(2) has `make_kuid` refuse an id it cannot map.
pub fn lower_real(map: &IdMap, change: AccessChange) -> Result<AccessChange> {
    let user = |id: u32| map.outside_user(id).ok_or(Error::InvalidArgument);
    let group = |id: u32| map.outside_group(id).ok_or(Error::InvalidArgument);
    Ok(AccessChange {
        owner: change.owner.map(user).transpose()?,
        group: change.group.map(group).transpose()?,
        ..change
    })
}

/// The real mode a node of `kind` gets when made, or given mode `mode`,
/// through a mapped capability, as containers/storage's force mask makes
/// it: 0700 for a directory, 0600 for a file, 0700 if `mode` lets anyone
/// execute it, and 0777 for a symbolic link. The person can always read
/// and write what a container makes, and the mode the container asked
/// for is in the record.
pub fn forced_mode(kind: Kind, mode: u16) -> u16 {
    match kind {
        Kind::Directory => 0o700,
        Kind::Symlink => 0o777,
        _ if mode & 0o111 != 0 => 0o700,
        _ => 0o600,
    }
}

/// chown(2) and chmod(2) through a mapped capability, acting for `who`
/// and `inside`: the change is checked against the node's real owner,
/// which must be `who`'s user, as only a file's owner changes what is
/// said of it, then against what it shows ([`InsideWho::may_change`]).
/// It is written to the node's record, and a new mode sets the real mode
/// to [`forced_mode`]'s. The real owner and group never change. A caller
/// below the map names ids of its own map, which are made the map's first
/// ([`InsideWho::lowered`]).
///
/// A chmod by the maker standing as themselves ([`InsideWho::is_maker`])
/// of a node with no record sets the real mode, as a chmod outside does,
/// and the access list's entries follow it (ADR 1157): the maker's own
/// files stay the same files inside and out.
pub fn set_access(
    who: &Who,
    inside: &InsideWho,
    node: &dyn Node,
    change: AccessChange,
) -> Result<()> {
    // A caller below the map names ids of its own, which the record keeps
    // as the map's (Linux makes them kernel ids before anything else).
    let change = inside.lowered(change)?;
    let _changing = changing(node).lock();
    let real = node.access();
    if real.owner != who.user {
        return Err(Error::NotPermitted);
    }
    let record = node.owner_record();
    let shown = record.map_or_else(|| inside.map.shown(real), |record| record.access());
    let checked = record.map_or_else(|| inside.map.checked(real), |record| record.access());
    let allowed = inside.may_change(checked, change)?;
    let kind = node.kind();
    let mode_alone = allowed.owner.is_none() && allowed.group.is_none();
    if record.is_none() && mode_alone && inside.is_maker() {
        let Some(mode) = allowed.mode else { return Ok(()) };
        node.set_access(&AccessChange { mode: Some(mode), ..AccessChange::default() })?;
        return crate::attributes::mode_changed(node, node.access().mode);
    }
    let new = allowed.apply(shown);
    let written = OwnerRecord {
        uid: new.owner,
        gid: new.group,
        mode: new.mode,
        kind: Some(record.and_then(|record| record.kind).unwrap_or(kind)),
        major: record.map_or(0, |record| record.major),
        minor: record.map_or(0, |record| record.minor),
    };
    let mut text = [0; RECORD_MAX];
    let len = written.format(&mut text);
    node.set_attribute(RECORD, &text[..len], Setting::Either)?;
    let Some(mode) = change.mode else { return Ok(()) };
    let forced = forced_mode(kind, mode);
    if kind == Kind::Symlink || forced == real.mode {
        return Ok(());
    }
    node.set_access(&AccessChange { mode: Some(forced), ..AccessChange::default() })
}

/// What a change of a record holds from its look at the record to its
/// write of it, so that two changes at once do not undo one another: a
/// write that takes the set-ID bits off must not give back what a chmod
/// beside it took. The nodes share a few of them.
fn changing(node: &dyn Node) -> &'static Mutex<()> {
    static CHANGING: [Mutex<()>; 16] = [const { Mutex::new(()) }; 16];
    &CHANGING[(node.stat().id % CHANGING.len() as u64) as usize]
}

/// Takes from the file `node`, whose contents are about to change through a
/// mapped capability, what would let the change run with more than its
/// writer has: the set-user-ID bit of its record, the set-group-ID bit of a
/// file its group may run, and its `security.capability`. Linux keeps them
/// for a writer with CAP_FSETID over the machine, which nobody in a user
/// namespace has, the root of one neither.
///
/// It looks once for a file that has none, until one of the two attributes
/// changes, on a filesystem that keeps an [`OwnerCell`]. A look that fails
/// finds none, as on Linux: what the filesystem will not say a file has, an
/// exec of it does not find either.
///
/// # Errors
///
/// The filesystem's for what it found and could not take away, and then the
/// contents must not change.
pub fn remove_privileges(node: &dyn Node) -> Result<()> {
    let cell = node.owner_cell();
    let era = match cell.map(OwnerCell::unlooked) {
        Some(None) => return Ok(()),
        Some(Some(era)) => era,
        None => 0,
    };
    if node.kind() != Kind::File {
        return Ok(());
    }
    if node.owner_record().is_some_and(|record| without_set_ids(record) != record) {
        let _changing = changing(node).lock();
        if let Some(record) = node.owner_record().map(without_set_ids) {
            let mut text = [0; RECORD_MAX];
            let len = record.format(&mut text);
            node.set_attribute(RECORD, &text[..len], Setting::Either)?;
        }
    }
    let looked = node.get_attribute(CAPABILITY);
    if looked.is_ok() {
        match node.remove_attribute(CAPABILITY) {
            // Another writer's.
            Ok(()) | Err(Error::NoAttribute) => {}
            Err(err) => return Err(err),
        }
    }
    if let Some(cell) = cell
        && matches!(looked, Ok(_) | Err(Error::NoAttribute | Error::NotSupported))
    {
        cell.has_none(era);
    }
    Ok(())
}

/// `record` without the set-ID bits a change of the contents takes, by the
/// rule a chown has ([`AccessChange::chown`]).
fn without_set_ids(record: OwnerRecord) -> OwnerRecord {
    let change = AccessChange::chown(Kind::File, None, None);
    OwnerRecord { mode: change.apply(record.access()).mode, ..record }
}

/// Writes `record` on `node`, just made: with the numbers of the device
/// it is, if it is one. A filesystem that keeps no attributes, as FAT,
/// keeps no record, and its node shows its real owner mapped back.
pub(crate) fn write_made(node: &dyn Node, record: &OwnerRecord) -> Result<()> {
    let mut record = *record;
    if matches!(record.kind, Some(Kind::BlockDevice | Kind::CharDevice)) {
        (record.major, record.minor) = crate::device_parts(node.stat().device);
    }
    let mut text = [0; RECORD_MAX];
    let len = record.format(&mut text);
    match node.set_attribute(RECORD, &text[..len], Setting::Either) {
        Err(Error::NotSupported) => Ok(()),
        done => done,
    }
}

static BAD_RECORD: radix_sync::Once<fn(u64)> = radix_sync::Once::new();

/// Registers what is told, with the node's number, of a record an
/// [`OwnerCell`] reads that does not parse: the kernel logs it.
pub fn set_bad_record(told: fn(u64)) {
    // Registered once at boot; a second registration changes nothing.
    let _ = BAD_RECORD.set(told);
}

/// What a node knows of its owner record ([`Node::owner_record`]), for a
/// filesystem that reads it from a disk: whether it read it, and what it
/// read. A change of the attribute forgets it ([`OwnerCell::forget`]),
/// and the next look reads it again. It keeps too whether a change of the
/// file's contents need look for privileges to take
/// ([`remove_privileges`]).
pub struct OwnerCell {
    state: SpinLock<Known>,
    /// The time it was forgotten last, counted as [`Known`] does, plus one,
    /// when [`remove_privileges`] found nothing to take; 0 before it looked.
    looked: AtomicU64,
}

/// What an [`OwnerCell`] knows. Each counts the times it was forgotten, so
/// that a read that a change overtook is not kept.
#[derive(Clone, Copy)]
enum Known {
    /// Nothing yet, or forgotten since.
    Unread(u64),
    /// The node has no record, or one that does not parse.
    None(u64),
    /// Its record.
    Kept(u64, OwnerRecord),
}

impl Known {
    fn era(self) -> u64 {
        match self {
            Known::Unread(era) | Known::None(era) | Known::Kept(era, _) => era,
        }
    }
}

impl OwnerCell {
    /// A node's whose record is to be read.
    pub const fn unread() -> OwnerCell {
        OwnerCell { state: SpinLock::new(Known::Unread(0)), looked: AtomicU64::new(0) }
    }

    /// A node's known to have none, as one just made.
    pub const fn none() -> OwnerCell {
        OwnerCell { state: SpinLock::new(Known::None(0)), looked: AtomicU64::new(0) }
    }

    /// The record of node `id`: kept, or read with `read`, which gives
    /// the attribute's value, and kept unless the attribute changed
    /// meanwhile. `read` runs without the cell's lock.
    pub fn get(&self, id: u64, read: impl FnOnce() -> Result<KVec<u8>>) -> Option<OwnerRecord> {
        let era = match *self.state.lock() {
            Known::None(_) => return None,
            Known::Kept(_, record) => return Some(record),
            Known::Unread(era) => era,
        };
        let value = read().ok();
        let record = value.as_deref().and_then(OwnerRecord::parse);
        let mut state = self.state.lock();
        if state.era() != era || !matches!(*state, Known::Unread(_)) {
            return record;
        }
        *state = match record {
            Some(record) => Known::Kept(era, record),
            None => Known::None(era),
        };
        drop(state);
        if value.is_some()
            && record.is_none()
            && let Some(told) = BAD_RECORD.get()
        {
            told(id);
        }
        record
    }

    /// Forgets what it knows, after the attribute, or [`CAPABILITY`],
    /// changed.
    pub fn forget(&self) {
        let mut state = self.state.lock();
        *state = Known::Unread(state.era() + 1);
    }

    /// The times it was forgotten, unless [`remove_privileges`] has looked
    /// since.
    fn unlooked(&self) -> Option<u64> {
        let era = self.state.lock().era();
        (self.looked.load(Ordering::Acquire) != era + 1).then_some(era)
    }

    /// Notes that [`remove_privileges`] looked at time `era` and left
    /// nothing. It took nothing either if the cell was not forgotten since.
    fn has_none(&self, era: u64) {
        self.looked.store(era + 1, Ordering::Release);
    }
}

impl Default for OwnerCell {
    fn default() -> Self {
        OwnerCell::unread()
    }
}
