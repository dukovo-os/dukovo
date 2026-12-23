// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A process's Linux credentials inside a user map (ADR 0632), and
//! Linux's rules for changing them: credentials(7) and capabilities(7)
//! for the `setuid` family, `setgroups`, `capset`, `prctl`'s capability
//! and securebits options, and exec.
//!
//! Every id here is an inside id, and every one of them is in truth the
//! person who made the map: these rules decide what a container's
//! programs see and what the mapped gate lets them do
//! (`radix_vfs::owners`), never what the person's own gate lets through.
//! The kernel keeps a [`Credentials`] for each process in a map and calls
//! these with a copy; each gives the new credentials or the errno Linux
//! gives. A map's ids are asked of a [`Held`].

use radix_abi::process::Credentials as Block;

use crate::errno::{EINVAL, EPERM};
use crate::system::CAP_ALL;

/// The most other groups a process in a map has: the size of
/// radix-process(2)'s `Credentials` block's list.
pub const GROUPS_MAX: usize = 32;

const _: () = assert!(Block::SIZE == 80 + 4 * GROUPS_MAX);

/// `CAP_CHOWN`.
pub const CAP_CHOWN: u32 = 0;
/// `CAP_DAC_OVERRIDE`.
pub const CAP_DAC_OVERRIDE: u32 = 1;
/// `CAP_DAC_READ_SEARCH`.
pub const CAP_DAC_READ_SEARCH: u32 = 2;
/// `CAP_FOWNER`.
pub const CAP_FOWNER: u32 = 3;
/// `CAP_FSETID`.
pub const CAP_FSETID: u32 = 4;
/// `CAP_KILL`.
pub const CAP_KILL: u32 = 5;
/// `CAP_SETGID`.
pub const CAP_SETGID: u32 = 6;
/// `CAP_SETUID`.
pub const CAP_SETUID: u32 = 7;
/// `CAP_SETPCAP`.
pub const CAP_SETPCAP: u32 = 8;
/// `CAP_LINUX_IMMUTABLE`.
pub const CAP_LINUX_IMMUTABLE: u32 = 9;
/// `CAP_NET_ADMIN`.
pub const CAP_NET_ADMIN: u32 = 12;
/// `CAP_SYS_CHROOT`.
pub const CAP_SYS_CHROOT: u32 = 18;
/// `CAP_SYS_PTRACE`.
pub const CAP_SYS_PTRACE: u32 = 19;
/// `CAP_SYS_ADMIN`.
pub const CAP_SYS_ADMIN: u32 = 21;
/// `CAP_SYS_NICE`.
pub const CAP_SYS_NICE: u32 = 23;
/// `CAP_SYS_RESOURCE`.
pub const CAP_SYS_RESOURCE: u32 = 24;
/// `CAP_MKNOD`.
pub const CAP_MKNOD: u32 = 27;
/// `CAP_MAC_OVERRIDE`.
pub const CAP_MAC_OVERRIDE: u32 = 32;

/// The capabilities a change of the file-system user from or to root
/// takes away or gives back: Linux's `CAP_FS_MASK`.
pub const CAP_FS_MASK: u64 = 1 << CAP_CHOWN
    | 1 << CAP_MKNOD
    | 1 << CAP_LINUX_IMMUTABLE
    | 1 << CAP_DAC_OVERRIDE
    | 1 << CAP_DAC_READ_SEARCH
    | 1 << CAP_FOWNER
    | 1 << CAP_FSETID
    | 1 << CAP_MAC_OVERRIDE;

/// securebits: root gets no capabilities from exec.
pub const SECBIT_NOROOT: u32 = 0;
/// securebits: a change of user from or to root changes no capability.
pub const SECBIT_NO_SETUID_FIXUP: u32 = 2;
/// securebits: leaving root keeps the permitted set; `PR_SET_KEEPCAPS`.
/// Exec clears it.
pub const SECBIT_KEEP_CAPS: u32 = 4;
/// securebits: `PR_CAP_AMBIENT_RAISE` is refused.
pub const SECBIT_NO_CAP_AMBIENT_RAISE: u32 = 6;
/// The four securebits, each with its lock in the bit above.
pub const SECURE_ALL_BITS: u32 = 0x55;
/// Their locks.
pub const SECURE_ALL_LOCKS: u32 = 0xaa;

/// `prctl`'s `PR_GET_KEEPCAPS`.
pub const PR_GET_KEEPCAPS: u32 = 7;
/// `prctl`'s `PR_SET_KEEPCAPS`.
pub const PR_SET_KEEPCAPS: u32 = 8;
/// `prctl`'s `PR_GET_SECUREBITS`.
pub const PR_GET_SECUREBITS: u32 = 27;
/// `prctl`'s `PR_SET_SECUREBITS`.
pub const PR_SET_SECUREBITS: u32 = 28;
/// `prctl`'s `PR_CAP_AMBIENT`.
pub const PR_CAP_AMBIENT: u32 = 47;
/// `PR_CAP_AMBIENT`'s `PR_CAP_AMBIENT_IS_SET`.
pub const PR_CAP_AMBIENT_IS_SET: u64 = 1;
/// `PR_CAP_AMBIENT`'s `PR_CAP_AMBIENT_RAISE`.
pub const PR_CAP_AMBIENT_RAISE: u64 = 2;
/// `PR_CAP_AMBIENT`'s `PR_CAP_AMBIENT_LOWER`.
pub const PR_CAP_AMBIENT_LOWER: u64 = 3;
/// `PR_CAP_AMBIENT`'s `PR_CAP_AMBIENT_CLEAR_ALL`.
pub const PR_CAP_AMBIENT_CLEAR_ALL: u64 = 4;

/// The ids a user map holds, which the rules ask: an id outside it is
/// EINVAL, as Linux refuses an id it cannot map.
pub trait Held {
    /// Whether `id` is one of its inside users.
    fn has_user(&self, id: u32) -> bool;
    /// Whether `id` is one of its inside groups.
    fn has_group(&self, id: u32) -> bool;
}

/// A process's credentials inside a user map, as Linux keeps a `struct
/// cred`: four users, four groups, the other groups, the five capability
/// sets and the securebits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Credentials {
    /// The real user.
    pub user: u32,
    /// The effective user.
    pub effective_user: u32,
    /// The saved set-user-ID.
    pub saved_user: u32,
    /// The file-system user, which the mapped gate checks.
    pub fs_user: u32,
    /// The real group.
    pub group: u32,
    /// The effective group.
    pub effective_group: u32,
    /// The saved set-group-ID.
    pub saved_group: u32,
    /// The file-system group.
    pub fs_group: u32,
    /// How many of `groups` it is in.
    pub group_count: u32,
    /// The other groups, the first `group_count`.
    pub groups: [u32; GROUPS_MAX],
    /// The capabilities it may make effective.
    pub permitted: u64,
    /// The capabilities it uses.
    pub effective: u64,
    /// The capabilities a program it runs may keep.
    pub inheritable: u64,
    /// The capabilities it may ever gain.
    pub bounding: u64,
    /// The capabilities a program without file capabilities keeps.
    pub ambient: u64,
    /// Its securebits, each with its lock.
    pub securebits: u32,
}

