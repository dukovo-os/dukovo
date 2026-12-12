// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! ACPI video: the firmware's brightness control and brightness keys
//! (Phase 22, ADR 1135; ACPI 6.5, appendix B).
//!
//! A video bus is a device of the namespace that has `_DOD` or `_DOS`,
//! as Linux's `acpi_is_video_device` takes it, and is the graphics
//! device's; the output devices are its children. [`find`] calls `_DOS`
//! on each bus, as Linux does, and hears the notifies of each output
//! device: 0x86, 0x87, 0x85, 0x88 and 0x89 become KEY_BRIGHTNESSUP,
//! KEY_BRIGHTNESSDOWN, KEY_BRIGHTNESS_CYCLE, KEY_BRIGHTNESS_ZERO and
//! KEY_DISPLAY_OFF on an input device, `Video Bus`, which is there
//! whenever a bus is, whichever backlight drives the panel: on Windows 8
//! firmware the keys arrive here while another backlight does the
//! dimming.
//!
//! The first output device that has `_BCL` and `_BCM` is the panel's
//! backlight, `acpi_video0` ([`probe`], used by `crate::backlight`):
//! its levels are `_BCL`'s list after its first two entries, sorted and
//! without repeats (`radix_backlight::levels`), the brightness an index
//! into them, set with `_BCM` and read with `_BQC`. Firmware whose `_BQC`
//! answers the index rather than the level, or does not follow `_BCM`, is
//! found out once, by setting a level and reading `_BQC`, as Linux's
//! `acpi_video_bqc_quirk` does. All of this runs AML, which on a laptop
//! may wait on the embedded controller: never under a lock.
//!
//! The log lines start with `Video bus:`.

use radix_abi::input::{
    BUS_HOST, KEY_BRIGHTNESS_CYCLE, KEY_BRIGHTNESS_ZERO, KEY_BRIGHTNESSDOWN, KEY_BRIGHTNESSUP,
    KEY_DISPLAY_OFF,
};
use radix_backlight::choice::Video as State;
use radix_backlight::levels::{Answer, Levels};
use radix_klog::{info, warn};
use radix_sync::Once;
use radix_uacpi::power::Fields;
use radix_uacpi::{Node, VENDOR_INTERFACE_WINDOWS_8};

use crate::input::{self, About, Said};
use crate::sched;

/// The most video buses and output devices kept.
const MAX_BUSES: usize = 2;
const MAX_OUTPUTS: usize = 4;

/// Notify values the firmware sends an output device (ACPI 6.5, table
/// B-2): cycle the brightness, raise it, lower it, set it to zero, turn
/// the display off.
const NOTIFY_CYCLE_BRIGHTNESS: u64 = 0x85;
const NOTIFY_INCREASE_BRIGHTNESS: u64 = 0x86;
const NOTIFY_DECREASE_BRIGHTNESS: u64 = 0x87;
const NOTIFY_ZERO_BRIGHTNESS: u64 = 0x88;
const NOTIFY_DISPLAY_OFF: u64 = 0x89;

/// `_DOS` bit 2: the firmware leaves the brightness level to the
/// operating system, which Linux sets on Windows 8 or later firmware
/// (`acpi_video_bus_DOS`'s `lcd_flag`). Bits 1:0, which output the
/// firmware switches, stay 0.
const DOS_LEAVES_LEVEL: u64 = 1 << 2;

/// The name of the panel's backlight in `/kernel/class/backlight` and
/// `/devices/backlight`, as Linux names the first one.
pub const NAME: &str = "acpi_video0";

/// The video buses.
static BUSES: [Once<Node>; MAX_BUSES] = [const { Once::new() }; MAX_BUSES];
/// Their output devices.
static OUTPUTS: [Once<Node>; MAX_OUTPUTS] = [const { Once::new() }; MAX_OUTPUTS];
/// The `Video Bus` input device's number.
static KEYS: Once<u32> = Once::new();
/// The panel's backlight, once [`probe`] found one.
static PANEL: Once<Panel> = Once::new();

/// The output device that dims the panel.
pub struct Panel {
    node: Node,
    levels: Levels,
    /// What its `_BQC` answers; `None` for one that does not follow
    /// `_BCM`, which says nothing worth reading.
    answer: Option<Answer>,
    /// The index of the level it was left at once `_BQC` was checked; the
    /// brightest if that is not known.
    start: usize,
}

