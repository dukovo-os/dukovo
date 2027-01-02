// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the picture that a client gets: how large it is, what its card
//! says, and which call the person is at.

use window_frame::theme::{Scheme, Size};

use super::*;
use crate::cards::golden::{are_as_their_pictures_in, dress, dress_of};
use crate::settings::Looks;

/// A picture of a screen of `size`, darker to the right and down.
fn screen(size: (u32, u32)) -> Pixels {
    let shade = |at: u32, of: u32| (255 - at * 200 / of) as u8;
    let pixel = |x, y| [shade(y, size.1), 120, shade(x, size.0), 255];
    let bytes = (0..size.1).flat_map(|y| (0..size.0).flat_map(move |x| pixel(x, y))).collect();
    Pixels { size, bytes }
}

fn at(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

#[test]
fn a_large_picture_is_made_smaller_and_keeps_its_shape() {
    assert_eq!(within((640, 400), SIDE_MOST), (640, 400));
    assert_eq!(within((3840, 2160), SIDE_MOST), (2000, 1125));
    assert_eq!(within((10, 6000), SIDE_MOST), (3, 2000));
    assert_eq!(within((1, 60_000), SIDE_MOST), (1, 2000), "no side is nothing");
    let made = Made::of(screen((3000, 30)), 0).unwrap();
    assert_eq!((made.size, made.shows.size), ((2000, 20), (1600, 16)));
}

#[test]
fn a_picture_that_does_not_compress_still_fits_an_answer() {
    // Numbers that look like chance, which a PNG makes no smaller.
    let mut last = 1u32;
    let mut noise = || {
        last ^= last << 13;
        last ^= last >> 17;
        last ^= last << 5;
        last.to_le_bytes()
    };
    let mut pixels = Pixels { size: (2000, 2000), bytes: Vec::new() };
    pixels.bytes = (0..2000 * 2000)
        .flat_map(|_| {
            let [blue, green, red, _] = noise();
            [blue, green, red, 255]
        })
        .collect();
    let made = Made::of(pixels, 0).unwrap();
    assert!(made.png.len() <= PICTURE_MOST, "{}", made.png.len());
    assert_eq!(made.size, (1000, 1000));
}

#[test]
fn a_yes_of_long_ago_leads_to_no_marking() {
    let mut pictures = Pictures::default();
    assert!(pictures.want(7, (1, "Assistant"), at(10)));
    assert!(pictures.want(8, (2, "Terminal's client"), at(50)));
    assert_eq!(pictures.next_to_mark(at(70)), Some("Assistant"));
    assert_eq!(pictures.next_to_mark(at(71)), Some("Terminal's client"));
    let over = [Over { serial: 7, outcome: Acted::Declined, card: None }];
    assert_eq!(pictures.take_over(), over);
}

#[test]
fn a_client_that_is_gone_takes_its_calls_along_and_no_others() {
    let mut pictures = Pictures::default();
    for (serial, client) in [(7, 1), (8, 2), (9, 1)] {
        assert!(pictures.want(serial, (client, "Assistant"), at(1)));
    }
    pictures.forget(1);
    let over: Vec<u32> = pictures.take_over().iter().map(|over| over.serial).collect();
    assert_eq!(over, [7, 9]);
    assert!(pictures.next_to_mark(at(1)).is_some());
}

#[test]
fn what_is_marked_when_no_call_is_at_that_is_kept_by_nobody() {
    let mut pictures = Pictures::default();
    pictures.marked(screen((4, 4)), 0);
    assert!(pictures.want(7, (1, "Assistant"), at(1)));
    pictures.marked(screen((4, 4)), 0);
    assert!(pictures.waited_on().is_none());
    assert_eq!(pictures.next_to_mark(at(1)), Some("Assistant"));
}

#[test]
fn the_card_with_the_picture_is_as_its_picture_in_every_scheme() {
    let wide = Made::of(screen((1280, 800)), 2).unwrap().sheet("Terminal's client");
    let small = Made::of(screen((300, 90)), 0).unwrap().sheet("Assistant");
    let looks = [
        ("", dress(Scheme::Dark)),
        ("-light", dress(Scheme::Light)),
        ("-contrast", dress(Scheme::HighContrast)),
        ("-largest", dress_of(&Looks { size: Size::Largest, ..Looks::default() })),
    ];
    for (name, dress) in looks {
        let named = format!("send-picture{name}");
        are_as_their_pictures_in(&dress, &[(&*named, wide.clone())]);
    }
    are_as_their_pictures_in(&dress(Scheme::Dark), &[("send-picture-small", small)]);
}
