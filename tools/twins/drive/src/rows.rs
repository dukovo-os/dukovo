// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows, which are `dukui-speed`'s timed ones
//! (userspace/programs/dukui/dukui-speed/src/rows) as far as the twins can
//! show them: the same names and the same steps. What answers a step is read
//! by `wire-times`, which needs silence before each key, motion and wheel
//! step, so a step comes once the twin has drawn its answer to the one
//! before and then nothing for that long.
//!
//! Where a window is on the screen is found once for each: the pointer goes
//! to the middle of the screen, and what `wire-times` says of its place on
//! the surface there is taken from that.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sysapi::time::monotonic_ns;
use wire_times::{Answers, Input, Passed, SILENCE, Spread, What, answers, first_frame, sizes};

use crate::desk::Desk;
use crate::hand::{self, Hand};
use crate::procs::{self, Threads};
use crate::twin::{Toolkit, Twin};

/// Where the rows' home folders and files are, a tmpfs.
const HOMES: &str = "/tmp/twins";

/// The size of the large file of `open_file` and `typing_end`, and of the
/// small one of `start_editor`, in megabytes, as `dukui-speed` has them.
const LARGE_MB: u64 = 100;
const SMALL_MB: u64 = 1;
const MB: u64 = 1_000_000;

/// How far past the silence a step waits, so that the next input is not
/// left out for a commit at its edge.
const MARGIN: Duration = Duration::from_millis(50);

/// How long a step waits for a first frame that answers it, and for the
/// frames after it to end.
const NO_ANSWER: Duration = Duration::from_secs(2);
const NEVER_QUIET: Duration = Duration::from_secs(10);

/// How long an app at rest may take no more CPU time than [`AT_REST`], and
/// how long it may take to get there: GTK measures every line of a large
/// file in the background before it goes to its end.
const REST_SPAN: Duration = Duration::from_secs(5);
const AT_REST: Duration = Duration::from_millis(100);
const REST_PATIENCE: Duration = Duration::from_mins(10);

/// How far the pointer drags the window's corner in a step, in pixels, and
/// the steps it goes one way before it comes back, as `dukui-speed`'s
/// resize row.
const DRAG: i32 = 4;
const DRAGS: u32 = 25;

/// Between two steps of the drag, as `dukui-speed` paces it: a size is
/// paired by its serial and needs no silence.
const DRAG_PACE: Duration = Duration::from_millis(103);

/// Where the corner is taken hold of, on the window's surface: past the
/// middle of each twin's 800 by 600, and on all of them.
const CORNER: (f64, f64) = (700.0, 500.0);

/// How much a run takes of each row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    /// The rows as `dukui-speed` paces them.
    Full,
    /// A few steps of each, to see that they run.
    Quick,
}

impl Length {
    fn pick<T>(self, full: T, quick: T) -> T {
        if self == Length::Full { full } else { quick }
    }

    /// The steps of typing, hovering, scrolling and resizing.
    fn steps(self) -> u32 {
        self.pick(200, 6)
    }
}

/// One row.
pub struct Row {
    pub name: &'static str,
    measure: fn(&mut Run<'_>) -> Result<(), String>,
}

pub const ROWS: &[Row] = &[
    Row { name: "start_counter", measure: start_counter },
    Row { name: "hover", measure: hover },
    Row { name: "idle", measure: idle },
    Row { name: "memory_counter", measure: memory_counter },
    Row { name: "typing", measure: typing },
    Row { name: "scroll", measure: scroll },
    Row { name: "resize", measure: resize },
    Row { name: "start_editor", measure: start_editor },
    Row { name: "open_file", measure: open_file },
    Row { name: "typing_end", measure: typing_end },
    Row { name: "motion", measure: motion },
];

/// A number with its unit, as `dukui-speed` prints it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Amount {
    Time(Duration),
    Kib(u64),
    Times(u64),
}

impl Amount {
    fn count(count: usize) -> Amount {
        Amount::Times(count.try_into().unwrap_or(u64::MAX))
    }
}

/// The line of the number `name` of the row `row`.
fn line(row: &str, name: &str, amount: Amount) -> String {
    let amount = match amount {
        Amount::Time(time) => format!("{} ns", time.as_nanos()),
        Amount::Kib(kib) => format!("{kib} KiB"),
        Amount::Times(times) => format!("{times} times"),
    };
    format!("SPEED {row} {name} {amount}")
}

/// The CPU time of the twin and of labwc, and the twin's wake-ups.
struct Cost {
    twin: Threads,
    labwc: Threads,
}

