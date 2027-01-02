// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob bench --public`: Dukovo's speed against Linux in a virtual machine,
//! measured for dukovo.org's performance page (ADR 1001).
//!
//! The gate keeps each operation's fastest run, and measures again while
//! one is over, which suits catching a regression. A published number is
//! another thing: a reader expects the typical result, and a run measured
//! again because Radix lost it would make the page a choice of runs. So a
//! public measurement keeps every run whole, both sides of it, measures
//! no run again to win, and writes the samples themselves to a result
//! file; the page takes each side's median and range from them. What it
//! throws away is a run whose two sides ran at different clocks, which
//! says nothing of either system: the POSIX benchmarks time one dependent
//! add as they start (`cpu_cycle`) and as they end (`cpu_cycle_end`), and
//! each must agree between the sides within [`CLOCK_TOLERANCE`]. A run
//! that does not is named in the file with the reason and replaced.
//!
//! The file's format, `dukovo-performance/1`, is described in
//! `docs/performance/README.md`. The lab writes the same format for its
//! real machines, so the page reads one kind of file.

use serde::Serialize;

use crate::bench::{self, Measurement};
use crate::{Ctx, Result, VERSION, baseline};

/// How many runs a public measurement keeps unless told otherwise:
/// enough for a median that one slow run does not move.
pub(crate) const PUBLIC_RUNS: u32 = 9;

/// How far apart the two sides' times for one CPU cycle may be in a kept
/// run, as a share of the slower side's: 2%. Past it, the host ran one
/// side at another clock than the other, and their times compare clocks,
/// not systems.
pub(crate) const CLOCK_TOLERANCE: f64 = 0.02;

/// The row both sides print with the time of one dependent add on one
/// CPU as the POSIX benchmarks start: the clock the run's numbers were
/// taken at.
const CYCLE_ROW: &str = "cpu_cycle";

/// The same time as the POSIX benchmarks end, which shows whether the
/// clock held through the run.
const CYCLE_END_ROW: &str = "cpu_cycle_end";

/// The result file's format, as its `format` field names it.
pub(crate) const FORMAT: &str = "dukovo-performance/1";

/// One run's measurements, kept whole: Radix's, from every machine the
/// run booted, and Linux's in its virtual machine.
pub(crate) struct Run {
    pub(crate) radix: Vec<Measurement>,
    pub(crate) linux: Vec<Measurement>,
}

/// A run that was measured and not kept, and why.
#[derive(Serialize)]
pub(crate) struct Discarded {
    /// The run's number, counting every run measured, kept or not.
    pub(crate) run: u32,
    pub(crate) reason: String,
}

/// Why `run` cannot be kept, if it cannot: a side printed no time for a
/// CPU cycle at the start or the end of its POSIX benchmarks, or the two
/// sides' times at either are further apart than [`CLOCK_TOLERANCE`].
pub(crate) fn clock_mismatch(run: &Run) -> Option<String> {
    [(CYCLE_ROW, "as the benchmarks started"), (CYCLE_END_ROW, "as they ended")]
        .into_iter()
        .find_map(|(row, when)| {
            let cycle = |side: &[Measurement]| {
                side.iter().find(|m| m.name == row).map(|m| m.ns).filter(|&ns| ns > 0.0)
            };
            let (Some(dukovo), Some(linux)) = (cycle(&run.radix), cycle(&run.linux)) else {
                return Some(format!(
                    "a side printed no time for a CPU cycle {when}, so its clock is unknown"
                ));
            };
            let apart = (dukovo - linux).abs() / dukovo.max(linux);
            (apart > CLOCK_TOLERANCE).then(|| {
                format!(
                    "the clocks differed {when}: a CPU cycle took {dukovo:.3} ns on Dukovo and \
                     {linux:.3} ns on Linux, {:.1}% apart, more than the {:.0}% allowed",
                    apart * 100.0,
                    CLOCK_TOLERANCE * 100.0
                )
            })
        })
}

/// A result file, as `docs/performance/README.md` describes it.
#[derive(Serialize)]
struct ResultFile<'a> {
    format: &'static str,
    measured: String,
    machine: Machine,
    dukovo: Dukovo,
    linux: Linux,
    method: Method,
    clock: Clock,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<Source>,
    discarded: &'a [Discarded],
    rows: Vec<Row>,
}

