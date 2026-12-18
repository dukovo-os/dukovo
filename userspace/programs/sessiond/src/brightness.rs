// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panel's brightness, which sessiond owns (ADR 1135).
//!
//! The kernel drives at most one backlight for the panel and shows it as
//! Linux does, in _/kernel/class/backlight/NAME_; sessiond sets it
//! through the device file _/devices/backlight/NAME_, which its service
//! file grants it, with BACKLIGHT_SET. The brightness keys, `brightness`
//! on sessiond's socket and the window servers' `brightness up` and
//! `down` all come here.
//!
//! The level moves in [`STEPS`] steps on a [`Curve`] that looks even to
//! the eye: the level grows with the square of the step. The darkest
//! step is never black: it keeps 1% of a `firmware` backlight's range
//! and 5% of a `raw` one's, since a panel PWM's lowest duty is black on
//! many panels, and dark is the screens-off step's. The level is kept in
//! [`STATE`] [`SAVE_AFTER`] after the last change, and set again at
//! sessiond's first start since the boot. Before the screens turn off
//! idle dims the panel to [`DIM_PERCENT`] of its level, and the next
//! input brings the level back; a dim is never kept. Before each step
//! the level the hardware has is read again, so that a change the
//! firmware made itself is stepped from; but for [`SETTLE`] after
//! sessiond set one, since the kernel writes it a moment later.
//!
//! Lines in the log start with `sessiond: brightness` or name the
//! backlight; `cat /kernel/class/backlight/*/actual_brightness` says
//! what the panel has.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use ::display::screen_link::Step;
use radix_abi::backlight::BACKLIGHT_SET;
use sysapi::kernel;

/// Where the kernel shows its backlights.
pub const CLASS: &str = "/kernel/class/backlight";

/// The backlights' device files.
pub const DEVICES: &str = "/devices/backlight";

/// Where the level is kept: `NAME LEVEL`.
pub const STATE: &str = "/system/state/sessiond/backlight";

/// How many steps from the darkest to the brightest.
pub const STEPS: u32 = 16;

/// How long after the last change the level is kept, in nanoseconds: a
/// key held down saves once.
pub const SAVE_AFTER: u64 = 2_000_000_000;

/// How long after sessiond sets a level the hardware's is not read, in
/// nanoseconds: the kernel writes it on its ACPI thread, which may wait
/// on the embedded controller, and a key held down steps on from the
/// level asked.
pub const SETTLE: u64 = 1_000_000_000;

/// What a dim leaves of the level, in percent of it (section 4.5).
pub const DIM_PERCENT: u64 = 30;

/// What drives a backlight, as its `type` file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The firmware (ACPI video, `firmware`) or a platform driver
    /// (`platform`): its lowest level still lights the panel.
    Firmware,
    /// The panel's PWM itself (`raw`), whose lowest duties are black.
    Raw,
}

impl Kind {
    /// The kind of `word`, as Linux's class writes it.
    pub fn of(word: &str) -> Kind {
        if word == "raw" { Kind::Raw } else { Kind::Firmware }
    }

    /// Its word.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Firmware => "firmware",
            Kind::Raw => "raw",
        }
    }

    /// The least of the range the darkest step keeps, in percent.
    fn least_percent(self) -> u64 {
        match self {
            Kind::Firmware => 1,
            Kind::Raw => 5,
        }
    }
}

/// The levels of a backlight's steps: from `least` to `max`, the level
/// growing with the square of the step, so that each step looks as far
/// from the next as the eye sees brightness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Curve {
    least: u32,
    max: u32,
}

impl Curve {
    /// The curve of a backlight of `kind` whose levels go up to `max`.
    pub fn new(kind: Kind, max: u32) -> Curve {
        let least = (u64::from(max) * kind.least_percent()).div_ceil(100);
        // The least is at most `max`, which fits.
        Curve { least: u32::try_from(least).unwrap_or(max).min(max), max }
    }

    /// The level of `step`, from 0 to [`STEPS`].
    pub fn level_of_step(self, step: u32) -> u32 {
        self.level_of_fraction(f64::from(step.min(STEPS)) / f64::from(STEPS))
    }

    /// The level that looks `percent` bright.
    pub fn level_of_percent(self, percent: u8) -> u32 {
        self.level_of_fraction(f64::from(percent.min(100)) / 100.0)
    }

    fn level_of_fraction(self, fraction: f64) -> u32 {
        let span = f64::from(self.max - self.least);
        // At most the span, so it fits.
        self.least + (span * fraction * fraction).round() as u32
    }

