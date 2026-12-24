// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::os::fd::AsFd;
use std::time::Duration;

use sysapi::marks::Mark;

use super::*;

/// The marks that `work` leaves in a pipe, which a test of its own process
/// has: the pipe is the whole program's, so all of them are in one test.
fn marks_of(reads: &OwnedFd, work: impl FnOnce()) -> Vec<(u8, String, u64, u64)> {
    work();
    let mut bytes = vec![0; 1 << 16];
    let read = sysapi::fd::read(reads, &mut bytes).unwrap_or(0);
    let (mut bytes, mut marks) = (&bytes[..read], Vec::new());
    while let Some((mark, size)) = marks::read(bytes) {
        bytes = &bytes[size..];
        marks.push(match mark {
            Mark::Span(span) => (span.doing, span.name.into(), span.frame, span.start_ns),
            Mark::Frame(frame) => (100, String::new(), frame.number, frame.shown_ns),
            Mark::Lost(count) => (200, String::new(), count.into(), 0),
        });
    }
    marks
}

#[test]
fn spans_come_when_the_outermost_ends_and_nothing_comes_untraced() {
    // Nobody traces this program yet.
    assert_eq!(crate::span!("before").began, None);

    let (reads, writes) = sysapi::fd::pipe().unwrap();
    sysapi::fd::set_nonblocking(reads.as_fd(), true).unwrap();
    sysapi::fd::set_nonblocking(writes.as_fd(), true).unwrap();
    PIPE.set(writes).unwrap();

    let marks = marks_of(&reads, || {
        let _turn = turn();
        {
            let _command = command("notes::library::Library<u8>", "library.Sort", true);
            let _own = crate::span!("sync");
        }
        drop(view("notes::library::Library"));
        let unread = marks_of(&reads, || {});
        assert!(unread.is_empty(), "they wait for the end of the turn: {unread:?}");
    });
    let names: Vec<(u8, &str)> = marks.iter().map(|mark| (mark.0, mark.1.as_str())).collect();
    assert_eq!(names, [(0, "sync"), (2, "Library: Sort"), (3, "Library"), (1, "")]);
    assert!(marks[3].3 <= marks[1].3 && marks[1].3 <= marks[0].3, "each is in the next");

    // A turn that did nothing is not worth a mark.
    assert!(marks_of(&reads, || drop(turn())).is_empty());
    drop(crate::span!("dropped at once"));
    assert_eq!(marks_of(&reads, || {}).len(), 1);

    let (first, second) = (WindowId(1), WindowId(2));
    let marks = marks_of(&reads, || {
        drop(draw(first, 7));
        let record = Record { number: 7, presented: Some(90), ..Record::default() };
        shown(first, &record, Some(Duration::from_millis(16)));
        shown(second, &Record { number: 7, discarded: true, ..Record::default() }, None);
    });
    let [drawn, shown, gone] = &marks[..] else { panic!("{marks:?}") };
    assert_eq!((drawn.0, shown.0, shown.3), (Doing::Draw as u8, 100, 90));
    assert_eq!(drawn.2, shown.2, "the drawing and the frame have one number");
    assert_ne!(shown.2, gone.2, "a frame of another window has another");
    assert_eq!(gone.3, 0, "a frame that never showed has no time");
}
