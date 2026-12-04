// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The partition read into plain data for `plan::decide` (design 3.6.1,
//! step 3).
//!
//! [`read`] reads `start.env`, and for an installed system the slot state,
//! `trial`, `rescue.env`, `serial.env`, `grubenv` and `once`, each slot's
//! folder and Rescue's. A file that is missing or broken is the plan's case
//! for it, not an error here; what could not be read is listed in
//! [`Found::problems`] with the reason, for the serial log. A slot folder is
//! whole when its `startup.efi` reads and every file its `.modules` names
//! is beside it.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use boot_manager::plan::{
    Image, Inputs, Kind, RescueFiles, SavedEntry, Settings, SlotFiles, SlotImage, TrialRead,
};
use boot_manager::sbat;
use efiapi::{Firmware, Handle, file, file::Volume, vars};
use slots::envblock;
use slots::once::{self, Once};
use slots::state::{self, State};
use slots::trial::Trial;
use slots::{rescue, serial};
use startup_image::about;
use startup_image::modules;
use startup_image::pe::{self, Layout};

use crate::disk::Disk;

/// The path of the boot manager Windows keeps on its partition.
pub const WINDOWS: &str = "EFI/Microsoft/Boot/bootmgfw.efi";

/// Everything the partition holds that the plan decides from.
pub struct Found {
    /// What the partition starts.
    pub kind: Kind,
    /// `start.env`, when it is whole.
    pub settings: Option<Settings>,
    /// `serial.env`, when it is whole.
    pub serial: Option<serial::Settings>,
    /// `serial.env`'s kernel console flags, which `serial` gives.
    pub console_flags: String,
    /// The slot state's copies.
    pub copies: [Option<State>; 2],
    /// `trial`.
    pub trial: Option<TrialRead>,
    /// `rescue.env`'s count.
    pub rescue_starts: Option<u8>,
    /// Whether `grubenv` is there.
    pub grubenv_exists: bool,
    /// What `grubenv` remembers.
    pub saved_entry: Option<SavedEntry>,
    /// `once`.
    pub once: Option<Once>,
    /// The slot folders, A then B.
    pub slots: [SlotFiles; 2],
    /// Rescue's files.
    pub rescue: Option<RescueFiles>,
    /// The stick's or the test image's own image.
    pub image: Option<Image>,
    /// The partition that holds Windows Boot Manager.
    pub windows: Option<Handle>,
    /// `OsIndicationsSupported` bit 0.
    pub firmware_settings: bool,
    /// Whether Secure Boot is on.
    pub secure_boot: bool,
    /// Whether Shift was held as the computer started.
    pub shift_held: bool,
    /// What could not be read, and why.
    pub problems: Vec<String>,
}

impl Found {
    /// The inputs of the plan, with the memory test's console flag the
    /// serial ports gave.
    pub fn inputs<'a>(&'a self, memtest_console: &'a str) -> Inputs<'a> {
        Inputs {
            kind: self.kind,
            settings: self.settings.as_ref(),
            serial_console: self.serial.as_ref().map(|_| self.console_flags.as_str()),
            memtest_console,
            manager_version: env!("CARGO_PKG_VERSION"),
            copies: self.copies,
            trial: self.trial.clone(),
            rescue_starts: self.rescue_starts,
            grubenv_exists: self.grubenv_exists,
            saved_entry: self.saved_entry,
            once: self.once,
            slots: self.slots.clone(),
            rescue: self.rescue.clone(),
            image: self.image.clone(),
            windows: self.windows.is_some(),
            firmware_settings: self.firmware_settings,
            secure_boot: self.secure_boot,
            shift_held: self.shift_held,
        }
    }
}

