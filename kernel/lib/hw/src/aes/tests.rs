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
            lend(&mut |vectors| key.encrypt(vectors, &mut unit, 512, number, 1));
            assert_eq!(hex(&unit[..32]), start);
            assert_eq!(hex(&unit[480..]), end);
            lend(&mut |vectors| key.decrypt(vectors, &mut unit, 512, number, 1));
            assert_eq!(unit, plain);
        }
    }
}
