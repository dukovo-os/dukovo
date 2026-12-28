// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which frames a reader is given, and when each goes back to the window
//! server, which draws no more than there is room for.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use dukui_platform::capture::{Frame, Link, Memory, Reason, SharedMemory, Told};

use super::feed::{CaptureArea, CaptureFrame, CaptureFrames, Feed};

/// The window server's end: what came back to it.
#[derive(Debug, Default)]
struct End {
    released: Mutex<Vec<u32>>,
    stopped: AtomicBool,
}

impl Link for End {
    fn release(&self, number: u32) {
        self.released.lock().unwrap().push(number);
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }
}

/// Memory in which each byte is its place.
#[derive(Debug)]
struct Counted(u64);

impl Memory for Counted {
    fn read(&self, into: &mut [u8], from: u64) -> std::io::Result<()> {
        if from + into.len() as u64 > self.0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        into.iter_mut().zip(from..).for_each(|(byte, at)| *byte = at as u8);
        Ok(())
    }
}

/// A frame of 2 by 2 pixels, whose rows have a gap of 4 bytes.
fn frame(number: u32) -> Told {
    let time_ns = u64::from(number) * 1000;
    Told::Frame(Frame { number, offset: 8, size: (2, 2), stride: 12, time_ns })
}

fn feed() -> (Arc<Feed>, Arc<End>) {
    let end = Arc::<End>::default();
    let feed = Feed::new(end.clone());
    feed.hear(Told::Memory(SharedMemory(Arc::new(Counted(64)))));
    (feed, end)
}

fn back(end: &End) -> Vec<u32> {
    std::mem::take(&mut end.released.lock().unwrap())
}

/// The number of a frame, by its time.
fn number(frame: &CaptureFrame) -> u128 {
    frame.time().as_micros()
}

/// The next frame if it is there, or none if none comes any more.
fn next(frames: &mut CaptureFrames) -> Poll<Option<CaptureFrame>> {
    let mut next = std::pin::pin!(frames.next());
    next.as_mut().poll(&mut Context::from_waker(Waker::noop()))
}

fn there(frames: &mut CaptureFrames) -> CaptureFrame {
    match next(frames) {
        Poll::Ready(Some(frame)) => frame,
        other => panic!("a frame is there, not {other:?}"),
    }
}

#[test]
fn a_slow_reader_holds_two_frames_and_gets_the_next_when_it_lets_one_go() {
    let (feed, end) = feed();
    let mut frames = CaptureFrames::new(Arc::clone(&feed));
    assert!(next(&mut frames).is_pending());
    feed.hear(frame(1));
    let first = there(&mut frames);
    feed.hear(frame(2));
    assert!(back(&end).is_empty(), "it reads the first still");
    let second = there(&mut frames);
    assert_eq!((number(&first), number(&second)), (1, 2));
    drop(first);
    assert_eq!(back(&end), [1]);
    assert!(next(&mut frames).is_pending());
    drop(second);
    assert!(back(&end).is_empty(), "the newest stays, for a preview");
    feed.hear(frame(3));
    assert_eq!(back(&end), [2]);
}

#[test]
fn with_nobody_who_reads_both_frames_stay_so_that_nothing_more_is_drawn() {
    let (feed, end) = feed();
    feed.hear(frame(1));
    feed.hear(frame(2));
    assert!(back(&end).is_empty());
    let mut late = CaptureFrames::new(Arc::clone(&feed));
    assert_eq!(number(&there(&mut late)), 2, "a reader begins with the newest");
    assert_eq!(back(&end), [1]);
}

#[test]
fn a_preview_sets_the_pace_alone_and_takes_no_frame_from_a_reader() {
    let (feed, end) = feed();
    feed.hear(frame(1));
    drop(feed.newest());
    feed.hear(frame(2));
    assert_eq!(back(&end), [1], "the preview showed it");
    let mut frames = CaptureFrames::new(Arc::clone(&feed));
    drop(there(&mut frames));
    feed.hear(frame(3));
    feed.hear(frame(4));
    drop(feed.newest());
    assert_eq!(back(&end), [2]);
    assert_eq!(number(&there(&mut frames)), 3, "the preview is at the fourth");
    drop(frames);
    assert_eq!(back(&end), [3], "with the reader gone the preview counts again");
}