/// Whether set `set` has capability `cap`.
const fn has(set: u64, cap: u32) -> bool {
    set & (1 << cap) != 0
}

impl Credentials {
    /// The map's root with every capability: what joining a map gives,
    /// as Linux gives the first process of a user namespace.
    pub const ROOT: Credentials = Credentials {
        user: 0,
        effective_user: 0,
        saved_user: 0,
        fs_user: 0,
        group: 0,
        effective_group: 0,
        saved_group: 0,
        fs_group: 0,
        group_count: 0,
        groups: [0; GROUPS_MAX],
        permitted: CAP_ALL,
        effective: CAP_ALL,
        inheritable: 0,
        bounding: CAP_ALL,
        ambient: 0,
        securebits: 0,
    };

    /// What a process gets that joins a map by the hand of one in a map
    /// itself, whose bounding set is `bounding`: the map's root with no
    /// capability outside that set. The bounding set is what a container's
    /// keeper leaves its programs for good, which a map one of them joins
    /// a process to may not give back.
    pub fn root_within(bounding: u64) -> Credentials {
        Credentials {
            permitted: CAP_ALL & bounding,
            effective: CAP_ALL & bounding,
            bounding: CAP_ALL & bounding,
            ..Credentials::ROOT
        }
    }

    /// Its other groups.
    pub fn groups(&self) -> &[u32] {
        &self.groups[..(self.group_count as usize).min(GROUPS_MAX)]
    }

    /// Whether it has capability `cap` effective.
    pub const fn capable(&self, cap: u32) -> bool {
        has(self.effective, cap)
    }

    /// Whether securebit `bit` is set.
    const fn secure(&self, bit: u32) -> bool {
        self.securebits & (1 << bit) != 0
    }

    /// Whether they are credentials a process may have in the map `map`:
    /// every id in it, no more than [`GROUPS_MAX`] other groups, no
    /// capability Linux lacks, effective within permitted, and ambient
    /// within permitted and inheritable. radix-process(2)'s
    /// `set_credentials` refuses others with invalid_argument.
    pub fn fit(&self, map: &dyn Held) -> bool {
        let users = [self.user, self.effective_user, self.saved_user, self.fs_user];
        let groups = [self.group, self.effective_group, self.saved_group, self.fs_group];
        let sets = [self.permitted, self.effective, self.inheritable, self.bounding, self.ambient];
        self.group_count as usize <= GROUPS_MAX
            && users.iter().all(|&id| map.has_user(id))
            && groups.iter().chain(self.groups()).all(|&id| map.has_group(id))
            && sets.iter().all(|&set| set & !CAP_ALL == 0)
            && self.effective & !self.permitted == 0
            && self.ambient & !(self.permitted & self.inheritable) == 0
            && self.securebits & !(SECURE_ALL_BITS | SECURE_ALL_LOCKS) == 0
    }

    /// Whether each of its capability sets is within `bounding`: what a
    /// restore asks of the credentials a checkpoint image gives a process,
    /// against the bounding set its keeper gave it from the container's
    /// spec, so that no image gives back a capability the spec dropped.
    /// Linux lets permitted run past the bounding set, which limits only
    /// what `execve` grants; a restore takes no more than a `create` from
    /// the same spec could have.
    pub fn bounded_by(&self, bounding: u64) -> bool {
        let sets = [self.permitted, self.effective, self.inheritable, self.bounding, self.ambient];
        sets.iter().all(|&set| set & !bounding == 0)
    }

    /// Whether `new` is a change it could make itself by Linux's calls,
    /// which radix-process(2)'s `set_credentials` asks of a process that
    /// sets its own: each user and group one it has, or any with
    /// CAP_SETUID or CAP_SETGID; other groups only with CAP_SETGID;
    /// capabilities only as `capset`, `PR_CAPBSET_DROP` and
    /// `PR_CAP_AMBIENT` change them; securebits only as
    /// `PR_SET_SECUREBITS` does.
    pub fn may_become(&self, new: &Credentials) -> bool {
        let own_users = [self.user, self.effective_user, self.saved_user];
        let own_groups = [self.group, self.effective_group, self.saved_group];
        let users = [new.user, new.effective_user, new.saved_user];
        let groups = [new.group, new.effective_group, new.saved_group];
        let users_ok = self.capable(CAP_SETUID)
            || (users.iter().all(|id| own_users.contains(id))
                && (new.fs_user == self.fs_user || own_users.contains(&new.fs_user)));
        let groups_ok = self.capable(CAP_SETGID)
            || (groups.iter().all(|id| own_groups.contains(id))
                && (new.fs_group == self.fs_group || own_groups.contains(&new.fs_group))
                && new.groups() == self.groups());
        let caps = Sets {
            permitted: new.permitted,
            effective: new.effective,
            inheritable: new.inheritable,
        };
        let caps_ok = self.capset(caps).is_ok()
            && new.bounding & !self.bounding == 0
            && (new.bounding == self.bounding || self.capable(CAP_SETPCAP))
            && new.ambient & !(self.ambient | (new.permitted & new.inheritable)) == 0
            && (new.ambient & !self.ambient == 0 || !self.secure(SECBIT_NO_CAP_AMBIENT_RAISE));
        let bits_ok = new.securebits == self.securebits
            || self.set_securebits(u64::from(new.securebits)).is_ok()
            || (new.securebits == self.securebits ^ (1 << SECBIT_KEEP_CAPS)
                && !self.secure(SECBIT_KEEP_CAPS + 1));
        users_ok && groups_ok && caps_ok && bits_ok
    }

    /// The user, the group and the capabilities that `access` checks a file
    /// against, as Linux's `access_override_creds` makes them: the real
    /// user and group, with the permitted capabilities if that user is
    /// root and none otherwise, whatever is effective; but the effective
    /// ones for a program that keeps its capabilities apart from its users
    /// ([`SECBIT_NO_SETUID_FIXUP`]).
    pub fn real_access(&self) -> (u32, u32, u64) {
        let capabilities = if self.secure(SECBIT_NO_SETUID_FIXUP) {
            self.effective
        } else if self.user == 0 {
            self.permitted
        } else {
            0
        };
        (self.user, self.group, capabilities)
    }

    /// Whether a process that has these and gets `new` in their place is one
    /// its parent may no longer have signaled as it ends
    /// (`PR_SET_PDEATHSIG`): it acts as another user or group, or may make
    /// effective what it could not, as Linux's `commit_creds` asks.
    pub fn leaves_parent(&self, new: &Credentials) -> bool {
        self.effective_user != new.effective_user
            || self.effective_group != new.effective_group
            || self.fs_user != new.fs_user
            || self.fs_group != new.fs_group
            || new.permitted & !self.permitted != 0
    }

