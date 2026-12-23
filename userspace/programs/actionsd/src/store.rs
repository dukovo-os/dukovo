// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files that outlast the service, in the folder authd(8) opened for
//! the account (`/system/state/actionsd/NUMBER`). The service reaches it by
//! that descriptor alone, and no program of the person's walks into it, so
//! nothing here checks who wrote a file.
//!
//! A file is written whole beside the old one and takes its place by its
//! name, so a power cut leaves one or the other. One that does not read is
//! kept under another name, and the service begins without it: a grant that
//! is lost is only asked for again.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsFd;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sysapi::dir::Dir;

/// How many bytes a file has at the most. What the person decided fits
/// many times over, since each part of it took a press of theirs.
const FILE_MOST: u64 = 16 << 20;

/// The form of a file, which begins with it: one of another form than `N`
/// does not read, and the store keeps it beside.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct Version<const N: u32>;

impl<const N: u32> TryFrom<u32> for Version<N> {
    type Error = String;

    fn try_from(version: u32) -> Result<Version<N>, String> {
        if version == N { Ok(Version) } else { Err(format!("it is of version {version}, not {N}")) }
    }
}

impl<const N: u32> From<Version<N>> for u32 {
    fn from(_: Version<N>) -> u32 {
        N
    }
}

/// The folder the service keeps its files in.
#[derive(Debug)]
pub struct Store {
    folder: Dir,
}

impl Store {
    /// The store in `folder`.
    pub fn new(folder: Dir) -> Store {
        Store { folder }
    }

    /// The folder.
    pub fn folder(&self) -> &Dir {
        &self.folder
    }

    /// What the file `name` holds, or what there is without one; and, for
    /// the log, why a file that is there was not read.
    pub fn read<T: DeserializeOwned + Default>(&self, name: &str) -> (T, Option<String>) {
        let why = match self.folder.read(name, FILE_MOST) {
            Ok((bytes, _)) => match serde_json::from_slice(&bytes) {
                Ok(value) => return (value, None),
                Err(error) => error.to_string(),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => return (T::default(), None),
            Err(error) => error.to_string(),
        };
        let aside = format!("{name}.unread");
        let kept = match self.folder.rename(name, &aside) {
            Ok(()) => format!("it is kept as {aside}"),
            Err(error) => format!("it could not be kept as {aside}: {error}"),
        };
        (T::default(), Some(format!("{name} does not read: {why}; {kept}")))
    }

    /// Writes `value` as the file `name`.
    ///
    /// # Errors
    ///
    /// What the file system says, as on a full disk; the old file is there
    /// still.
    pub fn write<T: Serialize>(&self, name: &str, value: &T) -> io::Result<()> {
        let bytes = serde_json::to_vec(value)?;
        if bytes.len() as u64 > FILE_MOST {
            return Err(io::Error::other(format!("{name}: too large")));
        }
        replace(&self.folder, name, &bytes)
    }
}

/// Puts `bytes` in the file `name` of `folder`, in the place of what it
/// held, all of it or none.
///
/// # Errors
///
/// What the file system says; the old file is there still.
pub fn replace(folder: &Dir, name: &str, bytes: &[u8]) -> io::Result<()> {
    let beside = format!("{name}.new");
    let made = match folder.create_new(&beside, 0o600) {
        // What a start that was cut off left.
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            folder.unlink(&beside)?;
            folder.create_new(&beside, 0o600)?
        }
        made => made?,
    };
    let mut file = File::from(made);
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    written.and_then(|()| folder.rename(&beside, name)).inspect_err(|_| {
        // The error that is told is why there is no new file; what is left
        // of it goes at the next write.
        let _ = folder.unlink(&beside);
    })?;
    // The name is the folder's, so a grant the person took back stays gone
    // after a power cut only once the folder is on the disk too.
    File::from(folder.as_fd().try_clone_to_owned()?).sync_all()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::samples::Scratch;

    #[test]
    fn a_file_is_read_as_it_was_written_and_nobody_else_s_to_read() {
        let scratch = Scratch::new("store-write");
        let store = Store::new(scratch.dir());
        assert_eq!(store.read::<Vec<u32>>("numbers.json"), (vec![], None));
        store.write("numbers.json", &vec![1, 2]).unwrap();
        store.write("numbers.json", &vec![3]).unwrap();
        assert_eq!(store.read::<Vec<u32>>("numbers.json"), (vec![3], None));
        let mode = std::fs::metadata(scratch.path.join("numbers.json")).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
        assert_eq!(store.folder().names().unwrap(), ["numbers.json"]);
    }

    #[test]
    fn a_file_that_does_not_read_is_kept_beside_and_the_store_begins_empty() {
        let scratch = Scratch::new("store-unread");
        let store = Store::new(scratch.dir());
        for bad in ["{\"cut", "[\"text\"]"] {
            std::fs::write(scratch.path.join("numbers.json"), bad).unwrap();
            let (value, why) = store.read::<Vec<u32>>("numbers.json");
            assert!(value.is_empty());
            let why = why.unwrap();
            assert!(why.starts_with("numbers.json does not read: "), "{why}");
            let aside = scratch.path.join("numbers.json.unread");
            assert_eq!(std::fs::read_to_string(aside).unwrap(), bad);
            assert_eq!(store.read::<Vec<u32>>("numbers.json"), (vec![], None));
        }
    }

    #[test]
    fn what_a_write_that_was_cut_off_left_is_in_nobody_s_way() {
        let scratch = Scratch::new("store-cut");
        let store = Store::new(scratch.dir());
        store.write("numbers.json", &vec![1]).unwrap();
        std::fs::write(scratch.path.join("numbers.json.new"), "[2").unwrap();
        assert_eq!(store.read::<Vec<u32>>("numbers.json"), (vec![1], None));
        store.write("numbers.json", &vec![3]).unwrap();
        assert_eq!(store.read::<Vec<u32>>("numbers.json"), (vec![3], None));
    }

    #[test]
    fn a_file_that_could_not_be_read_again_is_not_written() {
        let scratch = Scratch::new("store-large");
        let store = Store::new(scratch.dir());
        store.write("text.json", &"small").unwrap();
        let large = "x".repeat(usize::try_from(FILE_MOST).unwrap());
        assert!(store.write("text.json", &large).is_err());
        assert_eq!(store.read::<String>("text.json").0, "small");
    }
}
