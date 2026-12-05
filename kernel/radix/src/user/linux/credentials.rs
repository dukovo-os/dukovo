// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Linux's credential calls for a process in a user map (ADR 0632): its
//! users, groups, capabilities and securebits there, which these change by
//! Linux's rules ([`radix_linux::credentials`]). `system` sends each call
//! here when the caller has a place in a map ([`Inside`]); a process in
//! none keeps the rules `system` gives it.
//!
//! Each change makes a new record of the process's credentials and puts
//! it in place of the old one whole ([`change_inside`]); a file call
//! already under way keeps the record it began with.

use radix_linux::credentials::{Credentials, GROUPS_MAX, Sets};
use radix_linux::errno::{EINVAL, ESRCH};
use radix_linux::system::{self as lx, CapSets};
use radix_vfs::mem::KArc;
use radix_vfs::owners::OVERFLOW_ID;

use super::{Result, copy_in, copy_out, fail};
use crate::user::UserRef;
use crate::user::credentials::change_inside;
use crate::user::process::ProcessObject;
use crate::user::users::Inside;

/// Makes the change `change` asks of the credentials of `process` inside
/// its map, and answers what it gives: an errno is the call's.
fn change(
    process: &ProcessObject,
    change: impl Fn(&Credentials, &Inside) -> core::result::Result<(u64, Credentials), i32>,
) -> Result<u64> {
    change_inside(process, |inside| change(&inside.credentials, inside)).or_else(fail)
}

/// The id a Linux call gives as -1 for none.
fn given(id: u64) -> Option<u32> {
    let id = id as u32;
    (id != u32::MAX).then_some(id)
}

/// `setuid(id)`, and `setgid(id)` with `group`.
pub fn set_id(process: &ProcessObject, id: u64, group: bool) -> Result<u64> {
    change(process, |now, inside| {
        let map = &*inside.map;
        let id = id as u32;
        let new = if group { now.setgid(map, id) } else { now.setuid(map, id) };
        new.map(|new| (0, new))
    })
}

/// `setreuid` and `setresuid` with two or three `ids`, and with `group`
/// `setregid` and `setresgid`.
pub fn set_ids(process: &ProcessObject, ids: &[u64], group: bool) -> Result<u64> {
    change(process, |now, inside| {
        let map = &*inside.map;
        let new = match (ids, group) {
            (&[real, effective], false) => now.setreuid(map, given(real), given(effective)),
            (&[real, effective], true) => now.setregid(map, given(real), given(effective)),
            (&[a, b, c], false) => now.setresuid(map, [given(a), given(b), given(c)]),
            (&[a, b, c], true) => now.setresgid(map, [given(a), given(b), given(c)]),
            _ => Err(EINVAL),
        };
        new.map(|new| (0, new))
    })
}

/// `setfsuid(id)`, and `setfsgid(id)` with `group`: the file-system id as
/// it was, whether it changed or not.
pub fn set_fs_id(process: &ProcessObject, id: u64, group: bool) -> Result<u64> {
    change(process, |now, inside| {
        let map = &*inside.map;
        let id = id as u32;
        if group {
            Ok((u64::from(now.fs_group), now.setfsgid(map, id)))
        } else {
            Ok((u64::from(now.fs_user), now.setfsuid(map, id)))
        }
    })
}

/// The id `id`, of a group if `group`, as a process in `inside`'s map sees
/// it: Linux's overflow id for one the map holds none of, as
/// `from_kuid_munged` gives it, which is every id until a map made by
/// `unshare(CLONE_NEWUSER)` has its ranges.
fn shown(inside: &Inside, group: bool, id: u32) -> u32 {
    let held = if group { inside.map.map.has_group(id) } else { inside.map.map.has_user(id) };
    if held { id } else { OVERFLOW_ID }
}

/// `getuid`, `geteuid`, `getgid` and `getegid`.
pub fn get_id(inside: &Inside, group: bool, effective: bool) -> u64 {
    let now = &inside.credentials;
    u64::from(shown(
        inside,
        group,
        match (group, effective) {
            (false, false) => now.user,
            (false, true) => now.effective_user,
            (true, false) => now.group,
            (true, true) => now.effective_group,
        },
    ))
}

/// `getresuid(ruid, euid, suid)`, and `getresgid` with `group`.
pub fn get_res_ids(inside: &Inside, at: &[u64], group: bool) -> Result<u64> {
    let now = &inside.credentials;
    let ids = if group {
        [now.group, now.effective_group, now.saved_group]
    } else {
        [now.user, now.effective_user, now.saved_user]
    };
    for (&address, id) in at.iter().zip(ids) {
        copy_out(address, &shown(inside, group, id).to_le_bytes())?;
    }
    Ok(0)
}

