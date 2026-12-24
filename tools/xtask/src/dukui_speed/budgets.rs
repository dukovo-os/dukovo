// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `userspace/programs/dukui/dukui-speed/budgets.toml`: what each row of
//! DukUI's speed may cost.
//!
//! The counts are in the tree, and a change is held to them and not to the
//! build before it: ten changes that each cost a little under the limit
//! would pass one after another otherwise. To raise one is a line in a
//! review, with its reason beside it. `ob bench --dukui --bless` writes the
//! file whole, so that two changes to it merge by blessing again.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::said::Number;

/// The file, in the tree.
pub const PATH: &str = "userspace/programs/dukui/dukui-speed/budgets.toml";

/// How far over its budget a count of instructions, of memory or of bytes
/// may be, in parts of a thousand: more than two boots differ by.
const LIMIT: u64 = 20;

/// The row of the two clocks and its limit. Whether their ticks are shown in
/// one refresh or in two depends on where in a refresh the second begins,
/// which each boot sets anew: builds alike in cost differ by 6 percent either
/// way. One more wake-up of a clock at each tick is 12 percent.
const CLOCKS: (&str, u64) = ("clocks", 100);

/// The share of a change's own, against main's newest counts, from which a
/// row over its budget is the change's and not main's, in the same parts.
const OWN: u64 = 5;

/// The file's first lines.
const HEAD: &str = "\
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# What each row of DukUI's speed costs (ADR 1050). `ob bench --dukui --gate`
# fails when a count is more than 2 percent over the one here (10 percent for
# the row `clocks`), which one wake-up over none is. `window` is what the app,
# the window server and the row's desktop, if it has one, take for a step,
# `desktop` the desktop's part of it and `machine` what the whole machine does,
# all in instructions; memory is in KiB, `program` and `read` are in bytes and
# `wakes` are times.
#
# `ob bench --dukui --bless --why TEXT` writes this file. Do not edit it by
# hand, and settle a conflict in it by blessing again.
";

/// What one row may cost.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    /// Why a count of it was last raised.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Each number's count.
    #[serde(default)]
    pub counted: BTreeMap<String, u64>,
}

/// The whole file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budgets {
    /// The version of QEMU the counts were made with, whose processor
    /// model decides which code a program takes.
    pub qemu: String,
    /// The rows, by name.
    #[serde(default)]
    pub rows: BTreeMap<String, Row>,
}

/// What a number is against its budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Near its budget.
    Kept,
    /// So far below it that the budget is one to lower.
    Under,
    /// Over its limit.
    Over,
    /// Over its limit, and main's newest count is too: this change's own
    /// share is small.
    Drifted,
    /// It has no budget.
    New,
}

impl Budgets {
    /// Reads the file's `text`.
    ///
    /// # Errors
    ///
    /// When it is not what [`Budgets::render`] writes.
    pub fn parse(text: &str) -> Result<Budgets, String> {
        toml::from_str(text).map_err(|why| format!("{PATH}: {why}"))
    }

    /// The count of `number`, if it has one.
    pub fn of(&self, number: &Number) -> Option<u64> {
        self.rows.get(&number.row)?.counted.get(&number.name).copied()
    }

    /// The budgets that none of `numbers` was measured for, as `ROW NAME`.
    pub fn without(&self, numbers: &[Number]) -> Vec<String> {
        let measured =
            |row: &str, name: &str| numbers.iter().any(|n| n.row == row && n.name == name);
        let all = self.rows.iter().flat_map(|(row, budget)| {
            budget.counted.keys().map(move |name| (row.as_str(), name.as_str()))
        });
        let without = all.filter(|(row, name)| !measured(row, name));
        without.map(|(row, name)| format!("{row} {name}")).collect()
    }

