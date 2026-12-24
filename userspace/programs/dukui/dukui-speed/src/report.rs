// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the program prints. A line for each number of a row, which
//! `ob bench --dukui`, the lab and a person read:
//!
//! ```text
//! SPEED typing window 4501234 ns
//! SPEED memory_counter private 9012 KiB
//! SPEED idle wakes 0 times
//! ```
//!
//! A line for each thread of the apps and the window server that ran in a
//! row, with how often it was woken, and for each other process, the most
//! first: they explain its numbers. And one for a row that could not be measured, with the reason:
//!
//! ```text
//! SPEED-THREAD typing 3100200 ns 3 times speed-notes
//! SPEED-OTHER typing 40000 ns logd
//! SPEED-FAILED typing the window is gone
//! ```

use std::fmt;
use std::time::Duration;

use dukui::measure::Frame;
use window_protocols::client::FramesSaid;
use wire_times::Answers;

use crate::cost::{Passed, Ran};
use crate::frames::{Spread, Times};

/// How many of the other processes a row names.
const OTHERS: usize = 5;

/// A number with its unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Amount {
    /// A time.
    Time(Duration),
    /// Memory.
    Kib(u64),
    /// The size of a file, or what was read of them.
    Bytes(u64),
    /// How often something happened.
    Times(u64),
}

impl fmt::Display for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Amount::Time(time) => write!(f, "{} ns", time.as_nanos()),
            Amount::Kib(kib) => write!(f, "{kib} KiB"),
            Amount::Bytes(bytes) => write!(f, "{bytes} bytes"),
            Amount::Times(times) => write!(f, "{times} times"),
        }
    }
}

/// The lines of one row.
#[derive(Debug)]
pub struct Report {
    row: &'static str,
    lines: Vec<String>,
}

impl Report {
    /// A report of the row `row` with nothing in it.
    pub fn new(row: &'static str) -> Report {
        Report { row, lines: Vec::new() }
    }

    /// The lines, in the order they were said.
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// The row's number `name` is `amount`.
    pub fn say(&mut self, name: &str, amount: Amount) {
        self.lines.push(format!("SPEED {} {name} {amount}", self.row));
    }

    /// The CPU time `passed` shows, for each of `steps` steps.
    pub fn say_cost(&mut self, passed: &Passed, steps: u32) {
        self.say("window", Amount::Time(passed.window / steps));
        self.say("machine", Amount::Time(passed.machine / steps));
        if let Some(desktop) = passed.desktop {
            self.say("desktop", Amount::Time(desktop / steps));
        }
        for Ran { name, cpu, wakes } in &passed.threads {
            let (ns, wakes) = ((*cpu / steps).as_nanos(), wakes / u64::from(steps));
            self.lines.push(format!("SPEED-THREAD {} {ns} ns {wakes} times {name}", self.row));
        }
        for Ran { name, cpu, .. } in passed.others.iter().take(OTHERS) {
            let ns = (*cpu / steps).as_nanos();
            self.lines.push(format!("SPEED-OTHER {} {ns} ns {name}", self.row));
        }
    }

    /// The CPU time of the apps and the window server for each of `steps`
    /// steps by the clock, as the other toolkits' rows of the same steps say
    /// it. A counted row's `window` is of steps of its own.
    pub fn say_cpu(&mut self, cpu: Duration, steps: u32) {
        self.say("cpu", Amount::Time(cpu / steps));
    }

    /// The times of a row's frames.
    pub fn say_times(&mut self, times: &Times) {
        let count = |count: usize| Amount::Times(count.try_into().unwrap_or(u64::MAX));
        self.say("frames", count(times.frames));
        self.say("missed", count(times.missed));
        self.say_spread("response", times.response);
        self.say_spread("seen", times.seen);
        self.say_spread("resized", times.resized);
        self.say_spread("build", times.build);
        self.say_spread("draw", times.draw);
        self.say_spread("beat", times.beat);
    }

