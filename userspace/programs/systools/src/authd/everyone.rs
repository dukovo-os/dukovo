// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folder in which every person of this computer may put, change and
//! take files, [`EVERYONE`](places::EVERYONE), and the group that it is for
//! (ADR 1234). Beside it each person has a Trash, so that what they throw
//! away there is moved and not copied, and stays its owner's.
//!
//! The group file names nobody in the group: every person's account is in
//! it ([`accounts::is_member`]), so a new account needs nothing more, and
//! the line never grows past what the C library reads.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, chown, lchown};
use std::path::Path;

use accounts::{EVERYONE_GROUP, GROUP, User};
use acl::{Acl, Entry, NO_ID, Tag};
use file_work::{places, trash};

use super::{Files, replace};
use crate::util;

/// What the folder is until it is whole, so that one that authd did not come
/// to finish is no half made one.
const NEW: &str = "/shared/.everyone.new";

/// Who may do what in the folder, as its mode: the group all, and anyone
/// else, such as the guest, look.
const MODE: u32 = 0o775;

/// Has what is made in the folder belong to its group.
const GIVES_GROUP: u32 = 0o2000;

/// The access list for what is made in the folder. It names the group too,
/// for what is in a folder that came from elsewhere with its own group.
fn list() -> Acl {
    let mut list = Acl::from_mode(MODE);
    list.set(Entry { tag: Tag::Group, id: EVERYONE_GROUP, perm: 7 });
    list.set(Entry { tag: Tag::Mask, id: NO_ID, perm: list.calc_mask() });
    list
}

/// Makes the group and the folder, those that are not there. One that is
/// there stays as somebody has it.
///
/// # Errors
///
/// Why they cannot be made, in words.
pub(super) fn make() -> Result<(), String> {
    let Files { mut groups, .. } = Files::read()?;
    if accounts::add_everyone(&mut groups)? {
        replace(GROUP, &groups.text(), 0o644)?;
    }
    if fs::symlink_metadata(places::EVERYONE).is_ok() {
        return Ok(());
    }
    let failed = |err: io::Error| {
        format!("cannot make {}: {}", places::EVERYONE, util::strip_os_error(&err))
    };
    make_at(Path::new(NEW), 0).map_err(failed)?;
    fs::rename(NEW, places::EVERYONE).map_err(failed)
}

/// Makes the Trash of `user` in [`SHARED`](places::SHARED), where only root
/// makes a folder, if it is not there.
///
/// # Errors
///
/// Why it cannot be made. What they throw away there is copied into the Trash
/// in their home then, and is theirs when it comes back.
pub(super) fn make_trash(user: &User) -> io::Result<()> {
    make_trash_in(Path::new(places::SHARED), user.uid, user.gid)
}

fn make_trash_in(shared: &Path, uid: u32, gid: u32) -> io::Result<()> {
    let path = shared.join(trash::on_drive(uid));
    match fs::DirBuilder::new().mode(0o700).create(&path) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    // Also one that an authd made and did not come to give away.
    if fs::symlink_metadata(&path)?.uid() == uid {
        Ok(())
    } else {
        lchown(&path, Some(uid), Some(gid))
    }
}

/// Makes the folder at `path`, `owner`'s and the group's.
fn make_at(path: &Path, owner: u32) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    match acl::write_default(path, Some(&list())) {
        // On a filesystem without lists the group has what programs give it.
        Err(err) if err.raw_os_error() == Some(libc::EOPNOTSUPP) => {}
        written => written?,
    }
    chown(path, Some(owner), Some(EVERYONE_GROUP))?;
    fs::set_permissions(path, fs::Permissions::from_mode(MODE | GIVES_GROUP))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_person_s_trash_is_made_once_and_is_closed_to_others() {
        let shared = std::env::temp_dir().join(format!("authd-shared-{}", std::process::id()));
        fs::create_dir(&shared).unwrap();
        let (uid, gid) = (sysapi::process::uid(), sysapi::process::gid());
        let trash = shared.join(format!(".Trash-{uid}"));
        let made = make_trash_in(&shared, uid, gid);
        let facts = fs::metadata(&trash).map(|facts| (facts.uid(), facts.mode() & 0o777));
        let kept = fs::write(trash.join("kept"), "").and_then(|()| {
            make_trash_in(&shared, uid, gid)?;
            fs::metadata(trash.join("kept"))
        });
        fs::remove_dir_all(&shared).unwrap();
        assert!(made.is_ok() && kept.is_ok(), "{made:?} {kept:?}");
        assert_eq!(facts.unwrap(), (uid, 0o700));
    }

    #[test]
    fn the_list_is_for_the_group_wherever_a_file_came_from() {
        let text: Vec<_> =
            list().entries.iter().map(|entry| (entry.tag, entry.id, entry.perm)).collect();
        let expected = [
            (Tag::UserObj, NO_ID, 7),
            (Tag::GroupObj, NO_ID, 7),
            (Tag::Group, EVERYONE_GROUP, 7),
            (Tag::Mask, NO_ID, 7),
            (Tag::Other, NO_ID, 5),
        ];
        assert_eq!(text, expected);
    }
}