    /// How bright `level` looks, in percent: 0 at the darkest step and
    /// below it, 100 at the brightest.
    pub fn percent(self, level: u32) -> u8 {
        if self.max <= self.least {
            return 100;
        }
        let above = f64::from(level.clamp(self.least, self.max) - self.least);
        let fraction = (above / f64::from(self.max - self.least)).sqrt();
        // From 0 to 100.
        (fraction * 100.0).round() as u8
    }

    /// The level after `step` from `level`. A step up or down always
    /// moves the level, on a backlight of few levels too, unless it is at
    /// the end it goes towards; a cycle goes from the brightest to the
    /// darkest step.
    pub fn stepped(self, level: u32, step: Step) -> u32 {
        let levels = (0..=STEPS).map(|step| self.level_of_step(step));
        match step {
            Step::Up => levels.clone().find(|&next| next > level).unwrap_or(self.max),
            Step::Cycle if level >= self.max => self.least,
            Step::Cycle => self.stepped(level, Step::Up),
            // Below the least, as the firmware may leave it, down leaves
            // the level: it is dark enough.
            Step::Down => levels.rev().find(|&next| next < level).unwrap_or(level.min(self.least)),
            Step::Least => self.least,
        }
    }

    /// `level`, where the curve keeps it: within the darkest and the
    /// brightest step.
    pub fn within(self, level: u32) -> u32 {
        level.clamp(self.least, self.max)
    }

    /// `level` dimmed to [`DIM_PERCENT`] of it, never below the darkest
    /// step.
    pub fn dimmed(self, level: u32) -> u32 {
        // At most `level`, so it fits.
        let dimmed = u32::try_from(u64::from(level) * DIM_PERCENT / 100).unwrap_or(level);
        self.within(dimmed).min(level)
    }
}

/// The panel's backlight, as sessiond sets it.
#[derive(Debug)]
pub struct Backlight {
    /// The kernel's name for it: `acpi_video0`, `intel_backlight`.
    name: String,
    kind: Kind,
    curve: Curve,
    /// Its folder in [`CLASS`].
    folder: PathBuf,
    /// Its device file, open for writing.
    file: File,
    /// The level last set or read.
    level: u32,
    /// Until when the level set is taken over what the hardware says.
    settled_at: u64,
    /// The level before idle dimmed the panel, while it is dimmed.
    undimmed: Option<u32>,
    /// When the level is to be kept, after a change.
    save_at: Option<u64>,
}

