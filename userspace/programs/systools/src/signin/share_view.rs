// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The view that is the root of an NFS worker (ADR 0343): the folder of each
//! share, and nothing else of the tree.
//!
//! authd opens these folders with its right to pass every other one, since a
//! share is reached whatever the modes of the folders above it say. A share
//! is its own folder, and no link leads out of it: its path is gone along one
//! part at a time, and each of them has to be a folder itself. A share whose
//! folder is not to be had so is left out, and authd's log says which and
//! why. The `nfsd` boot test covers it.

use std::io;

use accounts::User;
use manifest::shares::{Share, nfs_key};
use radix_abi::capability;
use radix_abi::{Status, directory, names};
use sysapi::dir::Dir;

use crate::sys::{self, SYS};
use crate::util;

/// Builds the view of a worker that is `user`'s, with the groups `groups`, in
/// `view`: the folder of each of `shares` at `.nfs-` and its key. `root` acts
/// for them without the right to pass every folder, and so does the view:
/// below a share, the owners and modes of its files decide. `scratch` is an
/// empty slot.
///
/// # Errors
///
/// Why it cannot be built, in words.
pub(super) fn build(
    (names, user, groups): (u32, &User, &[u8]),
    [root, view, scratch]: [u32; 3],
    shares: &[Share],
) -> Result<(), String> {
    let failed =
        |what: String| move |status: Status| format!("{what}: {}", sys::status_name(status.0));
    directory::make_view(&SYS, root, view).map_err(failed("making its view".into()))?;
    for share in shares {
        let folder = match open(share) {
            Ok(folder) => folder,
            Err(err) => {
                let (name, why) = (&share.name, util::strip_os_error(&err));
                eprintln!("authd: NFS goes without the share {name}, {}: {why}", share.folder);
                continue;
            }
        };
        let slot = sysapi::kernel::slot_of(&folder);
        names::stamp(&SYS, names, slot, scratch, user.uid, user.gid, groups)
            .map_err(failed(format!("stamping {}", share.folder)))?;
        let at = format!(".nfs-{:016x}", nfs_key(&share.name));
        let attached = directory::attach(&SYS, view, at.as_bytes(), scratch, false);
        let _ = capability::delete(&SYS, scratch);
        attached.map_err(failed(format!("attaching {}", share.folder)))?;
    }
    Ok(())
}

/// The folder of `share`.
fn open(share: &Share) -> io::Result<Dir> {
    let mut folder = Dir::open("/")?;
    for name in share.folder.split('/').filter(|name| !name.is_empty()) {
        folder = folder.dir_at(name)?;
    }
    if !share.is_of(folder.stat()?.st_ino) {
        return Err(io::Error::other("another folder is there"));
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{MetadataExt, symlink};
    use std::path::{Path, PathBuf};

    use super::*;

    /// A folder of a test's own, gone after it.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            // Where no part of the path is a link.
            let path = std::env::temp_dir().canonicalize().unwrap();
            let path = path.join(format!("authd-share-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir(&path).unwrap();
            Scratch(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A share of the folder at `path`.
    fn share(path: &Path) -> Share {
        let folder = path.to_str().unwrap();
        let text = format!("[[share]]\nname = \"Pictures\"\nfolder = \"{folder}\"\n");
        manifest::shares::from_toml(&text).unwrap().shares.remove(0)
    }

    #[test]
    fn a_share_is_its_own_folder_and_no_link_leads_out_of_it() {
        let place = Scratch::new("links");
        let at = |path: &str| place.0.join(path);
        fs::create_dir_all(at("home/pictures/lake")).unwrap();
        fs::create_dir_all(at("other/lake")).unwrap();
        let opened = |path: &str| open(&share(&at(path)));
        let folder = opened("home/pictures/lake").unwrap().stat().unwrap();
        assert_eq!(folder.st_ino, fs::metadata(at("home/pictures/lake")).unwrap().ino());
        // A link at the end of the path, and one on the way.
        symlink(at("other"), at("home/link")).unwrap();
        assert!(opened("home/link").is_err());
        assert!(opened("home/link/lake").is_err());
        fs::rename(at("home/pictures"), at("home/moved")).unwrap();
        symlink("../other", at("home/pictures")).unwrap();
        assert!(opened("home/pictures").is_err());
        assert!(opened("home/pictures/lake").is_err());
        assert!(opened("home/moved/lake").is_ok());
        // Another folder at the path is not the one that was shared.
        let moved = share(&at("home/moved/lake"));
        let noted = |inode| Share { inode: Some(inode), ..moved.clone() };
        assert!(open(&noted(folder.st_ino)).is_ok());
        assert!(open(&noted(folder.st_ino + 1)).is_err());
        // What is no folder is no share.
        fs::write(at("home/file"), "").unwrap();
        assert!(opened("home/file").is_err());
    }
}
