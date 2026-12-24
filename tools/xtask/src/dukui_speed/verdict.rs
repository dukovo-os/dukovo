// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The counts of a run against their budgets: the table a person reads,
//! and whether the gate holds.

use std::fmt::Write as _;

use super::budgets::{Budgets, PATH, Verdict, judge};
use super::said::{Number, Said, Thread, Unit};

/// How many of a row's threads the report names.
const THREADS: usize = 4;

/// The rows of `said` with a number over its limit, which run a second
/// time: the lower of two counts is the row's.
pub fn over(said: &Said, budgets: &Budgets) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    for number in &said.numbers {
        if judge(number, budgets.of(number), None) == Verdict::Over && !rows.contains(&number.row) {
            rows.push(number.row.clone());
        }
    }
    rows
}

/// Takes from `again`, a second run of some rows, each number that is lower
/// than in `said`. A row that failed in either run stays failed.
pub fn keep_lower(said: &mut Said, again: &Said) {
    for number in &mut said.numbers {
        let same = |other: &&Number| other.row == number.row && other.name == number.name;
        if let Some(other) = again.numbers.iter().find(same) {
            number.value = number.value.min(other.value);
        }
    }
    said.failures.extend(again.failures.iter().cloned());
}

/// Why the gate does not hold, a line each: rows that failed, counts over
/// their limits, budgets nothing was measured for when `whole` says that
/// every row ran, and numbers that have none. Empty when it holds.
pub fn broken(said: &Said, budgets: &Budgets, main: Option<&Budgets>, whole: bool) -> Vec<String> {
    let mut broken: Vec<String> = said
        .failures
        .iter()
        .map(|failure| format!("{} could not be measured: {}", failure.row, failure.why))
        .collect();
    for number in &said.numbers {
        let budget = budgets.of(number);
        match judge(number, budget, main.and_then(|main| main.of(number))) {
            Verdict::Over => broken.push(format!(
                "{} {}: {} {}, {} over its budget",
                number.row,
                number.name,
                number.value,
                number.unit,
                change(number.value, budget.unwrap_or_default(), number.unit)
            )),
            Verdict::New => {
                broken.push(format!("{} {} has no budget in {PATH}", number.row, number.name));
            }
            Verdict::Kept | Verdict::Under | Verdict::Drifted => {}
        }
    }
    if whole {
        let missing = budgets.without(&said.numbers);
        broken.extend(missing.iter().map(|name| format!("{name} was not measured")));
    }
    broken
}

/// The report, in Markdown: a table of every number that QEMU `qemu`
/// counted, what is worth a look, and which threads each row's time went to.
pub fn report(said: &Said, qemu: &str, budgets: &Budgets, main: Option<&Budgets>) -> String {
    let mut out = String::from("## What DukUI's apps cost\n\n");
    let _ = writeln!(
        out,
        "Counted by QEMU {qemu}: user and kernel instructions of a step, the same on any \
         machine. `window` is the app and the window server, with the desktop where a row \
         has one, whose part `desktop` is; `machine` is the whole machine.\n"
    );
    let _ = writeln!(out, "| Row | Number | Counted | Budget | Change | |");
    let _ = writeln!(out, "| --- | --- | ---: | ---: | ---: | --- |");
    for number in &said.numbers {
        let budget = budgets.of(number);
        let verdict = match judge(number, budget, main.and_then(|main| main.of(number))) {
            Verdict::Kept => "",
            Verdict::Under => "lower its budget",
            Verdict::Over => "**over**",
            Verdict::Drifted => "over since main, not by this change",
            Verdict::New => "new",
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} {} | {} | {} | {verdict} |",
            number.row,
            number.name,
            number.value,
            number.unit,
            budget.map_or_else(String::new, |budget| budget.to_string()),
            budget.map_or_else(String::new, |budget| change(number.value, budget, number.unit)),
        );
    }
    for failure in &said.failures {
        let _ = writeln!(out, "\n**{} could not be measured:** {}", failure.row, failure.why);
    }
    let mut rows: Vec<&str> = said.threads.iter().map(|thread| thread.row.as_str()).collect();
    rows.dedup();
    if !rows.is_empty() {
        let _ = writeln!(out, "\nThe threads that took the most of each step:\n");
    }
    for row in rows {
        let of_row = said.threads.iter().filter(|thread| thread.row == row).take(THREADS);
        let named: Vec<String> = of_row
            .map(|Thread { name, value, wakes, .. }| format!("{name} {value} in {wakes} wake-ups"))
            .collect();
        let _ = writeln!(out, "- {row}: {}", named.join(", "));
    }
    out
}

/// How far each number spread over `runs` of the same build, in Markdown:
/// its least count, its most, and the difference between them.
pub fn spread(runs: &[Said]) -> String {
    let mut out = String::from("| Row | Number | Least | Most | Spread |\n");
    let _ = writeln!(out, "| --- | --- | ---: | ---: | ---: |");
    let Some(first) = runs.first() else { return out };
    for number in &first.numbers {
        let same = |other: &&Number| other.row == number.row && other.name == number.name;
        let values: Vec<u64> = runs
            .iter()
            .filter_map(|run| run.numbers.iter().find(same).map(|other| other.value))
            .collect();
        let least = values.iter().copied().min().unwrap_or(number.value);
        let most = values.iter().copied().max().unwrap_or(number.value);
        let _ = writeln!(
            out,
            "| {} | {} | {least} | {most} | {} |",
            number.row,
            number.name,
            change(most, least, number.unit)
        );
    }
    let failures = runs.iter().flat_map(|run| &run.failures);
    for failure in failures {
        let _ = writeln!(out, "\n**{} could not be measured:** {}", failure.row, failure.why);
    }
    out
}

