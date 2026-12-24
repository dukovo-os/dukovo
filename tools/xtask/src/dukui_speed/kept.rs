// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob bench --dukui --keep LABEL LOG...`: keeps what the rows took on a
//! real machine of the lab, with the same rows of the other toolkits, in
//! the tree. `ob bench --dukui --since TAG` then says how each number moved
//! since that release.
//!
//! There is one file for each machine, `docs/dukui/speed/LABEL.json`, as
//! `docs/dukui/speed/README.md` describes it. A release's numbers are those
//! its tag has.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::said::{Said, Unit};
use super::{timed, verdict};
use crate::process::step;
use crate::{Context, Ctx, Result, VERSION, bench, performance};

/// Where the files are, from the tree's root.
pub(super) const FOLDER: &str = "docs/dukui/speed";

/// The files' format, as their `format` field names it.
const FORMAT: &str = "dukovo-dukui-speed/1";

/// What the rows took on one machine.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Kept {
    format: String,
    /// The day the numbers were kept, `YYYY-MM-DD` in UTC.
    measured: String,
    /// Dukovo's version, and the commit it was built from.
    version: String,
    commit: String,
    /// Each row's numbers by their names. Another toolkit's row ends with
    /// its name, as in `typing.gtk`.
    rows: BTreeMap<String, BTreeMap<String, Timed>>,
    /// The rows that a run could not measure, each with why.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    failed: BTreeMap<String, Vec<String>>,
}

/// One number of a row.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Timed {
    unit: Unit,
    /// What each run said, in the order of the runs.
    runs: Vec<u64>,
}

impl Timed {
    /// The run in the middle, or halfway between the two that are.
    fn median(&self) -> Option<u64> {
        let mut runs = self.runs.clone();
        runs.sort_unstable();
        let upper = *runs.get(runs.len() / 2)?;
        let lower = *runs.get(runs.len().checked_sub(1)? / 2)?;
        Some(lower.midpoint(upper))
    }
}

/// Keeps the numbers of `logs`, each a run on the machine `label`, in place
/// of those the tree has of it. They are said to be of the version and the
/// commit that are checked out, so that must be what the runs measured.
///
/// # Errors
///
/// If `label` is no file's name, a log has no number of any row, or a file
/// cannot be read or written.
pub fn command(ctx: &Ctx, label: &str, logs: &[String]) -> Result<()> {
    let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    if label.is_empty() || !label.bytes().all(plain) {
        crate::bail!(
            "`{label}` is no machine's label, which has lowercase letters, digits and hyphens, \
             as `office-desktop`"
        );
    }
    let mut said = Vec::new();
    for log in logs {
        let bytes = std::fs::read(log).context(|| format!("reading {log}"))?;
        let run = Said::read(&String::from_utf8_lossy(&bytes));
        if run.numbers.is_empty() {
            crate::bail!("{log} has no number of any row");
        }
        said.push(run);
    }
    let mut kept = Kept {
        format: FORMAT.into(),
        measured: performance::today(),
        version: VERSION.into(),
        commit: bench::commit(ctx),
        rows: BTreeMap::new(),
        failed: BTreeMap::new(),
    };
    kept.add(said)?;
    let mut text = serde_json::to_string_pretty(&kept)
        .map_err(|why| crate::Error::new(format!("writing the numbers: {why}")))?;
    text.push('\n');
    let folder = ctx.root.join(FOLDER);
    std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
    let path = folder.join(format!("{label}.json"));
    std::fs::write(&path, text).context(|| format!("writing {}", path.display()))?;
    step(&format!("The numbers of {} rows are in {}", kept.rows.len(), ctx.display(&path)));
    Ok(())
}

impl Kept {
    /// Adds what was said in each run.
    fn add(&mut self, said: Vec<Said>) -> Result<()> {
        for run in said {
            for number in run.numbers {
                let row = self.rows.entry(number.row.clone()).or_default();
                let timed = row
                    .entry(number.name.clone())
                    .or_insert_with(|| Timed { unit: number.unit, runs: Vec::new() });
                if timed.unit != number.unit {
                    crate::bail!("{} {} has another unit in a later run", number.row, number.name);
                }
                timed.runs.push(number.value);
            }
            for failure in run.failures {
                self.failed.entry(failure.row).or_default().push(failure.why);
            }
        }
        Ok(())
    }

