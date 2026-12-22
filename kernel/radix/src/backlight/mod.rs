// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The laptop panel's backlight (Phase 22, ADR 1135): the one the kernel
//! drives, and how a program sets it.
//!
//! [`start`] chooses at most one backlight for the panel
//! (`radix_backlight::choice`): Intel's panel PWM ([`intel`], `raw`)
//! whenever the firmware left it on, else the firmware's ACPI video
//! ([`crate::acpi::video`], `firmware`) when its levels and `_BQC` work,
//! else none; the boot setting `backlight=video` or `backlight=native`
//! overrides the choice. The other is not registered, so that nothing
//! fights over the panel. The log line is `Backlight:`, and says what was
//! chosen and why.
//!
//! The backlight shows as Linux's class does, in
//! _/kernel/class/backlight/NAME_ (`fs::sysfs`): `type`,
//! `max_brightness`, `brightness` (the level last set) and
//! `actual_brightness` (what the hardware says). The tree is read-only,
//! so it is set through _/devices/backlight/NAME_, a device file of
//! root's and the display group's (sessiond(8)'s account) whose
//! `control` request BACKLIGHT_SET (abi/backlight.ridl)
//! anyone holding the file with the write right may make. The request
//! keeps the level and returns at once: the ACPI notify thread, which
//! `acpi::run` has call [`apply`] after each round of its work, writes
//! it, one at a time, since `_BCM` is AML that may wait on the embedded
//! controller. A later request replaces one not yet written. The
//! brightness keys are `acpi::video`'s.

pub mod intel;

use core::any::Any;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use radix_abi::Status;
use radix_abi::backlight::BACKLIGHT_SET;
use radix_abi::errors::Kernel;
use radix_backlight::choice::{self, Named, Pick, Video};
use radix_klog::{info, warn};
use radix_sync::Once;
use radix_vfs::synthetic::FixedDir;
use radix_vfs::{Access, In, KArc, Kind, Node, NodeRef, Out, Stat, mem, next_id};

use crate::acpi::{self, video};

/// What a backlight drives: Linux's `type` file says `firmware` for the
/// firmware's and `raw` for the hardware's own.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Firmware,
    Raw,
}

/// The device behind a backlight.
enum Device {
    Video(&'static video::Panel),
    Intel(intel::Panel),
}

/// The backlight the kernel drives.
pub struct Backlight {
    name: &'static str,
    class: Class,
    max: u32,
    device: Device,
    /// The level last set, or the level at start.
    last: AtomicU32,
}

/// The backlight, once [`start`] has chosen one.
static CHOSEN: Once<Backlight> = Once::new();
/// `/devices/backlight`.
static DIR: Once<KArc<FixedDir>> = Once::new();
/// The level asked for that [`apply`] has yet to write: [`NONE`] for none.
static PENDING: AtomicU64 = AtomicU64::new(NONE);
/// No level is waiting.
const NONE: u64 = u64::MAX;
/// Whether the machine sleeps, with the backlight as far down as it goes.
static RESTS: AtomicBool = AtomicBool::new(false);

/// Chooses the panel's backlight and registers it. `named` is the boot
/// setting `backlight=`. Called once, after the PCI scan and
/// `crate::acpi::start`, from a thread that may sleep.
pub fn start(named: Option<&str>) {
    let named = match named {
        Some("video") => Some(Named::Video),
        Some("native") => Some(Named::Native),
        Some(other) => {
            warn!("Backlight: `backlight={other}` is neither video nor native, and is ignored");
            None
        }
        None => None,
    };
    let native = intel::find();
    // The check of `_BQC` sets a level and sets it back, which is left
    // undone when the choice does not need ACPI video.
    let needs_video = match named {
        Some(Named::Video) => true,
        Some(Named::Native) => false,
        None => native.is_none(),
    };
    let offered = if needs_video { video::probe() } else { Video::Absent };
    let decision = choice::choose(native.is_some(), offered, named);
    let backlight = match (decision.pick, native, video::panel()) {
        (Pick::Native, Some(panel), _) => Some(Backlight::intel(panel)),
        (Pick::Video, _, Some(panel)) => Some(Backlight::video(panel)),
        _ => None,
    };
    let Some(backlight) = backlight else {
        info!("Backlight: none, as {}", decision.because);
        return;
    };
    info!(
        "Backlight: {} ({}), levels 0 to {}, at {}, as {}",
        backlight.name,
        backlight.class.text(),
        backlight.max,
        backlight.last.load(Ordering::Relaxed),
        decision.because
    );
    let name = backlight.name;
    if CHOSEN.set(backlight).is_err() {
        return;
    }
    let published = mem::arc(DeviceFile(next_id()))
        .map_err(radix_vfs::Error::from)
        .and_then(|node| dir()?.add(name, node));
    if let Err(err) = published {
        warn!("Backlight: could not add /devices/backlight/{name}: {err}");
    }
}

impl Class {
    fn text(self) -> &'static str {
        match self {
            Class::Firmware => "firmware",
            Class::Raw => "raw",
        }
    }
}

impl Backlight {
    fn video(panel: &'static video::Panel) -> Backlight {
        let max = u32::try_from(panel.levels().len().saturating_sub(1)).unwrap_or(u32::MAX);
        let index = panel.index().unwrap_or(panel.start());
        let last = u32::try_from(index).unwrap_or(0);
        Backlight {
            name: video::NAME,
            class: Class::Firmware,
            max,
            device: Device::Video(panel),
            last: AtomicU32::new(last),
        }
    }

