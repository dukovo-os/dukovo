// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether the computer has the power to read files now.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};

use finding::ask::Waits;
use supplies::State;
use sysapi::watch::Watch;

/// How full a battery is at least, in percent, that files are read on.
const LEAST: u8 = 40;

/// Where the system says that it saves power.
const SAVING: &str = "/system/live/tune/state/now.toml";

/// Where the machine says what power it has.
#[derive(Clone, Debug)]
pub struct Places {
    /// The folder of the power supplies.
    pub supplies: PathBuf,
    /// The file that can be waited on for a change of theirs.
    pub changes: PathBuf,
    /// The file that says whether power is saved.
    pub saving: PathBuf,
}

impl Default for Places {
    fn default() -> Places {
        Places {
            supplies: supplies::POWER_SUPPLY.into(),
            changes: supplies::CHANGES.into(),
            saving: SAVING.into(),
        }
    }
}

/// Whether reading waits for power, and what to wait on for that to change.
#[derive(Debug)]
pub struct Power {
    places: Places,
    changes: Option<File>,
    saving: Option<Watch>,
}

impl Power {
    /// As `places` say it. A place that is not there says nothing: a
    /// computer without a battery has all the power there is.
    #[must_use]
    pub fn new(places: Places) -> Power {
        let folder = places.saving.parent().unwrap_or(Path::new("/"));
        let saving = Watch::new().and_then(|watch| watch.folder(folder).map(|_| watch)).ok();
        Power { changes: File::open(&places.changes).ok(), saving, places }
    }

    /// Why reading waits, if it does. `on_battery` says whether a battery
    /// may be used for it at all.
    pub fn waits(&mut self, on_battery: bool) -> Option<Waits> {
        // Both are told of again only for what changes after this.
        if let Some(changes) = &mut self.changes {
            let _ = changes.seek(SeekFrom::Start(0));
            let _ = changes.read(&mut [0; 32]);
        }
        let _ = self.saving.as_ref().map(Watch::changes);
        let charge = supplies::charge(&self.places.supplies);
        let runs_down =
            charge.filter(|charge| charge.state == State::Discharging && !charge.on_mains);
        if runs_down.is_some_and(|charge| !on_battery || charge.percent < LEAST) {
            return Some(Waits::Battery);
        }
        self.saves().then_some(Waits::Saving)
    }

    fn saves(&self) -> bool {
        let text = fs::read_to_string(&self.places.saving).ok();
        let now = text.and_then(|text| text.parse::<toml::Table>().ok());
        now.and_then(|now| now.get("saving")?.as_bool()).unwrap_or(false)
    }

    /// What tells of a change: the supplies by a count that moved on, and
    /// the file by its folder.
    pub fn waited_on(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        let changes = self.changes.as_ref().map(AsFd::as_fd);
        changes.into_iter().chain(self.saving.as_ref().map(AsFd::as_fd))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use finding::ask::Waits;

    use super::{Places, Power};

    #[test]
    fn files_are_read_on_the_mains_or_with_a_battery_that_lasts() {
        let top = std::env::temp_dir().join(format!("findd-power-{}", std::process::id()));
        let _ = fs::remove_dir_all(&top);
        let [supplies, battery, mains] =
            ["supplies", "supplies/BAT0", "supplies/AC"].map(|name| top.join(name));
        fs::create_dir_all(&battery).unwrap();
        fs::create_dir_all(&mains).unwrap();
        let places =
            Places { supplies, changes: top.join("changes"), saving: top.join("now.toml") };
        let mut power = Power::new(places.clone());
        assert_eq!(power.waits(true), None, "nothing says that there is a battery");

        let put = |percent: &str, status: &str, online: &str| {
            for (name, value) in
                [("type", "Battery"), ("present", "1"), ("capacity", percent), ("status", status)]
            {
                fs::write(battery.join(name), value).unwrap();
            }
            fs::write(mains.join("type"), "Mains").unwrap();
            fs::write(mains.join("online"), online).unwrap();
        };
        let battery = Some(Waits::Battery);
        for (percent, status, online, with, without) in [
            ("80", "Discharging", "0", None, battery),
            ("39", "Discharging", "0", battery, battery),
            ("40", "Discharging", "0", None, battery),
            ("10", "Charging", "1", None, None),
        ] {
            put(percent, status, online);
            assert_eq!([power.waits(true), power.waits(false)], [with, without], "{percent}");
        }
        fs::write(&places.saving, "saving = true\n").unwrap();
        assert_eq!(power.waits(true), Some(Waits::Saving));
        fs::write(&places.saving, "saving = false\n").unwrap();
        assert_eq!(power.waits(true), None);
        assert_eq!(power.waited_on().count(), 1);
        fs::remove_dir_all(&top).unwrap();
    }
}