/// Reads the partition.
pub fn read(firmware: &Firmware, disk: &mut Disk<'_>, shift_held: bool) -> Found {
    let mut problems = Vec::new();
    let settings = env_block(disk, "boot/grub/start.env", &mut problems).and_then(|block| {
        let settings = Settings::decode(&block);
        if settings.is_none() {
            problems.push(String::from("boot/grub/start.env is not a whole start settings block"));
        }
        settings
    });
    let kind = settings.as_ref().map_or_else(|| detect_kind(disk), |settings| settings.kind);
    let mut found = Found {
        kind,
        settings,
        serial: None,
        console_flags: String::new(),
        copies: [None, None],
        trial: None,
        rescue_starts: None,
        grubenv_exists: false,
        saved_entry: None,
        once: None,
        slots: [unreadable("not read"), unreadable("not read")],
        rescue: None,
        image: None,
        windows: windows(firmware, disk),
        firmware_settings: vars::os_indications_supported(firmware).is_ok_and(|bits| bits & 1 != 0),
        // One that cannot be read counts as on, as the stub and the kernel
        // take it (ADR 0968): the editor stays shut.
        secure_boot: vars::secure_boot(firmware).unwrap_or(true),
        shift_held,
        problems,
    };
    match kind {
        Kind::Installed => installed(disk, &mut found),
        Kind::Live => found.image = image(disk, "boot/live.efi", &mut found.problems),
        Kind::Tests => found.image = image(disk, "boot/tests.efi", &mut found.problems),
    }
    found
}

/// The machine's SBAT level (design 6): the higher of the manager's own
/// minimum and `SbatLevel`, which is raised to the minimum when it is
/// lower. The write happens before anything starts, so that an older
/// manager started later refuses what this one does. A variable that
/// cannot be read or written is noted, and the manager's minimum stands.
pub fn sbat_level(firmware: &Firmware, problems: &mut Vec<String>) -> u32 {
    let stored = match vars::get_variable(firmware, sbat::LEVEL_VARIABLE, &vars::DUKOVO) {
        Ok(variable) => variable,
        Err(status) => {
            problems.push(format!("{} cannot be read: {status}", sbat::LEVEL_VARIABLE));
            None
        }
    };
    let held = stored.as_ref().map(|variable| variable.data.as_slice());
    let minimum = sbat::MIN_STUB_GENERATION;
    if let Some(level) = sbat::raised(minimum, held) {
        let attributes = vars::NON_VOLATILE | vars::BOOT_SERVICE_ACCESS;
        let written =
            vars::set_variable(firmware, sbat::LEVEL_VARIABLE, &vars::DUKOVO, attributes, &level);
        if let Err(status) = written {
            problems.push(format!("{} cannot be raised: {status}", sbat::LEVEL_VARIABLE));
        }
    }
    sbat::level(minimum, held)
}

/// What a partition with no readable `start.env` starts: by the files that
/// say so, an installed system first.
fn detect_kind(disk: &Disk<'_>) -> Kind {
    if ["boot/grub/state1", "boot/grub/state2", "EFI/Dukovo"].iter().any(|path| disk.exists(path)) {
        Kind::Installed
    } else if disk.exists("boot/live.efi") {
        Kind::Live
    } else if disk.exists("boot/tests.efi") {
        Kind::Tests
    } else {
        Kind::Installed
    }
}

fn installed(disk: &mut Disk<'_>, found: &mut Found) {
    let problems = &mut found.problems;
    found.copies = state::COPIES
        .map(|path| env_block(disk, path, problems).and_then(|block| State::decode(&block)));
    found.trial = env_block(disk, slots::trial::PATH, problems)
        .and_then(|block| Trial::decode(&block))
        .map(|(trial, taken)| TrialRead { trial, taken });
    found.rescue_starts =
        env_block(disk, rescue::COUNT, problems).and_then(|block| rescue::decode(&block));
    found.once = env_block(disk, once::FILE, problems).and_then(|block| once::decode(&block));
    if let Some(block) = env_block(disk, "boot/grub/grubenv", problems) {
        found.grubenv_exists = true;
        found.saved_entry = envblock::parse(&block).and_then(|variables| {
            envblock::get(&variables, "saved_entry").and_then(SavedEntry::named)
        });
    }
    found.serial =
        env_block(disk, serial::PATH, problems).and_then(|block| serial::Settings::decode(&block));
    if let Some(serial) = &found.serial {
        found.console_flags = serial.kernel_flags();
    }
    found.slots = ["a", "b"].map(|letter| slot(disk, letter, problems));
    found.rescue = rescue_files(disk, problems);
}

/// The env block at `path`: none when the file is not there, with the
/// reason noted when it could not be read.
fn env_block(disk: &mut Disk<'_>, path: &str, problems: &mut Vec<String>) -> Option<Vec<u8>> {
    match disk.read_env(path) {
        Ok(block) => block,
        Err(error) => {
            problems.push(format!("{path} cannot be read: {error}"));
            None
        }
    }
}

