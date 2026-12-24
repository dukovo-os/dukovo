// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the service that answers a person's AI clients, actionsd(8),
//! keeps of them: which clients may do what in which app, and what each
//! has done.
//!
//! It runs as the person, and so do the programs that would like to write
//! themselves a yes, so its folder is where none of them can go:
//! [`FOLDER`] is root's, mode 0700, with a folder of the person's for each
//! account number. The service reaches its own by the descriptor authd
//! gives the session's window server for it, and by nothing else. That
//! descriptor acts for the person and not for root: what is made through
//! it is theirs, and a view made for them takes it.

use std::fs::{self, DirBuilder, Permissions};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;

use accounts::User;

use crate::{signin, util};

/// The folder of the accounts' folders, named by their numbers.
pub(super) const FOLDER: &str = "/system/state/actionsd";

/// The folder of `user`'s, made when it is missing, and open for them and
/// the groups `groups` with the names capability in `names`
/// ([`signin::open_folder`]).
///
/// # Errors
///
/// Why it cannot be made or opened, in words.
pub(super) fn open(names: u32, user: &User, groups: &[u32]) -> Result<OwnedFd, String> {
    let said = |why: String| format!("the folder of AI clients: {why}");
    let own = make_in(Path::new(FOLDER), user)
        .map_err(|err| said(format!("{FOLDER}/{}: {}", user.uid, util::strip_os_error(&err))))?;
    signin::open_folder(names, user, groups, &own).map_err(said)
}

/// Makes the folder of `user`'s in `folder`, and `folder`, when they are
/// missing: its path.
fn make_in(folder: &Path, user: &User) -> io::Result<String> {
    make(folder)?;
    // As it is for whoever made it before: root's alone.
    fs::set_permissions(folder, Permissions::from_mode(0o700))?;
    make_own(folder, user)
}

/// Makes the folder of `user`'s in `folder`, which is there and root's, for
/// them alone, when it is missing: its path.
pub(super) fn make_own(folder: &Path, user: &User) -> io::Result<String> {
    let own = folder.join(user.uid.to_string());
    if make(&own)? {
        std::os::unix::fs::chown(&own, Some(user.uid), Some(user.gid))?;
    }
    if !fs::symlink_metadata(&own)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(own.display().to_string())
}

/// Makes the folder at `path`, for its owner alone, unless it is there:
/// whether it did.
fn make(path: &Path) -> io::Result<bool> {
    match DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;

    use super::*;

    #[test]
    fn a_person_s_folder_is_made_once_where_no_one_but_root_goes() {
        let folder = std::env::temp_dir().join(format!("authd-ai-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        // The test's own numbers, which it may give a folder.
        let mine = fs::metadata("/proc/self").unwrap();
        let user = User {
            name: "ana".into(),
            uid: mine.uid(),
            gid: mine.gid(),
            full_name: String::new(),
            home: "/users/ana".into(),
            shell: String::new(),
        };
        let own = make_in(&folder, &user).unwrap();
        assert_eq!(Path::new(&own), folder.join(user.uid.to_string()));
        let first = fs::metadata(&own).unwrap();
        assert_eq!(first.mode() & 0o777, 0o700);
        assert_eq!((first.uid(), first.gid()), (user.uid, user.gid));
        assert_eq!(fs::metadata(&folder).unwrap().mode() & 0o777, 0o700);
        // The same one again, and never through a link in its place.
        let again = fs::metadata(make_in(&folder, &user).unwrap()).unwrap();
        assert_eq!(first.ino(), again.ino());
        fs::remove_dir(&own).unwrap();
        std::os::unix::fs::symlink("/tmp", &own).unwrap();
        assert!(make_in(&folder, &user).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }
}
