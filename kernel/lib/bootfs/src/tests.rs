// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use proptest::prelude::*;

use super::write::{END, Headers, Packer, Writer, padding};
use super::*;

/// The archive `ob` writes, in small.
fn sample() -> Vec<u8> {
    let mut w = Writer::new();
    w.directory("system", 0o755, 1).unwrap();
    w.directory("system/bin", 0o755, 1).unwrap();
    w.file("system/bin/spark", 0o755, 2, b"\x7fELF spark").unwrap();
    w.directory("system/tests", 0o755, 1).unwrap();
    w.file("system/tests/empty", 0o644, 3, b"").unwrap();
    w.file("system/tests/hello", 0o755, 3, &[0x5a; 700]).unwrap();
    w.finish()
}

#[test]
fn reads_what_it_writes() {
    let bytes = sample();
    assert_eq!(bytes.len() % BLOCK, 0);
    let archive = open(&bytes).unwrap();
    assert_eq!(archive.len(), 6);
    let spark = archive.find("/system/bin/spark").unwrap();
    assert_eq!(spark.kind, Kind::File);
    assert_eq!(spark.mode, 0o755);
    assert_eq!(spark.mtime, 2);
    assert_eq!(spark.data, b"\x7fELF spark");
    assert_eq!(spark.path().to_string(), "system/bin/spark");
    assert_eq!(spark.path().file_name(), "spark");
    assert_eq!(archive.find("system/tests/hello").unwrap().data, &[0x5a; 700][..]);
    assert_eq!(archive.find("system/tests/empty").unwrap().data, b"");
    assert_eq!(archive.find("system").unwrap().kind, Kind::Directory);
    assert!(archive.find("system/bin/nothing").is_none());
    assert!(archive.find("system/bi").is_none());
    let names = |dir| archive.list(dir).map(|e| e.path().file_name()).collect::<Vec<_>>();
    assert_eq!(names("/"), ["system"]);
    assert_eq!(names("system"), ["bin", "tests"]);
    assert_eq!(names("/system/tests/"), ["empty", "hello"]);
    assert!(names("system/bin/spark").is_empty());
}

#[test]
fn long_paths_use_the_prefix() {
    let deep = format!("{}/{}", "d".repeat(120), "f".repeat(90));
    let mut w = Writer::new();
    w.file(&deep, 0o644, 0, b"x").unwrap();
    let bytes = w.finish();
    let archive = open(&bytes).unwrap();
    assert_eq!(archive.find(&deep).unwrap().data, b"x");
    assert_eq!(archive.entries().next().unwrap().path().to_string(), deep);
    let mut w = Writer::new();
    assert_eq!(w.file(&"x".repeat(MAX_PATH + 1), 0o644, 0, b""), Err(Error::BadPath));
    assert_eq!(w.file(&"y".repeat(150), 0o644, 0, b""), Err(Error::BadPath));
}

#[test]
fn writes_in_order_only() {
    let mut w = Writer::new();
    w.file("b", 0o644, 0, b"").unwrap();
    assert_eq!(w.file("a", 0o644, 0, b""), Err(Error::Order));
    assert_eq!(w.file("b", 0o644, 0, b""), Err(Error::Order));
    for bad in ["", "/", "c/../d", "c//d", "./c"] {
        assert_eq!(w.file(bad, 0o644, 0, b""), Err(Error::BadPath), "{bad:?}");
    }
}

#[test]
fn headers_written_a_piece_at_a_time_make_the_same_archive() {
    let mut headers = Headers::new();
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&headers.directory("system", 0o755, 1).unwrap());
    bytes.extend_from_slice(&headers.directory("system/bin", 0o755, 1).unwrap());
    let file = |headers: &mut Headers, bytes: &mut Vec<u8>, path, mode, mtime, data: &[u8]| {
        bytes.extend_from_slice(&headers.file(path, mode, mtime, data.len() as u64).unwrap());
        bytes.extend_from_slice(data);
        bytes.resize(bytes.len() + padding(data.len() as u64), 0);
    };
    file(&mut headers, &mut bytes, "system/bin/spark", 0o755, 2, b"\x7fELF spark");
    bytes.extend_from_slice(&headers.directory("system/tests", 0o755, 1).unwrap());
    file(&mut headers, &mut bytes, "system/tests/empty", 0o644, 3, b"");
    file(&mut headers, &mut bytes, "system/tests/hello", 0o755, 3, &[0x5a; 700]);
    bytes.extend_from_slice(&END);
    assert_eq!(bytes, sample());
    assert_eq!(padding(0), 0);
    assert_eq!(padding(512), 0);
    assert_eq!(padding(513), 511);
    assert_eq!(headers.file("system/a", 0o644, 0, 0), Err(Error::Order));
}

