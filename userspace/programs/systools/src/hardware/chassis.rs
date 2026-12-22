// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `bmc`, `power` and `population` areas of `hardware check`: whether
//! the BMC answers, its event log has room and its accounts have their own
//! passwords; whether the power supplies work and cover each other; and
//! whether the memory is spread as it should be (ADR 0669).
//!
//! The BMC and the supplies are read from the snapshot metricsd(8) writes,
//! never from the BMC, but for the test of its factory password. A machine
//! without a BMC gives no line of the first two areas, and one with a single
//! processor and a board nobody checked none of the third, unless the area
//! was named.

use std::time::{Duration, SystemTime};

use radix_smbios::{Entry, Table};

use super::check::{Area, Check, Problem};
use super::memory_map;
use super::server::{SNAPSHOT, snapshot};
use crate::admin_about::Sources;
use crate::hwinfo::Tables;

/// A snapshot older than this says the BMC does not answer.
const FRESH: Duration = Duration::from_mins(5);

/// The kind of the structure that says there is an IPMI interface.
const IPMI_DEVICE: u8 = 38;

/// Whether the machine has a BMC: the kernel's interface to it, or the
/// firmware's word.
fn has_bmc(sources: &Sources, tables: Option<&Tables>) -> bool {
    sources.at("/devices/ipmi0").exists()
        || tables.is_some_and(|tables| {
            Entry::parse(&tables.entry).is_some_and(|entry| {
                Table::new(&tables.structures, entry.count).of(IPMI_DEVICE).next().is_some()
            })
        })
}

/// The snapshot metricsd wrote, when it is not older than [`FRESH`].
fn fresh(sources: &Sources) -> Option<snapshot::Snapshot> {
    let file = sources.at(SNAPSHOT);
    let at = file.metadata().and_then(|metadata| metadata.modified()).ok()?;
    let age = SystemTime::now().duration_since(at).unwrap_or_default();
    (age <= FRESH).then(|| snapshot::read_at(&file)).flatten()
}

/// The BMC's checks. `factory` names the accounts that keep the factory
/// password, when the caller could ask.
fn bmc(sources: &Sources, factory: Option<Vec<String>>) -> Vec<Check> {
    let Some(seen) = fresh(sources) else {
        let detail = "nothing has been read from it in the last 5 minutes".into();
        return vec![Check::warning(Area::Bmc, "bmc", Problem::BmcSilent, detail)];
    };
    let mut checks = vec![Check::passed(Area::Bmc, "bmc", "it answers".into())];
    if let Some(log) = seen.picture().log {
        let detail = log.text();
        checks.push(if log.nearly_full() {
            Check::warning(Area::Bmc, "bmc event log", Problem::BmcLogFull, detail)
        } else {
            Check::passed(Area::Bmc, "bmc event log", detail)
        });
    }
    if let Some(names) = factory {
        checks.push(if names.is_empty() {
            let detail = "no account keeps the factory password".into();
            Check::passed(Area::Bmc, "bmc accounts", detail)
        } else {
            let detail = format!("{} still has the factory password", names.join(", "));
            Check::warning(Area::Bmc, "bmc accounts", Problem::BmcFactoryPassword, detail)
        });
    }
    checks
}

/// The power supplies' checks: none while the BMC does not answer, which
/// its own area says.
fn power(sources: &Sources) -> Vec<Check> {
    let Some(seen) = fresh(sources) else { return Vec::new() };
    let picture = seen.picture();
    if picture.supplies.is_empty() {
        return Vec::new();
    }
    let mut checks: Vec<Check> = picture
        .supplies
        .iter()
        .map(|supply| {
            let detail = supply.line();
            if supply.is_down() {
                Check::failed(Area::Power, "power supply", Problem::SupplyDown, detail)
            } else {
                Check::passed(Area::Power, "power supply", detail)
            }
        })
        .collect();
    if let Some(word) = picture.supplies_redundant {
        checks.push(if word == "redundant" {
            Check::passed(Area::Power, "redundancy", "the supplies cover each other".into())
        } else {
            let detail = "one supply's failure would stop the machine".into();
            Check::warning(Area::Power, "redundancy", Problem::SuppliesNotRedundant, detail)
        });
    }
    checks
}

