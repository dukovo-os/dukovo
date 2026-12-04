// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Starting what the plan says (design 3.6.6).
//!
//! [`Starter::run`] makes the firmware calls for one [`Launch`]: an image
//! is loaded from its file's device path, given its request as load
//! options and started; Windows and the memory test are images with other
//! options; the firmware's settings are asked for through `OsIndications`
//! and a reset; the stick's "Boot from first disk" starts the first image
//! of the firmware's boot list that is a file on another disk
//! ([`first_disk`]). It
//! returns only when nothing started or what started came back, with the
//! reason in words for the could-not-start screen: the image's exit data
//! (the stub says there what it could not do), else the firmware's status,
//! else "The firmware gave no reason." The writes that come before a start
//! are `main.rs`'s, in the order `Plan::start` gives.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::iter;

use boot_manager::first_disk::{self, Node, Reach};
use boot_manager::plan::Launch;
use boot_manager::sbat;
use boot_manager::words::Fixed;
use efiapi::devpath::DevicePath;
use efiapi::file::{self, Volume};
use efiapi::image::{self, Exit};
use efiapi::{Firmware, Handle, Status, reset, vars};
use startup_image::request;

/// Windows Boot Manager's file, on the partition that has it.
const WINDOWS: &str = "\\EFI\\Microsoft\\Boot\\bootmgfw.efi";

/// The firmware's own fallback loader, which "Boot from first disk" looks
/// for on the other disks.
const FALLBACK_LOADER: &str = "\\EFI\\BOOT\\BOOTX64.EFI";

/// Where the program starts things from.
pub struct Starter<'fw> {
    firmware: &'fw Firmware,
    /// The partition the boot manager started from.
    device: Handle,
    /// The partition that holds Windows Boot Manager.
    windows: Option<Handle>,
    /// The generation below which a startup image's stub is revoked.
    sbat_level: u32,
    /// Whether Secure Boot is on, which refuses an image with no `.sbat`.
    secure_boot: bool,
}