/// Changes the header at `at` with `change` and puts its checksum right.
fn patched(at: usize, change: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut bytes = sample();
    change(&mut bytes[at..at + BLOCK]);
    let header = &mut bytes[at..at + BLOCK];
    header[CHECKSUM.0..CHECKSUM.0 + CHECKSUM.1].fill(b' ');
    let sum: u64 = header.iter().map(|&b| u64::from(b)).sum();
    header[CHECKSUM.0..CHECKSUM.0 + 8].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    bytes
}

fn set(header: &mut [u8], (offset, len): (usize, usize), text: &[u8]) {
    header[offset..offset + len].fill(0);
    header[offset..offset + text.len()].copy_from_slice(text);
}

#[test]
fn keeps_symbolic_links() {
    let mut w = Writer::new();
    w.directory("system", 0o755, 1).unwrap();
    w.directory("system/bin", 0o755, 1).unwrap();
    w.file("system/bin/coreutils", 0o755, 2, b"\x7fELF").unwrap();
    w.symlink("system/bin/ls", "coreutils", 3).unwrap();
    w.symlink("system/bin/sh", "/system/bin/nukesh", 3).unwrap();
    assert_eq!(w.symlink("system/bin/x", "", 3), Err(Error::BadLink));
    assert_eq!(w.symlink("system/bin/y", &"a".repeat(MAX_LINK + 1), 3), Err(Error::BadLink));
    let bytes = w.finish();
    let archive = open(&bytes).unwrap();
    let ls = archive.find("system/bin/ls").unwrap();
    assert_eq!((ls.kind, ls.data, ls.mode, ls.mtime), (Kind::Symlink, &b"coreutils"[..], 0o777, 3));
    assert_eq!(archive.find("system/bin/sh").unwrap().data, b"/system/bin/nukesh");
    let names: Vec<_> = archive.list("system/bin").map(|e| e.path().file_name()).collect();
    assert_eq!(names, ["coreutils", "ls", "sh"]);
}

/// A file of two pieces, the first of which `ob` packed (to bytes that
/// are no frame: the reader does not look), and the second not.
fn packer() -> Packer {
    let mut packer = Packer::new();
    packer.add(&vec![1; PIECE], b"a frame").unwrap();
    packer.add(&[2; 600], &[0; 89]).unwrap();
    packer
}

#[test]
fn a_packed_file_is_read_piece_by_piece() {
    let mut w = Writer::new();
    w.directory("system", 0o755, 1).unwrap();
    w.packed("system/large", 0o755, 2, &packer()).unwrap();
    w.file("system/plain", 0o644, 3, b"plain").unwrap();
    let bytes = w.finish();
    let archive = open(&bytes).unwrap();
    let large = archive.find("system/large").unwrap();
    assert_eq!((large.size(), large.mode, large.mtime), (PIECE as u64 + 600, 0o755, 2));
    assert_eq!(large.data, b"");
    let Kind::Packed(packed) = large.kind else { panic!("{:?}", large.kind) };
    let pieces: Vec<Piece<'_>> = packed.pieces().collect();
    assert_eq!(pieces, [Piece::Zstd(b"a frame"), Piece::Plain(&[2; 600])]);
    assert_eq!((packed.piece_len(0), packed.piece_len(1), packed.piece_len(2)), (PIECE, 600, 0));
    assert_eq!(packed.piece(2), None);
    assert_eq!(packed.piece(usize::MAX), None);
    // The next entry is found behind it, with its own bytes.
    let plain = archive.find("system/plain").unwrap();
    assert_eq!((plain.kind, plain.data, plain.size()), (Kind::File, &b"plain"[..], 5));
}

