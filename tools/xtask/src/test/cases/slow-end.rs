// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A machine whose disk is very slow writes everything before it powers off
//! (ADR 0947). QEMU lets a Btrfs disk write 24 KiB a second from when a file
//! of half a MiB is to be written to it, so that each request of 128 KiB takes
//! it longer than the 3 seconds this test's kernel gives an end that comes no
//! further (90 outside the test). The kernel must say that and go on, as the
//! disk still has requests. Linux's `btrfs check` must then find the disk
//! sound, and `btrfs restore` the whole file, as the checksum kept beside it
//! says. `stuck-end` tests an end with nothing at work.

use super::super::*;

pub const CASE: Case = Case {
    name: "slow-end",
    about: "a power-off that waits for a very slow disk is not cut short: the kernel says that it comes no further, goes on as the disk has requests, and the disk holds the whole file written last (ADR 0947)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "selftest=slow-end init-after-selftest console-sign-in=off",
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

/// The disk's speed while the machine powers off: bytes a second written.
const SLOW: &str = "24576";

fn slow_end(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("selftest slow-end: an end may come no further for 3 s")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    vm.type_text(
        "mkfs-btrfs -q vda && mkdir /tmp/d && mount vda /tmp/d && cd /tmp/d && \
         echo \"mounted: $((40 + 2))\"\n",
    )?;
    vm.expect_screen(&["mounted: 42"])?;
    vm.monitor(&format!("block_set_io_throttle disk0 0 0 {SLOW} 0 0 0"))?;
    vm.type_text(
        "head -c 524288 /devices/urandom > random && sha256sum random > sum && poweroff\n",
    )?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect(&format!("Power: the power-off{SLOW_END}"))?;
    vm.expect("Power: the power-off goes on, as ")?;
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
