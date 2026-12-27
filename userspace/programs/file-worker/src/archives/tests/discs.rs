// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Images of discs: Rock Ridge, Joliet and what an image must not do.

use super::{Failed, What, all, paths};

const SECTOR: usize = 2048;

/// A number in both orders, as ISO 9660 writes them.
fn both(number: u32) -> Vec<u8> {
    [number.to_le_bytes(), number.to_be_bytes()].concat()
}

/// The record of a folder, with the extra fields `system`.
fn record(name: &[u8], sector: u32, length: u32, flags: u8, system: &[u8]) -> Vec<u8> {
    let at = 33 + name.len() + (name.len() + 1) % 2;
    let mut record = vec![0; (at + system.len()).next_multiple_of(2)];
    record[0] = record.len() as u8;
    record[2..10].copy_from_slice(&both(sector));
    record[10..18].copy_from_slice(&both(length));
    record[25] = flags;
    record[32] = name.len() as u8;
    record[33..33 + name.len()].copy_from_slice(name);
    record[at..at + system.len()].copy_from_slice(system);
    record
}

/// An extra field of Rock Ridge's.
fn field(name: [u8; 2], body: &[u8]) -> Vec<u8> {
    [&name[..], &[4 + body.len() as u8, 1], body].concat()
}

/// An image of `sectors` sectors with its root in sector 19, `joliet` a
/// second root in sector 20.
fn image(sectors: usize, joliet: bool, parts: &[(usize, Vec<u8>)]) -> Vec<u8> {
    let mut image = vec![0; sectors * SECTOR];
    let mut put = |at: usize, bytes: &[u8]| image[at..at + bytes.len()].copy_from_slice(bytes);
    let volume = |kind: u8, root: u32| {
        let mut volume = vec![0; 190];
        volume[..6].copy_from_slice(&[kind, b'C', b'D', b'0', b'0', b'1']);
        if kind == 2 {
            volume[88..91].copy_from_slice(b"%/E");
        }
        volume[156..190].copy_from_slice(&record(&[0], root, SECTOR as u32, 2, b""));
        volume
    };
    put(16 * SECTOR, &volume(1, 19));
    put(17 * SECTOR, &if joliet { volume(2, 20) } else { volume(255, 0) });
    put(18 * SECTOR, b"\xffCD001");
    for (sector, bytes) in parts {
        put(sector * SECTOR, bytes);
    }
    image
}

#[test]
fn rock_ridge_gives_names_modes_links_and_moved_folders() {
    let named = |name: &str| field(*b"NM", &[&[0][..], name.as_bytes()].concat());
    let mode = |mode: u32| field(*b"PX", &both(mode));
    let itself = record(&[0], 19, 2048, 2, &field(*b"SP", &[0xbe, 0xef, 0]));
    // The parts of the link's target: the folder above, and a name.
    let target = [&[0, 4, 0, 0, 3][..], b"etc"].concat();
    let link = [named("link"), mode(0o120_777), field(*b"SL", &target)].concat();
    // The name goes on in a part of sector 24.
    let rest = named("-goes-on");
    let go_on = [both(24), both(0), both(rest.len() as u32)].concat();
    let long = [field(*b"NM", b"\x01name"), field(*b"CE", &go_on)].concat();
    let moved = [named("deep"), field(*b"CL", &both(21))].concat();
    let root = [
        itself,
        record(b"RUN.;1", 22, 5, 0, &[named("run"), mode(0o100_755)].concat()),
        record(b"LINK.;1", 0, 0, 0, &link),
        record(b"LONG.;1", 22, 5, 0, &long),
        record(b"DEEP", 0, 0, 0, &moved),
        record(b"RR_MOVED", 23, 2048, 2, &named("moved")),
    ]
    .concat();
    let deep = [record(&[0], 21, 2048, 2, b""), record(b"IN.;1", 22, 5, 0, &named("in"))].concat();
    let hidden = record(b"DEEP", 21, 2048, 2, &[named("deep"), field(*b"RE", b"")].concat());
    let parts = [(19, root), (21, deep), (22, b"hello".to_vec()), (23, hidden), (24, rest)];
    let things = all("a.iso", &image(25, false, &parts), None).unwrap();
    assert_eq!(paths(&things), ["run", "link", "name-goes-on", "deep", "moved", "deep/in"]);
    assert!(things[0].0.mode.is_some_and(|mode| mode & 0o111 != 0));
    assert_eq!(things[1].0.what, What::Link(b"../etc".to_vec()));
    assert_eq!(things[3].0.what, What::Folder);
    assert_eq!(things[5].1.as_deref(), Ok(&b"hello"[..]));
}

#[test]
fn joliet_s_names_are_taken_without_rock_ridge() {
    let name: Vec<u8> = "Grün.txt;1".encode_utf16().flat_map(u16::to_be_bytes).collect();
    let parts = [(20, record(&name, 21, 5, 0, b"")), (21, b"hello".to_vec()), (19, Vec::new())];
    let things = all("a.iso", &image(22, true, &parts), None).unwrap();
    assert_eq!(paths(&things), ["Grün.txt"]);
    assert_eq!(things[0].1.as_deref(), Ok(&b"hello"[..]));
}

#[test]
fn a_file_of_several_stretches_is_one_file() {
    let root = [record(b"A;1", 20, 2048, 0x80, b""), record(b"A;1", 21, 3, 0, b"")].concat();
    let mut first = vec![b'x'; 2048];
    first[0] = b'h';
    let parts = [(19, root), (20, first.clone()), (21, b"end".to_vec())];
    let things = all("a.iso", &image(22, false, &parts), None).unwrap();
    assert_eq!(things[0].0.size, Some(2051));
    assert_eq!(things[0].1.as_deref(), Ok(&[first, b"end".to_vec()].concat()[..]));
}

#[test]
fn folders_are_read_only_so_deep_and_so_large() {
    // Seventy folders, each in the one before.
    let parts: Vec<(usize, Vec<u8>)> =
        (0..70).map(|at| (19 + at, record(b"D", 20 + at as u32, 2048, 2, b""))).collect();
    let things = all("a.iso", &image(90, false, &parts), None).unwrap();
    assert_eq!(things.len(), 65);
    // A folder of nine megabytes.
    let root = record(b"D", 20, 9 << 20, 2, b"");
    let file = image(20 + (9 << 9), false, &[(19, root)]);
    assert_eq!(all("a.iso", &file, None).map(|_| ()), Err(Failed::TooLarge));
}