    fn intel(panel: intel::Panel) -> Backlight {
        let last = panel.brightness().unwrap_or(0);
        Backlight {
            name: "intel_backlight",
            class: Class::Raw,
            max: panel.max_brightness(),
            device: Device::Intel(panel),
            last: AtomicU32::new(last),
        }
    }

    /// Its name, the one of its directory in the class and of its device
    /// file.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Linux's `type`: `firmware` or `raw`.
    pub fn class_text(&self) -> &'static str {
        self.class.text()
    }

    /// The most `brightness` is.
    pub fn max_brightness(&self) -> u32 {
        self.max
    }

    /// The level last set, or the level at start.
    pub fn brightness(&self) -> u32 {
        self.last.load(Ordering::Relaxed)
    }

    /// The level the hardware says it has now; `None` if it does not say.
    /// A firmware panel whose `_BQC` does not answer, or does not follow
    /// `_BCM`, is at the level last set, as Linux takes it: a reader that
    /// looks for a change the firmware made sees none. May run AML.
    pub fn actual_brightness(&self) -> Option<u32> {
        match &self.device {
            Device::Video(panel) => Some(
                panel
                    .index()
                    .and_then(|index| u32::try_from(index).ok())
                    .unwrap_or_else(|| self.brightness()),
            ),
            Device::Intel(panel) => panel.brightness(),
        }
    }

    /// Writes `level`, which only shows once the machine is awake; the
    /// thread that calls it may sleep.
    fn write(&self, level: u32) {
        let shown = if RESTS.load(Ordering::Acquire) { 0 } else { level };
        let done = match &self.device {
            Device::Video(panel) => panel.set_index(usize::try_from(shown).unwrap_or(usize::MAX)),
            Device::Intel(panel) => panel.set_brightness(shown),
        };
        if done {
            self.last.store(level, Ordering::Relaxed);
        } else {
            warn!("Backlight: {} could not be set to {level}", self.name);
        }
    }
}

/// The backlight the kernel drives, if it has chosen one.
pub fn chosen() -> Option<&'static Backlight> {
    CHOSEN.get()
}

/// Turns the backlight off, or as low as the firmware lets it go, while
/// the machine sleeps, and back to its level when `rests` is false.
pub fn rest(rests: bool) {
    let Some(backlight) = CHOSEN.get() else { return };
    if RESTS.swap(rests, Ordering::AcqRel) == rests {
        return;
    }
    let level = u64::from(backlight.brightness());
    // Unless a request left another, which is written the same way.
    let _ = PENDING.compare_exchange(NONE, level, Ordering::AcqRel, Ordering::Acquire);
    if !acpi::wake_work() {
        apply();
    }
}

/// Writes the level a request left, if one is waiting. Called by the ACPI
/// notify thread after each of its rounds of work, which is the one
/// thread that writes.
pub fn apply() {
    let level = PENDING.swap(NONE, Ordering::AcqRel);
    if level == NONE {
        return;
    }
    if let (Some(backlight), Ok(level)) = (CHOSEN.get(), u32::try_from(level)) {
        backlight.write(level);
    }
}

/// `/devices/backlight`, made the first time it is asked for.
pub fn dir() -> radix_vfs::Result<KArc<FixedDir>> {
    if let Some(dir) = DIR.get() {
        return Ok(dir.clone());
    }
    let dir = FixedDir::new(next_id())?;
    Ok(match DIR.set(dir) {
        Ok(set) => set.clone(),
        Err(_) => DIR.get().ok_or(radix_vfs::Error::NoMemory)?.clone(),
    })
}

/// A backlight's device file, numbered as its id. Everything goes
/// through `control`.
struct DeviceFile(u64);

impl Node for DeviceFile {
    // Root's and the display group's, whose one member is sessiond's
    // account, which owns the brightness: a service that runs as an
    // account opens what that account may, and is given the file by its
    // service file.
    fn access(&self) -> Access {
        Access { owner: 0, group: crate::display::GROUP, mode: 0o660 }
    }

    fn stat(&self) -> Stat {
        Stat {
            kind: Kind::CharDevice,
            size: 0,
            allocated: 0,
            id: self.0,
            created: 0,
            modified: 0,
            accessed: 0,
            changed: 0,
            links: 1,
            device: 0,
        }
    }

    fn kind(&self) -> Kind {
        Kind::CharDevice
    }

    fn read(&self, _offset: u64, _out: &mut dyn Out) -> radix_vfs::Result<usize> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn write(&self, _offset: u64, _data: &dyn In) -> radix_vfs::Result<usize> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Whether `node` is a backlight's device file.
pub fn is_device_file(node: &NodeRef) -> bool {
    radix_vfs::downcast::<DeviceFile>(&**node).is_some()
}

/// A `control` request on a backlight's device file, from a caller that
/// holds it with the write right: BACKLIGHT_SET queues the level.
///
/// # Errors
///
/// `InvalidArgument` for a level above `max_brightness`, and
/// `NotTerminal` for any other request.
pub fn control(request: u32, argument: u64) -> Result<(), Status> {
    if request != BACKLIGHT_SET {
        return Err(Kernel::NotTerminal.status(0));
    }
    let backlight = CHOSEN.get().ok_or(Kernel::NotTerminal.status(0))?;
    if argument > u64::from(backlight.max) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    PENDING.store(argument, Ordering::Release);
    // With no ACPI thread (`aml=off`) the one backlight is Intel's, whose
    // write is a register and never waits.
    if !acpi::wake_work() {
        apply();
    }
    Ok(())
}