fn buses() -> impl Iterator<Item = Node> {
    BUSES.iter().map_while(Once::get).copied()
}

fn outputs() -> impl Iterator<Item = Node> {
    OUTPUTS.iter().map_while(Once::get).copied()
}

/// Whether `node` is a video bus: present, with `_DOD` or `_DOS`.
fn is_bus(node: Node) -> bool {
    (node.find("_DOD").is_some() || node.find("_DOS").is_some()) && node.present()
}

/// Finds the video buses and their output devices, calls `_DOS`, hears
/// the keys and adds the `Video Bus` input device. Called once, once
/// uACPI has started.
pub fn find() {
    let (mut bus_count, mut output_count) = (0, 0);
    radix_uacpi::find_all_devices(&mut |node| {
        if is_bus(node) {
            if let Some(slot) = BUSES.get(bus_count) {
                let _ = slot.set(node);
            }
            bus_count += 1;
        } else if node.parent().is_some_and(is_bus)
            && (node.find("_ADR").is_some() || node.find("_BCL").is_some())
            && node.present()
        {
            if let Some(slot) = OUTPUTS.get(output_count) {
                let _ = slot.set(node);
            }
            output_count += 1;
        }
    });
    if bus_count == 0 {
        return;
    }
    if bus_count > MAX_BUSES || output_count > MAX_OUTPUTS {
        warn!(
            "Video bus: the firmware has {bus_count} video buses and {output_count} output \
             devices; the kernel serves the first {MAX_BUSES} and {MAX_OUTPUTS}"
        );
    }
    let windows_8 = radix_uacpi::latest_queried_vendor_interface() >= VENDOR_INTERFACE_WINDOWS_8;
    let argument = if windows_8 { DOS_LEAVES_LEVEL } else { 0 };
    for bus in buses().filter(|bus| bus.find("_DOS").is_some()) {
        if let Err(err) = bus.run_with(c"_DOS", argument) {
            warn!("Video bus: {}'s _DOS({argument}) failed: {err}", bus.path());
        }
    }
    for output in outputs() {
        if let Err(err) = output.on_notify(notified) {
            warn!("Video bus: {}'s brightness keys cannot be heard: {err}", output.path());
        }
    }
    add_keys_device();
    if let Some(path) = buses().next().map(Node::path) {
        info!(
            "Video bus: {path}, with {} output devices; the firmware {} Windows 8 or later",
            outputs().count(),
            if windows_8 { "asked for" } else { "did not ask for" }
        );
    }
}

/// Adds the `Video Bus` input device, which has the brightness keys.
fn add_keys_device() {
    let mut about = About::new(BUS_HOST, "Video Bus", "LNXVIDEO/video/input0");
    for code in [
        KEY_BRIGHTNESSUP,
        KEY_BRIGHTNESSDOWN,
        KEY_BRIGHTNESS_CYCLE,
        KEY_BRIGHTNESS_ZERO,
        KEY_DISPLAY_OFF,
    ] {
        about.keys.set(code, true);
    }
    if let Some(number) = input::add(&about) {
        let _ = KEYS.set(number);
    }
}

/// An output device's notify, in the notify thread: the brightness
/// keys, each pressed and let go.
fn notified(_: Node, value: u64) {
    let code = match value {
        NOTIFY_INCREASE_BRIGHTNESS => KEY_BRIGHTNESSUP,
        NOTIFY_DECREASE_BRIGHTNESS => KEY_BRIGHTNESSDOWN,
        NOTIFY_CYCLE_BRIGHTNESS => KEY_BRIGHTNESS_CYCLE,
        NOTIFY_ZERO_BRIGHTNESS => KEY_BRIGHTNESS_ZERO,
        NOTIFY_DISPLAY_OFF => KEY_DISPLAY_OFF,
        _ => return,
    };
    let Some(&number) = KEYS.get() else { return };
    let now = sched::now_ns();
    input::frame(number, now, &[Said::key(code, true)]);
    input::frame(number, now, &[Said::key(code, false)]);
}

