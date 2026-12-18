// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The backlight step of `hardware check screens`: a laptop panel's
//! backlight is dimmed to about half for two seconds and put back, and
//! the person at the terminal says whether the panel got darker and then
//! brighter again. A backlight that takes the request and changes
//! nothing the person sees is a panel the system cannot dim: the
//! brightness keys and `brightness`(1) would do nothing there too.
//!
//! The step runs only on a machine whose kernel shows a backlight in
//! `/kernel/class/backlight` (radix-sysfs(5)), and is skipped, with the
//! reason, when no person is at the terminal or the device file
//! `/devices/backlight/NAME` cannot be opened for writing (only root
//! may). It sets the level with `BACKLIGHT_SET`, as sessiond(8) does,
//! and always puts the first level back.

use std::fs::{self, OpenOptions};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use radix_abi::backlight::BACKLIGHT_SET;
use sysapi::kernel;

use super::check::{Area, Check, Problem};
use crate::{prompt, util};

/// Where the kernel shows the backlight.
const CLASS: &str = "/kernel/class/backlight";

/// Where the backlight is set.
const DEVICES: &str = "/devices/backlight";

/// How long the kernel's ACPI thread is given to write a level, which
/// `BACKLIGHT_SET` leaves to it.
const SETTLE: Duration = Duration::from_secs(3);

/// How long the panel stays dim, long enough to see.
const DIM_FOR: Duration = Duration::from_secs(2);

/// How often the level is read while waiting for it.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// A backlight as the kernel shows it.
#[derive(Debug, PartialEq, Eq)]
struct Backlight {
    name: String,
    /// The level the panel has, as the hardware says, else the level
    /// set last.
    level: u64,
    /// The highest level.
    most: u64,
}

/// The one backlight in `root`, or none when the kernel shows none or
/// does not say its levels.
fn find(root: &Path) -> Option<Backlight> {
    let mut dirs: Vec<_> = fs::read_dir(root).ok()?.flatten().map(|entry| entry.path()).collect();
    dirs.sort();
    let dir = dirs.first()?;
    let number = |file: &str| fs::read_to_string(dir.join(file)).ok()?.trim().parse::<u64>().ok();
    Some(Backlight {
        name: dir.file_name()?.to_string_lossy().into_owned(),
        // What the hardware has, which the firmware may have changed
        // behind the kernel's back, else the level last set.
        level: number("actual_brightness").or_else(|| number("brightness"))?,
        most: number("max_brightness")?,
    })
}

/// The level the check dims to: half the current one, at least 1, and
/// one less when that is the same, so that the panel is dimmer. `None`
/// at level 0, which cannot be dimmed.
fn dimmer(level: u64) -> Option<u64> {
    if level == 0 {
        return None;
    }
    let half = (level / 2).max(1);
    Some(if half == level { level - 1 } else { half })
}

/// The check for `name` once the person has answered whether the panel
/// got darker and then brighter again.
fn of_answer(name: &str, from: u64, to: u64, seen: bool) -> Check {
    let name = format!("{name} backlight");
    if seen {
        let detail = format!("the panel got darker, from level {from} to {to}, and brighter again");
        return Check::passed(Area::Screens, &name, detail);
    }
    let detail = format!(
        "the backlight took level {to} for two seconds and then level {from}, and the person \
         did not see the panel get darker and brighter: the backlight did not change the panel"
    );
    Check::failed(Area::Screens, &name, Problem::ScreenBacklight, detail)
}

/// Waits until `actual_brightness` of `class` says `level`, for at most
/// [`SETTLE`]. A backlight that does not say its level is not waited for.
fn settle(class: &Path, level: u64) {
    let end = Instant::now() + SETTLE;
    let file = class.join("actual_brightness");
    loop {
        let said = fs::read_to_string(&file).ok().and_then(|text| text.trim().parse::<u64>().ok());
        if said.is_none_or(|said| said == level) || Instant::now() >= end {
            return;
        }
        thread::sleep(LOOK_EVERY);
    }
}

/// Sets the backlight on its device file `file` to `level` and waits
/// for it to show.
fn set(file: &fs::File, class: &Path, level: u64) -> Result<(), String> {
    kernel::control(file, BACKLIGHT_SET, level, &mut [])
        .map_err(|status| format!("BACKLIGHT_SET {level} failed: {}", kernel::io_error(status)))?;
    settle(class, level);
    Ok(())
}

/// Dims the panel to `dim`, waits, and puts `level` back, whatever
/// happened between.
fn dim_and_restore(file: &fs::File, class: &Path, level: u64, dim: u64) -> Result<(), String> {
    let dimmed = set(file, class, dim);
    if dimmed.is_ok() {
        thread::sleep(DIM_FOR);
    }
    let restored = set(file, class, level);
    dimmed.and(restored)
}

