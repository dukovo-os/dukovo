// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ledger of hardware errors by day, `errors-by-day.json` in
//! metricsd(8)'s state folder (ADR 0669). The kernel counts errors since it
//! started and forgets them at the next start; this file keeps, for each
//! memory module (`dimm:DIMM A1`) and processor (`processor:1`), a total
//! and the count of each local day. `hardware memory` and `hardware
//! processors` read it.
//!
//! Each part also keeps the kernel's count that was last added (`read`), so
//! that a restart of metricsd adds nothing twice. Those counts belong to one
//! start of the machine, `boot`. Whether the machine has started again is
//! told by a file in the live folder, which a start empties, and not by the
//! boot time alone, which moves when the clock is set.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::hardware::ras::Record;
use crate::hardware::topology::Topology;

/// The file's name in the state folder.
pub(crate) const FILE: &str = "errors-by-day.json";

/// The file in the live folder that says this start is the ledger's.
const BOOT: &str = "errors-boot";

/// The most days kept for each part.
const DAYS: usize = 400;

/// One part's errors.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Part {
    pub(crate) corrected: u64,
    pub(crate) uncorrected: u64,
    /// `2026-12-21` to the day's corrected and uncorrected errors.
    pub(crate) days: BTreeMap<String, [u64; 2]>,
    /// The kernel's counts of this start that are in the totals.
    #[serde(default)]
    read: [u64; 2],
}

/// The whole file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Ledger {
    format: u32,
    /// The first day the ledger was kept.
    pub(crate) since: String,
    /// When the start whose counts are in `read` began, in seconds.
    boot: i64,
    pub(crate) parts: BTreeMap<String, Part>,
}

impl Ledger {
    /// The ledger in `file`: none when there is no file.
    ///
    /// # Errors
    ///
    /// If the file is there and does not read as a ledger.
    pub(crate) fn read(file: &Path) -> io::Result<Option<Ledger>> {
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        serde_json::from_str(&text)
            .ok()
            .filter(|ledger: &Ledger| ledger.format == 1)
            .map(Some)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not an error ledger"))
    }

    /// Adds what the kernel's `counts` grew by to the day `today`, and says
    /// whether anything did.
    fn add(&mut self, counts: &BTreeMap<String, [u64; 2]>, today: &str) -> bool {
        let mut grew = false;
        for (name, &[corrected, uncorrected]) in counts {
            if corrected == 0 && uncorrected == 0 {
                continue;
            }
            let part = self.parts.entry(name.clone()).or_default();
            // A count below what was read is one that started again.
            let more = |now: u64, read: u64| now.checked_sub(read).unwrap_or(now);
            let new = [more(corrected, part.read[0]), more(uncorrected, part.read[1])];
            part.read = [corrected, uncorrected];
            if new == [0, 0] {
                continue;
            }
            part.corrected += new[0];
            part.uncorrected += new[1];
            let day = part.days.entry(today.to_string()).or_default();
            day[0] += new[0];
            day[1] += new[1];
            while part.days.len() > DAYS {
                part.days.pop_first();
            }
            grew = true;
        }
        grew
    }

    /// Writes the ledger whole beside `file` and renames it over it, so
    /// that a reader sees the old one or the new one.
    fn write(&self, file: &Path) -> io::Result<()> {
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        let temporary = file.with_extension("new");
        let mut out = File::create(&temporary)?;
        out.set_permissions(fs::Permissions::from_mode(0o644))?;
        out.write_all(&serde_json::to_vec(self)?)?;
        out.sync_all()?;
        fs::rename(temporary, file)
    }
}

/// The local date `seconds` after 1970, as `2026-12-22`, and the dates of
/// the `count` days that end with it, the oldest first.
pub(crate) fn days(seconds: i64, count: i64) -> Vec<String> {
    let offset = sysapi::time::utc_offset(seconds).unwrap_or(0);
    let today = (seconds + i64::from(offset)).div_euclid(86_400);
    (0..count)
        .rev()
        .filter_map(|back| sysapi::time::utc((today - back) * 86_400).ok())
        .map(|date| format!("{:04}-{:02}-{:02}", date.year, date.month, date.day))
        .collect()
}

