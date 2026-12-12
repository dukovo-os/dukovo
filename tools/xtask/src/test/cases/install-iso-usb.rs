// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! As *install-dvd*, from the ISO written whole to a USB stick, as people
//! write a Linux ISO (ADR 1117): the firmware starts it under UEFI, Spark
//! finds the ISO 9660 volume labelled DUKOVO_LIVE on the stick's disk,
//! which has no partitions, and mounts it as the live medium, and the
//! live system installs Dukovo onto a blank disk from the signed release
//! on it. The installer names the stick, not a disc. The second boot is
//! from that disk alone, where alice signs in and finds the install's
//! settings.

use super::super::*;

pub const CASE: Case = Case {
    name: "install-iso-usb",
    about: "The ISO written to a USB stick boots under UEFI into the live system, which takes the stick's ISO 9660 volume as its medium and installs Dukovo onto a blank disk from the signed release on it; the disk then boots alone, where alice signs in and finds the install's settings",
    firmware: Firmware::Uefi,
    media: Media::UsbIso,
    // The live menu entry has its own flags, `live` and
    // `console-sign-in=off`, before these.
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Live,
    cpu_model: None,
    qemu: &[],
    script: install,
    disks: super::install_uefi::INSTALL_DISKS,
    second: Some(SecondBoot {
        cmdline: "",
        before: super::install_uefi::nothing,
        script: super::install_uefi::installed,
    }),
};

/// The first boot, from the stick: the live system installs Dukovo onto
/// `vda` as the answers file says, then powers off.
fn install(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    super::install_uefi::live_shell(vm)?;
    super::install_uefi::install_from(vm, super::install_uefi::ANSWERS, None, "stick")
}