/// Where the numbers came from, for a reader to see the run itself.
#[derive(Serialize)]
struct Source {
    /// The address of the CI run that measured them.
    ci_run: String,
}

#[derive(Serialize)]
struct Machine {
    label: &'static str,
    class: &'static str,
    cpu: String,
    cpus: u32,
    memory: &'static str,
}

#[derive(Serialize)]
struct Dukovo {
    version: &'static str,
    commit: String,
}

#[derive(Serialize)]
struct Linux {
    distribution: &'static str,
    kernel: &'static str,
    packages: Vec<Package>,
}

#[derive(Serialize)]
struct Package {
    name: String,
    sha256: &'static str,
}

#[derive(Serialize)]
struct Method {
    /// How many runs are kept, each of both sides.
    runs: usize,
    /// How the CPUs' speed was set: a virtual machine's host sets it.
    clock: &'static str,
    clock_tolerance: f64,
}

#[derive(Serialize)]
struct Clock {
    /// Each kept run's time for one CPU cycle on each side as its POSIX
    /// benchmarks started, in ns.
    dukovo_ns: Vec<f64>,
    linux_ns: Vec<f64>,
    /// The same as they ended.
    dukovo_end_ns: Vec<f64>,
    linux_end_ns: Vec<f64>,
}

#[derive(Serialize)]
struct Row {
    /// The row's name on Dukovo's side, as `ob bench` and the lab print it.
    name: &'static str,
    /// The name of Linux's operation, where it differs.
    #[serde(skip_serializing_if = "Option::is_none")]
    linux_name: Option<&'static str>,
    /// Each kept run's time, in ns, in run order.
    dukovo_ns: Vec<f64>,
    linux_ns: Vec<f64>,
}

/// Radix's side of a run.
fn radix(run: &Run) -> &[Measurement] {
    &run.radix
}

/// Linux's side of a run.
fn linux(run: &Run) -> &[Measurement] {
    &run.linux
}

/// Each kept run's time for `name` in `side`, in run order.
fn samples(runs: &[Run], name: &str, side: fn(&Run) -> &[Measurement]) -> Vec<f64> {
    runs.iter().filter_map(|run| side(run).iter().find(|m| m.name == name)).map(|m| m.ns).collect()
}

/// The result file of a public measurement in `ob bench`'s virtual
/// machines: the kept `runs`, the `discarded` ones, and every row that
/// both sides measured in at least one kept run.
pub(crate) fn vm_result(ctx: &Ctx, runs: &[Run], discarded: &[Discarded]) -> Result<String> {
    let Some(cpu) = bench::host_cpu_model() else {
        crate::bail!(
            "/proc/cpuinfo names no CPU model, and a public result names the CPU it ran on"
        );
    };
    let rows = bench::vm_pairs()
        .map(|(name, linux_name)| Row {
            name,
            linux_name: (linux_name != name).then_some(linux_name),
            dukovo_ns: samples(runs, name, radix),
            linux_ns: samples(runs, linux_name, linux),
        })
        .filter(|row| !row.dukovo_ns.is_empty() && !row.linux_ns.is_empty())
        .collect();
    let file = ResultFile {
        format: FORMAT,
        measured: today(),
        machine: Machine {
            label: "Cloud virtual machine",
            class: "vm",
            cpu: maker_name(&cpu),
            cpus: bench::VM_CPUS,
            memory: "1 GiB",
        },
        dukovo: Dukovo { version: VERSION, commit: bench::commit(ctx) },
        linux: Linux {
            distribution: baseline::DISTRIBUTION,
            kernel: baseline::RELEASE,
            packages: baseline::packages()
                .map(|(name, sha256)| Package { name: baseline::deb_name(name), sha256 })
                .collect(),
        },
        method: Method { runs: runs.len(), clock: "host", clock_tolerance: CLOCK_TOLERANCE },
        clock: Clock {
            dukovo_ns: samples(runs, CYCLE_ROW, radix),
            linux_ns: samples(runs, CYCLE_ROW, linux),
            dukovo_end_ns: samples(runs, CYCLE_END_ROW, radix),
            linux_end_ns: samples(runs, CYCLE_END_ROW, linux),
        },
        source: ci_run().map(|ci_run| Source { ci_run }),
        discarded,
        rows,
    };
    let mut text = serde_json::to_string_pretty(&file)
        .map_err(|err| crate::Error::new(format!("writing the result file: {err}")))?;
    text.push('\n');
    Ok(text)
}