/// `getgroups(size, list)`: a size of 0 only counts them, and one too
/// small is EINVAL.
pub fn getgroups(inside: &Inside, size: u64, list: u64) -> Result<u64> {
    let now = &inside.credentials;
    let groups = now.groups();
    let Ok(size) = usize::try_from(size as i32) else { return fail(EINVAL) };
    if size == 0 || groups.is_empty() {
        return Ok(groups.len() as u64);
    }
    if size < groups.len() {
        return fail(EINVAL);
    }
    let mut bytes = [0u8; GROUPS_MAX * 4];
    for (n, group) in groups.iter().enumerate() {
        bytes[4 * n..4 * n + 4].copy_from_slice(&shown(inside, true, *group).to_le_bytes());
    }
    copy_out(list, &bytes[..groups.len() * 4])?;
    Ok(groups.len() as u64)
}

/// `setgroups(size, list)`: with CAP_SETGID, once the map's groups are
/// set, each group in the map; EINVAL past [`GROUPS_MAX`].
pub fn setgroups(process: &ProcessObject, size: u64, list: u64) -> Result<u64> {
    let Ok(size) = usize::try_from(size as i32) else { return fail(EINVAL) };
    if size > GROUPS_MAX {
        return fail(EINVAL);
    }
    let mut bytes = [0u8; GROUPS_MAX * 4];
    copy_in(list, &mut bytes[..size * 4])?;
    let mut groups = [0u32; GROUPS_MAX];
    for (n, word) in bytes[..size * 4].as_chunks::<4>().0.iter().enumerate() {
        groups[n] = u32::from_le_bytes(*word);
    }
    change(process, |now, inside| {
        let map = &*inside.map;
        now.setgroups(map, &groups[..size], map.may_setgroups()).map(|new| (0, new))
    })
}

/// `prctl`'s capability and securebits options, `option` with its
/// arguments `a`, for `process`, whose place in its map is `inside`: none
/// for an option that is not one of them.
pub fn prctl(
    process: &ProcessObject,
    inside: &Inside,
    option: u32,
    a: &[u64],
) -> Option<Result<u64>> {
    use radix_linux::credentials as c;
    let arg = a[1];
    let now = &inside.credentials;
    Some(match option {
        lx::PR_CAPBSET_READ if arg <= lx::CAP_LAST_CAP => {
            Ok(u64::from(now.bounding & (1 << arg) != 0))
        }
        lx::PR_CAPBSET_READ => fail(EINVAL),
        lx::PR_CAPBSET_DROP => change(process, |now, _| now.drop_bounding(arg).map(|new| (0, new))),
        c::PR_GET_KEEPCAPS => Ok(u64::from(now.keeps_caps())),
        c::PR_SET_KEEPCAPS => change(process, |now, _| now.set_keep_caps(arg).map(|new| (0, new))),
        c::PR_GET_SECUREBITS => Ok(u64::from(now.securebits)),
        c::PR_SET_SECUREBITS => {
            change(process, |now, _| now.set_securebits(arg).map(|new| (0, new)))
        }
        c::PR_CAP_AMBIENT => change(process, |now, _| now.ambient(arg, a[2], [a[3], a[4]])),
        _ => return None,
    })
}

/// `capget`'s sets for process `pid` (0 or the caller's own: `own`):
/// the caller's inside its map, or another process's in the same map.
/// ESRCH for one in another map or in none, which this map does not
/// show.
pub fn capget(inside: &Inside, user: &UserRef, pid: u64, own: bool) -> Result<CapSets> {
    if own {
        return Ok(inside.credentials.sets().into());
    }
    let Ok(process) = crate::user::posix::find_process(&user.process, pid) else {
        return fail(ESRCH);
    };
    match &process.credentials().inside {
        Some(theirs) if KArc::ptr_eq(&theirs.map, &inside.map) => {
            Ok(theirs.credentials.sets().into())
        }
        _ => fail(ESRCH),
    }
}

/// `capset` of the caller's own sets to `given`, by `capset(2)`'s rules;
/// with one record, a first-version caller's, the high halves are 0, as
/// Linux reads them.
pub fn capset(
    process: &ProcessObject,
    given: &[u8; 2 * lx::CAP_DATA_SIZE],
    records: usize,
) -> Result<u64> {
    let sets = Sets::from(CapSets::read(given, records, CapSets::default()));
    change(process, |now, _| now.capset(sets).map(|new| (0, new)))
}