/// The kernel's counts of `record` by the ledger's names, the processors
/// numbered as `topology` orders their packages.
pub(crate) fn counts(record: &Record, topology: &Topology) -> BTreeMap<String, [u64; 2]> {
    let mut found: BTreeMap<String, [u64; 2]> = BTreeMap::new();
    let mut add = |name: String, corrected, uncorrected| {
        let part = found.entry(name).or_default();
        part[0] += corrected;
        part[1] += uncorrected;
    };
    for dimm in &record.counts.dimms {
        add(format!("dimm:{}", dimm.name()), dimm.corrected, dimm.uncorrected);
    }
    for (id, tally) in &record.counts.packages {
        let number = topology.number(*id).unwrap_or(*id as usize + 1);
        add(format!("processor:{number}"), tally.corrected, tally.uncorrected);
    }
    found
}

/// The ledger as metricsd keeps it from one step to the next.
#[derive(Debug, Default)]
pub(crate) struct Keeper {
    file: PathBuf,
    marker: PathBuf,
    ledger: Option<Ledger>,
    /// Whether the ledger has something the file does not.
    unwritten: bool,
}

impl Keeper {
    /// Keeps the ledger in the folder `state`, with the mark of this start
    /// in `live`.
    pub(crate) fn new(state: &Path, live: &Path) -> Keeper {
        Keeper { file: state.join(FILE), marker: live.join(BOOT), ..Keeper::default() }
    }

    /// Reads the file, or begins a new ledger when there is none or it is
    /// damaged. The counts of another start are set aside.
    fn open(&self, today: &str, boot: i64) -> (Ledger, bool) {
        let fresh = || Ledger { format: 1, since: today.into(), boot, parts: BTreeMap::new() };
        let (mut ledger, new) = match Ledger::read(&self.file) {
            Ok(Some(ledger)) => (ledger, false),
            Ok(None) => (fresh(), true),
            Err(error) => {
                eprintln!(
                    "metricsd: cannot read {}: {error}; the errors by day start again",
                    self.file.display()
                );
                (fresh(), true)
            }
        };
        let marked = fs::read_to_string(&self.marker).ok();
        if marked.is_none_or(|text| text.trim() != ledger.boot.to_string()) {
            ledger.boot = boot;
            for part in ledger.parts.values_mut() {
                part.read = [0, 0];
            }
        }
        (ledger, new)
    }

    /// Takes a reading of the kernel's `counts` by part, on the local day
    /// `today` of the start that began at `boot`. The file is written when
    /// a count grew, and once when there is none, so that `since` says how
    /// long a part has had no error.
    ///
    /// # Errors
    ///
    /// If the file cannot be written; the next reading tries again.
    pub(crate) fn take(
        &mut self,
        counts: &BTreeMap<String, [u64; 2]>,
        today: &str,
        boot: i64,
    ) -> io::Result<()> {
        if self.ledger.is_none() {
            let (ledger, new) = self.open(today, boot);
            self.ledger = Some(ledger);
            self.unwritten = new;
        }
        let Some(ledger) = &mut self.ledger else { return Ok(()) };
        self.unwritten |= ledger.add(counts, today);
        if self.unwritten {
            // The mark goes first: a stop between the two writes then leaves
            // a ledger of another start, which has none of this one's counts.
            if let Some(dir) = self.marker.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(&self.marker, format!("{}\n", ledger.boot))?;
            ledger.write(&self.file)?;
            self.unwritten = false;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ledger-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("state")).unwrap();
        dir
    }

    fn keeper(dir: &Path) -> Keeper {
        Keeper::new(&dir.join("state"), &dir.join("live"))
    }

    fn counts(corrected: u64) -> BTreeMap<String, [u64; 2]> {
        BTreeMap::from([("dimm:DIMM A1".to_string(), [corrected, 0])])
    }

    fn part(dir: &Path) -> Part {
        let ledger = Ledger::read(&dir.join("state").join(FILE)).unwrap().unwrap();
        ledger.parts["dimm:DIMM A1"].clone()
    }

