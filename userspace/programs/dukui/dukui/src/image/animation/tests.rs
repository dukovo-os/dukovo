// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::borrow::Cow;
use std::time::Instant;

use super::*;

/// A 1-by-1 GIF of three frames, shown 100, 200 and 300 ms, played
/// `repeat`.
fn three_frames(repeat: gif::Repeat) -> Frames {
    Frames::new(three_frame_file(repeat).into(), None).unwrap()
}

fn three_frame_file(repeat: gif::Repeat) -> Vec<u8> {
    let mut out = Vec::new();
    let palette = [255, 0, 0, 0, 255, 0, 0, 0, 255];
    let mut encoder = gif::Encoder::new(&mut out, 1, 1, &palette).unwrap();
    encoder.set_repeat(repeat).unwrap();
    for index in 0..3u8 {
        let frame = gif::Frame {
            width: 1,
            height: 1,
            delay: (u16::from(index) + 1) * 10,
            buffer: Cow::Owned(vec![index]),
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    out
}

/// Waits for the refill that is away to come back.
fn refilled(animation: &Animation) {
    let start = Instant::now();
    while animation.refilling() {
        assert!(start.elapsed() < Duration::from_secs(10), "the refill never came back");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Which frame the animation shows at `now` ms, known by its delay, and
/// in how long the next is due; once its refills have come back.
fn at(animation: &Animation, now: u64) -> (u128, Option<Duration>) {
    let now = Duration::from_millis(now);
    let start = Instant::now();
    loop {
        assert!(start.elapsed() < Duration::from_secs(10), "the frames never came");
        if !animation.refilling()
            && let (Some(frame), redraw) = animation.frame(now)
            && !animation.refilling()
        {
            let due = match redraw {
                Redraw::At(due) => Some(due.saturating_sub(now)),
                Redraw::Decoded | Redraw::Never => None,
            };
            return (frame.delay().as_millis() / 100 - 1, due);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn frames_follow_their_delays_and_loop() {
    let animation = Animation::new(three_frames(gif::Repeat::Infinite), false, true, None);
    assert_eq!(animation.state(), Play::Playing);
    assert_eq!(at(&animation, 0), (0, Some(Duration::from_millis(100))));
    assert_eq!(at(&animation, 150), (1, Some(Duration::from_millis(150))));
    assert_eq!(at(&animation, 350).0, 2);
    // The next play starts once its first frame is decoded.
    let start = Instant::now();
    while at(&animation, 650).0 != 0 {
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}

#[test]
fn reduced_motion_rests_on_the_first_frame_then_plays_once() {
    let animation = Animation::new(three_frames(gif::Repeat::Infinite), true, true, None);
    assert_eq!(animation.state(), Play::Stopped);
    assert_eq!(at(&animation, 0), (0, None));
    assert_eq!(at(&animation, 500), (0, None));
    animation.play();
    assert_eq!(at(&animation, 1000).0, 0);
    assert_eq!(at(&animation, 1100).0, 1);
    assert_eq!(at(&animation, 1300).0, 2);
    assert_eq!(at(&animation, 1600), (2, None));
    assert_eq!(animation.state(), Play::Stopped);
}

#[test]
fn a_paused_or_unseen_animation_holds_its_frame() {
    let animation = Animation::new(three_frames(gif::Repeat::Infinite), false, true, None);
    assert_eq!(at(&animation, 0).0, 0);
    animation.pause();
    assert_eq!(at(&animation, 500), (0, None));
    animation.play();
    animation.set_visible(false);
    assert_eq!(at(&animation, 600).0, 0);
    animation.set_visible(true);
    assert_eq!(at(&animation, 700), (1, Some(Duration::from_millis(200))));
}

#[test]
fn without_autoplay_it_waits_for_play() {
    let animation = Animation::new(three_frames(gif::Repeat::Finite(0)), false, false, None);
    assert_eq!(at(&animation, 0), (0, None));
    animation.play();
    assert_eq!(at(&animation, 0).0, 0);
    assert_eq!(at(&animation, 150).0, 1);
    animation.stop();
    assert_eq!((animation.state(), at(&animation, 900)), (Play::Stopped, (1, None)));
    assert_eq!(animation.failed(), None);
}

/// `file` with the image data of its frame `index` spoiled: codes the
/// decoder has no entry for yet, which only decoding finds.
fn spoiled(mut file: Vec<u8>, index: usize) -> Vec<u8> {
    let mut found = 0;
    let mut at = 13 + 3 * 4;
    while at < file.len() {
        match file[at] {
            // An extension: its label, then blocks until an empty one.
            0x21 => {
                at += 2;
                while file[at] != 0 {
                    at += usize::from(file[at]) + 1;
                }
                at += 1;
            }
            // An image: its descriptor, the code size, then blocks.
            0x2c => {
                at += 10 + 1;
                if found == index {
                    let length = usize::from(file[at]);
                    file[at + 1..at + 1 + length].fill(0xff);
                    return file;
                }
                found += 1;
                while file[at] != 0 {
                    at += usize::from(file[at]) + 1;
                }
                at += 1;
            }
            _ => break,
        }
    }
    panic!("no frame {index}");
}

#[test]
fn a_decoder_that_fails_stops_the_animation_on_the_last_frame_it_gave() {
    let file = spoiled(three_frame_file(gif::Repeat::Infinite), 2);
    let animation = Animation::new(Frames::new(file.into(), None).unwrap(), false, true, None);
    assert_eq!(at(&animation, 0).0, 0);
    assert_eq!(at(&animation, 150).0, 1);
    // The third frame does not decode: it rests on the second, asking
    // for no further draw, and its play button can start it again.
    refilled(&animation);
    let (frame, redraw) = animation.frame(Duration::from_millis(5000));
    assert_eq!(
        (frame.map(|frame| frame.delay()), redraw),
        (Some(Duration::from_millis(200)), Redraw::Never)
    );
    assert_eq!((animation.state(), animation.failed()), (Play::Stopped, Some(ImageError::Damaged)));
}

#[test]
fn a_decoder_that_fails_at_once_leaves_nothing_to_wait_for() {
    let file = spoiled(three_frame_file(gif::Repeat::Infinite), 0);
    let animation = Animation::new(Frames::new(file.into(), None).unwrap(), false, true, None);
    refilled(&animation);
    let (frame, redraw) = animation.frame(Duration::ZERO);
    assert!(frame.is_none());
    assert_eq!(redraw, Redraw::Never);
}

#[test]
fn a_refill_that_comes_back_is_noted_once_and_its_bytes_are_counted() {
    // Eight frames, more than are decoded ahead, so the play has not ended.
    let mut file = Vec::new();
    let mut encoder = gif::Encoder::new(&mut file, 1, 1, &[255, 0, 0]).unwrap();
    for _ in 0..8 {
        let frame = gif::Frame {
            width: 1,
            height: 1,
            buffer: Cow::Owned(vec![0]),
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    let animation = Animation::new(Frames::new(file.into(), None).unwrap(), false, true, None);
    let (frame, redraw) = animation.frame(Duration::ZERO);
    // Nothing is decoded yet, or the first refill is already back.
    assert!(frame.is_some() || redraw == Redraw::Decoded, "{redraw:?}");
    refilled(&animation);
    assert!(animation.take_fresh());
    assert!(!animation.take_fresh());
    // A 1-by-1 frame holds 8 bytes once drawn; the canvas 4, as does
    // the decoder's own. The frame shown and three ahead.
    let (shown, _) = animation.frame(Duration::ZERO);
    assert!(shown.is_some());
    refilled(&animation);
    assert_eq!(animation.bytes(), 4 * 8 + 8);
    // Out of sight, it gives up its frames ahead and starts over.
    animation.set_visible(false);
    assert_eq!(animation.shed(), 3 * 8);
    assert_eq!(animation.shed(), 0);
    assert_eq!(animation.bytes(), 8 + 8);
}
