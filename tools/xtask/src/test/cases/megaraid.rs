// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two MegaRAID controllers of QEMU's (ADR 0664): a SAS 1078
//! (`megasas`) in RAID mode with one volume at target 0, and a SAS 2108
//! (`megasas-gen2`) in JBOD mode passing one disk through, at SCSI ID 0,
//! which the firmware numbers 0. The kernel brings both firmwares up,
//! names the volume `sda` and the disk `sdb`, and logs what each
//! controller is and has. From the console as root, the first
//! controller's folder in `/kernel/raid` says it is a SAS1078 in RAID
//! mode whose volume is `sda`, the second's that it is a SAS2108 passing
//! disk 0 through as `sdb`, both run, and *storage raid* names both.
//! The disk's health file and its file of self-tests fail to open, as
//! QEMU's disks keep no log pages.
//!
//! Then root changes the controllers through `control` (ADR 0670). A line
//! that is no change is refused, and so is a write to any other file of
//! the folder. *storage raid blink* has the disk's bay blink, which `disks`
//! then says. A second volume is given to the first controller while the
//! machine runs: QEMU's model sends no event for it, so a *scan* has the
//! kernel ask, and it is `sdd`, after the USB stick the machine started
//! from, `sdc`, with a Btrfs made on it. Mounted, it cannot be deleted.
//! Pulled out from under the mount, it is gone with the next *scan*, and its
//! name with it.
//!
//! QEMU's models differ from a controller's firmware in three ways the
//! kernel meets here. They fail every SCSI command that moves no data,
//! TEST UNIT READY among them, as an internal target failure, so the
//! probe goes on to READ CAPACITY, as Linux's does. They read only the
//! first byte of PD_GET_INFO's mailbox, so of the disks they number by
//! SCSI ID and LUN (`id << 8 | lun`), only one at SCSI ID 0 can be asked
//! about: the disk is there, and the unit tests of `radix-megaraid` take
//! a disk numbered above 255 through to its SCSI ID and LUN. And their
//! PD_GET_INFO drops the INQUIRY answer it asks the disk for and says
//! that every disk is offline, so the disk's line in `disks` is checked
//! for its number and name and not its state, which the unit tests check.

use super::super::*;

/// The two controllers and their disks, which read zeros, so no image is
/// made.
const CONTROLLERS: &[&str] = &[
    "-device",
    "megasas,id=raid0",
    "-drive",
    "driver=null-co,if=none,id=raidvolume,size=64M,read-zeroes=on",
    "-device",
    "scsi-hd,drive=raidvolume,bus=raid0.0,scsi-id=0,lun=0",
    "-device",
    "megasas-gen2,id=raid1,use_jbod=on",
    "-drive",
    "driver=null-co,if=none,id=raiddisk,size=64M,read-zeroes=on",
    "-device",
    "scsi-hd,drive=raiddisk,bus=raid1.0,scsi-id=0,lun=0",
];

pub const CASE: Case = Case {
    name: "megaraid",
    about: "two of QEMU's MegaRAID controllers, a SAS 1078 with a volume and a SAS 2108 in JBOD mode with a disk passed through: the kernel names them sda and sdb, /kernel/raid shows each controller's chip, mode, volume and disk and that both run, storage raid names both, and the disk's health and self-test files fail to open as QEMU's disks keep no log pages (ADR 0664); then the control file refuses what is no change, blinks a bay, and a volume that is added while the machine runs becomes sdd, cannot be deleted while it is mounted, and is gone when it is pulled out (ADR 0670)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CONTROLLERS,
    script: megaraid,
    disks: &[],
    second: None,
};

/// What `/kernel/raid` says, as counts of the lines that match: each
/// line's label is in the typed command only before its `$(`, so the
/// screen shows a line only once the command has run.
const READ_FILES: &str = "clear; \
    echo \"first $(grep -c '^chip SAS1078$' /kernel/raid/0/controller) $(grep -c '^mode raid$' /kernel/raid/0/controller) $(grep -c 'os=sda' /kernel/raid/0/volumes)\"; \
    echo \"second $(grep -c '^chip SAS2108$' /kernel/raid/1/controller) $(grep -c '^mode hba$' /kernel/raid/1/controller) $(grep -c '^id=0.*os=sdb' /kernel/raid/1/disks)\"; \
    echo \"running $(cat /kernel/raid/*/controller | grep -c '^state operational$')\"; \
    echo \"health $(cat /kernel/raid/1/health/0 > /dev/null 2>&1; echo $?)\"; \
    echo \"tests $(cat /kernel/raid/1/test/0 > /dev/null 2>&1; echo $?)\"; \
    echo \"named $(storage raid | grep -c -E '^Controller (0: LSI MegaRAID SAS 8708EM2|1: LSI MegaRAID SAS 9260-8i)')\"";

