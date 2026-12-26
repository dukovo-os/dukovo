// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `display-test cost`: what the layer's short paths cost, and an input
//! event's way to its reader, for `ob bench`, on a machine with the
//! firmware's card, a virtio one and a virtio mouse. Each row is one
//! `BENCH` line: the nanoseconds one operation took, which are the
//! instructions it took where the machine counts them (`ob bench
//! --instructions`). `linux-bench --only display` measures Linux's like
//! of each row in the same way.
//!
//! | Row | One operation |
//! |---|---|
//! | `display_check` | CHECK_ONLY of a change that puts another picture on a main plane |
//! | `display_change_queued` | that change with NO_WAIT and NEWEST_WINS: checked, and left to wait for the beat in the place of the one before |
//! | `display_change_<card>` | that change made at once (NOW): the whole picture is new to the card |
//! | `display_small_<card>` | a change made at once that names 64 by 64 pixels of the picture as new, clear of the pointer |
//! | `display_pointer_<card>` | MOVE_POINTER of a pointer of 32 by 32 pixels, every one of them solid, to a place clear of the last |
//! | `input_to_reader` | from the time a motion of the mouse was stamped with at its interrupt to a reader, which waited in read(2), having read its report: the middle one of the motions |
//! | `input_to_reader_p99` | the same, for the motion that 99 in 100 were faster than |
//!
//! Each row but the slowest motions' has a `BENCHCOUNT` line too: what
//! the kernel did meanwhile, as `/processes/stat` counts it, which `ob
//! bench` divides by the operations. A display row's is counted over 100
//! more operations, made after the timed ones, and the input row's from
//! the reader's first wait to its last motion read, the time between the
//! motions with it. A motion whose interrupt, driver and reader share a
//! processor sends no interrupt to another.
//!
//! The rows start [`SETTLE`] after the program does. Spark starts it
//! while the boot's own work still runs beside it (uACPI's start, then
//! what waits for it, as the PS/2 mouse's probe), and where instructions
//! are counted, everything the machine runs during a row is counted as
//! the row's. A row is the middle one of its operations, so that work
//! which comes once, however late in the boot, is not read as the cost of
//! the row it meets.
//!
//! `<card>` is `firmware` or `virtio`. An operation is timed by itself,
//! and what reading the clock twice costs is taken off. A card is given
//! a moment after each operation that sends it something, outside the
//! time: a virtio card's answers are then there to be taken by the next
//! operation, as many each time, and none has to be waited for. The
//! events of the changes that wait are read outside the time too, as
//! a program that makes such changes reads them.
//!
//! Before each card's rows the program says `display-test: <card> shows
//! <width> by <height>`, which `ob bench` holds against the size Linux's
//! rows are measured at. The motions come from outside: the program
//! says `display-test: input: ready for <count> motions`, and `ob bench`
//! sends that many through QEMU, one at a time.

use std::fmt::Write as _;
use std::io::Read;
use std::time::Duration;

use display::abi::{
    CARD_FIRMWARE, CARD_VIRTIO, CHECK_ONLY, MAY_BLANK, NEWEST_WINS, NO_WAIT, NOW, PLANE_CHANGED,
    PLANE_PICTURE,
};
use display::wire::{self, ChangeBytes};
use input::abi::{EV_SYN, SYN_REPORT};
use input::wire::events;
use sysapi::time;

use crate::input::open_named;
use crate::rig::{Outcome, Seat};
use crate::stage::{Stage, unmade};

/// How long the program waits before its first row, for the boot's own
/// work to be over.
const SETTLE: Duration = Duration::from_secs(3);

/// How many times each operation is done.
const ROUNDS: u32 = 400;

/// How many more times it is done for the kernel to count what it does.
const COUNTED: u32 = 100;

/// The moment a card is given after an operation that sent it something.
const MOMENT: Duration = Duration::from_millis(2);

/// The side of the rectangle a small change names.
const SMALL: u16 = 64;

/// The side of the pointer's picture.
const POINTER: u32 = 32;

/// Where the pointer is, and the column it moves to and back from: clear
/// of the small change's rectangle and of each other.
const POINTER_AT: (i16, i16) = (400, 300);
const POINTER_THERE: i16 = 440;