/// A row being played for one toolkit.
struct Run<'a> {
    desk: &'a mut Desk,
    toolkit: Toolkit,
    length: Length,
    /// The row's name with the toolkit's.
    name: String,
    twin: Option<Twin>,
    /// What passed since the row last forgot it.
    log: Vec<Passed>,
    /// Where the pointer's window is on the screen.
    origin: (f64, f64),
    /// How many homes the row has made.
    started: u32,
}

/// Plays `row` for `toolkit` and prints its lines, or why it could not be.
pub fn play(row: &Row, desk: &mut Desk, toolkit: Toolkit, length: Length) {
    let name = format!("{}.{}", row.name, toolkit.name());
    let mut run = Run {
        desk,
        toolkit,
        length,
        name,
        twin: None,
        log: Vec::new(),
        origin: (0.0, 0.0),
        started: 0,
    };
    run.forget();
    if let Err(why) = (row.measure)(&mut run) {
        println!("SPEED-FAILED {} {}", run.name, why.replace('\n', " "));
        for line in run.twin.iter().flat_map(Twin::errors) {
            println!("twin-drive: {}: {line}", run.name);
        }
    }
    run.close();
    // A file of a row is not the next row's to hold in memory.
    let _ = std::fs::remove_dir_all(HOMES);
}