    /// The capabilities a change of users takes away or gives, as Linux's
    /// `cap_emulate_setxuid` for the `setuid` family: leaving root in all
    /// three users clears permitted and effective unless
    /// [`SECBIT_KEEP_CAPS`], and ambient; leaving root as the effective
    /// user clears effective, and becoming it sets effective to
    /// permitted. Then a change of the file-system user from or to root
    /// takes away or gives back [`CAP_FS_MASK`], as `cap_task_fix_setuid`
    /// does for `setfsuid`.
    fn fix_setuid(&self, mut new: Credentials, fs_only: bool) -> Credentials {
        if self.secure(SECBIT_NO_SETUID_FIXUP) {
            return new;
        }
        if !fs_only {
            let was_root = [self.user, self.effective_user, self.saved_user].contains(&0);
            let is_root = [new.user, new.effective_user, new.saved_user].contains(&0);
            if was_root && !is_root {
                if !self.secure(SECBIT_KEEP_CAPS) {
                    new.permitted = 0;
                    new.effective = 0;
                }
                new.ambient = 0;
            }
            if self.effective_user == 0 && new.effective_user != 0 {
                new.effective = 0;
            }
            if self.effective_user != 0 && new.effective_user == 0 {
                new.effective = new.permitted;
            }
            return new;
        }
        if self.fs_user == 0 && new.fs_user != 0 {
            new.effective &= !CAP_FS_MASK;
        }
        if self.fs_user != 0 && new.fs_user == 0 {
            new.effective |= new.permitted & CAP_FS_MASK;
        }
        new
    }

    /// `setuid(id)`: with CAP_SETUID all four users, else the effective
    /// and file-system users to the real or saved one.
    pub fn setuid(&self, map: &dyn Held, id: u32) -> Result<Credentials, i32> {
        if !map.has_user(id) {
            return Err(EINVAL);
        }
        let mut new = *self;
        if self.capable(CAP_SETUID) {
            (new.user, new.effective_user, new.saved_user, new.fs_user) = (id, id, id, id);
        } else if id == self.user || id == self.saved_user {
            (new.effective_user, new.fs_user) = (id, id);
        } else {
            return Err(EPERM);
        }
        Ok(self.fix_setuid(new, false))
    }

    /// `setreuid(real, effective)`, each `None` for -1: the real user to
    /// the real or effective one, the effective to any of the three, or
    /// any with CAP_SETUID. The saved user follows the effective when the
    /// real one is given or the effective becomes other than the real.
    pub fn setreuid(
        &self,
        map: &dyn Held,
        real: Option<u32>,
        effective: Option<u32>,
    ) -> Result<Credentials, i32> {
        if [real, effective].iter().flatten().any(|&id| !map.has_user(id)) {
            return Err(EINVAL);
        }
        let capable = self.capable(CAP_SETUID);
        let mut new = *self;
        if let Some(id) = real {
            if !capable && id != self.user && id != self.effective_user {
                return Err(EPERM);
            }
            new.user = id;
        }
        if let Some(id) = effective {
            let own = [self.user, self.effective_user, self.saved_user];
            if !capable && !own.contains(&id) {
                return Err(EPERM);
            }
            new.effective_user = id;
        }
        if real.is_some() || effective.is_some_and(|id| id != self.user) {
            new.saved_user = new.effective_user;
        }
        new.fs_user = new.effective_user;
        Ok(self.fix_setuid(new, false))
    }

    /// `setresuid(real, effective, saved)`, each `None` for -1: each to
    /// one of the three it has, or any with CAP_SETUID.
    pub fn setresuid(&self, map: &dyn Held, ids: [Option<u32>; 3]) -> Result<Credentials, i32> {
        if ids.iter().flatten().any(|&id| !map.has_user(id)) {
            return Err(EINVAL);
        }
        let own = [self.user, self.effective_user, self.saved_user];
        if !self.capable(CAP_SETUID) && ids.iter().flatten().any(|id| !own.contains(id)) {
            return Err(EPERM);
        }
        let mut new = *self;
        new.user = ids[0].unwrap_or(self.user);
        new.effective_user = ids[1].unwrap_or(self.effective_user);
        new.saved_user = ids[2].unwrap_or(self.saved_user);
        new.fs_user = new.effective_user;
        Ok(self.fix_setuid(new, false))
    }

    /// `setfsuid(id)`: the file-system user to one of the four it has,
    /// or any with CAP_SETUID; an id outside the map, or one it may not
    /// take, changes nothing. Linux answers the old file-system user
    /// either way, which the caller gives from `self`.
    pub fn setfsuid(&self, map: &dyn Held, id: u32) -> Credentials {
        let own = [self.user, self.effective_user, self.saved_user, self.fs_user];
        if !map.has_user(id) || !(own.contains(&id) || self.capable(CAP_SETUID)) {
            return *self;
        }
        let new = Credentials { fs_user: id, ..*self };
        self.fix_setuid(new, true)
    }

    /// `setgid(id)`: as [`Credentials::setuid`] for groups, with
    /// CAP_SETGID; no capability changes.
    pub fn setgid(&self, map: &dyn Held, id: u32) -> Result<Credentials, i32> {
        if !map.has_group(id) {
            return Err(EINVAL);
        }
        let mut new = *self;
        if self.capable(CAP_SETGID) {
            (new.group, new.effective_group, new.saved_group, new.fs_group) = (id, id, id, id);
        } else if id == self.group || id == self.saved_group {
            (new.effective_group, new.fs_group) = (id, id);
        } else {
            return Err(EPERM);
        }
        Ok(new)
    }

    /// `setregid(real, effective)`: as [`Credentials::setreuid`].
    pub fn setregid(
        &self,
        map: &dyn Held,
        real: Option<u32>,
        effective: Option<u32>,
    ) -> Result<Credentials, i32> {
        if [real, effective].iter().flatten().any(|&id| !map.has_group(id)) {
            return Err(EINVAL);
        }
        let capable = self.capable(CAP_SETGID);
        let mut new = *self;
        if let Some(id) = real {
            if !capable && id != self.group && id != self.effective_group {
                return Err(EPERM);
            }
            new.group = id;
        }
        if let Some(id) = effective {
            let own = [self.group, self.effective_group, self.saved_group];
            if !capable && !own.contains(&id) {
                return Err(EPERM);
            }
            new.effective_group = id;
        }
        if real.is_some() || effective.is_some_and(|id| id != self.group) {
            new.saved_group = new.effective_group;
        }
        new.fs_group = new.effective_group;
        Ok(new)
    }

