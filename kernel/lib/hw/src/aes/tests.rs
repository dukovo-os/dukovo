// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fmt::Write as _;
use std::string::String;
use std::vec::Vec;

use super::*;
use crate::vectors::lend;

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut hex, byte| {
        write!(hex, "{byte:02x}").unwrap();
        hex
    })
}

/// The key `key` for each of the processor's engines; none on a processor
/// without AES-NI.
fn keys(key: &[u8]) -> Vec<XtsKey> {
    let mut keys = Vec::new();
    for narrow in [false, true] {
        let mut made = XtsKey::new();
        assert!(lend(&mut |vectors| {
            if made.set(vectors, key) {
                #[cfg(target_arch = "x86_64")]
                if narrow {
                    made.narrow();
                }
                assert_ne!(made.engine, Engine::None, "{narrow}");
            }
        }));
        if made.engine != Engine::None {
            keys.push(made);
        }
    }
    keys
}

/// IEEE 1619's vectors 4 (AES-128) and 10 (AES-256), units of 512 bytes,
/// both ways, on both engines.
#[test]
fn meets_ieee_1619() {
    let plain: Vec<u8> = (0..512u32).map(|at| at as u8).collect();
    let cases = [
        (
            "2718281828459045235360287471352631415926535897932384626433832795",
            0,
            "27a7479befa1d476489f308cd4cfa6e2a96e4bbe3208ff25287dd3819616e89c",
            "eb4a427d1923ce3ff262735779a418f20a282df920147beabe421ee5319d0568",
        ),
        (
            "2718281828459045235360287471352662497757247093699959574966967627\
             3141592653589793238462643383279502884197169399375105820974944592",
            0xff,
            "1c3b3a102f770386e4836c99e370cf9bea00803f5e482357a4ae12d414a3e63b",
            "773dad38014bd2092fa755c824bb5e54c4f36ffda9fcea70b9c6e693e148c151",
        ),
    ];
    for (key, number, start, end) in cases {
        for key in keys(&bytes(key)) {
            let mut unit = plain.clone();
            lend(&mut |vectors| key.encrypt(vectors, Piece::in_place(&mut unit), 512, number, 1));
            assert_eq!(hex(&unit[..32]), start);
            assert_eq!(hex(&unit[480..]), end);
            lend(&mut |vectors| key.decrypt(vectors, Piece::in_place(&mut unit), 512, number, 1));
            assert_eq!(unit, plain);
        }
    }
}

/// Bytes that look random and are the same each time.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

/// Every engine makes the same of units of every length, wherever the bytes
/// start and the result goes: to where they are, or to other memory, which
/// leaves them as they were and touches nothing beside it.
#[test]
fn engines_agree_wherever_the_bytes_are() {
    for bits in [32, 64] {
        let keys = keys(&noise(bits));
        for (round, blocks) in (1..=17).chain([32, 64]).enumerate() {
            let (unit, number) = (LEAST * blocks, u64::MAX - round as u64);
            let plain = noise(2 * unit);
            let mut expected: Option<Vec<u8>> = None;
            for key in &keys {
                for (from, to) in [(0, 0), (1, 0), (0, 1), (16, 8), (31, 33), (7 * round, round)] {
                    let mut source = Vec::from_iter(std::iter::repeat_n(0xa5, from));
                    source.extend(&plain);
                    let kept = source.clone();
                    let mut out = std::vec![0x5a; to + 2 * unit + 40];
                    let phys = source[from..].as_ptr() as u64;
                    let place = to..to + 2 * unit;
                    lend(&mut |vectors| {
                        let piece = Piece::fake_into(phys, &mut out[place.clone()]);
                        key.encrypt(vectors, piece, unit, number, 1);
                    });
                    assert!(source == kept, "{unit} from {from}");
                    assert!(out[..to].iter().chain(&out[place.end..]).all(|&byte| byte == 0x5a));
                    let expected = expected.get_or_insert_with(|| out[place.clone()].to_vec());
                    assert!(out[place.clone()] == *expected, "{unit} from {from} to {to}");

                    lend(&mut |vectors| {
                        let piece = Piece::in_place(&mut source[from..]);
                        key.encrypt(vectors, piece, unit, number, 1);
                    });
                    assert!(source[from..] == *expected, "{unit} at {from}");

                    let phys = source[from..].as_ptr() as u64;
                    lend(&mut |vectors| {
                        let piece = Piece::fake_into(phys, &mut out[place.clone()]);
                        key.decrypt(vectors, piece, unit, number, 1);
                        key.decrypt(vectors, Piece::fake_in_place(phys, 2 * unit), unit, number, 1);
                    });
                    assert!(out[place] == plain, "{unit} back from {from} to {to}");
                    assert!(source == kept, "{unit} back at {from}");
                }
            }
        }
    }
}
