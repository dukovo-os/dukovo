// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Traces to try things with: of an app for notes that reads its file where
//! it holds up its window, and one as long as asked for.

use dkv::trace::{About, Began, Call, Doing, Ended, Frame, HEAD, Part, Place, Span, To, Writer};

use super::{Trace, load};

const MS: u64 = 1_000_000;

/// How long a screen at 60 a second shows one picture.
const REFRESH: u64 = 16_666_667;

/// The app's process, its thread that builds windows among it, the one that
/// draws them, and one that syncs.
const APP: u64 = 412;
const DRAWING: u64 = 418;
const SYNC: u64 = 420;

/// Where the notes are.
const NOTES: &str = "/users/alex/app-data/notes-dev/notes.db";

/// What they are synced with.
const HOST: &str = "sync.example.org:443";

/// Writes a trace part by part.
#[derive(Default)]
struct Build {
    writer: Writer,
    texts: Vec<String>,
    stacks: Vec<u64>,
    calls: u64,
}

impl Build {
    fn new() -> Build {
        Build::with(false)
    }

    /// One of a trace that has the data of the calls, or not.
    fn with(data: bool) -> Build {
        let mut build = Build::default();
        // 9:41 PM on December 23, 2026, in Universal Time.
        build.writer.put(&Part::Began(Began { unix_ms: 1_798_062_060_000, data }));
        let about = About {
            name: "Notes".into(),
            id: "org.example.notes.dev".into(),
            version: "1.3.0".into(),
            system: "Dukovo 1.6".into(),
        };
        build.writer.put(&Part::About(&about.text()));
        let name = build.text("notes");
        build.writer.put(&Part::Process { process: APP, parent: 0, name });
        for (thread, name) in [(APP, ""), (DRAWING, "render"), (SYNC, "sync")] {
            let name = build.text(name);
            build.writer.put(&Part::Thread { thread, process: APP, name });
        }
        build
    }

    fn text(&mut self, text: &str) -> u32 {
        if text.is_empty() {
            return 0;
        }
        let known = self.texts.iter().position(|known| known == text);
        let at = known.unwrap_or_else(|| {
            self.writer.put(&Part::Text(text));
            self.texts.push(text.into());
            self.texts.len() - 1
        });
        at as u32 + 1
    }

    /// The stack of a call from `line` of `file`, which `main` led to.
    fn stack(&mut self, file: &str, line: u32) -> u32 {
        let file = self.text(file);
        let address = 0x1000 * u64::from(file) + u64::from(line);
        let known = self.stacks.iter().position(|&known| known == address);
        let at = known.unwrap_or_else(|| {
            if self.stacks.is_empty() {
                let file = self.text("src/main.rs");
                self.writer.put(&Part::Place(Place { address: 1, file, line: 9 }));
            }
            self.writer.put(&Part::Stack(vec![address, 1]));
            self.writer.put(&Part::Place(Place { address, file, line }));
            self.stacks.push(address);
            self.stacks.len() - 1
        });
        at as u32 + 1
    }

    fn call(&mut self, name: &str, to: To, subject: &str, from: (&str, u32), call: Call) {
        let (name, subject) = (self.text(name), self.text(subject));
        let stack = if from.1 == 0 { 0 } else { self.stack(from.0, from.1) };
        self.writer.put(&Part::Call(Call { name, to, subject, stack, ..call }));
        self.calls += 1;
    }

    fn span(&mut self, doing: Doing, name: &str, from: (&str, u32), span: Span) {
        let (name, file) = (self.text(name), self.text(from.0));
        self.writer.put(&Part::Span(Span { doing, name, file, line: from.1, ..span }));
    }

    /// What the thread that draws asks of the desktop for a picture.
    fn asks(&mut self, count: u64, start: u64) {
        for at in 0..count {
            let asked = Call {
                thread: DRAWING,
                start_ns: start + at * 20_000,
                took_ns: 4_000,
                amount: 64,
                ..Call::default()
            };
            self.call("file.send", To::Desktop, "desktop", ("", 0), asked);
        }
    }

    /// A frame that is built from `start` on: `laying` for its layout, 0.5
    /// ms for its picture and `drawing` to draw it, shown `late` pictures
    /// after it was due.
    fn frame(&mut self, number: u64, start: u64, [laying, drawing, late]: [u64; 3]) {
        let on = |start_ns, took_ns| Span { thread: APP, start_ns, took_ns, ..Span::default() };
        self.span(Doing::Layout, "", ("", 0), on(start, laying));
        self.span(Doing::Paint, "", ("", 0), on(start + laying, 500_000));
        let drawn = start + laying + 600_000;
        let draw = Span { thread: DRAWING, frame: number, ..on(drawn, drawing) };
        self.span(Doing::Draw, "", ("", 0), draw);
        let due_ns = start + 2 * REFRESH;
        self.writer.put(&Part::Frame(Frame {
            number,
            thread: DRAWING,
            start_ns: start,
            took_ns: laying + 600_000 + drawing,
            due_ns,
            shown_ns: due_ns + late * REFRESH,
            refresh_ns: REFRESH,
        }));
    }

    /// A turn in which a component is built again: 0.9 ms.
    fn turn(&mut self, start: u64) {
        let on = |start_ns, took_ns| Span { thread: APP, start_ns, took_ns, ..Span::default() };
        self.span(Doing::View, "Library", ("", 0), on(start + 100_000, 600_000));
        self.span(Doing::Turn, "", ("", 0), on(start, 900_000));
    }