impl Backlight {
    /// The backlight the kernel drives, opened; none on a machine with
    /// none. The kernel registers one at most (ADR 1135).
    ///
    /// # Errors
    ///
    /// What the class's files or the device file fail with, in words.
    pub fn find() -> Result<Option<Backlight>, String> {
        let Ok(entries) = fs::read_dir(CLASS) else { return Ok(None) };
        let Some(entry) = entries.flatten().next() else { return Ok(None) };
        let name = entry.file_name().to_string_lossy().into_owned();
        let folder = entry.path();
        let read = |file: &str| {
            let path = folder.join(file);
            fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))
        };
        let kind = Kind::of(read("type")?.trim());
        let max: u32 = read("max_brightness")?
            .trim()
            .parse()
            .map_err(|_| format!("{name}: max_brightness is not a level"))?;
        let device = Path::new(DEVICES).join(&name);
        let file = OpenOptions::new()
            .write(true)
            .open(&device)
            .map_err(|err| format!("{}: {err}", device.display()))?;
        let mut backlight = Backlight {
            name,
            kind,
            curve: Curve::new(kind, max),
            folder,
            file,
            level: 0,
            settled_at: 0,
            undimmed: None,
            save_at: None,
        };
        backlight.read_level(0);
        Ok(Some(backlight))
    }

    /// Its name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What drives it.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The level the panel is set to: while idle dims it, the level the
    /// dim comes back to.
    pub fn level(&self) -> u32 {
        self.undimmed.unwrap_or(self.level)
    }

    /// How bright the panel is set, in percent ([`Backlight::level`]).
    pub fn percent(&self) -> u8 {
        self.curve.percent(self.level())
    }

    /// Reads at `now` the level the hardware has, or the one last set
    /// where the hardware does not say or the kernel may not have written
    /// it yet: a change the firmware made itself is stepped from.
    fn read_level(&mut self, now: u64) {
        if now < self.settled_at {
            return;
        }
        let level = ["actual_brightness", "brightness"].into_iter().find_map(|file| {
            fs::read_to_string(self.folder.join(file)).ok()?.trim().parse::<u32>().ok()
        });
        if let Some(level) = level {
            self.level = level;
        }
    }

    /// Takes `step` at `now`, and answers how bright the panel looks.
    ///
    /// # Errors
    ///
    /// What BACKLIGHT_SET fails with.
    pub fn step(&mut self, step: Step, now: u64) -> io::Result<u8> {
        self.read_level(now);
        // A step while dimmed is from the level the person set, and ends
        // the dim.
        let from = self.undimmed.unwrap_or(self.level);
        self.set(self.curve.stepped(from, step), now)?;
        Ok(self.percent())
    }

    /// Sets the panel to look `percent` bright at `now`, and answers
    /// how bright it looks on the backlight's steps.
    ///
    /// # Errors
    ///
    /// What BACKLIGHT_SET fails with.
    pub fn set_percent(&mut self, percent: u8, now: u64) -> io::Result<u8> {
        self.set(self.curve.level_of_percent(percent), now)?;
        Ok(self.percent())
    }

    /// How bright the panel is set at `now`, as the hardware says.
    pub fn read_percent(&mut self, now: u64) -> u8 {
        self.read_level(now);
        self.percent()
    }

    /// Sets `level` at `now`, and keeps it [`SAVE_AFTER`] later; a dim
    /// is over.
    fn set(&mut self, level: u32, now: u64) -> io::Result<()> {
        self.write(level, now)?;
        self.undimmed = None;
        self.save_at = Some(now.saturating_add(SAVE_AFTER));
        Ok(())
    }

    /// Sets `level` at `now`. The kernel writes it a moment after, on
    /// its ACPI thread.
    fn write(&mut self, level: u32, now: u64) -> io::Result<()> {
        kernel::control(&self.file, BACKLIGHT_SET, u64::from(level), &mut [])
            .map_err(kernel::io_error)?;
        self.level = level;
        self.settled_at = now.saturating_add(SETTLE);
        Ok(())
    }

    /// Whether idle dimmed the panel.
    pub fn is_dimmed(&self) -> bool {
        self.undimmed.is_some()
    }

    /// Dims the panel at `now`, before the screens turn off: the level
    /// it has is kept to come back to.
    ///
    /// # Errors
    ///
    /// What BACKLIGHT_SET fails with. The panel counts as dimmed all the
    /// same, so that idle does not try again at once.
    pub fn dim(&mut self, now: u64) -> io::Result<()> {
        if self.undimmed.is_some() {
            return Ok(());
        }
        self.read_level(now);
        let level = self.level;
        self.undimmed = Some(level);
        self.write(self.curve.dimmed(level), now)
    }

    /// Brings back at `now` the level a dim left, if the panel is
    /// dimmed.
    ///
    /// # Errors
    ///
    /// What BACKLIGHT_SET fails with; the dim is over all the same, so
    /// that a failing backlight is not tried at every input.
    pub fn undim(&mut self, now: u64) -> io::Result<()> {
        match self.undimmed.take() {
            Some(level) => self.write(level, now),
            None => Ok(()),
        }
    }

    /// Sets the level kept in `state` at `now`, if it is this
    /// backlight's: at sessiond's first start since the boot.
    pub fn restore(&mut self, state: &Path, now: u64) {
        let Ok(text) = fs::read_to_string(state) else { return };
        let Some(level) = kept_level(&text, &self.name) else { return };
        let level = self.curve.within(level);
        match self.set(level, now) {
            Ok(()) => eprintln!("sessiond: brightness of {} set to {level} as kept", self.name),
            Err(err) => eprintln!("sessiond: cannot set the brightness of {}: {err}", self.name),
        }
        // What was read is kept already.
        self.save_at = None;
    }

    /// When the level is to be kept.
    pub fn due(&self) -> Option<u64> {
        self.save_at
    }

    /// Keeps a level not kept yet in `state` at once, as sessiond ends.
    pub fn save_pending(&mut self, state: &Path) {
        self.save_if_due(state, u64::MAX);
    }

    /// Keeps the level in `state` if it is due at `now`, whole or not at
    /// all.
    pub fn save_if_due(&mut self, state: &Path, now: u64) {
        if self.save_at.is_none_or(|at| at > now) {
            return;
        }
        self.save_at = None;
        let new = state.with_extension("new");
        let level = self.undimmed.unwrap_or(self.level);
        let written = fs::write(&new, format!("{} {level}\n", self.name))
            .and_then(|()| fs::rename(&new, state));
        if let Err(err) = written {
            eprintln!("sessiond: cannot keep the brightness in {}: {err}", state.display());
        }
    }
}