impl Run<'_> {
    fn say(&self, name: &str, amount: Amount) {
        println!("{}", line(&self.name, name, amount));
    }

    fn say_spread(&self, name: &str, spread: Option<Spread>) {
        if let Some(Spread { median, p99, .. }) = spread {
            self.say(&format!("{name}_p50"), Amount::Time(median));
            self.say(&format!("{name}_p99"), Amount::Time(p99));
        }
    }

    /// The times of `answers`, and how many there were of each kind.
    fn say_answers(&self, what: &Answers) -> Result<(), String> {
        self.say_spread("wire", what.spread());
        self.say("answered", Amount::count(what.times.len()));
        self.say("unanswered", Amount::count(what.unanswered));
        self.say("dropped", Amount::count(what.dropped));
        if what.times.is_empty() {
            // `wire-times` reads an answer that begins after its silence as none.
            return Err(format!("no input was answered within {SILENCE:?}"));
        }
        Ok(())
    }

    fn twin(&mut self) -> Result<&mut Twin, String> {
        self.twin.as_mut().ok_or_else(|| "no twin runs".into())
    }

    fn hand(&self) -> &Hand {
        &self.desk.hand
    }

    /// Starts the twin with `args`, in a home of its own.
    fn start(&mut self, args: &[&str]) -> Result<(), String> {
        self.started += 1;
        let home = Path::new(HOMES).join(format!("{}-{}", self.name, self.started));
        self.twin = Some(Twin::start(self.toolkit, args, &home, &self.desk.socket)?);
        Ok(())
    }

    /// Ends the twin and drops what passed.
    fn close(&mut self) {
        if self.twin.take().is_some() {
            // What is still on its way would be read as the next twin's.
            self.desk.relay.wait_gone(Duration::from_secs(5));
        }
        self.forget();
    }

    fn forget(&mut self) {
        self.desk.relay.take();
        self.log.clear();
    }

    fn gather(&mut self) {
        self.log.extend(self.desk.relay.take());
    }

    /// Waits until no frame has come for the silence `wire-times` reads by.
    fn quiet(&mut self) {
        let began = monotonic_ns();
        loop {
            std::thread::sleep(Duration::from_millis(20));
            self.gather();
            let last = last_frame(&self.log, u64::MAX).map_or(began, |at| at.max(began));
            let still = since(last, monotonic_ns());
            if still >= SILENCE + MARGIN || since(began, monotonic_ns()) >= NEVER_QUIET {
                return;
            }
        }
    }

    /// Does `input`, and waits for the frames that answer it to end.
    fn step(&mut self, input: impl FnOnce(&Hand) -> Result<(), String>) -> Result<(), String> {
        let began = monotonic_ns();
        input(&self.desk.hand)?;
        loop {
            std::thread::sleep(Duration::from_millis(10));
            self.gather();
            let now = monotonic_ns();
            let over = match last_frame(&self.log, u64::MAX).filter(|&at| at >= began) {
                Some(last) => since(last, now) >= SILENCE + MARGIN,
                None => since(began, now) >= NO_ANSWER,
            };
            if over || since(began, now) >= NEVER_QUIET {
                return self.twin()?.alive();
            }
        }
    }

    /// Starts the twin and waits for its first window to stand.
    fn open(&mut self, args: &[&str], patience: Duration) -> Result<(), String> {
        self.start(args)?;
        self.twin()?.ready(1, patience)?;
        self.quiet();
        Ok(())
    }

    /// Finds where the window under the middle of the screen is.
    fn locate(&mut self) -> Result<(), String> {
        let (width, height) = self.desk.screen;
        let (x, y) = (width / 2, height / 2);
        // The kernel sends nothing for a place the pointer is at already.
        for (at_x, at_y) in [(1, 1), (x, y), (x + 1, y + 1), (x, y)] {
            self.hand().point(at_x, at_y)?;
            std::thread::sleep(Duration::from_millis(100));
        }
        self.quiet();
        let on_surface = self.log.iter().rev().find_map(|passed| match passed.what {
            What::Motion { x, y, .. } => Some((x, y)),
            _ => None,
        });
        let (left, top) =
            on_surface.ok_or("the pointer in the middle of the screen is on no window")?;
        self.origin = (f64::from(x) - left, f64::from(y) - top);
        Ok(())
    }

    /// The pixel of the screen where the place (`x`, `y`) of the window's
    /// surface is.
    fn pixel(&self, (x, y): (f64, f64)) -> (i32, i32) {
        pixel(self.origin, (x, y))
    }

    /// The pixel of the thing the twin names `name` in its first window, or
    /// in `window`.
    fn place(&mut self, window: u32, name: &str) -> Result<(i32, i32), String> {
        let at = self.twin()?.place(window, name)?;
        Ok(self.pixel(at))
    }

    fn cost(&mut self) -> Result<Cost, String> {
        let leader = self.twin()?.leader();
        Ok(Cost {
            twin: Threads::of(&procs::family(leader)),
            labwc: Threads::of(&[self.desk.labwc()]),
        })
    }

    /// The CPU time of the twin and labwc since `before`, and the twin's
    /// wake-ups.
    fn cost_since(&mut self, before: &Cost) -> Result<(Duration, u64), String> {
        let now = self.cost()?;
        let (twin, wakes) = now.twin.since(&before.twin);
        Ok((twin + now.labwc.since(&before.labwc).0, wakes))
    }

    /// Takes `steps` steps of `input` and prints what `kind` of input took
    /// to be answered, and a step's CPU time.
    fn steps(
        &mut self,
        kind: Input,
        steps: u32,
        mut input: impl FnMut(&Hand, u32) -> Result<(), String>,
    ) -> Result<(), String> {
        self.quiet();
        self.log.clear();
        let before = self.cost()?;
        for number in 0..steps {
            self.step(|hand| input(hand, number))?;
        }
        let (cpu, _) = self.cost_since(&before)?;
        self.say("cpu", Amount::Time(cpu / steps));
        self.say_answers(&answers(&self.log, kind))
    }

    /// Waits until the twin has been at rest for [`REST_SPAN`], and gives
    /// how long it took to get there.
    fn rest(&mut self) -> Result<Duration, String> {
        let span = self.length.pick(REST_SPAN, Duration::from_secs(2));
        let began = Instant::now();
        loop {
            let from = Instant::now();
            let leader = self.twin()?.leader();
            let before = Threads::of(&procs::family(leader));
            std::thread::sleep(span);
            self.twin()?.alive()?;
            if Threads::of(&procs::family(leader)).since(&before).0 < AT_REST {
                return Ok(from.duration_since(began));
            }
            if began.elapsed() > REST_PATIENCE {
                return Err(format!("the twin was not at rest in {REST_PATIENCE:?}"));
            }
        }
    }
}

fn since(from_ns: u64, to_ns: u64) -> Duration {
    Duration::from_nanos(to_ns.saturating_sub(from_ns))
}

/// When the last commit with pixels up to `until_ns` came.
fn last_frame(log: &[Passed], until_ns: u64) -> Option<u64> {
    let drew = |passed: &&Passed| {
        passed.at_ns <= until_ns && matches!(passed.what, What::Commit { pixels: true, .. })
    };
    log.iter().rev().find(drew).map(|passed| passed.at_ns)
}

/// The times between each commit with pixels and the one before it.
fn beats(log: &[Passed]) -> Vec<Duration> {
    let frames: Vec<u64> = log
        .iter()
        .filter(|passed| matches!(passed.what, What::Commit { pixels: true, .. }))
        .map(|passed| passed.at_ns)
        .collect();
    frames.windows(2).map(|pair| since(pair[0], pair[1])).collect()
}