    /// The command `name` of a person's, with what it did, and its turn.
    fn command(&mut self, name: &str, start: u64, took: u64) {
        let on = Span { thread: APP, start_ns: start, took_ns: took, ..Span::default() };
        let run = Span { start_ns: start + 50_000, took_ns: took - 100_000, ..on };
        self.span(Doing::Command, name, ("", 0), Span { by_person: true, ..run });
        self.span(Doing::Turn, "", ("", 0), on);
    }

    /// A read of the notes from `line`, off the processor for `waited`.
    fn reads(&mut self, start: u64, [took, waited, amount]: [u64; 3], line: u32) {
        let read = Call {
            thread: APP,
            start_ns: start,
            took_ns: took,
            waited_ns: waited,
            amount,
            ..Call::default()
        };
        self.call("file.read", To::File, NOTES, ("src/store.rs", line), read);
    }

    /// The bytes of the file, of an app that ended well after `ms`.
    fn end(mut self, ms: u64) -> Vec<u8> {
        self.writer.put(&Part::Ended(Ended {
            time_ns: ms * MS,
            code: 0,
            ran_ns: 1_060 * MS,
            spent_ns: 60 * MS,
        }));
        let mut bytes = HEAD.to_vec();
        bytes.extend(self.writer.take());
        bytes
    }
}

/// The trace of the notes, as the bytes of its file: 6.2 seconds of an app
/// that draws all the time. A click sorts the notes, and the command for
/// that reads them from their file, so one frame of 373 is late.
#[must_use]
pub fn bytes() -> Vec<u8> {
    let mut build = Build::new();
    let sort = 2_133 * MS;
    let mut start = 5 * MS;
    let mut number = 0;
    while number < 373 {
        number += 1;
        if start > sort && start < sort + REFRESH {
            // 19.4 ms in the command and 11.4 for the window after it.
            build.reads(sort + 200_000, [10_900_000, 2_600_000, 217_088], 44);
            build.reads(sort + 11_500_000, [7_700_000, 1_600_000, 184_320], 44);
            let read = Span {
                thread: APP,
                start_ns: sort + 100_000,
                took_ns: 19_200_000,
                ..Span::default()
            };
            build.span(Doing::Own, "read notes.db", ("src/library.rs", 131), read);
            build.command("Library: Sort", sort, 19_500_000);
            build.frame(number, sort + 19_600_000, [6_800_000, 4_000_000, 1]);
            build.asks(22, sort + 28 * MS);
            start = sort + 2 * REFRESH;
            continue;
        }
        build.turn(start);
        build.frame(number, start + 950_000, [1_100_000, 1_300_000, 0]);
        build.asks(if number == 1 { 21 } else { 22 }, start + 3_200_000);
        start += REFRESH;
    }
    // Each just before the turn that a frame is built in.
    let turns =
        [("Library: SelectNote", 5 * MS + 120 * REFRESH), ("Library: Type", sort + 6 * REFRESH)];
    for (name, turn) in turns {
        let time = turn - 1_400_000;
        build.reads(time + 200_000, [900_000, 300_000, 1_800], 88);
        build.command(name, time, 1_300_000);
    }
    let on_sync = |start, took, amount| Call {
        thread: SYNC,
        start_ns: start * MS,
        took_ns: took,
        waited_ns: took - 40_000,
        amount,
        ..Call::default()
    };
    for (time, service) in [(2_014, "docd"), (2_037, "notifyd"), (2_238, "docd")] {
        let asked = on_sync(time, 900_000, 220);
        build.call("file.send", To::Service, service, ("src/sync.rs", 40), asked);
    }
    let connects = on_sync(2_039, 41 * MS, 0);
    build.call("file.connect_address", To::Network, HOST, ("src/sync.rs", 51), connects);
    let receives = on_sync(2_083, 13 * MS, 14_336);
    build.call("file.receive", To::Network, HOST, ("src/sync.rs", 64), receives);
    build.end(6_240)
}

/// The trace of an app that ended before it did anything.
#[must_use]
pub fn nothing() -> Vec<u8> {
    Build::new().end(12)
}

/// The trace of an app without a window that reads a file and looks for one
/// that is not there, with what was in it.
#[must_use]
pub fn data() -> Vec<u8> {
    let mut build = Build::with(true);
    let on = |start_ns, took_ns| Call { thread: APP, start_ns, took_ns, ..Call::default() };
    let read = Call { amount: 34, waited_ns: 200_000, ..on(3 * MS, 400_000) };
    build.call("file.read", To::File, NOTES, ("src/store.rs", 44), read);
    build.writer.put(&Part::Data {
        input: b"",
        output: b"SQLite format 3\0\x10\0\x01\x01\0\x40\x20\x20 notes",
    });
    let error = build.text("not found");
    let folder = "/users/alex/app-data/notes-dev/themes/night.toml";
    let open = Call { error, ..on(5 * MS, 90_000) };
    build.call("file.open", To::File, folder, ("src/theme.rs", 12), open);
    build.end(8)
}

/// A trace of `calls` calls or a few more, 5 in each picture of 60 a second,
/// with a late frame in each 100.
#[must_use]
pub fn long(calls: u64) -> Vec<u8> {
    let mut build = Build::new();
    let mut number = 0;
    while build.calls < calls {
        let start = number * REFRESH;
        number += 1;
        build.command("Library: Type", start, 1_300_000);
        build.reads(start + 300_000, [600_000, 0, 4096], 88 + (number % 5) as u32);
        build.asks(4, start + 5 * MS);
        build.frame(number, start + 1_500_000, [900_000, 1_100_000, u64::from(number % 100 == 0)]);
    }
    build.end(number * 17)
}

/// The trace of the notes.
///
/// # Panics
///
/// Never: it is written here.
#[must_use]
pub fn notes() -> Trace {
    load::read(&bytes()[..]).expect("what is written here can be read")
}
