// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hardware processors`: each processor with its cores, speed, microcode,
//! memory, temperature, rated power and the errors it corrected in the
//! last 30 days. Processors are numbered from 1 in the order of the
//! kernel's package ids, as a server's case labels them.
//!
//! Everything read is open to everyone: the energy counter, which is not,
//! is left to metricsd(8), and only the history's name is given here. Where
//! to look when it is wrong: `/kernel/devices/system/cpu/cpu0/topology`,
//! `/kernel/class/hwmon`, `/kernel/class/powercap` and
//! `/system/state/metrics/errors-by-day.json`.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};

use serde::Serialize;

use super::topology::{Package, Topology};
use crate::admin_about::Sources;
use crate::args::Args;
use crate::lscpu::{self, Summary};
use crate::metricsd::ledger::{self, Ledger};
use crate::metricsd::sample::temperature_series;
use crate::sensors::{self, Kind};
use crate::util::{self, Fail, fail};
use crate::{dukofetch, proc};

/// The days the errors are summed over.
const DAYS: i64 = 30;

/// The errors of a processor since `since`, over the last [`DAYS`] days.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Errors {
    since: String,
    days: i64,
    corrected: u64,
    uncorrected: u64,
}

/// The names of the processor's series in the history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Series {
    #[serde(rename = "use")]
    used: String,
    power: Option<String>,
    temperature: Option<String>,
}

/// One processor.
#[derive(Debug, PartialEq, Serialize)]
struct Processor {
    processor: usize,
    package: u32,
    model: Option<String>,
    cores: usize,
    threads: usize,
    base_mhz: Option<u32>,
    max_mhz: Option<u32>,
    /// The mean of its CPUs' speed now.
    mhz: Option<u64>,
    microcode: Option<String>,
    nodes: Vec<u32>,
    memory_bytes: u64,
    celsius: Option<f64>,
    limit_celsius: Option<f64>,
    rated_watts: Option<f64>,
    errors: Option<Errors>,
    series: Series,
}

/// What `hardware processors --json` says.
#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Processors {
    format: u32,
    processors: Vec<Processor>,
}

/// A temperature sensor of a processor.
struct Temperature {
    celsius: Option<f64>,
    limit: Option<f64>,
    series: String,
}

/// The sensor of the package `id`, the `at`th: Intel's `Package id N`, else
/// the control temperature of the `at`th AMD chip.
fn temperature(sources: &Sources, id: u32, at: usize) -> Option<Temperature> {
    let chips = sensors::chips(&sources.at(sensors::HWMON));
    let wanted = format!("Package id {id}");
    let zen = chips.iter().filter(|chip| chip.name().starts_with("k10temp")).nth(at);
    let found = chips
        .iter()
        .filter(|chip| chip.name().starts_with("coretemp"))
        .map(|chip| (chip, vec![wanted.as_str()]))
        .chain(zen.map(|chip| (chip, vec!["Tctl", "Tdie"])));
    for (chip, labels) in found {
        let feature = sensors::features(chip)
            .into_iter()
            .filter(|f| f.kind == Kind::Temp)
            .find(|f| labels.contains(&f.label(chip).as_str()));
        if let Some(feature) = feature {
            return Some(Temperature {
                celsius: feature.value(chip, "input"),
                limit: feature.value(chip, "crit").or_else(|| feature.value(chip, "max")),
                series: temperature_series(&chip.name(), &feature.label(chip)),
            });
        }
    }
    None
}

/// The one package of a kernel that does not say which CPU is in which.
fn whole_machine(sources: &Sources, cpu: &Summary) -> Package {
    let threads = sources
        .read("/kernel/cpus")
        .and_then(|text| text.trim().parse::<u32>().ok())
        .unwrap_or(1)
        .max(1);
    Package {
        id: 0,
        cpus: (0..threads).collect(),
        cores: threads.div_ceil(cpu.threads_per_core.max(1)) as usize,
        nodes: Vec::new(),
    }
}

/// The mean speed of `cpus` now, in MHz.
fn speed(sources: &Sources, cpus: &[u32]) -> Option<u64> {
    let speeds: Vec<u64> = cpus
        .iter()
        .filter_map(|cpu| {
            let file = format!("/kernel/devices/system/cpu/cpu{cpu}/cpufreq/scaling_cur_freq");
            sources.read(file)?.trim().parse::<u64>().ok()
        })
        .collect();
    let count = u64::try_from(speeds.len()).ok().filter(|&n| n > 0)?;
    Some(speeds.iter().sum::<u64>() / count / 1000)
}

