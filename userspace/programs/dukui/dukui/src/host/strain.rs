// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a running app learns that the machine runs hot or short of memory
//! (section 18.6 of the design).
//!
//! The kernel shows its thermal zones in `/kernel/class/thermal` and the
//! memory in `/processes/meminfo`, and tells nothing of either by itself.
//! The app looks when it is awake anyway, at most once in ten seconds, so
//! that looking wakes nothing: an app that sleeps learns of it when it
//! next does something. A change of heat is told after a wait of the
//! app's own, as the battery's charge is (section 20.4). Memory running
//! short gives back caches at once, and tells no other program anything.
//!
//! Where nothing is told, see that the app may read both, and that the
//! machine has a thermal zone with a trip point, which no virtual machine
//! has.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::windows::nanos;
use crate::{Thermal, TrimLevel};

/// Where the kernel shows the thermal zones and the memory.
pub(super) const ZONES: &str = "/kernel/class/thermal";
pub(super) const MEMINFO: &str = "/processes/meminfo";

/// The least time between two looks.
const BETWEEN: u64 = 10 * 1_000_000_000;

/// The longest a new heat waits before the app is told it.
const WAIT_MOST: Duration = Duration::from_mins(2);

/// The most zones and trip points of a zone that are read, past the
/// kernel's own limits.
const MOST_ZONES: u32 = 16;
const MOST_TRIPS: u32 = 16;

/// How near a passive or critical trip point a zone is called serious, and
/// how near the passive one fair, in thousandths of a degree.
const NEAR: i64 = 5_000;
const WARM: i64 = 15_000;

/// How far a machine cools below where a heat begins before that is over, in
/// thousandths of a degree: one that stays about there is told of once.
const COOLER: i64 = 2_000;

/// The percent of the memory that can still be had below which it is low,
/// and below which the system soon ends programs; and the percent above
/// which what was said is over, so that it is not said again at once.
const LOW: u64 = 10;
const CRITICAL: u64 = 3;
const PLENTY: u64 = 15;

/// The machine's heat and memory, watched for one app.
#[derive(Debug, Default)]
pub(super) struct Strain {
    /// The folder of thermal zones and the file of the memory; none where
    /// the machine is not followed, as in a test.
    zones: Option<PathBuf>,
    meminfo: Option<PathBuf>,
    /// When it was looked at, on the frames' clock.
    looked: Option<u64>,
    /// The heat the app was told.
    told: Thermal,
    /// The heat it is to be told, and when.
    coming: Option<(Thermal, u64)>,
    /// How short of memory the app was last told the machine is.
    short: Option<TrimLevel>,
}

impl Strain {
    /// Follows the thermal zones in `zones` and the memory in `meminfo`.
    pub(super) fn new(zones: &str, meminfo: &str) -> Strain {
        Strain {
            zones: Some(PathBuf::from(zones)),
            meminfo: Some(PathBuf::from(meminfo)),
            ..Strain::default()
        }
    }

    /// Looks at `now`, unless it did just now. A new heat is told `share`
    /// of the longest wait later. Returns how much memory is to be given
    /// back, when the machine has become shorter of it.
    pub(super) fn look(&mut self, now: u64, share: impl FnOnce() -> f64) -> Option<TrimLevel> {
        if self.looked.is_some_and(|looked| now < looked.saturating_add(BETWEEN)) {
            return None;
        }
        self.looked = Some(now);
        if let Some(zones) = &self.zones {
            let heat = hottest(zones, self.told);
            if heat == self.told {
                self.coming = None;
            } else if let Some((coming, _)) = &mut self.coming {
                *coming = heat;
            } else {
                let wait = WAIT_MOST.mul_f64(share().clamp(0.0, 1.0));
                self.coming = Some((heat, now.saturating_add(nanos(wait))));
            }
        }
        let available = available(self.meminfo.as_ref()?)?;
        let short = match available {
            ..CRITICAL => Some(TrimLevel::Critical),
            CRITICAL..LOW => Some(TrimLevel::Low),
            // Between the two marks what was said stands.
            LOW..PLENTY => self.short.map(|_| TrimLevel::Low),
            _ => None,
        };
        let worse = short > self.short;
        self.short = short;
        short.filter(|_| worse)
    }

    /// When a heat is to be told, on the frames' clock.
    pub(super) fn due(&self) -> Option<u64> {
        self.coming.map(|(_, due)| due)
    }

    /// The heat the app is to be told from `now` on, if it is another.
    pub(super) fn turn(&mut self, now: u64) -> Option<Thermal> {
        let (heat, _) = self.coming.take_if(|(_, due)| *due <= now)?;
        self.told = heat;
        Some(heat)
    }
}

/// The number in the file `path`.
fn number(path: &Path) -> Option<i64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// The heat of the hottest zone in `zones`, for an app that was `told` of
/// one before.
fn hottest(zones: &Path, told: Thermal) -> Thermal {
    let (mut hottest, mut held) = (Thermal::Nominal, Thermal::Nominal);
    for zone in 0..MOST_ZONES {
        let zone = zones.join(format!("thermal_zone{zone}"));
        let Some(temperature) = number(&zone.join("temp")) else { continue };
        for trip in 0..MOST_TRIPS {
            let Ok(kind) = fs::read_to_string(zone.join(format!("trip_point_{trip}_type"))) else {
                break;
            };
            let Some(at) = number(&zone.join(format!("trip_point_{trip}_temp"))) else { continue };
            let over = temperature.saturating_sub(at);
            hottest = hottest.max(heat(kind.trim(), over));
            held = held.max(heat(kind.trim(), over.saturating_add(COOLER)));
        }
    }
    // What it was told holds until it is cooler by some degrees.
    hottest.max(held.min(told))
}