    /// `setresgid(real, effective, saved)`: as
    /// [`Credentials::setresuid`].
    pub fn setresgid(&self, map: &dyn Held, ids: [Option<u32>; 3]) -> Result<Credentials, i32> {
        if ids.iter().flatten().any(|&id| !map.has_group(id)) {
            return Err(EINVAL);
        }
        let own = [self.group, self.effective_group, self.saved_group];
        if !self.capable(CAP_SETGID) && ids.iter().flatten().any(|id| !own.contains(id)) {
            return Err(EPERM);
        }
        let mut new = *self;
        new.group = ids[0].unwrap_or(self.group);
        new.effective_group = ids[1].unwrap_or(self.effective_group);
        new.saved_group = ids[2].unwrap_or(self.saved_group);
        new.fs_group = new.effective_group;
        Ok(new)
    }

    /// `setfsgid(id)`: as [`Credentials::setfsuid`].
    pub fn setfsgid(&self, map: &dyn Held, id: u32) -> Credentials {
        let own = [self.group, self.effective_group, self.saved_group, self.fs_group];
        if !map.has_group(id) || !(own.contains(&id) || self.capable(CAP_SETGID)) {
            return *self;
        }
        Credentials { fs_group: id, ..*self }
    }

    /// `setgroups(groups)`: EPERM without CAP_SETGID or when `allowed`
    /// is false (the map's groups are not set, or `/proc/self/setgroups`
    /// reads `deny`), EINVAL for more than [`GROUPS_MAX`] or a group
    /// outside the map.
    pub fn setgroups(
        &self,
        map: &dyn Held,
        groups: &[u32],
        allowed: bool,
    ) -> Result<Credentials, i32> {
        if groups.len() > GROUPS_MAX || groups.iter().any(|&id| !map.has_group(id)) {
            return Err(EINVAL);
        }
        if !allowed || !self.capable(CAP_SETGID) {
            return Err(EPERM);
        }
        let mut new = *self;
        new.groups = [0; GROUPS_MAX];
        new.groups[..groups.len()].copy_from_slice(groups);
        new.group_count = groups.len() as u32;
        Ok(new)
    }

    /// Its capability sets as `capget` gives them.
    pub fn sets(&self) -> Sets {
        Sets { permitted: self.permitted, effective: self.effective, inheritable: self.inheritable }
    }

    /// `capset` of its own sets to `sets`, as `cap_capset` checks it:
    /// inheritable within the old inheritable and permitted sets unless
    /// it has CAP_SETPCAP, and within the old inheritable and bounding
    /// sets; permitted within the old permitted; effective within the new
    /// permitted. Ambient keeps only what stays permitted and
    /// inheritable. Bits past the last capability are left out, as
    /// Linux's `mk_kernel_cap` does: a program that asks for every bit
    /// asks for every capability there is.
    pub fn capset(&self, sets: Sets) -> Result<Credentials, i32> {
        let sets = Sets {
            permitted: sets.permitted & CAP_ALL,
            effective: sets.effective & CAP_ALL,
            inheritable: sets.inheritable & CAP_ALL,
        };
        let refused = (sets.inheritable & !(self.inheritable | self.permitted) != 0
            && !self.capable(CAP_SETPCAP))
            || sets.inheritable & !(self.inheritable | self.bounding) != 0
            || sets.permitted & !self.permitted != 0
            || sets.effective & !sets.permitted != 0;
        if refused {
            return Err(EPERM);
        }
        Ok(Credentials {
            permitted: sets.permitted,
            effective: sets.effective,
            inheritable: sets.inheritable,
            ambient: self.ambient & sets.permitted & sets.inheritable,
            ..*self
        })
    }

    /// `prctl(PR_CAPBSET_DROP, cap)`: EINVAL for no capability, EPERM
    /// without CAP_SETPCAP.
    pub fn drop_bounding(&self, cap: u64) -> Result<Credentials, i32> {
        if cap > crate::system::CAP_LAST_CAP {
            return Err(EINVAL);
        }
        if !self.capable(CAP_SETPCAP) {
            return Err(EPERM);
        }
        Ok(Credentials { bounding: self.bounding & !(1 << cap), ..*self })
    }

    /// `prctl(PR_SET_KEEPCAPS, on)`: EINVAL past 1, EPERM when the bit is
    /// locked.
    pub fn set_keep_caps(&self, on: u64) -> Result<Credentials, i32> {
        if on > 1 {
            return Err(EINVAL);
        }
        if self.secure(SECBIT_KEEP_CAPS + 1) {
            return Err(EPERM);
        }
        let bit = 1 << SECBIT_KEEP_CAPS;
        let securebits = if on == 1 { self.securebits | bit } else { self.securebits & !bit };
        Ok(Credentials { securebits, ..*self })
    }

    /// Whether [`SECBIT_KEEP_CAPS`] is set: `PR_GET_KEEPCAPS`.
    pub fn keeps_caps(&self) -> bool {
        self.secure(SECBIT_KEEP_CAPS)
    }

    /// `prctl(PR_SET_SECUREBITS, bits)`: EPERM for a change of a locked
    /// bit, the unlocking of a lock, a bit Linux lacks, or a caller
    /// without CAP_SETPCAP.
    pub fn set_securebits(&self, bits: u64) -> Result<Credentials, i32> {
        let old = self.securebits;
        let locked = (old & SECURE_ALL_LOCKS) >> 1;
        let Ok(new) = u32::try_from(bits) else { return Err(EPERM) };
        let refused = locked & (old ^ new) != 0
            || old & SECURE_ALL_LOCKS & !new != 0
            || new & !(SECURE_ALL_LOCKS | SECURE_ALL_BITS) != 0
            || !self.capable(CAP_SETPCAP);
        if refused { Err(EPERM) } else { Ok(Credentials { securebits: new, ..*self }) }
    }

    /// `prctl(PR_CAP_AMBIENT, op, cap, 0, 0)`: whether the capability is
    /// ambient (`IS_SET`, answered as 1 or 0 with the credentials as they
    /// are), or the credentials with it raised, lowered or every one
    /// cleared. EINVAL for an unknown `op`, no capability, or `rest` not
    /// 0; EPERM to raise one not permitted and inheritable, or with
    /// [`SECBIT_NO_CAP_AMBIENT_RAISE`].
    pub fn ambient(&self, op: u64, cap: u64, rest: [u64; 2]) -> Result<(u64, Credentials), i32> {
        if rest != [0, 0] {
            return Err(EINVAL);
        }
        if op == PR_CAP_AMBIENT_CLEAR_ALL {
            return if cap == 0 {
                Ok((0, Credentials { ambient: 0, ..*self }))
            } else {
                Err(EINVAL)
            };
        }
        if cap > crate::system::CAP_LAST_CAP {
            return Err(EINVAL);
        }
        let bit = 1u64 << cap;
        match op {
            PR_CAP_AMBIENT_IS_SET => Ok((u64::from(self.ambient & bit != 0), *self)),
            PR_CAP_AMBIENT_RAISE => {
                if self.permitted & self.inheritable & bit == 0
                    || self.secure(SECBIT_NO_CAP_AMBIENT_RAISE)
                {
                    return Err(EPERM);
                }
                Ok((0, Credentials { ambient: self.ambient | bit, ..*self }))
            }
            PR_CAP_AMBIENT_LOWER => Ok((0, Credentials { ambient: self.ambient & !bit, ..*self })),
            _ => Err(EINVAL),
        }
    }