    /// Takes `numbers` as the budgets of their rows, made with `qemu`. A
    /// row's other numbers go; rows not measured stay, unless `whole` says
    /// that these are all there are.
    ///
    /// # Errors
    ///
    /// When a count is raised over its limit and `why` does not say what
    /// for: the counts raised.
    pub fn bless(
        &mut self,
        numbers: &[Number],
        qemu: &str,
        why: Option<&str>,
        whole: bool,
    ) -> Result<(), String> {
        let raised: Vec<&Number> = numbers
            .iter()
            .filter(|number| judge(number, self.of(number), None) == Verdict::Over)
            .collect();
        if why.is_none() && !raised.is_empty() {
            let names: Vec<String> =
                raised.iter().map(|number| format!("{} {}", number.row, number.name)).collect();
            return Err(format!(
                "{} cost more than their budgets: say what for with --why TEXT",
                names.join(", ")
            ));
        }
        let mut rows: BTreeMap<String, Row> = BTreeMap::new();
        for number in numbers {
            let row = rows.entry(number.row.clone()).or_default();
            row.counted.insert(number.name.clone(), number.value);
        }
        for (name, row) in &mut rows {
            let is_raised = raised.iter().any(|number| number.row == *name);
            row.why = if is_raised {
                why.map(String::from)
            } else {
                self.rows.get(name).and_then(|before| before.why.clone())
            };
        }
        if !whole {
            for (name, row) in &self.rows {
                rows.entry(name.clone()).or_insert_with(|| row.clone());
            }
        }
        *self = Budgets { qemu: qemu.into(), rows };
        Ok(())
    }

    /// The file's text.
    pub fn render(&self) -> String {
        let mut out = String::from(HEAD);
        let _ = writeln!(out, "\nqemu = {}", quoted(&self.qemu));
        for (name, row) in &self.rows {
            let _ = writeln!(out, "\n[rows.{name}]");
            if let Some(why) = &row.why {
                let _ = writeln!(out, "why = {}", quoted(why));
            }
            let _ = writeln!(out, "[rows.{name}.counted]");
            for (number, count) in &row.counted {
                let _ = writeln!(out, "{number} = {}", grouped(*count));
            }
        }
        out
    }
}

/// What `number` is against `budget`, its count in the tree, and `main`,
/// what main's newest build counted, where that is known.
pub fn judge(number: &Number, budget: Option<u64>, main: Option<u64>) -> Verdict {
    let Some(budget) = budget else { return Verdict::New };
    let over = |count: u64, parts: u64| above(number.value, count, parts);
    let limit = if number.row == CLOCKS.0 { CLOCKS.1 } else { LIMIT };
    if over(budget, limit) {
        if main.is_some_and(|main| !over(main, OWN)) { Verdict::Drifted } else { Verdict::Over }
    } else if above(budget, number.value, limit) {
        Verdict::Under
    } else {
        Verdict::Kept
    }
}

/// Whether `value` is more than `parts` thousandths above `base`. Of a
/// small number of wake-ups, as the none of an app at rest, that is one.
fn above(value: u64, base: u64, parts: u64) -> bool {
    u128::from(value) * 1000 > u128::from(base) * u128::from(1000 + parts)
}

/// `text` as a TOML string of one line.
fn quoted(text: &str) -> String {
    toml::Value::String(text.replace('\n', " ")).to_string()
}

