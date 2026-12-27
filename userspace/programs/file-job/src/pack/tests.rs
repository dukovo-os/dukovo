// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is packed here comes out again as it went in, read by what unpacks
//! the archives of others.

use std::fs::File;
use std::io::Write as _;

use file_inside::unpack::{Failed, Out, Thing, What as Inside};
use file_work::archive::{Password, Unpack};
use file_worker::given::Given;
use sysapi::memory::MemoryFile;

use super::*;
use crate::model::Rng;

/// Something that comes out: what it is, and what is in it.
pub(crate) type Came = (Thing, Vec<u8>);

const PASSWORD: &str = "Grüße, 7!";

/// An archive, and the bytes it has so far.
struct Making {
    archive: Archive,
    bytes: Vec<u8>,
    /// How often something was laid down.
    steps: Vec<Count>,
}

impl Making {
    fn new(format: Format, password: Option<&str>) -> Making {
        let archive = Archive::new(format, password, 3).unwrap();
        Making { archive, bytes: Vec::new(), steps: Vec::new() }
    }

    fn write(&mut self, writes: Vec<Write>) {
        for (at, bytes) in writes {
            let at = at as usize;
            if self.bytes.len() < at + bytes.len() {
                self.bytes.resize(at + bytes.len(), 0xEE);
            }
            self.bytes[at..at + bytes.len()].copy_from_slice(&bytes);
        }
    }

    fn lay(&mut self) {
        let writes = self.archive.lay(Duration::from_secs(60)).unwrap();
        self.write(writes);
        self.steps.push(self.archive.laid());
    }

    fn lay_when_full(&mut self) {
        while self.archive.is_full() {
            self.lay();
        }
    }

    fn put(&mut self, entry: Entry, content: &[u8]) {
        self.archive.put(entry, content);
        self.lay_when_full();
    }

    fn begin(&mut self, entry: Entry, size: usize, content: &[u8]) {
        self.archive.begin_large(entry, size as u64);
        for piece in content.chunks(11) {
            self.archive.more(piece);
            self.lay_when_full();
        }
    }

    fn put_large(&mut self, entry: Entry, content: &[u8]) {
        self.begin(entry, content.len(), content);
        self.archive.end();
        self.lay_when_full();
    }

    fn end(self) -> Vec<u8> {
        self.end_with().0
    }

    /// The archive, and what it says is in it.
    fn end_with(mut self) -> (Vec<u8>, Count) {
        self.archive.finish();
        while !self.archive.is_empty() {
            self.lay();
        }
        let (writes, size) = self.archive.close().unwrap();
        self.write(writes);
        assert!(self.bytes.len() as u64 >= size);
        self.bytes.truncate(size as usize);
        assert!(self.steps.is_sorted_by_key(|step| step.things), "{:?}", self.steps);
        (self.bytes, self.archive.laid())
    }
}

fn file(path: &str) -> Entry {
    let (mode, owner, changed) = (0o640, (1000, 1000), 1_700_000_000);
    Entry { path: path.into(), what: What::File, mode, owner, changed }
}

fn folder(path: &str) -> Entry {
    Entry { what: What::Folder, mode: 0o755, ..file(path) }
}

fn link(path: &str, to: &str) -> Entry {
    Entry { what: What::Link(to.into()), mode: 0o777, ..file(path) }
}

/// All that comes out of an archive, why no more does, and what its table
/// says.
pub(crate) fn read(
    archive: &[u8],
    format: Format,
    password: Option<&str>,
) -> (Vec<Came>, Option<Failed>, Option<file_work::inside::Holds>) {
    let mut it = File::from(MemoryFile::new().and_then(MemoryFile::into_fd).unwrap());
    it.write_all(archive).unwrap();
    let given = Given::new(it, format!("a{}", format.ending())).unwrap();
    let password = password.map(|password| Password(password.into()));
    let mut said = Vec::new();
    file_worker::unpack::unpack(&Unpack { names: None, password }, given, &mut said).unwrap();

    let (mut came, mut rest): (Vec<Came>, &[u8]) = (Vec::new(), &said);
    let mut holds = None;
    loop {
        let end = rest.iter().position(|&byte| byte == b'\n').unwrap();
        let out = serde_json::from_slice(&rest[..end]).unwrap();
        rest = &rest[end + 1..];
        match out {
            Out::Holds(what) => holds = Some(what),
            Out::Thing(thing) => came.push((thing, Vec::new())),
            Out::Bytes { count, .. } => {
                came.last_mut().unwrap().1.extend(&rest[..count]);
                rest = &rest[count..];
            }
            Out::End(None) => {}
            Out::End(why @ Some(_)) | Out::Over(why) => return (came, why, holds),
        }
    }
}

