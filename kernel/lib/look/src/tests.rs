// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::color::{self, GLOW, NAVY, blend, mix};
use super::*;

/// What a browser makes of `over` at `alpha` on `under`, in floating point.
fn blend_by_hand(under: u8, over: u8, alpha: u8) -> u8 {
    let alpha = f64::from(alpha) / 255.0;
    (f64::from(over) * alpha + f64::from(under) * (1.0 - alpha)).round() as u8
}

#[test]
fn blending_rounds_as_floating_point_does_for_every_input() {
    for alpha in 0..=255u8 {
        for under in 0..=255u8 {
            for over in (0..=255u8).step_by(5) {
                let got = blend([under; 3], [over; 3], alpha)[0];
                assert_eq!(got, blend_by_hand(under, over, alpha), "{under} {over} {alpha}");
            }
        }
    }
}

#[test]
fn mixing_goes_from_one_color_to_the_other() {
    assert_eq!(mix(color::RING_FROM, color::RING_TO, 0), color::RING_FROM);
    assert_eq!(mix(color::RING_FROM, color::RING_TO, 1000), color::RING_TO);
    assert_eq!(mix(color::RING_FROM, color::RING_TO, 5000), color::RING_TO);
    assert_eq!(mix([0, 255, 10], [255, 0, 10], 500), [128, 128, 10]);
}

#[test]
fn the_chosen_entrys_fill_is_the_designs() {
    // rgba(70,140,230,.35) on #050B16, as a browser shows it.
    assert_eq!(
        blend(NAVY, color::CHOSEN_FILL, color::CHOSEN_FILL_ALPHA),
        [28, 56, 95],
        "35% of 255 is 89"
    );
}

#[test]
fn the_scale_follows_the_screens_width() {
    assert_eq!(Scale::for_width(1366), Scale::ONE);
    assert_eq!(Scale::for_width(2559), Scale::ONE);
    assert_eq!(Scale::for_width(2560), Scale::ONE_AND_A_HALF);
    assert_eq!(Scale::for_width(3840), Scale::TWO);
    assert_eq!(Scale::ONE.px(44), 44);
    assert_eq!(Scale::ONE_AND_A_HALF.px(44), 66);
    assert_eq!(Scale::ONE_AND_A_HALF.px(33), 50, "halves up");
    assert_eq!(Scale::TWO.px(64), 128);
}

/// A mask's alphas that need every kind of run: long clear and solid
/// stretches, single pixels of each, and a long stretch of edges.
fn every_kind_of_run(width: usize, height: usize) -> Vec<u8> {
    (0..width * height)
        .map(|i| match (i % width, i / width) {
            (x, _) if x < 70 => 0,
            (x, _) if x < 140 => 255,
            (x, y) if x < 300 => ((x * 7 + y * 13) % 254 + 1) as u8,
            (x, _) if x % 2 == 0 => 0,
            _ => 255,
        })
        .collect()
}

#[test]
fn a_mask_reads_back_what_it_was_made_from() {
    for (width, height) in [(1, 1), (3, 2), (64, 1), (65, 3), (400, 4)] {
        let alphas = every_kind_of_run(width, height);
        let bytes = encode(width, height, &alphas);
        let mask = Mask::parse(&bytes).unwrap();
        assert_eq!((mask.width(), mask.height()), (width, height));
        assert_eq!(mask.encoded_len(), bytes.len());
        assert_eq!(mask.alphas(), alphas, "{width}x{height}");
    }
}

#[test]
fn a_mask_codes_clear_and_solid_stretches_as_runs() {
    let alphas = [[0u8; 100], [255; 100]].concat();
    let bytes = encode(200, 1, &alphas);
    // 64 + 36 clear, 64 + 36 solid: four bytes after the header.
    assert_eq!(&bytes[8..], &[0x3f, 0x23, 0x7f, 0x63]);
}

#[test]
fn a_mask_is_drawn_left_to_right_without_its_clear_pixels() {
    let alphas = [0, 10, 255, 255, 0, 0, 7, 255];
    let bytes = encode(4, 2, &alphas);
    let mask = Mask::parse(&bytes).unwrap();
    let mut row = Vec::new();
    mask.row(1, |x, alpha| row.push((x, alpha)));
    assert_eq!(row, [(2, 7), (3, 255)]);
    let mut beyond = 0;
    mask.row(2, |_, _| beyond += 1);
    assert_eq!(beyond, 0);
}

#[test]
fn a_damaged_mask_is_refused() {
    let bytes = encode(4, 2, &[0, 10, 255, 255, 0, 0, 7, 255]);
    assert_eq!(Mask::parse(&bytes[..5]), Err(MaskError::Short));
    assert_eq!(Mask::parse(&bytes[..bytes.len() - 1]), Err(MaskError::Short));
    // A run that crosses the end of the first row.
    let mut crossing = bytes.clone();
    crossing[8] = 0x04;
    assert!(Mask::parse(&crossing).is_err());
    // Runs left over after the last row.
    let mut over = bytes.clone();
    over.push(0x00);
    over[4] += 1;
    assert_eq!(Mask::parse(&over), Err(MaskError::Rows));
    // Literal alphas that run past the end.
    let short = [1, 0, 1, 0, 1, 0, 0, 0, 0x85];
    assert_eq!(Mask::parse(&short), Err(MaskError::Short));
}