    /// The number `name` of `row`: its median and unit.
    fn number(&self, row: &str, name: &str) -> Option<(u64, Unit)> {
        let timed = self.rows.get(row)?.get(name)?;
        Some((timed.median()?, timed.unit))
    }

    /// The least that another toolkit's app took for the number `name` of
    /// `row`, counted in `unit`, and the toolkit. How many steps had an
    /// answer or none is of the measuring, and least of it is not best.
    fn best_other(&self, row: &str, name: &str, unit: Unit) -> Option<(u64, &str)> {
        if unit == Unit::Times && name != "wakes" {
            return None;
        }
        let others = self.rows.keys().filter_map(|other| {
            let toolkit = other.strip_prefix(row)?.strip_prefix('.')?;
            let (value, of) = self.number(other, name)?;
            (of == unit).then_some((value, toolkit))
        });
        others.min()
    }
}

/// The files of the folder, each by its machine's label. `read` gives the
/// text of the file with a name.
pub(super) fn files(
    names: impl IntoIterator<Item = String>,
    read: impl Fn(&str) -> Result<String>,
) -> Result<BTreeMap<String, Kept>> {
    let mut files = BTreeMap::new();
    for name in names {
        let Some(label) = name.strip_suffix(".json") else { continue };
        let kept: Kept = serde_json::from_str(&read(&name)?)
            .map_err(|why| crate::Error::new(format!("{FOLDER}/{name}: {why}")))?;
        if kept.format != FORMAT {
            crate::bail!("{FOLDER}/{name} is in the format `{}`, not `{FORMAT}`", kept.format);
        }
        files.insert(label.to_owned(), kept);
    }
    Ok(files)
}

/// The files the tree has.
pub(super) fn in_tree(ctx: &Ctx) -> Result<BTreeMap<String, Kept>> {
    let folder: PathBuf = ctx.root.join(FOLDER);
    let entries = std::fs::read_dir(&folder).context(|| format!("reading {}", folder.display()))?;
    let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    files(names, |name| {
        let path = folder.join(name);
        std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))
    })
}