/// How far `value` is from `budget`, with its sign.
pub(super) fn change(value: u64, budget: u64, unit: Unit) -> String {
    let by = i128::from(value) - i128::from(budget);
    if unit == Unit::Times || budget == 0 {
        return format!("{by:+}");
    }
    // Tenths of a percent, away from nothing, so that a count over its
    // limit never reads as at it.
    let tenths = by * 1000;
    let budget = i128::from(budget);
    let rounded = (tenths.abs() + budget - 1) / budget;
    let sign = if by < 0 { '-' } else { '+' };
    format!("{sign}{}.{}%", rounded / 10, rounded % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(log: &str) -> Said {
        Said::read(log)
    }

    /// Budgets of typing 1,000,000 and idle no wake-up.
    fn budgets() -> Budgets {
        let mut budgets = Budgets::default();
        let log = "SPEED typing window 1000000 ns\nSPEED idle wakes 0 times\n";
        budgets.bless(&said(log).numbers, "8.2.2", None, true).unwrap();
        budgets
    }

    #[test]
    fn a_run_like_its_budgets_breaks_nothing() {
        let log = "SPEED typing window 1010000 ns\nSPEED idle wakes 0 times\n";
        assert_eq!(broken(&said(log), &budgets(), None, true), Vec::<String>::new());
        assert_eq!(over(&said(log), &budgets()), Vec::<String>::new());
    }

    #[test]
    fn each_way_to_break_the_gate_is_named() {
        let log = "SPEED typing window 1030000 ns\nSPEED hover window 5 ns\n\
                   SPEED-FAILED scroll the app drew no frame\n";
        assert_eq!(
            broken(&said(log), &budgets(), None, true),
            [
                "scroll could not be measured: the app drew no frame".to_owned(),
                "typing window: 1030000 instructions, +3.0% over its budget".to_owned(),
                format!("hover window has no budget in {PATH}"),
                "idle wakes was not measured".to_owned(),
            ]
        );
        assert_eq!(over(&said(log), &budgets()), ["typing"]);
        // A run of some rows misses none of the others.
        assert_eq!(broken(&said(log), &budgets(), None, false).len(), 3);
    }

    #[test]
    fn a_drift_of_mains_is_reported_and_breaks_nothing() {
        let mut main = budgets();
        main.bless(
            &said("SPEED typing window 1029000 ns\n").numbers,
            "8.2.2",
            Some("drift"),
            false,
        )
        .unwrap();
        let said = said("SPEED typing window 1030000 ns\nSPEED idle wakes 0 times\n");
        assert!(broken(&said, &budgets(), Some(&main), true).is_empty());
        assert!(report(&said, "8.2.2", &budgets(), Some(&main)).contains("over since main"));
        assert_eq!(broken(&said, &budgets(), None, true).len(), 1);
    }

    #[test]
    fn the_lower_of_two_runs_counts() {
        let mut first = said("SPEED typing window 1030000 ns\nSPEED idle wakes 0 times\n");
        keep_lower(&mut first, &said("SPEED typing window 1000500 ns\n"));
        assert!(broken(&first, &budgets(), None, true).is_empty());
        keep_lower(&mut first, &said("SPEED-FAILED typing the window is gone\n"));
        assert_eq!(broken(&first, &budgets(), None, true).len(), 1);
    }

    #[test]
    fn the_report_shows_the_change_and_the_threads() {
        let log = "SPEED typing window 970000 ns\nSPEED-THREAD typing 600000 ns 2 times render\n\
                   SPEED-THREAD typing 370000 ns 1 times speed-notes\n";
        let report = report(&said(log), "8.2.2", &budgets(), None);
        let row = "| typing | window | 970000 instructions | 1000000 | -3.0% | lower its budget |";
        assert!(report.contains(row), "{report}");
        let named = "- typing: render 600000 in 2 wake-ups, speed-notes 370000 in 1 wake-ups\n";
        assert!(report.contains(named), "{report}");
    }

    #[test]
    fn a_spread_is_from_the_least_count_to_the_most() {
        let runs = [1_000_000, 1_004_000, 1_002_000]
            .map(|count| said(&format!("SPEED typing window {count} ns\n")));
        let table = spread(&runs);
        assert!(table.ends_with("| typing | window | 1000000 | 1004000 | +0.4% |\n"), "{table}");
        assert_eq!(spread(&[]).lines().count(), 2);
    }

    #[test]
    fn a_change_is_never_shown_smaller_than_it_is() {
        let ns = Unit::Nanoseconds;
        assert_eq!(change(1_020_001, 1_000_000, ns), "+2.1%");
        assert_eq!(change(1_000_000, 1_000_000, ns), "+0.0%");
        assert_eq!(change(999_999, 1_000_000, ns), "-0.1%");
        assert_eq!(change(3, 0, Unit::Kib), "+3");
        assert_eq!(change(2, 1, Unit::Times), "+1");
    }
}