/// The formats, each open and, where it can be, locked.
fn all() -> Vec<(Format, Option<&'static str>)> {
    let locked = Format::ALL.into_iter().filter(|format| format.locks());
    Format::ALL
        .into_iter()
        .map(|format| (format, None))
        .chain(locked.map(|format| (format, Some(PASSWORD))))
        .collect()
}

/// What is read of `entry`.
fn as_read(entry: &Entry, locked: bool) -> Thing {
    let what = match &entry.what {
        What::Folder => Inside::Folder,
        What::File => Inside::File,
        What::Link(to) => Inside::Link(to.clone()),
    };
    Thing {
        path: entry.path.clone(),
        what,
        changed: Some(entry.changed),
        mode: Some(entry.mode),
        locked,
    }
}

/// Holds `archive` against what went in, in the order of its paths.
fn check(archive: &[u8], put: &[(Entry, Vec<u8>)], (format, password): (Format, Option<&str>)) {
    let (mut came, why, holds) = read(archive, format, password);
    assert_eq!(why, None, "{format:?} {password:?}");
    for (thing, _) in &mut came {
        thing.path = thing.path.trim_end_matches('/').to_owned();
        thing.mode = thing.mode.map(|mode| mode & 0o777);
        // Whether what has no bytes is locked, each format says as it likes.
        thing.locked = false;
    }
    let mut meant: Vec<Came> =
        put.iter().map(|(entry, bytes)| (as_read(entry, false), bytes.clone())).collect();
    came.sort_by(|a, b| a.0.path.cmp(&b.0.path));
    meant.sort_by(|a, b| a.0.path.cmp(&b.0.path));
    let paths = |came: &[Came]| came.iter().map(|(it, _)| it.path.clone()).collect::<Vec<_>>();
    assert_eq!(paths(&came), paths(&meant), "{format:?} {password:?}");
    for (came, meant) in came.iter().zip(&meant) {
        assert_eq!(came, meant, "{format:?} {password:?}");
    }
    if let Some(holds) = holds {
        assert_eq!(holds.things, put.len() as u64);
        let has_bytes = put.iter().any(|(_, bytes)| !bytes.is_empty());
        assert!(holds.locked || password.is_none() || !has_bytes, "{format:?}");
    }
}

/// Bytes by chance: some that pack well, and some that do not.
fn bytes(rng: &mut Rng, most: usize) -> Vec<u8> {
    let of = if rng.one_in(2) { 3 } else { 256 };
    (0..rng.below(most)).map(|_| rng.below(of) as u8).collect()
}

#[test]
fn what_goes_in_comes_out() {
    let put = [
        (folder("Trip"), Vec::new()),
        (file("Trip/empty"), Vec::new()),
        (file("Trip/notes.txt"), b"Pack the blue bag.".to_vec()),
        (file("Trip/Übersicht 日本.txt"), vec![7; 500]),
        (link("Trip/latest", "notes.txt"), Vec::new()),
        (Entry { mode: 0o755, changed: 1_600_000_002, ..file("run") }, b"#!/bin/sh\n".to_vec()),
    ];
    for (format, password) in all() {
        let mut making = Making::new(format, password);
        for (entry, content) in &put {
            making.put(entry.clone(), content);
        }
        let (archive, count) = making.end_with();
        assert_eq!(count, Count { things: 6, bytes: 528 }, "{format:?}");
        check(&archive, &put, (format, password));
    }
}

#[test]
fn an_archive_with_nothing_in_it_can_be_read() {
    for how in all() {
        check(&Making::new(how.0, how.1).end(), &[], how);
    }
}