    /// The credentials a program run with exec gets, as Linux's
    /// `cap_bprm_creds_from_file` gives them: the program's record's
    /// owner and group as the effective ids when `set_user` and
    /// `set_group` give them (a set-ID program the map holds, without
    /// `no_new_privs`); permitted from the file's capabilities `file`
    /// (`security.capability`, read through the map), and for root,
    /// unless [`SECBIT_NOROOT`], the bounding and inheritable sets;
    /// effective all permitted for root or a file with the effective bit,
    /// else the ambient set, which a set-ID program or file capabilities
    /// clear. With `no_new_privs`, a program gets no capability its
    /// runner did not have. The saved and file-system ids follow the
    /// effective ones, and [`SECBIT_KEEP_CAPS`] is cleared. EPERM for a
    /// program whose file capabilities, with the effective bit, give it
    /// fewer than it asks.
    ///
    /// The program is told to distrust its environment
    /// ([`Executed::secure`]) as Linux's `secureexec` has it: when its
    /// effective user or group is not its runner's real one, or it has
    /// capabilities that do not come from being root.
    pub fn exec(
        &self,
        set_user: Option<u32>,
        set_group: Option<u32>,
        file: Option<FileCaps>,
        no_new_privs: bool,
    ) -> Result<Executed, i32> {
        let mut new = *self;
        if let Some(id) = set_user {
            new.effective_user = id;
        }
        if let Some(id) = set_group {
            new.effective_group = id;
        }
        new.permitted = 0;
        let mut effective = false;
        if let Some(caps) = file {
            effective = caps.effective;
            new.permitted = (new.bounding & caps.permitted) | (new.inheritable & caps.inheritable);
            if caps.effective && caps.permitted & !new.permitted != 0 {
                return Err(EPERM);
            }
        }
        // A set-user-ID root program with file capabilities runs by its
        // file capabilities alone, as Linux warns and does.
        let setuid_root = new.effective_user == 0 && new.user != 0;
        if !(self.secure(SECBIT_NOROOT) || file.is_some() && setuid_root) {
            if new.effective_user == 0 || new.user == 0 {
                new.permitted = self.bounding | self.inheritable;
            }
            if new.effective_user == 0 {
                effective = true;
            }
        }
        let set_id = new.effective_user != self.user || new.effective_group != self.group;
        let gained = new.permitted & !self.permitted != 0;
        if (set_id || gained) && no_new_privs {
            new.effective_user = new.user;
            new.effective_group = new.group;
            new.permitted &= self.permitted;
        }
        new.saved_user = new.effective_user;
        new.fs_user = new.effective_user;
        new.saved_group = new.effective_group;
        new.fs_group = new.effective_group;
        if file.is_some() || set_id {
            new.ambient = 0;
        }
        new.permitted |= new.ambient;
        new.effective = if effective { new.permitted } else { new.ambient };
        new.securebits &= !(1 << SECBIT_KEEP_CAPS);
        let secure = new.effective_user != self.user
            || new.effective_group != self.group
            || new.user != 0 && (effective || new.permitted & !new.ambient != 0);
        Ok(Executed { credentials: new, secure })
    }
}

/// What [`Credentials::exec`] makes for a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Executed {
    /// The credentials it runs with.
    pub credentials: Credentials,
    /// Whether whoever ran it has less than it has, so that it is told
    /// `AT_SECURE`: its dynamic linker and C library then take no library,
    /// path or file from the environment and descriptors its runner chose.
    pub secure: bool,
}

/// What a process asks to do to another, for [`Ids::may`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Send it a signal: `kill`.
    Signal,
    /// Change how it is scheduled: `setpriority`, `sched_setscheduler`,
    /// `sched_setaffinity`, `ioprio_set`.
    Schedule,
    /// Read or set its limits: `prlimit`.
    Limits,
    /// Look into it, as `ptrace` does.
    Trace,
}

/// The users and the groups of a process, as ids of a space another
/// process's are in too: the real, the effective and the saved one, `None`
/// for one that is no id of the space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ids {
    /// The real, the effective and the saved user.
    pub users: [Option<u32>; 3],
    /// The real, the effective and the saved group.
    pub groups: [Option<u32>; 3],
}

impl Ids {
    /// Whether a process with these ids may do `reach` to one with
    /// `target`'s for its ids alone, without the capability Linux asks
    /// otherwise: `kill_ok_by_cred` for a signal, `check_same_owner` for
    /// scheduling, and `check_prlimit_permission`'s and `ptrace`'s match of
    /// the real user and group with all three of the target's for its
    /// limits and to look into it.
    pub fn may(&self, target: &Ids, reach: Reach) -> bool {
        let same = |a: Option<u32>, b: Option<u32>| a.is_some() && a == b;
        let [real, effective, _] = self.users;
        let [their_real, their_effective, their_saved] = target.users;
        match reach {
            Reach::Signal => [real, effective]
                .iter()
                .any(|&mine| same(mine, their_real) || same(mine, their_saved)),
            Reach::Schedule => same(effective, their_real) || same(effective, their_effective),
            Reach::Limits | Reach::Trace => {
                target.users.iter().all(|&theirs| same(real, theirs))
                    && target.groups.iter().all(|&theirs| same(self.groups[0], theirs))
            }
        }
    }
}

/// The size of radix-process(2)'s `Credentials` block.
pub const BLOCK_SIZE: usize = Block::SIZE;

impl Credentials {
    /// The credentials a `Credentials` block holds, as radix-process(2)'s
    /// `set_credentials` takes it.
    pub fn read(block: &[u8; BLOCK_SIZE]) -> Credentials {
        let word = |at: usize| {
            u32::from_le_bytes([block[at], block[at + 1], block[at + 2], block[at + 3]])
        };
        let set = |at: usize| u64::from(word(at)) | u64::from(word(at + 4)) << 32;
        let mut groups = [0; GROUPS_MAX];
        for (n, group) in groups.iter_mut().enumerate() {
            *group = word(Block::OFFSET_GROUPS + 4 * n);
        }
        Credentials {
            user: word(Block::OFFSET_USER),
            effective_user: word(Block::OFFSET_EFFECTIVE_USER),
            saved_user: word(Block::OFFSET_SAVED_USER),
            fs_user: word(Block::OFFSET_FS_USER),
            group: word(Block::OFFSET_GROUP),
            effective_group: word(Block::OFFSET_EFFECTIVE_GROUP),
            saved_group: word(Block::OFFSET_SAVED_GROUP),
            fs_group: word(Block::OFFSET_FS_GROUP),
            group_count: word(Block::OFFSET_GROUP_COUNT),
            groups,
            permitted: set(Block::OFFSET_PERMITTED),
            effective: set(Block::OFFSET_EFFECTIVE),
            inheritable: set(Block::OFFSET_INHERITABLE),
            bounding: set(Block::OFFSET_BOUNDING),
            ambient: set(Block::OFFSET_AMBIENT),
            securebits: word(Block::OFFSET_SECUREBITS),
        }
    }