/// The errors of the processor `number` in the `days`.
fn errors(ledger: Option<&Ledger>, number: usize, days: &[String]) -> Option<Errors> {
    let ledger = ledger?;
    let mut found =
        Errors { since: ledger.since.clone(), days: DAYS, corrected: 0, uncorrected: 0 };
    if let Some(part) = ledger.parts.get(&format!("processor:{number}")) {
        for [corrected, uncorrected] in days.iter().filter_map(|day| part.days.get(day)) {
            found.corrected += corrected;
            found.uncorrected += uncorrected;
        }
    }
    Some(found)
}

/// The processors of the machine under `sources`, `now` seconds after 1970.
pub(crate) fn gather(sources: &Sources, cpu: &Summary, now: i64) -> Processors {
    let topology = Topology::read(&sources.at("/kernel"));
    let packages = if topology.packages.is_empty() {
        vec![whole_machine(sources, cpu)]
    } else {
        topology.packages.clone()
    };
    let ledger = Ledger::read(&sources.at(ledger_file())).ok().flatten();
    let days = ledger::days(now, DAYS);
    let total = sources
        .read(format!("{}/meminfo", proc::PROC))
        .map(|text| proc::parse_memory(text.as_bytes()).total * 1024);
    let model = cpu.name.as_deref().map(dukofetch::cpu_name).filter(|name| !name.is_empty());
    let processors = packages
        .iter()
        .enumerate()
        .map(|(at, package)| {
            let heat = temperature(sources, package.id, at);
            let powercap = format!("/kernel/class/powercap/intel-rapl:{}", package.id);
            let rated = sources
                .read(format!("{powercap}/constraint_0_max_power_uw"))
                .and_then(|text| text.trim().parse::<u64>().ok());
            let microcode = package.cpus.first().and_then(|cpu| {
                sources.read(format!("/kernel/devices/system/cpu/cpu{cpu}/microcode/version"))
            });
            let socket = format!("socket{}", package.id);
            let used =
                if packages.len() > 1 { format!("cpu{{{socket}}}") } else { "cpu".to_string() };
            Processor {
                processor: at + 1,
                package: package.id,
                model: model.clone(),
                cores: package.cores,
                threads: package.cpus.len(),
                base_mhz: cpu.base_mhz,
                max_mhz: cpu.max_mhz,
                mhz: speed(sources, &package.cpus),
                microcode: microcode.map(|text| text.trim().to_string()),
                nodes: package.nodes.clone(),
                memory_bytes: if topology.nodes.is_empty() {
                    total.unwrap_or(0)
                } else {
                    topology.memory_of(package)
                },
                celsius: heat.as_ref().and_then(|heat| heat.celsius),
                limit_celsius: heat.as_ref().and_then(|heat| heat.limit),
                rated_watts: rated.map(|uw| uw as f64 / 1e6),
                errors: errors(ledger.as_ref(), at + 1, &days),
                series: Series {
                    used,
                    power: fs::metadata(sources.at(format!("{powercap}/energy_uj")))
                        .is_ok()
                        .then(|| format!("cpu.power{{{socket}}}")),
                    temperature: heat.map(|heat| heat.series),
                },
            }
        })
        .collect();
    Processors { format: 1, processors }
}

/// Where the ledger is.
pub(super) fn ledger_file() -> String {
    format!("{}/{}", crate::metricsd::STATE, ledger::FILE)
}

impl Processors {
    /// The text a terminal shows: a few lines for each processor.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        for p in &self.processors {
            let model = p.model.as_deref().unwrap_or("unknown model");
            let _ = writeln!(text, "Processor {}: {model}", p.processor);
            let _ = write!(text, "  {} cores, {} threads", p.cores, p.threads);
            if let Some(mhz) = p.mhz {
                let _ = write!(text, ", {mhz} MHz now");
            }
            if let Some(microcode) = &p.microcode {
                let _ = write!(text, ", microcode {microcode}");
            }
            text.push('\n');
            let _ =
                write!(text, "  {:.1} GiB of memory", p.memory_bytes as f64 / (1u64 << 30) as f64);
            if let Some(celsius) = p.celsius {
                let _ = write!(text, ", {celsius:.0} \u{b0}C");
            }
            if let Some(watts) = p.rated_watts {
                let _ = write!(text, ", rated {watts:.0} W");
            }
            text.push('\n');
            if let Some(errors) = &p.errors {
                let _ = writeln!(
                    text,
                    "  {} corrected and {} uncorrected errors in the last {} days",
                    errors.corrected, errors.uncorrected, errors.days
                );
            }
        }
        text
    }
}

