// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A machine whose disk stands still for a while writes everything before it
//! powers off (ADR 0947). QEMU holds back what is written to a Btrfs disk from
//! when a file of half a MiB is to be written to it. This test's kernel gives
//! an end that comes no further 3 seconds (90 outside the test), and must say
//! then that it goes on, as the disk still has requests. The disk stays held
//! for several times that long, and then writes again. Linux's `btrfs check`
//! must find it sound, and `btrfs restore` the whole file, as the checksum
//! kept beside it says. `stuck-end` tests an end with nothing at work.
//!
//! The lock checker is on. The machine starts from a USB stick, whose thread
//! looks at its drive every 2 seconds, and so several times before the end
//! that is held back: the checker has then seen each lock the thread takes,
//! and reports an end that waits for a disk with one of them held.

use std::time::Duration;

use super::super::*;

pub const CASE: Case = Case {
    name: "slow-end",
    about: "a power-off that waits for a disk is not cut short: the kernel says that it comes no further, goes on as the disk has requests, and the disk holds the whole file written last (ADR 0947); with the lock checker on",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep selftest=slow-end init-after-selftest console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: slow_end,
    disks: DISKS,
    second: None,
};

/// The disk, `vda`.
const DISKS: &[Disk] = &[Disk {
    kib: 256 * 1024,
    fat: ZEROS,
    cluster: 0,
    label: "",
    table: Table::None,
    bus: Bus::Virtio,
    sector: 512,
    device: "",
    errors: None,
    read_only: false,
    check: file_whole,
}];

/// The bytes a second the disk writes while it is held back. QEMU lets the
/// first request through, and the next waits for days.
const HELD: &str = "1";
/// For how long the disk stays held once the kernel has said that the end goes
/// on: several times the 3 seconds it gives an end that comes no further, with
/// the time the report takes on the serial console.
const HOLD: Duration = Duration::from_secs(12);

fn slow_end(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("selftest slow-end: an end may come no further for 3 s")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    vm.type_text(
        "mkfs-btrfs -q vda && mkdir /tmp/d && mount vda /tmp/d && cd /tmp/d && \
         echo \"mounted: $((40 + 2))\"\n",
    )?;
    vm.expect_screen(&["mounted: 42"])?;
    vm.monitor(&format!("block_set_io_throttle disk0 0 0 {HELD} 0 0 0"))?;
    vm.type_text(
        "head -c 524288 /devices/urandom > random && sha256sum random > sum && poweroff\n",
    )?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect(&format!("Power: the power-off{SLOW_END}"))?;
    vm.expect("Power: the power-off goes on, as ")?;
    std::thread::sleep(HOLD);
    // Without a limit again. A machine that was ended has no monitor.
    vm.monitor("block_set_io_throttle disk0 0 0 0 0 0 0")?;
    vm.expect("Power: powering off (ACPI S5, through uACPI)")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Checks the disk with Linux's `btrfs check`, and the file on it against its
/// checksum.
fn file_whole(disk: &DiskImage, log: &str) -> Result<(), String> {
    btrfs_checked(disk, log)?;
    let restored = btrfs_restore(disk)?;
    let mut sums = std::process::Command::new("sha256sum");
    let checked = host_tool(sums.args(["--check", "--strict", "sum"]).current_dir(&restored))
        .map(drop)
        .map_err(|err| format!("{}: the file is not as written: {err}", disk.path.display()));
    let _ = std::fs::remove_dir_all(&restored);
    checked
}
