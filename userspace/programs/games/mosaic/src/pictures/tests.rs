// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Every picture read, held to the brightness that leaves numbers readable,
//! and written into sheets to look at.

use std::io::Write as _;

use dukui::Random;

use super::{COUNT, DARK, LIGHT, Picture, PictureError, Rgb, picture, read, render};
use crate::rules::{Cell, Game, Grid, Kind, Size};

fn all() -> Vec<Picture> {
    (0..COUNT).map(|number| picture(number).expect("a picture")).collect()
}

const LARGE: Grid = Grid { columns: 30, rows: 16 };

/// The relative luminance of WCAG 2.
fn luminance(color: Rgb) -> f64 {
    let linear = color.map(|part| {
        let part = f64::from(part) / 255.0;
        if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
}

fn contrast(one: Rgb, other: Rgb) -> f64 {
    let (a, b) = (luminance(one), luminance(other));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn every_number_is_seven_to_one_on_every_picture_in_light_and_dark() {
    for picture in all() {
        let tiles = render(&picture, 5, LARGE);
        for (scheme, shade) in [("dark", DARK), ("light", LIGHT)] {
            let least = tiles
                .iter()
                .flat_map(|&tile| {
                    let under = shade.under(tile);
                    shade.numbers.map(|number| contrast(number, under))
                })
                .fold(f64::MAX, f64::min);
            assert!(least >= 7.0, "{} in {scheme}: {least:.2}", picture.name);
        }
    }
}

#[test]
fn every_picture_is_of_many_colors_on_every_board() {
    for grid in [Grid { columns: 9, rows: 9 }, LARGE, Grid { columns: 5, rows: 24 }] {
        for picture in all() {
            let mut colors = render(&picture, 1, grid);
            assert_eq!(colors.len(), grid.len() * 9);
            colors.sort_unstable();
            colors.dedup_by(|a, b| a.iter().zip(b.iter()).all(|(a, b)| a.abs_diff(*b) < 24));
            assert!(colors.len() >= 8, "{}: {}", picture.name, colors.len());
        }
    }
}

#[test]
fn no_two_pictures_have_a_name() {
    let mut names: Vec<String> = all().into_iter().map(|picture| picture.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), usize::from(COUNT));
}

#[test]
fn the_pixels_under_a_board_do_not_depend_on_its_mines() {
    let mut laid = Vec::new();
    let mut first = None;
    for number in 0..1000 {
        let mut game = Game::new(Size::Small, Kind::Any, number, 0);
        let cell = Cell { x: (number % 9) as u8, y: 0 };
        game.open(cell);
        let seen = game.seen();
        // The same picture and cut, whatever the mines.
        let (picture_number, cut) = *first.get_or_insert((seen.picture, seen.cut));
        laid.push(seen.tiles);
        let pixels = render(&picture(picture_number).expect("a picture"), cut, seen.size.grid());
        assert_eq!(pixels, render(&all()[usize::from(picture_number)], cut, seen.size.grid()));
    }
    laid.sort_by_key(|tiles| format!("{tiles:?}"));
    laid.dedup();
    assert!(laid.len() > 900, "the boards differ");
}

#[test]
fn the_picture_and_its_cut_follow_from_the_number_before_the_mines() {
    for number in 0..50 {
        let mut one = Game::new(Size::Large, Kind::Any, number, 0);
        let mut other = Game::new(Size::Small, Kind::NoGuess, number, 0);
        let before = (one.seen().picture, one.seen().cut);
        one.open(Cell { x: 3, y: 3 });
        other.open(Cell { x: 8, y: 8 });
        assert_eq!(before, (one.seen().picture, one.seen().cut));
        assert_eq!(before, (other.seen().picture, other.seen().cut));
    }
}

#[test]
fn a_cut_changes_shades_and_nothing_else() {
    let picture = picture(0).expect("a picture");
    let (one, other) = (render(&picture, 1, LARGE), render(&picture, 2, LARGE));
    assert_ne!(one, other);
    for (a, b) in one.iter().zip(&other) {
        assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 14));
    }
}