/// `count` with its digits in threes, as TOML reads them.
fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('_');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dukui_speed::said::Unit;

    fn number(row: &str, name: &str, value: u64, unit: Unit) -> Number {
        Number { row: row.into(), name: name.into(), value, unit }
    }

    fn count(value: u64) -> Number {
        number("typing", "window", value, Unit::Nanoseconds)
    }

    #[test]
    fn a_count_is_over_from_two_percent_above_its_budget() {
        let judged = |value| judge(&count(value), Some(1_000_000), None);
        assert_eq!(judged(1_020_000), Verdict::Kept);
        assert_eq!(judged(1_020_001), Verdict::Over);
        assert_eq!(judged(980_400), Verdict::Kept);
        assert_eq!(judged(980_000), Verdict::Under);
        assert_eq!(judge(&count(5), None, None), Verdict::New);
    }

    #[test]
    fn two_clocks_may_be_further_over() {
        let wakes = |row, value| number(row, "wakes", value, Unit::Times);
        assert_eq!(judge(&wakes("clocks", 1100), Some(1000), None), Verdict::Kept);
        assert_eq!(judge(&wakes("clocks", 1101), Some(1000), None), Verdict::Over);
        assert_eq!(judge(&wakes("hidden", 1021), Some(1000), None), Verdict::Over);
    }

    #[test]
    fn one_wake_up_of_an_app_at_rest_is_over() {
        let wakes = |value| number("idle", "wakes", value, Unit::Times);
        assert_eq!(judge(&wakes(0), Some(0), None), Verdict::Kept);
        assert_eq!(judge(&wakes(1), Some(0), None), Verdict::Over);
        assert_eq!(judge(&wakes(1), Some(0), Some(1)), Verdict::Drifted);
        assert_eq!(judge(&wakes(2), Some(0), Some(1)), Verdict::Over);
    }

    #[test]
    fn mains_drift_is_not_the_changes() {
        let judged = |value, main| judge(&count(value), Some(1_000_000), Some(main));
        // Main had come to 1.8 percent; the change adds 0.4.
        assert_eq!(judged(1_022_000, 1_018_000), Verdict::Drifted);
        // The change adds 0.6.
        assert_eq!(judged(1_024_200, 1_018_000), Verdict::Over);
        // Main is where the budget is: the change alone is over.
        assert_eq!(judged(1_030_000, 1_000_000), Verdict::Over);
        // A change within the budget is kept, wherever main is.
        assert_eq!(judged(1_010_000, 990_000), Verdict::Kept);
    }

    #[test]
    fn ten_small_raises_do_not_pass_one_after_another() {
        // Each change costs 1 percent more than main did after the one
        // before it, and main's counts follow. The budget does not move, so
        // the third is over.
        let mut main = 1_000_000;
        let verdicts: Vec<Verdict> = (0..4)
            .map(|_| {
                main += main / 100;
                judge(&count(main), Some(1_000_000), Some(main - main / 101))
            })
            .collect();
        assert_eq!(verdicts, [Verdict::Kept, Verdict::Over, Verdict::Over, Verdict::Over]);
    }

    #[test]
    fn the_file_reads_back_as_it_was_written() {
        let mut budgets = Budgets::default();
        let numbers = [count(4_501_234), number("idle", "wakes", 0, Unit::Times)];
        budgets.bless(&numbers, "8.2.2", None, true).unwrap();
        budgets.rows.get_mut("idle").unwrap().why = Some("a \"clock\"\nticks".into());
        let text = budgets.render();
        assert!(text.contains("[rows.typing.counted]\nwindow = 4_501_234\n"), "{text}");
        let read = Budgets::parse(&text).unwrap();
        assert_eq!(read.rows["typing"], budgets.rows["typing"]);
        assert_eq!(read.rows["idle"].why.as_deref(), Some("a \"clock\" ticks"));
        assert_eq!(Budgets::parse(&read.render()).unwrap(), read);
        assert!(Budgets::parse("qemu = \"8\"\nspeed = 1\n").is_err());
    }

    #[test]
    fn a_raise_needs_a_reason_and_keeps_it() {
        let mut budgets = Budgets::default();
        budgets.bless(&[count(1_000_000)], "8.2.2", None, true).unwrap();
        let before = budgets.clone();
        let refused = budgets.bless(&[count(1_100_000)], "8.2.2", None, true).unwrap_err();
        assert!(refused.starts_with("typing window cost more"), "{refused}");
        assert_eq!(budgets, before);
        budgets.bless(&[count(1_100_000)], "8.2.2", Some("a spell checker"), true).unwrap();
        assert_eq!(budgets.rows["typing"].why.as_deref(), Some("a spell checker"));
        // Lower counts need none, and the last reason stays with the row.
        budgets.bless(&[count(1_050_000)], "8.2.2", None, true).unwrap();
        assert_eq!(budgets.of(&count(0)), Some(1_050_000));
        assert_eq!(budgets.rows["typing"].why.as_deref(), Some("a spell checker"));
    }

    #[test]
    fn rows_that_were_not_measured_stay_unless_all_were() {
        let mut budgets = Budgets::default();
        let idle = number("idle", "wakes", 0, Unit::Times);
        budgets.bless(&[count(10), idle.clone()], "8.2.2", None, true).unwrap();
        assert_eq!(budgets.without(&[count(10)]), ["idle wakes"]);
        let mut part = budgets.clone();
        part.bless(&[count(9)], "8.2.2", None, false).unwrap();
        assert_eq!(part.of(&idle), Some(0));
        budgets.bless(&[count(9)], "8.2.2", None, true).unwrap();
        assert_eq!(budgets.of(&idle), None);
    }

    #[test]
    fn digits_are_in_threes() {
        assert_eq!(
            [0, 999, 1_000, 12_345, 1_234_567].map(grouped),
            ["0", "999", "1_000", "12_345", "1_234_567"]
        );
    }
}