/// The name the virtio mouse gives itself, and how many of its motions
/// are timed.
const MOUSE: &str = "QEMU Virtio Mouse";
const MOTIONS: usize = 400;

/// What `ob bench` counts of the kernel for an operation, as
/// `/processes/stat` names it: the switches, and what costs an exit to
/// the host under a hypervisor.
const EVENTS: [&str; 5] = ["switches", "timer_writes", "ipis", "halts", "polls"];

/// The kernel's file of its counts since boot, one a line (`ipis: 12`).
const STAT: &str = "/processes/stat";

/// Runs the rows.
pub fn run() -> Outcome {
    std::thread::sleep(SETTLE);
    let mut stage = Stage::of(Seat::open()?, 0)?;
    stage.show_all(MAY_BLANK)?;
    let clock = clock_cost();
    whole_layer(&mut stage, clock)?;
    for at in 0..stage.shown.len() {
        let card = stage.found.card(stage.shown[at].card)?.kind;
        let card = match card {
            CARD_FIRMWARE => "firmware",
            CARD_VIRTIO => "virtio",
            other => return Err(format!("a card of kind {other}")),
        };
        let canvas = &stage.shown[at].canvas;
        println!("display-test: {card} shows {} by {}", canvas.width, canvas.height);
        one_card(&mut stage, at, card, clock)?;
    }
    input_rows()
}

/// What reading the clock twice in a row costs: the least of many
/// tries.
fn clock_cost() -> u64 {
    let pair = || {
        let before = time::monotonic_ns();
        time::monotonic_ns().saturating_sub(before)
    };
    (0..1000).map(|_| pair()).min().unwrap_or(0)
}

/// Prints the row `name`: what `one` took, the middle one of [`ROUNDS`]
/// operations, each timed by itself and followed by `rest` outside its
/// time. The first operation is not timed: it sets up what the others
/// find.
fn row(
    name: &str,
    clock: u64,
    mut one: impl FnMut(u32) -> Outcome,
    mut rest: impl FnMut(u32) -> Outcome,
) -> Outcome {
    // What the row before printed has reached the log by then.
    std::thread::sleep(Duration::from_millis(100));
    one(0)?;
    rest(0)?;
    let mut took = Vec::with_capacity(ROUNDS as usize);
    for round in 1..=ROUNDS {
        let before = time::monotonic_ns();
        one(round)?;
        took.push(time::monotonic_ns().saturating_sub(before).saturating_sub(clock));
        rest(round)?;
    }
    took.sort_unstable();
    println!("BENCH name={name} ns={} iterations={ROUNDS}", at_part(&took, 50));
    count_row(name, one, rest)
}

/// Prints the `BENCHCOUNT` line of the row `name`: what the kernel
/// counted of [`EVENTS`] while each of [`COUNTED`] more operations was
/// made, the rest after each left out. The timed operations are not
/// counted: reading the counts before one would warm the processor for
/// it. Nothing is printed where the kernel does not say.
fn count_row(
    name: &str,
    mut one: impl FnMut(u32) -> Outcome,
    mut rest: impl FnMut(u32) -> Outcome,
) -> Outcome {
    let mut counted = [0; EVENTS.len()];
    for round in ROUNDS + 1..=ROUNDS + COUNTED {
        let Some(before) = events_now() else { return Ok(()) };
        one(round)?;
        let Some(after) = events_now() else { return Ok(()) };
        for ((sum, before), after) in counted.iter_mut().zip(before).zip(after) {
            *sum += after.saturating_sub(before);
        }
        rest(round)?;
    }
    println!("{}", count_line(name, COUNTED as usize, &[0; EVENTS.len()], &counted));
    Ok(())
}

/// The value of `sorted` that `part` in 100 of them are at or below.
fn at_part(sorted: &[u64], part: usize) -> u64 {
    sorted[(sorted.len() - 1) * part / 100]
}

