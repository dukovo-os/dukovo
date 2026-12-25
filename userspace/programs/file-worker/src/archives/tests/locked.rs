// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Locked archives, and the ways of packing that few write.

use std::io::Write;

use aes::cipher::{KeyIvInit, StreamCipher};
use hmac::{KeyInit, Mac};

use super::{Failed, Member, all, zip};
use crate::archives::preview;
use crate::given::tests::given;

/// "hello" locked with "secret" by WinZip's AES of `strength`, as ZIP's
/// member holds it.
fn locked_aes(strength: u8) -> Vec<u8> {
    let key = 8 + 8 * usize::from(strength);
    let salt = vec![strength; key / 2];
    let mut keys = vec![0; key * 2 + 2];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(b"secret", &salt, 1000, &mut keys);
    let mut bytes = b"hello".to_vec();
    let mut counter = [0; 16];
    counter[0] = 1;
    let cipher_key = &keys[..key];
    match strength {
        1 => ctr::Ctr128LE::<aes::Aes128>::new_from_slices(cipher_key, &counter)
            .unwrap()
            .apply_keystream(&mut bytes),
        2 => ctr::Ctr128LE::<aes::Aes192>::new_from_slices(cipher_key, &counter)
            .unwrap()
            .apply_keystream(&mut bytes),
        _ => ctr::Ctr128LE::<aes::Aes256>::new_from_slices(cipher_key, &counter)
            .unwrap()
            .apply_keystream(&mut bytes),
    }
    let mut mac = hmac::Hmac::<sha1::Sha1>::new_from_slice(&keys[key..key * 2]).unwrap();
    mac.update(&bytes);
    let mac = mac.finalize().into_bytes();
    [&salt[..], &keys[key * 2..], &bytes, &mac[..10]].concat()
}

#[test]
fn winzip_s_aes_of_every_strength_is_opened_with_its_password() {
    for (strength, version) in [(1, 1), (2, 2), (3, 2)] {
        let bytes = locked_aes(strength);
        // AES's extra field: its version, "AE", the strength and the real
        // method, which stores.
        let extra = [1, 0x99, 7, 0, version, 0, b'A', b'E', strength, 0, 0];
        let member = Member {
            method: 99,
            flags: 1,
            extra: &extra,
            unpacked: Some(b"hello"),
            ..Member::new("a", &bytes)
        };
        let file = zip(&[member]);
        let read = |password| all("a.zip", &file, password).unwrap().remove(0).1;
        assert_eq!(read(Some("secret")), Ok(b"hello".to_vec()), "{strength}");
        assert_eq!(read(Some("Secret")), Err(Failed::WrongPassword), "{strength}");
        assert_eq!(read(None), Err(Failed::Locked), "{strength}");
        // A byte of the member that was changed is found out.
        let at = file.windows(bytes.len()).position(|it| it == bytes).unwrap();
        let mut changed = file.clone();
        changed[at + bytes.len() - 11] ^= 1;
        let read = all("a.zip", &changed, Some("secret")).unwrap().remove(0).1;
        assert_eq!(read, Err(Failed::Damaged), "{strength}");
    }
}

#[test]
fn every_way_a_zip_file_is_packed_is_undone() {
    let mut deflate = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    deflate.write_all(b"hello").unwrap();
    let mut bzip2 = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    bzip2.write_all(b"hello").unwrap();
    // A version, the length of the properties, those, and LZMA's stream.
    let lzma = [
        9, 20, 5, 0, 93, 0, 16, 0, 0, 0, 52, 25, 73, 238, 142, 104, 33, 255, 255, 255, 185, 224, 0,
        0,
    ];
    let xz = [
        253, 55, 122, 88, 90, 0, 0, 1, 105, 34, 222, 54, 2, 0, 33, 1, 22, 0, 0, 0, 116, 47, 229,
        163, 1, 0, 4, 104, 101, 108, 108, 111, 0, 0, 0, 0, 134, 166, 16, 54, 0, 1, 25, 5, 188, 232,
        236, 203, 144, 66, 153, 13, 1, 0, 0, 0, 0, 1, 89, 90,
    ];
    let ways: [(u16, &[u8]); 5] = [
        // Deflate64 reads what deflate writes of a few letters.
        (9, &deflate.finish().unwrap()),
        (12, &bzip2.finish().unwrap()),
        (14, &lzma),
        (93, b"\x28\xb5\x2f\xfd\x20\x05\x29\0\0hello"),
        (95, &xz),
    ];
    for (method, bytes) in ways {
        let member = Member { method, unpacked: Some(b"hello"), ..Member::new("a", bytes) };
        let things = all("a.zip", &zip(&[member]), None).unwrap();
        assert_eq!(things[0].1.as_deref(), Ok(&b"hello"[..]), "{method}");
    }
}

