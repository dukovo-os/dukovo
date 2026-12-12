// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The accounts' pictures (ADR 1127).
//!
//! A person's picture is a file in [`accounts::PICTURES`], named by their
//! number, root's, mode 0644: the sign-in screen shows it to anyone at the
//! machine anyway. The person for their own account and root for any send
//! the picture as a descriptor with `set-picture`; authd reads it, checks
//! that it is a regular file, at most 512 KiB, a PNG or a JPEG that says it
//! is at most 4096 by 4096 pixels, and never decodes it. sessiond(8)
//! decodes it in a child of its own.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use accounts::picture::{self, MAX_BYTES};
use accounts::request::Answer;
use accounts::shown;

use crate::util;

use super::{Authd, Files, Peer};

/// Reads at most [`MAX_BYTES`] and one byte more from `file`, whose being
/// one byte too long is how a picture that is too long shows.
fn read_picture(file: &File) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0u8; MAX_BYTES + 1];
    let mut filled = 0;
    while filled < bytes.len() {
        let got = file.read_at(&mut bytes[filled..], filled as u64)?;
        if got == 0 {
            break;
        }
        filled += got;
    }
    bytes.truncate(filled);
    Ok(bytes)
}

/// Writes `bytes` as the picture at `path`, root's, mode 0644, through a
/// file of the same folder that is renamed over it, so that no one reads
/// half a picture. The folder is made when it is missing.
fn store(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new(accounts::PICTURES));
    match fs::DirBuilder::new().mode(0o755).create(folder) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    let new = path.with_extension("new");
    let written = (|| {
        let mut file =
            OpenOptions::new().write(true).create(true).truncate(true).mode(0o644).open(&new)?;
        file.set_permissions(fs::Permissions::from_mode(0o644))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&new, path)
    })();
    if written.is_err() {
        // The first failure is the one said.
        let _ = fs::remove_file(&new);
    }
    written
}

/// Deletes the picture of the account numbered `uid`: none is no error.
pub(super) fn forget(uid: u32) {
    let path = accounts::picture_of(uid);
    if let Err(err) = fs::remove_file(&path)
        && err.kind() != io::ErrorKind::NotFound
    {
        eprintln!("authd: cannot remove {}: {}", path.display(), util::strip_os_error(&err));
    }
}

/// Whether the account numbered `uid` has a picture.
pub(super) fn has(uid: u32) -> bool {
    accounts::picture_of(uid).is_file()
}

/// The checked bytes of the picture in `descriptors`, or the words that
/// refuse it.
fn taken(descriptors: Vec<OwnedFd>) -> Result<Vec<u8>, String> {
    let [descriptor] = <[OwnedFd; 1]>::try_from(descriptors)
        .map_err(|_| String::from("set-picture takes exactly one file"))?;
    let file = File::from(descriptor);
    let regular = file.metadata().is_ok_and(|metadata| metadata.file_type().is_file());
    if !regular {
        return Err("a picture is a regular file".into());
    }
    let bytes = read_picture(&file)
        .map_err(|err| format!("cannot read the picture: {}", util::strip_os_error(&err)))?;
    picture::size_of(&bytes)?;
    Ok(bytes)
}

impl Authd {
    /// `set-picture`: sets or removes account `name`'s picture, as the
    /// person's own or root's, with the one file client `i` sent.
    pub(super) fn set_picture(
        &mut self,
        i: usize,
        files: &Files,
        name: &str,
        remove: bool,
        peer: Peer,
    ) -> Answer {
        let descriptors = std::mem::take(&mut self.clients[i].descriptors);
        let Some(user) = files.user(name) else {
            return Answer::Refused(format!("there is no account {}", shown(name)));
        };
        if !peer.is_root() && peer.user != user.uid {
            let why = "only an administrator, inside elevate, or the person themselves sets a \
                       picture";
            return Answer::Refused(why.into());
        }
        if !user.is_person() || files.is_guest(user) {
            return Answer::Refused(format!("{} is not a person's account", shown(name)));
        }
        if remove {
            forget(user.uid);
            audit!(
                "removed the picture of {name} ({}), for process {} (user {})",
                user.uid,
                peer.process,
                peer.user
            );
            return Answer::Done(String::new());
        }
        let bytes = match taken(descriptors) {
            Ok(bytes) => bytes,
            Err(why) => return Answer::Refused(why),
        };
        let path = accounts::picture_of(user.uid);
        if let Err(err) = store(&path, &bytes) {
            let why = format!("cannot write {}: {}", path.display(), util::strip_os_error(&err));
            return Answer::Refused(why);
        }
        audit!(
            "set the picture of {name} ({}), {} bytes, for process {} (user {})",
            user.uid,
            bytes.len(),
            peer.process,
            peer.user
        );
        Answer::Done(String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0, 0, 0, 13];
        bytes.extend(b"IHDR");
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("authd-pictures-{}-{name}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn descriptor_of(bytes: &[u8], at: &Path) -> OwnedFd {
        fs::write(at, bytes).unwrap();
        File::open(at).unwrap().into()
    }

    #[test]
    fn one_picture_file_that_passes_the_rules_is_taken() {
        let folder = folder("taken");
        let bytes = png_header(64, 48);
        let file = descriptor_of(&bytes, &folder.join("a.png"));
        assert_eq!(taken(vec![file]), Ok(bytes));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_picture_the_rules_refuse_is_refused_in_their_words() {
        let folder = folder("refused");
        let at = |name: &str| folder.join(name);
        assert_eq!(
            taken(vec![descriptor_of(b"GIF89a", &at("gif"))]),
            Err(picture::WRONG_KIND.into())
        );
        let large = descriptor_of(&png_header(4097, 10), &at("large"));
        assert_eq!(taken(vec![large]), Err(picture::TOO_LARGE.into()));
        let mut long = png_header(8, 8);
        long.resize(MAX_BYTES + 1, 0);
        assert_eq!(taken(vec![descriptor_of(&long, &at("long"))]), Err(picture::TOO_LONG.into()));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_folder_or_no_file_or_two_files_are_refused() {
        let folder = folder("kinds");
        let directory: OwnedFd = File::open(&folder).unwrap().into();
        assert!(taken(vec![directory]).is_err());
        assert!(taken(Vec::new()).is_err());
        let bytes = png_header(8, 8);
        let two = vec![
            descriptor_of(&bytes, &folder.join("one")),
            descriptor_of(&bytes, &folder.join("two")),
        ];
        assert!(taken(two).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_stored_picture_is_world_readable_and_replaces_the_old_one() {
        let folder = folder("stored");
        let path = folder.join("pictures").join("1001");
        store(&path, b"first").unwrap();
        store(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o644);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }
}