/// The level `text`, a state file's `NAME LEVEL`, keeps for the
/// backlight `name`: none for another backlight, which the machine no
/// longer drives.
fn kept_level(text: &str, name: &str) -> Option<u32> {
    let (kept, level) = text.trim().split_once(' ')?;
    (kept == name).then(|| level.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_darkest_step_keeps_a_part_of_the_range_and_is_never_black() {
        // An Intel panel PWM of 7500 levels keeps 5%, firmware's 1%.
        let raw = Curve::new(Kind::Raw, 7500);
        assert_eq!((raw.level_of_step(0), raw.level_of_step(STEPS)), (375, 7500));
        let firmware = Curve::new(Kind::Firmware, 100);
        assert_eq!((firmware.level_of_step(0), firmware.level_of_step(STEPS)), (1, 100));
        // Seven levels of ACPI video: the least is 1% of 6, rounded up.
        let video = Curve::new(Kind::Firmware, 6);
        assert_eq!(video.level_of_step(0), 1);
        assert_eq!(video.stepped(4, Step::Least), 1);
        assert_eq!(video.within(0), 1);
    }

    #[test]
    fn the_level_grows_with_the_square_of_the_step() {
        let curve = Curve::new(Kind::Raw, 7500);
        // Half way along the steps is a quarter of the span above the
        // least: 375 + 7125 / 4.
        assert_eq!(curve.level_of_step(STEPS / 2), 375 + 1781);
        assert_eq!(curve.level_of_percent(50), 375 + 1781);
        assert_eq!(curve.percent(375 + 1781), 50);
        assert_eq!((curve.percent(0), curve.percent(375), curve.percent(7500)), (0, 0, 100));
        // Each step looks as far from the next: the percents go up by
        // about 100 / 16.
        let percents: Vec<u8> =
            (0..=STEPS).map(|step| curve.percent(curve.level_of_step(step))).collect();
        assert!(percents.windows(2).all(|pair| (6..=7).contains(&(pair[1] - pair[0]))));
    }

    #[test]
    fn a_step_always_moves_a_backlight_of_few_levels() {
        let video = Curve::new(Kind::Firmware, 6);
        let mut level = 1;
        let mut ups = vec![level];
        while level < 6 {
            level = video.stepped(level, Step::Up);
            ups.push(level);
        }
        assert_eq!(ups, [1, 2, 3, 4, 5, 6]);
        assert_eq!(video.stepped(6, Step::Up), 6);
        assert_eq!(video.stepped(6, Step::Down), 5);
        assert_eq!(video.stepped(1, Step::Down), 1);
        // A level the firmware set between two steps steps to the next.
        let raw = Curve::new(Kind::Raw, 7500);
        let between = raw.level_of_step(8) + 10;
        assert_eq!(raw.stepped(between, Step::Up), raw.level_of_step(9));
        assert_eq!(raw.stepped(between, Step::Down), raw.level_of_step(8));
        // Below the least, as the firmware may leave it, down brightens
        // nothing; up goes to the least.
        assert_eq!(raw.stepped(10, Step::Down), 10);
        assert_eq!(raw.stepped(10, Step::Up), 375);
    }

    #[test]
    fn a_dim_leaves_a_part_of_the_level_and_never_brightens() {
        let raw = Curve::new(Kind::Raw, 7500);
        assert_eq!(raw.dimmed(7500), 2250);
        // Never below the darkest step, and a level below it stays.
        assert_eq!(raw.dimmed(1000), 375);
        assert_eq!(raw.dimmed(200), 200);
        let video = Curve::new(Kind::Firmware, 6);
        assert_eq!((video.dimmed(6), video.dimmed(1)), (1, 1));
    }

    #[test]
    fn a_cycle_goes_round_from_the_brightest_to_the_darkest() {
        let curve = Curve::new(Kind::Firmware, 100);
        assert_eq!(curve.stepped(100, Step::Cycle), 1);
        assert_eq!(curve.stepped(1, Step::Cycle), curve.stepped(1, Step::Up));
    }

    #[test]
    fn the_kept_level_is_the_backlight_s_own() {
        assert_eq!(kept_level("intel_backlight 3000\n", "intel_backlight"), Some(3000));
        assert_eq!(kept_level("acpi_video0 4\n", "intel_backlight"), None);
        assert_eq!(kept_level("intel_backlight\n", "intel_backlight"), None);
        assert_eq!(kept_level("intel_backlight x\n", "intel_backlight"), None);
    }

    #[test]
    fn a_backlight_with_one_level_looks_full() {
        let one = Curve::new(Kind::Raw, 0);
        assert_eq!((one.percent(0), one.stepped(0, Step::Up)), (100, 0));
    }
}