/// The check of the backlight in `class`, `Some` when there is one.
fn check_in(class: &Path, devices: &Path, interactive: bool) -> Option<Check> {
    let backlight = find(class)?;
    let name = format!("{} backlight", backlight.name);
    let skipped = |why: String| Some(Check::skipped(Area::Screens, &name, why));
    if !interactive {
        return skipped("it asks a person at the terminal: run the check in one".to_string());
    }
    let Some(dim) = dimmer(backlight.level) else {
        return skipped("the backlight is at its lowest level, which cannot be dimmed".to_string());
    };
    let path = devices.join(&backlight.name);
    let file = match OpenOptions::new().write(true).open(&path) {
        Ok(file) => file,
        Err(error) => {
            let why = format!(
                "cannot open {}: {}; run the check as root (`elevate hardware check screens`)",
                path.display(),
                util::strip_os_error(&error)
            );
            return skipped(why);
        }
    };
    eprintln!(
        "The backlight {} dims to level {dim} of {} for two seconds and comes back: watch the \
         panel.",
        backlight.name, backlight.most
    );
    let class = class.join(&backlight.name);
    // The kernel refusing a level its own class offers is a fault of the
    // backlight it chose, as a panel that does not change is.
    if let Err(why) = dim_and_restore(&file, &class, backlight.level, dim) {
        return Some(Check::failed(Area::Screens, &name, Problem::ScreenBacklight, why));
    }
    let seen = prompt::confirm("Did the panel get darker and then brighter again?");
    Some(of_answer(&backlight.name, backlight.level, dim, seen))
}

/// The check of the machine's backlight, if it has one.
pub(crate) fn run() -> Option<Check> {
    check_in(Path::new(CLASS), Path::new(DEVICES), prompt::interactive())
}

#[cfg(test)]
mod tests {
    use super::super::check::Outcome;
    use super::*;

    fn class(name: &str, folders: &[(&str, &[(&str, &str)])]) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("hardware-backlight-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        for (folder, files) in folders {
            fs::create_dir_all(root.join(folder)).unwrap();
            for (file, value) in *files {
                fs::write(root.join(folder).join(file), format!("{value}\n")).unwrap();
            }
        }
        root
    }

    const ACPI: &[(&str, &str)] =
        &[("brightness", "60"), ("max_brightness", "100"), ("actual_brightness", "60")];

    #[test]
    fn the_dimmer_level_is_half_and_always_lower() {
        assert_eq!(dimmer(60), Some(30));
        assert_eq!(dimmer(7), Some(3));
        assert_eq!(dimmer(2), Some(1));
        assert_eq!(dimmer(1), Some(0));
        assert_eq!(dimmer(0), None);
        for level in 1..500 {
            assert!(dimmer(level).unwrap() < level, "{level}");
        }
    }

    #[test]
    fn the_backlight_is_read_from_its_folder() {
        let dir = class("find", &[("acpi_video0", ACPI)]);
        assert_eq!(
            find(&dir),
            Some(Backlight { name: "acpi_video0".into(), level: 60, most: 100 })
        );
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(find(&dir), None);
        let silent = class("silent", &[("acpi_video0", &[("brightness", "3")])]);
        assert_eq!(find(&silent), None);
        let _ = fs::remove_dir_all(silent);
    }

    #[test]
    fn a_person_who_saw_the_panel_change_passes_it_and_one_who_did_not_fails_it() {
        let seen = of_answer("acpi_video0", 60, 30, true);
        assert_eq!((seen.outcome, seen.name.as_str()), (Outcome::Passed, "acpi_video0 backlight"));
        let not = of_answer("acpi_video0", 60, 30, false);
        assert_eq!((not.outcome, not.id.as_deref()), (Outcome::Failed, Some("HW-185")));
        assert!(not.detail.contains("did not change the panel"), "{}", not.detail);
    }

    #[test]
    fn without_a_backlight_there_is_no_step() {
        let none = class("none", &[]);
        assert!(check_in(&none, &none, true).is_none());
        let _ = fs::remove_dir_all(none);
    }

    #[test]
    fn without_a_person_or_the_device_file_the_step_is_skipped_with_its_reason() {
        let dir = class("skip", &[("acpi_video0", ACPI)]);
        let unattended = check_in(&dir, &dir, false).unwrap();
        assert_eq!(unattended.outcome, Outcome::Skipped);
        assert!(
            unattended.detail.contains("asks a person at the terminal"),
            "{}",
            unattended.detail
        );
        let closed = check_in(&dir, &dir.join("no-devices"), true).unwrap();
        assert_eq!(closed.outcome, Outcome::Skipped);
        assert!(closed.detail.contains("cannot open"), "{}", closed.detail);
        assert!(closed.detail.contains("elevate hardware check screens"), "{}", closed.detail);
        let lowest =
            class("lowest", &[("acpi_video0", &[("brightness", "0"), ("max_brightness", "9")])]);
        let at_zero = check_in(&lowest, &lowest, true).unwrap();
        assert!(at_zero.detail.contains("lowest level"), "{}", at_zero.detail);
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(lowest);
    }
}