#[test]
fn a_wrong_file_is_named_with_its_line_and_column() {
    for (text, line, column) in [
        ("", 1, 1),
        ("name: A", 2, 1),
        ("name: A\nblob #000000 1 2", 2, 1),
        ("name: A\ndisc #00000 1 2 3", 2, 6),
        ("name: A\ndisc #000000 1 2", 2, 17),
        ("name: A\ndisc #000000 1 2 3 4", 2, 20),
        ("name: A\n\n# x\ndisc #000000 1 two 3", 4, 16),
        ("name: A\npoly #000000 1 2 3 4", 2, 21),
        ("name: A\nsky 9 #000000 9 #000000", 2, 15),
        ("name: A\ndisc #é00000 1 2 3", 2, 6),
    ] {
        let PictureError { line: at, column: along, .. } = read(text).expect_err(text);
        assert_eq!((at, along), (line, column), "{text:?}");
    }
    assert!(picture(COUNT).is_err());
}

#[test]
fn no_file_however_cut_off_or_changed_makes_the_reader_fail_loudly() {
    let mut random = Random::from_seed(4);
    let text = super::FILES[0];
    for _ in 0..3000 {
        let mut bytes = text.as_bytes().to_vec();
        for _ in 0..1 + random.below(6) {
            let at = random.below(bytes.len() as u32) as usize;
            match random.below(3) {
                0 => bytes[at] = random.below(128) as u8,
                1 => bytes.insert(at, b' '),
                _ => bytes.truncate(at.max(1)),
            }
        }
        if let Ok(text) = std::str::from_utf8(&bytes)
            && let Ok(picture) = read(text)
        {
            let _ = render(&picture, 0, Grid { columns: 5, rows: 5 });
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

/// A PNG whose pixels are stored as they are, which needs no packer.
fn png(width: usize, pixels: &[Rgb]) -> Vec<u8> {
    let mut raw = Vec::new();
    for row in pixels.chunks(width) {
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
    header.extend((width as u32).to_be_bytes());
    header.extend(((pixels.len() / width) as u32).to_be_bytes());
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

/// All pictures in four columns, each small tile `scale` pixels wide with a
/// gap of one, as `color` paints it.
fn sheet(grid: Grid, scale: usize, color: impl Fn(Rgb) -> Rgb) -> (usize, Vec<Rgb>) {
    let (across, down) = (usize::from(grid.columns) * 3, usize::from(grid.rows) * 3);
    let (wide, high) = (across * scale + 12, down * scale + 12);
    let width = wide * 4;
    let mut pixels = vec![[32, 32, 32]; width * high * usize::from(COUNT).div_ceil(4)];
    for (number, picture) in all().iter().enumerate() {
        let (left, top) = (number % 4 * wide + 6, number / 4 * high + 6);
        for (at, tile) in render(picture, 7, grid).into_iter().enumerate() {
            let tile = color(tile);
            let (column, row) = (at % across, at / across);
            for v in 0..scale - 1 {
                for u in 0..scale - 1 {
                    pixels[(top + row * scale + v) * width + left + column * scale + u] = tile;
                }
            }
        }
    }
    (width, pixels)
}

#[test]
#[ignore = "writes the sheets to look at"]
fn sheets() {
    let folder = std::env::var("CARGO_TARGET_DIR").unwrap_or_else(|_| "target".to_owned());
    let square = Grid { columns: 9, rows: 9 };
    let sheets = [
        ("large", sheet(LARGE, 4, |tile| tile)),
        ("small", sheet(square, 8, |tile| tile)),
        ("dark", sheet(LARGE, 4, |tile| DARK.under(tile))),
        ("light", sheet(LARGE, 4, |tile| LIGHT.under(tile))),
    ];
    for (name, (width, pixels)) in sheets {
        let path = format!("{folder}/pictures-{name}.png");
        let mut file = std::fs::File::create(&path).expect("a file");
        file.write_all(&png(width, &pixels)).expect("written");
        println!("{path}");
    }
}