    /// Writes them as a `Credentials` block.
    pub fn write(&self, block: &mut [u8; BLOCK_SIZE]) {
        let mut put = |at: usize, bytes: &[u8]| block[at..at + bytes.len()].copy_from_slice(bytes);
        for (at, value) in [
            (Block::OFFSET_USER, self.user),
            (Block::OFFSET_EFFECTIVE_USER, self.effective_user),
            (Block::OFFSET_SAVED_USER, self.saved_user),
            (Block::OFFSET_FS_USER, self.fs_user),
            (Block::OFFSET_GROUP, self.group),
            (Block::OFFSET_EFFECTIVE_GROUP, self.effective_group),
            (Block::OFFSET_SAVED_GROUP, self.saved_group),
            (Block::OFFSET_FS_GROUP, self.fs_group),
            (Block::OFFSET_GROUP_COUNT, self.group_count),
            (Block::OFFSET_SECUREBITS, self.securebits),
        ] {
            put(at, &value.to_le_bytes());
        }
        for (at, value) in [
            (Block::OFFSET_PERMITTED, self.permitted),
            (Block::OFFSET_EFFECTIVE, self.effective),
            (Block::OFFSET_INHERITABLE, self.inheritable),
            (Block::OFFSET_BOUNDING, self.bounding),
            (Block::OFFSET_AMBIENT, self.ambient),
        ] {
            put(at, &value.to_le_bytes());
        }
        for (n, group) in self.groups.iter().enumerate() {
            put(Block::OFFSET_GROUPS + 4 * n, &group.to_le_bytes());
        }
    }
}

/// The three capability sets `capget` and `capset` name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sets {
    /// The permitted set.
    pub permitted: u64,
    /// The effective set.
    pub effective: u64,
    /// The inheritable set.
    pub inheritable: u64,
}

impl From<crate::system::CapSets> for Sets {
    fn from(sets: crate::system::CapSets) -> Sets {
        Sets { permitted: sets.permitted, effective: sets.effective, inheritable: sets.inheritable }
    }
}

impl From<Sets> for crate::system::CapSets {
    fn from(sets: Sets) -> crate::system::CapSets {
        crate::system::CapSets {
            effective: sets.effective,
            permitted: sets.permitted,
            inheritable: sets.inheritable,
        }
    }
}

/// The attribute that keeps a program's file capabilities.
pub const FILE_CAPS: &[u8] = b"security.capability";

/// What a program's `security.capability` attribute gives it, as
/// `struct vfs_ns_cap_data` holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileCaps {
    /// The capabilities it is permitted, within the bounding set.
    pub permitted: u64,
    /// The capabilities it keeps of its runner's inheritable set.
    pub inheritable: u64,
    /// Whether its permitted set becomes effective at once.
    pub effective: bool,
}

/// `VFS_CAP_REVISION_2`, in the high byte of `magic_etc`.
const REVISION_2: u32 = 0x0200_0000;
/// `VFS_CAP_REVISION_3`, which adds the root id the record is for.
const REVISION_3: u32 = 0x0300_0000;
/// `VFS_CAP_REVISION_MASK`.
const REVISION_MASK: u32 = 0xff00_0000;
/// `VFS_CAP_FLAGS_EFFECTIVE`.
const FLAGS_EFFECTIVE: u32 = 0x1;