/// How each number of DukUI's rows moved since `tag`, a table for each
/// machine the tree has numbers of. `then` are the files the tag has.
pub(super) fn moved(
    tag: &str,
    then: &BTreeMap<String, Kept>,
    now: &BTreeMap<String, Kept>,
) -> String {
    let mut out = String::new();
    for (label, now) in now {
        let _ = writeln!(out, "\n## What the rows take on the lab's {label}\n");
        let before = then.get(label);
        if before.is_none() {
            let _ = writeln!(out, "{tag} has no numbers of it.\n");
        }
        let _ = writeln!(
            out,
            "| Row | Number | {tag} | {}, {} | Change | Least of the other toolkits |",
            now.version, now.measured
        );
        let _ = writeln!(out, "| --- | --- | ---: | ---: | ---: | ---: |");
        for (row, numbers) in now.rows.iter().filter(|(row, _)| !row.contains('.')) {
            for (name, timed) in numbers {
                let Some(value) = timed.median() else { continue };
                let unit = timed.unit;
                let old = before
                    .and_then(|before| before.number(row, name))
                    .and_then(|(old, of)| (of == unit).then_some(old));
                let change = old.map_or_else(String::new, |old| verdict::change(value, old, unit));
                let old = old.map_or_else(|| "-".into(), |old| timed::amount(old, unit));
                let other = now.best_other(row, name, unit).map_or_else(
                    || "-".into(),
                    |(value, toolkit)| format!("{} ({toolkit})", timed::amount(value, unit)),
                );
                let _ = writeln!(
                    out,
                    "| {row} | {name} | {old} | {} | {change} | {other} |",
                    timed::amount(value, unit)
                );
            }
        }
        for (row, reasons) in &now.failed {
            let _ = writeln!(out, "\n**{row} could not be measured:** {}", reasons.join("; "));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(logs: &[&str]) -> Kept {
        let mut kept = Kept {
            format: FORMAT.into(),
            measured: "2026-12-28".into(),
            version: "1.4.0".into(),
            commit: "0123456789ab".into(),
            rows: BTreeMap::new(),
            failed: BTreeMap::new(),
        };
        kept.add(logs.iter().map(|log| Said::read(log)).collect()).unwrap();
        kept
    }

    fn one(kept: Kept) -> BTreeMap<String, Kept> {
        BTreeMap::from([("office-desktop".to_owned(), kept)])
    }

    #[test]
    fn a_machines_file_has_every_run_and_is_read_back_as_written() {
        let kept = kept(&[
            "SPEED typing wire_median 3000000 ns\nSPEED idle wakes 0 times\n",
            "SPEED typing wire_median 2000000 ns\nSPEED-FAILED scroll the app is gone\n",
        ]);
        assert_eq!(kept.rows["typing"]["wire_median"].runs, [3_000_000, 2_000_000]);
        assert_eq!(kept.failed["scroll"], ["the app is gone"]);
        let text = serde_json::to_string_pretty(&kept).unwrap();
        assert!(text.contains("\"unit\": \"ns\""), "{text}");
        let names = ["README.md".to_owned(), "office-desktop.json".to_owned()];
        assert_eq!(files(names.clone(), |_| Ok(text.clone())).unwrap(), one(kept));
        let later = text.replace(FORMAT, "dukovo-dukui-speed/2");
        let why = files(names, |_| Ok(later.clone())).unwrap_err().to_string();
        assert!(why.contains("office-desktop.json is in the format"), "{why}");
    }

    #[test]
    fn a_median_is_the_run_in_the_middle() {
        let median = |runs: &[u64]| Timed { unit: Unit::Times, runs: runs.into() }.median();
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[7]), Some(7));
        assert_eq!(median(&[9, 1]), Some(5));
        assert_eq!(median(&[9, 1, 2]), Some(2));
    }

    #[test]
    fn a_number_stands_beside_the_releases_and_the_best_of_the_others() {
        let then = one(kept(&["SPEED typing wire_median 4000000 ns\n"]));
        let now = one(kept(&["SPEED typing wire_median 3000000 ns\n\
                              SPEED typing.gtk wire_median 9000000 ns\n\
                              SPEED typing.qt wire_median 2500000 ns\n\
                              SPEED typing_end.qt wire_median 1 ns\n\
                              SPEED idle wakes 0 times\n\
                              SPEED idle.gtk wakes 4 times\n\
                              SPEED typing answered 200 times\n\
                              SPEED typing.qt answered 200 times\n\
                              SPEED-FAILED scroll the app is gone\n"]));
        let table = "\n## What the rows take on the lab's office-desktop\n\n\
             | Row | Number | v1.3.0 | 1.4.0, 2026-12-28 | Change | Least of the other toolkits |\n\
             | --- | --- | ---: | ---: | ---: | ---: |\n\
             | idle | wakes | - | 0 |  | 4 (gtk) |\n\
             | typing | answered | - | 200 |  | - |\n\
             | typing | wire_median | 4.00 ms | 3.00 ms | -25.0% | 2.50 ms (qt) |\n\
             \n**scroll could not be measured:** the app is gone\n";
        assert_eq!(moved("v1.3.0", &then, &now), table);
        let first = moved("v1.3.0", &BTreeMap::new(), &now);
        assert!(first.contains("\nv1.3.0 has no numbers of it.\n"), "{first}");
        assert!(first.contains("| typing | wire_median | - | 3.00 ms |  | 2.50 ms (qt) |"));
    }

    #[test]
    fn two_runs_that_count_other_things_are_not_one_number() {
        let mut kept = kept(&["SPEED memory private 9012 KiB\n"]);
        let why = kept.add(vec![Said::read("SPEED memory private 9012 bytes\n")]).unwrap_err();
        assert!(why.to_string().contains("memory private has another unit"), "{why}");
    }
}
