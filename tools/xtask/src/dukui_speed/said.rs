// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `dukui-speed` said, read back from the kernel's log: its lines are
//! described in the program's `report.rs`.

use std::fmt;

use serde::{Deserialize, Serialize};

/// What a number counts.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Unit {
    /// Nanoseconds, which are instructions where the clock counts them.
    #[serde(rename = "ns")]
    Nanoseconds,
    /// Memory, in KiB.
    #[serde(rename = "KiB")]
    Kib,
    /// Bytes.
    #[serde(rename = "bytes")]
    Bytes,
    /// How often something happened.
    #[serde(rename = "times")]
    Times,
}

impl Unit {
    fn named(name: &str) -> Option<Unit> {
        match name {
            "ns" => Some(Unit::Nanoseconds),
            "KiB" => Some(Unit::Kib),
            "bytes" => Some(Unit::Bytes),
            "times" => Some(Unit::Times),
            _ => None,
        }
    }
}

impl fmt::Display for Unit {
    /// The unit as a table of counts names it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Unit::Nanoseconds => "instructions",
            Unit::Kib => "KiB",
            Unit::Bytes => "bytes",
            Unit::Times => "times",
        })
    }
}

/// One number of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Number {
    /// The row.
    pub row: String,
    /// Which of the row's numbers it is.
    pub name: String,
    /// How much.
    pub value: u64,
    /// Of what.
    pub unit: Unit,
}

/// A row that could not be measured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// The row.
    pub row: String,
    /// Why, in the program's words.
    pub why: String,
}

/// What a thread of an app or of the window server did in a step of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub row: String,
    /// Its CPU time, in nanoseconds.
    pub value: u64,
    /// How often it was woken.
    pub wakes: u64,
    pub name: String,
}

/// Everything the program said of its rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    /// The numbers, in the order it said them.
    pub numbers: Vec<Number>,
    /// The rows it could not measure.
    pub failures: Vec<Failure>,
    /// What each thread had of a row, which explains the row's numbers.
    pub threads: Vec<Thread>,
}

impl Said {
    /// What `log` says, each line of which may begin with the kernel's
    /// time and the program's name.
    pub fn read(log: &str) -> Said {
        let mut said = Said::default();
        for line in log.lines() {
            if let Some((_, rest)) = line.split_once("SPEED ") {
                said.numbers.extend(number(rest));
            } else if let Some((_, rest)) = line.split_once("SPEED-THREAD ") {
                said.threads.extend(thread(rest));
            } else if let Some((_, rest)) = line.split_once("SPEED-FAILED ") {
                let (row, why) = rest.split_once(' ').unwrap_or((rest, "no reason"));
                said.failures.push(Failure { row: row.into(), why: why.trim_end().into() });
            }
        }
        said
    }
}

/// `ROW NAME VALUE UNIT`.
fn number(line: &str) -> Option<Number> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let [row, name, value, unit] = words[..] else { return None };
    Some(Number {
        row: row.into(),
        name: name.into(),
        value: value.parse().ok()?,
        unit: Unit::named(unit)?,
    })
}

/// `ROW VALUE ns WAKES times NAME`, where the name may hold spaces.
fn thread(line: &str) -> Option<Thread> {
    let (row, rest) = line.split_once(' ')?;
    let (value, rest) = rest.split_once(" ns ")?;
    let (wakes, name) = rest.split_once(" times ")?;
    Some(Thread {
        row: row.into(),
        value: value.parse().ok()?,
        wakes: wakes.parse().ok()?,
        name: name.trim_end().into(),
    })
}

/// The frames `log` lists, a line each, and the rows that failed.
pub fn frames(log: &str) -> String {
    let listed =
        |line: &&str| line.starts_with("SPEED-FRAME ") || line.starts_with("SPEED-FAILED ");
    let lines = log.lines().filter_map(|line| line.find("SPEED-").map(|at| &line[at..]));
    lines.filter(listed).flat_map(|line| [line.trim_end(), "\n"]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
[   12.345678] spark: started dukui-speed
[   98.000001] dukui-speed[31]: SPEED typing window 4501234 ns
[   98.000002] dukui-speed[31]: SPEED typing machine 5000000 ns
[   98.000003] dukui-speed[31]: SPEED-THREAD typing 3100200 ns 2 times dukui render 1
[   99.000000] dukui-speed[31]: SPEED memory_counter private 9012 KiB
[   99.000001] dukui-speed[31]: SPEED idle wakes 0 times
[  100.000000] dukui-speed[31]: SPEED-FAILED hover no button called Increment came
[  101.000000] dukui-speed[31]: SPEED-DONE 4 rows
";

    #[test]
    fn numbers_threads_and_failures_are_read_past_the_logs_own_words() {
        let said = Said::read(LOG);
        let number = |row: &str, name: &str, value, unit| Number {
            row: row.into(),
            name: name.into(),
            value,
            unit,
        };
        assert_eq!(
            said.numbers,
            [
                number("typing", "window", 4_501_234, Unit::Nanoseconds),
                number("typing", "machine", 5_000_000, Unit::Nanoseconds),
                number("memory_counter", "private", 9012, Unit::Kib),
                number("idle", "wakes", 0, Unit::Times),
            ]
        );
        let render = Thread {
            row: "typing".into(),
            value: 3_100_200,
            wakes: 2,
            name: "dukui render 1".into(),
        };
        assert_eq!(said.threads, [render]);
        assert_eq!(
            said.failures,
            [Failure { row: "hover".into(), why: "no button called Increment came".into() }]
        );
    }

    #[test]
    fn a_line_that_is_cut_or_has_another_unit_is_no_number() {
        let said = Said::read("SPEED typing window 45\nSPEED a b 1 parsecs\nSPEED a b -1 ns\n");
        assert_eq!(said, Said::default());
    }

    #[test]
    fn the_frames_are_the_lines_that_list_them() {
        let log = "[ 1.0] spark[1]: SPEED-FRAME typing frame window=1 number=2 \r\n\
                   [ 1.1] spark[1]: SPEED-OTHER typing 3 ns spark\r\n\
                   [ 1.2] spark[1]: SPEED-FAILED resize no edge\r\n";
        let listed = "SPEED-FRAME typing frame window=1 number=2\nSPEED-FAILED resize no edge\n";
        assert_eq!(frames(log), listed);
    }
}
