// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A machine with 2 GiB of memory, under UEFI (design 1.2 step 1a, 7): the
//! kernel loads at 16 MiB (its linker script), the range the stub must be
//! able to take from the firmware, and starts. The design asks for OVMF to
//! place its boot services data at 1 MiB to 32 MiB, over that range, by a
//! "-device loader" blob or another way the case names. No such way is
//! known to make OVMF's allocator take the range (it allocates from the top
//! of the memory below 4 GiB), and an argument that does nothing would
//! pass for a test of it, so this case sets only the memory: the machine
//! has the size the design names, and the kernel starts through the boot
//! manager and the stub. The case that forces the range waits for a way
//! that has been seen to work.

use super::super::*;
use super::update_stage::{power_off, started};

/// The test.
pub const CASE: Case = Case {
    name: "boot-manager-memory",
    about: "an installed system with 2 GiB of memory starts through the boot manager and the stub, the kernel loaded at 16 MiB (design 1.2 step 1a)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "2G",
    reboot: false,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: boot_manager_memory,
    disks: &[],
    second: None,
};

/// The `boot-manager-memory` test.
fn boot_manager_memory(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    started(vm, 'a')?;
    power_off(vm)
}