/// The address of the GitHub Actions run this is, when it is one.
fn ci_run() -> Option<String> {
    ci_run_from(|name| std::env::var(name).ok())
}

/// The address of the GitHub Actions run whose variables `var` gives.
fn ci_run_from(var: impl Fn(&str) -> Option<String>) -> Option<String> {
    let var = |name| var(name).filter(|value| !value.is_empty());
    Some(format!(
        "{}/{}/actions/runs/{}",
        var("GITHUB_SERVER_URL")?,
        var("GITHUB_REPOSITORY")?,
        var("GITHUB_RUN_ID")?
    ))
}

/// A CPU's model as its maker names it, from the name `/proc/cpuinfo`
/// gives: without the trademark marks, the word "CPU", the clock Intel's
/// older names end with, or what AMD's add after the model (graphics,
/// cores). "Intel(R) Core(TM) i5-6500 CPU @ 3.20GHz" is "Intel Core
/// i5-6500", the way the lab's machines are named.
fn maker_name(model: &str) -> String {
    let unmarked = ["(R)", "(r)", "(TM)", "(tm)"]
        .iter()
        .fold(model.to_string(), |name, mark| name.replace(mark, ""));
    let before_clock = unmarked.split(" @ ").next().unwrap_or_default();
    let words: Vec<&str> = before_clock.split_whitespace().filter(|word| *word != "CPU").collect();
    let end = words
        .iter()
        .position(|word| matches!(*word, "with" | "w/" | "Processor") || word.ends_with("-Core"))
        .unwrap_or(words.len());
    if end == 0 { model.trim().to_string() } else { words[..end].join(" ") }
}

