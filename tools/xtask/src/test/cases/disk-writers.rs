// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Many programs writing raw to three disks of one virtio SCSI adapter at
//! once, whose queue takes 16 commands, on four CPUs, at the console as
//! root: 16 of them on each disk, each writing the same random MiB to a
//! place of its own 16 times. Each MiB goes as many commands at once, so
//! the adapter's queue is full from start to end, and the disks take its
//! room from one another each time a command ends. A request that finds the
//! queue full waits for room, whichever disk filled it: no write fails,
//! the kernel logs no failed request, and every place holds what was
//! written.

use super::super::*;

/// Three disks of 16 MiB at targets of one virtio SCSI adapter.
const DISKS: &[Disk] = &[
    Disk { kib: 16 * 1024, ..raw_disk(Bus::Scsi(0), written) },
    Disk { kib: 16 * 1024, ..raw_disk(Bus::Scsi(1), written) },
    Disk { kib: 16 * 1024, ..raw_disk(Bus::Scsi(2), written) },
];

pub const CASE: Case = Case {
    name: "disk-writers",
    about: "many programs writing raw to three disks of one virtio SCSI adapter at once, whose queue takes 16 commands: 16 on each disk, on four CPUs, each writing a random MiB to its own place 16 times; no write fails, and every place holds what was written",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "console-sign-in=off",
    cpus: 4,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &["-global", "virtio-scsi-device.virtqueue_size=16"],
    script: disk_writers,
    disks: DISKS,
    second: None,
};

/// The places written on each disk.
const PLACES: &str = "0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15";

/// The writers, in a subshell, which says nothing of the jobs that end.
/// The result's label is in the typed command only before its `$(`, so
/// the screen shows the line only once the command has run.
fn write() -> String {
    format!(
        "clear; head -c 1048576 /devices/urandom > /tmp/pattern; : > /tmp/failed; \
         (for d in sda sdb sdc; do for n in {PLACES}; do \
         (for turn in {PLACES}; do dd if=/tmp/pattern of=/devices/$d bs=1M seek=$n conv=notrunc \
         2> /devices/null || echo $d $n >> /tmp/failed; done) & done; done; wait); \
         echo \"failed $(wc -l < /tmp/failed | tr -d ' ')\""
    )
}

/// Compares each place of each disk with what was written there.
fn compare() -> String {
    format!(
        "clear; echo \"same $(for d in sda sdb sdc; do for n in {PLACES}; do \
         dd if=/devices/$d bs=1M skip=$n count=1 2> /devices/null | cmp - /tmp/pattern && \
         echo yes; done; done | grep -c yes)\""
    )
}

fn disk_writers(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;

    answer_prompt(vm, "#", &write())?;
    // With a request that waits for ever, the prompt never comes back.
    answer_prompt_within(vm, "#", "echo finished", 300)
        .map_err(|err| format!("a writer never ended: {err}"))?;
    vm.expect_screen(&["failed 0", "finished"])?;
    answer_prompt(vm, "#", &compare())?;
    answer_prompt_within(vm, "#", "echo compared", 120)?;
    vm.expect_screen(&["same 48", "compared"])?;
    let log = vm.log();
    let failed = |line: &&str| line.contains("Disk: sd") && line.contains(" failed");
    if let Some(line) = log.lines().find(failed) {
        return Err(format!("a request failed: {line}"));
    }

    vm.type_text("poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Checks that every MiB of a disk is the same as its first, and not what
/// the disk held before the boot.
fn written(disk: &DiskImage, _log: &str) -> Result<(), String> {
    let got = std::fs::read(&disk.path)
        .map_err(|err| format!("reading {}: {err}", disk.path.display()))?;
    let (first, rest) = got.split_at(1 << 20);
    if raw_bytes(disk.bytes).starts_with(first) {
        return Err(format!("{}: nothing was written", disk.path.display()));
    }
    match rest.chunks(1 << 20).position(|place| place != first) {
        Some(at) => Err(format!("{}: MiB {} is not as written", disk.path.display(), at + 1)),
        None => Ok(()),
    }
}