/// `hardware processors`.
pub(super) fn command(args: &mut Args) -> Result<i32, Fail> {
    let json = super::json_only(args)?;
    let now = (util::now_ns() / 1_000_000_000) as i64;
    let found = gather(&Sources::machine(), &lscpu::summary(&lscpu::cpuid), now);
    let mut out = io::stdout().lock();
    if json {
        let text = serde_json::to_string(&found)
            .map_err(|error| fail(format!("cannot write JSON: {error}")))?;
        writeln!(out, "{text}")?;
    } else {
        write!(out, "{}", found.text())?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::hardware::topology::tests::{folder, r740};

    fn put(root: &std::path::Path, path: &str, text: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn cpu() -> Summary {
        Summary {
            name: Some("Intel(R) Xeon(R) Gold 6152 CPU @ 2.10GHz".into()),
            threads_per_core: 2,
            base_mhz: Some(2100),
            max_mhz: Some(3700),
        }
    }

    #[test]
    fn each_processor_of_an_r740_says_its_cores_memory_heat_and_errors() {
        let root = folder("processors");
        r740(&root.join("kernel"), [16_384_000, 16_384_000]);
        put(&root, "kernel/class/hwmon/hwmon0/name", "coretemp\n");
        put(&root, "kernel/class/hwmon/hwmon0/temp1_label", "Package id 0\n");
        put(&root, "kernel/class/hwmon/hwmon0/temp1_input", "45000\n");
        put(&root, "kernel/class/hwmon/hwmon0/temp1_crit", "92000\n");
        put(&root, "kernel/class/powercap/intel-rapl:0/constraint_0_max_power_uw", "140000000\n");
        put(&root, "kernel/class/powercap/intel-rapl:0/energy_uj", "1\n");
        put(&root, "kernel/devices/system/cpu/cpu0/microcode/version", "0x2007006\n");
        put(
            &root,
            "system/state/metrics/errors-by-day.json",
            r#"{"format":1,"since":"2026-12-01","boot":1,"parts":{"processor:1":
               {"corrected":9,"uncorrected":0,"days":{"2026-01-01":[8,0],"2026-12-22":[1,0]}}}}"#,
        );
        let now = 1_797_940_800;
        let found = gather(&Sources::under(&root), &cpu(), now);
        let value: Value = serde_json::to_value(&found).unwrap();
        let first = &value["processors"][0];
        assert_eq!((&first["cores"], &first["threads"]), (&json!(22), &json!(44)));
        assert_eq!(first["memory_bytes"], json!(16_384_000_u64 * 1024));
        assert_eq!(
            (&first["celsius"], &first["limit_celsius"], &first["rated_watts"]),
            (&json!(45.0), &json!(92.0), &json!(140.0))
        );
        assert_eq!(first["errors"]["corrected"], json!(1));
        assert_eq!(first["series"]["use"], json!("cpu{socket0}"));
        assert_eq!(first["series"]["power"], json!("cpu.power{socket0}"));
        let second = &value["processors"][1];
        assert_eq!((&second["processor"], &second["nodes"]), (&json!(2), &json!([1])));
        assert_eq!((&second["celsius"], &second["series"]["power"]), (&Value::Null, &Value::Null));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_kernel_without_the_files_has_one_processor_and_no_ledger_no_errors() {
        let root = folder("processors-old");
        put(&root, "kernel/cpus", "4\n");
        let found = gather(&Sources::under(&root), &cpu(), 0);
        assert_eq!(found.processors.len(), 1);
        let only = &found.processors[0];
        assert_eq!((only.cores, only.threads, only.errors.clone()), (2, 4, None));
        assert_eq!(only.series.used, "cpu");
        let _ = fs::remove_dir_all(root);
    }
}
