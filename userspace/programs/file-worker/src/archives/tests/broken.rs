// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Archives that are broken in one place: what is whole comes out, and what
//! is not is said to be damaged.

use std::io::Write;

use super::{All, Failed, Member, Unpacked, What};
use super::{gzip, iso, open, preview, rar, seven_z, tar, tar_member, zip};
use crate::given::tests::given;

/// Every thing that comes out of an archive, and how it ended.
fn unpacked(name: &str, bytes: &[u8]) -> (Vec<Unpacked>, Result<(), Failed>) {
    let mut all = All::default();
    let ended = open(given(name, bytes), None).and_then(|mut it| it.reader.unpack(&mut all));
    (all.things, ended)
}

/// What there is of each thing.
fn contents(things: &[Unpacked]) -> Vec<Result<&[u8], Failed>> {
    things.iter().map(|(_, bytes)| bytes.as_deref().map_err(|why| *why)).collect()
}

#[test]
fn a_zip_file_has_as_many_members_as_its_table() {
    // The number in the file has 16 bits, and some programs write no other.
    let many: Vec<Member> =
        (0..0x1_0001).map(|_| Member { method: 0, ..Member::new("n", b"") }).collect();
    let look = preview(given("a.zip", &zip(&many))).unwrap();
    assert_eq!(look.preview.holds.unwrap().things, 0x1_0001);

    let mut file = zip(&[Member::new("a", b"hello"), Member::new("b", b"hello")]);
    let end = file.len() - 22;
    for wrong in [1, 3] {
        file[end + 10] = wrong;
        assert_eq!(unpacked("a.zip", &file).1, Err(Failed::Damaged), "{wrong}");
    }
}

#[test]
fn a_damaged_link_of_a_zip_file_leaves_the_members_after_it() {
    let link = Member { method: 0, mode: 0o120_777, ..Member::new("to", b"d/a.txt") };
    let mut file = zip(&[link, Member::new("a", b"hello")]);
    assert_eq!(unpacked("a.zip", &file).0[0].0.what, What::Link(b"d/a.txt".to_vec()));
    let at = file.windows(7).position(|seven| seven == b"d/a.txt").unwrap();
    file[at] ^= 1;
    let (things, ended) = unpacked("a.zip", &file);
    assert_eq!((contents(&things), ended), (vec![Err(Failed::Damaged), Ok(&b"hello"[..])], Ok(())));
    assert_eq!(things[0].0.what, What::File);
}

#[test]
fn a_tar_file_is_whole_only_with_its_end() {
    let whole = tar();
    assert_eq!(unpacked("a.tar", &whole).1, Ok(()));
    let without_end = &whole[..whole.len() - 1024];
    let (things, ended) = unpacked("a.tar", without_end);
    assert_eq!((things.len(), ended), (4, Err(Failed::Damaged)));
    // The checksum of what it is packed with is behind that end.
    let mut packed = gzip(&whole);
    let sum = packed.len() - 8;
    packed[sum] ^= 1;
    let (things, ended) = unpacked("a.tgz", &packed);
    assert_eq!((things.len(), ended), (4, Err(Failed::Damaged)));
    // One with nothing in it is whole too.
    assert_eq!(unpacked("a.tar.gz", &gzip(&[0; 1024])).1, Ok(()));
    let one = [tar_member("a", b'0', b"hello", ""), vec![0; 512]].concat();
    assert_eq!(unpacked("a.tar", &one).1, Ok(()));
}

#[test]
fn a_damaged_block_of_a_cabinet_is_not_made_up_for_by_the_next() {
    let long: Vec<u8> = (0u32..20_000).flat_map(|number| (number * 7).to_le_bytes()).collect();
    let folders: [&[(&str, &[u8])]; 2] =
        [&[("a", &long[..70_000]), ("empty", b""), ("b", &long)], &[("c", b"end")]];
    for method in [cab::CompressionType::MsZip, cab::CompressionType::None] {
        let mut builder = cab::CabinetBuilder::new();
        for members in folders {
            let folder = builder.add_folder(method);
            members.iter().for_each(|(name, _)| _ = folder.add_file(*name));
        }
        let mut writer = builder.build(std::io::Cursor::new(Vec::new())).unwrap();
        for (_, bytes) in folders.concat() {
            writer.next_file().unwrap().unwrap().write_all(bytes).unwrap();
        }
        let mut file = writer.finish().unwrap().into_inner();
        // The table of folders is behind the header, and begins with where
        // the first block of each is.
        let block = u32::from_le_bytes(file[36..40].try_into().unwrap()) as usize;
        file[block + 20] ^= 1;
        let damaged = Err(Failed::Damaged);
        let expected = vec![damaged, Ok(&b""[..]), damaged, Ok(b"end")];
        let (things, ended) = unpacked("a.cab", &file);
        assert_eq!((contents(&things), ended), (expected, Ok(())));
    }
}

#[test]
fn a_folder_that_is_not_in_the_image_any_more_is_said_to_be_missing() {
    let mut image = iso();
    // The second record of the root, and in it the sector it leads to.
    let at = 18 * 2048 + 34 + 2;
    image[at..at + 4].copy_from_slice(&5000u32.to_le_bytes());
    let (things, ended) = unpacked("a.iso", &image);
    assert_eq!((things.len(), ended), (1, Err(Failed::Damaged)));
    assert!(preview(given("a.iso", &image)).unwrap().preview.holds.unwrap().more);
}

#[test]
fn a_damaged_block_of_a_7z_file_leaves_the_other_blocks() {
    let mut file = seven_z(&[("a", b"hello"), ("b", b"bee")]);
    let expected = vec![Ok(&b"hello"[..]), Ok(b"bee")];
    assert_eq!(contents(&unpacked("a.7z", &file).0), expected);
    file[32] ^= 1;
    let (things, ended) = unpacked("a.7z", &file);
    assert_eq!((contents(&things), ended), (vec![Err(Failed::Damaged), Ok(&b"bee"[..])], Ok(())));
}

#[test]
fn a_rar_file_s_copy_of_an_earlier_file_is_one() {
    // Redirection, the fifth kind of extra record: of the kind file copy,
    // without flags, to `a.txt`.
    let (things, ended) = unpacked("a.rar", &rar(&[9, 5, 5, 0, 5, b'a', b'.', b't', b'x', b't']));
    assert_eq!((things.len(), ended), (2, Ok(())));
    assert_eq!(things[1].0.what, What::Copy(b"a.txt".to_vec()));
}
