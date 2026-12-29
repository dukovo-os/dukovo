// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files mapped shared to write them, on disks (ADR 1420). The program of
//! userspace/posix/mapped.c stores to files of a Btrfs that compresses with
//! zstd, an ext4 and a FAT32, through mappings of one and of several
//! processes and beside syncs, cuts and removals, and reads each back from
//! the disk; of one file on each it stores to twice what memory has room
//! for. The host's `btrfs check`, `e2fsck` and `fsck.fat` find each
//! filesystem sound. The `posix` test runs the same program in memory, and
//! the `linux-programs` test runs it as a Linux program.

use super::super::*;

/// The test.
pub const CASE: Case = Case {
    name: "mapped-files",
    about: "Files mapped shared to write them (ADR 1420): what programs store is in the file at once and on the disk after a sync, on a Btrfs that compresses, an ext4 and a FAT32, beside other programs, syncs, cuts and removals and with a file twice the size of free memory; btrfs check, e2fsck and fsck.fat find each filesystem sound",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep -- --compress nvme0n1 --posix /system/tests/posix/mapped --disk \
              /volumes/nvme0n1 /volumes/vda /volumes/sda",
    cpus: 4,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: mapped,
    disks: DISKS,
    second: None,
};

/// The size of each disk in KiB: more than twice the machine's memory. The
/// host keeps only what is written to them.
const KIB: u64 = 3 << 20;

/// The disks, `nvme0n1`, `vda` and `sda` in the order the kernel finds
/// them.
const DISKS: &[Disk] = &[
    Disk { kib: KIB, ..btrfs_disk(Bus::Nvme(0), 4096, BTRFS_NEW, btrfs_checked) },
    ext4_disk(KIB, 4096, "RADIXEXT4", Bus::Virtio, 512, ext4_checked),
    fat_disk(KIB, 32, "RADIXFAT", Table::None, Bus::Sata),
];

/// The program works in each volume, with no check failed.
fn mapped(vm: &mut Vm, case: &Case) -> Result<(), String> {
    volumes_mounted(vm, case)?;
    vm.expect_ahead("spark: started /system/tests/posix/mapped as process ")?;
    for name in volume_names(case.disks) {
        vm.expect(&format!("mapped: in /volumes/{name}"))?;
        vm.expect("mapped: removed")?;
    }
    let code = program_line(vm, "(/system/tests/posix/mapped) exited with code ")?;
    let log = vm.log();
    let failed: Vec<&str> = log.lines().filter(|line| line.contains("mapped: FAILED: ")).collect();
    if !failed.is_empty() {
        return Err(format!("mapped failed: {}", failed.join("; ")));
    }
    if code != "0x0" || !log.contains("mapped: every check passed") {
        return Err(format!("mapped exited with code {code}"));
    }
    vm.expect("spark: nothing more to do; waiting")
}
