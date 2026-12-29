// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! All figures with their drones on one picture, to look at.

use std::io::Write as _;

use super::all;
use crate::rules::{Kind, Place};

type Rgb = [u8; 3];

/// The pixels of a figure's picture, of 480 by 440 units, and how many stand
/// in a row.
const WIDE: usize = 300;
const HIGH: usize = 275;
const ACROSS: usize = 5;

struct Picture {
    width: usize,
    pixels: Vec<Rgb>,
}

impl Picture {
    fn new(width: usize, height: usize) -> Picture {
        Picture { width, pixels: vec![[60, 60, 90]; width * height] }
    }

    /// Paints `color` on the pixels of figure `number` for which `is_in`
    /// answers so, by their place in the field in units.
    fn paint(&mut self, number: usize, color: Rgb, is_in: impl Fn(f64, f64) -> bool) {
        let (left, top) = (number % ACROSS * (WIDE + 4), number / ACROSS * (HIGH + 4));
        let unit = 480.0 / WIDE as f64;
        for v in 0..HIGH {
            for u in 0..WIDE {
                if is_in(u as f64 * unit, v as f64 * unit) {
                    self.pixels[(top + v) * self.width + left + u] = color;
                }
            }
        }
    }

    /// A PNG whose pixels are stored as they are, which needs no packer.
    fn png(&self) -> Vec<u8> {
        let mut raw = Vec::new();
        for row in self.pixels.chunks(self.width) {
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
        let mut header = Vec::new();
        header.extend((self.width as u32).to_be_bytes());
        header.extend(((self.pixels.len() / self.width) as u32).to_be_bytes());
        header.extend([8, 2, 0, 0, 0]);
        let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, part) in [(b"IHDR", header), (b"IDAT", packed), (b"IEND", Vec::new())] {
            file.extend((part.len() as u32).to_be_bytes());
            let body: Vec<u8> = kind.iter().copied().chain(part).collect();
            file.extend(&body);
            file.extend(crc(&body).to_be_bytes());
        }
        file
    }
}

fn crc(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

fn units(place: Place) -> (f64, f64) {
    let unit = f64::from(Place::UNIT);
    (f64::from(place.x) / unit, f64::from(place.y) / unit)
}

/// Whether a place so far from a drone's middle is in its shape.
fn is_in_drone(kind: Kind, x: f64, y: f64) -> bool {
    let (across, down) = (x.abs(), y);
    match kind {
        Kind::Dart => down < 14.0 - across * 1.6 && down > -13.0 + across * 0.3,
        Kind::Kite => across / 12.0 + down.abs() / 15.0 < 1.0,
        Kind::Seed => (across / 11.0).powi(2) + (down / 15.0).powi(2) < 1.0,
        Kind::Prism => down.abs() < 13.0 && across + down.abs() * 0.577 < 15.0,
    }
}

#[test]
#[ignore = "writes the sheet to look at"]
fn sheet() {
    let rows = all().len().div_ceil(ACROSS);
    let mut picture = Picture::new(ACROSS * (WIDE + 4), rows * (HIGH + 4));
    for (number, stage) in all().into_iter().enumerate() {
        picture.paint(number, [15, 10, 40], |_, _| true);
        for &(a, b) in &stage.lines {
            let [(ax, ay), (bx, by)] = [a, b].map(|star| units(stage.stars[usize::from(star)]));
            let (dx, dy) = (bx - ax, by - ay);
            let long = dx.hypot(dy);
            picture.paint(number, [150, 170, 220], |x, y| {
                let along = ((x - ax) * dx + (y - ay) * dy) / long;
                let aside = ((x - ax) * dy - (y - ay) * dx) / long;
                (0.0..=long).contains(&along) && aside.abs() < 1.6
            });
        }
        for &star in &stage.stars {
            let (sx, sy) = units(star);
            picture.paint(number, [255, 240, 200], |x, y| (x - sx).hypot(y - sy) < 6.0);
        }
        for seat in &stage.seats {
            let (sx, sy) = units(seat.place);
            let color = match seat.kind {
                Kind::Dart => [240, 90, 70],
                Kind::Kite => [240, 180, 60],
                Kind::Seed => [60, 190, 140],
                Kind::Prism => [160, 110, 240],
            };
            picture.paint(number, color, |x, y| is_in_drone(seat.kind, x - sx, y - sy));
        }
    }
    let folder = std::env::var("CARGO_TARGET_DIR").unwrap_or_else(|_| "target".to_owned());
    let path = format!("{folder}/stages.png");
    let mut file = std::fs::File::create(&path).expect("a file");
    file.write_all(&picture.png()).expect("written");
    println!("{path}");
}