#[test]
fn a_file_that_packing_does_not_make_smaller_stays_as_it_is() {
    // Smaller by a byte less than a block, and an empty file.
    let mut packer = Packer::new();
    packer.add(&[7; 700], &[0; 700 - BLOCK + 1]).unwrap();
    let mut w = Writer::new();
    w.packed("a", 0o644, 1, &packer).unwrap();
    packer.clear();
    w.packed("b", 0o644, 1, &packer).unwrap();
    let mut plain = Writer::new();
    plain.file("a", 0o644, 1, &[7; 700]).unwrap();
    plain.file("b", 0o644, 1, b"").unwrap();
    assert_eq!(w.finish(), plain.finish());
}

#[test]
fn a_packed_files_pieces_are_added_whole_and_in_order() {
    let mut packer = Packer::new();
    assert_eq!(packer.add(b"", b""), Err(Error::BadPacking));
    assert_eq!(packer.add(&vec![0; PIECE + 1], b"x"), Err(Error::BadPacking));
    packer.add(&vec![0; PIECE], b"x").unwrap();
    packer.add(b"the last", b"x").unwrap();
    assert_eq!(packer.add(b"one more", b"x"), Err(Error::BadPacking));
    assert_eq!(packer.size(), PIECE as u64 + 8);
}

#[test]
fn a_packed_files_table_must_describe_its_pieces() {
    let size = PIECE as u64 + 600;
    let stored = |ends: &[u32], pieces: usize| {
        let mut bytes: Vec<u8> = ends.iter().flat_map(|end| end.to_le_bytes()).collect();
        bytes.resize(bytes.len() + pieces, 0);
        bytes
    };
    let whole = PIECE as u32;
    assert!(Packed::new(size, &stored(&[7, 8], 8)).is_ok());
    assert!(Packed::new(size, &stored(&[whole, whole + 600], PIECE + 600)).is_ok());
    let bad = [
        // A piece of nothing, one that ends before it starts, one longer
        // than what it holds, in the middle and at the end.
        stored(&[0, 8], 8),
        stored(&[7, 7], 7),
        stored(&[7, 6], 7),
        stored(&[whole + 1, whole + 2], PIECE + 2),
        stored(&[7, 608], 608),
        // Bytes past the last piece, and a piece past the last byte.
        stored(&[7, 8], 9),
        stored(&[7, 8], 7),
        // Part of a table, and none.
        stored(&[7], 3),
        Vec::new(),
    ];
    for (i, bytes) in bad.iter().enumerate() {
        assert_eq!(Packed::new(size, bytes), Err(Error::BadPacking), "case {i}");
    }
    assert_eq!(Packed::new(0, &[]), Err(Error::BadPacking));
    assert_eq!(Packed::new(u64::MAX, &stored(&[7, 8], 8)), Err(Error::BadPacking));
}