fn unreadable(why: &str) -> SlotFiles {
    SlotFiles::Unreadable(String::from(why))
}

/// A startup image's `.about` and `.flags`, and the bytes it was read from.
fn read_image(bytes: &[u8]) -> Result<(Image, modules::Modules), String> {
    let sections = pe::sections(bytes, Layout::File).map_err(|error| error.to_string())?;
    let section = |name: &str| {
        sections.get(name).map(|section| section.data).ok_or_else(|| format!("no {name} section"))
    };
    let about = about::parse(section(".about")?).map_err(|error| format!(".about: {error}"))?;
    let modules =
        modules::parse(section(".modules")?).map_err(|error| format!(".modules: {error}"))?;
    let flags = core::str::from_utf8(section(".flags")?)
        .map_err(|_| String::from(".flags is not UTF-8 text"))?
        .trim_matches(|c: char| c.is_whitespace() || c == '\0');
    Ok((Image { about, flags: String::from(flags) }, modules))
}

/// The image at `path`, noting why it cannot be read.
fn image(disk: &Disk<'_>, path: &str, problems: &mut Vec<String>) -> Option<Image> {
    let bytes = match disk.read_file(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return None,
        Err(status) => {
            problems.push(format!("{path} cannot be read: {status}"));
            return None;
        }
    };
    match read_image(&bytes) {
        Ok((image, _)) => Some(image),
        Err(why) => {
            problems.push(format!("{path} is damaged: {why}"));
            None
        }
    }
}

/// One slot's folder, `EFI/Dukovo/<letter>`.
fn slot(disk: &Disk<'_>, letter: &str, problems: &mut Vec<String>) -> SlotFiles {
    let folder = format!("EFI/Dukovo/{letter}");
    let bytes = match disk.read_file(&format!("{folder}/startup.efi")) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return unreadable("its startup image is missing"),
        Err(status) => {
            problems.push(format!("{folder}/startup.efi cannot be read: {status}"));
            return unreadable("its startup image cannot be read");
        }
    };
    let (image, modules) = match read_image(&bytes) {
        Ok(read) => read,
        Err(why) => {
            problems.push(format!("{folder}/startup.efi is damaged: {why}"));
            return unreadable("its startup image is damaged");
        }
    };
    let named = core::iter::once(&modules.kernel).chain(modules.modules.iter().map(|m| &m.file));
    for file in named {
        if !disk.exists(&format!("{folder}/{}", file.name)) {
            problems.push(format!("{folder}/{} is missing", file.name));
            return unreadable("a file its startup image names is missing");
        }
    }
    let firmware = disk
        .read_file(&format!("{folder}/firmware.env"))
        .ok()
        .flatten()
        .and_then(|block| slots::firmware::Named::decode(&block))
        .map(|named| named.set);
    SlotFiles::Whole(SlotImage {
        image,
        firmware,
        microcode: disk.exists(&format!("{folder}/microcode")),
        memtest: disk.exists(&format!("{folder}/memtest.efi")),
    })
}

/// Rescue's files: `boot/rescue`, or `boot/rescue.old` while a new copy is
/// switched in. Rescue is there when its folder holds `startup/live.efi`
/// and `system`.
fn rescue_files(disk: &Disk<'_>, problems: &mut Vec<String>) -> Option<RescueFiles> {
    ["boot/rescue", "boot/rescue.old"].into_iter().find_map(|folder| {
        if !disk.exists(&format!("{folder}/system")) {
            return None;
        }
        let image = image(disk, &format!("{folder}/startup/live.efi"), problems)?;
        Some(RescueFiles {
            old: folder == "boot/rescue.old",
            image,
            memtest: disk.exists(&format!("{folder}/startup/memtest")),
        })
    })
}

/// The partition that has Windows Boot Manager: this one first, then every
/// other partition of the machine's disks, which [`file::file_systems`]
/// has the firmware open first.
fn windows(firmware: &Firmware, disk: &Disk<'_>) -> Option<Handle> {
    if disk.exists(WINDOWS) {
        return Some(disk.handle());
    }
    let others = file::file_systems(firmware).ok()?;
    others.into_iter().filter(|&handle| handle != disk.handle()).find(|&handle| {
        Volume::open(firmware, handle)
            .is_ok_and(|volume| volume.open_file(&WINDOWS.replace('/', "\\")).is_ok())
    })
}