fn pixel(origin: (f64, f64), at: (f64, f64)) -> (i32, i32) {
    // Both are on the screen, whose size an i32 holds.
    ((origin.0 + at.0).round() as i32, (origin.1 + at.1).round() as i32)
}

/// Where the pointer is in step `number` of the drag, past the corner: out
/// for [`DRAGS`] steps and back.
fn dragged(number: u32) -> i32 {
    let place = number % (2 * DRAGS);
    let out = if place < DRAGS { place + 1 } else { 2 * DRAGS - place - 1 };
    DRAG * i32::try_from(out).unwrap_or_default()
}

/// Writes a text of `bytes` bytes to `out`, the lines of `dukui-speed`'s
/// editor rows (`dukui_speed::editor::write_text`).
fn write_text(out: &mut impl Write, bytes: u64) -> std::io::Result<()> {
    let mut left = bytes;
    let mut number = 0_u64;
    while left > 0 {
        number += 1;
        let line = format!("{number:08} The quick brown fox jumps over the lazy dog.\n");
        let take = usize::try_from(left).map_or(line.len(), |left| left.min(line.len()));
        out.write_all(&line.as_bytes()[..take])?;
        left -= take as u64;
    }
    out.flush()
}

/// A file of text of `megabytes`, in the folder of the rows' files.
fn text_file(megabytes: u64) -> Result<PathBuf, String> {
    let path = Path::new(HOMES).join(format!("text-{megabytes}.txt"));
    std::fs::create_dir_all(HOMES)
        .and_then(|()| File::create(&path))
        .and_then(|file| write_text(&mut BufWriter::new(file), megabytes * MB))
        .map_err(|why| format!("{}: {why}", path.display()))?;
    Ok(path)
}

/// How long a twin may take to be ready.
fn patience(length: Length) -> Duration {
    length.pick(Duration::from_mins(3), Duration::from_mins(5))
}

/// Up to which frame a start is timed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Until {
    /// The first one, whatever it shows.
    FirstFrame,
    /// The one that shows the content: the last before the twin said it was
    /// ready.
    Content,
}

/// Starts the twin `starts` times after one that reads it in, and prints
/// the times from before each start to the frame `until` names.
fn time_starts(run: &mut Run<'_>, args: &[&str], starts: u32, until: Until) -> Result<(), String> {
    /// A commit is read by another thread than the line that follows it.
    const RACE_NS: u64 = 20_000_000;

    let mut times = Vec::new();
    let mut cpu = Duration::ZERO;
    for number in 0..=starts {
        run.close();
        std::thread::sleep(run.length.pick(Duration::from_secs(1), Duration::from_millis(100)));
        let labwc = Threads::of(&[run.desk.labwc()]);
        let began = monotonic_ns();
        run.start(args)?;
        let limit = patience(run.length);
        let ready = run.twin()?.ready(1, limit)?;
        run.quiet();
        let leader = run.twin()?.leader();
        let taken = Threads::of(&procs::family(leader)).since(&Threads::default()).0
            + Threads::of(&[run.desk.labwc()]).since(&labwc).0;
        let time = match until {
            Until::FirstFrame => first_frame(&run.log, began),
            Until::Content => last_frame(&run.log, ready + RACE_NS).map(|at| since(began, at)),
        };
        // The first start reads the program in, which is not timed.
        if number > 0 {
            times.push(time.ok_or("the twin drew no frame")?);
            cpu += taken;
        }
    }
    run.say("cpu", Amount::Time(cpu / starts));
    run.say("starts", Amount::Times(starts.into()));
    run.say_spread("wire", Spread::of(times));
    Ok(())
}

fn start_counter(run: &mut Run<'_>) -> Result<(), String> {
    time_starts(run, &["counter"], run.length.pick(20, 2), Until::FirstFrame)
}

fn start_editor(run: &mut Run<'_>) -> Result<(), String> {
    let file = text_file(SMALL_MB)?;
    let file = file.to_string_lossy();
    time_starts(run, &["editor", &file], run.length.pick(20, 2), Until::FirstFrame)
}

fn open_file(run: &mut Run<'_>) -> Result<(), String> {
    let file = text_file(run.length.pick(LARGE_MB, SMALL_MB))?;
    let file = file.to_string_lossy();
    time_starts(run, &["editor", &file], run.length.pick(5, 1), Until::Content)
}

