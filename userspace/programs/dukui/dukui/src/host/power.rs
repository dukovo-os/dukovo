// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a running app follows the battery's charge (section 18.6 of the
//! design).
//!
//! The kernel counts the changes of the power supplies in a file the loop
//! waits on, and the batteries are read again when the count moves, so an
//! app without a battery to follow never wakes for one. The app is told
//! the charge in steps, each after a wait of its own of up to two minutes,
//! so that two apps cannot tell by the moment a step changed that they
//! run on the same machine (section 20.4).
//!
//! What powers the machine and whether it saves power the window server
//! says, as `Event::Power`.

use std::fs::File;
use std::io::{ErrorKind, Read};
#[cfg(any(target_os = "linux", target_os = "radix"))]
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::time::Duration;

use dukui_platform::Source;

use super::windows::nanos;
use crate::log;
use crate::power::step_of;

/// The longest a new step waits before the app is told it.
const WAIT_MOST: Duration = Duration::from_mins(2);

/// The battery's charge, watched for one app.
#[derive(Debug, Default)]
pub(super) struct ChargeWatch {
    /// The folder with one folder for each power supply.
    supplies: PathBuf,
    /// The kernel's count of their changes, unless it has none.
    changes: Option<File>,
    /// The step the app was told, if there is a battery.
    told: Option<u8>,
    /// The step it is to be told, and when on the frames' clock.
    coming: Option<(Option<u8>, u64)>,
}

impl ChargeWatch {
    /// Follows the power supplies in the folder `supplies`, which change
    /// when the count in the file `changes` does.
    pub(super) fn new(supplies: &str, changes: &str) -> ChargeWatch {
        let changes = File::open(changes)
            .inspect_err(|error| log::debug(format_args!("{changes}: {error}")))
            .ok();
        let mut watch =
            ChargeWatch { supplies: PathBuf::from(supplies), changes, told: None, coming: None };
        watch.note_count();
        watch.told = watch.read();
        watch
    }

    /// The charge's step as the app is told it.
    pub(super) fn step(&self) -> Option<u8> {
        self.told
    }

    /// The batteries' charge as a step after the one told.
    fn read(&self) -> Option<u8> {
        let charge = supplies::charge(&self.supplies)?;
        Some(step_of(charge.percent, self.told))
    }

    /// What the loop waits on for it.
    #[cfg(any(target_os = "linux", target_os = "radix"))]
    pub(super) fn source(&self) -> Option<Source<'_>> {
        self.changes.as_ref().map(|changes| Source::read(changes.as_fd()))
    }

    /// Nothing: no other system has such a file.
    #[cfg(not(any(target_os = "linux", target_os = "radix")))]
    #[expect(clippy::unused_self, reason = "Dukovo and Linux have the file")]
    pub(super) fn source(&self) -> Option<Source<'_>> {
        None
    }

    /// The count moved: the batteries are read, and a step that differs
    /// from the one told is told `share` of the longest wait after `now`.
    /// One that waits already keeps its time.
    pub(super) fn changed(&mut self, now: u64, share: f64) {
        self.note_count();
        let step = self.read();
        if step == self.told {
            self.coming = None;
        } else if let Some((coming, _)) = &mut self.coming {
            *coming = step;
        } else {
            let wait = WAIT_MOST.mul_f64(share.clamp(0.0, 1.0));
            self.coming = Some((step, now.saturating_add(nanos(wait))));
        }
    }

    /// When a step is to be told, on the frames' clock.
    pub(super) fn due(&self) -> Option<u64> {
        self.coming.map(|(_, due)| due)
    }

    /// Whether the app is to be told another step from `now` on.
    pub(super) fn turn(&mut self, now: u64) -> bool {
        let Some((step, _)) = self.coming.take_if(|(_, due)| *due <= now) else { return false };
        self.told = step;
        true
    }

    /// Reads the count, so that the next wait ends for a change made from
    /// here on.
    fn note_count(&mut self) {
        let Some(changes) = &mut self.changes else { return };
        match changes.read(&mut [0; 32]) {
            Ok(_) => {}
            Err(error)
                if matches!(error.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) => {}
            // One that cannot be read stays readable, and would end every
            // wait at once.
            Err(error) => {
                log::info(format_args!("the battery's charge is no longer followed: {error}"));
                self.changes = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    const SECOND: u64 = 1_000_000_000;

    /// A folder of power supplies, gone with the test.
    struct Supplies(PathBuf);

    impl Supplies {
        fn new(name: &str) -> Supplies {
            let path = std::env::temp_dir().join(format!("supplies-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("changes"), "0\n").unwrap();
            Supplies(path)
        }

        /// Puts a battery at `percent` in it.
        fn charge(&self, percent: u8) {
            let battery = self.0.join("BAT0");
            fs::create_dir_all(&battery).unwrap();
            for (file, said) in [
                ("type", "Battery"),
                ("present", "1"),
                ("status", "Discharging"),
                ("capacity", &percent.to_string()),
            ] {
                fs::write(battery.join(file), said).unwrap();
            }
        }

        fn watch(&self) -> ChargeWatch {
            let path = |path: &Path| path.to_str().unwrap().to_owned();
            ChargeWatch::new(&path(&self.0), &path(&self.0.join("changes")))
        }
    }

    impl Drop for Supplies {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_step_is_told_once_its_wait_is_over() {
        let supplies = Supplies::new("step");
        supplies.charge(52);
        let mut watch = supplies.watch();
        assert_eq!((watch.step(), watch.due()), (Some(10), None));
        supplies.charge(50);
        watch.changed(0, 0.5);
        assert_eq!(watch.due(), None, "it is in the step told");
        supplies.charge(49);
        watch.changed(10 * SECOND, 0.5);
        assert_eq!(watch.due(), Some(70 * SECOND));
        assert!(!watch.turn(69 * SECOND));
        assert_eq!(watch.step(), Some(10));
        // Another step while the first waits is told in its place.
        supplies.charge(44);
        watch.changed(40 * SECOND, 1.0);
        assert_eq!(watch.due(), Some(70 * SECOND));
        assert!(watch.turn(70 * SECOND));
        assert_eq!((watch.step(), watch.due()), (Some(8), None));
    }

    #[test]
    fn a_step_that_was_left_again_is_not_told() {
        let supplies = Supplies::new("back");
        supplies.charge(50);
        let mut watch = supplies.watch();
        supplies.charge(49);
        watch.changed(0, 0.5);
        assert!(watch.due().is_some());
        supplies.charge(52);
        watch.changed(SECOND, 0.5);
        assert_eq!((watch.step(), watch.due()), (Some(10), None));
    }

    #[test]
    fn a_battery_may_come_and_go() {
        let supplies = Supplies::new("comes");
        let mut watch = supplies.watch();
        assert_eq!(watch.step(), None);
        supplies.charge(80);
        watch.changed(0, 0.0);
        assert!(watch.turn(0));
        assert_eq!(watch.step(), Some(16));
        fs::remove_dir_all(supplies.0.join("BAT0")).unwrap();
        watch.changed(SECOND, 0.0);
        assert!(watch.turn(SECOND));
        assert_eq!(watch.step(), None);
    }

    #[test]
    fn a_machine_that_counts_no_changes_is_read_once() {
        let watch = ChargeWatch::new("/no/such/folder", "/no/such/file");
        assert_eq!(watch.step(), None);
        assert!(watch.source().is_none());
    }
}