/// The input rows: each of [`MOTIONS`] motions of the mouse, from the
/// time its interrupt stamped it with to this reader having read it.
/// The reader is tied to nobody, and waits in read(2) for each.
fn input_rows() -> Outcome {
    let mut mouse = open_named(MOUSE)?;
    let before = events_now();
    println!("display-test: input: ready for {MOTIONS} motions");
    let mut took = Vec::with_capacity(MOTIONS);
    let mut bytes = [0u8; 256];
    while took.len() < MOTIONS {
        let read = mouse.read(&mut bytes).map_err(|err| format!("reading the mouse: {err}"))?;
        let now = time::monotonic_ns();
        let before = took.len();
        took.extend(reports(&bytes[..read]).map(|stamp| now.saturating_sub(stamp)));
        if took.len() == before {
            return Err(format!("the mouse gave {read} bytes, which end no report"));
        }
    }
    let after = events_now();
    took.sort_unstable();
    let motions = took.len();
    println!("BENCH name=input_to_reader ns={} iterations={motions}", at_part(&took, 50));
    println!("BENCH name=input_to_reader_p99 ns={} iterations={motions}", at_part(&took, 99));
    if let (Some(before), Some(after)) = (before, after) {
        println!("{}", count_line("input_to_reader", motions, &before, &after));
    }
    Ok(())
}

/// The kernel's counts of [`EVENTS`] now; `None` if it does not say.
fn events_now() -> Option<[u64; EVENTS.len()]> {
    events_in(&std::fs::read_to_string(STAT).ok()?)
}

/// The counts of [`EVENTS`] in `stat`, the text of [`STAT`]; `None` if
/// one of them is not there.
fn events_in(stat: &str) -> Option<[u64; EVENTS.len()]> {
    let mut counts = [None; EVENTS.len()];
    for (name, count) in stat.lines().filter_map(|line| line.split_once(": ")) {
        if let Some(at) = EVENTS.iter().position(|event| *event == name) {
            counts[at] = count.parse().ok();
        }
    }
    let mut all = [0; EVENTS.len()];
    for (count, slot) in counts.into_iter().zip(&mut all) {
        *slot = count?;
    }
    Some(all)
}

/// The `BENCHCOUNT` line of the row `name`: what the kernel counted of
/// [`EVENTS`] from `before` to `after`, over `rounds` operations.
fn count_line(
    name: &str,
    rounds: usize,
    before: &[u64; EVENTS.len()],
    after: &[u64; EVENTS.len()],
) -> String {
    let mut line = format!("BENCHCOUNT group={name} rounds={rounds}");
    for ((event, before), after) in EVENTS.iter().zip(before).zip(after) {
        let _ = write!(line, " {event}={}", after.saturating_sub(*before));
    }
    line
}

/// The time stamps of the reports that end among the events `read`
/// holds. A motion is one report, which one read takes; a reader kept
/// from the processor for longer than the motions are apart reads two
/// at once, and each counts with the time it waited.
fn reports(read: &[u8]) -> impl Iterator<Item = u64> + '_ {
    events(read)
        .filter(|event| (event.kind, event.code) == (EV_SYN, SYN_REPORT))
        .map(|event| event.time_ns)
}

/// The rest a card is given after an operation that sent it something.
fn moment(_round: u32) -> Outcome {
    std::thread::sleep(MOMENT);
    Ok(())
}

/// The rows that reach no card: the check alone, and a change that is
/// checked and left to wait.
fn whole_layer(stage: &mut Stage, clock: u64) -> Outcome {
    let plane = stage.shown[0].plane;
    let pictures = [stage.spare(0)?, stage.shown[0].canvas.picture];
    let seat = &stage.seat;
    let flip = |flags: u32, round: u32| {
        let mut change = ChangeBytes::new(flags, u64::from(round));
        change.set(plane, PLANE_PICTURE, u64::from(pictures[round as usize % 2]));
        seat.holder.change(&mut change)
    };
    let check = |round| flip(CHECK_ONLY, round).map_err(|err| unmade("a check", &err));
    row("display_check", clock, check, |_| Ok(()))?;
    let queue = |round| {
        flip(NO_WAIT | NEWEST_WINS, round).map_err(|err| unmade("a change that waits", &err))
    };
    row("display_change_queued", clock, queue, |_| seat.drop_unread())?;
    // The last of them shows at the next beat.
    std::thread::sleep(Duration::from_millis(100));
    seat.drop_unread()
}