/// What the `control` files take and refuse. The lines' labels are typed
/// before their `$(`, as in [`READ_FILES`].
const CHANGE: &str = "clear; \
    echo \"nonsense $(echo nonsense 2> /dev/null > /kernel/raid/0/control; echo $?)\"; \
    echo \"other $(echo scan 2> /dev/null > /kernel/raid/0/volumes; echo $?)\"; \
    echo \"blinked $(storage raid blink 0 -c 1 > /dev/null; echo $?) $(grep -c 'blink=on' /kernel/raid/1/disks)\"; \
    echo \"dark $(storage raid blink --off 0 -c 1 > /dev/null; echo $?) $(grep -c 'blink=on' /kernel/raid/1/disks)\"";

/// With the second volume there: the kernel asks for it, and it is used.
const ADDED: &str = "clear; \
    echo \"scanned $(printf scan > /kernel/raid/0/control; echo $?) $(grep -c 'os=sdd' /kernel/raid/0/volumes)\"; \
    mkfs-btrfs -q sdd && mkdir /tmp/second && mount sdd /tmp/second; \
    echo \"deleted $(storage raid delete sdd -c 0 --yes 2>&1 | grep -c 'in use') $(grep -c 'os=sdd' /kernel/raid/0/volumes)\"";

/// With the second volume pulled out.
const PULLED: &str = "clear; \
    echo \"pulled $(printf scan > /kernel/raid/0/control; echo $?) $(grep -c '^target' /kernel/raid/0/volumes) $(ls /devices/sdd 2> /dev/null | wc -l)\"";

/// The size of the second volume.
const SECOND: u64 = 256 << 20;

/// Checks that the kernel's log has a line with every one of `needles`;
/// fails with what it said of the controllers, which a run on CI shows
/// without the serial log.
fn said(log: &str, needles: &[&str]) -> Result<(), String> {
    if log.lines().any(|line| needles.iter().all(|needle| line.contains(needle))) {
        return Ok(());
    }
    let of_them: Vec<&str> = log
        .lines()
        .filter_map(|line| line.find("Disk: ").map(|at| &line[at..]))
        .filter(|line| line.contains("MegaRAID"))
        .collect();
    Err(format!(
        "the kernel never said a line with {needles:?}; of the controllers it said: {}",
        of_them.join(" | ")
    ))
}

fn megaraid(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    let log = vm.log();
    said(
        &log,
        &[
            "Disk: MegaRAID SAS1078 controller at ",
            ": LSI MegaRAID SAS 8708EM2, firmware package ",
            ", 1 volume, 0 pass-through disks, MSI",
        ],
    )?;
    said(
        &log,
        &[
            "Disk: MegaRAID SAS2108 controller at ",
            ": LSI MegaRAID SAS 9260-8i, firmware package ",
            ", 0 volumes, 1 pass-through disk, MSI",
        ],
    )?;
    said(&log, &["Disk: sda is volume 0 of ", " on the MegaRAID controller at "])?;
    said(&log, &["Disk: sdb is pass-through disk 0 of ", " on the MegaRAID controller at "])?;
    if let Some(line) = log.lines().find(|line| {
        line.contains("MegaRAID controller at")
            && (line.contains("could not") || line.contains("did not"))
    }) {
        return Err(format!("a controller was not set up whole: {line}"));
    }

    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    answer_prompt(vm, "#", READ_FILES)?;
    vm.expect_screen(&[
        "first 1 1 1",
        "second 1 1 1",
        "running 2",
        "health 1",
        "tests 1",
        "named 2",
    ])?;

    answer_prompt(vm, "#", CHANGE)?;
    vm.expect_screen(&["nonsense 1", "other 1", "blinked 0 1", "dark 0 0"])?;

    let image = vm.dir().join("megaraid-second.img");
    std::fs::File::create(&image)
        .and_then(|file| file.set_len(SECOND))
        .map_err(|err| format!("making {}: {err}", image.display()))?;
    vm.add_disk_file("second", &image)?;
    vm.monitor("device_add scsi-hd,drive=second,bus=raid0.0,scsi-id=1,lun=0,id=second")?;
    answer_prompt(vm, "#", ADDED)?;
    vm.expect("Disk: sdd is volume 1 of 256 MiB on the MegaRAID controller at ")?;
    vm.expect_screen(&["scanned 0 1", "deleted 1 1"])?;

    vm.monitor("device_del second")?;
    answer_prompt(vm, "#", PULLED)?;
    vm.expect("Disk: sdd is gone: the MegaRAID controller at ")?;
    vm.expect_screen(&["pulled 0 1 0"])
}
