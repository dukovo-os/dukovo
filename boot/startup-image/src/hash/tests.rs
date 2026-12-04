// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

#[test]
fn hash_in_pieces_equals_whole() {
    // 3 MiB and a ragged tail, so the last piece is short, with bytes that
    // differ from one position to the next.
    for length in [3 * PIECE_SIZE, 3 * PIECE_SIZE + 17] {
        let file: Vec<u8> = (0..length).map(|at| (at % 251) as u8 ^ (at / 4099) as u8).collect();
        let mut whole = Sha256::default();
        whole.update(&file);
        let mut pieces = Sha256::default();
        for piece in file.chunks(PIECE_SIZE) {
            pieces.update(piece);
        }
        assert_eq!(pieces.finish(), whole.finish(), "{length} bytes");
    }
}

#[test]
fn a_known_hash_is_the_published_one() {
    // The example of FIPS 180-4: the SHA-256 of "abc".
    let mut hasher = Sha256::default();
    hasher.update(b"abc");
    assert_eq!(
        to_hex(&hasher.finish()),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn hex_is_64_lowercase_digits_both_ways() {
    let text = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    let hash = from_hex(text).unwrap();
    assert_eq!(hash[..3], [0, 1, 2]);
    assert_eq!(hash[31], 0x1f);
    assert_eq!(to_hex(&hash), text);
    assert_eq!(from_hex(&text[..63]), None);
    assert_eq!(from_hex(&format!("{text}0")), None);
    assert_eq!(from_hex(&text.to_uppercase()), None);
    assert_eq!(from_hex(&text.replace('0', "g")), None);
}