/// The rows of the card that the screen at place `at` is of.
fn one_card(stage: &mut Stage, at: usize, card: &str, clock: u64) -> Outcome {
    let plane = stage.shown[at].plane;
    let pictures = [stage.spare(at)?, stage.shown[at].canvas.picture];
    let pointer = stage.point(at, POINTER, (0, 0), POINTER_AT)?.plane;
    let holder = &stage.seat.holder;
    let whole = |round: u32| {
        let mut change = ChangeBytes::new(NOW, 0);
        change.set(plane, PLANE_PICTURE, u64::from(pictures[round as usize % 2]));
        holder.change(&mut change).map_err(|err| unmade("a new picture at once", &err))
    };
    row(&format!("display_change_{card}"), clock, whole, moment)?;
    let small = |_| {
        let mut change = ChangeBytes::new(NOW, 0);
        change.set(plane, PLANE_CHANGED, wire::rect(64, 64, SMALL, SMALL));
        holder.change(&mut change).map_err(|err| unmade("a small change at once", &err))
    };
    row(&format!("display_small_{card}"), clock, small, moment)?;
    let point = |round: u32| {
        let x = if round.is_multiple_of(2) { POINTER_AT.0 } else { POINTER_THERE };
        holder.move_pointer(pointer, x, POINTER_AT.1).map_err(|err| format!("MOVE_POINTER: {err}"))
    };
    row(&format!("display_pointer_{card}"), clock, point, moment)
}

#[cfg(test)]
mod tests {
    use input::abi::{EV_REL, InputEvent, REL_X};

    use super::*;

    /// An event of `kind` and `code` stamped `time_ns`, as a read gives it.
    fn event(time_ns: u64, kind: u16, code: u16) -> [u8; InputEvent::SIZE] {
        let mut bytes = [0u8; InputEvent::SIZE];
        bytes[InputEvent::OFFSET_TIME_NS..][..8].copy_from_slice(&time_ns.to_le_bytes());
        bytes[InputEvent::OFFSET_KIND..][..2].copy_from_slice(&kind.to_le_bytes());
        bytes[InputEvent::OFFSET_CODE..][..2].copy_from_slice(&code.to_le_bytes());
        bytes
    }

    #[test]
    fn each_report_that_ends_in_a_read_is_one_motion() {
        // Two motions read at once, and half a third.
        let read = [
            event(5, EV_REL, REL_X),
            event(5, EV_SYN, SYN_REPORT),
            event(9, EV_REL, REL_X),
            event(9, EV_SYN, SYN_REPORT),
            event(12, EV_REL, REL_X),
        ];
        assert_eq!(reports(read.as_flattened()).collect::<Vec<_>>(), [5, 9]);
        assert_eq!(reports(&[]).count(), 0);
    }

    #[test]
    fn the_kernels_counts_are_read_and_their_difference_is_one_line() {
        let stat = "cpu0: user_ns=5 system_ns=7 idle_ns=9 switches=3\ncpus: 1\nswitches: 40\n\
                    timer_writes: 2\nipis: 12\nhalts: 30\npolls: 1\npreemptions: 6\n";
        let before = events_in(stat).expect("every event is there");
        assert_eq!(before, [40, 2, 12, 30, 1]);
        let after = [1240, 2, 12, 430, 3];
        assert_eq!(
            count_line("input_to_reader", 400, &before, &after),
            "BENCHCOUNT group=input_to_reader rounds=400 switches=1200 timer_writes=0 ipis=0 \
             halts=400 polls=2"
        );
        // A kernel that does not count one of them gives no line.
        assert_eq!(events_in("switches: 40\nipis: 12\n"), None);
        assert_eq!(events_in(&stat.replace("ipis: 12", "ipis: many")), None);
    }

    #[test]
    fn the_middle_and_the_99th_of_100() {
        let sorted: Vec<u64> = (1..=100).collect();
        assert_eq!(at_part(&sorted, 50), 50);
        assert_eq!(at_part(&sorted, 99), 99);
        assert_eq!(at_part(&[7], 99), 7);
    }
}