#[test]
fn of_two_readers_the_slower_one_misses_frames_and_holds_nobody_back() {
    let (feed, _end) = feed();
    let (mut fast, mut slow) =
        (CaptureFrames::new(Arc::clone(&feed)), CaptureFrames::new(Arc::clone(&feed)));
    for number in 1..=3 {
        feed.hear(Told::Changed([1, 0, 1, 1]));
        feed.hear(frame(number));
        drop(there(&mut fast));
    }
    let missed = there(&mut slow);
    assert_eq!(number(&missed), 3);
    let whole = CaptureArea { x: 0, y: 0, width: 2, height: 2 };
    assert_eq!(missed.changed(), [whole], "of what it did not have all is new");
    feed.hear(Told::Changed([1, 0, 1, 1]));
    feed.hear(Told::Pointer(Some((1, 1))));
    feed.hear(frame(4));
    let next = there(&mut slow);
    assert_eq!(next.changed(), [CaptureArea { x: 1, y: 0, width: 1, height: 1 }]);
    assert_eq!(next.pointer(), Some((1, 1)));
}

#[test]
fn a_frame_is_read_without_the_gaps_also_after_the_end() {
    let (feed, end) = feed();
    let mut frames = CaptureFrames::new(Arc::clone(&feed));
    feed.hear(frame(1));
    let held = there(&mut frames);
    feed.hear(Told::Ended(Reason::Stopped));
    assert!(matches!(next(&mut frames), Poll::Ready(None)));
    assert!(back(&end).is_empty(), "the reader has it still");
    let mut pixels = Vec::new();
    held.read(&mut pixels).expect("the memory is there");
    assert_eq!(pixels, [8, 9, 10, 11, 12, 13, 14, 15, 20, 21, 22, 23, 24, 25, 26, 27]);
    let picture = held.image().expect("it is a picture");
    assert_eq!(picture.drawn_pixels()[..4], [10, 9, 8, 11], "red, green, blue and cover");
    let small = held.small(1, 1).expect("it is a picture");
    let middle = |first: u8| ((u32::from(first) * 4 + 4 + 12 + 16) / 4) as u8;
    assert_eq!(small.drawn_pixels(), [middle(10), middle(9), middle(8), middle(11)]);
    drop(held);
    assert_eq!(back(&end), [1]);
    assert!(end.stopped.load(Ordering::Acquire));
}

#[test]
fn a_frame_that_cannot_be_is_given_back_unread() {
    let (feed, end) = feed();
    for (size, stride) in
        [((0, 2), 12), ((2, 0), 12), ((2, 2), 7), ((20_000, 2), 80_000), ((2, 2), u32::MAX)]
    {
        feed.hear(Told::Frame(Frame { number: 7, offset: 0, size, stride, time_ns: 0 }));
        assert_eq!(back(&end), [7], "{size:?} {stride}");
        assert!(feed.newest().is_none());
    }
    let past = Frame { number: 8, offset: 60, size: (2, 2), stride: 8, time_ns: 0 };
    feed.hear(Told::Frame(past));
    let (_, frame) = feed.newest().expect("only its memory is short");
    assert!(frame.read(&mut Vec::new()).is_err() && frame.small(1, 1).is_err());
}

#[test]
fn a_frame_after_the_end_goes_back_at_once() {
    let (feed, end) = feed();
    feed.hear(Told::Ended(Reason::Gone));
    feed.hear(frame(1));
    assert_eq!(back(&end), [1]);
}

#[test]
fn a_frame_in_which_only_the_pointer_moved_has_no_change() {
    let (feed, _end) = feed();
    let mut frames = CaptureFrames::new(Arc::clone(&feed));
    feed.hear(Told::Changed([0, 0, 2, 2]));
    feed.hear(frame(1));
    drop(there(&mut frames));
    feed.hear(Told::Pointer(Some((1, 0))));
    feed.hear(frame(2));
    let moved = there(&mut frames);
    assert_eq!((moved.changed(), moved.pointer()), (vec![], Some((1, 0))));
}

#[test]
fn after_a_frame_that_was_not_read_all_of_the_next_is_new() {
    let (feed, _end) = feed();
    let mut frames = CaptureFrames::new(Arc::clone(&feed));
    feed.hear(frame(1));
    drop(there(&mut frames));
    feed.hear(Told::Changed([0, 0, 1, 1]));
    feed.hear(Told::Frame(Frame { number: 2, offset: 0, size: (2, 2), stride: 0, time_ns: 0 }));
    feed.hear(Told::Changed([1, 1, 1, 1]));
    feed.hear(frame(3));
    let whole = CaptureArea { x: 0, y: 0, width: 2, height: 2 };
    assert_eq!(there(&mut frames).changed(), [whole], "what the lost one changed is told once");
}
