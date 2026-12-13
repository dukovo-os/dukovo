// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The people's pictures as the screens draw them (ADR 1127).
//!
//! authd(8) keeps each account's picture in `accounts::PICTURES`, named by
//! the account's number, and the passwd file names the numbers. Each
//! picture is decoded once for each side it is drawn at, by the decoding
//! child ([`crate::decode`]), and kept with the file's stamp: a picture
//! that is changed or removed is seen at the next draw, and one that does
//! not decode is not tried again until it changes. Only what the last draw
//! asked for is kept, and the failures, which hold no pixels. A draw
//! decodes one picture at most, as a decode may take the child's whole
//! time: the rest wait for the next draw, which comes at the loop's next
//! turn, so that keys are heard between them.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::Arc;

/// What tells one version of a file from another: its inode, size and
/// time of change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    inode: u64,
    bytes: u64,
    changed: (i64, i64),
}

impl Stamp {
    /// The stamp of the file at `path`; none when there is no file.
    fn of(path: &Path) -> Option<Stamp> {
        let metadata = fs::metadata(path).ok()?;
        Some(Stamp {
            inode: metadata.ino(),
            bytes: metadata.size(),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

/// A picture decoded at one side.
struct Kept {
    stamp: Stamp,
    /// None when it did not decode.
    pixels: Option<Arc<Vec<u8>>>,
    /// Whether the draw going on asked for it.
    asked: bool,
}

/// The pictures decoded, and the accounts' numbers.
pub struct Pictures {
    /// Where the files are.
    folder: &'static Path,
    /// The passwd file.
    passwd: &'static Path,
    /// The passwd file's stamp when [`Pictures::numbers`] was read.
    read: Option<Stamp>,
    /// Each account's number, by its name.
    numbers: BTreeMap<String, u32>,
    /// Each picture at each side, by the account's number and the side in
    /// pixels.
    kept: BTreeMap<(u32, u32), Kept>,
    /// Whether the draw going on decoded its one picture.
    decoded: bool,
    /// Whether it asked for a picture it left for the next draw.
    waiting: bool,
}

impl Pictures {
    /// None decoded yet.
    pub fn new() -> Pictures {
        Pictures::at(Path::new(accounts::PICTURES), Path::new(accounts::PASSWD))
    }

    fn at(folder: &'static Path, passwd: &'static Path) -> Pictures {
        Pictures {
            folder,
            passwd,
            read: None,
            numbers: BTreeMap::new(),
            kept: BTreeMap::new(),
            decoded: false,
            waiting: false,
        }
    }

    /// Starts a draw: what it does not ask for is let go at [`Pictures::done`].
    pub fn start(&mut self) {
        let stamp = Stamp::of(self.passwd);
        if stamp != self.read || stamp.is_none() {
            let text = fs::read_to_string(self.passwd).unwrap_or_default();
            let users = accounts::users(&text);
            self.numbers = users.entries().map(|user| (user.name.clone(), user.uid)).collect();
            self.read = stamp;
        }
        for kept in self.kept.values_mut() {
            kept.asked = false;
        }
        (self.decoded, self.waiting) = (false, false);
    }

    /// The picture of the account `name` decoded at `side` by `side`
    /// pixels, by `decode` when it is new or changed; none when the account
    /// has none or it does not decode. When the draw decoded one already,
    /// it is none, or the picture it changed from, until the next draw.
    pub fn of(
        &mut self,
        name: &str,
        side: u32,
        decode: impl FnOnce(&Path, u32) -> Option<Vec<u8>>,
    ) -> Option<Arc<Vec<u8>>> {
        let number = *self.numbers.get(name)?;
        let path = self.folder.join(number.to_string());
        let stamp = Stamp::of(&path)?;
        let key = (number, side);
        if self.kept.get(&key).is_none_or(|kept| kept.stamp != stamp) {
            if self.decoded {
                self.waiting = true;
                let kept = self.kept.get_mut(&key)?;
                kept.asked = true;
                return kept.pixels.clone();
            }
            self.decoded = true;
            let pixels = decode(&path, side).map(Arc::new);
            if pixels.is_none() {
                eprintln!("sessiond: the picture of {name} does not decode");
            }
            self.kept.insert(key, Kept { stamp, pixels, asked: false });
        }
        let kept = self.kept.get_mut(&key)?;
        kept.asked = true;
        kept.pixels.clone()
    }

    /// Ends a draw: lets go of the pictures it did not ask for.
    pub fn done(&mut self) {
        self.kept.retain(|_, kept| kept.asked || kept.pixels.is_none());
    }

    /// Whether the last draw left a picture for the next.
    pub fn waiting(&self) -> bool {
        self.waiting
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::PathBuf;

    use super::*;

    /// A folder of its own for each test, leaked so that its paths last.
    fn place(test: &str) -> (&'static Path, &'static Path) {
        let base =
            std::env::temp_dir().join(format!("sessiond-pictures-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let folder = base.join("pictures");
        fs::create_dir_all(&folder).unwrap();
        let passwd = base.join("passwd");
        fs::write(&passwd, "ana:x:1000:1000:Ana Lima:/users/ana:/system/commands/nukesh\n")
            .unwrap();
        let leak = |path: PathBuf| -> &'static Path { Box::leak(path.into_boxed_path()) };
        (leak(folder), leak(passwd))
    }

    #[test]
    fn a_picture_is_decoded_once_for_each_side_and_again_when_it_changes() {
        let (folder, passwd) = place("once");
        let mut pictures = Pictures::at(folder, passwd);
        let decoded = Cell::new(0);
        let decode = |_: &Path, side: u32| {
            decoded.set(decoded.get() + 1);
            Some(vec![1; (side * side * 4) as usize])
        };
        pictures.start();
        assert_eq!(pictures.of("ana", 2, decode), None, "no file, no picture");
        assert_eq!(pictures.of("bo", 2, decode), None, "no such account");
        fs::write(folder.join("1000"), b"first").unwrap();
        assert_eq!(pictures.of("ana", 2, decode).unwrap().len(), 16);
        assert_eq!(pictures.of("ana", 2, decode).unwrap().len(), 16);
        // One decode a draw: the other side waits for the next.
        assert_eq!(pictures.of("ana", 3, decode), None);
        assert!(pictures.waiting());
        pictures.start();
        assert_eq!(pictures.of("ana", 3, decode).unwrap().len(), 36);
        assert!(!pictures.waiting());
        assert_eq!(decoded.get(), 2);
        // A new picture is a new file, renamed over the old one; until it
        // is decoded the draw has the old one.
        fs::write(folder.join("1000.new"), b"second, longer").unwrap();
        fs::rename(folder.join("1000.new"), folder.join("1000")).unwrap();
        pictures.start();
        pictures.of("ana", 2, decode).unwrap();
        assert_eq!(pictures.of("ana", 3, decode).unwrap().len(), 36);
        assert_eq!(decoded.get(), 3);
        fs::remove_file(folder.join("1000")).unwrap();
        assert_eq!(pictures.of("ana", 2, decode), None);
    }

    #[test]
    fn a_picture_that_does_not_decode_is_not_tried_again_until_it_changes() {
        let (folder, passwd) = place("fails");
        let mut pictures = Pictures::at(folder, passwd);
        fs::write(folder.join("1000"), b"not a picture").unwrap();
        let tries = Cell::new(0);
        let fail = |_: &Path, _: u32| {
            tries.set(tries.get() + 1);
            None
        };
        pictures.start();
        assert_eq!(pictures.of("ana", 2, fail), None);
        assert_eq!(pictures.of("ana", 2, fail), None);
        assert_eq!(tries.get(), 1);
        // Kept when a draw does not ask for it, as the sign-in hides.
        pictures.done();
        pictures.start();
        pictures.done();
        pictures.start();
        assert_eq!(pictures.of("ana", 2, fail), None);
        assert_eq!(tries.get(), 1);
    }

    #[test]
    fn what_a_draw_does_not_ask_for_is_let_go() {
        let (folder, passwd) = place("let-go");
        let mut pictures = Pictures::at(folder, passwd);
        fs::write(folder.join("1000"), b"picture").unwrap();
        let decode = |_: &Path, side: u32| Some(vec![0; (side * side * 4) as usize]);
        pictures.start();
        pictures.of("ana", 2, decode);
        pictures.start();
        pictures.of("ana", 2, decode);
        pictures.of("ana", 3, decode);
        pictures.done();
        assert_eq!(pictures.kept.len(), 2);
        pictures.start();
        pictures.of("ana", 3, decode);
        pictures.done();
        assert_eq!(pictures.kept.keys().copied().collect::<Vec<_>>(), [(1000, 3)]);
    }

    #[test]
    fn a_renamed_account_is_found_by_its_new_name() {
        let (folder, passwd) = place("renamed");
        let mut pictures = Pictures::at(folder, passwd);
        fs::write(folder.join("1000"), b"picture").unwrap();
        let decode = |_: &Path, side: u32| Some(vec![0; (side * side * 4) as usize]);
        pictures.start();
        assert!(pictures.of("ana", 1, decode).is_some());
        fs::write(passwd, "ana2:x:1000:1000:Ana Lima:/users/ana2:/system/commands/nukesh\n")
            .unwrap();
        pictures.start();
        assert!(pictures.of("ana", 1, decode).is_none());
        assert!(pictures.of("ana2", 1, decode).is_some());
    }
}