fn hover(run: &mut Run<'_>) -> Result<(), String> {
    run.open(&["counter"], patience(run.length))?;
    run.locate()?;
    let places = [run.place(1, "decrement")?, run.place(1, "increment")?];
    run.hand().point(places[0].0, places[0].1)?;
    run.steps(Input::Motion, run.length.steps(), |hand, number| {
        let (x, y) = places[(number as usize + 1) % places.len()];
        hand.point(x, y)
    })
}

/// A minute of a counter with nothing moving.
fn idle(run: &mut Run<'_>) -> Result<(), String> {
    run.open(&["counter"], patience(run.length))?;
    std::thread::sleep(run.length.pick(Duration::from_secs(10), Duration::from_secs(2)));
    let before = run.cost()?;
    std::thread::sleep(run.length.pick(Duration::from_mins(1), Duration::from_secs(3)));
    let (cpu, wakes) = run.cost_since(&before)?;
    run.twin()?.alive()?;
    run.say("wakes", Amount::Times(wakes));
    run.say("cpu", Amount::Time(cpu));
    Ok(())
}

/// The counter's memory after its start and after a minute at rest.
fn memory_counter(run: &mut Run<'_>) -> Result<(), String> {
    run.open(&["counter"], patience(run.length))?;
    let rest = [
        ("", Duration::from_secs(2)),
        ("_idle", run.length.pick(Duration::from_mins(1), Duration::from_secs(2))),
    ];
    for (when, rest) in rest {
        std::thread::sleep(rest);
        run.twin()?.alive()?;
        let leader = run.twin()?.leader();
        let memory = procs::memory(&procs::family(leader))?;
        run.say(&format!("private{when}"), Amount::Kib(memory.private));
        run.say(&format!("shared{when}"), Amount::Kib(memory.shared));
        run.say(&format!("proportional{when}"), Amount::Kib(memory.proportional));
    }
    Ok(())
}

/// Letters into the field that has the keyboard, the alphabet over and
/// over.
fn type_letters(run: &mut Run<'_>) -> Result<(), String> {
    run.steps(Input::Key, run.length.steps(), |hand, number| {
        let letter = char::from(b'a' + u8::try_from(number % 26).unwrap_or_default());
        let key = hand::letter_key(letter).ok_or("no key for the letter")?;
        hand.chord(&[], key)
    })
}

/// Two windows, of which the second has a new note's title in hand.
fn typing(run: &mut Run<'_>) -> Result<(), String> {
    run.open(&["notes"], patience(run.length))?;
    run.step(|hand| hand.chord(&[hand::LEFT_CTRL, hand::LEFT_SHIFT], letter('n')?))?;
    let limit = patience(run.length);
    run.twin()?.ready(2, limit)?;
    run.quiet();
    run.step(|hand| hand.chord(&[hand::LEFT_CTRL], letter('n')?))?;
    type_letters(run)
}

fn letter(letter: char) -> Result<u16, String> {
    hand::letter_key(letter).ok_or_else(|| format!("no key for `{letter}`"))
}

/// A notch of the wheel over the list, a hundred one way and back.
fn scroll(run: &mut Run<'_>) -> Result<(), String> {
    run.open(&["notes"], patience(run.length))?;
    run.locate()?;
    let (x, y) = run.place(1, "list")?;
    run.hand().point(x, y)?;
    let steps = run.length.steps();
    let one_way = steps / 2;
    run.steps(Input::Wheel, steps, |hand, number| hand.wheel((number / one_way).is_multiple_of(2)))
}

/// labwc drags the window's corner out and back.
fn resize(run: &mut Run<'_>) -> Result<(), String> {
    run.open(&["notes"], patience(run.length))?;
    run.locate()?;
    let (x, y) = run.pixel(CORNER);
    run.hand().point(x, y)?;
    run.quiet();
    run.hand().key(hand::LEFT_META, true)?;
    run.hand().button(hand::LEFT, true)?;
    // labwc takes hold of the window at the first motion, and says so to it
    // with a size it has already.
    for by in [DRAG, 0] {
        run.step(|hand| hand.point(x + by, y))?;
    }
    run.log.clear();
    let before = run.cost()?;
    let steps = run.length.pick(8 * DRAGS, 8);
    for number in 0..steps {
        run.hand().point(x + dragged(number), y)?;
        std::thread::sleep(DRAG_PACE);
        run.gather();
    }
    run.quiet();
    let (cpu, _) = run.cost_since(&before)?;
    run.hand().button(hand::LEFT, false)?;
    run.hand().key(hand::LEFT_META, false)?;
    run.twin()?.alive()?;
    run.say("cpu", Amount::Time(cpu / steps));
    let resized = sizes(&run.log);
    run.say_answers(&resized)
}

