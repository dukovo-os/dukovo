//! The pools spike for DukUI's design (sections 38.2 and 38.3, facts 8
//! and 23 of section 49): a prototype of the CPU pool, and measurements
//! of what the scheduler gives it, on Linux and on Radix.
//!
//! `dukui-spike-pools all` runs every row in about a minute and a half;
//! naming rows runs those alone. Each result is a line `SPIKE {json}`,
//! after one `machine` line, and the run ends with `SPIKE done`. Run it as
//! root and again as an ordinary user: the scheduler lets an ordinary
//! user only lower a thread's class (ADR 0074), which the rows show.
//!
//! Throwaway code: its report and the ADR it settles (1028) are what
//! land.

mod class;
mod cpuset;
mod frame;
mod inversion;
mod os;
mod pool;
mod queue;
mod report;
mod wake;
mod work;

use std::process::ExitCode;

/// Each row's name and what runs it, in the order `all` runs them.
const ROWS: &[(&str, fn())] = &[
    ("class-change", class::measure),
    ("cpu-set", cpuset::measure),
    ("frame", frame::measure),
    ("queue-order", queue::measure),
    ("inversion", inversion::measure),
    ("wake-latency", wake::measure),
];

fn main() -> ExitCode {
    let asked: Vec<String> = std::env::args().skip(1).collect();
    let known = |name: &String| name == "all" || ROWS.iter().any(|(row, _)| row == name);
    if asked.is_empty() || !asked.iter().all(known) {
        let names: Vec<&str> = ROWS.iter().map(|(name, _)| *name).collect();
        eprintln!("usage: dukui-spike-pools all | {}", names.join(" | "));
        return ExitCode::from(2);
    }
    let all = asked.iter().any(|name| name == "all");
    report::machine();
    for (name, row) in ROWS {
        if all || asked.iter().any(|asked| asked == name) {
            row();
        }
    }
    println!("SPIKE done");
    ExitCode::SUCCESS
}
