// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Each format's archives are written here, byte by byte.

use std::io::Write;

use file_work::inside::{Holds, Kind, Nothing};

use super::{Failed, Sink, Thing, What, open, preview};
use crate::given::tests::given;

mod broken;
mod discs;
mod limits;
mod locked;

/// A member of a ZIP file as the tests write it.
pub(crate) struct Member<'a> {
    pub name: &'a [u8],
    pub bytes: &'a [u8],
    pub method: u16,
    pub flags: u16,
    pub mode: u32,
    /// The extra fields in the table.
    pub extra: &'a [u8],
    /// What `bytes` are once unpacked, where they are packed already.
    pub unpacked: Option<&'a [u8]>,
}

impl<'a> Member<'a> {
    pub(crate) fn new(name: &'a str, bytes: &'a [u8]) -> Member<'a> {
        Member {
            name: name.as_bytes(),
            bytes,
            method: 8,
            flags: 0x800,
            mode: 0o100_644,
            extra: b"",
            unpacked: None,
        }
    }
}

fn deflated(bytes: &[u8]) -> Vec<u8> {
    let mut out = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    out.write_all(bytes).unwrap();
    out.finish().unwrap()
}

/// A ZIP file of `members`.
pub(crate) fn zip(members: &[Member]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut table = Vec::new();
    for member in members {
        let packed =
            if member.method == 8 { deflated(member.bytes) } else { member.bytes.to_vec() };
        let at = out.len() as u32;
        // Version, flags, method, time, date, checksum, both lengths and
        // the lengths of name and extra: the same in both headers.
        let mut common = Vec::new();
        for two in [20, member.flags, member.method, 0, 0x5c21] {
            common.extend(two.to_le_bytes());
        }
        let unpacked = member.unpacked.unwrap_or(member.bytes);
        for four in [crc32fast::hash(unpacked), packed.len() as u32, unpacked.len() as u32] {
            common.extend(four.to_le_bytes());
        }
        common.extend((member.name.len() as u16).to_le_bytes());
        common.extend([0; 2]);
        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend(member.name);
        out.extend(&packed);
        table.extend(b"PK\x01\x02\x14\x03");
        table.extend(&common);
        // The lengths of the extra fields and the comment.
        let last = table.len() - 2;
        table[last..].copy_from_slice(&(member.extra.len() as u16).to_le_bytes());
        table.extend([0; 6]);
        table.extend((member.mode << 16).to_le_bytes());
        table.extend(at.to_le_bytes());
        table.extend(member.name);
        table.extend(member.extra);
    }
    let start = out.len() as u32;
    out.extend(&table);
    out.extend(b"PK\x05\x06\0\0\0\0");
    for _ in 0..2 {
        out.extend((members.len() as u16).to_le_bytes());
    }
    out.extend((table.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}

fn tar_header(name: &str, kind: u8, size: usize, link: &str) -> Vec<u8> {
    let mut header = vec![0; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..107].copy_from_slice(b"0000755");
    header[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
    header[136..147].copy_from_slice(b"14000000000");
    header[156] = kind;
    header[157..157 + link.len()].copy_from_slice(link.as_bytes());
    header[257..263].copy_from_slice(b"ustar\0");
    header[148..156].fill(b' ');
    let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    header
}

fn tar_member(name: &str, kind: u8, bytes: &[u8], link: &str) -> Vec<u8> {
    let mut out = tar_header(name, kind, bytes.len(), link);
    out.extend(bytes);
    out.resize(out.len().next_multiple_of(512), 0);
    out
}

fn tar() -> Vec<u8> {
    let long = "l".repeat(200);
    [
        tar_member("a/", b'5', b"", ""),
        tar_member("a/b.txt", b'0', b"hello", ""),
        tar_member("././@LongLink", b'L', format!("{long}\0").as_bytes(), ""),
        tar_member("short", b'2', b"", "a/b.txt"),
        tar_member("x", b'x', b"16 path=p\xc3\xa4th/x\n", ""),
        tar_member("y", b'1', b"", "a/b.txt"),
        vec![0; 1024],
    ]
    .concat()
}

/// PAX records, each with its own length ahead of it.
fn records(records: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (key, value) in records {
        let rest = key.len() + value.len() + 3;
        let mut length = rest + 1;
        while length != rest + length.to_string().len() {
            length = rest + length.to_string().len();
        }
        out.extend(format!("{length} {key}={value}\n").bytes());
    }
    out
}

/// A member `name` whose `stored` bytes are sparse by `said`.
fn sparse_pax(said: &[(&str, &str)], stored: &[u8]) -> Vec<u8> {
    [
        tar_member("x", b'x', &records(said), ""),
        tar_member("name", b'0', stored, ""),
        tar_member("after", b'0', b"after", ""),
        vec![0; 1024],
    ]
    .concat()
}

/// A file of GNU's old sparse form: `stretches` of `stored`, the fifth and
/// later ones in a block of their own.
fn sparse_gnu(stretches: &[(u64, u64)], size: u64, stored: &[u8]) -> Vec<u8> {
    let entry = |&(offset, length): &(u64, u64)| format!("{offset:011o}\0{length:011o}\0");
    let mut header = tar_header("name", b'S', stored.len(), "");
    for (at, stretch) in stretches.iter().take(4).enumerate() {
        header[386 + at * 24..410 + at * 24].copy_from_slice(entry(stretch).as_bytes());
    }
    header[482] = u8::from(stretches.len() > 4);
    header[483..495].copy_from_slice(format!("{size:011o}\0").as_bytes());
    header[148..156].fill(b' ');
    let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    let mut out = header;
    if stretches.len() > 4 {
        let mut more = vec![0; 512];
        for (at, stretch) in stretches.iter().skip(4).enumerate() {
            more[at * 24..24 + at * 24].copy_from_slice(entry(stretch).as_bytes());
        }
        out.extend(more);
    }
    out.extend(stored);
    out.resize(out.len().next_multiple_of(512), 0);
    out.extend(tar_member("after", b'0', b"after", ""));
    out.extend(vec![0; 1024]);
    out
}

/// Every form of a file of 20 bytes with `ab` at 2 and `cd` at 10.
fn sparse_forms() -> Vec<(&'static str, Vec<u8>)> {
    let zero = [
        ("GNU.sparse.size", "20"),
        ("GNU.sparse.numblocks", "2"),
        ("GNU.sparse.offset", "2"),
        ("GNU.sparse.numbytes", "2"),
        ("GNU.sparse.offset", "10"),
        ("GNU.sparse.numbytes", "2"),
    ];
    let one = [
        ("GNU.sparse.size", "20"),
        ("GNU.sparse.name", "name"),
        ("GNU.sparse.map", "2,2,10,2,20,0"),
    ];
    let ahead = [
        ("GNU.sparse.major", "1"),
        ("GNU.sparse.minor", "0"),
        ("GNU.sparse.name", "name"),
        ("GNU.sparse.realsize", "20"),
    ];
    let mut with_map = b"#!a comment\n2\n2\n2\n10\n2\n".to_vec();
    with_map.resize(512, 0);
    with_map.extend(b"abcd");
    vec![
        ("0.0", sparse_pax(&zero, b"abcd")),
        ("0.1", sparse_pax(&one, b"abcd")),
        ("1.0", sparse_pax(&ahead, &with_map)),
        ("gnu", sparse_gnu(&[(2, 2), (10, 2), (20, 0)], 20, b"abcd")),
    ]
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    out.write_all(bytes).unwrap();
    out.finish().unwrap()
}

fn cpio() -> Vec<u8> {
    let mut out = Vec::new();
    let mut member = |name: &str, mode: u32, bytes: &[u8]| {
        let sum: u32 = bytes.iter().map(|&byte| u32::from(byte)).sum();
        let numbers = [1, mode, 0, 0, 1, 7, bytes.len() as u32, 0, 0, 0, 0];
        out.extend(b"070702");
        for number in numbers.into_iter().chain([name.len() as u32 + 1, sum]) {
            out.extend(format!("{number:08x}").bytes());
        }
        out.extend(name.bytes());
        out.push(0);
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend(bytes);
        out.resize(out.len().next_multiple_of(4), 0);
    };
    member("usr", 0o040_755, b"");
    member("usr/run", 0o100_755, b"hello");
    member("usr/link", 0o120_777, b"run");
    member("TRAILER!!!", 0, b"");
    out
}

fn ar(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = b"!<arch>\n".to_vec();
    for (name, bytes) in members {
        out.extend(format!("{name:<16}{:<12}{:<6}{:<6}{:<8}", 7, 0, 0, "100644").bytes());
        out.extend(format!("{:<10}`\n", bytes.len()).bytes());
        out.extend(*bytes);
        out.resize(out.len().next_multiple_of(2), b'\n');
    }
    out
}

fn deb() -> Vec<u8> {
    ar(&[("debian-binary", b"2.0\n"), ("control.tar.gz", b"?"), ("data.tar.gz", &gzip(&tar()))])
}

fn rpm() -> Vec<u8> {
    let mut out = vec![0; 96];
    out[..4].copy_from_slice(b"\xed\xab\xee\xdb");
    for values in [3, 0] {
        out.extend(b"\x8e\xad\xe8\x01\0\0\0\0\0\0\0\0");
        out.extend(u32::to_be_bytes(values));
        out.resize(out.len() + values as usize, 0);
        out.resize(out.len().next_multiple_of(8), 0);
    }
    out.extend(gzip(&cpio()));
    out
}

/// An image with a folder `DIR`, a file in it and a folder record that
/// leads back to the root.
fn iso() -> Vec<u8> {
    let record = |name: &[u8], sector: u32, length: u32, flags: u8| {
        let mut record = vec![0; (33 + name.len()).next_multiple_of(2)];
        record[0] = record.len() as u8;
        record[2..6].copy_from_slice(&sector.to_le_bytes());
        record[10..14].copy_from_slice(&length.to_le_bytes());
        record[18..25].copy_from_slice(&[126, 1, 2, 3, 4, 5, 0]);
        record[25] = flags;
        record[32] = name.len() as u8;
        record[33..33 + name.len()].copy_from_slice(name);
        record
    };
    let mut image = vec![0; 22 * 2048];
    let mut put = |at: usize, bytes: &[u8]| image[at..at + bytes.len()].copy_from_slice(bytes);
    let mut volume = vec![0; 190];
    volume[..6].copy_from_slice(b"\x01CD001");
    volume[156..190].copy_from_slice(&record(&[0], 18, 2048, 2));
    put(16 * 2048, &volume);
    put(17 * 2048, b"\xffCD001");
    put(18 * 2048, &[record(&[0], 18, 2048, 2), record(b"DIR", 19, 2048, 2)].concat());
    let inner = [record(b"A.TXT;1", 20, 5, 0), record(b"LOOP", 18, 2048, 2)].concat();
    put(19 * 2048, &inner);
    put(20 * 2048, b"hello");
    image
}

/// A RAR 5 file with the stored member `a.txt`, and one called `b` with no
/// bytes and the extra record `extra`, unless that is empty.
fn rar(extra: &[u8]) -> Vec<u8> {
    let block = |body: &[u8]| {
        let mut sized = vec![body.len() as u8];
        sized.extend(body);
        let mut out = crc32fast::hash(&sized).to_le_bytes().to_vec();
        out.extend(sized);
        out
    };
    // Type 2, data follows, 5 bytes of it; a checksum is given; 5 bytes
    // unpacked; mode; checksum; stored; made on Unix.
    let mut file = vec![2, 2, 5, 4, 5, 0o100];
    file.extend(crc32fast::hash(b"hello").to_le_bytes());
    file.extend([0, 1, 5]);
    file.extend(b"a.txt");
    let mut out = b"Rar!\x1a\x07\x01\0".to_vec();
    out.extend(block(&[1, 0, 0]));
    out.extend(block(&file));
    out.extend(b"hello");
    if !extra.is_empty() {
        // Type 2, extra records and no data follow; nothing is said but the
        // mode.
        let head = [2, 3, extra.len() as u8, 0, 0, 0, 0o100, 0, 1, 1, b'b'];
        out.extend(block(&[&head, extra].concat()));
    }
    out.extend(block(&[5, 0, 0]));
    out
}

/// A 7Z file whose members are each in a block of its own, stored as they
/// are. None is longer than 127 bytes.
fn seven_z(members: &[(&str, &[u8])]) -> Vec<u8> {
    seven_z_with(members, None)
}

/// The same, with the `attributes` that each member has, if it says any.
fn seven_z_with(members: &[(&str, &[u8])], attributes: Option<u32>) -> Vec<u8> {
    let count = members.len() as u8;
    let sizes = || members.iter().map(|(_, bytes)| bytes.len() as u8);
    let mut names = Vec::new();
    for (name, _) in members {
        names.extend(format!("{name}\0").encode_utf16().flat_map(u16::to_le_bytes));
    }
    let mut header = vec![1, 4, 6, 0, count, 9];
    header.extend(sizes());
    header.extend([0, 7, 11, count, 0]);
    members.iter().for_each(|_| header.extend([1, 1, 0]));
    header.push(12);
    header.extend(sizes());
    header.extend([10, 1]);
    for (_, bytes) in members {
        header.extend(crc32fast::hash(bytes).to_le_bytes());
    }
    header.extend([0, 8, 0, 0, 5, count, 17, names.len() as u8 + 1, 0]);
    header.extend(names);
    if let Some(attributes) = attributes {
        // All have them, and they are here.
        header.extend([21, 2 + 4 * count, 1, 0]);
        members.iter().for_each(|_| header.extend(attributes.to_le_bytes()));
    }
    header.extend([0, 0]);
    let packed: Vec<u8> = members.iter().flat_map(|(_, bytes)| bytes.iter().copied()).collect();
    let mut start = (packed.len() as u64).to_le_bytes().to_vec();
    start.extend((header.len() as u64).to_le_bytes());
    start.extend(crc32fast::hash(&header).to_le_bytes());
    let mut out = b"7z\xbc\xaf\x27\x1c\0\x04".to_vec();
    out.extend(crc32fast::hash(&start).to_le_bytes());
    out.extend(start);
    out.extend(packed);
    out.extend(header);
    out
}

fn cabinet() -> Vec<u8> {
    let mut builder = cab::CabinetBuilder::new();
    let folder = builder.add_folder(cab::CompressionType::MsZip);
    folder.add_file("dir\\a.txt");
    folder.add_file("b");
    let mut writer = builder.build(std::io::Cursor::new(Vec::new())).unwrap();
    while let Some(mut file) = writer.next_file().unwrap() {
        file.write_all(if file.file_name() == "b" { b"bee" } else { b"hello" }).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// A thing with its bytes, or why it has none.
type Unpacked = (Thing, Result<Vec<u8>, Failed>);

/// Takes every thing and its bytes.
#[derive(Default)]
struct All {
    things: Vec<Unpacked>,
    bytes: Vec<u8>,
}

impl Sink for All {
    fn thing(&mut self, thing: Thing) -> Result<bool, Failed> {
        self.things.push((thing, Ok(Vec::new())));
        assert!(self.things.len() < 1000, "an archive without an end");
        Ok(true)
    }

    fn bytes(&mut self, bytes: &[u8]) -> Result<(), Failed> {
        self.bytes.extend(bytes);
        assert!(self.bytes.len() < 1 << 20, "a member without an end");
        Ok(())
    }

    fn end(&mut self, how: Result<(), Failed>) -> Result<(), Failed> {
        let bytes = std::mem::take(&mut self.bytes);
        self.things.last_mut().unwrap().1 = how.map(|()| bytes);
        Ok(())
    }
}

/// Every thing of an archive.
fn all(name: &str, bytes: &[u8], password: Option<&str>) -> Result<Vec<Unpacked>, Failed> {
    let mut all = All::default();
    open(given(name, bytes), password)?.reader.unpack(&mut all)?;
    Ok(all.things)
}

fn paths(things: &[Unpacked]) -> Vec<String> {
    things.iter().map(|(thing, _)| String::from_utf8_lossy(&thing.path).into_owned()).collect()
}

#[test]
fn a_backslash_of_a_unix_is_a_letter_of_a_name_in_a_7z_file() {
    let of = |name, attributes| {
        let file = seven_z_with(&[(name, b"hi")], attributes);
        paths(&all("a.7z", &file, None).unwrap())
    };
    // A plain file with the mode of a Unix, and one of Windows.
    assert_eq!(of("a\\b", Some(0o100_644 << 16 | 0x8020)), ["a\\b"]);
    assert_eq!(of("a\\b", Some(0x20)), ["a/b"]);
    assert_eq!(of("a\\b", None), ["a/b"]);
    // What has both kinds has its folders said already.
    assert_eq!(of("d/a\\b", None), ["d/a\\b"]);
}

fn hello(name: &str, bytes: &[u8], path: &str) {
    let things = all(name, bytes, None).unwrap_or_else(|why| panic!("{name}: {why}"));
    let found = things.iter().find(|(thing, _)| thing.path == path.as_bytes());
    let (thing, contents) = found.unwrap_or_else(|| panic!("{name}: {:?}", paths(&things)));
    assert_eq!(contents.as_deref(), Ok(&b"hello"[..]), "{name}");
    assert_eq!(thing.what, What::File, "{name}");
}

#[test]
fn every_format_gives_its_members_and_their_bytes() {
    let stored = Member { method: 0, ..Member::new("s", b"hello") };
    hello("a.zip", &zip(&[Member::new("d/a.txt", b"hello"), stored]), "d/a.txt");
    hello("a.tar", &tar(), "a/b.txt");
    hello("a.tgz", &gzip(&tar()), "a/b.txt");
    hello("a.cpio", &cpio(), "usr/run");
    hello("a.a", &ar(&[("a.txt/", b"hello")]), "a.txt");
    hello("a.deb", &deb(), "a/b.txt");
    hello("a.rpm", &rpm(), "usr/run");
    hello("a.iso", &iso(), "DIR/A.TXT");
    hello("a.rar", &rar(b""), "a.txt");
    hello("a.7z", &seven_z(&[("a.txt", b"hello")]), "a.txt");
    hello("a.cab", &cabinet(), "dir/a.txt");
    hello("notes.txt.gz", &gzip(b"hello"), "notes.txt");
}

#[test]
fn a_tar_file_s_long_names_links_and_records_are_taken() {
    let things = all("a.tar", &tar(), None).unwrap();
    assert_eq!(paths(&things), ["a/", "a/b.txt", &"l".repeat(200), "päth/x"]);
    assert_eq!(things[0].0.what, What::Folder);
    assert_eq!(things[2].0.what, What::Link(b"a/b.txt".to_vec()));
    assert_eq!(things[3].0.what, What::Same(b"a/b.txt".to_vec()));
    assert_eq!(things[1].0.changed, Some(0o14_000_000_000));
    assert!(things[1].0.mode.is_some_and(|mode| mode & 0o111 != 0));
}

#[test]
fn a_sparse_file_of_tar_has_its_holes_as_zeros() {
    let whole = b"\0\0ab\0\0\0\0\0\0cd\0\0\0\0\0\0\0\0";
    for (form, file) in sparse_forms() {
        let things = all("a.tar", &file, None).unwrap();
        assert_eq!(paths(&things), ["name", "after"], "{form}");
        assert_eq!(things[0].0.size, Some(20), "{form}");
        assert_eq!(things[0].1.as_deref(), Ok(&whole[..]), "{form}");
        assert_eq!(things[1].1.as_deref(), Ok(&b"after"[..]), "{form}");
    }
    // More stretches than the header holds.
    let many = [(0, 1), (2, 1), (4, 1), (6, 1), (8, 1), (10, 1)];
    let things = all("a.tar", &sparse_gnu(&many, 11, b"abcdef"), None).unwrap();
    assert_eq!(things[0].1.as_deref(), Ok(&b"a\0b\0c\0d\0e\0f"[..]));
}

#[test]
fn a_broken_map_of_a_sparse_file_leaves_the_members_after_it() {
    let maps = [
        // Out of order, over one another, past the end, more than is
        // stored, half a pair, no number.
        "10,2,2,2",
        "2,2,3,2",
        "2,2,19,2",
        "2,2,10,3",
        "2,2,10",
        "2,x",
        "18446744073709551615,2",
    ];
    for map in maps {
        let file = sparse_pax(&[("GNU.sparse.size", "20"), ("GNU.sparse.map", map)], b"abcd");
        let things = all("a.tar", &file, None).unwrap();
        assert_eq!(things[0].1, Err(Failed::Damaged), "{map}");
        assert_eq!(things[1].1.as_deref(), Ok(&b"after"[..]), "{map}");
    }
    let no_size = sparse_pax(&[("GNU.sparse.map", "2,4")], b"abcd");
    assert_eq!(all("a.tar", &no_size, None).unwrap()[0].1, Err(Failed::Damaged));
    let vast = vec!["0,0"; (1 << 16) + 1].join(",");
    let file = sparse_pax(&[("GNU.sparse.size", "20"), ("GNU.sparse.map", &vast)], b"");
    assert_eq!(all("a.tar", &file, None).unwrap()[0].1, Err(Failed::TooLarge));
    for map in ["", "1\n", "99999999999999999999\n", "1000000000\n"] {
        let said = [("GNU.sparse.major", "1"), ("GNU.sparse.realsize", "20")];
        let mut stored = map.as_bytes().to_vec();
        stored.resize(512, 0);
        let things = all("a.tar", &sparse_pax(&said, &stored), None).unwrap();
        assert!(things[0].1.is_err(), "{map}");
        assert_eq!(things[1].1.as_deref(), Ok(&b"after"[..]), "{map}");
    }
}

#[test]
fn a_cpio_file_s_links_have_the_contents_of_the_last_one() {
    let member = |name: &str, place: u32, bytes: &[u8]| {
        let numbers = [place, 0o100_644, 0, 0, 2, 1, bytes.len() as u32, 0, 0, 0, 0];
        let mut member = b"070701".to_vec();
        numbers.iter().for_each(|number| member.extend(format!("{number:08x}").bytes()));
        member.extend(format!("{:08x}{:08x}{name}\0", name.len() + 1, 0).bytes());
        member.resize(member.len().next_multiple_of(4), 0);
        member.extend(bytes);
        member.resize(member.len().next_multiple_of(4), 0);
        member
    };
    let members = [
        ("a", 1, &b""[..]),
        ("x", 2, b""),
        ("b", 1, b"hello"),
        ("y", 2, b""),
        ("TRAILER!!!", 0, b""),
    ];
    let file: Vec<u8> =
        members.iter().flat_map(|(name, place, bytes)| member(name, *place, bytes)).collect();
    let things = all("a.cpio", &file, None).unwrap();
    let what: Vec<&What> = things.iter().map(|(thing, _)| &thing.what).collect();
    assert_eq!(paths(&things), ["b", "a", "x", "y"]);
    assert_eq!(
        what,
        [&What::File, &What::Same(b"b".into()), &What::File, &What::Same(b"x".into())]
    );
    assert_eq!(things[0].1.as_deref(), Ok(&b"hello"[..]));
}

#[test]
fn every_packing_of_a_stream_is_undone() {
    let mut bzip2 = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    bzip2.write_all(b"hello").unwrap();
    let mut lz4 = lz4_flex::frame::FrameEncoder::new(Vec::new());
    lz4.write_all(b"hello").unwrap();
    hello("a.bz2", &bzip2.finish().unwrap(), "a");
    hello("a.lz4", &lz4.finish().unwrap(), "a");
    // Zstandard with one block that is not packed.
    hello("a.zst", b"\x28\xb5\x2f\xfd\x20\x05\x29\0\0hello", "a");
    // Two frames, and one of another program between them.
    let two = b"\x28\xb5\x2f\xfd\x20\x03\x19\0\0hel\x51\x2a\x4d\x18\x02\0\0\0??\x28\xb5\x2f\xfd\x20\x02\x11\0\0lo";
    hello("a.zst", two, "a");
    // One with a sum over what it holds, which is also held against it.
    let summed = *b"\x28\xb5\x2f\xfd\x24\x05\x29\0\0hello\xa3\x6d\x9f\x88";
    hello("a.zst", &summed, "a");
    let broken = summed.map(|byte| if byte == b'e' { b'a' } else { byte });
    // One so short is read to its end before anything is said of it.
    assert_eq!(all("a.zst", &broken, None).unwrap_err(), Failed::Damaged);
    // A window of 2 GiB.
    let vast = all("a.zst", b"\x28\xb5\x2f\xfd\0\xa8\x29\0\0hello", None);
    assert_eq!(vast.unwrap_err(), Failed::TooLarge);
}

#[test]
fn a_cabinet_s_members_go_over_its_blocks() {
    // Numbers, so that no block looks like the one before it.
    let long: Vec<u8> = (0u32..30_000).flat_map(|number| (number * 7).to_le_bytes()).collect();
    let members = [("a", &long[..70_000]), ("empty", b""), ("b", &long[..]), ("c", b"end")];
    for method in [cab::CompressionType::MsZip, cab::CompressionType::None] {
        let mut builder = cab::CabinetBuilder::new();
        builder.set_reserve_data(vec![1, 2, 3]);
        for half in members.chunks(3) {
            let folder = builder.add_folder(method);
            half.iter().for_each(|(name, _)| _ = folder.add_file(*name));
        }
        let mut writer = builder.build(std::io::Cursor::new(Vec::new())).unwrap();
        for (_, bytes) in members {
            writer.next_file().unwrap().unwrap().write_all(bytes).unwrap();
        }
        let mut file = writer.finish().unwrap().into_inner();
        let things = all("a.cab", &file, None).unwrap();
        for ((name, bytes), (thing, read)) in members.iter().zip(&things) {
            assert_eq!((thing.path.as_slice(), read.as_deref()), (name.as_bytes(), Ok(*bytes)));
        }
        // The last block is that of `c`, with its checksum ahead of it.
        *file.last_mut().unwrap() ^= 1;
        assert_eq!(all("a.cab", &file, None).unwrap()[3].1, Err(Failed::Damaged));
    }
}

#[test]
fn a_zip_file_is_held_to_what_its_table_says() {
    let plain = zip(&[Member { method: 0, ..Member::new("a", b"hello") }]);
    let at = plain.windows(5).position(|five| five == b"hello").unwrap();
    let mut changed = plain.clone();
    changed[at] = b'j';
    assert_eq!(all("a.zip", &changed, None).unwrap()[0].1, Err(Failed::Damaged));
    let unread = Member { method: 1, ..Member::new("a", b"hello") };
    assert_eq!(all("a.zip", &zip(&[unread]), None).unwrap()[0].1, Err(Failed::Unknown));
    // Two members in one place.
    let two = zip(&[Member::new("a", b"hello"), Member::new("b", b"hello")]);
    let second = two.windows(4).rposition(|four| four == b"PK\x01\x02").unwrap();
    let mut overlapping = two.clone();
    overlapping[second + 42..second + 46].fill(0);
    assert_eq!(all("a.zip", &overlapping, None).unwrap_err(), Failed::Damaged);
    // A program before the file.
    let joined = [b"#!/bin/sh\n".to_vec(), plain].concat();
    hello("a.run", &joined, "a");
}

#[test]
fn a_locked_member_needs_its_password() {
    // "hello" locked with "secret" by the old cipher, as made by zip(1).
    let mut keys = [0x1234_5678u32, 0x2345_6789, 0x3456_7890];
    let stir = |keys: &mut [u32; 3], plain: u8| {
        let crc = |key: u32, byte: u8| {
            let mut hasher = crc32fast::Hasher::new_with_initial(!key);
            hasher.update(&[byte]);
            !hasher.finalize()
        };
        keys[0] = crc(keys[0], plain);
        keys[1] = keys[1].wrapping_add(keys[0] & 0xff).wrapping_mul(134_775_813).wrapping_add(1);
        keys[2] = crc(keys[2], (keys[1] >> 24) as u8);
    };
    b"secret".iter().for_each(|&byte| stir(&mut keys, byte));
    let mut plain = vec![7; 11];
    plain.push((crc32fast::hash(b"hello") >> 24) as u8);
    plain.extend(b"hello");
    let locked: Vec<u8> = plain
        .iter()
        .map(|&byte| {
            let key = keys[2] | 2;
            stir(&mut keys, byte);
            byte ^ (key.wrapping_mul(key ^ 1) >> 8) as u8
        })
        .collect();
    let mut file = zip(&[Member { method: 0, flags: 1, ..Member::new("a", &locked) }]);
    // The table and the header say the checksum and length of what is inside.
    let table = file.windows(4).position(|four| four == b"PK\x01\x02").unwrap();
    for at in [14, table + 16] {
        file[at..at + 4].copy_from_slice(&crc32fast::hash(b"hello").to_le_bytes());
    }
    file[table + 24..table + 28].copy_from_slice(&5u32.to_le_bytes());
    let read = |password| all("a.zip", &file, password).unwrap().remove(0).1;
    assert_eq!(read(Some("secret")), Ok(b"hello".to_vec()));
    assert_eq!(read(None), Err(Failed::Locked));
    assert_eq!(read(Some("Secret")), Err(Failed::WrongPassword));
    let look = preview(given("a.zip", &file)).unwrap();
    assert!(look.preview.holds.unwrap().locked);
}

#[test]
fn a_listing_names_what_can_be_shown() {
    let members = [
        Member::new("d/", b""),
        Member { flags: 0, name: b"Gr\x81n", ..Member::new("", b"123") },
        Member::new("a\nb", b""),
        Member { mode: 0o120_777, ..Member::new("to", b"d") },
    ];
    let look = preview(given("a.zip", &zip(&members))).unwrap();
    let names: Vec<(&str, Kind, Option<u64>)> =
        look.names.iter().map(|name| (&*name.path, name.kind, name.size)).collect();
    assert_eq!(
        names,
        [("d", Kind::Folder, None), ("Grün", Kind::File, Some(3)), ("to", Kind::Link, None)]
    );
    let holds = Holds { things: 4, bytes: 4, locked: false, more: false };
    assert_eq!(look.preview.holds, Some(holds));
}

#[test]
fn a_cut_archive_lists_what_it_still_has() {
    let tar = tar();
    let look = preview(given("a.tar", &tar[..1500])).unwrap();
    assert_eq!(look.names.len(), 2);
    assert!(look.preview.holds.unwrap().more);
    assert_eq!(preview(given("a.zip", b"PK\x03\x04rest")), Err(Nothing::Damaged));
    assert_eq!(preview(given("a.txt", b"hello")), Err(Nothing::Unknown));
}

#[test]
fn no_cut_and_no_changed_byte_is_more_than_damage() {
    let zipped = zip(&[Member::new("d/a.txt", b"hello hello")]);
    let samples = [
        ("a.zip", zipped),
        ("a.tar", tar()),
        ("a.tgz", gzip(&tar())),
        ("a.cpio", cpio()),
        ("a.deb", deb()),
        ("a.rpm", rpm()),
        ("a.iso", iso()),
        ("a.rar", rar(b"")),
        ("a.7z", seven_z(&[("a.txt", b"hello"), ("b", b"bee")])),
        ("a.cab", cabinet()),
    ];
    let sparse = sparse_forms().into_iter().map(|(_, file)| ("a.tar", file));
    for (name, whole) in samples.into_iter().chain(sparse) {
        // The image is large and mostly zeros.
        let step = if name == "a.iso" { 37 } else { 1 };
        for at in (0..whole.len()).step_by(step) {
            let _ = all(name, &whole[..at], None);
            let _ = preview(given(name, &whole[..at]));
            for change in [1, 0x80, 0xff] {
                let mut changed = whole.clone();
                changed[at] ^= change;
                let _ = all(name, &changed, None);
                let _ = preview(given(name, &changed));
            }
        }
    }
}
