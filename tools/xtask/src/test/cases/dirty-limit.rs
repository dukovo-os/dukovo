// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A write faster than its disk cannot fill memory (ADR 0547), and neither
//! can a read. In a machine of 1 GiB, `dd` fills a Btrfs on a disk of
//! 1.5 GiB, more than the memory, from the console. While it writes, the
//! data that waits to be written (`dirty` in /processes/meminfo) stays
//! under a fifth of memory and a write's worth; nothing runs out of memory,
//! and `dd` ends with no space left. The file is then read back whole, 64
//! MiB a call, which is more than memory takes of it: its own pages go as
//! it is read. The system goes on, and once the file goes a write fits
//! again. The host's `btrfs check` finds the full filesystem sound.

use super::super::*;
use super::install_uefi::wait_for_screen;

/// The test.
pub const CASE: Case = Case {
    name: "dirty-limit",
    about: "A write faster than its disk cannot fill memory (ADR 0547): in 1 GiB, dd fills a Btrfs of 1.5 GiB from the console; the data waiting to be written stays under a fifth of memory, nothing runs out of memory, dd ends with no space left, the file is read back whole, a write fits again once the file goes, and Linux's btrfs check finds the filesystem sound",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "console-sign-in=off",
    cpus: 2,
    // As every other normal boot has: the test image and the services leave
    // no fifth of 512 MiB for the data that waits, so the out-of-memory
    // policy would stop a service whatever the limit does.
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: fill,
    disks: DISKS,
    second: None,
};

/// The disk, `vda`, larger than the machine's memory.
const DISKS: &[Disk] = &[Disk {
    kib: 1536 * 1024,
    fat: ZEROS,
    cluster: 0,
    label: "",
    table: Table::None,
    bus: Bus::Virtio,
    sector: 512,
    device: "",
    errors: None,
    read_only: false,
    check: btrfs_checked,
}];

/// What the line typed takes: `dd` in the background until the disk is
/// full, the largest `dirty` seen every fifth of a second while it runs,
/// and whether that stayed under a fifth of `total` and one write of
/// `dd`'s, 1 MiB, which the limit lets each writer finish.
const FILL: &str = "clear; rm -f /tmp/dd.status; (dd if=/devices/zero of=/tmp/d/fill bs=1M \
                    > /tmp/dd.out 2>&1; echo $? > /tmp/dd.status) & most=0; while [ ! -s \
                    /tmp/dd.status ]; do d=$(awk '/^dirty:/ {print $2}' /processes/meminfo); \
                    [ \"$d\" -gt \"$most\" ] && most=$d; sleep 0.2; done; total=$(awk \
                    '/^total:/ {print $2}' /processes/meminfo); grep 'No space' /tmp/dd.out; \
                    echo \"most dirty $most KiB of $total\"; [ \"$most\" -le $((total / 5 + \
                    1024)) ] && echo \"under: $((40 + 2))\"; echo \"filled: $((100 + $(cat \
                    /tmp/dd.status)))\"";

/// How long filling the disk may take, in seconds, on a machine without
/// KVM.
const FILL_SECONDS: u64 = 300;

/// What the line typed reads the file back with, from the disk: the mount
/// anew leaves none of it in memory.
const READ: &str = "clear; umount /tmp/d && mount vda /tmp/d && size=$(stat -c %s /tmp/d/fill) && \
                    [ \"$size\" -gt 1073741824 ] && dd if=/tmp/d/fill of=/devices/null bs=64M \
                    2> /dev/null && echo \"read: $((40 + 2))\"";

/// The console: a Btrfs on the disk, filled, read, and written to again.
fn fill(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    vm.type_text(
        "mkfs-btrfs -q vda && mkdir /tmp/d && mount vda /tmp/d && echo \"mounted: $((40 + 2))\"\n",
    )?;
    vm.expect_screen(&["mounted: 42"])?;
    // `dd` ends with status 1, shown as 101 so that the line typed does
    // not hold what the test waits for.
    vm.type_text(&format!("{FILL}\n"))?;
    wait_for_screen(vm, "filled: 1", FILL_SECONDS).map_err(|err| {
        // What the kernel said of memory and of the files while the disk
        // filled, which the end of the serial log may no longer hold.
        let log = vm.log();
        let said: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("Out of memory") || line.contains("Files: "))
            .take(8)
            .collect();
        format!(
            "{err}; the kernel said: {}",
            if said.is_empty() { "nothing of memory".into() } else { said.join(" | ") }
        )
    })?;
    vm.expect_screen(&["No space left on device", "most dirty ", "under: 42", "filled: 101"])?;
    vm.type_text(&format!("{READ}\n"))?;
    wait_for_screen(vm, "read: 42", FILL_SECONDS)?;
    // The system goes on, and the room comes back.
    vm.type_text(
        "clear; rm /tmp/d/fill && sync && dd if=/devices/zero of=/tmp/d/after bs=1M count=64 \
         2> /dev/null && sync && echo \"written: $((40 + 2))\"\n",
    )?;
    wait_for_screen(vm, "written: 42", 120)?;
    if let Some(line) = vm.log().lines().find(|line| line.contains("Out of memory")) {
        return Err(format!(
            "memory ran out while the disk filled or was read: {}",
            line.trim()
        ));
    }
    vm.type_text("umount /tmp/d && poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
