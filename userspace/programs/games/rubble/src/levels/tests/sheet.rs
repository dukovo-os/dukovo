// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! All levels on one sheet, a place to a row, to look at:
//! `cargo test --release sheet -- --ignored --nocapture` says where it is.

use std::io::Write as _;

use super::all;
use crate::rules::field::{BRICK_HEIGHT, BRICK_WIDTH, WIDTH, corner};
use crate::walls::{Material, Place, ROWS};

type Rgb = [u8; 3];

/// Pixels to a unit of the field, as one in so many.
const SMALLER: i32 = 2;
/// The pixels of a wall with the room around it.
const ACROSS: i32 = WIDTH / SMALLER + 8;
const DOWN: i32 = (2 * 30 + ROWS as i32 * BRICK_HEIGHT) / SMALLER + 8;

/// The light, the middle and the dark of a material, as in the drawings.
fn colors(material: Material) -> [Rgb; 3] {
    match material {
        Material::Clay => [[0xff, 0xb0, 0x8c], [0xe8, 0x74, 0x4a], [0x8e, 0x35, 0x17]],
        Material::Sandstone => [[0xff, 0xe0, 0xa0], [0xe3, 0xa8, 0x44], [0x8a, 0x5a, 0x14]],
        Material::Stone => [[0xc3, 0xd3, 0xe8], [0x7f, 0x98, 0xb8], [0x3b, 0x4f, 0x6b]],
        Material::MossyStone => [[0xbf, 0xeb, 0xa9], [0x62, 0xae, 0x62], [0x23, 0x5b, 0x33]],
        Material::Iron => [[0x87, 0x93, 0xa3], [0x45, 0x4f, 0x5d], [0x16, 0x1c, 0x25]],
        Material::Glass => [[0xdd, 0xf6, 0xff], [0x2b, 0x62, 0x7c], [0xc4, 0xe6, 0xf4]],
    }
}

fn ground(place: Place) -> Rgb {
    match place {
        Place::Quarry => [0x1e, 0x20, 0x3c],
        Place::OldTown => [0x14, 0x26, 0x42],
        Place::Glassworks => [0x0d, 0x2a, 0x32],
        Place::Summit => [0x14, 0x16, 0x42],
    }
}

/// A picture that is painted by rectangles.
struct Sheet {
    width: i32,
    pixels: Vec<Rgb>,
}

impl Sheet {
    fn rect(&mut self, (x, y): (i32, i32), (width, height): (i32, i32), color: Rgb) {
        for row in y..y + height {
            let at = (row * self.width + x) as usize;
            self.pixels[at..at + width as usize].fill(color);
        }
    }

    /// A brick: a dark edge, the material, and a light line on it, or the
    /// lines across a pane.
    fn brick(&mut self, (x, y): (i32, i32), material: Material) {
        let (width, height) = (BRICK_WIDTH / SMALLER, BRICK_HEIGHT / SMALLER);
        let [light, middle, dark] = colors(material);
        self.rect((x, y), (width, height), dark);
        self.rect((x + 1, y + 1), (width - 2, height - 2), middle);
        match material {
            Material::Iron => {
                for (right, lower) in
                    [(3, 2), (width - 5, 2), (3, height - 4), (width - 5, height - 4)]
                {
                    self.rect((x + right, y + lower), (2, 2), light);
                }
            }
            Material::Glass => {
                for step in 0..height - 2 {
                    self.rect((x + 10 - step / 2, y + 1 + step), (3, 1), light);
                }
            }
            _ => self.rect((x + 1, y + 1), (width - 2, 2), light),
        }
    }
}

fn crc(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

/// The sheet as a PNG whose pixels are stored as they are, which needs no
/// packer.
fn png(sheet: &Sheet) -> Vec<u8> {
    let mut raw = Vec::new();
    for row in sheet.pixels.chunks(sheet.width as usize) {
        raw.push(0);
        raw.extend(row.iter().flatten());
    }
    let mut packed = vec![0x78, 0x01];
    let blocks = raw.chunks(0xffff).count();
    for (number, block) in raw.chunks(0xffff).enumerate() {
        packed.push(u8::from(number + 1 == blocks));
        let len = block.len() as u16;
        packed.extend(len.to_le_bytes());
        packed.extend((!len).to_le_bytes());
        packed.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    packed.extend(((b << 16) | a).to_be_bytes());
    let mut header = (sheet.width as u32).to_be_bytes().to_vec();
    header.extend((sheet.pixels.len() as u32 / sheet.width as u32).to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(b"IHDR", header), (b"IDAT", packed), (b"IEND", Vec::new())] {
        file.extend((data.len() as u32).to_be_bytes());
        let body: Vec<u8> = kind.iter().copied().chain(data).collect();
        file.extend(&body);
        file.extend(crc(&body).to_be_bytes());
    }
    file
}

#[test]
#[ignore = "writes the sheet to look at"]
fn sheet() {
    let width = ACROSS * 6;
    let mut sheet = Sheet { width, pixels: vec![[8, 8, 12]; (width * DOWN * 4) as usize] };
    for (number, wall) in all() {
        let number = i32::from(number) - 1;
        let (left, top) = (number % 6 * ACROSS + 4, number / 6 * DOWN + 4);
        sheet.rect((left, top), (ACROSS - 8, DOWN - 8), ground(wall.place()));
        for (cell, material) in wall.bricks() {
            let (x, y) = corner(cell);
            sheet.brick((left + x / SMALLER, top + y / SMALLER), material);
        }
    }
    let folder = std::env::var("CARGO_TARGET_DIR").unwrap_or_else(|_| "target".to_owned());
    let path = format!("{folder}/levels.png");
    let mut file = std::fs::File::create(&path).expect("a file");
    file.write_all(&png(&sheet)).expect("written");
    println!("{path}");
}