impl<'fw> Starter<'fw> {
    /// A starter for the partition `device`, which refuses a startup image
    /// whose stub is below `sbat_level`.
    pub fn new(
        firmware: &'fw Firmware,
        device: Handle,
        windows: Option<Handle>,
        sbat_level: u32,
        secure_boot: bool,
    ) -> Starter<'fw> {
        Starter { firmware, device, windows, sbat_level, secure_boot }
    }

    /// Starts `launch`; comes back only with the reason it did not start or
    /// came back.
    pub fn run(&self, launch: &Launch) -> String {
        match launch {
            Launch::Image { path, request } => {
                if let Some(refusal) = self.refusal(path) {
                    return String::from(refusal.text());
                }
                match request::encode(request) {
                    Ok(options) => self.image(self.device, path, &options),
                    Err(error) => format!("the start request cannot be written: {error}"),
                }
            }
            Launch::Windows => match self.windows {
                Some(device) => self.image(device, WINDOWS, &[]),
                None => String::from("Windows Boot Manager is not on any disk."),
            },
            Launch::Memtest { path, options } => {
                self.image(self.device, path, &text_options(options))
            }
            Launch::FirmwareSettings => self.firmware_settings(),
            Launch::FirstDisk => self.first_disk(),
        }
    }

    /// Why the startup image at `path` of this partition must not start,
    /// from its `.sbat`. A file that cannot be read here is left to the
    /// firmware's load, which says why in its own words.
    fn refusal(&self, path: &str) -> Option<sbat::Refusal> {
        let image = Volume::open(self.firmware, self.device)
            .and_then(|volume| volume.open_file(path))
            .and_then(|mut file| file.read_to_vec())
            .ok()?;
        sbat::check(&image, self.sbat_level, self.secure_boot).err()
    }

    /// Loads the file `path` of the partition `device` and starts it.
    fn image(&self, device: Handle, path: &str, options: &[u8]) -> String {
        let loaded = DevicePath::of_handle(self.firmware, device)
            .and_then(|device| DevicePath::file(path).map(|file| device.join(&file)))
            .and_then(|full| self.load(&full, options));
        match loaded {
            Ok(exit) => reason(&exit),
            Err(status) if self.secure_boot && policy_refused(status) => {
                String::from(Fixed::SecureBootRefused.text())
            }
            Err(status) => format!("{path}: {status}"),
        }
    }

    /// Loads the image at `path`, sets its load options and runs it.
    fn load(&self, path: &DevicePath, options: &[u8]) -> efiapi::Result<Exit> {
        let mut child = image::load_image(self.firmware, path)?;
        if !options.is_empty() {
            child.set_load_options(options)?;
        }
        Ok(child.start())
    }

    /// Sets bit 0 of `OsIndications` and resets, which starts the firmware's
    /// own setup. Returns only when the variable cannot be set.
    fn firmware_settings(&self) -> String {
        let indications = vars::os_indications(self.firmware).unwrap_or(0);
        match vars::set_os_indications(self.firmware, indications | 1) {
            Ok(()) => reset::cold(self.firmware),
            Err(status) => format!("the firmware's settings cannot be asked for: {status}"),
        }
    }

    /// The first entry of `BootOrder` that starts a file on another disk
    /// and loads ([`first_disk::reach`]), else the fallback loader of the
    /// first other disk that is not another stick; else the words of
    /// `live.cfg.in`.
    fn first_disk(&self) -> String {
        let own =
            DevicePath::of_handle(self.firmware, self.device).map_or_default(|path| nodes(&path));
        let own = first_disk::disk(&own);
        let volumes: Vec<(Handle, DevicePath)> = file::file_systems(self.firmware)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|handle| Some((handle, DevicePath::of_handle(self.firmware, handle).ok()?)))
            .collect();
        let volume_nodes: Vec<Vec<Node>> = volumes.iter().map(|(_, path)| nodes(path)).collect();
        let order = vars::boot_order(self.firmware).unwrap_or_default();
        for number in order {
            let Ok(Some(option)) = vars::boot_option(self.firmware, number) else { continue };
            let path = &option.device_path;
            let path = match first_disk::reach(option.attributes, &nodes(path), &volume_nodes, own)
            {
                None => continue,
                Some(Reach::AsItIs) => path.clone(),
                Some(Reach::Volume(index)) => volumes[index].1.join(&path.without_first()),
            };
            if let Ok(exit) = self.load(&path, &option.optional_data) {
                return reason(&exit);
            }
        }
        for ((handle, _), path) in volumes.iter().zip(&volume_nodes) {
            if *handle == self.device || first_disk::disk(path) == own {
                continue;
            }
            let Ok(volume) = Volume::open(self.firmware, *handle) else { continue };
            let has = |path: &str| volume.open_file(path).is_ok();
            if has(FALLBACK_LOADER) && !has("\\boot\\live.efi") {
                return self.image(*handle, FALLBACK_LOADER, &[]);
            }
        }
        String::from(Fixed::NoOtherDisk.text())
    }
}

/// Whether `status` from LoadImage is the platform's policy refusing the
/// image, which under Secure Boot is its signature: a firmware that defers
/// a refused image says `EFI_SECURITY_VIOLATION`, one that denies it, as
/// OVMF does for a disk, `EFI_ACCESS_DENIED` (UEFI 2.10, 7.4.1). The screen
/// says the same words for both.
fn policy_refused(status: Status) -> bool {
    status == Status::SECURITY_VIOLATION || status == Status::ACCESS_DENIED
}

/// Why a start came back: what the image said, else the firmware's status.
fn reason(exit: &Exit) -> String {
    if !exit.message.is_empty() {
        exit.message.clone()
    } else if exit.status.is_error() {
        format!("{}", exit.status)
    } else {
        String::from(Fixed::NoReason.text())
    }
}

/// A command line as an EFI program reads load options: UTF-16LE with a NUL.
fn text_options(text: &str) -> Vec<u8> {
    if text.is_empty() {
        return Vec::new();
    }
    text.encode_utf16().chain(iter::once(0)).flat_map(u16::to_le_bytes).collect()
}

/// The nodes of `path`, as [`first_disk`] reads them.
fn nodes(path: &DevicePath) -> Vec<Node> {
    path.nodes().map(|node| (node.kind, node.subtype, node.data.to_vec())).collect()
}