    #[test]
    fn a_restart_of_metricsd_adds_nothing_twice_and_loses_nothing() {
        let dir = folder("restart");
        keeper(&dir).take(&counts(5), "2026-12-22", 1000).unwrap();
        // The clock was set meanwhile, which moves the boot time.
        keeper(&dir).take(&counts(5), "2026-12-22", 9000).unwrap();
        assert_eq!(part(&dir).corrected, 5);
        keeper(&dir).take(&counts(8), "2026-12-22", 9000).unwrap();
        assert_eq!(part(&dir).corrected, 8);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_reboot_counts_from_0_again_even_when_the_counts_are_higher() {
        let dir = folder("reboot");
        keeper(&dir).take(&counts(5), "2026-12-22", 1000).unwrap();
        // A start empties the live folder.
        fs::remove_dir_all(dir.join("live")).unwrap();
        keeper(&dir).take(&counts(7), "2026-12-22", 1050).unwrap();
        assert_eq!(part(&dir).corrected, 12);
        assert_eq!(part(&dir).days["2026-12-22"], [12, 0]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_stop_between_the_two_writes_after_a_reboot_counts_nothing_twice() {
        let dir = folder("between");
        let live = dir.join("live");
        keeper(&dir).take(&counts(5), "2026-12-22", 1000).unwrap();
        fs::remove_dir_all(&live).unwrap();
        // The ledger cannot be written, and metricsd stops there.
        let blocked = dir.join("state").join(FILE).with_extension("new");
        fs::create_dir(&blocked).unwrap();
        assert!(keeper(&dir).take(&counts(7), "2026-12-22", 1050).is_err());
        assert_eq!(fs::read_to_string(live.join(BOOT)).unwrap(), "1050\n");
        fs::remove_dir(blocked).unwrap();
        keeper(&dir).take(&counts(7), "2026-12-22", 1050).unwrap();
        assert_eq!(part(&dir).corrected, 12);
        // And with both written, the next start of metricsd adds nothing.
        keeper(&dir).take(&counts(7), "2026-12-22", 1050).unwrap();
        assert_eq!(part(&dir).corrected, 12);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_or_missing_file_starts_a_new_ledger() {
        let dir = folder("damaged");
        fs::write(dir.join("state").join(FILE), "{\"format\":1,").unwrap();
        keeper(&dir).take(&counts(3), "2026-12-22", 1000).unwrap();
        assert_eq!(part(&dir).corrected, 3);
        fs::remove_file(dir.join("state").join(FILE)).unwrap();
        keeper(&dir).take(&BTreeMap::new(), "2026-12-23", 1000).unwrap();
        let ledger = Ledger::read(&dir.join("state").join(FILE)).unwrap().unwrap();
        assert_eq!((ledger.since.as_str(), ledger.parts.len()), ("2026-12-23", 0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn growth_goes_to_the_day_of_the_reading_also_when_the_clock_goes_back() {
        let dir = folder("days");
        let mut keeper = keeper(&dir);
        keeper.take(&counts(1), "2026-12-22", 1000).unwrap();
        keeper.take(&counts(4), "2026-12-23", 1000).unwrap();
        keeper.take(&counts(6), "2026-12-21", 1000).unwrap();
        let part = part(&dir);
        assert_eq!(part.corrected, 6);
        let days: Vec<(&str, u64)> = part.days.iter().map(|(d, n)| (d.as_str(), n[0])).collect();
        assert_eq!(days, [("2026-12-21", 2), ("2026-12-22", 1), ("2026-12-23", 3)]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_file_is_readable_by_all_and_written_only_on_growth() {
        let dir = folder("growth");
        let file = dir.join("state").join(FILE);
        let mut keeper = keeper(&dir);
        keeper.take(&counts(1), "2026-12-22", 1000).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o644);
        fs::remove_file(&file).unwrap();
        keeper.take(&counts(1), "2026-12-23", 1000).unwrap();
        assert!(!file.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_write_that_fails_is_tried_again() {
        let dir = folder("unwritable");
        fs::remove_dir_all(dir.join("state")).unwrap();
        fs::write(dir.join("state"), "in the way").unwrap();
        let mut keeper = keeper(&dir);
        assert!(keeper.take(&counts(2), "2026-12-22", 1000).is_err());
        fs::remove_file(dir.join("state")).unwrap();
        keeper.take(&counts(2), "2026-12-22", 1000).unwrap();
        assert_eq!(part(&dir).corrected, 2);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn only_the_newest_400_days_are_kept() {
        let mut ledger = Ledger::default();
        for day in 1..=401 {
            ledger.add(&counts(day), &format!("day {day:04}"));
        }
        let part = &ledger.parts["dimm:DIMM A1"];
        assert_eq!((part.days.len(), part.corrected), (400, 401));
    }
}