#[test]
fn refuses_what_it_must() {
    // The third entry, system/bin/spark, starts at block 2.
    let at = 2 * BLOCK;
    let cases: Vec<(Vec<u8>, Error)> = vec![
        (patched(at, |h| h[TYPE] = b'1'), Error::Unsupported),
        (patched(at, |h| h[TYPE] = b'3'), Error::Unsupported),
        // A symbolic link holds no data, and points somewhere.
        (patched(at, |h| h[TYPE] = b'2'), Error::BadNumber),
        (
            patched(at, |h| {
                h[TYPE] = b'2';
                set(h, SIZE, b"0");
            }),
            Error::BadLink,
        ),
        (
            patched(at, |h| {
                h[TYPE] = b'2';
                set(h, SIZE, b"0");
                set(h, LINK, b"\xff");
            }),
            Error::BadLink,
        ),
        (patched(at, |h| set(h, NAME, b"/system/bin/spark")), Error::BadPath),
        (patched(at, |h| set(h, NAME, b"system/../bin/spark")), Error::BadPath),
        (patched(at, |h| set(h, NAME, b"system/./spark")), Error::BadPath),
        (patched(at, |h| set(h, NAME, b"")), Error::BadPath),
        (patched(at, |h| set(h, NAME, b"system/bin\xff")), Error::BadPath),
        (patched(at, |h| set(h, NAME, b"system")), Error::Order),
        (patched(at, |h| set(h, NAME, b"a")), Error::Order),
        (patched(at, |h| set(h, SIZE, b"9999")), Error::BadNumber),
        (patched(at, |h| set(h, SIZE, b"")), Error::BadNumber),
        (patched(at, |h| set(h, SIZE, b"77777777777")), Error::Truncated),
        (patched(at, |h| set(h, MODE, b"12a")), Error::BadNumber),
        (patched(at, |h| set(h, (257, 6), b"tar\0\0\0")), Error::NotUstar),
        (patched(0, |h| set(h, SIZE, b"1")), Error::BadNumber),
        // A packed file says its own size, and holds its pieces.
        (patched(at, |h| h[TYPE] = packed::PACKED), Error::BadNumber),
        (
            patched(at, |h| {
                h[TYPE] = packed::PACKED;
                set(h, packed::UNPACKED, b"2000");
            }),
            Error::BadPacking,
        ),
    ];
    for (i, (bytes, want)) in cases.iter().enumerate() {
        assert_eq!(open(bytes).err(), Some(*want), "case {i}");
    }
    let mut bytes = sample();
    bytes[at + 10] ^= 1;
    assert_eq!(open(&bytes).err(), Some(Error::Checksum));
    assert_eq!(open(&sample()[..BLOCK + 100]).err(), Some(Error::Truncated));
    // A leading `./`, as tar writes it, is fine.
    let dotted = patched(at, |h| set(h, NAME, b"./system/bin/spark"));
    assert!(open(&dotted).unwrap().find("system/bin/spark").is_some());
    // Without the end blocks, the end of the file ends it.
    let bytes = sample();
    assert_eq!(open(&bytes[..bytes.len() - 2 * BLOCK]).unwrap().len(), 6);
    assert!(open(&[]).unwrap().is_empty());
}

#[test]
fn holds_as_many_entries_as_it_says_and_no_more() {
    // `count` empty files, named in order.
    let archive = |count: usize| {
        let mut w = Writer::new();
        for i in 0..count {
            w.file(&format!("f{i:05}"), 0o644, 1, b"").unwrap();
        }
        w.finish()
    };
    assert_eq!(open(&archive(MAX_ENTRIES)).unwrap().len(), MAX_ENTRIES);
    assert_eq!(open(&archive(MAX_ENTRIES + 1)).err(), Some(Error::TooMany));
}

proptest! {
    /// Garbage gives an error, never a panic.
    #[test]
    fn garbage_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
        if let Ok(archive) = open(&bytes) {
            let _ = archive.entries().count();
        }
    }

    /// Whatever bytes of a good archive are changed, what is accepted
    /// keeps every promise: data inside the file, paths named, relative
    /// and in order.
    #[test]
    fn accepted_archives_keep_their_promises(
        changes in proptest::collection::vec((0usize..7 * BLOCK, any::<u8>()), 0..6),
        packed in any::<bool>(),
    ) {
        let mut bytes = if packed {
            let mut w = Writer::new();
            w.packed("large", 0o755, 2, &packer()).unwrap();
            w.packed("small", 0o755, 2, &packer()).unwrap();
            w.finish()
        } else {
            sample()
        };
        for (at, value) in changes {
            bytes[at] = value;
        }
        if let Ok(archive) = open(&bytes) {
            let mut last: Option<Vec<String>> = None;
            for entry in archive.entries() {
                let parts: Vec<String> = entry.path().components().map(str::to_owned).collect();
                prop_assert!(!parts.is_empty());
                prop_assert!(parts.iter().all(|p| p != "." && p != ".." && !p.is_empty()));
                prop_assert!(last.as_ref().is_none_or(|last| *last < parts));
                if !entry.data.is_empty() {
                    let data = entry.data.as_ptr() as usize - bytes.as_ptr() as usize;
                    prop_assert!(data + entry.data.len() <= bytes.len());
                }
                if let Kind::Packed(packed) = entry.kind {
                    let mut size = 0;
                    for (i, piece) in packed.pieces().enumerate() {
                        let (Piece::Plain(stored) | Piece::Zstd(stored)) = piece;
                        prop_assert!(!stored.is_empty() && stored.len() <= packed.piece_len(i));
                        size += packed.piece_len(i) as u64;
                    }
                    prop_assert_eq!(size, entry.size());
                }
                last = Some(parts);
            }
            prop_assert_eq!(archive.entries().count(), archive.len());
        }
    }
}
