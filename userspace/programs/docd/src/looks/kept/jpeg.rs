// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! JPEG (ITU-T T.81), written as it is needed here: small pictures, all of
//! their colors, in one pass with the tables that the standard gives as
//! examples.

use std::f32::consts::PI;

/// The order in which a block's numbers are written.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// How coarse brightness may be (table K.1), and the colors (K.2).
const COARSE: [[u8; 64]; 2] = [
    [
        16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69,
        56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81,
        104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
    ],
    [
        17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99,
        99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    ],
];

/// How much of that is used, in percent: a fifth, which is quality 90 as
/// most programs count it.
const PERCENT: u16 = 20;

/// A table of codes: how many there are of each length from 1, and what
/// they stand for, the shortest first.
type Codes = ([u8; 16], &'static [u8]);

/// The codes of a block's first number (tables K.3 and K.4).
const FIRST: [Codes; 2] = [
    ([0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
    ([0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];

/// The codes of the others (tables K.5 and K.6).
const OTHERS: [Codes; 2] = [
    (
        [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d],
        &[
            0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51,
            0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1,
            0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18,
            0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
            0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57,
            0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75,
            0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92,
            0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
            0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
            0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8,
            0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2,
            0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
        ],
    ),
    (
        [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77],
        &[
            0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07,
            0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09,
            0x23, 0x33, 0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25,
            0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38,
            0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56,
            0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74,
            0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
            0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
            0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba,
            0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6,
            0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2,
            0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
        ],
    ),
];

/// The code and its length for each thing that `codes` has one for.
fn lookup((counts, all): Codes) -> [(u16, u8); 256] {
    let mut table = [(0, 0); 256];
    let (mut code, mut all) = (0u32, all.iter());
    for (length, count) in (1..).zip(counts) {
        for what in all.by_ref().take(count.into()) {
            // No code is longer than 16 bits.
            table[usize::from(*what)] = (code as u16, length);
            code += 1;
        }
        code <<= 1;
    }
    table
}

/// What is written bit by bit.
struct Bits {
    bytes: Vec<u8>,
    waiting: u32,
    count: u8,
}

impl Bits {
    /// Writes the last `count` bits of `value`, 16 at the most.
    fn put(&mut self, value: u16, count: u8) {
        for bit in (0..count).rev() {
            self.waiting = self.waiting << 1 | u32::from(value >> bit & 1);
            self.count += 1;
            if self.count == 8 {
                let byte = self.waiting as u8;
                self.bytes.push(byte);
                if byte == 0xff {
                    // Or it would begin a mark.
                    self.bytes.push(0);
                }
                (self.waiting, self.count) = (0, 0);
            }
        }
    }

    /// Writes `value` after the code that `codes` has for its length, with
    /// `zeros` before it.
    fn number(&mut self, codes: &[(u16, u8); 256], zeros: u8, value: i32) {
        let length = (32 - value.unsigned_abs().leading_zeros()) as u8;
        let (code, bits) = codes[usize::from(zeros << 4 | length)];
        self.put(code, bits);
        // One below 0 is written as if 1 were taken from it.
        self.put((if value < 0 { value - 1 } else { value }) as u16, length);
    }
}

/// The waves that a block is made of: 8 of each of 8 lengths.
fn waves() -> [[f32; 8]; 8] {
    std::array::from_fn(|wave| {
        let height = if wave == 0 { 0.125f32.sqrt() } else { 0.5 };
        std::array::from_fn(|x| height * ((2 * x + 1) as f32 * wave as f32 * PI / 16.0).cos())
    })
}

/// How much of each wave is in the `block`, across and down.
fn in_waves(block: &[f32; 64], waves: &[[f32; 8]; 8]) -> [f32; 64] {
    // Each row's waves, then the waves of those down the columns.
    let rows: [f32; 64] = std::array::from_fn(|at| {
        let row = &block[at / 8 * 8..][..8];
        waves[at % 8].iter().zip(row).map(|(wave, value)| wave * value).sum()
    });
    std::array::from_fn(|at| {
        let column = rows[at % 8..].iter().step_by(8);
        waves[at / 8].iter().zip(column).map(|(wave, value)| wave * value).sum()
    })
}

/// Begins a part of the file with its `mark`, whose bytes are `bytes`.
fn part(file: &mut Vec<u8>, mark: u8, bytes: &[u8]) {
    let length = (bytes.len() as u16 + 2).to_be_bytes();
    file.extend([0xff, mark, length[0], length[1]]);
    file.extend(bytes);
}

/// The JPEG file of `rgba`, whose rows have `width` pixels and whose alpha
/// is left out. No side is longer than 65,535, or 0.
#[must_use]
pub fn write(rgba: &[u8], width: u16, height: u16) -> Vec<u8> {
    let coarse = COARSE.map(|table| {
        // No number that is used so is below 2.
        table.map(|each| ((u16::from(each) * PERCENT + 50) / 100).max(1) as u8)
    });
    let mut file = vec![0xff, 0xd8];
    part(&mut file, 0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    for (number, table) in (0..).zip(&coarse) {
        let table: Vec<u8> = ZIGZAG.iter().map(|&at| table[at]).collect();
        part(&mut file, 0xdb, &[&[number][..], &table].concat());
    }
    let ([high, low], [left, right]) = (height.to_be_bytes(), width.to_be_bytes());
    // 8 bits, and three colors, none of them in fewer pixels.
    part(&mut file, 0xc0, &[8, high, low, left, right, 3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]);
    for (class, tables) in [(0x00, FIRST), (0x10, OTHERS)] {
        for (number, (counts, all)) in (0..).zip(tables) {
            part(&mut file, 0xc4, &[&[class | number][..], &counts, all].concat());
        }
    }
    part(&mut file, 0xda, &[3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);
    let (first, others) = (FIRST.map(lookup), OTHERS.map(lookup));
    let waves = waves();
    let mut bits = Bits { bytes: file, waiting: 0, count: 0 };
    let mut before = [0; 3];
    let (width, height) = (usize::from(width), usize::from(height));
    for top in (0..height).step_by(8) {
        for left in (0..width).step_by(8) {
            let mut blocks = [[0.0; 64]; 3];
            for at in 0..64 {
                // Past the edge the last pixel goes on.
                let x = (left + at % 8).min(width - 1);
                let y = (top + at / 8).min(height - 1);
                let pixel = &rgba[(y * width + x) * 4..][..3];
                let [red, green, blue] = [pixel[0], pixel[1], pixel[2]].map(f32::from);
                blocks[0][at] = 0.299 * red + 0.587 * green + 0.114 * blue - 128.0;
                blocks[1][at] = -0.168_736 * red - 0.331_264 * green + 0.5 * blue;
                blocks[2][at] = 0.5 * red - 0.418_688 * green - 0.081_312 * blue;
            }
            for (color, block) in blocks.iter().enumerate() {
                let table = color.min(1);
                let found = in_waves(block, &waves);
                let rounded: [i32; 64] = std::array::from_fn(|at| {
                    (found[ZIGZAG[at]] / f32::from(coarse[table][ZIGZAG[at]])).round() as i32
                });
                bits.number(&first[table], 0, rounded[0] - before[color]);
                before[color] = rounded[0];
                let mut zeros = 0;
                for &value in &rounded[1..] {
                    if value == 0 {
                        zeros += 1;
                        continue;
                    }
                    while zeros > 15 {
                        let (code, count) = others[table][0xf0];
                        bits.put(code, count);
                        zeros -= 16;
                    }
                    bits.number(&others[table], zeros, value);
                    zeros = 0;
                }
                if zeros > 0 {
                    // Nothing more is in the block.
                    let (code, count) = others[table][0];
                    bits.put(code, count);
                }
            }
        }
    }
    // The last byte is filled up.
    bits.put(0x7f, 7);
    let mut file = bits.bytes;
    file.extend([0xff, 0xd9]);
    file
}
