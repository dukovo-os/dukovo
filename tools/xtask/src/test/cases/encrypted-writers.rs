// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Many threads writing raw to four encrypted disks at once (ADR 0976),
//! behind an IOMMU, on four CPUs, at the console as root: a SATA disk, an
//! NVMe namespace, a disk of a SCSI adapter whose queue takes 16 commands,
//! and a virtio disk. Each thread writes 1 MiB at a time, which goes out in
//! parts, the next one encrypted while the disk writes those before it, in
//! pages that are used again as soon as the disk is done with them; there
//! are more writers than a queue has room for, and none may wait for ever.
//! A sector of the SATA disk cannot be written: the one write that holds it
//! fails each time, and what its error stops goes again and arrives whole.
//! Every other MiB reads back as it was written, and on the host none of it
//! is on the disks in plain.

use super::super::*;
use super::update_stage::{power_off, run, type_command};

/// The test.
pub const CASE: Case = Case {
    name: "encrypted-writers",
    about: "many threads writing raw to four encrypted disks at once, behind an IOMMU: a SATA disk with a sector that cannot be written, an NVMe, a SCSI and a virtio disk, each written 1 MiB at a time by 16 threads, in parts encrypted while the disk writes those before them; only the writes of the bad sector fail, everything else reads back as written, and nothing is on the disks in plain (ADR 0976)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "console-sign-in=off",
    cpus: 4,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[
        "-device",
        "intel-iommu,intremap=on",
        "-global",
        "virtio-scsi-device.virtqueue_size=16",
        "-global",
        "virtio-scsi-pci.disable-legacy=on",
        "-global",
        "virtio-scsi-pci.iommu_platform=on",
    ],
    script: encrypted_writers,
    disks: DISKS,
    second: None,
};

/// What the writers write of each disk, in MiB, past the header that
/// *encrypt* makes of a LUKS2 volume.
const SPAN_MIB: u64 = 32;
const DATA_MIB: u64 = 16;

/// Every second write starts within a page. On a volume of 4096-byte units
/// it is copied first, so all disks but one have 512-byte units, which
/// *encrypt* chooses for a volume that is not whole pages long.
const DISKS: &[Disk] = &[
    Disk { errors: Some(bad_sector), ..encrypted_disk(Bus::Sata) },
    encrypted_disk(Bus::Nvme(0)),
    Disk { kib: (DATA_MIB + SPAN_MIB) * 1024, ..encrypted_disk(Bus::Scsi(0)) },
    Disk { device: ",disable-legacy=on,iommu_platform=on", ..encrypted_disk(Bus::Virtio) },
];

const fn encrypted_disk(bus: Bus) -> Disk {
    Disk { kib: (DATA_MIB + SPAN_MIB) * 1024 + 1, ..raw_disk(bus, nothing_plain) }
}

/// The threads that write each disk, and how often each writes its MiBs.
const WRITERS: u64 = 16;
const ROUNDS: u64 = 8;

/// blkdebug's rules for the SATA disk: a write of one sector fails, in the
/// middle of the sixth MiB of the volume.
fn bad_sector(_: usize) -> String {
    let sector = ((DATA_MIB + 5) * 2 + 1) * 1024;
    format!("[inject-error]\nevent = \"write_aio\"\nerrno = \"5\"\nsector = \"{sector}\"\n")
}

fn encrypted_writers(vm: &mut Vm, case: &Case) -> Result<(), String> {
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    let names = disk_names(case.disks);
    run(vm, "umask 077; echo passphrase > /tmp/key; echo \"key: $?\"", &["key: 0"])?;
    for name in &names {
        run(
            vm,
            &format!(
                "encrypt format {name} --yes --passphrase-file /tmp/key && unlock {name} \
                 < /tmp/key && echo \"ready: $((6 * 7))\""
            ),
            &["ready: 42"],
        )?;
    }
    let all = names.join(" ");
    type_command(
        vm,
        &format!(
            "(for d in {all}; do /system/tests/posix/diskwrite /devices/$d-unlocked {WRITERS} \
             {SPAN_MIB} {ROUNDS} & done; wait)"
        ),
    )?;
    // With a request that waits for ever, the prompt never comes back.
    answer_prompt_within(vm, "#", "", 300).map_err(|err| format!("a writer never ended: {err}"))?;
    for (index, name) in names.iter().enumerate() {
        let failed = if index == 0 { ROUNDS } else { 0 };
        vm.expect_screen(&[&format!(
            "diskwrite: /devices/{name}-unlocked read back as written, {failed} writes failed"
        )])?;
    }
    power_off(vm)
}

/// Checks a disk after the boot: it was written, and no page of it holds
/// what diskwrite wrote, whose words rise by the same step.
fn nothing_plain(disk: &DiskImage, _log: &str) -> Result<(), String> {
    const STEP: u64 = 0x9e37_79b9_7f4a_7c15;
    let shown = disk.path.display();
    let held = std::fs::read(&disk.path).map_err(|err| format!("reading {shown}: {err}"))?;
    let data = &held[(DATA_MIB as usize) << 20..];
    if raw_bytes(disk.bytes)[held.len() - data.len()..] == *data {
        return Err(format!("{shown}: nothing was written"));
    }
    let word = |bytes: &[u8]| bytes.first_chunk().map_or(0, |bytes| u64::from_le_bytes(*bytes));
    let plain = |page: &[u8]| word(&page[8..]).wrapping_sub(word(page)) == STEP;
    match data.chunks(4096).position(plain) {
        Some(at) => Err(format!("{shown} holds a page that is not encrypted, {at} from the start")),
        None => Ok(()),
    }
}