#[test]
fn seven_z_s_ppmd_is_undone() {
    // As 7z writes "hello" to a member a.txt with `-m0=ppmd -mhc=off`.
    let file = [
        55, 122, 188, 175, 39, 28, 0, 4, 15, 137, 167, 253, 9, 0, 0, 0, 0, 0, 0, 0, 82, 0, 0, 0, 0,
        0, 0, 0, 187, 27, 157, 249, 0, 103, 251, 131, 125, 111, 240, 76, 0, 1, 4, 6, 0, 1, 9, 9, 0,
        7, 11, 1, 0, 1, 35, 3, 4, 1, 5, 6, 0, 0, 1, 0, 12, 5, 0, 8, 10, 1, 134, 166, 16, 54, 0, 0,
        5, 1, 25, 6, 0, 0, 0, 0, 0, 0, 17, 13, 0, 97, 0, 46, 0, 116, 0, 120, 0, 116, 0, 0, 0, 20,
        10, 1, 0, 179, 212, 122, 180, 98, 147, 221, 1, 21, 6, 1, 0, 32, 128, 164, 129, 0, 0,
    ];
    let things = all("a.7z", &file, None).unwrap();
    assert_eq!(things[0].1.as_deref(), Ok(&b"hello"[..]));
}

#[test]
fn a_locked_member_of_a_7z_file_is_listed_and_needs_a_password() {
    let mut name = Vec::new();
    name.extend("a.txt\0".encode_utf16().flat_map(u16::to_le_bytes));
    // One block with one coder, AES, with its number of turns.
    let mut header = vec![1, 4, 6, 0, 1, 9, 16, 0];
    header.extend([7, 11, 1, 0, 1, 0x24, 6, 0xf1, 7, 1, 1, 6, 12, 5]);
    header.extend([0, 8, 0, 0, 5, 1, 17, name.len() as u8 + 1, 0]);
    header.extend(name);
    header.extend([0, 0]);
    let mut start = 16u64.to_le_bytes().to_vec();
    start.extend((header.len() as u64).to_le_bytes());
    start.extend(crc32fast::hash(&header).to_le_bytes());
    let mut file = b"7z\xbc\xaf\x27\x1c\0\x04".to_vec();
    file.extend(crc32fast::hash(&start).to_le_bytes());
    file.extend(start);
    file.extend([0; 16]);
    file.extend(header);
    let look = preview(given("a.7z", &file)).unwrap();
    assert!(look.preview.holds.unwrap().locked);
    assert_eq!(look.names[0].path, "a.txt");
    assert_eq!(all("a.7z", &file, None).unwrap()[0].1, Err(Failed::Locked));
}

#[test]
fn a_rar_file_with_locked_headers_needs_a_password() {
    // The header that says so: its type, no flags; the version, no flags,
    // the number of turns and the salt.
    let mut block = vec![21, 4, 0, 0, 0, 15];
    block.extend([0; 16]);
    let mut file = b"Rar!\x1a\x07\x01\0".to_vec();
    file.extend(crc32fast::hash(&block).to_le_bytes());
    file.extend(block);
    assert_eq!(preview(given("a.rar", &file)), Err(file_work::inside::Nothing::Locked));
    assert_eq!(all("a.rar", &file, None).map(|_| ()), Err(Failed::Locked));
}

#[test]
fn cpio_s_old_form_and_the_one_with_a_checksum_are_read() {
    let old = |name: &str, bytes: &[u8]| {
        let fields = format!("{:012o}{:06o}{:024o}", 0, 0o100_644, 0);
        let lengths = format!("{:011o}{:06o}{:011o}", 7, name.len() + 1, bytes.len());
        let mut member = format!("070707{fields}{lengths}{name}\0").into_bytes();
        member.extend(bytes);
        member
    };
    let file = [old("a", b"hello"), old("TRAILER!!!", b"")].concat();
    let things = all("a.cpio", &file, None).unwrap();
    assert_eq!(things[0].1.as_deref(), Ok(&b"hello"[..]));
    assert_eq!(things[0].0.changed, Some(7));
    let mut file = super::cpio();
    let at = file.windows(5).position(|five| five == b"hello").unwrap();
    file[at] = b'j';
    assert_eq!(all("a.cpio", &file, None).unwrap()[1].1, Err(Failed::Damaged));
}