/// The heat of a zone that is `over` a trip point of the kind `kind`, in
/// thousandths of a degree.
fn heat(kind: &str, over: i64) -> Thermal {
    match kind {
        "passive" if over >= 0 => Thermal::Critical,
        "passive" if over >= -NEAR => Thermal::Serious,
        "passive" if over >= -WARM => Thermal::Fair,
        "critical" | "hot" if over >= -NEAR => Thermal::Critical,
        "active" if over >= 0 => Thermal::Fair,
        _ => Thermal::Nominal,
    }
}

/// The percent of the memory that can still be had: what is free, and the
/// page cache but for what waits to be written.
fn available(meminfo: &Path) -> Option<u64> {
    let text = fs::read_to_string(meminfo).ok()?;
    let kib = |key: &str| -> Option<u64> {
        let line = text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))?;
        line.split_whitespace().next()?.parse().ok()
    };
    let cached = kib("page_cache").unwrap_or(0).saturating_sub(kib("dirty").unwrap_or(0));
    let had = kib("free")?.saturating_add(cached);
    had.saturating_mul(100).checked_div(kib("total")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1_000_000_000;

    /// A folder with one zone and a file of the memory, gone with the test.
    struct Machine(PathBuf);

    impl Machine {
        fn new(name: &str) -> Machine {
            let path = std::env::temp_dir().join(format!("strain-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("thermal_zone0")).unwrap();
            let machine = Machine(path);
            for (file, said) in [("trip_point_0_type", "passive"), ("trip_point_0_temp", "90000")] {
                machine.put(&format!("thermal_zone0/{file}"), said);
            }
            machine.heat(40_000);
            machine.free(500);
            machine
        }

        fn put(&self, file: &str, said: &str) {
            fs::write(self.0.join(file), said).unwrap();
        }

        fn heat(&self, millidegrees: i64) {
            self.put("thermal_zone0/temp", &millidegrees.to_string());
        }

        fn free(&self, kib: u64) {
            self.put("meminfo", &format!("total: 1000 KiB\nfree: {kib} KiB\npage_cache: 0 KiB\n"));
        }

        fn watch(&self) -> Strain {
            let path = |path: &Path| path.to_str().unwrap().to_owned();
            Strain::new(&path(&self.0), &path(&self.0.join("meminfo")))
        }
    }

    impl Drop for Machine {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_heat_is_told_after_its_wait_and_looked_for_at_most_every_ten_seconds() {
        let machine = Machine::new("heat");
        let mut watch = machine.watch();
        assert_eq!(watch.look(0, || 0.5), None);
        assert_eq!(watch.due(), None);
        machine.heat(86_000);
        watch.look(9 * SECOND, || 0.5);
        assert_eq!(watch.due(), None, "it looked just now");
        watch.look(10 * SECOND, || 0.5);
        assert_eq!(watch.due(), Some(70 * SECOND));
        assert_eq!(watch.turn(69 * SECOND), None);
        assert_eq!(watch.turn(70 * SECOND), Some(Thermal::Serious));
        for (temperature, heat) in
            [(90_000, Thermal::Critical), (76_000, Thermal::Fair), (40_000, Thermal::Nominal)]
        {
            machine.heat(temperature);
            assert_eq!(hottest(&machine.0, Thermal::Nominal), heat, "at {temperature}");
        }
    }

    #[test]
    fn a_machine_that_stays_about_a_mark_is_not_told_as_two_heats_in_turn() {
        let machine = Machine::new("about");
        // Serious begins at 85 degrees.
        let steps = [
            (84_900, Thermal::Fair),
            (85_100, Thermal::Serious),
            (84_900, Thermal::Serious),
            (83_100, Thermal::Serious),
            (82_900, Thermal::Fair),
            (84_900, Thermal::Fair),
            (91_000, Thermal::Critical),
            // From there it goes down as far as it is cooler.
            (88_100, Thermal::Critical),
            (40_000, Thermal::Nominal),
        ];
        let mut told = Thermal::Nominal;
        for (temperature, heat) in steps {
            machine.heat(temperature);
            told = hottest(&machine.0, told);
            assert_eq!(told, heat, "at {temperature}");
        }
    }

    #[test]
    fn memory_running_short_is_said_once_and_again_only_when_it_is_worse() {
        let machine = Machine::new("memory");
        let mut watch = machine.watch();
        let steps = [
            (500, None),
            (90, Some(TrimLevel::Low)),
            (80, None),
            (120, None),
            (90, None),
            (20, Some(TrimLevel::Critical)),
            (200, None),
            (99, Some(TrimLevel::Low)),
        ];
        for (at, (free, level)) in (0..).zip(steps) {
            machine.free(free);
            assert_eq!(watch.look(at * BETWEEN, || 0.0), level, "step {at}");
        }
    }

    #[test]
    fn a_machine_that_cannot_be_read_is_neither_hot_nor_short() {
        let mut watch = Strain::new("/no/such/zones", "/no/such/meminfo");
        assert_eq!(watch.look(0, || 1.0), None);
        assert_eq!(watch.due(), None);
        assert_eq!(Strain::default().look(0, || 1.0), None);
    }
}