#[test]
fn the_mark_is_there_at_every_size_the_screens_draw() {
    for height in [44, 66, 88, 64, 96, 128] {
        let mark = mark(height).unwrap_or_else(|| panic!("no mark {height} high"));
        assert_eq!(mark.height(), height);
        // The drawing is 144 by 192: three quarters as wide as high.
        assert_eq!(mark.width(), (height * 3).div_ceil(4), "{height}");
        let solid = mark.alphas().iter().filter(|&&alpha| alpha == 255).count();
        assert!(solid > height * height / 4, "a mark {height} high is mostly empty");
    }
    assert!(mark(45).is_none());
}

#[test]
fn the_glow_is_brightest_near_the_center_and_navy_at_the_edges() {
    let glow = Glow::new(1920, 1080);
    for (x, y) in [(0, 0), (1919, 0), (0, 1079), (1919, 1079), (0, 486), (960, 1079)] {
        assert_eq!(glow.pixel(x, y), NAVY, "{x}, {y}");
    }
    // 45% of the way down, half way across: the glow's own color, give or
    // take the dither.
    let center = glow.pixel(960, 486);
    for channel in 0..3 {
        assert!(center[channel].abs_diff(GLOW[channel]) <= 1, "{center:?}");
    }
    // Darker outward, averaged over the dither's 4x4.
    let mut last = u32::MAX;
    for step in 0..12 {
        let x = 960 + step * 50;
        let sum: u32 = (0..4)
            .flat_map(|dy| (0..4).map(move |dx| (dx, dy)))
            .map(|(dx, dy)| u32::from(glow.pixel(x + dx, 486 + dy)[2]))
            .sum();
        assert!(sum <= last, "blue at {x} is {sum}, more than {last} nearer the center");
        last = sum;
    }
}

#[test]
fn the_glow_of_any_screen_size_stays_in_range() {
    for (width, height) in [(0, 0), (1, 1), (640, 480), (7680, 4320), (65535, 2)] {
        let glow = Glow::new(width, height);
        for y in [0, height / 2, height.saturating_sub(1)] {
            for x in [0, width / 2, width.saturating_sub(1)] {
                let pixel = glow.pixel(x, y);
                for channel in 0..3 {
                    assert!((NAVY[channel]..=GLOW[channel] + 1).contains(&pixel[channel]));
                }
            }
        }
    }
}

/// The ring's pixel at `x`, `y` of a 40 pixel box on navy.
fn ring_pixel(per_mille: u32, x: usize, y: usize) -> Rgb {
    Ring::new(40).at(per_mille).shade(x, y, NAVY)
}

/// Whether a pixel of the ring is blue enough to be its arc, not its track.
fn on_the_arc(pixel: Rgb) -> bool {
    pixel[2] > 150
}

#[test]
fn the_rings_arc_fills_clockwise_from_the_top() {
    // On the band: the top, the right, the bottom and the left, at the
    // band's middle, 13.75 pixels from the center at 20, 20.
    let (top, right, bottom, left) = ((19, 6), (33, 19), (20, 33), (6, 20));
    assert!(!on_the_arc(ring_pixel(0, top.0, top.1)));
    assert!(ring_pixel(0, top.0, top.1) != NAVY, "the track shows with nothing filled");
    for point in [top, right, bottom, left] {
        assert!(on_the_arc(ring_pixel(1000, point.0, point.1)), "{point:?}");
    }
    let quarter = [
        on_the_arc(ring_pixel(300, right.0, right.1)),
        on_the_arc(ring_pixel(300, bottom.0, bottom.1)),
    ];
    assert_eq!(quarter, [true, false]);
    let three_quarters = [
        on_the_arc(ring_pixel(800, bottom.0, bottom.1)),
        on_the_arc(ring_pixel(800, left.0, left.1)),
        on_the_arc(ring_pixel(700, left.0, left.1)),
    ];
    assert_eq!(three_quarters, [true, true, false]);
    // Inside the ring and outside it nothing is drawn.
    assert_eq!(ring_pixel(1000, 20, 20), NAVY);
    assert_eq!(ring_pixel(1000, 0, 0), NAVY);
}

#[test]
fn the_rings_arc_has_round_ends() {
    // Just short of the top, to its left: only the arc's starting end
    // reaches there, for any part filled.
    let before_the_top = (18, 6);
    assert!(!on_the_arc(ring_pixel(0, before_the_top.0, before_the_top.1)));
    assert!(on_the_arc(ring_pixel(100, before_the_top.0, before_the_top.1)));
}

#[test]
fn the_startup_screen_centers_the_mark_above_the_ring() {
    let screen = Startup::new(1920, 1080);
    // 64 + 22 + 40 = 126 high, centered: from 477; the ring from 563.
    assert_eq!(screen.ring_rect(), (940, 563, 40, 40));
    let mut row = Vec::new();
    screen.row(500, 0..1920, 0, |x, pixel| row.push((x, pixel)));
    assert_eq!(row.len(), 1920);
    assert!(row.iter().enumerate().all(|(i, &(x, _))| i == x));
    assert!(row[960].1 == color::WHITE || row[960].1[0] > 200, "the mark at the middle");
    assert_eq!(row[100].1, Glow::new(1920, 1080).pixel(100, 500));
    let mut part = Vec::new();
    screen.row(580, 930..990, 500, |x, pixel| part.push((x, pixel)));
    assert_eq!(part.first().map(|p| p.0), Some(930));
    assert_eq!(part.len(), 60);
    let mut beyond = 0;
    screen.row(10, 1900..2000, 0, |_, _| beyond += 1);
    assert_eq!(beyond, 20, "only the screen's columns");
}

#[test]
fn the_startup_screen_scales_on_wide_screens() {
    let screen = Startup::new(3840, 2160);
    let (_, _, width, height) = screen.ring_rect();
    assert_eq!((width, height), (80, 80));
}