    /// The frames the window server drew for the screens, which it moves
    /// and glides in alone.
    pub fn say_screen_frames(&mut self, FramesSaid { drawn, late, longest }: FramesSaid) {
        self.say("screen_frames", Amount::Times(drawn.into()));
        self.say("screen_late", Amount::Times(late.into()));
        self.say("screen_longest", Amount::Time(longest));
    }

    /// The times read off the wire, and how many steps had one.
    pub fn say_answers(&mut self, answers: &Answers) {
        let count = |count: usize| Amount::Times(count.try_into().unwrap_or(u64::MAX));
        self.say_spread("wire", answers.spread());
        self.say_spread("wire_first", answers.first_spread());
        self.say("answered", count(answers.times.len()));
        self.say("unanswered", count(answers.unanswered));
        self.say("dropped", count(answers.dropped));
    }

    /// The spread of the row's time `name`, if it has one.
    pub fn say_spread(&mut self, name: &str, spread: Option<Spread>) {
        let Some(Spread { median, p99, worst }) = spread else { return };
        self.say(&format!("{name}_median"), Amount::Time(median));
        self.say(&format!("{name}_p99"), Amount::Time(p99));
        self.say(&format!("{name}_worst"), Amount::Time(worst));
    }

    /// One frame, as the app told it.
    pub fn say_frame(&mut self, frame: &Frame) {
        self.lines.push(format!("SPEED-FRAME {} {frame}", self.row));
    }

    /// The row could not be measured, for the reason `why`.
    pub fn failed(row: &str, why: &str) -> String {
        // One line, whatever the reason holds.
        format!("SPEED-FAILED {row} {}", why.replace('\n', " "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rows_cost_is_said_by_step_with_the_threads_behind_it() {
        let mut report = Report::new("typing");
        let ns = Duration::from_nanos;
        let ran = |name: &str, cpu, wakes| Ran { name: name.into(), cpu: ns(cpu), wakes };
        let passed = Passed {
            window: ns(1_000),
            machine: ns(3_000),
            desktop: Some(ns(200)),
            wakes: 9,
            threads: vec![ran("speed-notes", 700, 29), ran("dukui render", 300, 10)],
            others: vec![ran("logd", 90, 0)],
        };
        report.say_cost(&passed, 10);
        assert_eq!(
            report.lines(),
            [
                "SPEED typing window 100 ns",
                "SPEED typing machine 300 ns",
                "SPEED typing desktop 20 ns",
                "SPEED-THREAD typing 70 ns 2 times speed-notes",
                "SPEED-THREAD typing 30 ns 1 times dukui render",
                "SPEED-OTHER typing 9 ns logd",
            ]
        );
    }

    #[test]
    fn each_amount_has_its_unit() {
        let mut report = Report::new("memory");
        report.say("private", Amount::Kib(12));
        report.say("size", Amount::Bytes(4096));
        report.say("wakes", Amount::Times(0));
        assert_eq!(
            report.lines(),
            [
                "SPEED memory private 12 KiB",
                "SPEED memory size 4096 bytes",
                "SPEED memory wakes 0 times"
            ]
        );
    }

    #[test]
    fn only_the_times_a_row_has_are_said() {
        let mut report = Report::new("hover");
        let ms = Duration::from_millis;
        let response = Some(Spread { median: ms(2), p99: ms(3), worst: ms(4) });
        report.say_times(&Times { frames: 7, response, ..Times::default() });
        assert_eq!(
            report.lines(),
            [
                "SPEED hover frames 7 times",
                "SPEED hover missed 0 times",
                "SPEED hover response_median 2000000 ns",
                "SPEED hover response_p99 3000000 ns",
                "SPEED hover response_worst 4000000 ns",
            ]
        );
    }

    #[test]
    fn a_failure_is_one_line() {
        assert_eq!(Report::failed("idle", "no\nwindow"), "SPEED-FAILED idle no window");
    }
}
