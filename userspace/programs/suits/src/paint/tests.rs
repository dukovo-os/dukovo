// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the drawing: the table at three sizes and in three schemes,
//! high contrast in whole colors, and the rectangles that tell what
//! changed.

use std::time::Duration;

use game_kit::keys::Key;
use game_kit::random::Random;
use window_frame::letters::Fixed;

use super::*;
use crate::play::MenuRow;
use crate::records::Records;
use crate::session::Kind;

fn game(kind: Kind) -> Play {
    let mut records = Records::default();
    records.last.winnable = false;
    records.last.game = kind;
    let mut play = Play::new(records, None, Random::seeded(3), Some(11), (960.0, 680.0));
    play.activate(MenuRow::NewDeal);
    play
}

fn paint(
    painter: &mut Painter,
    play: &Play,
    size: (i32, i32),
    scheme: Scheme,
    bytes: &mut Vec<u8>,
) -> Vec<Rect> {
    let rect = Rect::new(0, 0, size.0, size.1);
    bytes.resize(Canvas::bytes_of(&rect), 0);
    let mut canvas = Canvas::over(rect, bytes);
    painter.paint(play, &mut canvas, &Fixed::new(), scheme, 1.0, Duration::ZERO)
}

fn covered(rects: &[Rect], x: i32, y: i32) -> bool {
    rects.iter().any(|rect| x >= rect.x && x < rect.right() && y >= rect.y && y < rect.bottom())
}

#[test]
fn the_table_is_drawn_at_three_sizes_and_in_three_schemes() {
    for (kind, size, scheme) in [
        (Kind::Klondike, (800, 560), Scheme::Dark),
        (Kind::Klondike, (960, 680), Scheme::Light),
        (Kind::Klondike, (1400, 900), Scheme::Dark),
        (Kind::Klondike, (960, 680), Scheme::HighContrast),
        (Kind::TriPeaks, (800, 560), Scheme::Dark),
        (Kind::TriPeaks, (960, 680), Scheme::Light),
        (Kind::TriPeaks, (1400, 900), Scheme::HighContrast),
        (Kind::Pyramid, (800, 560), Scheme::HighContrast),
        (Kind::Pyramid, (960, 680), Scheme::Dark),
        (Kind::Pyramid, (1400, 900), Scheme::Light),
    ] {
        let play = game(kind);
        let mut bytes = Vec::new();
        let rects = paint(&mut Painter::new(), &play, size, scheme, &mut bytes);
        assert_eq!(rects, [Rect::new(0, 0, size.0, size.1)], "the first picture is all new");
        let first = &bytes[..4];
        let busy = bytes.as_chunks::<4>().0.iter().any(|pixel| pixel != first);
        assert!(busy, "{size:?} {scheme:?} is more than a single color");
        assert!(
            bytes.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255),
            "every pixel is opaque"
        );
    }
}

#[test]
fn every_game_and_the_menu_are_drawn() {
    for kind in Kind::ALL {
        let play = game(kind);
        let mut bytes = Vec::new();
        paint(&mut Painter::new(), &play, (960, 680), Scheme::Dark, &mut bytes);
    }
    let menu = Play::new(Records::default(), None, Random::seeded(1), None, (960.0, 680.0));
    let mut bytes = Vec::new();
    paint(&mut Painter::new(), &menu, (960, 680), Scheme::Dark, &mut bytes);
    assert!(bytes.as_chunks::<4>().0.iter().any(|pixel| pixel != &bytes[..4]));
}

#[test]
fn high_contrast_uses_whole_colors_only() {
    for kind in [Kind::Klondike, Kind::TriPeaks, Kind::Pyramid] {
        let play = game(kind);
        let mut bytes = Vec::new();
        paint(&mut Painter::new(), &play, (960, 680), Scheme::HighContrast, &mut bytes);
        for pixel in bytes.as_chunks::<4>().0 {
            let colour = u32::from(pixel[2]) << 16 | u32::from(pixel[1]) << 8 | u32::from(pixel[0]);
            assert!(WHOLE.contains(&colour), "{colour:06x} is not a whole color");
        }
    }
}

#[test]
fn the_rectangles_returned_cover_every_change() {
    let mut play = game(Kind::Klondike);
    let size = (960, 680);
    let mut painter = Painter::new();
    let mut bytes = Vec::new();
    paint(&mut painter, &play, size, Scheme::Dark, &mut bytes);
    let before = bytes.clone();
    let none = paint(&mut painter, &play, size, Scheme::Dark, &mut bytes);
    assert!(none.is_empty(), "a picture that did not change tells nothing");
    play.key_down(Key::RIGHT);
    play.key_up(Key::RIGHT);
    play.key_down(Key::SPACE);
    play.key_up(Key::SPACE);
    let rects = paint(&mut painter, &play, size, Scheme::Dark, &mut bytes);
    assert!(!rects.is_empty());
    let (w, h) = size;
    for y in 0..h {
        for x in 0..w {
            let at = (y * w + x) as usize * 4;
            if before[at..at + 4] != bytes[at..at + 4] {
                assert!(covered(&rects, x, y), "({x}, {y}) changed outside every rectangle");
            }
        }
    }
    let mut fresh = Vec::new();
    paint(&mut Painter::new(), &play, size, Scheme::Dark, &mut fresh);
    assert_eq!(bytes, fresh, "a picture mended in pieces is the whole picture");
}