impl FileCaps {
    /// The file capabilities `value` holds, of revision 2 (20 bytes) or 3
    /// (24, with a root id): none for another revision or size, or for a
    /// revision 3 record whose root id is not the map's root, 0, as Linux
    /// takes a record only in the user namespace whose root it names.
    pub fn parse(value: &[u8]) -> Option<FileCaps> {
        let word = |n: usize| {
            value.get(4 * n..4 * n + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes)
        };
        let magic = word(0)?;
        match (magic & REVISION_MASK, value.len()) {
            (REVISION_2, 20) => {}
            (REVISION_3, 24) if word(5)? == 0 => {}
            _ => return None,
        }
        let set = |low: usize| -> Option<u64> {
            Some(u64::from(word(low)?) | u64::from(word(low + 2)?) << 32)
        };
        Some(FileCaps {
            permitted: set(1)? & CAP_ALL,
            inheritable: set(2)? & CAP_ALL,
            effective: magic & FLAGS_EFFECTIVE != 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Users 0 to 65535 and groups 0 to 65535, as a rootless container's
    /// map has them.
    struct Map;

    impl Held for Map {
        fn has_user(&self, id: u32) -> bool {
            id < 65536
        }
        fn has_group(&self, id: u32) -> bool {
            id < 65536
        }
    }

    fn user(id: u32) -> Credentials {
        let mut c = Credentials::ROOT;
        (c.user, c.effective_user, c.saved_user, c.fs_user) = (id, id, id, id);
        (c.group, c.effective_group, c.saved_group, c.fs_group) = (id, id, id, id);
        (c.permitted, c.effective) = (0, 0);
        c
    }

    #[test]
    fn root_drops_its_capabilities_with_setuid() {
        let root = Credentials::ROOT;
        let www = root.setresuid(&Map, [Some(33); 3]).unwrap();
        assert_eq!((www.user, www.effective_user, www.saved_user, www.fs_user), (33, 33, 33, 33));
        assert_eq!((www.permitted, www.effective), (0, 0));
        assert_eq!(root.setuid(&Map, 70000), Err(EINVAL));
        assert_eq!(www.setuid(&Map, 0), Err(EPERM));
        let kept = root.set_keep_caps(1).unwrap().setresuid(&Map, [Some(33); 3]).unwrap();
        assert_eq!((kept.permitted, kept.effective), (CAP_ALL, 0));
        let back = root.setresuid(&Map, [None, Some(33), None]).unwrap();
        assert_eq!((back.permitted, back.effective), (CAP_ALL, 0));
        let again = back.setresuid(&Map, [None, Some(0), None]).unwrap();
        assert_eq!(again.effective, CAP_ALL);
    }

    #[test]
    fn unprivileged_users_move_among_their_own_ids() {
        let mut me = user(1000);
        me.saved_user = 2000;
        let swapped = me.setreuid(&Map, None, Some(2000)).unwrap();
        assert_eq!((swapped.user, swapped.effective_user, swapped.saved_user), (1000, 2000, 2000));
        assert_eq!(me.setreuid(&Map, Some(3000), None), Err(EPERM));
        assert_eq!(me.setuid(&Map, 2000).unwrap().effective_user, 2000);
        assert_eq!(me.setfsuid(&Map, 3000).fs_user, 1000);
        assert_eq!(me.setfsuid(&Map, 2000).fs_user, 2000);
        assert_eq!(me.setgid(&Map, 5), Err(EPERM));
        assert_eq!(me.setgroups(&Map, &[1], true), Err(EPERM));
        assert_eq!(Credentials::ROOT.setgroups(&Map, &[1, 2], false), Err(EPERM));
        assert_eq!(Credentials::ROOT.setgroups(&Map, &[1, 70000], true), Err(EINVAL));
        assert_eq!(Credentials::ROOT.setgroups(&Map, &[1, 2], true).unwrap().groups(), &[1, 2]);
    }

    #[test]
    fn fs_user_changes_move_the_fs_capabilities() {
        let root = Credentials::ROOT;
        let away = root.setfsuid(&Map, 1000);
        assert_eq!(away.effective, CAP_ALL & !CAP_FS_MASK);
        assert_eq!(away.setfsuid(&Map, 0).effective, CAP_ALL);
    }

    #[test]
    fn capset_only_narrows() {
        let root = Credentials::ROOT;
        let sets = Sets { permitted: 1 << CAP_CHOWN, effective: 1 << CAP_CHOWN, inheritable: 0 };
        let narrow = root.capset(sets).unwrap();
        assert_eq!(narrow.sets(), sets);
        let wider = Sets { permitted: 3, ..sets };
        assert_eq!(narrow.capset(wider), Err(EPERM));
        let beyond = Sets { effective: 3, ..sets };
        assert_eq!(narrow.capset(beyond), Err(EPERM));
        let inherit = Sets { inheritable: 1 << CAP_SETUID, ..sets };
        assert_eq!(narrow.capset(inherit), Err(EPERM));
        // Bits past the last capability ask for nothing: `capset` of every
        // bit is a `capset` of every capability.
        let every = Sets { permitted: u64::MAX, effective: u64::MAX, inheritable: 0 };
        assert_eq!(root.capset(every), Ok(root));
        let past = Sets { effective: sets.effective | 1 << 63, ..sets };
        assert_eq!(narrow.capset(past).unwrap().sets(), sets);
        let bounded = root.drop_bounding(u64::from(CAP_SETUID)).unwrap();
        let inherit = Sets { inheritable: 1 << CAP_SETUID, ..root.sets() };
        assert_eq!(bounded.capset(inherit), Err(EPERM));
        assert_eq!(narrow.drop_bounding(1), Err(EPERM));
        assert_eq!(root.drop_bounding(41), Err(EINVAL));
    }

    #[test]
    fn ambient_needs_permitted_and_inheritable() {
        let root = Credentials::ROOT;
        let raise = PR_CAP_AMBIENT_RAISE;
        assert_eq!(root.ambient(raise, 0, [0, 0]), Err(EPERM));
        let inheriting = root.capset(Sets { inheritable: 1, ..root.sets() }).unwrap();
        let (_, raised) = inheriting.ambient(raise, 0, [0, 0]).unwrap();
        assert_eq!(raised.ambient, 1);
        assert_eq!(raised.ambient(PR_CAP_AMBIENT_IS_SET, 0, [0, 0]).unwrap().0, 1);
        assert_eq!(raised.ambient(PR_CAP_AMBIENT_CLEAR_ALL, 0, [0, 0]).unwrap().1.ambient, 0);
        assert_eq!(raised.ambient(9, 0, [0, 0]), Err(EINVAL));
        assert_eq!(raised.ambient(raise, 0, [1, 0]), Err(EINVAL));
        let dropped = raised.capset(Sets { inheritable: 0, ..raised.sets() }).unwrap();
        assert_eq!(dropped.ambient, 0);
    }

    #[test]
    fn securebits_lock() {
        let root = Credentials::ROOT;
        let locked = root.set_securebits(0x30).unwrap();
        assert!(locked.keeps_caps());
        assert_eq!(locked.set_keep_caps(0), Err(EPERM));
        assert_eq!(locked.set_securebits(0x20), Err(EPERM));
        assert_eq!(locked.set_securebits(0x10), Err(EPERM));
        assert_eq!(root.set_securebits(0x100), Err(EPERM));
        assert_eq!(user(5).set_securebits(1), Err(EPERM));
    }

    #[test]
    fn exec_gives_root_its_bounding_set() {
        let root = Credentials::ROOT;
        let ran = root.exec(None, None, None, false).unwrap().credentials;
        assert_eq!((ran.permitted, ran.effective), (CAP_ALL, CAP_ALL));
        let www = user(33).exec(None, None, None, false).unwrap().credentials;
        assert_eq!((www.permitted, www.effective), (0, 0));
        let suid = user(33).exec(Some(0), None, None, false).unwrap().credentials;
        assert_eq!((suid.effective_user, suid.saved_user, suid.effective), (0, 0, CAP_ALL));
        let nnp = user(33).exec(Some(0), None, None, true).unwrap().credentials;
        assert_eq!((nnp.effective_user, nnp.effective), (33, 0));
        let noroot = root.set_securebits(1).unwrap().exec(None, None, None, false).unwrap();
        assert_eq!(noroot.credentials.permitted, 0);
        let kept = root.set_keep_caps(1).unwrap().exec(None, None, None, false).unwrap();
        assert!(!kept.credentials.keeps_caps());
    }

    #[test]
    fn a_program_with_more_than_its_runner_is_told_so() {
        let secure = |who: Credentials, set_user, set_group, file, no_new_privs| {
            who.exec(set_user, set_group, file, no_new_privs).unwrap().secure
        };
        let (root, www) = (Credentials::ROOT, user(33));
        // The same user again, and root, whose capabilities are its own.
        assert!(!secure(www, None, None, None, false) && !secure(root, None, None, None, false));
        // Another user or group, root's or not, root as another one too.
        assert!(secure(www, Some(0), None, None, false));
        assert!(secure(www, Some(34), None, None, false));
        assert!(secure(www, None, Some(4), None, false));
        assert!(secure(root, Some(33), None, None, false));
        // File capabilities, effective at once or to be made so.
        for effective in [false, true] {
            let caps = FileCaps { permitted: 1, inheritable: 0, effective };
            assert!(secure(www, None, None, Some(caps), false));
            assert!(!secure(root, None, None, Some(caps), false));
        }
        // A runner that kept its effective user apart from its real one.
        let apart = www.setresuid(&Map, [None; 3]).unwrap();
        let apart = Credentials { effective_user: 34, ..apart };
        assert!(secure(apart, None, None, None, false));
        // `no_new_privs` leaves the program nothing its runner lacked, and
        // ambient capabilities are its runner's gift.
        assert!(!secure(www, Some(33), None, None, true));
        let ambient = Credentials { permitted: 1, inheritable: 1, ambient: 1, ..www };
        assert!(!secure(ambient, None, None, None, false));
    }

    #[test]
    fn access_asks_as_the_real_user() {
        let suid = user(1000).exec(Some(0), Some(0), None, false).unwrap().credentials;
        assert_eq!((suid.fs_user, suid.fs_group, suid.effective), (0, 0, CAP_ALL));
        assert_eq!(suid.real_access(), (1000, 1000, 0));
        // Root that acts as another user for now is asked as root.
        let away = Credentials::ROOT.setresuid(&Map, [None, Some(33), None]).unwrap();
        assert_eq!((away.fs_user, away.effective), (33, 0));
        assert_eq!(away.real_access(), (0, 0, CAP_ALL));
        let fixed = 1 << SECBIT_NO_SETUID_FIXUP;
        let apart = Credentials { securebits: fixed, effective: 1, ..suid };
        assert_eq!(apart.real_access(), (1000, 1000, 1));
    }

    #[test]
    fn a_parents_end_signals_no_one_with_other_credentials() {
        let (root, www) = (Credentials::ROOT, user(33));
        assert!(!root.leaves_parent(&root) && !www.leaves_parent(&www));
        assert!(root.leaves_parent(&www) && www.leaves_parent(&root));
        // Fewer capabilities, and the real user alone, change nothing.
        let fewer = root.capset(Sets::default()).unwrap();
        assert!(!root.leaves_parent(&fewer) && fewer.leaves_parent(&root));
        assert!(!www.leaves_parent(&Credentials { user: 0, ..www }));
        assert!(www.leaves_parent(&Credentials { fs_group: 4, ..www }));
    }

    #[test]
    fn ids_let_a_process_reach_its_own_users_processes() {
        let ids = |users: [u32; 3], groups: [u32; 3]| Ids {
            users: users.map(Some),
            groups: groups.map(Some),
        };
        let alice = ids([1000; 3], [1000; 3]);
        let bob = ids([1001; 3], [1000; 3]);
        let root = ids([0; 3], [0; 3]);
        for reach in [Reach::Signal, Reach::Schedule, Reach::Limits, Reach::Trace] {
            assert!(alice.may(&alice, reach));
            assert!(!alice.may(&bob, reach) && !alice.may(&root, reach));
            // Without the capability, root is a user as any other.
            assert!(!root.may(&alice, reach));
        }
        // A set-user-ID program alice runs: hers to signal and schedule by
        // its real user, and not to look into.
        let ran = ids([1000, 0, 0], [1000; 3]);
        assert!(alice.may(&ran, Reach::Signal) && alice.may(&ran, Reach::Schedule));
        assert!(!alice.may(&ran, Reach::Limits) && !alice.may(&ran, Reach::Trace));
        // One that gave its real user up but may take it again from its
        // saved one.
        let kept = ids([33, 33, 1000], [1000; 3]);
        assert!(alice.may(&kept, Reach::Signal) && !alice.may(&kept, Reach::Schedule));
        // Another group is enough to keep it from being looked into.
        let group = ids([1000; 3], [1000, 4, 4]);
        assert!(!alice.may(&group, Reach::Trace) && alice.may(&group, Reach::Signal));
        // An id that is none of the space's is no other's.
        let none = Ids { users: [None; 3], groups: [None; 3] };
        for reach in [Reach::Signal, Reach::Schedule, Reach::Limits, Reach::Trace] {
            assert!(!none.may(&none, reach) && !alice.may(&none, reach));
        }
    }

    #[test]
    fn a_map_joined_from_inside_one_gives_back_no_capability() {
        let narrow = Credentials::ROOT.drop_bounding(u64::from(CAP_SETUID)).unwrap().bounding;
        let joined = Credentials::root_within(narrow);
        assert!(joined.bounded_by(narrow) && joined.fit(&Map));
        assert!(joined.user == 0 && !joined.capable(CAP_SETUID) && joined.capable(CAP_CHOWN));
        assert_eq!(Credentials::root_within(u64::MAX), Credentials::ROOT);
        assert_eq!(Credentials::root_within(0).permitted, 0);
    }

    #[test]
    fn exec_reads_file_capabilities() {
        let mut v2 = [0u8; 20];
        v2[..4].copy_from_slice(&(REVISION_2 | FLAGS_EFFECTIVE).to_le_bytes());
        v2[4..8].copy_from_slice(&(1u32 << CAP_CHOWN).to_le_bytes());
        let caps = FileCaps::parse(&v2).unwrap();
        assert_eq!(caps, FileCaps { permitted: 1, inheritable: 0, effective: true });
        let ran = user(33).exec(None, None, Some(caps), false).unwrap().credentials;
        assert_eq!((ran.permitted, ran.effective), (1, 1));
        let bounded = Credentials { bounding: 0, ..user(33) };
        assert_eq!(bounded.exec(None, None, Some(caps), false), Err(EPERM));
        let mut v3 = [0u8; 24];
        v3[..20].copy_from_slice(&v2);
        v3[..4].copy_from_slice(&REVISION_3.to_le_bytes());
        assert!(!FileCaps::parse(&v3).unwrap().effective);
        v3[20..].copy_from_slice(&1000u32.to_le_bytes());
        assert_eq!(FileCaps::parse(&v3), None);
        assert_eq!(FileCaps::parse(&v2[..12]), None);
    }

    #[test]
    fn set_credentials_checks_fit_and_reach() {
        let root = Credentials::ROOT;
        assert!(root.fit(&Map));
        assert!(!Credentials { user: 70000, ..root }.fit(&Map));
        assert!(!Credentials { effective: CAP_ALL, permitted: 1, ..root }.fit(&Map));
        let www = user(33);
        assert!(root.may_become(&www));
        assert!(!www.may_become(&root));
        assert!(www.may_become(&www));
        assert!(!www.may_become(&Credentials { group_count: 1, groups: [5; GROUPS_MAX], ..www }));
    }

    #[test]
    fn restored_credentials_stay_in_the_bounding_set_given() {
        let spec = Credentials::ROOT.drop_bounding(u64::from(CAP_SETUID)).unwrap().bounding;
        let without = |set: u64| set & !(1 << CAP_SETUID);
        let narrow = Credentials {
            permitted: without(CAP_ALL),
            effective: without(CAP_ALL),
            inheritable: 0,
            bounding: spec,
            ambient: 0,
            ..Credentials::ROOT
        };
        assert!(narrow.bounded_by(spec));
        assert!(!Credentials::ROOT.bounded_by(spec));
        for widened in [
            Credentials { permitted: CAP_ALL, ..narrow },
            Credentials { effective: CAP_ALL, permitted: CAP_ALL, ..narrow },
            Credentials { inheritable: 1 << CAP_SETUID, ..narrow },
            Credentials { bounding: CAP_ALL, ..narrow },
        ] {
            assert!(!widened.bounded_by(spec));
        }
        assert!(Credentials { bounding: spec, ..user(33) }.bounded_by(spec));
    }

    #[test]
    fn blocks_hold_credentials() {
        let mut given = Credentials::ROOT.setgroups(&Map, &[4, 5], true).unwrap();
        given.ambient = 0;
        given.user = 7;
        given.securebits = 0x10;
        let mut block = [0xaa; BLOCK_SIZE];
        given.write(&mut block);
        assert_eq!(Credentials::read(&block), given);
        assert_eq!(block[Block::OFFSET_PERMITTED + 5], 1);
    }
}