#[test]
fn a_locked_archive_opens_only_with_its_password() {
    for format in [Format::Zip, Format::SevenZ] {
        let mut making = Making::new(format, Some(PASSWORD));
        making.put(file("secret-name.txt"), b"The key is under the mat.");
        let archive = making.end();
        let has = |what: &[u8]| archive.windows(what.len()).any(|bytes| bytes == what);
        assert!(!has(b"under the mat"));
        // Only 7Z hides the names too.
        assert_eq!(has(b"secret-name"), format == Format::Zip);
        assert!(!has("secret-name"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
            .as_slice()));
        assert_eq!(read(&archive, format, None).1, Some(Failed::Locked), "{format:?}");
        let wrong = read(&archive, format, Some("Grüße, 8!"));
        assert_eq!(wrong.1, Some(Failed::WrongPassword), "{format:?}");
        assert!(wrong.0.iter().all(|(_, bytes)| bytes.is_empty()));
        // The same password hides it in another way each time.
        let mut again = Making::new(format, Some(PASSWORD));
        again.put(file("secret-name.txt"), b"The key is under the mat.");
        assert_ne!(again.end(), archive, "{format:?}");
    }
}

#[test]
fn a_changed_byte_is_found() {
    for (format, password) in all() {
        let mut making = Making::new(format, password);
        making.put(file("a"), b"All of these bytes are looked at again.");
        let archive = making.end();
        let (came, _, _) = read(&archive, format, password);
        for at in 0..archive.len() {
            let mut broken = archive.clone();
            broken[at] ^= 0x10;
            let (now, why, _) = read(&broken, format, password);
            // Times, rights and names have no sum over them in ZIP.
            let same =
                |came: &[Came]| came.iter().map(|(_, bytes)| bytes.clone()).collect::<Vec<_>>();
            assert!(why.is_some() || same(&now) == same(&came), "{format:?} {at}");
        }
    }
}

#[test]
fn a_large_file_is_taken_back() {
    for (format, password) in all() {
        for given in [0, 1, 15, 16, 17, 400, 9000] {
            let mut making = Making::new(format, password);
            let small = (file("before"), b"Here first.".to_vec());
            let large = (file("large"), vec![b'x'; 5000]);
            let after = (file("after"), b"Here last.".to_vec());
            making.put(small.0.clone(), &small.1);
            making.begin(file("gone"), 9001, &vec![b'g'; given]);
            making.archive.take_back();
            making.steps.clear();
            making.put_large(large.0.clone(), &large.1);
            making.put(after.0.clone(), &after.1);
            check(&making.end(), &[small, large, after], (format, password));
        }
    }
}

#[test]
fn any_files_come_out_as_they_went_in() {
    let hows = all();
    for seed in 0..150 {
        let rng = &mut Rng::new(seed);
        let how = hows[seed as usize % hows.len()];
        let (mut making, mut put) = (Making::new(how.0, how.1), Vec::new());
        for number in 0..rng.below(12) {
            // Longer than what TAR has room for, and than a piece.
            let long = "é".repeat(rng.below(140));
            let path = format!("{number}/{long}/name");
            let changed = 2 * rng.below(1 << 31) as i64;
            let changed = changed.clamp(400_000_000, 4_300_000_000);
            let mode = 0o400 | rng.below(0o1000) as u32;
            let entry = Entry { mode, changed, ..file(&path) };
            match rng.below(8) {
                0 => {
                    let entry = Entry { what: What::Folder, ..entry };
                    making.put(entry.clone(), &[]);
                    put.push((entry, Vec::new()));
                }
                1 => {
                    let to = "../ü".repeat(1 + rng.below(60));
                    let entry = Entry { what: What::Link(to), ..entry };
                    making.put(entry.clone(), &[]);
                    put.push((entry, Vec::new()));
                }
                2 => {
                    let some = bytes(rng, 3000);
                    let size = some.len() + 1;
                    making.begin(entry, size, &some);
                    making.archive.take_back();
                    making.steps.clear();
                }
                3 | 4 => {
                    let content = bytes(rng, 4000);
                    making.put_large(entry.clone(), &content);
                    put.push((entry, content));
                }
                _ => {
                    let content = bytes(rng, 40);
                    making.put(entry.clone(), &content);
                    put.push((entry, content));
                }
            }
        }
        let (archive, count) = making.end_with();
        check(&archive, &put, how);
        let bytes = put.iter().map(|(_, bytes)| bytes.len() as u64).sum();
        assert_eq!(count, Count { things: put.len() as u64, bytes }, "{seed}");
    }
}

#[test]
fn the_same_files_make_the_same_archive() {
    for format in Format::ALL {
        let make = |threads| {
            let mut making = Making::new(format, None);
            making.archive = Archive::new(format, None, threads).unwrap();
            for number in 0..20_u8 {
                making.put(file(&format!("{number}")), &vec![number; 300]);
            }
            making.end()
        };
        assert_eq!(make(1), make(4), "{format:?}");
    }
}