/// The cursor at the end of the large file.
fn typing_end(run: &mut Run<'_>) -> Result<(), String> {
    let file = text_file(run.length.pick(LARGE_MB, SMALL_MB))?;
    run.open(&["editor", &file.to_string_lossy()], patience(run.length) * 5)?;
    run.locate()?;
    let mut settled = run.rest()?;
    let (x, y) = run.place(1, "text")?;
    run.hand().point(x, y)?;
    for down in [true, false] {
        run.hand().button(hand::LEFT, down)?;
    }
    run.quiet();
    run.hand().chord(&[hand::LEFT_CTRL], hand::END)?;
    settled += run.rest()?;
    run.say("settle", Amount::Time(settled));
    type_letters(run)
}

/// The mark that moves over the list, with the toolkit's spinner beside it.
fn motion(run: &mut Run<'_>) -> Result<(), String> {
    run.open(&["busy"], patience(run.length))?;
    run.hand().point(1, 1)?;
    std::thread::sleep(run.length.pick(Duration::from_secs(3), Duration::from_secs(1)));
    let span = run.length.pick(Duration::from_secs(10), Duration::from_secs(3));
    run.forget();
    let before = run.cost()?;
    std::thread::sleep(span);
    let (cpu, _) = run.cost_since(&before)?;
    run.gather();
    run.twin()?.alive()?;
    let beats = beats(&run.log);
    run.say("cpu", Amount::Time(cpu / u32::try_from(span.as_secs()).unwrap_or(1)));
    run.say("frames", Amount::count(beats.len() + usize::from(!beats.is_empty())));
    // A frame a second would still say that the mark stands.
    if beats.len() < 5 {
        return Err(format!("the mark does not move: {} frames in {span:?}", beats.len()));
    }
    // A twin that moves draws a frame at each frame callback, so this is the
    // time between those.
    run.say_spread("beat", Spread::of(beats));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(at_ns: u64, pixels: bool) -> Passed {
        Passed { at_ns, app: 1, what: What::Commit { surface: 1, pixels, acked: None } }
    }

    #[test]
    fn a_line_is_in_the_form_of_dukui_speeds() {
        let ns = Amount::Time(Duration::from_micros(1200));
        assert_eq!(line("typing.gtk", "wire_p50", ns), "SPEED typing.gtk wire_p50 1200000 ns");
        assert_eq!(line("idle.qt", "wakes", Amount::Times(0)), "SPEED idle.qt wakes 0 times");
        assert_eq!(
            line("memory_counter.qt", "private", Amount::Kib(9)),
            "SPEED memory_counter.qt private 9 KiB"
        );
    }

    #[test]
    fn the_last_frame_and_the_beats_are_of_commits_with_pixels() {
        let log = [frame(10, true), frame(20, false), frame(40, true), frame(45, false)];
        assert_eq!(last_frame(&log, u64::MAX), Some(40));
        assert_eq!(last_frame(&log, 39), Some(10));
        assert_eq!(last_frame(&log, 9), None);
        assert_eq!(beats(&log), [Duration::from_nanos(30)]);
        assert_eq!(beats(&log[..1]), []);
    }

    #[test]
    fn the_corner_goes_out_and_comes_back() {
        assert_eq!(dragged(0), DRAG);
        assert_eq!(dragged(DRAGS - 1), DRAG * 25);
        assert_eq!(dragged(2 * DRAGS - 1), 0);
        assert_eq!(dragged(2 * DRAGS), DRAG);
        assert_eq!(pixel((560.0, 240.0), (170.4, 320.0)), (730, 560));
    }

    #[test]
    fn the_text_is_numbered_lines_of_the_size_asked_for() {
        let mut text = Vec::new();
        write_text(&mut text, 100).unwrap();
        assert_eq!(text.len(), 100);
        assert!(
            text.starts_with(b"00000001 The quick brown fox jumps over the lazy dog.\n00000002")
        );
    }

    #[test]
    fn each_row_is_named_once() {
        let mut names: Vec<&str> = ROWS.iter().map(|row| row.name).collect();
        names.sort_unstable();
        let all = names.len();
        names.dedup();
        assert_eq!(names.len(), all);
    }
}