/// The memory's population. Only HW-191 is a fault: the rest is said with
/// its ID on a check that passed.
fn population(sources: &Sources, tables: Option<&Tables>) -> Vec<Check> {
    let Some(advice) = tables.and_then(|tables| memory_map::advise(sources, tables)) else {
        return Vec::new();
    };
    advice
        .into_iter()
        .map(|advice| match advice.problem {
            Some("HW-191") => {
                Check::warning(Area::Population, "memory", Problem::MemoryMissing, advice.words)
            }
            Some("HW-192") => {
                Check::note(Area::Population, "memory", Problem::MemoryChannels, advice.words)
            }
            Some(_) => Check::note(Area::Population, "memory", Problem::MemoryUneven, advice.words),
            None => Check::passed(Area::Population, "memory", advice.words),
        })
        .collect()
}

/// The checks of `area`, one of the three, on the machine under `sources`.
/// A `named` area with nothing to check says so.
pub(super) fn run(
    area: Area,
    named: bool,
    sources: &Sources,
    tables: Option<&Tables>,
    factory: impl FnOnce() -> Option<Vec<String>>,
) -> Vec<Check> {
    let (checks, without) = match area {
        Area::Bmc if has_bmc(sources, tables) => (bmc(sources, factory()), ""),
        Area::Bmc => (Vec::new(), "this machine has no BMC"),
        Area::Power if has_bmc(sources, tables) => {
            (power(sources), "the BMC does not say anything of the power supplies")
        }
        Area::Power => (Vec::new(), "this machine has no BMC"),
        _ => (
            population(sources, tables),
            "this machine has one processor and a board whose slots are not known",
        ),
    };
    if checks.is_empty() && named {
        return vec![Check::skipped(area, area.name(), without.into())];
    }
    checks
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::hardware::check::Outcome;
    use crate::hardware::topology::tests::folder;

    fn put(root: &std::path::Path, path: &str, text: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    #[test]
    fn a_machine_without_a_bmc_has_no_line_unless_the_area_is_named() {
        let root = folder("chassis-none");
        let sources = Sources::under(&root);
        assert!(run(Area::Bmc, false, &sources, None, || None).is_empty());
        assert!(run(Area::Power, false, &sources, None, || None).is_empty());
        assert!(run(Area::Population, false, &sources, None, || None).is_empty());
        let named = run(Area::Bmc, true, &sources, None, || None);
        assert_eq!(named[0].outcome, Outcome::Skipped);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_silent_bmc_a_full_log_a_factory_password_and_a_dead_supply_are_told() {
        let root = folder("chassis-bmc");
        let sources = Sources::under(&root);
        put(&root, "devices/ipmi0", "");
        let silent = run(Area::Bmc, false, &sources, None, || None);
        assert_eq!(silent[0].id.as_deref(), Some("HW-201"));
        put(
            &root,
            "system/live/metrics/bmc",
            r#"{"log":{"entries":461,"capacity":512,"overflow":false},"sensors":[
               {"number":1,"name":"Status","type":"power supply","entity":"power supply",
                "entity_instance":1,"asserted":["presence detected","failure detected"]},
               {"number":2,"name":"PS Redundancy","type":"power supply","entity":"power supply",
                "entity_instance":1,"asserted":["redundancy lost"]}]}"#,
        );
        let found = run(Area::Bmc, false, &sources, None, || Some(vec!["root".into()]));
        let ids: Vec<Option<&str>> = found.iter().map(|c| c.id.as_deref()).collect();
        assert_eq!(ids, [None, Some("HW-202"), Some("HW-203")]);
        let found = run(Area::Power, false, &sources, None, || None);
        let ids: Vec<&str> = found.iter().filter_map(|c| c.id.as_deref()).collect();
        assert_eq!(ids, ["HW-211", "HW-212"]);
        // What the BMC said an hour ago is not what the supplies do now.
        let snapshot = fs::File::options().write(true).open(sources.at(SNAPSHOT)).unwrap();
        snapshot.set_modified(SystemTime::now() - Duration::from_hours(1)).unwrap();
        assert!(run(Area::Power, false, &sources, None, || None).is_empty());
        let _ = fs::remove_dir_all(root);
    }
}