/// Today's date in UTC, as YYYY-MM-DD.
pub(crate) fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (year, month, day) = crate::image::civil(secs / 86_400);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured(name: &str, ns: f64) -> Measurement {
        Measurement { name: name.into(), ns, iterations: 1 }
    }

    /// A run whose clocks held: each side's time for a cycle is the same
    /// as its benchmarks start and end.
    fn run(dukovo_cycle: f64, linux_cycle: f64, fork: (f64, f64)) -> Run {
        let side = |cycle, fork| {
            vec![
                measured(CYCLE_ROW, cycle),
                measured("posix_fork_wait", fork),
                measured(CYCLE_END_ROW, cycle),
            ]
        };
        Run { radix: side(dukovo_cycle, fork.0), linux: side(linux_cycle, fork.1) }
    }

    #[test]
    fn a_run_at_matching_clocks_is_kept() {
        assert_eq!(clock_mismatch(&run(0.400, 0.405, (1.0, 1.0))), None);
        // 1.8% of the slower side is within the tolerance.
        assert_eq!(clock_mismatch(&run(0.491, 0.500, (1.0, 1.0))), None);
    }

    #[test]
    fn a_run_at_different_clocks_is_not() {
        // A November lab run: Linux at 0.40 ns a cycle, Dukovo at 0.58.
        let why = clock_mismatch(&run(0.58, 0.40, (1.0, 1.0))).unwrap();
        assert!(why.contains("started: a CPU cycle took 0.580 ns on Dukovo and 0.400 ns"), "{why}");
        assert!(why.contains("31.0% apart"), "{why}");
    }

    #[test]
    fn a_run_whose_clock_moved_before_it_ended_is_not() {
        let mut slowed = run(0.4, 0.4, (1.0, 1.0));
        slowed.linux.last_mut().unwrap().ns = 0.5;
        let why = clock_mismatch(&slowed).unwrap();
        assert!(why.contains("differed as they ended"), "{why}");
        slowed.linux.pop();
        let why = clock_mismatch(&slowed).unwrap();
        assert!(why.contains("no time for a CPU cycle as they ended"), "{why}");
    }

    #[test]
    fn a_run_with_no_clock_on_a_side_is_not_kept() {
        let mut no_clock = run(0.4, 0.4, (1.0, 1.0));
        no_clock.linux.retain(|m| m.name != CYCLE_ROW);
        assert!(clock_mismatch(&no_clock).is_some());
        let zero = run(0.0, 0.4, (1.0, 1.0));
        assert!(clock_mismatch(&zero).is_some());
    }

    #[test]
    fn samples_keep_run_order_and_skip_runs_without_the_row() {
        let mut runs = vec![run(0.4, 0.4, (30.0, 40.0)), run(0.4, 0.4, (10.0, 20.0))];
        runs.push(Run { radix: vec![measured(CYCLE_ROW, 0.4)], linux: vec![] });
        assert_eq!(samples(&runs, "posix_fork_wait", radix), [30.0, 10.0]);
        assert_eq!(samples(&runs, "posix_fork_wait", linux), [40.0, 20.0]);
    }

    #[test]
    fn a_cpu_is_named_as_its_maker_names_it() {
        let cases = [
            ("Intel(R) Core(TM) i5-6500 CPU @ 3.20GHz", "Intel Core i5-6500"),
            ("Intel(R) Xeon(R) 6975P-C", "Intel Xeon 6975P-C"),
            ("Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz", "Intel Xeon E5-2680 v4"),
            ("13th Gen Intel(R) Core(TM) i9-13900K", "13th Gen Intel Core i9-13900K"),
            ("AMD EPYC 7763 64-Core Processor", "AMD EPYC 7763"),
            ("AMD Ryzen 5 PRO 5650GE with Radeon Graphics", "AMD Ryzen 5 PRO 5650GE"),
            ("AMD Ryzen 7 7840U w/ Radeon  780M Graphics", "AMD Ryzen 7 7840U"),
            ("Processor", "Processor"),
        ];
        for (model, name) in cases {
            assert_eq!(maker_name(model), name, "{model}");
        }
    }

    #[test]
    fn a_ci_runs_file_gives_the_runs_address_and_another_none() {
        let github = |name: &str| match name {
            "GITHUB_SERVER_URL" => Some("https://github.com".to_string()),
            "GITHUB_REPOSITORY" => Some("dukovo-os/dukovo".to_string()),
            "GITHUB_RUN_ID" => Some("1234".to_string()),
            _ => None,
        };
        assert_eq!(
            ci_run_from(github).as_deref(),
            Some("https://github.com/dukovo-os/dukovo/actions/runs/1234")
        );
        assert_eq!(ci_run_from(|name| github(name).filter(|_| name != "GITHUB_RUN_ID")), None);
        assert_eq!(ci_run_from(|_| Some(String::new())), None);
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "Dukovo is measured against Linux on Linux")]
    fn the_result_file_names_the_pinned_linux_and_every_row_both_sides_measured() {
        let ctx = Ctx::load(false).unwrap();
        let runs = vec![run(0.4, 0.4, (30.0, 40.0)), run(0.4, 0.401, (31.0, 41.0))];
        let discarded = [Discarded { run: 2, reason: "the clocks differed".into() }];
        let text = vm_result(&ctx, &runs, &discarded).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["format"], FORMAT);
        assert_eq!(json["linux"]["distribution"], "Ubuntu 26.04 LTS");
        assert_eq!(json["linux"]["kernel"], baseline::RELEASE);
        assert_eq!(json["linux"]["packages"].as_array().unwrap().len(), 2);
        assert_eq!(json["method"]["runs"], 2);
        assert_eq!(json["discarded"][0]["run"], 2);
        assert_eq!(json["clock"]["linux_ns"], serde_json::json!([0.4, 0.401]));
        assert_eq!(json["clock"]["linux_end_ns"], serde_json::json!([0.4, 0.401]));
        let rows = json["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "only the row both sides measured: {rows:?}");
        assert_eq!(rows[0]["name"], "posix_fork_wait");
        assert!(rows[0].get("linux_name").is_none());
        assert_eq!(rows[0]["dukovo_ns"], serde_json::json!([30.0, 31.0]));
        assert_eq!(rows[0]["linux_ns"], serde_json::json!([40.0, 41.0]));
        let date = json["measured"].as_str().unwrap();
        assert!(date.len() == 10 && date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-');
    }
}