/// Looks at the output devices for a backlight, as far as the choice
/// needs: whether one has `_BCL` and `_BCM`, at least two levels, and a
/// `_BQC` that follows `_BCM`. Sets the level and sets it back (for the
/// check of `_BQC`), so it is called only when the choice needs it, once.
pub fn probe() -> State {
    let mut state = State::Absent;
    for node in outputs() {
        if node.find("_BCL").is_none() || node.find("_BCM").is_none() {
            continue;
        }
        let list = node.package(c"_BCL", |fields| {
            Levels::from_list((0..fields.count()).map(|index| fields.integer(index)))
        });
        let Ok(Some(levels)) = list else {
            warn!("Video bus: {}'s _BCL cannot be used as a list of levels", node.path());
            state = State::FewLevels;
            continue;
        };
        if !levels.is_usable() {
            state = State::FewLevels;
            continue;
        }
        let (answer, start) = check_query(node, &levels);
        info!("Video bus: {}", Described { node, levels: &levels, answer });
        let works = answer.is_some();
        let start = start.unwrap_or(levels.len() - 1);
        let _ = PANEL.set(Panel { node, levels, answer, start });
        return if works { State::Works } else { State::Stuck };
    }
    state
}

/// What `_BQC` answers when `_BCM` sets a level, found by setting one
/// and reading it back, and then setting the level it had before: as
/// Linux's `acpi_video_bqc_quirk`. `None` if `_BQC` is missing, `_BCM`
/// fails or `_BQC` says neither the level nor its place in `_BCL`. With
/// it, the index of the level the panel is left at, if that is known.
fn check_query(node: Node, levels: &Levels) -> (Option<Answer>, Option<usize>) {
    let Ok(before) = node.integer(c"_BQC") else { return (None, None) };
    let Some(test) = levels.test_level(before) else { return (None, None) };
    if node.run_with(c"_BCM", u64::from(test)).is_err() {
        return (None, None);
    }
    let answer = node.integer(c"_BQC").ok().and_then(|after| levels.answer_for(test, after));
    // The level the panel had: `before` is it, or its place. One that no
    // level of the list matches is left as the test set it.
    let level = match answer {
        Some(Answer::Level) => Some(before),
        Some(Answer::Index) => levels
            .index_from_answer(Answer::Index, before)
            .and_then(|index| levels.level_at(index))
            .map(u64::from),
        None => levels.index_of(before).map(|_| before),
    };
    let left = match level {
        Some(level) if node.run_with(c"_BCM", level).is_ok() => level,
        Some(level) => {
            warn!("Video bus: {}'s _BCM could not set the level back to {level}", node.path());
            u64::from(test)
        }
        None => u64::from(test),
    };
    (answer, levels.nearest_index(left))
}

/// The log line about the panel's backlight.
struct Described<'a> {
    node: Node,
    levels: &'a Levels,
    answer: Option<Answer>,
}

impl core::fmt::Display for Described<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let all = self.levels.as_slice();
        write!(
            f,
            "{} has {} brightness levels, {} to {}; its _BQC ",
            self.node.path(),
            all.len(),
            all.first().copied().unwrap_or(0),
            all.last().copied().unwrap_or(0)
        )?;
        f.write_str(match self.answer {
            Some(Answer::Level) => "answers the level",
            Some(Answer::Index) => "answers the level's index",
            None => "does not follow _BCM",
        })
    }
}

/// The panel's backlight, once [`probe`] has found one.
pub fn panel() -> Option<&'static Panel> {
    PANEL.get()
}

impl Panel {
    /// Its levels, dimmest first.
    pub fn levels(&self) -> &Levels {
        &self.levels
    }

    /// The index of the level it was left at once `_BQC` was checked.
    pub fn start(&self) -> usize {
        self.start
    }

    /// The index of the level `_BQC` says the panel is at; `None` if it
    /// does not say, or does not follow `_BCM`. Runs AML.
    pub fn index(&self) -> Option<usize> {
        let answer = self.answer?;
        let said = self.node.integer(c"_BQC").ok()?;
        self.levels.index_from_answer(answer, said)
    }

    /// Sets the level at `index`, with `_BCM`; false if there is no such
    /// level or the firmware's method fails. Runs AML.
    pub fn set_index(&self, index: usize) -> bool {
        let Some(level) = self.levels.level_at(index) else { return false };
        self.node.run_with(c"_BCM", u64::from(level)).is_ok()
    }
}
