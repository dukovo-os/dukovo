// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob test`: host unit tests and QEMU boot tests.
//!
//! Each boot test is a [`Case`]: a machine (firmware, media, CPUs, memory),
//! kernel flags, and a script that follows the serial console like a person
//! would, waiting for lines, typing commands to `kdb`, and reading the
//! framebuffer console from a screenshot. All cases boot copies of one test
//! image; only the kernel command line in its grub.cfg differs, written
//! into a slot reserved for it.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Seek, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::bundles::{self, TestBundle};
use crate::comes_with::Folder;
use crate::config::{Firmware, Media};
use crate::image::{self, ImageSpec, Menu, crc32};
use crate::process::{self, step};
use crate::qemu::{self, Machine, Serial};
use crate::{
    Args, Context as _, Ctx, Error, Result, VERSION, boot, btrfs, corpus, doctor, fixture, kernel,
    screen, tla, userspace,
};

/// QEMU's exit status after the kernel writes 0x10 to isa-debug-exit.
pub const QEMU_EXIT_SUCCESS: i32 = 33;
/// QEMU's exit status after the kernel writes 0x11 (a panic).
const QEMU_EXIT_PANIC: i32 = 35;
/// QEMU's exit status when the guest restarts under `-no-reboot`.
const QEMU_EXIT_RESET: i32 = 0;
/// QEMU's exit status when the guest powers the machine off.
pub(crate) const QEMU_EXIT_POWER_OFF: i32 = 0;

/// The SSDT `acpi-power` gives QEMU (`src/acpi/power.asl`), and the
/// argument `run_case` replaces with the file it writes it to.
const POWER_AML: &[u8] = include_bytes!("acpi/power.aml");
const POWER_TABLE: &str = "file=power.aml";
/// The SSDT `acpi-thermal` gives QEMU (`src/acpi/thermal.asl`), likewise.
const THERMAL_AML: &[u8] = include_bytes!("acpi/thermal.aml");
const THERMAL_TABLE: &str = "file=thermal.aml";
/// The SSDT of the `framework-ec` case: a Framework EC's ACPI device.
const CROSEC_AML: &[u8] = include_bytes!("acpi/crosec.aml");
const CROSEC_TABLE: &str = "file=crosec.aml";
/// The SSDT `gpio` gives QEMU (`src/acpi/gpio.asl`), likewise.
const GPIO_AML: &[u8] = include_bytes!("acpi/gpio.aml");
const GPIO_TABLE: &str = "file=gpio.aml";
/// The SSDT `i2c` gives QEMU (`src/acpi/i2c.asl`), likewise.
const I2C_AML: &[u8] = include_bytes!("acpi/i2c.aml");
const I2C_TABLE: &str = "file=i2c.aml";
/// The SSDT `usb-c` gives QEMU (`src/acpi/ucsi.asl`), likewise.
const UCSI_AML: &[u8] = include_bytes!("acpi/ucsi.aml");
const UCSI_TABLE: &str = "file=ucsi.aml";
/// The firmware's console redirection table the `serial-firmware` case
/// gives QEMU ([`spcr_table`]), likewise.
const SPCR_TABLE: &str = "file=spcr.acpi";
/// The two ends of a serial line between QEMU's character devices
/// `line0` and `line1`, given as `-chardev`'s argument: a Unix socket in
/// the test's directory that the first listens on and the second connects
/// to, so that a byte one USB serial port sends, the other receives (the
/// `usb-serial` case). QEMU plugs a USB serial port in only once its
/// character device is connected, which a UDP one never is.
const SERIAL_LINE: [&str; 2] = ["<serial line 0>", "<serial line 1>"];
/// A braille display's line, as `-chardev`'s argument: the character
/// device `braille`, a Unix socket `<case>.braille` in the test's
/// directory that QEMU listens on, and the script connects to as the
/// display ([`braille_line`], the `braille` case). QEMU plugs the display
/// in once the script connects.
const BRAILLE_LINE: &str = "<braille line>";
/// The emulated USB CD drive's line (ADR 0447), as `-chardev`'s argument:
/// the character device `discdrive`, a Unix socket `<case>.disc` in the
/// test's directory that QEMU's `usb-redir` listens on, and the script
/// connects to as the drive ([`disc_drive_line`],
/// [`crate::disc_drive::DiscDrive::plug_in`]). QEMU plugs the drive in once
/// the script connects.
const DISC_DRIVE_LINE: &str = "<disc drive line>";
/// The virtual security key's line, as `-chardev`'s argument: the
/// character device `securitykey`, a Unix socket `<case>.key` in the
/// test's directory that QEMU's `usb-redir` listens on, and the script
/// connects to as the key ([`security_key_line`],
/// [`crate::security_key::SecurityKey::plug_in`]). QEMU plugs the key in
/// once the script connects.
const SECURITY_KEY_LINE: &str = "<security key line>";
/// A virtio console port's line, as `-chardev`'s argument: the character
/// device `port`, a Unix socket `<case>.port` in the test's directory
/// that QEMU listens on and the script connects to as the program on the
/// host ([`port_line`], the `virtio-ports` case, ADR 0327).
const PORT_LINE: &str = "<port line>";
/// The machine's TPM, as `-chardev`'s argument: the character device `tpm`,
/// which is swtpm's, a TPM 2.0 in software that the harness starts for the
/// case with no state yet ([`start_tpm`], the `tpm` case). It ends with
/// QEMU, and a restart of the guest resets it as a computer's resets its
/// own. A second boot gets one with the first's state ([`run_tpm`]).
const TPM_LINE: &str = "<tpm line>";
/// In a case's `qemu`, what comes after this boots a second machine, the
/// peer, from the same image beside the first once QEMU has started it:
/// the peer's command line, then its own arguments. The script reaches
/// it through [`Vm::peer`] (the `network-pair` case).
const PEER: &str = "<peer>";
/// The two ends of a network cable between the machines, as `-netdev`'s
/// argument: a stream netdev `cable` on a Unix socket in the test's
/// directory, which the first machine listens on and the peer connects
/// to.
const CABLE: [&str; 2] = ["<cable server>", "<cable client>"];
/// The two ends of a second cable, a netdev `cable2`. The first machine's
/// comes before that of [`CABLE`] among its arguments, so that both are
/// there once the peer boots.
const SECOND_CABLE: [&str; 2] = ["<second cable server>", "<second cable client>"];
/// A `-netdev` argument's value, a netdev `addresses` on a Unix socket
/// `<case>.addresses` in the test's directory, at whose far end the script
/// gives the machines on its network their addresses ([`addresses::give`]).
const ADDRESSES: &str = "<addresses>";
/// A `-object` argument that dumps what goes over the first machine's
/// end of the cable to `<case>.pcap` in the test's directory.
const CABLE_DUMP: &str = "<cable dump>";
/// An `-object` argument that dumps what the card on the netdev `hub0`
/// sends and takes to `<case>.pcap` in the test's directory (the
/// `containers-lan` case).
const HUB_DUMP: &str = "<hub dump>";
/// An `-rtc` argument's value that starts a machine's real-time clock an
/// hour ahead of the host's, which every machine without it starts at the
/// host's time: a machine whose clock timed must set (`network-serve`).
/// It is the date at the time the machine starts, so that a peer that
/// boots a minute after the first is as far ahead as it would be if the
/// two started together.
const RTC_AN_HOUR_AHEAD: &str = "<rtc an hour ahead>";
/// [`RTC_AN_HOUR_AHEAD`]'s kin for a clock a year (365 days) ahead of the
/// host's, as a computer's clock is when a battery or a setting is wrong
/// for that long (`update-clock-ahead`).
const RTC_A_YEAR_AHEAD: &str = "<rtc a year ahead>";
/// A clock a year (365 days) behind the host's (`update-clock-behind`).
const RTC_A_YEAR_BEHIND: &str = "<rtc a year behind>";
/// Seconds in the year of [`RTC_A_YEAR_AHEAD`] and [`RTC_A_YEAR_BEHIND`].
const A_YEAR: i64 = 365 * 86_400;
/// In a case's `qemu`, what comes after this, up to a [`PEER`], is the
/// first boot's alone: a case's second boot runs without it, as a
/// machine that lost a device while it was off (`firmware-fallback`).
pub const FIRST_BOOT_ONLY: &str = "<first boot only>";
/// A [`SecondBoot`]'s command line that boots the image again with the
/// command line it had, as far as the first boot's script wrote it to the
/// image with the monitor's `commit boot` (QEMU otherwise drops what the
/// guest writes to it): an installed system's second boot keeps its root
/// and its slot state.
pub const AS_IT_WAS: &str = "<as it was>";
/// In a case's `qemu`, what the second boot writes to the disk that Dukovo
/// was installed on stays there, so that the host's check of it
/// ([`Disk::check`]) sees it. Without this it is dropped, and the check
/// sees the disk as the install left it. The boot has to end with the
/// system off.
pub const KEEPS_DISK: &str = "<keeps disk>";
/// In a case's `qemu`, the machine runs as under Hyper-V (ADR 0423):
/// with KVM, its CPU has [`HYPERV_CPU`]'s enlightenments and the machine
/// QEMU's VMBus with [`HYPERV_DEVICES`] on it. Without KVM, whose SynIC
/// the VMBus needs, the marker is left out and the machine is a plain
/// one: the script tells the two apart by [`Vm::kvm`].
pub const HYPERV: &str = "<hyperv>";
/// In a case's `qemu`, its [`Bus::Scsi`] disks are on VMware's PVSCSI
/// adapter (QEMU's `pvscsi`, ADR 0424) instead of a virtio SCSI one.
pub const PVSCSI: &str = "<pvscsi>";
/// In a case's `qemu`, its [`Bus::Scsi`] disks are volumes of QEMU's
/// MegaRAID SAS 2108 model (`megasas-gen2`, ADR 0664) instead of disks of
/// a virtio SCSI adapter.
pub const MEGARAID: &str = "<megaraid>";
/// The CPU of a [`HYPERV`] case: the host's, with Hyper-V's CPUID leaves,
/// its hypercalls, reference counter, frequency registers and SynIC.
const HYPERV_CPU: &str =
    "host,hv-relaxed,hv-vpindex,hv-time,hv-synic,hv-runtime,hv-frequencies,hv-stimer";
/// The devices of a [`HYPERV`] case: QEMU's VMBus, and on it the one
/// VMBus device QEMU makes, the dynamic memory service.
const HYPERV_DEVICES: [&str; 4] = ["-device", "vmbus-bridge", "-device", "hv-balloon,id=balloon"];
/// The SMBIOS memory device of the `smbus` case, which QEMU gives in place
/// of its own ([`ddr4_device`]).
const DDR4_DEVICE: &str = "file=ddr4.smbios";
/// The BMC of the `ipmi` and `ipmi-watchdog` cases, as `-device`'s argument:
/// QEMU's `ipmi-bmc-sim` with the sensor data repository and FRU data
/// `run_case` makes ([`cases::ipmi`]).
const IPMI_BMC: &str = "<ipmi bmc>";
/// The release's name, which the kernel's banner gives after its version
/// (`BANNER` in kernel/radix/src/main.rs) and the console's greeting
/// begins with (userspace/defaults/issue), as the welcome banner's version line
/// does above the sign-in prompt (userspace/defaults/console/welcome.toml).
const RELEASE: &str = "Dukovo Server";
/// The first line of the kernel's panic report on the serial port
/// (kernel/radix/src/panic.rs).
const PANIC_BANNER: &str = "==================== RADIX KERNEL PANIC";

/// What the kernel's log says as the out-of-memory policy stops a domain
/// (kernel/radix/src/oom.rs).
const OUT_OF_MEMORY_STOP: &str = "Out of memory: stopped domain `";

/// What the kernel's log says of a power-off, restart or halt that comes no
/// further (kernel/radix/src/user/power.rs), before it says where each thread
/// waits; and then, if it hangs, as the kernel ends the machine all the same.
const SLOW_END: &str = " has come no further for ";
const STUCK_END: &str = "; the machine ends without the rest of ";

/// What the kernel's log says before and after it answers an NMI with where
/// each thread waits (kernel/radix/src/user/power.rs).
const NMI_ANSWER: &str = "Power: an NMI came that nothing expected; ";
const NMI_ANSWER_END: &str = "Power: the answer to the NMI ends here";

/// How the failure of a test begins whose machine should have gone off.
const STILL_RUNNING: &str = "QEMU still running after ";

/// What a test program and the runner of a suite say of a check or a test
/// that failed (userspace/posix/check.h and run.c, ports/mlibc-tests/run.c).
const TEST_FAILED: &str = " FAILED: ";

/// Every library of the kernel workspace with host unit tests.
pub const KERNEL_LIBRARIES: &[&str] = &[
    "radix-abi",
    "radix-acpi",
    "radix-ahci",
    "radix-amdvi",
    "radix-atheros-net",
    "radix-audio",
    "radix-backlight",
    "radix-bitlocker",
    "radix-bootfs",
    "radix-block",
    "radix-bootinfo",
    "radix-bpf",
    "radix-broadcom-net",
    "radix-btrfs",
    "radix-cap",
    "radix-checkpoint",
    "radix-cpuflaws",
    "radix-crosec",
    "radix-crypt",
    "radix-display",
    "radix-elf",
    "radix-ena",
    "radix-exfat",
    "radix-ext4",
    "radix-fat",
    "radix-fuse",
    "radix-fbcon",
    "radix-fdc",
    "radix-gpio",
    "radix-gve",
    "radix-hda",
    "radix-hyperv",
    "radix-i2c",
    "radix-ide",
    "radix-hal",
    "radix-hid",
    "radix-hw",
    "radix-input",
    "radix-intel-net",
    "radix-iopt",
    "radix-ipmi",
    "radix-ipc",
    "radix-iso9660",
    "radix-kdb",
    "radix-klog",
    "radix-linux",
    "radix-look",
    "radix-lockdep",
    "radix-ksyms",
    "radix-mana",
    "radix-mca",
    "radix-megaraid",
    "radix-microcode",
    "radix-mm",
    "radix-net",
    "radix-nic",
    "radix-ntfs",
    "radix-nvme",
    "radix-packet",
    "radix-posix",
    "radix-pstate",
    "radix-pvscsi",
    "radix-random",
    "radix-realtek-net",
    "radix-relocs",
    "radix-rge-net",
    "radix-rtsx",
    "radix-sched",
    "radix-scsi",
    "radix-sdhci",
    "radix-sensors",
    "radix-smbios",
    "radix-smbus",
    "radix-spd",
    "radix-sync",
    "radix-thunks",
    "radix-tpm",
    "radix-tty",
    "radix-uacpi",
    "radix-uart",
    "radix-ucsi",
    "radix-udf",
    "radix-usb",
    "radix-usbhc",
    "radix-vdso",
    "radix-vfs",
    "radix-virtio",
    "radix-vmd",
    "radix-vmware",
    "radix-vmxnet3",
    "radix-vtd",
    "radix-watchdog",
    "radix-xhci",
];

/// Length of the command-line slot in the test image's grub.cfg: room
/// for the POSIX benchmarks' command line with `norandmaps` in front.
pub(crate) const CMDLINE_SLOT: usize = 192;

/// How long the menu of a [`TestImage::LiveMenu`] stick waits for a key,
/// in seconds: more than a case on a machine without KVM needs to reach
/// the first key, and a person's key then holds it still.
pub const STICK_MENU_SECONDS: u32 = 30;

/// Which test image a case boots.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TestImage {
    /// The kernel alone.
    Plain,
    /// The kernel plus a microcode module of made-up updates.
    Microcode,
    /// An installed system's disk (ADR 0307): GRUB and its menu on the EFI
    /// system partition, and the Dukovo root after it, whose slot holds
    /// the kernel and the startup archive.
    Installed,
    /// The install stick (ADR 0308): the live system's menu, and the
    /// DUKOVO_LIVE partition after the image's own, holding the signed
    /// release; or for a case that boots it as a CD, the install DVD,
    /// labelled DUKOVO_LIVE, holding the release in its `release`
    /// directory (ADR 0433).
    Live,
    /// The install stick whose menu waits [`STICK_MENU_SECONDS`] for a
    /// person, as a stick made for people does, where [`TestImage::Live`]
    /// starts its default entry at once: for a case that presses keys at
    /// the stick's menu (design 1.2 step 1c).
    LiveMenu,
    /// A cloud machine's disk (ADR 0328): an installed system's, whose
    /// root turns cloud-setup and sshd on, with [`CLOUD_ROOM`] of free
    /// space after the root, as a cloud's disk is larger than its image.
    Cloud,
    /// The disk an old release's own tree made (`ob fixture release`,
    /// [`upgrade`]): nothing is built; a sparse copy of it with room after
    /// its partitions is attached as a copy-on-write overlay that the
    /// guest writes to and the fixture never is.
    Fixture,
}

impl TestImage {
    /// Whether the image is an install stick or DVD's: the kinds that
    /// hold the live system's menu and, as a disk, the DUKOVO_LIVE
    /// partition.
    fn is_stick(self) -> bool {
        matches!(self, TestImage::Live | TestImage::LiveMenu)
    }
}

/// The free space after a cloud image's root on its test disk, which
/// cloud-setup grows the root over.
pub const CLOUD_ROOM: u64 = 256 << 20;

/// One boot test.
pub struct Case {
    /// Name for `--case` and the log files.
    pub name: &'static str,
    /// What it checks, for the progress output and `ob help test`.
    pub about: &'static str,
    firmware: Firmware,
    media: Media,
    cmdline: &'static str,
    cpus: u32,
    memory: &'static str,
    /// Let the guest restart, for the crash log test.
    reboot: bool,
    image: TestImage,
    /// A CPU model to emulate (without KVM) instead of the host's.
    cpu_model: Option<&'static str>,
    /// More QEMU arguments.
    qemu: &'static [&'static str],
    script: Script,
    /// Disks to attach, made afresh for each run and checked after each
    /// boot.
    disks: &'static [Disk],
    /// A second boot from the same disks, once the first has passed.
    second: Option<SecondBoot>,
}

/// What a case does with its machine: follows the console, and fails with
/// the reason.
type Script = fn(&mut Vm, &Case) -> Result<(), String>;

/// What the host checks on a disk after each boot, given the boot's
/// serial log.
type DiskCheck = fn(&DiskImage, &str) -> Result<(), String>;

/// A disk of a boot test: a FAT filesystem `mkfs.fat` makes, an exFAT one
/// `mkfs.exfat` makes, a Btrfs one `mkfs.btrfs` makes, an ext4 one
/// `mkfs.ext4` makes, or raw bytes.
pub struct Disk {
    /// Its size in KiB.
    kib: u64,
    /// 12, 16 or 32; [`EXFAT`] for exFAT; [`BTRFS`] for Btrfs of
    /// [`btrfs_files`], [`BTRFS_NEW`] for Btrfs to write, or [`BTRFS_LOG`]
    /// for Btrfs Linux left with a log; [`BTRFS_RAID`] for a disk of a
    /// Btrfs RAID1; [`EXT4`] for ext4; [`SWAP`] for a swap area; or 0 for
    /// no filesystem, the disk holding
    /// [`storage_big_byte`]'s bytes.
    fat: u8,
    /// The size of an exFAT disk's clusters, or an ext4 disk's blocks, in
    /// bytes; 0 for the others.
    cluster: u32,
    /// The filesystem's label.
    label: &'static str,
    /// The partition table the filesystem is in, or none for a
    /// filesystem on the whole disk.
    table: Table,
    bus: Bus,
    /// The size of its sectors in bytes, which its filesystem's sectors
    /// have too: 512, or 4096 for a disk of 4 KiB sectors, which QEMU
    /// gives virtio and NVMe disks but not SATA ones.
    sector: u64,
    /// More of QEMU's properties of the disk's device, each after a comma;
    /// an SD card's are its reader's, as [`SDMA_READER`].
    device: &'static str,
    /// Errors for QEMU's blkdebug driver to inject, as its configuration
    /// file.
    errors: Option<fn(usize) -> String>,
    /// Attached read-only (QEMU's `readonly=on`), so that the kernel takes
    /// it for a disk that refuses writes.
    read_only: bool,
    /// What the host checks after each boot: [`fsck`] for a FAT disk.
    check: DiskCheck,
}

/// [`Disk::fat`] for a Btrfs disk.
const BTRFS: u8 = 1;

/// [`Disk::fat`] for a Btrfs disk to write, holding only the host's file
/// ([`STORAGE_FROM_HOST_NAME`]).
const BTRFS_NEW: u8 = 2;

/// [`Disk::fat`] for an exFAT disk.
const EXFAT: u8 = 3;

/// [`Disk::fat`] for an ext4 disk, holding only the host's file
/// ([`STORAGE_FROM_HOST_NAME`]).
const EXT4: u8 = 4;

/// [`Disk::fat`] for a copy of the test image with a Dukovo root
/// partition after its own, as `./ob image` makes one
/// ([`image::append_root`]); [`Disk::kib`] is not used.
const ROOT: u8 = 5;

/// [`Disk::fat`] for the Btrfs disk Linux left with changes in its log
/// of fsyncs alone, as `ob fixture btrfs-log` keeps it (ADR 0151).
const BTRFS_LOG: u8 = 6;

/// [`Disk::fat`] for a swap area the host's `mkswap` makes (ADR 0152).
const SWAP: u8 = 7;

/// [`Disk::fat`] for a disk of the Btrfs RAID1 the host's `mkfs.btrfs`
/// makes across each such disk of a case ([`make_btrfs_raid`], ADR 0153).
const BTRFS_RAID: u8 = 8;

/// [`Disk::fat`] for an NTFS disk `mkntfs` makes, holding [`ntfs_files`],
/// which `ntfscp` writes.
const NTFS: u8 = 9;

/// [`Disk::fat`] for the NTFS disk ntfs-3g filled through FUSE, as `ob
/// fixture ntfs-3g` keeps it ([`ntfs_3g_files`], ADR 0236).
const NTFS_3G: u8 = 10;

/// [`Disk::fat`] for an ISO 9660 disc image of [`disc_files`], with Rock
/// Ridge and Joliet, that xorriso makes (ADR 0245).
const ISO9660: u8 = 11;

/// [`Disk::fat`] for a UDF disc image of [`disc_files`], with the ISO
/// 9660 bridge a DVD has, that genisoimage makes (ADR 0245): not 12,
/// which is FAT12.
const UDF: u8 = 13;

/// [`Disk::fat`] for an NTFS disk `mkntfs` makes, holding nothing, as
/// the power-cut test's (ADR 0238).
const NTFS_EMPTY: u8 = 14;

/// [`Disk::fat`] for a disk BitLocker encrypted, holding an NTFS, as the
/// `bitlocker` test makes it (ADR 0240).
const BITLOCKER: u8 = 15;

/// [`Disk::fat`] for a disk that is a LUKS1 volume QEMU's tools made of a
/// FAT holding a file, as the `luks` test makes it (ADR 0975).
const LUKS: u8 = 94;

/// [`Disk::fat`] for a disk of [`raw_bytes`] that Dukovo's mkfs-btrfs
/// makes a Btrfs on, which the host then checks with `btrfs check`
/// ([`btrfs_checked`], ADR 0304).
const BTRFS_BLANK: u8 = 17;

/// [`Disk::fat`] for a copy of the test image without its GRUB, for a
/// BIOS or for UEFI, which rgrub-setup(8) puts back: the case's second
/// boot boots from it, under the case's firmware, without the test image
/// ([`cases::rgrub_setup`], ADR 0306). It is the case's first disk.
const GRUBLESS: u8 = 18;

/// [`Disk::fat`] for a FAT32 disk on the whole disk holding the `.dkv`
/// files of the catalog's bundles of ports that `ob` packed into
/// out/bundles, but Go's, which has disks of its own
/// ([`bundle_files_disk`], ADR 0370).
const BUNDLE_FILES: u8 = 19;

/// [`Disk::fat`] for a FAT32 disk on the whole disk holding a catalog
/// that `ob` signs with throwaway keys ([`catalog_site_disk`], ADR 0383):
/// `catalog/`, as a server serves it, listing ripgrep's bundle alone;
/// `root.json`, its first root; and the `.dkv` files of
/// [`CATALOG_SITE_BUNDLES`] from out/bundles.
const CATALOG_SITE: u8 = 20;

/// The bundles whose files a [`CATALOG_SITE`] disk holds, by the start of
/// their names: ripgrep, which its catalog lists, and bat, which no
/// catalog lists. Only these: every bundle's file is more than the disk
/// holds since PHP's.
const CATALOG_SITE_BUNDLES: [&str; 2] = ["io.github.burntsushi.ripgrep-", "io.github.sharkdp.bat-"];

/// [`Disk::fat`] for a FAT32 disk on the whole disk holding a catalog
/// that `ob` signs with throwaway keys ([`update_site_disk`], ADR 0384):
/// `catalog/`, listing two versions each of two small test bundles
/// ([`UPDATE_BUNDLES`]); `root.json`, its first root; and the first
/// version of each, as `.dkv` files.
const UPDATE_SITE: u8 = 21;

/// [`Disk::fat`] for a FAT32 disk on the whole disk holding the `.dkv`
/// files of [`SERVICE_BUNDLES`] ([`service_files_disk`], ADR 0385).
const SERVICE_FILES: u8 = 22;

/// [`Disk::fat`] for a FAT32 disk on the whole disk holding a catalog
/// that `ob` signs with throwaway keys ([`lines_site_disk`], ADR 0387):
/// `catalog/`, listing two lines of a test bundle ([`LINE_BUNDLES`]);
/// `root.json`, its first root; and the first version of each line, as
/// `.dkv` files.
const LINES_SITE: u8 = 23;

/// [`Disk::fat`] for a FAT32 disk on the whole disk holding the first
/// version of [`FEED_BUNDLES`], whose own feed the host serves
/// ([`feed_files_disk`], ADR 0390).
const FEED_FILES: u8 = 24;

/// [`Disk::fat`] for a blank disk, zeros only, that dukovo-install(8)
/// installs Dukovo onto from the live system: the case's second boot
/// boots from it alone, under the case's firmware, without the install
/// stick ([`cases::install_uefi`], ADR 0309). It is the case's first disk.
const INSTALL_TARGET: u8 = 25;

/// [`Disk::fat`] for a blank disk, as [`INSTALL_TARGET`], whose second
/// boot is from the install stick still there, by its menu's *Boot from
/// first disk* ([`booting_first_disk`], ADR 0311), as a person who left
/// the stick in would. It is the case's first disk.
const INSTALL_FIRST_DISK: u8 = 26;

/// [`Disk::fat`] for a disk as Windows lays one out, with C: an NTFS
/// of [`ntfs_files`], that dukovo-install(8) installs Dukovo next to:
/// the case's second boot boots from it alone, as [`INSTALL_TARGET`]'s
/// ([`cases::install_beside`], ADR 0314). It is the case's first disk.
const INSTALL_BESIDE_WINDOWS: u8 = 27;

/// [`Disk::fat`] for a cloud machine's config disk, NoCloud's: FAT16 on
/// the whole disk, with the `meta-data`, `user-data` and `network-config`
/// of [`cases::cloud_config`], whose keys it makes (ADR 0328).
const CLOUD_CONFIG: u8 = 28;

/// [`Disk::fat`] for a blank disk, zeros only, that the case formats and
/// makes a filesystem on itself: the floppy disks of
/// [`cases::floppy_format`] (ADR 0436).
const BLANK: u8 = 29;

/// [`Disk::fat`] for a FAT32 disk on the whole disk holding the boot
/// tests' signed updates of the installed system ([`update_releases_disk`],
/// ADR 0451): a repository of each of [`TEST_UPDATES`] in a folder of its
/// name, holding only the files that differ from the installed slot's,
/// all a stage needs, and the installed release's own list
/// ([`CURRENT_RELEASE`], [`test_updates`]).
const UPDATE_RELEASES: u8 = 30;

/// [`Disk::fat`] for a FAT32 disk on the whole disk holding the update
/// file of the test update server's bridge release ([`update_file_disk`],
/// ADR 0466).
const UPDATE_FILE: u8 = 31;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that also holds the `php`
/// test's script and list of PHP's own tests ([`cases::php::make_disk`]):
/// files a case would otherwise type, a key at a time. Not 32, which is
/// FAT32.
const PHP_FILES: u8 = 33;

/// [`Disk::fat`] for an [`UPDATE_SITE`] disk whose catalog also signs the
/// rollouts of its newest versions, the waves each goes out in
/// ([`waves_site_disk`], ADR 0544): the waves have just begun, and
/// diary 1.1.0's are held ([`WAVES_PAUSE`]).
const WAVES_SITE: u8 = 34;

/// What the [`WAVES_SITE`] catalog's plan holds: diary 1.1.0's waves, with
/// this reason.
const WAVES_PAUSE: (&str, &str, &str) = ("org.example.diary", "1.1.0", "bad logs");

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that also holds the
/// `postgresql` test's scripts ([`cases::postgresql::make_disk`]), which
/// the case would otherwise type.
const POSTGRESQL_FILES: u8 = 35;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that also holds the
/// `postgresql-service` test's scripts
/// ([`cases::postgresql_service::make_disk`]).
const POSTGRESQL_SERVICE_FILES: u8 = 36;

/// [`Disk::fat`] for a disk as [`ROOT`] makes one, with [`Disk::kib`] of
/// free space after the Dukovo root partition: a disk larger than the
/// image, as a server's is, whose root the case grows over it with `rdisk
/// --grow` and `device resize max`, as a cloud machine's first boot does
/// (ADR 0327), for bundles that need more room than an image's root has.
const ROOT_ROOM: u8 = 37;

/// [`Disk::fat`] for a FAT32 disk on the whole disk holding a full
/// repository of this build, in a folder `full`
/// ([`upgrade::update_full_disk`], ADR 0536): what a stage from an old
/// release's slot needs, since no file of it is known to be there.
const UPDATE_FULL: u8 = 38;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that also holds the
/// `admin-websites` test's script and page
/// ([`cases::admin_websites::make_disk`]).
const WEBSITES_FILES: u8 = 39;

/// [`Disk::fat`] for a FAT32 disk on the whole disk holding two copies of
/// a catalog that `ob` signs with throwaway keys ([`make_withdraw_site`],
/// ADR 0593): `before/`, listing two versions each of the
/// [`WITHDRAW_BUNDLES`], and `after/`, the same with a version of each
/// withdrawn; `root.json`, its first root; and the files of tally's two
/// versions and spinner's first.
const WITHDRAW_SITE: u8 = 40;

/// [`Disk::fat`] for a FAT32 disk that holds the programs of the
/// `go-runtime` test, which `ob` builds with the Go toolchain of the go
/// port: the Go test program, the test binaries of packages of Go's
/// standard library with their test data, and the scripts that run them
/// ([`cases::go_runtime::make_disk`]).
const GO_FILES: u8 = 41;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds Go's bundle alone,
/// with the module the `go-toolchain` test builds and the two files for
/// gofmt ([`cases::go_toolchain::make_disk`]).
const GO_TOOLCHAIN_FILES: u8 = 42;

/// [`Disk::fat`] for a [`GO_TOOLCHAIN_FILES`] disk that also holds the
/// list of Go's packages with tests, their skips and the script of `ob
/// test go-suite` ([`go_suite::make_disk`]).
const GO_SUITE_FILES: u8 = 43;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds the bundles of the
/// catalog's commands built with Go ([`GO_APP_BUNDLES`]) but Caddy's, for
/// the `go-commands` test.
const GO_APPS_FILES: u8 = 44;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds Caddy's bundle alone,
/// with the `caddy` test's script ([`cases::caddy::make_disk`]).
const CADDY_FILES: u8 = 45;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds the bundles of the
/// catalog's games alone ([`cases::games_play::make_disk`]).
const GAMES_FILES: u8 = 63;

/// [`Disk::fat`] for a FAT32 disk that holds the test programs of the
/// `dukui-window` test, which `ob` builds for it: a window server with test
/// input, the test driver, the test window and a script
/// ([`cases::dukui_window::make_disk`]).
const DUKUI_FILES: u8 = 65;

/// [`Disk::fat`] for the same programs with the script of the `dukui-frames`
/// test ([`cases::dukui_frames::make_disk`]).
const DUKUI_FRAMES_FILES: u8 = 66;

/// [`Disk::fat`] for the same programs with the script of the `dukui-input`
/// test ([`cases::dukui_input::make_disk`]).
const DUKUI_INPUT_FILES: u8 = 68;

/// [`Disk::fat`] for the same programs with the script of the `dukui-text`
/// test ([`cases::dukui_text::make_disk`]).
const DUKUI_TEXT_FILES: u8 = 69;

/// [`Disk::fat`] for the same programs with the script of the
/// `dukui-widgets` test ([`cases::dukui_widgets::make_disk`]).
const DUKUI_WIDGETS_FILES: u8 = 70;

/// [`Disk::fat`] for the same programs with the script of the
/// `dukui-game-canvas` test ([`cases::dukui_game_canvas::make_disk`]).
const DUKUI_GAME_FILES: u8 = 85;

/// [`Disk::fat`] for the same programs with the script of the
/// `dukui-reconnect` test ([`cases::dukui_reconnect::make_disk`]).
const DUKUI_RECONNECT_FILES: u8 = 71;

/// [`Disk::fat`] for the same programs with the script of the `dukui-time`
/// test ([`cases::dukui_time::make_disk`]).
const DUKUI_TIME_FILES: u8 = 72;

/// [`Disk::fat`] for the window server, the driver and the gallery, with
/// the script of the `dukui-gallery` test
/// ([`cases::dukui_gallery::make_disk`]).
const DUKUI_GALLERY_FILES: u8 = 73;

/// [`Disk::fat`] for the same programs with the script of the `window-tabs`
/// test ([`cases::window_tabs::make_disk`]).
const WINDOW_TABS_FILES: u8 = 86;

/// [`Disk::fat`] for the bundle of the app of notes of the `dukui-actions`
/// test ([`cases::dukui_actions::make_disk`]).
const DUKUI_ACTIONS_FILES: u8 = 74;

/// [`Disk::fat`] for the bundle of the app `slips` of the `atlas-apps` test
/// ([`cases::atlas_apps::make_disk`]).
const ATLAS_APPS_FILES: u8 = 83;

/// [`Disk::fat`] for the bundle of the app `mends` of the `text-system-file`
/// test ([`cases::text_system_file::make_disk`]).
const TEXT_SYSTEM_FILES: u8 = 87;

/// [`Disk::fat`] for the bundle of the app `asks` of the `dukui-permissions`
/// test ([`cases::dukui_permissions::make_disk`]).
const DUKUI_PERMISSIONS_FILES: u8 = 92;

/// [`Disk::fat`] for the bundle of the app `pane` of the `desktop-pane` test
/// ([`cases::desktop_pane::make_disk`]).
const DESKTOP_PANE_FILES: u8 = 97;

/// [`Disk::fat`] for the programs of [`DUKUI_FILES`] with the script of the
/// `desktop-restart` test ([`cases::desktop_restart::make_disk`]).
const DESKTOP_RESTART_FILES: u8 = 75;

/// [`Disk::fat`] for the window server, the driver and two versions of the
/// counter, with the script of the `sdk-watch` test
/// ([`cases::sdk_watch::make_disk`]).
const SDK_WATCH_FILES: u8 = 80;

/// [`Disk::fat`] for the programs of [`DUKUI_FILES`] with the scripts of the
/// `desktop-yours` test ([`cases::desktop_yours::make_disk`]).
const DESKTOP_YOURS_FILES: u8 = 76;

/// [`Disk::fat`] for a bundle that the host's `dukovo publish` put out, for
/// the `sdk-publish` test ([`cases::sdk_publish::make_disk`]).
const SDK_PUBLISH_FILES: u8 = 81;

/// [`Disk::fat`] for the window server, the driver, the reader of traces
/// and a counter that is slow, with the script of the `sdk-trace` test
/// ([`cases::sdk_trace::make_disk`]).
const SDK_TRACE_FILES: u8 = 82;

/// [`Disk::fat`] for the window server, the driver and the SDK's sample
/// `markdown`, with the script of the `dukui-documents` test
/// ([`cases::dukui_documents::make_disk`]).
const DUKUI_DOCUMENTS_FILES: u8 = 84;

/// [`Disk::fat`] for the folder of a bundle with one font, for the
/// `bundle-fonts` test ([`cases::bundle_fonts::make_disk`]).
const BUNDLE_FONTS_FILES: u8 = 93;

/// [`Disk::fat`] for a FAT32 disk that holds the bundles of the Linux base,
/// Node.js 24 and Python for the `box-programs` test
/// ([`cases::box_programs::make_disk`]).
const BOX_FILES: u8 = 90;

/// [`Disk::fat`] for a FAT32 disk that holds the scripts of the AI clients of
/// the `ai-desktop` and `ai-settings` tests ([`cases::ai_desktop::make_disk`]).
const AI_CLIENT_FILES: u8 = 91;

/// [`Disk::fat`] for the bundles of the two apps of the `atlas-in-place` test
/// ([`cases::atlas_in_place::make_disk`]).
const ATLAS_IN_PLACE_FILES: u8 = 98;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds the bundles of the
/// catalog's developer tools built with Go, for the `developer-tools` test
/// ([`cases::developer_tools::make_disk`]).
const DEV_TOOLS_FILES: u8 = 67;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds the bundles of the
/// catalog's build tools and of those they use, with the script of checks,
/// for the `build-tools` test ([`cases::build_tools::make_disk`]).
const BUILD_TOOLS_FILES: u8 = 88;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds the bundles of the
/// compilers and of the build tools that run them, with the script of
/// checks, for the `compilers` test ([`cases::compilers::make_disk`]). Only
/// a run that names such a test makes it ([`needs_compilers`]).
const COMPILERS_FILES: u8 = 89;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds QEMU's bundle, the
/// script of checks and a copy of the test image for it to start, for the
/// `qemu` test ([`cases::qemu::make_disk`]).
const QEMU_FILES: u8 = 96;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds every bundle that
/// Dukovo is built with on Dukovo, and this tree, for the `self-build` test
/// ([`cases::self_build::make_disk`]). Only a run that names it makes it
/// ([`needs_compilers`]).
const SELF_BUILD_FILES: u8 = 95;

/// [`Disk::fat`] for a disk of zeros, sparse on the host, that a test makes
/// a Btrfs on and fills, which the host then checks with `btrfs check`
/// ([`btrfs_checked`]): `dirty-limit`'s, larger than the machine's memory.
const ZEROS: u8 = 46;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds Ollama's bundle
/// alone, about 30 MiB, with the tiny model the `ollama` test runs and the
/// test's script ([`cases::ollama::make_disk`]).
const OLLAMA_FILES: u8 = 47;

/// [`Disk::fat`] for a FAT32 disk that holds the static Linux programs of
/// the `linux-programs` test, which `ob` builds with the host's C compiler
/// and with musl: linux-core twice and the C test programs of
/// userspace/posix, each as a Linux program
/// ([`cases::linux_programs::make_disk`]).
const LINUX_FILES: u8 = 48;

/// [`Disk::fat`] for a FAT32 disk that holds the Linux base's bundle and the
/// dynamic Linux program of the `linux-view` test, which `ob` builds with
/// the host's C compiler ([`cases::linux_view::make_disk`]).
const LINUX_VIEW_FILES: u8 = 49;

/// [`Disk::fat`] for a FAT32 disk that holds the Linux base's bundle, both
/// lines of Node.js's and the project of the `linux-node` test, with the
/// npm cache and the sums its work makes, which `ob` makes on the build
/// machine with Node.js's releases ([`cases::linux_node::make_disk`]).
const LINUX_NODE_FILES: u8 = 50;

/// [`Disk::fat`] for a FAT32 disk that holds the Linux base's bundle, LTP's
/// system call tests that pass on the build machine's Linux, the runner and
/// seccomp-diff, and the script of `ob test linux-suite`
/// ([`linux_suite::make_disk`]).
const LINUX_SUITE_FILES: u8 = 51;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds Ollama's and
/// Hollama's bundles alone, about 39 MiB, with the tiny model and the
/// `hollama` test's script ([`cases::hollama::make_disk`]).
const HOLLAMA_FILES: u8 = 52;

/// [`Disk::fat`] for a FAT32 disk that holds the container fixtures, busybox
/// and alpine as OCI image layouts, and runtime-tools' `runtimetest` and
/// validation tests, which `ob` builds with Go as static Linux programs,
/// for the `containers-validation` test
/// ([`cases::containers_validation::make_disk`]).
const CONTAINERS_FILES: u8 = 53;

/// [`Disk::fat`] for a FAT32 disk that holds the Linux base's bundle and
/// `linux-bench` built as a static Linux program, for the run of
/// `linux-bench --only linux` on Dukovo that `ob bench` makes
/// ([`linux_bench::make_disk`]).
const LINUX_BENCH_FILES: u8 = 54;

/// [`Disk::fat`] for a FAT32 disk that holds the container fixtures,
/// busybox and alpine as OCI image layouts, and the scripts of the
/// `containers-runtime` and `containers-monitor` tests
/// ([`cases::containers_runtime::make_disk`]).
const CONTAINER_IMAGES: u8 = 55;

/// [`Disk::fat`] for a FAT32 disk that holds the bundles of Podman and of
/// Docker Compose and nothing else, 64 MiB for their 31 MB, for the Podman
/// tests ([`cases::containers_podman::make_bundles_disk`]): the shared disk
/// of bundles is sized for small ones.
const PODMAN_FILES: u8 = 56;

/// [`Disk::fat`] for a FAT32 disk that holds the container fixtures as OCI
/// archives for `podman load`, the two OSV exports of the flaws check and
/// the scripts and files of the Podman tests
/// ([`cases::containers_podman::make_archives_disk`]).
const CONTAINER_ARCHIVES: u8 = 57;

/// [`Disk::fat`] for a FAT32 disk that holds what the container rows of
/// `ob bench` run on Dukovo: busybox's image as an OCI layout, the OCI
/// archives of busybox and nginx, `pingpong`, nginx's settings and the
/// bundles' files ([`container_bench::make_disk`]).
const CONTAINER_BENCH_FILES: u8 = 58;

/// [`Disk::fat`] for a FAT32 disk that holds the bundles of Python's two
/// lines alone, the wheels the `python` test builds for pip to install, and
/// the script that checks them ([`cases::python::make_disk`]).
const PYTHON_FILES: u8 = 59;

/// [`Disk::fat`] for a FAT32 disk that holds the bundles of Python's two
/// lines, the wheels `ob wheels` builds for them and the script that checks
/// them, for the `python-wheels` test ([`cases::python_wheels::make_disk`]).
const PYTHON_WHEELS_FILES: u8 = 60;

/// [`Disk::fat`] for a [`BUNDLE_FILES`] disk that holds Ollama's and Open
/// WebUI's bundles alone, with the tiny model and the `open-webui` test's
/// script ([`cases::open_webui::make_disk`]).
const OPEN_WEBUI_FILES: u8 = 61;

/// The start of the names of the bundle files of the catalog's programs
/// built with Go (ADR 0600), about 37 MiB together: they are on the disks
/// of the tests that install them ([`GO_APPS_FILES`]), so that the disks of
/// the others stay small, as Go's own bundle is
/// ([`cases::go_toolchain::BUNDLE_PREFIX`]).
const GO_APP_BUNDLES: &[&str] = &[
    "com.caddyserver.caddy-",
    "io.github.jesseduffield.lazygit-",
    "io.github.junegunn.fzf-",
    "io.github.muesli.duf-",
    "io.github.zyedidia.micro-",
];

/// Whether the bundle file `name` is one of [`GO_APP_BUNDLES`].
fn is_go_app_bundle(name: &str) -> bool {
    GO_APP_BUNDLES.iter().any(|prefix| name.starts_with(prefix))
}

/// One of the boot tests' updates of an installed system (ADR 0451): this
/// build's slot, under a version after this one's that updates from it,
/// with kernel flags of its own, or a command broken.
pub struct TestUpdate {
    /// Its folder on the [`UPDATE_RELEASES`] disk, and its version's last
    /// word: `good` is `0.14.2-test.good` for a build of 0.14.1.
    pub name: &'static str,
    /// The kernel flags its slot always starts with (`startup/slot.env`).
    flags: &'static str,
    /// A command of the slot, made a link to nothing, so that the service
    /// that runs it cannot start.
    broken: Option<&'static str>,
    /// The slot's startup image holds a stub of SBAT generation 0, which
    /// the boot manager refuses as revoked (`secure-boot-revoked-stub`).
    revoked_stub: bool,
}

/// The updates on the [`UPDATE_RELEASES`] disk: one that proves itself,
/// one whose system log service cannot start, so that the health check
/// fails it, one whose kernel panics, one whose Spark stops responding
/// (spark(8)'s `test-hang`), which the watchdog ends, and one that proves
/// itself and starts with a boot option of its own, `bisect.test.fail=1`,
/// which nothing reads but the `bisect` test's health check (ADR 0475),
/// one whose flags name a Dukovo root no disk has ([`NO_ROOT`]), and one
/// whose startup image holds a revoked stub (ADR 0969).
pub const TEST_UPDATES: [TestUpdate; 7] = [
    TestUpdate { name: "good", flags: "", broken: None, revoked_stub: false },
    TestUpdate { name: "broken", flags: "", broken: Some("commands/logd"), revoked_stub: false },
    TestUpdate { name: "panic", flags: "selftest=page-fault", broken: None, revoked_stub: false },
    TestUpdate { name: "hang", flags: "test-hang", broken: None, revoked_stub: false },
    TestUpdate { name: "bisect", flags: "bisect.test.fail=1", broken: None, revoked_stub: false },
    TestUpdate { name: "noroot", flags: NO_ROOT, broken: None, revoked_stub: false },
    TestUpdate { name: "revoked", flags: "", broken: None, revoked_stub: true },
];

/// The flags of the `noroot` test update: a `root=UUID=` that no disk
/// holds. GRUB puts a slot's flags after its own `root=`, and Spark takes
/// the last one, so that the slot's starts find no root.
const NO_ROOT: &str = "root=UUID=0badc0de-0000-4000-8000-00000000dead";

/// The boot tests' firmware sets (ADR 0468), by name and version, in the
/// repository [`TEST_FIRMWARE_REPO`] beside [`TEST_UPDATES`]: `good` and
/// `newer` hold the test microcode of [`test_microcode`], which matches
/// none of the processors the tests run on, and `broken` the same with a
/// byte of an update's data changed ([`broken_microcode`]), which the
/// kernel finds damaged and uses none of.
pub const TEST_FIRMWARE: [(&str, &str); 3] =
    [("good", "2026.1.1"), ("newer", "2026.2.1"), ("broken", "2026.3.1")];

/// The folder of the firmware sets' repository on the [`UPDATE_RELEASES`]
/// disk.
pub const TEST_FIRMWARE_REPO: &str = "firmware";

/// The folder of the repository of this build's own release on the
/// [`UPDATE_RELEASES`] disk, with no file in its store: the signed list
/// that `sysupdate verify` reads slot A back against, as the test image
/// holds no Rescue to take it from (ADR 0536).
pub const CURRENT_RELEASE: &str = "current";

/// The version of the test firmware set `name` of [`TEST_FIRMWARE`].
pub fn test_firmware_version(name: &str) -> &'static str {
    TEST_FIRMWARE.iter().find(|(n, _)| *n == name).map_or("", |(_, version)| version)
}

/// [`test_microcode`] with a byte of its first update's data changed, so
/// that its checksum fails.
pub fn broken_microcode() -> Vec<u8> {
    let mut file = test_microcode();
    file[radix_microcode::HEADER] ^= 0xff;
    file
}

/// The version of the test update `name`: after this build's, in its
/// last number, and before the release that number makes, as a
/// pre-release of it.
pub fn test_update_version(name: &str) -> String {
    let core = VERSION.split(['-', '+']).next().unwrap_or(VERSION);
    let mut numbers: Vec<u64> = core.split('.').filter_map(|n| n.parse().ok()).collect();
    if let Some(last) = numbers.last_mut() {
        *last += 1;
    }
    let numbers: Vec<String> = numbers.iter().map(ToString::to_string).collect();
    format!("{}-test.{name}", numbers.join("."))
}

/// The program of a version of lighthouse that answers its health check,
/// with `nc` listening on its socket.
macro_rules! lighthouse_answers {
    ($version:literal) => {
        concat!(
            "#!/bin/sh\necho ",
            $version,
            " >> \"$HOME/notes\"\nn=$(wc -l < \"$HOME/notes\" | tr -d ' ')\necho \"lighthouse ",
            $version,
            " runs, greeting ${GREETING:-none}, start $n\"\nrm -f \"$RUNTIME_DIRECTORY/ready\"\nexec \
             nc -lkU \"$RUNTIME_DIRECTORY/ready\"\n"
        )
    };
}

/// A provider of the `offered-sockets` test, a bundle whose service
/// `$name` has listenfd answer on the socket `echo`, which Spark makes in
/// its live folder and the bundle offers `$to` (ADR 0477).
macro_rules! echo_provider {
    ($name:literal, $to:literal) => {
        crate::bundles::TestBundle {
            id: concat!("org.example.", $name),
            version: "1.0.0",
            script: "#!/bin/sh\nexec \"$(dirname \"$0\")/listenfd\"\n",
            permissions: "{}",
            services: concat!(
                "{\"name\": \"",
                $name,
                "\", \"program\": \"",
                $name,
                "\", \"start\": \"at-boot\", \"restart\": \"on-failure\", \"sockets\": [{\"path\": \"echo\"}]}"
            ),
            provides: concat!("{\"socket\": \"echo\", \"to\": \"", $to, "\"}"),
            line: "",
            add_ons: "",
            feed: "",
            uses: "",
            posix: "listenfd",
        }
    };
}

/// A consumer of the `offered-sockets` test: its service `$name` asks the
/// socket `echo` of the provider `$provider` for its line, five times at
/// most, and says what it got, `no answer` when the socket is not in its
/// view or refuses it.
macro_rules! echo_user {
    ($name:literal, $provider:literal) => {
        echo_user!($name, $provider, concat!("{\"socket\": \"org.example.", $provider, "/echo\", \"need\": \"optional\"}"))
    };
    ($name:literal, $provider:literal, $uses:expr) => {
        crate::bundles::TestBundle {
            id: concat!("org.example.", $name),
            version: "1.0.0",
            script: concat!(
                "#!/bin/sh\nsocket=/system/live/services/",
                $provider,
                "/echo\nsay=\"no answer\"\nfor i in 1 2 3 4 5; do\n  if got=$(echo | nc -w 5 -U \"$socket\" 2>/dev/null) && [ -n \"$got\" ]; then\n    say=$got\n    break\n  fi\n  sleep 1\ndone\necho \"",
                $name,
                ": $say\"\nexec sleep 100000\n"
            ),
            permissions: "{}",
            services: concat!(
                "{\"name\": \"",
                $name,
                "\", \"program\": \"",
                $name,
                "\", \"start\": \"at-boot\", \"restart\": \"on-failure\"}"
            ),
            provides: "",
            line: "",
            add_ons: "",
            feed: "",
            uses: $uses,
            posix: "",
        }
    };
}

/// The bundles of a [`SERVICE_FILES`] disk. beacon runs a service, which
/// counts its starts in its data folder, says as whom it runs, and
/// crashes on its first start. lighthouse's service keeps a line for each
/// start in its data, says its greeting, and answers its health check
/// through `nc`, except in 2.0.0, which never answers (ADR 0386).
/// bisectbad's service ends at once, with status 1, once its data folder
/// holds a file `poison`, and runs until then; bisectgood's runs and says
/// so (the `bisect` test, ADR 0475).
const SERVICE_BUNDLES: [crate::bundles::TestBundle; 13] = [
    crate::bundles::TestBundle {
        id: "org.example.beacon",
        version: "1.0.0",
        script: "#!/bin/sh
echo started >> \"$HOME/starts\"
n=$(wc -l < \"$HOME/starts\" | tr -d ' ')
\
             echo \"beacon 1.0.0 runs as $(id -un), start $n\"
if [ \"$n\" = 1 ]; then
  \
             echo \"beacon crashes\"
  kill -SEGV $$
fi
exec sleep 100000
",
        permissions: "{}",
        services: "{\"name\": \"beacon\", \"program\": \"beacon\", \"start\": \"at-boot\", \
               \"restart\": \"on-failure\"}",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    },
    lighthouse("1.0.0", lighthouse_answers!("1.0.0")),
    lighthouse("1.1.0", lighthouse_answers!("1.1.0")),
    lighthouse(
        "2.0.0",
        "#!/bin/sh
echo 2.0.0 >> \"$HOME/notes\"
n=$(wc -l < \"$HOME/notes\" | tr -d ' ')
echo \"lighthouse 2.0.0 runs, start $n, and never answers\"
exec sleep 100000
",
    ),
    crate::bundles::TestBundle {
        id: "org.example.bisectbad",
        version: "1.0.0",
        script: "#!/bin/sh
if [ -e \"$HOME/poison\" ]; then
  echo \"bisectbad 1.0.0 cannot start\"
  exit 1
fi
echo \"bisectbad 1.0.0 runs\"
exec sleep 100000
",
        permissions: "{}",
        services: "{\"name\": \"bisectbad\", \"program\": \"bisectbad\", \"start\": \"at-boot\", \
                   \"restart\": \"on-failure\"}",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    },
    crate::bundles::TestBundle {
        id: "org.example.bisectgood",
        version: "1.0.0",
        script: "#!/bin/sh\necho \"bisectgood 1.0.0 runs\"\nexec sleep 100000\n",
        permissions: "{}",
        services: "{\"name\": \"bisectgood\", \"program\": \"bisectgood\", \"start\": \"at-boot\", \
                   \"restart\": \"on-failure\"}",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    },
    echo_provider!("echoprov", "approved"),
    echo_provider!("pubprov", "publisher"),
    echo_provider!("anyprov", "anyone"),
    echo_user!("echouser", "echoprov"),
    echo_user!("pubuser", "pubprov"),
    echo_user!("anyuser", "anyprov"),
    // Names no use of echoprov's socket, and looks for it all the same.
    echo_user!("stranger", "echoprov", ""),
];

/// lighthouse `version`, whose service runs `script` and is checked
/// through its socket `ready`.
const fn lighthouse(version: &'static str, script: &'static str) -> crate::bundles::TestBundle {
    crate::bundles::TestBundle {
        id: "org.example.lighthouse",
        version,
        script,
        permissions: "{}",
        services: "{\"name\": \"lighthouse\", \"program\": \"lighthouse\", \"start\": \"at-boot\", \
                   \"restart\": \"on-failure\", \"health\": {\"socket\": \"ready\"}}",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    }
}

/// The bundles of an [`UPDATE_SITE`] disk. diary keeps a line for each
/// run in its data, and shows them; 1.1.0 asks for nothing more. fetcher
/// 1.1.0 asks to connect out, which 1.0.0 did not.
const UPDATE_BUNDLES: [crate::bundles::TestBundle; 4] = [
    crate::bundles::TestBundle {
        id: "org.example.diary",
        version: "1.0.0",
        script: "#!/bin/sh\necho \"diary 1.0.0 ran\" >> \"$HOME/days\"\ncat \"$HOME/days\"\n",
        permissions: "{}",
        services: "",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    },
    crate::bundles::TestBundle {
        id: "org.example.diary",
        version: "1.1.0",
        script: "#!/bin/sh\necho \"diary 1.1.0 ran\" >> \"$HOME/days\"\ncat \"$HOME/days\"\n",
        permissions: "{}",
        services: "",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    },
    crate::bundles::TestBundle {
        id: "org.example.fetcher",
        version: "1.0.0",
        script: "#!/bin/sh\necho \"fetcher 1.0.0\"\n",
        permissions: "{}",
        services: "",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    },
    crate::bundles::TestBundle {
        id: "org.example.fetcher",
        version: "1.1.0",
        script: "#!/bin/sh\necho \"fetcher 1.1.0\"\n",
        permissions: "{\"network.outbound\": {\"need\": \"required\", \"why\": \"To fetch.\"}}",
        services: "",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    },
];

/// The bundles of a [`WITHDRAW_SITE`] disk. tally keeps a line for each
/// run in its data, and shows them. spinner 1.0.0 says it spins and goes
/// on running; 1.1.0 is its fix.
const WITHDRAW_BUNDLES: [crate::bundles::TestBundle; 4] = [
    crate::bundles::TestBundle {
        id: "org.example.tally",
        version: "1.0.0",
        script: "#!/bin/sh\necho \"tally 1.0.0 ran\" >> \"$HOME/tallies\"\ncat \"$HOME/tallies\"\n",
        permissions: "{}",
        services: "",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    },
    crate::bundles::TestBundle {
        id: "org.example.tally",
        version: "1.1.0",
        script: "#!/bin/sh\necho \"tally 1.1.0 ran\" >> \"$HOME/tallies\"\ncat \"$HOME/tallies\"\n",
        permissions: "{}",
        services: "",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    },
    crate::bundles::TestBundle {
        id: "org.example.spinner",
        version: "1.0.0",
        script: "#!/bin/sh\necho \"spinner 1.0.0 spins\"\nsleep 600\n",
        permissions: "{}",
        services: "",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    },
    crate::bundles::TestBundle {
        id: "org.example.spinner",
        version: "1.1.0",
        script: "#!/bin/sh\necho \"spinner 1.1.0 is fixed\"\n",
        permissions: "{}",
        services: "",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    },
];

/// Where almanac's own feed is: QEMU's user network forwards 10.0.2.100
/// port 80 to out/test/bundle-feed/serve, which serves the files of its
/// `site` folder (ADR 0390).
const FEED_ADDRESS: &str = "http://10.0.2.100/almanac";

/// The bundles of a [`FEED_FILES`] disk: four versions of almanac, which
/// says its version, from its own feed at [`FEED_ADDRESS`]; the last is
/// 1.1.0 built again, as its build 2.
const FEED_BUNDLES: [crate::bundles::TestBundle; 4] = [
    almanac("1.0.0", "#!/bin/sh\necho \"almanac 1.0.0 ran\"\n"),
    almanac("1.1.0", "#!/bin/sh\necho \"almanac 1.1.0 ran\"\n"),
    almanac("1.2.0", "#!/bin/sh\necho \"almanac 1.2.0 ran\"\n"),
    almanac("1.1.0_2", "#!/bin/sh\necho \"almanac 1.1.0_2 ran\"\n"),
];

/// almanac `version`, which runs `script`.
const fn almanac(version: &'static str, script: &'static str) -> crate::bundles::TestBundle {
    crate::bundles::TestBundle {
        id: "org.example.almanac",
        version,
        script,
        permissions: "{}",
        services: "",
        provides: "",
        line: "",
        add_ons: "",
        feed: FEED_ADDRESS,
        uses: "",
        posix: "",
    }
}

/// tide `version`, of line `line`, which says its version.
const fn tide(
    version: &'static str,
    line: &'static str,
    script: &'static str,
) -> crate::bundles::TestBundle {
    crate::bundles::TestBundle {
        id: "org.example.tide",
        version,
        script,
        permissions: "{}",
        services: "",
        provides: "",
        line,
        add_ons: TIDEPM,
        feed: "",
        uses: "",
        posix: "",
    }
}

/// tidepm, tide's command that runs with your access: `tidepm add NAME`
/// adds the command NAME to its line's add-ons, which says the tide it
/// runs on (ADR 0388).
const TIDEPM: &str = "#!/bin/sh\nmkdir -p \"$TIDE_HOME/bin\" || exit 1\nprintf '#!/bin/sh\\necho \
                      \"%s, on $(tide)\"\\n' \"$2\" > \"$TIDE_HOME/bin/$2\"\nchmod 755 \
                      \"$TIDE_HOME/bin/$2\"\necho \"added $2 to $TIDE_HOME\"\n";

/// The bundles of a [`LINES_SITE`] disk: tide's lines 1, in 1.0.0 and
/// 1.1.0, and 2, in 2.0.0, each of which says its version.
const LINE_BUNDLES: [crate::bundles::TestBundle; 3] = [
    tide("1.0.0", "1", "#!/bin/sh\necho \"tide 1.0.0\"\n"),
    tide("1.1.0", "1", "#!/bin/sh\necho \"tide 1.1.0\"\n"),
    tide("2.0.0", "2", "#!/bin/sh\necho \"tide 2.0.0\"\n"),
];

/// The partition table of a test disk with a filesystem.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Table {
    /// None: the filesystem is the whole disk.
    None,
    /// An MBR with one FAT32 (LBA) partition from [`PARTITION_START`] to
    /// the disk's end.
    Mbr,
    /// A GPT with one basic data partition, named [`GPT_NAME`], from
    /// [`PARTITION_START`] to the last whole MiB before the backup table
    /// ([`gpt_last`]), as Linux's partitioning tools align it.
    Gpt,
}

/// Where a test disk is attached.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bus {
    /// A virtio block device: `vda`, `vdb` and on.
    Virtio,
    /// A port of an AHCI controller of the case's own, the q35 chipset's
    /// (`ich9-ahci`): `sda`, `sdb` and on.
    Sata,
    /// A namespace of NVMe controller `n` of the case's own, numbered as
    /// they come: `nvme<n>n1`, `nvme<n>n2` and on.
    Nvme(u8),
    /// A USB stick (QEMU's `usb-storage`) on the xHCI controller of a case
    /// that boots from USB, at this QEMU port: a root port (`2`), where it
    /// runs at SuperSpeed, or a port of a hub of the case's own on one
    /// (`4.1`), at the hub's full speed. Named `sd` and a letter after the
    /// SATA disks and the boot stick, in the order the controller finds
    /// them: the root ports in order, then the hubs' ports.
    Usb(&'static str),
    /// An end of a channel of a PCI IDE controller of the case's own
    /// (QEMU's `piix3-ide`, in compatibility mode), in order: the primary
    /// channel's master and slave, then the secondary's. Named `sd` and a
    /// letter, as SATA disks are, in that order.
    Ide,
    /// A CompactFlash card at the next end of the IDE controller, counted
    /// with the [`Bus::Ide`] disks' ends (QEMU's `ide-cf`, of 28-bit
    /// addresses, which the kernel drives by PIO; ADR 0446). Named as they
    /// are.
    IdeCf,
    /// Logical unit `n` of a USB disk that speaks USB Attached SCSI
    /// (QEMU's `usb-uas`, with a `scsi-hd` for each unit), at this QEMU
    /// port of a case with [`UAS_PORTS`]: port `1` or `2` at SuperSpeed,
    /// with streams, `3` or `4` at high speed, without. Named as a stick
    /// is, its units in order.
    Uas(&'static str, u8),
    /// A card in an SD card reader of the case's own, one for each card
    /// (QEMU's `sdhci-pci`, a version 2.00 controller with one slot and
    /// 32-bit descriptors, or SDMA alone with [`SDMA_READER`], holding an
    /// `sd-card`): `mmcblk0` and on, in order. QEMU takes only cards whose
    /// size is a power of two.
    Sd,
    /// A disc in an optical drive on a port of the AHCI controller of the
    /// case's own (QEMU's `ide-cd`), after its SATA disks' ports: `cd0`
    /// and on, in order, before the USB ones (ADR 0431).
    SataCd,
    /// A disc in an optical drive at the next end of the IDE controller
    /// of the case's own (QEMU's `ide-cd` on `piix3-ide`), counted with
    /// the [`Bus::Ide`] disks' ends: named `cd` and a number after the
    /// AHCI ones, before the USB ones (ADR 0432).
    IdeCd,
    /// A disc in a USB optical drive over Bulk-Only (QEMU's `usb-bot`
    /// with a `scsi-cd`) at this QEMU port, as [`Bus::Usb`]: named `cd`
    /// and a number after the SATA ones, in the order the controller
    /// finds them.
    UsbCd(&'static str),
    /// A disc in logical unit `n` of a USB optical drive that speaks USB
    /// Attached SCSI (a `scsi-cd` on QEMU's `usb-uas`), at this QEMU port
    /// of a case with [`UAS_PORTS`], as [`Bus::Uas`]; named as
    /// [`Bus::UsbCd`] is.
    UasCd(&'static str, u8),
    /// Logical unit 0 of target `n` of the virtio SCSI adapter of the
    /// case's own (QEMU's `virtio-scsi-pci`, a `scsi-hd` at each target),
    /// as cloud machines attach disks: named `sd` and a letter, as SATA
    /// disks are, in order (ADR 0327).
    Scsi(u8),
    /// A disk in a 3.5-inch 1.44 MB floppy drive of the case's own floppy
    /// disk controller (QEMU's `isa-fdc`, with a `floppy` drive for each
    /// disk), in order: drives 0 and 1 of the controller, named `fd0` and
    /// `fd1` (ADR 0435).
    Floppy,
}

impl Disk {
    /// Whether it holds Btrfs.
    fn btrfs(&self) -> bool {
        matches!(self.fat, BTRFS | BTRFS_NEW | ROOT | ROOT_ROOM | BTRFS_LOG | BTRFS_RAID)
    }

    /// Whether it holds exFAT.
    fn exfat(&self) -> bool {
        self.fat == EXFAT
    }

    /// Whether it holds ext4.
    fn ext4(&self) -> bool {
        self.fat == EXT4
    }

    /// Whether it holds NTFS.
    fn ntfs(&self) -> bool {
        matches!(self.fat, NTFS | NTFS_3G | NTFS_EMPTY)
    }

    /// Whether it is a disc image, ISO 9660 or UDF.
    fn disc(&self) -> bool {
        matches!(self.fat, ISO9660 | UDF)
    }

    /// The filesystem's name, as the kernel and Spark give it.
    fn kind(&self) -> (&'static str, &'static str) {
        if self.btrfs() {
            ("btrfs", "Btrfs")
        } else if self.exfat() {
            ("exfat", "exFAT")
        } else if self.ext4() {
            ("ext4", "ext4")
        } else if self.ntfs() {
            ("ntfs", "NTFS")
        } else if self.fat == ISO9660 {
            ("iso9660", "ISO 9660")
        } else if self.fat == UDF {
            ("udf", "UDF")
        } else {
            ("fat", "FAT")
        }
    }

    /// Whether it is a disc in an optical drive.
    fn optical(&self) -> bool {
        matches!(self.bus, Bus::SataCd | Bus::IdeCd | Bus::UsbCd(_) | Bus::UasCd(..))
    }

    /// Whether the kernel takes it for solid state: an NVMe disk, or a
    /// SATA one with QEMU's rotation rate of 1.
    fn solid(&self) -> bool {
        matches!(self.bus, Bus::Nvme(_)) || self.device.contains("rotation_rate=1")
    }
}

/// The name of partition `number` of disk `disk`: after a `p` when the
/// disk's name ends in a digit, as Linux has it (`sda1`, `nvme0n1p1`).
fn partition_name(disk: &str, number: u32) -> String {
    let p = if disk.ends_with(|c: char| c.is_ascii_digit()) { "p" } else { "" };
    format!("{disk}{p}{number}")
}

/// The QEMU ports of a case's UAS disks, in order: one `usb-uas` each.
fn uas_devices(disks: &[Disk]) -> Vec<&'static str> {
    let mut ports: Vec<&str> = disks
        .iter()
        .filter_map(|disk| match disk.bus {
            Bus::Uas(port, _) | Bus::UasCd(port, _) => Some(port),
            _ => None,
        })
        .collect();
    ports.sort_unstable();
    ports.dedup();
    ports
}

/// The NVMe controllers a case's disks are on, in order.
fn nvme_controllers(disks: &[Disk]) -> Vec<u8> {
    let mut controllers: Vec<u8> = disks
        .iter()
        .filter_map(|disk| match disk.bus {
            Bus::Nvme(n) => Some(n),
            _ => None,
        })
        .collect();
    controllers.sort_unstable();
    controllers.dedup();
    controllers
}

/// A case's second boot: its command line, or [`AS_IT_WAS`], what the
/// host does to the disks first, and its script.
pub struct SecondBoot {
    cmdline: &'static str,
    before: fn(&Case, &[DiskImage]) -> Result<(), String>,
    script: Script,
}

/// A disk made for a run: its file, where its filesystem starts, its
/// size and the size of its sectors, what checks it, and for Btrfs the
/// `btrfs` tool that reads it on the host.
pub struct DiskImage {
    path: PathBuf,
    offset: u64,
    bytes: u64,
    sector: u64,
    check: DiskCheck,
    btrfs: Option<PathBuf>,
}

/// The names the kernel gives a case's disks: `vda`, `vdb` and on for
/// virtio ones, `sda`, `sdb` and on for SATA (or virtio SCSI) ones, then USB ones after
/// the boot stick's, each in their order, `nvme<n>n1` and on for each
/// NVMe controller's namespaces, `mmcblk0` and on for SD cards, and
/// `cd0` and on for discs, the SATA drives', then the IDE ones', before
/// the USB ones'.
fn disk_names(disks: &[Disk]) -> Vec<String> {
    let sata_disks = disks
        .iter()
        .filter(|disk| matches!(disk.bus, Bus::Sata | Bus::Ide | Bus::IdeCf | Bus::Scsi(_)))
        .count() as u8;
    let (mut virtio, mut sata, mut usb) = (b'a', b'a', b'a' + sata_disks + 1);
    let mut namespaces = [0u32; 256];
    let mut cards = 0..;
    let sata_drives = disks.iter().filter(|disk| disk.bus == Bus::SataCd).count();
    let ide_drives = disks.iter().filter(|disk| disk.bus == Bus::IdeCd).count();
    let (mut sata_cd, mut ide_cd) = (0.., sata_drives..);
    let mut usb_cd = sata_drives + ide_drives..;
    let mut floppies = 0..;
    disks
        .iter()
        .map(|disk| {
            let (prefix, letter) = match disk.bus {
                Bus::Sd => return format!("mmcblk{}", cards.next().unwrap_or_default()),
                Bus::Floppy => return format!("fd{}", floppies.next().unwrap_or_default()),
                Bus::SataCd => return format!("cd{}", sata_cd.next().unwrap_or_default()),
                Bus::IdeCd => return format!("cd{}", ide_cd.next().unwrap_or_default()),
                Bus::UsbCd(_) | Bus::UasCd(..) => {
                    return format!("cd{}", usb_cd.next().unwrap_or_default());
                }
                Bus::Virtio => ("vd", &mut virtio),
                Bus::Sata | Bus::Ide | Bus::IdeCf | Bus::Scsi(_) => ("sd", &mut sata),
                Bus::Usb(_) | Bus::Uas(..) => ("sd", &mut usb),
                Bus::Nvme(n) => {
                    namespaces[usize::from(n)] += 1;
                    return format!("nvme{n}n{}", namespaces[usize::from(n)]);
                }
            };
            *letter += 1;
            format!("{prefix}{}", char::from(*letter - 1))
        })
        .collect()
}

/// Where the kernel says a USB disk at QEMU port `port` is: QEMU puts a
/// SuperSpeed device on its controller's USB 3 root port of that number,
/// 1 to 4, and a full-speed hub on its USB 2 one, 5 to 8.
fn usb_place(port: &str) -> String {
    match port.split_once('.') {
        Some((root, below)) => {
            let root: u8 = root.parse().expect("a root port's number");
            format!("1-{}.{below}", root + 4)
        }
        None => format!("1-{port}"),
    }
}

/// QEMU's `xhci` with [`UAS_PORTS`]: SuperSpeed root ports 1 and 2 of 2,
/// so that QEMU puts a USB 3 device on its ports 3 and 4 at high speed,
/// on the controller's USB 2 root ports 5 and 6.
const UAS_PORTS: &[&str] = &["-global", "qemu-xhci.p3=2"];

/// Where the kernel says the UAS disk at QEMU port `port` and logical
/// unit `lun` of a case with [`UAS_PORTS`] is: its device's place, and
/// the unit if the device has more than one ([`Bus::Uas`]).
fn uas_place(disks: &[Disk], port: &str, lun: u8) -> String {
    let root: u8 = port.parse().expect("a root port's number");
    let place = if root <= 2 { format!("1-{root}") } else { format!("1-{}", root + 2) };
    let units = disks
        .iter()
        .filter(|disk| matches!(disk.bus, Bus::Uas(p, _) | Bus::UasCd(p, _) if p == port));
    if units.count() > 1 { format!("{place} LUN {lun}") } else { place }
}

/// The volumes Spark mounts from a case's FAT and Btrfs disks: each
/// disk, or its partition.
fn volume_names(disks: &[Disk]) -> Vec<String> {
    disk_names(disks)
        .into_iter()
        .zip(disks)
        .filter(|(_, disk)| disk.fat != 0)
        .map(|(name, disk)| if disk.table == Table::None { name } else { partition_name(&name, 1) })
        .collect()
}

/// Two NUMA nodes of 512 MiB and two CPUs each, 21 apart (with `-m 1G`).
const TWO_NODES: &[&str] = &[
    "-object",
    "memory-backend-ram,id=m0,size=512M",
    "-object",
    "memory-backend-ram,id=m1,size=512M",
    "-numa",
    "node,nodeid=0,cpus=0-1,memdev=m0",
    "-numa",
    "node,nodeid=1,cpus=2-3,memdev=m1",
    "-numa",
    "dist,src=0,dst=1,val=21",
];

/// An SD card's [`Disk::device`] for a reader without ADMA2 (QEMU's
/// `sdhci-pci` with its capabilities but bit 19), which moves data by
/// SDMA (ADR 0445).
pub const SDMA_READER: &str = ",capareg=0x057034b4";

/// A FAT test disk on `bus`.
const fn fat_disk(kib: u64, fat: u8, label: &'static str, table: Table, bus: Bus) -> Disk {
    let check = if matches!(table, Table::Gpt) { fsck_gpt } else { fsck };
    Disk {
        kib,
        fat,
        cluster: 0,
        label,
        table,
        bus,
        sector: 512,
        device: "",
        errors: None,
        read_only: false,
        check,
    }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the
/// catalog's bundles of ports (ADR 0370), which Spark mounts at
/// `/volumes/<disk>`.
const fn bundle_files_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: BUNDLE_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labeled `label`, holding the test
/// programs of the `dukui-window` test ([`DUKUI_FILES`]), which Spark mounts
/// at `/volumes/<disk>`.
const fn dukui_files_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: DUKUI_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the Go
/// programs of the `go-runtime` test ([`GO_FILES`]), which Spark mounts at
/// `/volumes/<disk>`.
const fn go_files_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: GO_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the Linux
/// programs of the `linux-programs` test ([`LINUX_FILES`]), which Spark
/// mounts at `/volumes/<disk>`.
const fn linux_files_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: LINUX_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the Linux
/// base's bundle and the program of the `linux-view` test
/// ([`LINUX_VIEW_FILES`]), which Spark mounts at `/volumes/<disk>`.
const fn linux_view_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: LINUX_VIEW_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the
/// bundles, the project and the npm cache of the `linux-node` test
/// ([`LINUX_NODE_FILES`]), which Spark mounts at `/volumes/<disk>`.
const fn linux_node_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: LINUX_NODE_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the fixtures
/// and runtime-tools' tests of the `containers-validation` test
/// ([`CONTAINERS_FILES`]), which Spark mounts at `/volumes/<disk>`.
const fn containers_files_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: CONTAINERS_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the images
/// and the scripts of the `containers-runtime` and `containers-monitor`
/// tests ([`CONTAINER_IMAGES`]), which Spark mounts at `/volumes/<disk>`.
const fn container_images_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: CONTAINER_IMAGES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the bundles
/// of Podman and Docker Compose for the Podman tests ([`PODMAN_FILES`]),
/// which Spark mounts at `/volumes/<disk>`.
const fn podman_files_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: PODMAN_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the image
/// archives and the scripts of the Podman tests ([`CONTAINER_ARCHIVES`]),
/// which Spark mounts at `/volumes/<disk>`.
const fn container_archives_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: CONTAINER_ARCHIVES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding what `ob
/// bench` runs of `linux-bench` on Dukovo ([`LINUX_BENCH_FILES`]), which
/// Spark mounts at `/volumes/<disk>`.
const fn linux_bench_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: LINUX_BENCH_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding what the
/// container rows of `ob bench` run on Dukovo ([`CONTAINER_BENCH_FILES`]),
/// which Spark mounts at `/volumes/<disk>`.
const fn container_bench_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: CONTAINER_BENCH_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding what `ob test
/// linux-suite` runs on Dukovo ([`LINUX_SUITE_FILES`]), which Spark mounts
/// at `/volumes/<disk>`.
const fn linux_suite_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: LINUX_SUITE_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the test
/// updates of the installed system ([`UPDATE_RELEASES`]), which Spark
/// mounts at `/volumes/<disk>`.
pub const fn update_releases_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: UPDATE_RELEASES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the update
/// file of [`TEST_SERVER`]'s bridge release, which Spark mounts at
/// `/volumes/<disk>` ([`UPDATE_FILE`]).
pub const fn update_file_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: UPDATE_FILE, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A FAT32 disk on the whole disk holding a test catalog
/// ([`CATALOG_SITE`]), which Spark mounts at `/volumes/<disk>`.
const fn catalog_site_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: CATALOG_SITE, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A virtio config disk of `kib` KiB ([`CLOUD_CONFIG`]): FAT12, as
/// cloud-localds makes one, labelled CIDATA.
const fn cloud_config_disk(kib: u64) -> Disk {
    Disk { fat: CLOUD_CONFIG, ..fat_disk(kib, 12, "CIDATA", Table::None, Bus::Virtio) }
}

/// A FAT32 virtio disk of `kib` KiB, labelled `label`, holding the files
/// of [`SERVICE_BUNDLES`] ([`SERVICE_FILES`]), which Spark mounts at
/// `/volumes/<disk>`.
const fn service_files_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: SERVICE_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A virtio disk of `kib` KiB, labelled `label`, holding a test catalog of
/// two versions of each test bundle ([`UPDATE_SITE`]), which Spark mounts
/// at `/volumes/<disk>`.
const fn update_site_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: UPDATE_SITE, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A virtio disk of `kib` KiB, labelled `label`, holding a test catalog of
/// two versions of each test bundle that signs their rollouts
/// ([`WAVES_SITE`]), which Spark mounts at `/volumes/<disk>`.
const fn waves_site_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: WAVES_SITE, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A virtio disk of `kib` KiB, labelled `label`, holding a test catalog
/// before and after it withdraws versions ([`WITHDRAW_SITE`]), which Spark
/// mounts at `/volumes/<disk>`.
const fn withdraw_site_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: WITHDRAW_SITE, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A virtio disk of `kib` KiB, labelled `label`, holding a test catalog of
/// two lines of a test bundle ([`LINES_SITE`]), which Spark mounts at
/// `/volumes/<disk>`.
const fn lines_site_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: LINES_SITE, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// A virtio disk of `kib` KiB, labelled `label`, holding almanac's first
/// version, whose feed the host serves ([`FEED_FILES`]), which Spark
/// mounts at `/volumes/<disk>`.
const fn feed_files_disk(kib: u64, label: &'static str) -> Disk {
    Disk { fat: FEED_FILES, ..fat_disk(kib, 32, label, Table::None, Bus::Virtio) }
}

/// The storage test's disks: FAT12, FAT16 and FAT32 on whole disks, and
/// FAT32 in an MBR partition, as virtio disks. Spark mounts them at
/// `/volumes/vda`, `vdb`, `vdc` and `vdd1`.
const STORAGE_DISKS: &[Disk] = &[
    fat_disk(1440, 12, "RADIX12", Table::None, Bus::Virtio),
    fat_disk(32 * 1024, 16, "RADIX16", Table::None, Bus::Virtio),
    fat_disk(64 * 1024, 32, "RADIX32", Table::None, Bus::Virtio),
    fat_disk(48 * 1024, 32, "RADIXPART", Table::Mbr, Bus::Virtio),
];

/// The same disks on SATA, the last one solid state (QEMU's rotation rate
/// of 1) and its partition in a GPT.
const SATA_DISKS: &[Disk] = &[
    fat_disk(1440, 12, "RADIX12", Table::None, Bus::Sata),
    fat_disk(32 * 1024, 16, "RADIX16", Table::None, Bus::Sata),
    fat_disk(64 * 1024, 32, "RADIX32", Table::None, Bus::Sata),
    Disk {
        device: ",rotation_rate=1",
        ..fat_disk(48 * 1024, 32, "RADIXPART", Table::Gpt, Bus::Sata)
    },
];

/// The same disks as USB sticks: two at SuperSpeed on root ports, `sdb`
/// and `sdc` after the boot stick's `sda`, and two at full speed behind
/// a hub ([`USB_HUB`]), `sdd` and `sde1`, the partition in a GPT.
const USB_DISKS: &[Disk] = &[
    fat_disk(1440, 12, "RADIX12", Table::None, Bus::Usb("2")),
    fat_disk(32 * 1024, 16, "RADIX16", Table::None, Bus::Usb("3")),
    fat_disk(64 * 1024, 32, "RADIX32", Table::None, Bus::Usb("4.1")),
    fat_disk(48 * 1024, 32, "RADIXPART", Table::Gpt, Bus::Usb("4.2")),
];

/// The same disks as USB disks that speak UAS, after the boot stick's
/// `sda`: two logical units of one at SuperSpeed (`sdb` and `sdc`), and
/// two at high speed (`sdd` and `sde1`, the partition in a GPT), with
/// [`UAS_PORTS`].
const UAS_DISKS: &[Disk] = &[
    fat_disk(1440, 12, "RADIX12", Table::None, Bus::Uas("2", 0)),
    fat_disk(32 * 1024, 16, "RADIX16", Table::None, Bus::Uas("2", 1)),
    fat_disk(64 * 1024, 32, "RADIX32", Table::None, Bus::Uas("3", 0)),
    fat_disk(48 * 1024, 32, "RADIXPART", Table::Gpt, Bus::Uas("4", 0)),
];

/// The hub [`USB_DISKS`] has two of its sticks behind, at QEMU port 4.
const USB_HUB: &[&str] = &["-device", "usb-hub,bus=xhci.0,port=4"];

/// The stick of the `volumes` test, after the boot stick's `sda`: `sdb`,
/// which volumed(8) mounts by its label once it is plugged in again.
const VOLUME_DISKS: &[Disk] = &[fat_disk(32 * 1024, 16, "DUKOVOUSB", Table::None, Bus::Usb("2"))];

/// What volumetest writes on the stick before it ejects it.
const VOLUME_TEXT: &[u8] = b"written on Dukovo, ejected safely\n";

/// The same disks as NVMe namespaces, two on each of two controllers:
/// `nvme0n1`, `nvme0n2`, `nvme1n1` and `nvme1n2p1`, the partition in a
/// GPT.
const NVME_DISKS: &[Disk] = &[
    fat_disk(1440, 12, "RADIX12", Table::None, Bus::Nvme(0)),
    fat_disk(32 * 1024, 16, "RADIX16", Table::None, Bus::Nvme(0)),
    fat_disk(64 * 1024, 32, "RADIX32", Table::None, Bus::Nvme(1)),
    fat_disk(48 * 1024, 32, "RADIXPART", Table::Gpt, Bus::Nvme(1)),
];

/// The storage test's disks with sectors of 4 KiB, and their filesystems
/// with them: FAT32 on two NVMe namespaces, whole and in a GPT, the
/// smallest a FAT32 volume of such sectors can be, and FAT12 and FAT16 on
/// virtio disks: `nvme0n1`, `nvme0n2p1`, `vda` and `vdb`, in the order
/// the kernel finds them, as the NVMe controller comes first.
const DISKS_4K: &[Disk] = &[
    Disk { sector: 4096, ..fat_disk(288 * 1024, 32, "RADIX32", Table::None, Bus::Nvme(0)) },
    Disk { sector: 4096, ..fat_disk(288 * 1024, 32, "RADIXPART", Table::Gpt, Bus::Nvme(0)) },
    Disk { sector: 4096, ..fat_disk(1440, 12, "RADIX12", Table::None, Bus::Virtio) },
    Disk { sector: 4096, ..fat_disk(32 * 1024, 16, "RADIX16", Table::None, Bus::Virtio) },
];

/// The size of the raw disks of the `disk-raw` and `disk-errors` tests.
const RAW_KIB: u64 = 8 * 1024;

/// A raw test disk on `bus`, which the host checks with `check`.
const fn raw_disk(bus: Bus, check: DiskCheck) -> Disk {
    Disk {
        kib: RAW_KIB,
        fat: 0,
        cluster: 0,
        label: "",
        table: Table::None,
        bus,
        sector: 512,
        device: "",
        errors: None,
        read_only: false,
        check,
    }
}

/// The `disk-raw` test's disks: one virtio, one solid state SATA disk and
/// an NVMe namespace.
const RAW_DISKS: &[Disk] = &[
    raw_disk(Bus::Virtio, raw_check),
    Disk { device: ",rotation_rate=1", ..raw_disk(Bus::Sata, raw_check) },
    raw_disk(Bus::Nvme(0), raw_check),
];

/// The `iommu` test's disks: [`RAW_DISKS`], the virtio disk's DMA going
/// through the IOMMU as every other device's does.
const IOMMU_DISKS: &[Disk] = &[
    Disk { device: ",disable-legacy=on,iommu_platform=on", ..raw_disk(Bus::Virtio, raw_check) },
    Disk { device: ",rotation_rate=1", ..raw_disk(Bus::Sata, raw_check) },
    raw_disk(Bus::Nvme(0), raw_check),
];

/// The `disk-raw-4k` test's disks, of 4 KiB sectors: one virtio disk and
/// an NVMe namespace.
const RAW_DISKS_4K: &[Disk] = &[
    Disk { sector: 4096, ..raw_disk(Bus::Virtio, raw_check) },
    Disk { sector: 4096, ..raw_disk(Bus::Nvme(0), raw_check) },
];

/// What the `disk-raw` test's program writes to each disk: at these
/// offsets, these many bytes, each the complement of the one there
/// before; and one write of 20 bytes 10 before the end, of which 10 fit.
/// Then it discards [`RAW_DISCARD`] (offset and length), which QEMU
/// zeroes. The program (userspace/storage) has the same lists.
const RAW_WRITES: &[(u64, u64)] =
    &[(513, 3), (3 * 512 - 1, 2), (20 * 4096 + 100, 70_000), (1 << 20, 8192)];
const RAW_DISCARD: (u64, u64) = (4 << 20, 1 << 20);

/// The `net` test's network card: virtio 1.0 only, behind the IOMMU, with
/// the MAC address the test looks for.
const NET_CARD: &str = "virtio-net-pci,netdev=n0,disable-legacy=on,iommu_platform=on,\
                        mac=52:54:00:12:34:56";

/// The `sockets` test's network: QEMU's user network, which runs `cat`
/// for each connection to 10.0.2.100 port 7, the test's echo server.
const ECHO_NETDEV: &str = "user,id=n0,guestfwd=tcp:10.0.2.100:7-cmd:cat";

/// The size of the `disk-check` test's disk: the smallest disktest takes.
const CHECK_KIB: u64 = 128 * 1024;

/// The `disk-check` test's disk: an NVMe namespace of the first
/// controller, whose serial number is `dukovo-test-0`, which the host
/// checks with Linux's side of disktest ([`linux_disk_check`]).
const CHECK_DISKS: &[Disk] =
    &[Disk { kib: CHECK_KIB, check: linux_disk_check, ..raw_disk(Bus::Nvme(0), raw_check) }];

/// The `disk-errors` test's disks, a SATA disk and an NVMe namespace,
/// and the errors QEMU gives their reads and writes ([`ERROR_RULES`]):
/// a read of sector 6000 fails once, one of sector 10000 every time, and
/// so does a write of sector 12000. The program (userspace/storage) reads
/// and writes those sectors.
const ERROR_DISKS: &[Disk] = &[
    Disk { errors: Some(error_rules), ..raw_disk(Bus::Sata, raw_unchanged) },
    Disk { errors: Some(error_rules), ..raw_disk(Bus::Nvme(0), raw_unchanged) },
];

/// The `disk-health` test's disks, raw: a SATA disk, which keeps SMART,
/// an NVMe namespace, whose controller keeps a health log, and a virtio
/// disk, which keeps neither: `sda`, `nvme0n1` and `vda`.
const HEALTH_DISKS: &[Disk] = &[
    raw_disk(Bus::Sata, raw_unchanged),
    raw_disk(Bus::Nvme(0), raw_unchanged),
    raw_disk(Bus::Virtio, raw_unchanged),
];

/// The `storage-tools` test's disks: FAT32 in a GPT partition, `vda1`,
/// and a Btrfs disk to write, `vdb`, which Spark mounts at
/// `/volumes/vda1` and `/volumes/vdb`.
const TOOLS_DISKS: &[Disk] = &[
    fat_disk(48 * 1024, 32, "RADIXPART", Table::Gpt, Bus::Virtio),
    btrfs_disk(Bus::Virtio, 512, BTRFS_NEW, btrfs_checked),
];

/// [`ERROR_RULES`], for each of [`ERROR_DISKS`].
fn error_rules(_: usize) -> String {
    ERROR_RULES.into()
}

/// The size of the `btrfs` test's disks.
const BTRFS_KIB: u64 = 128 * 1024;

/// A Btrfs test disk on `bus`, with sectors of `sector` bytes, holding
/// `fat` ([`BTRFS`] or [`BTRFS_NEW`]), which the host checks with
/// `check`.
const fn btrfs_disk(bus: Bus, sector: u64, fat: u8, check: DiskCheck) -> Disk {
    Disk {
        kib: BTRFS_KIB,
        fat,
        cluster: 0,
        label: "RADIXBTRFS",
        table: Table::None,
        bus,
        sector,
        device: "",
        errors: None,
        read_only: false,
        check,
    }
}

/// The `btrfs` test's disks: an NVMe namespace of 4 KiB sectors with
/// BLAKE2b, nodes of 4 KiB, metadata once, data compressed with zstd and
/// holes named, without `no-holes`, which Radix does not write; and a
/// virtio disk made as `mkfs.btrfs` makes one by default (CRC-32C, nodes
/// of 16 KiB, metadata twice) but for data compressed with zlib, attached
/// read-only, as QEMU's NVMe namespaces do not say they are
/// ([`make_btrfs`]): `nvme0n1` and `vda`, in the order the kernel finds
/// them, as the NVMe controller comes first. Spark mounts both read-only,
/// and the host checks that they are as it made them.
const BTRFS_DISKS: &[Disk] = &[
    btrfs_disk(Bus::Nvme(0), 4096, BTRFS, btrfs_unchanged),
    Disk { read_only: true, ..btrfs_disk(Bus::Virtio, 512, BTRFS, btrfs_unchanged) },
];

/// The `btrfs-write` test's disks: of the `btrfs` test's two kinds, but
/// holding only the host's file; Linux's `btrfs check` checks them after
/// each boot. Spark has the first, [`BTRFS_COMPRESSED`], compress what is
/// written to it.
const BTRFS_WRITE_DISKS: &[Disk] = &[
    btrfs_disk(Bus::Nvme(0), 4096, BTRFS_NEW, btrfs_checked),
    btrfs_disk(Bus::Virtio, 512, BTRFS_NEW, btrfs_checked),
];

/// The disk of the `btrfs-write` test that compresses (its command line
/// names it to Spark too).
const BTRFS_COMPRESSED: &str = "nvme0n1";

/// The `btrfs-power-cut` test's disk: a virtio disk as `mkfs.btrfs` makes
/// one by default, holding only the host's file.
const POWER_CUT_DISKS: &[Disk] = &[btrfs_disk(Bus::Virtio, 512, BTRFS_NEW, btrfs_cut)];

/// The `btrfs-log` test's disk: the virtio disk of 128 MiB Linux left
/// with a log of fsyncs to replay.
const LOG_DISKS: &[Disk] =
    &[Disk { label: "LOG", ..btrfs_disk(Bus::Virtio, 512, BTRFS_LOG, btrfs_replayed) }];

/// The `btrfs-raid` test's disks: two virtio disks of 512 MiB, `vda` and
/// `vdb`, of one Btrfs RAID1, a third, `vdc`, that the second boot puts
/// in the place of `vdb`, pulled out (ADR 0155), and a fourth, `vdd`,
/// that it adds before it balances and takes `vda` out (ADR 0159).
const RAID_DISKS: &[Disk] = &[RAID_DISK, RAID_DISK, RAID_NEW, RAID_NEW];

/// A disk of the `btrfs-raid` test.
const RAID_DISK: Disk = Disk {
    kib: 512 * 1024,
    label: "RAIDTEST",
    ..btrfs_disk(Bus::Virtio, 512, BTRFS_RAID, raid_checked)
};

/// The `btrfs-raid-pull` test's disks: two virtio disks of 512 MiB, `vda`
/// and `vdb`, of one Btrfs RAID1, one of which QEMU fails at a random
/// write ([`pull_rules`]).
const RAID_PULL_DISKS: &[Disk] = &[RAID_PULLED, RAID_PULLED];

/// A disk of the `btrfs-raid-pull` test.
const RAID_PULLED: Disk = Disk { label: "RAIDPULL", errors: Some(pull_rules), ..RAID_DISK };

/// The writes to a disk of the `btrfs-raid-pull` test before the one it
/// fails at: [`PULL_FIRST`] and fewer than [`PULL_SPAN`] more. The first
/// boot writes each disk some 150 times (QEMU's `virtio_blk_handle_write`
/// trace), so the disk fails in the first third, and commits come after
/// that leave it behind.
const PULL_FIRST: u32 = 1;
const PULL_SPAN: u32 = 48;

/// The disk of the `btrfs-raid` test that replaces the one pulled out:
/// raw bytes, of no filesystem, until the second boot rebuilds onto it.
const RAID_NEW: Disk = Disk { fat: 0, label: "", ..RAID_DISK };

/// The `swap` test's disk: a swap area of 1.5 GiB on a virtio disk, `vda`.
const SWAP_DISKS: &[Disk] = &[Disk {
    kib: SWAP_KIB,
    fat: SWAP,
    cluster: 0,
    label: "SWAPTEST",
    table: Table::None,
    bus: Bus::Virtio,
    sector: 512,
    device: "",
    errors: None,
    read_only: false,
    check: swap_kept,
}];

/// The size of the `swap` test's area, in KiB: room for all the test fills
/// and its child's copies, however much memory the boot archive takes.
const SWAP_KIB: u64 = 3 << 19;

/// The UUID the host's `mkswap` gives the `swap` test's area.
const SWAP_UUID: &str = "6c6f9a34-1b7e-4f0e-9a51-0d2f3c5b8e17";

/// The `root` test's disk: a copy of the test image with a Dukovo root
/// partition, its third, as a virtio disk: `vda3`. For a case that boots
/// a CD, whose test image is an ISO, the root is the whole disk: `vda`.
const ROOT_DISKS: &[Disk] =
    &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }];

/// The round of the storage program's churn after whose file the
/// `btrfs-power-cut` test cuts the power, 0 to 1.5 seconds later.
const CUT_AFTER: usize = 30;

/// An exFAT test disk on `bus` of `kib` KiB, with clusters of `cluster`
/// bytes, which exfatprogs' `fsck.exfat` checks after each boot.
const fn exfat_disk(kib: u64, cluster: u32, label: &'static str, bus: Bus) -> Disk {
    Disk {
        kib,
        fat: EXFAT,
        cluster,
        label,
        table: Table::None,
        bus,
        sector: 512,
        device: "",
        errors: None,
        read_only: false,
        check: exfat_checked,
    }
}

/// The `exfat-write` test's disks: an NVMe namespace with clusters of 32
/// KiB, larger than a page, and a virtio disk with clusters of a sector:
/// `nvme0n1` and `vda`, in the order the kernel finds them.
const EXFAT_DISKS: &[Disk] = &[
    exfat_disk(64 * 1024, 32 * 1024, "RADIXEXFAT", Bus::Nvme(0)),
    exfat_disk(32 * 1024, 512, "RADIXSMALL", Bus::Virtio),
];

/// An ext4 test disk on `bus` of `kib` KiB, with sectors of `sector`
/// bytes and blocks of `block`, as `mkfs.ext4` makes it, which the host
/// checks with `check`.
const fn ext4_disk(
    kib: u64,
    block: u32,
    label: &'static str,
    bus: Bus,
    sector: u64,
    check: DiskCheck,
) -> Disk {
    Disk {
        kib,
        fat: EXT4,
        cluster: block,
        label,
        table: Table::None,
        bus,
        sector,
        device: "",
        errors: None,
        read_only: false,
        check,
    }
}

/// The `ext4-write` test's disks: an NVMe namespace of 4 KiB sectors with
/// 4 KiB blocks, as `mkfs.ext4` makes it by default, and a virtio disk
/// with 1 KiB blocks, smaller than a page: `nvme0n1` and `vda`, in the
/// order the kernel finds them.
const EXT4_DISKS: &[Disk] = &[
    ext4_disk(64 * 1024, 4096, "RADIXEXT4", Bus::Nvme(0), 4096, ext4_checked),
    ext4_disk(32 * 1024, 1024, "RADIXSMALL", Bus::Virtio, 512, ext4_checked),
];

/// The `ext4-power-cut` test's disk: a virtio disk as `mkfs.ext4` makes
/// one by default, holding only the host's file.
const EXT4_CUT_DISKS: &[Disk] =
    &[ext4_disk(64 * 1024, 4096, "RADIXEXT4", Bus::Virtio, 512, ext4_cut)];

/// QEMU's blkdebug rules for [`ERROR_DISKS`].
const ERROR_RULES: &str = "[inject-error]\nevent = \"read_aio\"\nerrno = \"5\"\nsector = \"6000\"\nonce = \"on\"\n\n\
     [inject-error]\nevent = \"read_aio\"\nerrno = \"5\"\nsector = \"10000\"\n\n\
     [inject-error]\nevent = \"write_aio\"\nerrno = \"5\"\nsector = \"12000\"\n";

/// What the storage test's program writes (userspace/storage), as the
/// host reads it back with mtools.
const STORAGE_HELLO: &[u8] = b"Written by Dukovo before a reboot.\n";
const STORAGE_LONG_NAME: &str = "A file with a long name, and spaces.txt";
const STORAGE_BIG: usize = 200 * 1024 + 123;
const STORAGE_MANY: usize = 40;
/// What the host writes to each disk between the boots, for the program
/// to read back.
const STORAGE_FROM_HOST: &[u8] = b"Written on the host between the boots.\n";
/// Its name, which `mkfs.btrfs` puts on a Btrfs disk to write before the
/// first boot instead.
const STORAGE_FROM_HOST_NAME: &str = "Written on the host.txt";
/// The size of the program's `grow.bin`, on Btrfs volumes only.
const STORAGE_GROW: usize = 12 * 1024 * 1024 + 4321;
/// The size of the program's `words.txt` on a Btrfs volume, and the text
/// of each of its 64-byte lines after the line's number.
const STORAGE_WORDS: usize = 4 * 128 * 1024 + 70_001;
const STORAGE_WORDS_LINE: &[u8; 56] = b" words of a file that compresses, alike on each of them\n";

/// The CPU the microcode test emulates: an Intel Skylake client part,
/// signature 0x506e3.
const MICROCODE_CPU: &str = "qemu64,vendor=GenuineIntel,family=6,model=94,stepping=3";
const MICROCODE_SIGNATURE: u32 = 0x506e3;
const MICROCODE_REVISION: u32 = 0x7f;

// Each phase that is built in parallel with others adds its boot tests to
// a file of its own, so that two pull requests do not add theirs at the
// same place in CASES. They run after CASES, in the order of the phases.
mod addresses;
pub(crate) mod affected;
mod console_client;
pub(crate) mod container_bench;
pub(crate) mod container_fixtures;
mod fuzz;
mod gguf;
mod go_suite;
pub(crate) mod linux_bench;
mod linux_suite;
mod matrix;
mod on_dukovo;
mod phase11;
mod phase12;
mod phase13;
mod replay;
mod screens;
pub mod soak;
mod stall;
mod upgrade;
mod viewer;
mod wheels;

/// The boot tests in test/cases, one file each, which build.rs lists (see
/// test/cases/README.md): two pull requests that add a test each then
/// touch no line in common, as they still did in a phase's file.
mod cases {
    #[allow(unused_imports)]
    use super::*;
    include!(concat!(env!("OUT_DIR"), "/cases.rs"));
}

/// Every boot test, in the order they run: CASES, each phase's, then
/// those in test/cases.
pub fn all_cases() -> impl Iterator<Item = &'static Case> {
    CASES
        .iter()
        .chain(phase11::CASES)
        .chain(phase12::CASES)
        .chain(phase13::CASES)
        .chain(cases::FILES.iter().map(|&(_, case, _)| case))
        .chain(upgrade::cases())
}

/// The boot tests in test/cases, with the description their files'
/// `//!` lines give, for dukovo-boot-tests(7).
pub fn described_cases() -> impl Iterator<Item = (&'static Case, String)> {
    cases::FILES.iter().map(|&(_, case, text)| (case, file_doc(text))).chain(upgrade::described())
}

/// The `//!` lines at the top of `text`, without their marker.
fn file_doc(text: &str) -> String {
    let mut doc = String::new();
    for line in text.lines().filter_map(|line| line.strip_prefix("//!")) {
        doc.push_str(line.strip_prefix(' ').unwrap_or(line));
        doc.push('\n');
    }
    doc.trim().to_string()
}

/// `--shard <part>/<parts>`, as CI gives it to run the boot tests on
/// several machines at once.
fn parse_shard(value: &str) -> Result<(usize, usize)> {
    let parsed = value.split_once('/').and_then(|(part, parts)| {
        Some((part.parse::<usize>().ok()?, parts.parse::<usize>().ok()?))
    });
    match parsed {
        Some((part, parts)) if (1..=parts).contains(&part) => Ok((part, parts)),
        _ => crate::bail!("--shard takes <part>/<parts> such as 1/3, not `{value}`"),
    }
}

/// How long each boot test takes on CI, from test/times.txt: `name seconds`
/// lines, and `#` comments.
const TIMES: &str = include_str!("test/times.txt");

/// What test/times.txt counts a boot test it does not name as, in seconds:
/// about the average, so that a new test needs no line there to be shared
/// out fairly.
const UNTIMED_SECONDS: u32 = 40;

/// The lines of test/times.txt, as (name, seconds).
fn timed_cases() -> impl Iterator<Item = (&'static str, Option<u32>)> {
    TIMES.lines().filter(|line| !line.is_empty() && !line.starts_with('#')).map(|line| {
        let (name, seconds) = line.split_once(' ').unwrap_or((line, ""));
        (name, seconds.parse().ok())
    })
}

/// How long `case` takes on CI by test/times.txt.
fn case_seconds(case: &Case) -> u32 {
    timed_cases()
        .find(|&(name, _)| name == case.name)
        .and_then(|(_, seconds)| seconds)
        .unwrap_or(UNTIMED_SECONDS)
}

/// How long each boot of `case` may take before a wait gives up:
/// `timeout`, or three times its line in test/times.txt when that is
/// more, for a test that must wait out minutes of the clock (`crontab`
/// signs out three times for a minute each). Three times leaves room for
/// a machine without KVM.
fn case_budget(case: &Case, timeout: Duration) -> Duration {
    timeout.max(Duration::from_secs(3 * u64::from(case_seconds(case))))
}

/// Whether `case` installs the compilers that run on Dukovo, whose ports
/// take hours to build (ADR 1442).
fn needs_compilers(case: &Case) -> bool {
    case.disks.iter().any(|disk| matches!(disk.fat, COMPILERS_FILES | SELF_BUILD_FILES))
}

/// `cases` without those that only a run that names them takes: the ones
/// that need a fixture of an old release, and the compilers'.
fn without_named_only(cases: Vec<&Case>) -> Vec<&Case> {
    let mut cases = upgrade::without_fixture_cases(cases);
    cases.retain(|case| {
        let left_out = needs_compilers(case);
        if left_out {
            eprintln!(
                "The boot test {} is left out, as the compilers take hours to build; name it \
                 with --case",
                case.name
            );
        }
        !left_out
    });
    cases
}

/// Whether `case` installs the catalog's bundles, which ob packs before
/// the first such test of a run.
fn needs_packing(case: &Case) -> bool {
    case.disks.iter().any(|disk| {
        matches!(
            disk.fat,
            BUNDLE_FILES
                | BUILD_TOOLS_FILES
                | CADDY_FILES
                | BOX_FILES
                | CATALOG_SITE
                | COMPILERS_FILES
                | DEV_TOOLS_FILES
                | GAMES_FILES
                | GO_APPS_FILES
                | GO_SUITE_FILES
                | GO_TOOLCHAIN_FILES
                | HOLLAMA_FILES
                | LINUX_BENCH_FILES
                | LINUX_NODE_FILES
                | LINUX_SUITE_FILES
                | LINUX_VIEW_FILES
                | OLLAMA_FILES
                | OPEN_WEBUI_FILES
                | PHP_FILES
                | PODMAN_FILES
                | POSTGRESQL_FILES
                | POSTGRESQL_SERVICE_FILES
                | PYTHON_FILES
                | PYTHON_WHEELS_FILES
                | QEMU_FILES
                | SELF_BUILD_FILES
                | WEBSITES_FILES
        )
    })
}

/// Whether `case` runs the test programs of DukUI's windows, which the
/// first such test of a run builds (`dukui_window::make_disk_of`).
/// `dukui-actions` is not one: it builds its program apart from theirs.
fn needs_dukui_programs(case: &Case) -> bool {
    case.disks.iter().any(|disk| {
        matches!(
            disk.fat,
            DESKTOP_RESTART_FILES
                | DESKTOP_YOURS_FILES
                | DUKUI_DOCUMENTS_FILES
                | DUKUI_FILES
                | DUKUI_FRAMES_FILES
                | DUKUI_GALLERY_FILES
                | DUKUI_GAME_FILES
                | DUKUI_INPUT_FILES
                | DUKUI_RECONNECT_FILES
                | DUKUI_TEXT_FILES
                | DUKUI_TIME_FILES
                | DUKUI_WIDGETS_FILES
                | SDK_TRACE_FILES
                | SDK_WATCH_FILES
                | WINDOW_TABS_FILES
        )
    })
}

/// Whether `case` starts the SDK's test machine, which [`build_for`] makes
/// before any test runs: its image, and the host's `dukovo`.
fn needs_test_machine(case: &Case) -> bool {
    case.name == cases::sdk_machine::CASE.name
}

/// Whether `case` runs the host's `dukovo`, which the first such test of a
/// run builds.
fn needs_dukovo(case: &Case) -> bool {
    case.name == cases::sdk_publish::CASE.name
}

/// What a run makes once, for the first of its tests that needs it.
struct Preparation {
    /// Whether a test needs it.
    needed: fn(&Case) -> bool,
    /// About how long it takes on CI.
    seconds: u32,
}

/// The preparations test/times.txt leaves out of the lines of the tests
/// that need them, as only the first test of a run waits for one.
const PREPARATIONS: [Preparation; 4] = [
    // The catalog's bundles, packed as many at once as the runner has
    // CPUs: Go's, the longest, takes about a minute.
    Preparation { needed: needs_packing, seconds: 90 },
    // The window server with the feature `test-input`, the gallery and
    // dukui-test, which have DukUI compiled anew for the features of each:
    // as long as all three take, as most shards with such tests need them.
    Preparation { needed: needs_dukui_programs, seconds: 890 },
    Preparation { needed: needs_test_machine, seconds: 240 },
    Preparation { needed: needs_dukovo, seconds: 150 },
];

/// How long `cases` take on CI by test/times.txt, with what they need made
/// before them.
fn cases_seconds(cases: &[&Case]) -> u32 {
    let preparing = PREPARATIONS
        .iter()
        .filter(|preparation| cases.iter().any(|case| (preparation.needed)(case)))
        .map(|preparation| preparation.seconds);
    preparing.chain(cases.iter().map(|case| case_seconds(case))).sum()
}

/// The cases of shard `part` of `parts`, chosen so that every shard takes
/// about as long by test/times.txt ([`shards_of`]). Every shard's job works
/// this out for itself, so it depends only on the cases and the times file;
/// within a shard the cases keep their order in `cases`.
fn in_shard(cases: Vec<&Case>, part: usize, parts: usize) -> Vec<&Case> {
    let seconds: Vec<u32> = cases.iter().map(|case| case_seconds(case)).collect();
    let shard_of = shards_of(&cases, &seconds, parts);
    let mine = cases.into_iter().zip(shard_of).filter(|&(_, shard)| shard == part - 1);
    mine.map(|(case, _)| case).collect()
}

/// Which of `parts` shards, counted from 0, each of `cases` is in, which take
/// `seconds` each: the longest of [`together`] goes first, each to the shard
/// it would end soonest in ("longest first", which ends within one of them of
/// even). A shard pays for each of [`PREPARATIONS`] once, with its first test
/// that needs it.
fn shards_of(cases: &[&Case], seconds: &[u32], parts: usize) -> Vec<usize> {
    let mut longest_first: Vec<(u32, Vec<usize>)> = together(cases, seconds, parts)
        .into_iter()
        .map(|tests| (tests.iter().map(|&i| seconds[i]).sum(), tests))
        .collect();
    // A stable sort: equal times stay in their own order.
    longest_first.sort_by_key(|&(long, _)| std::cmp::Reverse(long));
    let mut busy = vec![0u32; parts];
    let mut prepared = vec![[false; PREPARATIONS.len()]; parts];
    let mut shard_of = vec![0usize; cases.len()];
    for (long, tests) in longest_first {
        let needed = PREPARATIONS
            .each_ref()
            .map(|preparation| tests.iter().any(|&i| (preparation.needed)(cases[i])));
        let cost = |shard: usize| {
            let missing = PREPARATIONS
                .iter()
                .zip(needed.iter().zip(prepared[shard]))
                .filter(|&(_, (needed, made))| *needed && !made)
                .map(|(preparation, _)| preparation.seconds);
            long + missing.sum::<u32>()
        };
        // The shard that would end soonest; of equals, the first.
        let shard = (0..parts).min_by_key(|&shard| (busy[shard] + cost(shard), shard)).unwrap_or(0);
        busy[shard] += cost(shard);
        for (made, needed) in prepared[shard].iter_mut().zip(needed) {
            *made |= needed;
        }
        for i in tests {
            shard_of[i] = shard;
        }
    }
    shard_of
}

/// `cases`, by their places, as they are shared out between `parts` shards:
/// those that need one of [`PREPARATIONS`] together, and every other one
/// alone. Shared out one by one, such tests would be split as soon as one of
/// them ended sooner in a shard that makes the preparation once more than in
/// the one that has it, by a time that is a few seconds longer. Where they
/// take more than an even share of all the tests they are in as few groups as
/// keep each within one, and where no number of groups does, each is alone.
fn together(cases: &[&Case], seconds: &[u32], parts: usize) -> Vec<Vec<usize>> {
    let share = seconds.iter().sum::<u32>() / parts as u32;
    let mut alone: Vec<usize> = (0..cases.len()).collect();
    let mut shared_out = Vec::new();
    for preparation in &PREPARATIONS {
        let (need, others): (Vec<usize>, Vec<usize>) =
            alone.iter().partition(|&&i| (preparation.needed)(cases[i]));
        let long: u32 = need.iter().map(|&i| seconds[i]).sum();
        let fits = |&groups: &u32| long + groups * preparation.seconds <= groups * share;
        if !need.is_empty()
            && let Some(groups) = (1..=parts as u32).find(fits)
        {
            shared_out.extend(evenly(need, seconds, groups as usize));
            alone = others;
        }
    }
    shared_out.extend(alone.into_iter().map(|i| vec![i]));
    shared_out
}

/// `tests`, by their places, in `groups` that take about as long as each
/// other: the longest first, each to the group with the least so far.
fn evenly(mut tests: Vec<usize>, seconds: &[u32], groups: usize) -> Vec<Vec<usize>> {
    tests.sort_by_key(|&i| std::cmp::Reverse(seconds[i]));
    let mut shared_out = vec![(0u32, Vec::new()); groups];
    for i in tests {
        if let Some((long, group)) = shared_out.iter_mut().min_by_key(|(long, _)| *long) {
            *long += seconds[i];
            group.push(i);
        }
    }
    shared_out.into_iter().map(|(_, group)| group).collect()
}

/// The boot tests, in the order they run. New ones of a phase built in
/// parallel go in that phase's file (test/phase11.rs and so on) instead.
pub const CASES: &[Case] = &[
    Case {
        name: "uefi-usb",
        about: "4 CPUs boot under UEFI from USB",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "qemu-exit",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: boot,
        disks: &[],
        second: None,
    },
    Case {
        name: "bios-usb",
        about: "4 CPUs boot under BIOS from USB, with the lock checker on",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: boot,
        disks: &[],
        second: None,
    },
    Case {
        name: "uefi-cdrom",
        about: "4 CPUs boot under UEFI from CD-ROM, local APICs in xAPIC mode",
        firmware: Firmware::Uefi,
        media: Media::Cdrom,
        cmdline: "qemu-exit nox2apic",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: boot_xapic,
        disks: &[],
        second: None,
    },
    Case {
        name: "bios-cdrom",
        about: "4 CPUs boot under BIOS from CD-ROM, without KASLR and PCIDs",
        firmware: Firmware::Bios,
        media: Media::Cdrom,
        cmdline: "qemu-exit nokaslr nopcid",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: boot,
        disks: &[],
        second: None,
    },
    Case {
        name: "screen",
        about: "the boot log is readable on the UEFI framebuffer",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        // A program, so that Spark starts no services: consoled would take
        // the screen from the log.
        cmdline: "-- /system/tests/hello",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: screen_log,
        disks: &[],
        second: None,
    },
    Case {
        name: "consoles",
        about: "a normal boot shows a shell on consoled's virtual consoles; typing, /etc/os-release names Dukovo and its version, notifications on the bottom line, Alt+F2, a German keyboard layout, poweroff",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        // No program: Spark starts the services, as on a normal boot.
        cmdline: "console-sign-in=off",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: consoles,
        disks: &[],
        second: None,
    },
    Case {
        name: "power-button",
        about: "a normal boot under BIOS; pressing the ACPI power button stops the services and powers the machine off",
        firmware: Firmware::Bios,
        media: Media::Usb,
        // No program: Spark starts the services, as on a normal boot.
        cmdline: "",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: power_button,
        disks: &[],
        second: None,
    },
    Case {
        name: "aml-off",
        about: "with aml=off no AML runs, under UEFI: the kernel hears the ACPI power button and powers the machine off by itself",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "aml=off",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: power_button,
        disks: &[],
        second: None,
    },
    Case {
        name: "acpi-power",
        about: "QEMU with an ACPI table of the test's: uACPI finds its battery, AC adapter, lid and power button, Linux's /sys/class/power_supply and /proc/acpi/button/lid show them at the console, the lid is an input device that reports closing and opening and nothing for a notify that changes nothing, /kernel/supply_changes moves when the adapter goes online or offline and the battery is read again, and the power button powers off",
        firmware: Firmware::Bios,
        media: Media::Usb,
        // No program: Spark starts the console, as on a normal boot.
        // `selftest=acpi-method` gives the kernel the file that runs the
        // SSDT's test methods.
        cmdline: "selftest=acpi-method init-after-selftest console-sign-in=off",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-acpitable", POWER_TABLE],
        script: acpi_power,
        disks: &[],
        second: None,
    },
    Case {
        name: "acpi-thermal",
        about: "QEMU with an ACPI table of the test's: uACPI finds its thermal zone, Linux's /sys/class/thermal and sensors show it at the console, and as it warms past its passive, hot and critical trip points the kernel says so and Spark powers the machine off",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "console-sign-in=off",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-acpitable", THERMAL_TABLE],
        script: acpi_thermal,
        disks: &[],
        second: None,
    },
    Case {
        name: "usb-devices",
        about: "the xHCI controller under UEFI names the boot stick, a keyboard, two hubs and the devices behind them, lsusb lists them and their tree, the controller follows devices plugged in and pulled out, and has no Debug Capability for dbc",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        // No program: Spark starts the services, and the power button ends
        // the test. QEMU's controller has no Debug Capability for `dbc`.
        cmdline: "lockdep dbc console-sign-in=off",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[
            "-device",
            "usb-kbd,bus=xhci.0,port=2",
            "-device",
            "usb-hub,bus=xhci.0,port=3",
            "-device",
            "usb-mouse,bus=xhci.0,port=3.1",
            "-device",
            "usb-hub,bus=xhci.0,port=3.8,id=hub2",
            "-device",
            "usb-kbd,bus=xhci.0,port=3.8.4",
        ],
        script: usb_devices,
        disks: &[],
        second: None,
    },
    Case {
        name: "usb-input",
        about: "a USB keyboard types on the screen's shell beside the PS/2 one, its held key repeats, and a USB mouse and tablet are read from /devices/mouse",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        // No program: Spark starts the services, as on a normal boot.
        cmdline: "lockdep console-sign-in=off",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        // The USB keyboard is bound to the display, so that QMP's
        // input-send-event reaches it and send-key the PS/2 keyboard. A
        // USB mouse cannot be bound; QEMU gives it the motion and buttons
        // that no pointer bound to the display takes, before the PS/2
        // mouse, which the kernel does not start. The script plugs a
        // tablet in later.
        qemu: &[
            "-vga",
            "none",
            "-device",
            "VGA,id=video0",
            "-device",
            "usb-kbd,bus=xhci.0,port=2,id=usbkbd,display=video0",
            "-device",
            "usb-mouse,bus=xhci.0,port=3",
        ],
        script: usb_input,
        disks: &[],
        second: None,
    },
    Case {
        name: "watchdog",
        about: "Spark pets QEMU's i6300esb; when it stops responding, the watchdog restarts the machine once kdb stops petting it, and the next boot says so",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "kdb -- --watchdog 12 --test-hang",
        cpus: 2,
        memory: "1G",
        reboot: true,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-device", "i6300esb"],
        script: watchdog_esb,
        disks: &[],
        second: None,
    },
    Case {
        name: "watchdog-tco",
        about: "as watchdog, under UEFI, with the TCO timer of q35's ICH9",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "-- --watchdog 12 --test-hang",
        cpus: 2,
        memory: "1G",
        reboot: true,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: watchdog_tco,
        disks: &[],
        second: None,
    },
    Case {
        name: "machine-check",
        about: "a corrected error QEMU puts in a machine-check bank is logged at the next read, and a memory controller's counted by channel in Linux's EDAC files; an uncorrected one panics, and the next boot finds it in its bank",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "mce-poll=1 panic=0 console-sign-in=off",
        cpus: 2,
        memory: "1G",
        reboot: true,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: machine_check,
        disks: &[],
        second: None,
    },
    Case {
        name: "machine-check-program",
        about: "a page QEMU says went bad ends only the program that read it, with SIGBUS, and leaves its memory and the frame allocator for good; a bad page no one read goes too",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "mce-poll=1 -- --posix /system/tests/posix/memfail",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        // Intel's, whose software error recovery QEMU emulates.
        cpu_model: Some(MICROCODE_CPU),
        qemu: &[],
        script: machine_check_program,
        disks: &[],
        second: None,
    },
    Case {
        name: "spark-oom",
        about: "a service that runs the machine out of memory is stopped, and Spark starts it again",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "lockdep -- --service-dir /system/tests/services",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: spark_oom,
        disks: &[],
        second: None,
    },
    Case {
        name: "swap",
        about: "a swap area Linux's mkswap made on a virtio disk: swapon turns it on, a program fills 1152 MiB of a 1 GiB machine and gets it all back, through a fork too, and swapoff turns it off with pages still on it; the area stays as mkswap made it",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- --posix /system/tests/posix/swaptest /devices/vda 1152",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: swap,
        disks: SWAP_DISKS,
        second: None,
    },
    Case {
        name: "spark-stop",
        about: "Spark stops a service that ignores SIGTERM, and what a service leaves behind; a service whose file says to stop it with SIGINT and wait 2 s ends on SIGINT, and one that ignores it is ended 2 s after the stop (ADR 0477)",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "lockdep -- --service-dir /system/tests/services/stop",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: spark_stop,
        disks: &[],
        second: None,
    },
    Case {
        name: "service-graph",
        about: "services wait for what they name (ADR 0470): one that requires another starts once that one listens, one whose requirement ends or is stopped by a request is stopped too, one that keeps failing its health check is restarted until Spark gives up on it and starts again once fixed, two that wait for each other never start, a setup step is done before what requires it starts, and shutting down stops a service before the one it requires; service start waits, showing Spark's lines as they come, or fails saying why, four waits run at once, and Ctrl-C leaves a start going, and service explain says why a service is in its state, following what it waits for or what stopped it to the root, and what to do (ADR 0471); a change tried with service try is undone at once when the service fails with it, or when its time is up unless it is kept, and a linked file is not tried (ADR 0472); service check says where a service file is wrong as a compiler does, with the line, the place in it and a fix, and what a file that reads would do once it is put to use: what restarts, what starts with it, and when a change applies (ADR 0471); a service that holds the disks lists them and the four devices every service has and no keyboard, a service sees its own processes and no others unless its file names /processes, and service status says what a service holds (ADR 0473)",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "lockdep -- --services --posix /system/tests/posix/graphtest",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: service_graph,
        disks: &[],
        second: None,
    },
    Case {
        name: "logging",
        about: "logd keeps the kernel log, the services' lines among them, as lines of JSON; log, journalctl and dmesg read it by service, level, time and pattern; a program cannot pass its lines off as a service's; logd started again keeps no record twice; the audit log holds Spark's and the kernel's security events and no program's; logtrim and journalctl --vacuum-time trim the log; notifyd names each notification's sender as the kernel does, refuses a flood and logs none of them",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "lockdep -- --services --posix /system/tests/posix/logtest",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: logging,
        disks: &[],
        second: None,
    },
    Case {
        name: "principals",
        about: "processes and capabilities act for names: alice, with a root stamped for her and no bypass right, cannot read bob's 0700 home, give her files away, remove bob's files from a sticky directory, run a file without an execute bit, or signal, trace or read more than the status of bob's processes, while root's bypass right reaches them all; ending carol ends her processes and denies what was stamped for her before",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "lockdep -- --posix --names /system/tests/posix/principals",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: principals,
        disks: &[],
        second: None,
    },
    Case {
        name: "views",
        about: "a view made of attached capabilities, as a session's will be: alice, whose root is one, sees its names at their real paths and nothing past them, with .., getcwd, realpath and links working across them, a /tmp of the session's own, read-only entries and directories of the view's that take nothing, no mount or attach in it, and a view of her own; and what a view refuses to take",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "lockdep -- --posix --names /system/tests/posix/views",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: views,
        disks: &[],
        second: None,
    },
    Case {
        name: "services",
        about: "service files in TOML: every shipped one reads with service check and is kept as Spark's last good copy; Spark converts a file of before Phase 13 with its comments as it starts its service; service new writes a template and service edit puts a file in place only once it reads; a file broken under a running service leaves its last good copy running; a service sees only the view its file declares, and reads there the secret service secret set kept for it; its processes signal each other from sessions of their own, and not Spark",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "lockdep -- --services --posix /system/tests/posix/servicetest",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: services,
        disks: &[],
        second: None,
    },
    Case {
        name: "accounts",
        about: "authd keeps the accounts: user add makes an administrator and an account with an empty password, with their groups, homes and Argon2id hashes in files of the right modes, which getpwnam, getgrnam, id and user list read; a right password opens an account, a wrong one or a name there is not is answered alike after a wait, and tries at once wait their turn; root changes a password with passwd; group makes a group of alice and bob, changes its members and its name, refuses a group that is not a custom one, a member that cannot be one and a line of the group file that the C library would read in two, and removes it, whose number is never given again; alice changes her password given hers, but not bob's, reads the groups and changes none, makes no account, checks no one else's password and reads no hash; root changes bob's settings, disables him, which ends what he runs, enables, renames him in the group too, removes him from it and from the accounts, whose number is never given again, and archives and keeps homes; a last day that is past ends what bob runs at once and his right password is refused with the words of ACC-114 until he has no end date, the last administrator who lasts is given none (ACC-102); the password policy, turned on, refuses a short, a common and a name-holding password in passwd and in authd (ACC-116), takes a good one, is only root's to change and, off, only warns; an account made with an end date and the mark to change its password is read by root and by the account itself, and by no other",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "lockdep -- --services --posix --names /system/tests/posix/accounttest",
        cpus: 2,
        // A password's hash takes 64 MiB, beside two copies of the boot
        // archive, which grew past what 512 MiB leaves for it.
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: accounts,
        disks: &[],
        second: None,
    },
    Case {
        name: "signin",
        about: "sign-in on the consoles: a machine with no account asks for its owner's, an administrator's, and signs her in; a second account signs in on Alt+F2 beside her; each session acts for its user on its own terminal, who lists both, neither reads the other's home, bob mounts and unmounts nothing and has a /tmp of his own that lasts from one of his sessions to the next, a user reads only their own programs' records of the log and not the kernel log or the audit log, a wrong password waits and fails, and signing out shows the sign-in again; signing in tells of the last sign-in and the wrong passwords since, and last, lastb and lastlog show bob his own sign-ins and an administrator everyone's; alice shares a folder with bob through access lists, which setfacl sets and getfacl shows; an account marked to change its password is asked for the current one and a new one twice before its shell starts, loses the mark, and the new password signs in",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        // Spark starts the services, consoled among them with sign-in, and
        // signintest as root, which makes bob once alice is made.
        cmdline: "lockdep -- --services --posix /system/tests/posix/signintest",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: signin,
        disks: &[],
        second: None,
    },
    Case {
        name: "elevate",
        about: "elevate and sudo run commands as an administrator: alice, an administrator, types her password once, at the console's own prompt that Ctrl+Alt+Delete clears and no program reads, and runs commands as root with a clean environment and the fixed path, reads the kernel log and the audit log, Ctrl+C reaches an elevated command, an elevated shell runs on a terminal of its own, a wrong password is asked again, Esc closes the prompt, -S reads the password, -k locks the pane and -n will not ask; bob, who is not one, cannot, and each use is in the audit log; Ctrl+Alt+Delete's menu shows the sign-in on a free console; disabling bob's account ends his session at once and keeps him out until it is enabled; an administrator reads everyone's sign-ins with last and lastlog",
        firmware: Firmware::Bios,
        media: Media::Usb,
        // As signin: Spark starts the services and signintest, which makes
        // bob once alice is made.
        cmdline: "lockdep -- --services --posix /system/tests/posix/signintest",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: elevate,
        disks: &[],
        second: None,
    },
    Case {
        name: "startup-trouble",
        about: "the boot menu's startup-trouble entry: the sign-in first shows its menu, which has no password to reset before the owner's account is made; once it is, the menu resets her password, which the old one no longer opens, and she is told at her next sign-in; the audit log keeps it, and the menu powers the computer off",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        // A normal boot, as from the boot menu's second entry.
        cmdline: "lockdep startup-trouble",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: startup_trouble,
        disks: &[],
        second: None,
    },
    Case {
        name: "spark-network",
        about: "Spark gives each service the network its file asks for, and none to one that asks for nothing",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- --service-dir /system/tests/services/network",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: spark_network,
        disks: &[],
        second: None,
    },
    Case {
        name: "page-fault",
        about: "a page fault panics with registers and a symbolized backtrace, on screen too",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "selftest=page-fault",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: page_fault,
        disks: &[],
        second: None,
    },
    Case {
        name: "crash-log-uefi",
        about: "the panic report survives a restart under UEFI",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "qemu-exit selftest=crash-reboot panic=0",
        cpus: 2,
        // With more than 4 GiB the log goes above 4 GiB, as on the Dell.
        memory: "5G",
        reboot: true,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: crash_reboot,
        disks: &[],
        second: None,
    },
    Case {
        name: "crash-log-bios",
        about: "the panic report survives a restart under BIOS",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit selftest=crash-reboot panic=0",
        cpus: 2,
        // With less, the log goes at 64 MiB.
        memory: "1G",
        reboot: true,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: crash_reboot,
        disks: &[],
        second: None,
    },
    Case {
        name: "kdb",
        about: "kdb stops at a breakpoint and answers every command on the serial port",
        firmware: Firmware::Bios,
        media: Media::Cdrom,
        cmdline: "qemu-exit kdb trace selftest=breakpoint",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: kdb,
        disks: &[],
        second: None,
    },
    Case {
        name: "mm-stress",
        about: "4 CPUs on 2 NUMA nodes stress the heap and the mapping window without leaks",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "qemu-exit selftest=mm-stress",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: TWO_NODES,
        script: mm_stress,
        disks: &[],
        second: None,
    },
    Case {
        name: "tlb",
        about: "TLB shootdowns and address-space switches are seen by all 4 CPUs",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit selftest=tlb",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: tlb,
        disks: &[],
        second: None,
    },
    Case {
        name: "framework-ec",
        about: "QEMU with an ACPI table of the test's that names a Framework EC: the kernel finds the device, sees no EC's memory map behind it and leaves it alone; ectool at the console, whose shell holds the platform capability, says there is no EC",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "console-sign-in=off",
        cpus: 1,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-acpitable", CROSEC_TABLE],
        script: framework_ec,
        disks: &[],
        second: None,
    },
    Case {
        name: "smbus",
        about: "the kernel drives the SMBus controller of q35's ICH9 and finds the eight memory modules' EEPROMs QEMU puts on it; SeaBIOS's SMBIOS tables are found in its area, and say the memory is DDR4, so the first module's EEPROM is read as an EE1004 at the console, with Linux's /sys/bus/i2c files, and hwinfo decodes it",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "console-sign-in=off",
        cpus: 1,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        // QEMU has no EE1004: two DDC devices take its page selects.
        qemu: &[
            "-smbios",
            DDR4_DEVICE,
            "-device",
            "i2c-ddc,address=0x36",
            "-device",
            "i2c-ddc,address=0x37",
        ],
        script: smbus,
        disks: &[],
        second: None,
    },
    Case {
        name: "smbios",
        about: "the kernel finds QEMU's SMBIOS tables through the UEFI system table, logs the machine as Linux does and shows its names in Linux's /sys/class/dmi/id, without the serial numbers, and says QEMU's kind of memory has no SPD EEPROM it reads; hwinfo shows them all at the console",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "console-sign-in=off",
        cpus: 1,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[
            "-smbios",
            "type=1,manufacturer=Dukovo,product=Test Machine,version=2.0,serial=DK-0042,sku=DK-T1,family=Testers",
            "-smbios",
            "type=2,manufacturer=Dukovo,product=Test Board,serial=DB-0042",
            "-smbios",
            "type=17,part=DK-RAM-1,speed=3200",
        ],
        script: smbios,
        disks: &[],
        second: None,
    },
    Case {
        name: "gpio",
        about: "QEMU with a test device's memory as an AMD and an Intel GPIO controller's registers, which an ACPI table of the test's names: the kernel sets both up and routes their interrupts, asks for the firmware's events on their pins, and each event the table's AML fires runs its method once",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit selftest=gpio",
        cpus: 1,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-device", "pc-testdev", "-acpitable", GPIO_TABLE],
        script: gpio,
        disks: &[],
        second: None,
    },
    Case {
        name: "i2c",
        about: "QEMU with a test device's memory as an Intel LPSS and an AMD DesignWare I2C controller's registers, which an ACPI table of the test's names with a device on each bus: the kernel takes LPSS out of reset, sets each controller up for the slowest of its devices with the firmware's counts or its clock's, and names the buses and devices in /sys/bus/i2c",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "selftest=i2c init-after-selftest console-sign-in=off",
        cpus: 1,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-device", "pc-testdev", "-acpitable", I2C_TABLE],
        script: i2c,
        disks: &[],
        second: None,
    },
    Case {
        name: "msr",
        about: "a read of an MSR the CPU lacks faults and goes on",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit selftest=msr",
        cpus: 1,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: msr,
        disks: &[],
        second: None,
    },
    Case {
        name: "caps",
        about: "no capability can be forged or widened, revokes win against 3 other CPUs, 4 CPUs at once keep the store whole, and a file released twice in one change is dropped after its locks",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=caps",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: caps,
        disks: &[],
        second: None,
    },
    Case {
        name: "stack-overflow",
        about: "a kernel stack overflow hits its guard page and panics saying so",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit selftest=stack-overflow",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: stack_overflow,
        disks: &[],
        second: None,
    },
    Case {
        name: "smep",
        about: "SMEP stops the kernel from running code in a user page",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit selftest=smep",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: smep,
        disks: &[],
        second: None,
    },
    Case {
        name: "smap",
        about: "SMAP stops the kernel from reading a user page",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit selftest=smap",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: smap,
        disks: &[],
        second: None,
    },
    Case {
        name: "microcode",
        about: "a microcode module is found, checked and matched to an emulated Intel CPU",
        firmware: Firmware::Bios,
        media: Media::Cdrom,
        cmdline: "qemu-exit",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Microcode,
        cpu_model: Some(MICROCODE_CPU),
        qemu: &[],
        script: microcode,
        disks: &[],
        second: None,
    },
    Case {
        name: "fpu",
        about: "vector registers survive thousands of switches on 4 CPUs",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=fpu",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: fpu,
        disks: &[],
        second: None,
    },
    Case {
        name: "sched-fair",
        about: "fair threads share a CPU by nice level and domain CPU weight",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=sched-fair",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: sched_fair,
        disks: &[],
        second: None,
    },
    Case {
        name: "sched-rt",
        about: "real-time threads preempt at once, on time, FIFO and round robin",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=sched-rt",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: sched_rt,
        disks: &[],
        second: None,
    },
    Case {
        name: "sched-pi",
        about: "priority inheritance ends priority inversion, also through a chain",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=sched-pi",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: sched_pi,
        disks: &[],
        second: None,
    },
    Case {
        name: "sched-balance",
        about: "threads started on one CPU spread over 4 CPUs on 2 NUMA nodes",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=sched-balance",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: TWO_NODES,
        script: sched_balance,
        disks: &[],
        second: None,
    },
    Case {
        name: "lockdep",
        about: "the lock checker catches seeded deadlocks between spin locks and mutexes",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=lockdep",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: lockdep,
        disks: &[],
        second: None,
    },
    Case {
        name: "rcu",
        about: "RCU readers on 3 CPUs never see an object retired too early, by a grace period or by a deferred call",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=rcu",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: rcu,
        disks: &[],
        second: None,
    },
    Case {
        name: "user",
        about: "a user program checks every system call; 8 kinds of fault end only theirs",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=user",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: user,
        disks: &[],
        second: None,
    },
    Case {
        name: "ipc",
        about: "user programs ping-pong over endpoints, notifications, channels and rings",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=ipc",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: ipc,
        disks: &[],
        second: None,
    },
    Case {
        name: "fuzz",
        about: "groups of user programs make random system calls; the kernel stands and leaks nothing",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=fuzz",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: fuzz,
        disks: &[],
        second: None,
    },
    Case {
        name: "spark",
        about: "the kernel starts Spark from the boot archive; Spark starts a program, reaps it",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/hello one two",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: spark,
        disks: &[],
        second: None,
    },
    Case {
        name: "storage",
        about: "Spark mounts four FAT disks; what is written reads back after a reboot and on the host, and a chown to another user is refused, as FAT keeps no owners",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage write",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: storage_write,
        disks: STORAGE_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage check",
            before: storage_host,
            script: storage_check,
        }),
    },
    Case {
        name: "storage-sata",
        about: "The storage test on four SATA disks of an AHCI controller, one of them solid state and partitioned with a GPT",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage write",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: storage_write,
        disks: SATA_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage check",
            before: storage_host,
            script: storage_check,
        }),
    },
    Case {
        name: "storage-usb",
        about: "The storage test on four USB sticks, two at SuperSpeed and two at full speed behind a hub, one partitioned with a GPT; then one is pulled out and plugged in again",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage write",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: USB_HUB,
        script: storage_write,
        disks: USB_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage check",
            before: storage_host,
            script: storage_usb_check,
        }),
    },
    Case {
        name: "storage-uas",
        about: "The storage test on four disks of three USB devices that speak USB Attached SCSI: two logical units of one at SuperSpeed, with streams, and two at high speed, without, one partitioned with a GPT; then the one with two units is pulled out",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage write",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: UAS_PORTS,
        script: storage_write,
        disks: UAS_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage check",
            before: storage_host,
            script: storage_uas_check,
        }),
    },
    Case {
        name: "volumes",
        about: "volumed leaves a stick Spark mounted at boot as it is, unmounts it when it is pulled out, and mounts it by its label when it is plugged in again; a program writes a file there and ejects it with eject, and the host reads the file back",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- --services --posix /system/tests/posix/volumetest DUKOVOUSB",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: volumes,
        disks: VOLUME_DISKS,
        second: None,
    },
    Case {
        name: "storage-nvme",
        about: "The storage test on four NVMe namespaces of two controllers, each with a queue and an interrupt for each of four CPUs, one partitioned with a GPT",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage write",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: storage_write,
        disks: NVME_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage check",
            before: storage_host,
            script: storage_check,
        }),
    },
    Case {
        name: "storage-4k",
        about: "The storage test on two virtio disks and two NVMe namespaces of 4 KiB sectors, their FAT volumes of 4 KiB sectors too, one in a GPT of 4 KiB blocks",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage write",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: storage_write,
        disks: DISKS_4K,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage check",
            before: storage_host,
            script: storage_check,
        }),
    },
    Case {
        name: "exfat-write",
        about: "The storage test on two exFAT disks Linux's mkfs.exfat made, with clusters of a sector and of 32 KiB: fsck.exfat passes after each boot, and The Sleuth Kit reads back what was written; a chown to another user is refused",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage write",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: storage_write,
        disks: EXFAT_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage check",
            before: storage_host,
            script: storage_check,
        }),
    },
    Case {
        name: "disk-raw",
        about: "Raw reads, writes and discards of a virtio, a SATA and an NVMe disk, and Linux's block requests; the host checks every byte",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage raw vda sda nvme0n1",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: disk_raw,
        disks: RAW_DISKS,
        second: None,
    },
    Case {
        name: "iommu",
        about: "Behind QEMU's Intel IOMMU each device reaches only what it is given and raises only its own interrupts: the disk-raw checks pass, edu's DMA to a page never given or taken back is stopped, edu cannot raise another function's interrupt, and the power button's goes through the I/O APIC's entry",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep selftest=iommu init-after-selftest -- /system/tests/storage raw vda sda \
                  nvme0n1",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-device", "intel-iommu,intremap=on", "-device", "edu,dma_mask=0xffffffff"],
        script: iommu,
        disks: IOMMU_DISKS,
        second: None,
    },
    Case {
        name: "iommu-amd",
        about: "Behind QEMU's AMD IOMMU each device reaches only what it is given and raises only its own interrupts: the iommu checks, but for the stopped writes and interrupts, which QEMU's AMD IOMMU does not log",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep selftest=iommu init-after-selftest -- /system/tests/storage raw vda sda \
                  nvme0n1",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-device", "amd-iommu,intremap=on", "-device", "edu,dma_mask=0xffffffff"],
        script: iommu_amd,
        disks: IOMMU_DISKS,
        second: None,
    },
    Case {
        name: "disk-raw-4k",
        about: "The raw test on a virtio disk and an NVMe namespace of 4 KiB sectors",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage raw vda nvme0n1",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: disk_raw,
        disks: RAW_DISKS_4K,
        second: None,
    },
    Case {
        name: "disk-check",
        about: "The disk check of a real machine on an NVMe disk it finds by its serial number, with the benchmarks; then Linux's side reads back on the host what it wrote",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep selftest=bench init-after-selftest -- --no-volumes --posix \
                  /system/tests/posix/disktest --yes-erase dukovo-test-0 --bench \
                  /system/tests/posix/bench",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: disk_check,
        disks: CHECK_DISKS,
        second: None,
    },
    Case {
        name: "disk-errors",
        about: "QEMU fails reads and writes of a SATA and an NVMe disk: one that fails once goes again, one that always fails ends in EIO",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage errors sda nvme0n1",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: disk_errors,
        disks: ERROR_DISKS,
        second: None,
    },
    Case {
        name: "disk-health",
        about: "on a normal boot Spark's diskhealth service logs that QEMU's SATA disk and NVMe drive pass; diskhealth at the console shows them, and the virtio disk keeping no record",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        // No program: Spark starts the services, as on a normal boot.
        cmdline: "console-sign-in=off",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: disk_health,
        disks: HEALTH_DISKS,
        second: None,
    },
    Case {
        name: "storage-tools",
        about: "lsblk, blkid and findmnt at the console name a FAT32 partition in a GPT and a Btrfs disk, their labels and kinds, and where Spark mounted them; fstrim trims the Btrfs, which btrfs check then passes, and iostat shows the disk's requests, its discards counted",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        // No program: Spark mounts the disks, as on a normal boot.
        cmdline: "console-sign-in=off",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: storage_tools,
        disks: TOOLS_DISKS,
        second: None,
    },
    Case {
        name: "btrfs",
        about: "Spark mounts two Btrfs disks Linux's mkfs.btrfs made, compressed with zstd and zlib, read-only, one as the disk is and one as Radix does not write its holes; every file, link and subvolume reads as the host wrote it, and a damaged sector fails",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage list",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: btrfs_list,
        disks: BTRFS_DISKS,
        second: None,
    },
    Case {
        name: "btrfs-write",
        about: "The storage test on two Btrfs disks Linux's mkfs.btrfs made, past their first data chunk, one compressing with zstd: Linux's btrfs check passes after each boot, and btrfs restore reads back what was written, and dump-tree the owners and modes given",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- --compress nvme0n1 /system/tests/storage write",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: storage_write,
        disks: BTRFS_WRITE_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- --compress nvme0n1 /system/tests/storage check",
            before: storage_host,
            script: storage_check,
        }),
    },
    Case {
        name: "btrfs-stress",
        about: "The long filesystem stress run: torture's four workers make random changes for two minutes, at once, on two Btrfs disks Linux's mkfs.btrfs made, one compressing with zstd, each checking what it did; Linux's btrfs check passes, and after a reboot every file, link and directory is as torture works out again, and goes, and btrfs check passes once more",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- --compress nvme0n1 --posix /system/tests/posix/torture 0x5eed 120 \
                  /volumes/nvme0n1 /volumes/vda",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: torture_run,
        disks: BTRFS_WRITE_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- --compress nvme0n1 --posix /system/tests/posix/torture --check \
                      0x5eed /volumes/nvme0n1 /volumes/vda",
            before: nothing_between,
            script: torture_check,
        }),
    },
    Case {
        name: "btrfs-power-cut",
        about: "The power is cut while files are written, synced, renamed and removed on Btrfs: Linux's btrfs check passes, every synced file is whole, and the disk mounts and is written again",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage churn",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: power_cut,
        disks: POWER_CUT_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage churned",
            before: power_cut_host,
            script: power_cut_check,
        }),
    },
    Case {
        name: "btrfs-log",
        about: "Spark mounts a Btrfs disk Linux left with changes in its log of fsyncs alone, which the mount replays: every file, link and directory lists as Linux lists them after its own replay, the disk takes a write, and Linux's btrfs check passes",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage replayed",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: btrfs_log,
        disks: LOG_DISKS,
        second: None,
    },
    Case {
        name: "btrfs-raid",
        about: "Spark mounts a Btrfs RAID1 of two disks Linux's mkfs.btrfs made once, from the first, and the storage test writes it; with the second pulled out it mounts from the first alone, warns, and reads every byte back, then turns simple quotas on, writes 128 MiB more than its chunks have room for, puts a third disk in the place of the second, adds a fourth, balances, and takes the first out, reading it all again after each: Linux's btrfs check passes after each boot, from every disk alone too, and counts every quota group again",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage write",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: raid_write,
        disks: RAID_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage check --no-host-file --quota --more 128 \
                      --replace 2 vdc --add vdd --balance --remove 1",
            before: raid_pull,
            script: raid_check,
        }),
    },
    Case {
        name: "btrfs-raid-pull",
        about: "One disk of a Btrfs RAID1 of two fails at a random write, as if pulled out, while the storage test writes it: the writes go on to the other, and the kernel warns; back after a reboot, the disk is read last until a scrub catches it up, and every byte reads back. Linux's btrfs check passes from each disk alone after the first boot, and from both after the second",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage write",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: raid_pulled,
        disks: RAID_PULL_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage check --no-host-file --scrub",
            before: raid_back,
            script: raid_caught_up,
        }),
    },
    Case {
        name: "ext4-write",
        about: "The storage test on two ext4 disks Linux's mkfs.ext4 made, with blocks of 4 KiB and 1 KiB: e2fsck passes after each boot, with the journal as Radix left it and replayed, and debugfs reads back what was written and the owners and modes given",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage write",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: storage_write,
        disks: EXT4_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage check",
            before: storage_host,
            script: storage_check,
        }),
    },
    Case {
        name: "ext4-power-cut",
        about: "The power is cut while files are written, synced, renamed and removed on ext4: e2fsck passes once the journal is replayed, every synced file is whole, and Radix replays the journal and writes the disk again",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage churn",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: power_cut,
        disks: EXT4_CUT_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage churned",
            before: power_cut_host,
            script: power_cut_check,
        }),
    },
    Case {
        name: "root",
        about: "Dukovo's root on a copy of the test image as a virtio disk: Spark mounts the subvolumes of its Btrfs, /system read-only, and what is written to the others is there after a reboot, as is a read-only snapshot of /users, and a scrub finds no errors; the system's files are root's; Linux's btrfs check passes after each boot",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- /system/tests/storage root",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: root_write,
        disks: ROOT_DISKS,
        second: Some(SecondBoot {
            cmdline: "lockdep -- /system/tests/storage rooted",
            before: power_cut_host,
            script: root_read,
        }),
    },
    Case {
        name: "posix",
        about: "C programs on mlibc, a Rust std one and the ported utilities: fork, exec, signals, pipes, terminals, files, threads",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- --posix --network --jit /system/tests/posix/run",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: posix,
        disks: &[],
        second: None,
    },
    Case {
        name: "oom",
        about: "out of memory stops an app, then a service its supervisor restarts",
        firmware: Firmware::Bios,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=oom",
        cpus: 4,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &[],
        script: oom,
        disks: &[],
        second: None,
    },
    Case {
        name: "net",
        about: "behind QEMU's Intel IOMMU, a virtio network card takes the address of the ip= and gateway= flags, and QEMU's router answers its pings",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "qemu-exit lockdep selftest=net ip=10.0.2.15/24 gateway=10.0.2.2",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-device", "intel-iommu,intremap=on", "-netdev", "user,id=n0", "-device", NET_CARD],
        script: net,
        disks: &[],
        second: None,
    },
    Case {
        name: "sockets",
        about: "a program connects and listens over TCP and UDP on the loopback interface and a virtio network card, as far as its network capabilities allow; 40 connections are made to a listening socket that takes none, and one past a backlog of 2 waits for room rather than being refused (ADR 0494)",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep ip=10.0.2.15/24 gateway=10.0.2.2 -- --network /system/tests/sockets virtio",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-netdev", ECHO_NETDEV, "-device", "virtio-net-pci,netdev=n0"],
        script: sockets,
        disks: &[],
        second: None,
    },
    Case {
        name: "interfaces",
        about: "a virtio network card with no address: a socket bound to it sends a DHCPDISCOVER from 0.0.0.0 and receives QEMU's offer, ip gives it the address and router offered and shows them, a connection goes through it, ss lists it, clients on the host get the answer of a server that closes with bytes unread, and ip takes them away again",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- --posix --network /system/tests/posix/interfaces",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-netdev", ECHO_NETDEV, "-device", "virtio-net-pci,netdev=n0"],
        script: interfaces,
        disks: &[],
        second: None,
    },
    Case {
        name: "dhcp",
        about: "netd sets a virtio network card with no address up by DHCP: QEMU's address, router and DNS server, a lease kept and gone on with when netd starts again, port 68 shared with sockets on other interfaces, an administrator's address kept, and the settings file's address in place of DHCP's and back",
        firmware: Firmware::Uefi,
        media: Media::Usb,
        cmdline: "lockdep -- --service-dir /system/tests/services/dhcp --posix --network /system/tests/posix/dhcp",
        cpus: 2,
        memory: "1G",
        reboot: false,
        image: TestImage::Plain,
        cpu_model: None,
        qemu: &["-netdev", ECHO_NETDEV, "-device", "virtio-net-pci,netdev=n0"],
        script: dhcp,
        disks: &[],
        second: None,
    },
];

/// Gives each of `args` that is [`RTC_AN_HOUR_AHEAD`], [`RTC_A_YEAR_AHEAD`]
/// or [`RTC_A_YEAR_BEHIND`] the date that long off from now.
fn start_clocks_ahead(args: &mut [String]) {
    for arg in args.iter_mut() {
        let offset = match arg.as_str() {
            RTC_AN_HOUR_AHEAD => 3600,
            RTC_A_YEAR_AHEAD => A_YEAR,
            RTC_A_YEAR_BEHIND => -A_YEAR,
            _ => continue,
        };
        *arg = rtc_ahead(offset);
    }
}

/// The host's clock now, in seconds since 1970, `ahead` seconds on (or
/// back, when negative).
fn host_time_ahead(ahead: i64) -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    now.saturating_add_signed(ahead)
}

/// The value of QEMU's `-rtc` that starts a guest's real-time clock `ahead`
/// seconds past the host's clock now (before it, when negative). The
/// guest's clock then runs on with the host's.
fn rtc_ahead(ahead: i64) -> String {
    rtc_base(host_time_ahead(ahead))
}

/// The year of the host's clock `ahead` seconds from now, which a guest
/// started with [`rtc_ahead`] of the same offset shows.
fn year_ahead(ahead: i64) -> u64 {
    crate::image::civil(host_time_ahead(ahead) / 86_400).0
}

/// `-rtc`'s `base=` and the date `time` seconds since 1970 is, in UTC,
/// which is how QEMU reads it.
fn rtc_base(time: u64) -> String {
    format!("base={}", clock_text(time).replacen(' ', "T", 1))
}

/// The date and time `time` seconds since 1970 is, in UTC, as
/// `YYYY-MM-DD hh:mm:ss`: what *timedatectl set-time* takes.
fn clock_text(time: u64) -> String {
    let (year, month, day) = crate::image::civil(time / 86_400);
    let seconds = time % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// `ob test`.
pub fn command(ctx: &Ctx, args: &mut Args) -> Result<()> {
    if args.flag("matrix") {
        return matrix::command(args);
    }
    // The options first, so that the suite is not taken from a value of one.
    let named_timeout = match args.value("--timeout")? {
        Some(value) => {
            Some(value.parse::<u64>().ok().filter(|&secs| secs > 0).ok_or_else(|| {
                Error::new(format!("--timeout takes a number of seconds, not `{value}`"))
            })?)
        }
        None => None,
    };
    let timeout = named_timeout.unwrap_or(300);
    let mut selected = Vec::new();
    while let Some(name) = args.value("--case")? {
        selected.push(name);
    }
    let affected = args.value("--affected")?;
    let list = args.flag("--list");
    let plan = args.flag("--plan");
    if list && affected.is_none() {
        args.finish()?;
        for case in all_cases() {
            println!("{:<24} {}", case.name, case.about);
        }
        return Ok(());
    }
    let shard = match args.value("--shard")? {
        Some(value) => Some(parse_shard(&value)?),
        None => None,
    };
    let image_only = args.flag("--image-only");
    let retry = args.flag("--retry");
    let profile = args.profile(&ctx.config)?;
    let replay_options = replay::Options::take(args)?;
    let fuzz_options = fuzz::Options::take(args)?;
    let which = args.positional();
    args.finish()?;
    if plan && affected.is_none() {
        crate::bail!("--plan tells CI how many machines --affected's tests need; give --affected");
    }
    if let Some(commit) = &affected {
        if which.as_deref() != Some("boot") {
            crate::bail!("--affected chooses boot tests; give `boot` with it");
        }
        if !selected.is_empty() || image_only {
            crate::bail!(
                "--affected chooses the boot tests itself; leave out --case and --image-only"
            );
        }
        let changed = affected::changed_files(ctx, commit)?;
        let mut choice = affected::choose(&changed, &|path| {
            crate::site::check::has_examples(&ctx.root.join(path))
        });
        choice.cases = without_named_only(choice.cases);
        eprintln!(
            "{} files changed since {commit}; what each adds to the boot tests (ADR 0421):",
            changed.len()
        );
        for reason in &choice.reasons {
            eprintln!("  {reason}");
        }
        if choice.sample {
            eprintln!("  so the broad sample runs (SAMPLE in tools/xtask/src/test/affected.rs)");
        }
        let unmapped = affected::unmapped();
        if !choice.cases.is_empty() && !unmapped.is_empty() {
            eprintln!(
                "  with the tests tools/xtask/src/test/covers.txt does not name: {}",
                unmapped.join(", ")
            );
        }
        eprintln!(
            "{} of {} boot tests, about {} minutes on CI by test/times.txt",
            choice.cases.len(),
            all_cases().count(),
            cases_seconds(&choice.cases).div_ceil(60)
        );
        if plan {
            if shard.is_some() || list {
                crate::bail!("--plan prints the plan alone; leave out --shard and --list");
            }
            print!("{}", affected::plan(&choice.cases));
            return Ok(());
        }
        if list {
            for case in &choice.cases {
                println!("{:<24} {}", case.name, case.about);
            }
            return Ok(());
        }
        if choice.cases.is_empty() {
            println!("No boot test reads what changed.");
            return Ok(());
        }
        let mut cases = choice.cases;
        if let Some((part, parts)) = shard {
            cases = in_shard(cases, part, parts);
            eprintln!(
                "Shard {part}/{parts}: {} boot tests, about {} minutes on CI by test/times.txt",
                cases.len(),
                cases_seconds(&cases).div_ceil(60)
            );
            if cases.is_empty() {
                println!("No boot test falls to this shard.");
                return Ok(());
            }
        }
        return boot_tests_of(ctx, profile, &cases, Duration::from_secs(timeout), retry);
    }
    if image_only && (which.as_deref() != Some("boot") || selected.is_empty()) {
        crate::bail!(
            "--image-only writes the images of boot tests; give `boot` and --case with it"
        );
    }
    if which.as_deref() == Some("replay") {
        if shard.is_some() || retry || image_only {
            crate::bail!("`replay` takes --case, --points, --part, --seed, --log and --point");
        }
        let timeout = Duration::from_secs(timeout);
        return replay::command(ctx, profile, &selected, &replay_options, timeout);
    }
    if which.as_deref() == Some("fuzz") {
        if shard.is_some() || retry || image_only || !selected.is_empty() {
            crate::bail!("`fuzz` takes --target and --seconds");
        }
        return fuzz::command(ctx, &fuzz_options);
    }
    replay_options.none_given()?;
    fuzz_options.none_given()?;
    let (unit, boot) = match which.as_deref() {
        None if selected.is_empty() => (true, true),
        None | Some("boot") => (false, true),
        Some("unit") if selected.is_empty() && shard.is_none() => (true, false),
        Some("kani") if selected.is_empty() => return kani(ctx),
        Some("tla") if selected.is_empty() => return tla::check(ctx),
        Some("tuf") if selected.is_empty() => return crate::tuf::check(ctx),
        Some("corpus") => return corpus::test(ctx, &selected),
        Some("riscv") if selected.is_empty() => return crate::riscv::test(ctx),
        Some("lab-writer") if selected.is_empty() => return crate::lab_net::check(ctx),
        Some("go-suite") if selected.is_empty() && shard.is_none() && !retry && !image_only => {
            return go_suite::command(ctx, profile, named_timeout.map(Duration::from_secs));
        }
        Some("linux-suite") if selected.is_empty() && shard.is_none() && !retry && !image_only => {
            return linux_suite::command(ctx, profile, named_timeout.map(Duration::from_secs));
        }
        Some(
            suite @ ("unit" | "kani" | "tla" | "tuf" | "riscv" | "lab-writer" | "go-suite"
            | "linux-suite"),
        ) => {
            crate::bail!("--case and --shard select boot tests; they cannot be used with `{suite}`")
        }
        Some(other) => crate::bail!(
            "unknown test suite `{other}`; use `unit`, `boot`, `replay`, `matrix`, `fuzz`, `kani`, \
             `tla`, `tuf`, `corpus`, `riscv`, `lab-writer`, `go-suite` or `linux-suite`"
        ),
    };
    if shard.is_some() && which.as_deref() != Some("boot") {
        crate::bail!("--shard splits the boot tests; give `boot` with it");
    }
    if retry && which.as_deref() != Some("boot") {
        crate::bail!("--retry runs a failed boot test again; give `boot` with it");
    }
    let mut cases: Vec<&Case> = if selected.is_empty() {
        without_named_only(all_cases().collect())
    } else {
        let mut cases = Vec::new();
        for name in &selected {
            match all_cases().find(|case| case.name == name) {
                Some(case) => cases.push(case),
                None => {
                    let names: Vec<_> = all_cases().map(|case| case.name).collect();
                    crate::bail!("no boot test `{name}`; the tests are {}", names.join(", "));
                }
            }
        }
        cases
    };
    if let Some((part, parts)) = shard {
        cases = in_shard(cases, part, parts);
        eprintln!(
            "Shard {part}/{parts}: {} boot tests, about {} minutes on CI by test/times.txt",
            cases.len(),
            cases_seconds(&cases).div_ceil(60)
        );
    }

    if unit {
        unit_tests(ctx)?;
    }
    if boot {
        let built = build_for(ctx, profile, &cases)?;
        if image_only {
            return case_images(ctx, &built, &cases);
        }
        boot_tests(ctx, &built, &cases, Duration::from_secs(timeout), retry)?;
    }
    Ok(())
}

/// Builds the kernel and the programs for `cases`, packs the catalog's
/// bundles if one of them installs them, and makes the SDK's test machine
/// if one starts it.
fn build_for(ctx: &Ctx, profile: crate::config::Profile, cases: &[&Case]) -> Result<Built> {
    // Before anything is signed or built: the fixtures of the cases that
    // update from an old release trust keys that these builds must use.
    upgrade::adopt_keys(ctx, cases)?;
    let built =
        Built { kernel: kernel::build(ctx, profile)?, programs: userspace::build(ctx, profile)? };
    let archive = &built.programs.bootfs;
    let bytes = std::fs::metadata(archive).context(|| format!("reading {}", archive.display()))?;
    check_memory_beside_archive(bytes.len())?;
    pack_for(ctx, cases)?;
    if cases.iter().any(|case| needs_test_machine(case)) {
        cases::sdk_machine::make(ctx, profile)?;
    }
    Ok(built)
}

/// The least memory a boot test's machine keeps beside the boot archive, in
/// MiB: what the services of a normal start use, with the 64 MiB authd
/// hashes a password in, and room for the test itself.
const MIB_BESIDE_ARCHIVE: u64 = 256;

/// Whether a machine with this image starts the whole system from the boot
/// archive, which GRUB loads into its memory, where an installed system
/// loads the small startup archive.
fn holds_archive_in_memory(image: TestImage) -> bool {
    match image {
        TestImage::Plain | TestImage::Microcode | TestImage::Live | TestImage::LiveMenu => true,
        TestImage::Installed | TestImage::Cloud | TestImage::Fixture => false,
    }
}

/// The boot tests whose machines keep less than [`MIB_BESIDE_ARCHIVE`]
/// beside a boot archive of `bytes`, each with its memory.
fn short_of_memory(bytes: u64) -> Vec<String> {
    let needed = bytes.div_ceil(1 << 20) + MIB_BESIDE_ARCHIVE;
    all_cases()
        .filter(|case| holds_archive_in_memory(case.image) && memory_mib(case.memory) < needed)
        .map(|case| format!("{} ({})", case.name, case.memory))
        .collect()
}

/// A machine's memory in QEMU's notation (`512M`, `2G`), in MiB.
fn memory_mib(memory: &str) -> u64 {
    let (digits, mib) = match memory.strip_suffix('G') {
        Some(gib) => (gib, 1024),
        None => (memory.trim_end_matches('M'), 1),
    };
    digits.parse::<u64>().expect("a boot test's memory is a number and M or G") * mib
}

/// Refuses a boot archive of `bytes` that has outgrown the memory of any
/// boot test's machine, chosen for this run or not: the services such a
/// machine then stops for want of memory make its test fail in words that
/// name neither, and a pull request that only adds a program to the image
/// may not run that test.
fn check_memory_beside_archive(bytes: u64) -> Result<()> {
    let short = short_of_memory(bytes);
    if short.is_empty() {
        return Ok(());
    }
    Err(Error::new(format!(
        "the boot archive takes {} MiB, which leaves less than {MIB_BESIDE_ARCHIVE} MiB of \
         memory to the machines of {}",
        bytes.div_ceil(1 << 20),
        short.join(", ")
    ))
    .hint("give these boot tests more `memory`, or take what they do not need out of the image"))
}

/// Packs the catalog's bundles if one of `cases` installs them, and only
/// then: packing builds a bundle's port again when what it packs from is
/// gone, as it is after a restored cache. The ports of Python applications
/// are left out: they are built on the wheels, which no test builds, so a
/// test that installs one takes the bundle `./ob ports` packed after `./ob
/// wheels`, as CI's wheels job does for the boot tests (ADR 0936).
fn pack_for(ctx: &Ctx, cases: &[&Case]) -> Result<()> {
    if cases.iter().any(|case| needs_packing(case)) {
        let compilers = cases.iter().any(|case| needs_compilers(case));
        let set = crate::ports::PortSet { compilers, ..crate::ports::PortSet::BASE };
        crate::ports::build_and_pack(ctx, &[], set)?;
    }
    Ok(())
}

/// Readies the machines of `ob bench` that boot as the boot tests do,
/// [`linux_bench`]'s and [`container_bench`]'s, on the kernel and programs
/// that `ob bench` built: the bundles they install are packed once here,
/// for every run that boots them, as packing takes minutes (ADR 0926).
pub(crate) fn ready_bench_machines(ctx: &Ctx) -> Result<()> {
    pack_for(ctx, &[&linux_bench::LINUX_BENCH, &container_bench::CONTAINER_BENCH])
}

/// Builds for `cases` and runs them.
fn boot_tests_of(
    ctx: &Ctx,
    profile: crate::config::Profile,
    cases: &[&Case],
    timeout: Duration,
    retry: bool,
) -> Result<()> {
    let built = build_for(ctx, profile, cases)?;
    boot_tests(ctx, &built, cases, timeout, retry)
}

fn unit_tests(ctx: &Ctx) -> Result<()> {
    if doctor::on_dukovo() {
        return on_dukovo::unit_tests(ctx);
    }
    // Found here, not when windowd's tests fail to link after the
    // minutes the suites before them take.
    let absent = doctor::window_test_libraries_absent();
    if !absent.is_empty() {
        let lacks = format!("windowd's unit tests need {}", absent.join(", "));
        return Err(
            Error::new(lacks).hint(format!("install {}", doctor::window_test_libraries_install()))
        );
    }

    step("Running the script tests of the web console's pages");
    userspace::test_admin_scripts(ctx)?;

    step("Running the tests of the YubiKey helper's PIN window");
    let mut cmd = std::process::Command::new("python3");
    cmd.arg("-I").arg(ctx.root.join("tools/yubikey-piv-test.py"));
    process::run(ctx, &mut cmd)?;

    step("Running unit tests for the build tool");
    let mut cmd = process::cargo(ctx);
    cmd.args(["test", "--workspace"]);
    process::run(ctx, &mut cmd)?;

    step("Running unit tests for the kernel libraries on the host");
    let mut cmd = kernel::cargo(ctx, "test")?;
    for library in KERNEL_LIBRARIES {
        cmd.args(["-p", library]);
    }
    if let Some(progs) = btrfs::for_tests(ctx)? {
        cmd.env("RADIX_BTRFS_PROGS", progs);
    }
    process::run(ctx, &mut cmd)?;

    step("Running unit tests for the boot libraries on the host");
    for mut cmd in boot::host_tests(ctx) {
        process::run(ctx, &mut cmd)?;
    }

    step("Running unit tests for the programs on Rust's standard library on the host");
    for mut cmd in userspace::host_cargo(ctx, "test")? {
        process::run(ctx, &mut cmd)?;
    }
    for (package, feature) in userspace::TEST_FEATURES {
        step(&format!("Running {package}'s unit tests with the features {feature}"));
        let mut cmd = userspace::host_cargo_of(ctx, "test", &[package])?;
        cmd.args(["--features", feature]);
        process::run(ctx, &mut cmd)?;
    }
    Ok(())
}

/// The kernel libraries with Kani proof harnesses (ADR 0019).
pub const PROVED_LIBRARIES: &[&str] = &[
    "radix-mm",
    "radix-cap",
    "radix-sched",
    "radix-ipc",
    "radix-block",
    "radix-vdso",
    "radix-vfs",
    "radix-fat",
    "radix-exfat",
    "radix-ext4",
    "radix-ntfs",
    "radix-ahci",
    "radix-nvme",
    "radix-net",
    "radix-bpf",
    "radix-checkpoint",
    "radix-display",
];

/// The programs on Rust's standard library with Kani proof harnesses,
/// checked as a host build of their workspace.
pub const PROVED_PROGRAMS: &[&str] = &["slots"];

/// `ob test kani`: checks the Kani proof harnesses. They take minutes each,
/// so plain `ob test` leaves them to this suite (and to their CI job).
fn kani(ctx: &Ctx) -> Result<()> {
    let installed = doctor::kani_version();
    match installed.as_deref() {
        Some(version) if version == doctor::KANI_VERSION => {}
        Some(version) => {
            return Err(Error::new(format!(
                "Kani {version} is installed, but the proofs are checked with {}",
                doctor::KANI_VERSION
            ))
            .hint(doctor::kani_install()));
        }
        None => return Err(Error::new("Kani is not installed").hint(doctor::kani_install())),
    }
    for library in PROVED_LIBRARIES {
        step(&format!("Checking the Kani proofs of {library}"));
        let mut cmd = kernel::cargo(ctx, "kani")?;
        // Kani runs its own compiler, not rustc, which ob's rustc wrapper
        // does not take.
        crate::rustc_wrapper::unconfigure(&mut cmd);
        // Kani builds with its own toolchain, so it gets a directory of its
        // own instead of sharing the kernel's.
        cmd.arg("--target-dir").arg(ctx.target.join("kani"));
        cmd.args(["-p", library, "--output-format", "terse"]);
        process::run(ctx, &mut cmd)?;
    }
    for program in PROVED_PROGRAMS {
        step(&format!("Checking the Kani proofs of {program}"));
        crate::patched::ensure(ctx, &crate::patched::PROGRAMS)?;
        let mut cmd = process::cargo(ctx);
        crate::rustc_wrapper::unconfigure(&mut cmd);
        // `cargo kani` takes no `--config`, so the lock of the host builds
        // of the programs (userspace::host_cargo_of) goes in the
        // environment, and the build gets a directory apart from the
        // kernel libraries' and from the programs' tests'.
        cmd.args(["kani", "--manifest-path", userspace::STD_MANIFEST])
            .env("CARGO_RESOLVER_LOCKFILE_PATH", ctx.root.join(userspace::HOST_LOCK))
            .arg("--target-dir")
            .arg(ctx.target.join("kani-programs"))
            .args(["-p", program, "--output-format", "terse"]);
        process::run(ctx, &mut cmd)?;
    }
    Ok(())
}

/// Made-up microcode: an update for the emulated CPU and one for another.
pub fn test_microcode() -> Vec<u8> {
    let mut file = vec![0u8; 4096];
    let mut len = 0;
    for (revision, signature, platforms) in
        [(MICROCODE_REVISION, MICROCODE_SIGNATURE, 0xff), (0x10, 0x806ea, 0xc0)]
    {
        len += radix_microcode::build::update(
            revision,
            signature,
            platforms,
            16,
            &[],
            &mut file[len..],
        );
    }
    file.truncate(len);
    file
}

/// The kernel and user programs a test image holds.
pub struct Built {
    pub kernel: PathBuf,
    pub programs: userspace::Programs,
}

/// Builds a test image whose kernel command line is a placeholder slot:
/// a disk image, or an ISO for the cases that boot from a CD (`iso`).
pub fn build_test_image(
    ctx: &Ctx,
    built: &Built,
    dir: &Path,
    kind: TestImage,
    iso: bool,
) -> Result<Vec<u8>> {
    let name = match kind {
        TestImage::Plain => "dukovo-test",
        TestImage::Microcode => "dukovo-test-microcode",
        TestImage::Live => "dukovo-test-live",
        TestImage::LiveMenu => "dukovo-test-live-menu",
        TestImage::Installed | TestImage::Cloud => {
            return Err(Error::new("an installed system's test image needs its root's UUID"));
        }
        TestImage::Fixture => {
            return Err(Error::new("a fixture's disk is made by `ob fixture release`"));
        }
    };
    let output = dir.join(format!("{name}.{}", if iso { "iso" } else { "img" }));
    // The live DVD carries the signed release, as the stick's DUKOVO_LIVE
    // does (ADR 0433).
    let staging = dir.join(format!("{name}-release"));
    let release = match (kind, iso) {
        (TestImage::Live | TestImage::LiveMenu, true) => {
            let comes_with = test_comes_with(ctx, dir)?;
            let of = (built.kernel.as_path(), &built.programs);
            Some(image::stage_release(ctx, of, Some(&comes_with), None, &staging)?)
        }
        _ => None,
    };
    let release = release.as_deref();
    let built_image = image::build(
        ctx,
        &ImageSpec {
            kind: name,
            version: VERSION,
            kernel: &built.kernel,
            timeout: if kind == TestImage::LiveMenu { STICK_MENU_SECONDS } else { 0 },
            cmdline: &cmdline_slot(),
            microcode: (kind == TestImage::Microcode).then(test_microcode),
            programs: Some(&built.programs),
            disk_check: None,
            root: None,
            live: None,
            release,
            rescue: None,
            menu: if kind.is_stick() { Menu::Live } else { Menu::Tests },
            staging: dir.join(format!("{name}-root")),
            output: output.clone(),
            iso,
        },
    );
    let _ = std::fs::remove_dir_all(&staging);
    built_image?;
    std::fs::read(&output).map_err(|err| Error::new(format!("reading {}: {err}", output.display())))
}

/// Builds the test image of an installed system's disk, whose command line
/// is a placeholder slot, without its root: its GPT, GRUB, and an EFI
/// system partition whose menu loads the kernel and the startup archive
/// from the slot of the root with the UUID `uuid`. Each case's copy gets
/// the root after its partitions ([`image::append_root`]).
fn build_installed_test_image(
    ctx: &Ctx,
    built: &Built,
    dir: &Path,
    uuid: [u8; 16],
) -> Result<Vec<u8>> {
    let output = dir.join("dukovo-test-installed.img");
    image::build(
        ctx,
        &ImageSpec {
            kind: "dukovo-test-installed",
            version: VERSION,
            kernel: &built.kernel,
            timeout: 0,
            cmdline: &cmdline_slot(),
            microcode: None,
            programs: Some(&built.programs),
            disk_check: None,
            root: None,
            live: None,
            release: None,
            rescue: None,
            menu: Menu::Installed(uuid),
            staging: dir.join("dukovo-test-installed-root"),
            output: output.clone(),
            iso: false,
        },
    )?;
    std::fs::read(&output).map_err(|err| Error::new(format!("reading {}: {err}", output.display())))
}

/// Writes `bytes` to a new file at `path`, leaving each MiB of zeros a
/// hole: an installed system's image is mostly its empty EFI system
/// partition, which each case would otherwise write out whole.
fn write_with_holes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    let file = std::fs::File::create(path)?;
    file.set_len(bytes.len() as u64)?;
    for (n, piece) in bytes.chunks(1 << 20).enumerate() {
        if piece.iter().any(|byte| *byte != 0) {
            file.write_all_at(piece, (n as u64) << 20)?;
        }
    }
    Ok(())
}

/// The placeholder for the kernel command line in the test images.
fn cmdline_slot() -> String {
    format!("{:-<CMDLINE_SLOT$}", "ob-test-cmdline")
}

/// How many places of a test image hold the command line: an installed
/// system's GRUB configuration once, for every entry of its slot's menu
/// (`dukovo_cmdline`, ADR 0451), or the live menu's Try Dukovo, Install
/// Dukovo Desktop, Install Dukovo Server (ADR 1063), Install Dukovo with
/// speech, Install Dukovo (serial console) and Repair startup (ADR 0503)
/// (dukovo-boot(7)); and under UEFI the boot manager's `start.env` (an
/// installed system's, a stick's) or the test image's `.flags`.
const CMDLINE_ENTRIES: usize = 7;

/// A copy of a test image with `cmdline` in its command-line slots, one
/// in each menu entry that holds it.
pub fn with_cmdline(image: &[u8], cmdline: &str) -> Result<Vec<u8>, String> {
    let slot = cmdline_slot();
    let found: Vec<usize> = image
        .windows(slot.len())
        .enumerate()
        .filter(|(_, window)| *window == slot.as_bytes())
        .map(|(at, _)| at)
        .collect();
    if found.is_empty() || found.len() > CMDLINE_ENTRIES {
        return Err(format!(
            "the test image holds the command-line slot {} times, not one to {CMDLINE_ENTRIES}",
            found.len()
        ));
    }
    if cmdline.len() > CMDLINE_SLOT {
        return Err(format!("the command line is longer than {CMDLINE_SLOT} bytes"));
    }
    // Padded with spaces by bytes: a character may take more than one.
    let mut copy = image.to_vec();
    for at in found {
        let field = &mut copy[at..at + CMDLINE_SLOT];
        field.fill(b' ');
        field[..cmdline.len()].copy_from_slice(cmdline.as_bytes());
    }
    Ok(copy)
}

/// What a terminal sends as one key each, in `text`: an escape sequence
/// whole (ESC, then `[` and its parameters up to the final letter, `O` and
/// one letter, or the one character Alt was held with), a character's
/// UTF-8 bytes together, and every other byte alone.
fn keys_of(text: &[u8]) -> Vec<&[u8]> {
    let mut keys = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let length = match text[at..] {
            // A control sequence: its final byte is from `@` to `~`.
            [0x1b, b'[', ref rest @ ..] => {
                2 + rest
                    .iter()
                    .position(|b| (0x40..=0x7e).contains(b))
                    .map_or(rest.len(), |i| i + 1)
            }
            [0x1b, b'O', _, ..] => 3,
            [0x1b, next, ..] if next != 0x1b => 1 + utf8_length(next),
            [first, ..] => utf8_length(first),
            [] => unreachable!("the loop stops at the end"),
        };
        let end = (at + length).min(text.len());
        keys.push(&text[at..end]);
        at = end;
    }
    keys
}

/// How many bytes the UTF-8 character that starts with `first` has.
fn utf8_length(first: u8) -> usize {
    match first {
        0xf0.. => 4,
        0xe0.. => 3,
        0xc0.. => 2,
        _ => 1,
    }
}

/// Where *Boot from first disk* is in the install stick's menu, counted
/// from 0: after *Try Dukovo*, *Install Dukovo Desktop* and *Install
/// Dukovo Server* (ADR 1063), *Install Dukovo with speech*, *Install
/// Dukovo (serial console)*, *Repair startup* (ADR 0503) and *Test the
/// memory* (ADR 0488) (dukovo-boot(7)). The image's tests
/// hold the menu to it.
pub(crate) const FIRST_DISK_ENTRY: usize = 7;

/// A copy of a test image whose menus let *Boot from first disk*, entry
/// [`FIRST_DISK_ENTRY`], start. GRUB's, for a BIOS, starts it when nobody
/// chooses: its `set default=try` becomes `set default=7`, padded with
/// spaces to its length. The boot manager's, for UEFI, has no such
/// default, so its start settings wait 30 seconds where they started Try
/// at once, and the case chooses the entry by keys
/// ([`cases::install_manual`]): `start_timeout=0` becomes
/// `start_timeout=30`, taking one byte of the block's padding. Nothing
/// else in the image moves.
fn booting_first_disk(mut image: Vec<u8>) -> Result<Vec<u8>, String> {
    const TRY: &[u8] = b"\nset default=try\n";
    const FIRST_DISK: &[u8] = b"\nset default=7  \n";
    const _: () = assert!(FIRST_DISK[13] == b'0' + FIRST_DISK_ENTRY as u8);
    const AT_ONCE: &[u8] = b"\nstart_timeout=0\nstart_default=try\n#";
    const WAITS: &[u8] = b"\nstart_timeout=30\nstart_default=try\n";
    const _: () = assert!(AT_ONCE.len() == WAITS.len());
    if replace_all(&mut image, TRY, FIRST_DISK) == 0 {
        return Err("the test image's menu has no `set default=try`".into());
    }
    if replace_all(&mut image, AT_ONCE, WAITS) == 0 {
        return Err("the test image's start settings do not start Try at once".into());
    }
    Ok(image)
}

/// Writes `to` over each `from` in `bytes`, of the same length, and says
/// how many there were.
fn replace_all(bytes: &mut [u8], from: &[u8], to: &[u8]) -> usize {
    let found: Vec<usize> = bytes
        .windows(from.len())
        .enumerate()
        .filter(|(_, window)| *window == from)
        .map(|(at, _)| at)
        .collect();
    for &at in &found {
        bytes[at..at + from.len()].copy_from_slice(to);
    }
    found.len()
}

/// Each test image `cases` boot, of the kind and for the media they ask,
/// built in `dir`: whether it is an ISO, and its bytes.
type TestImages = Vec<((TestImage, bool), Vec<u8>)>;

fn test_images(
    ctx: &Ctx,
    built: &Built,
    dir: &Path,
    cases: &[&Case],
    roots: &TestRoots,
) -> Result<TestImages> {
    let mut images: TestImages = Vec::new();
    for case in cases {
        let key = (case.image, case.media.is_iso());
        if images.iter().any(|(made, _)| *made == key) {
            continue;
        }
        let bytes = match (key.0, roots.of(case)) {
            // The disk is a copy of the fixture's own, made at the boot.
            (TestImage::Fixture, _) => Vec::new(),
            (TestImage::Installed | TestImage::Cloud, Some(root)) => {
                build_installed_test_image(ctx, built, dir, root.uuid)?
            }
            (TestImage::Installed | TestImage::Cloud, None) => {
                crate::bail!("{}: an installed system's disk needs the Dukovo root", case.name)
            }
            _ => build_test_image(ctx, built, dir, key.0, key.1)?,
        };
        images.push((key, bytes));
    }
    Ok(images)
}

/// The Dukovo root's filesystem the boot tests put after a disk's
/// partitions, in a file, and its Btrfs UUID.
pub struct TestRoot {
    path: PathBuf,
    uuid: [u8; 16],
}

/// The Dukovo roots of the cases: an installed system's, and a cloud
/// machine's, each if a case needs it.
#[derive(Default)]
pub struct TestRoots {
    installed: Option<TestRoot>,
    cloud: Option<TestRoot>,
}

impl TestRoots {
    /// The root `case` boots, or has a disk of.
    fn of(&self, case: &Case) -> Option<&TestRoot> {
        match case.image {
            TestImage::Cloud => self.cloud.as_ref(),
            _ => self.installed.as_ref(),
        }
    }

    /// Removes the roots' files.
    fn remove(&self) {
        for root in [&self.installed, &self.cloud].into_iter().flatten() {
            let _ = std::fs::remove_file(&root.path);
        }
    }
}

/// Makes the Dukovo roots in `dir` that `cases` need: an installed
/// system's if a case boots one or has a disk of it, and a cloud
/// machine's, with cloud-setup and sshd turned on, if a case boots one.
fn test_roots(ctx: &Ctx, built: &Built, dir: &Path, cases: &[&Case]) -> Result<TestRoots> {
    let make = |name: &str, cloud: bool| -> Result<TestRoot> {
        let path = dir.join(format!("{name}.btrfs"));
        let staging = dir.join(format!("{name}-staging"));
        let extras = image::Extras { cloud, ..image::Extras::default() };
        let uuid = image::make_root(ctx, &built.kernel, &built.programs, &staging, &path, extras)?;
        Ok(TestRoot { path, uuid })
    };
    let installed = cases.iter().any(|case| {
        case.image == TestImage::Installed
            || case.disks.iter().any(|disk| matches!(disk.fat, ROOT | ROOT_ROOM))
    });
    let cloud = cases.iter().any(|case| case.image == TestImage::Cloud);
    Ok(TestRoots {
        installed: if installed { Some(make("root", false)?) } else { None },
        cloud: if cloud { Some(make("cloud-root", true)?) } else { None },
    })
}

/// The bundles that the system on the tests' install medium comes with: one
/// for every computer, which asks for a permission that the list gives, and
/// one for the desktop, which no server gets (ADR 1407).
const COMING_BUNDLES: [TestBundle; 2] = [
    TestBundle {
        id: "org.example.arrives",
        version: "1.0.0",
        script: "#!/bin/sh\nls -d \"/users/$USER/downloads\" && echo \"arr\"\"ived\"\n",
        permissions: "{ \"files.folder\": { \"need\": \"required\", \"why\": \"Shows the folder\", \
                      \"folders\": { \"downloads\": \"read-write\" } } }",
        ..TestBundle::EMPTY
    },
    TestBundle {
        id: "org.example.desk",
        version: "1.0.0",
        script: "#!/bin/sh\n",
        ..TestBundle::EMPTY
    },
];

/// Packs [`COMING_BUNDLES`] with their list into a folder of `dir`.
fn test_comes_with(ctx: &Ctx, dir: &Path) -> Result<Folder> {
    let [arrives, desk] = &COMING_BUNDLES;
    let files = [bundles::pack_test(ctx, arrives)?, bundles::pack_test(ctx, desk)?];
    let everyone = "catalog = \"dukovo\"\nwith = \"every\"\n\
        allows = { \"files.folder\" = [\"downloads=read-write\"] }";
    Folder::make(
        &dir.join("comes-with"),
        &bundles::build_key(ctx)?,
        &[
            (arrives.id, &files[0], everyone),
            (desk.id, &files[1], "catalog = \"dukovo\"\nwith = \"desktop\""),
        ],
    )
}

/// Makes the install stick's DUKOVO_LIVE filesystem in `dir`, holding the
/// signed release of the test build, if a case of `cases` boots the stick
/// from a disk.
fn test_live(ctx: &Ctx, built: &Built, dir: &Path, cases: &[&Case]) -> Result<Option<PathBuf>> {
    if !cases.iter().any(|case| case.image.is_stick() && !case.media.is_iso()) {
        return Ok(None);
    }
    let path = dir.join("live.btrfs");
    let comes_with = test_comes_with(ctx, dir)?;
    let of = (built.kernel.as_path(), &built.programs);
    image::make_live(ctx, of, Some(&comes_with), None, &dir.join("live-staging"), &path)?;
    Ok(Some(path))
}

/// Where [`test_updates`] puts the test updates' repositories, in the
/// boot tests' folder `dir`.
fn updates_dir(dir: &Path) -> PathBuf {
    dir.join("updates")
}

/// Makes the repositories of [`TEST_UPDATES`] in [`updates_dir`], if a
/// case of `cases` has an [`UPDATE_RELEASES`] disk: the installed slot
/// as [`image::stage_system`] stages it, changed as each says, signed with
/// this machine's release keys under its version, updating from this
/// build's, and with only the files the installed slot lacks kept in its
/// store, as a stage writes only those.
fn test_updates(ctx: &Ctx, built: &Built, dir: &Path, cases: &[&Case]) -> Result<()> {
    if !cases.iter().any(|case| case.disks.iter().any(|disk| disk.fat == UPDATE_RELEASES)) {
        return Ok(());
    }
    make_test_updates(ctx, built, dir)
}

/// The lab's test updates (`lab/tests/updates`): [`TEST_UPDATES`] made as
/// for the boot tests, from the kernel and programs the lab image's
/// system slot is staged from, in `out/lab/updates`, whose path it gives,
/// with the test update server, [`TEST_SERVER`], in its `update-server`.
/// `ob lab` hands the path to the lab's host steps.
///
/// The programs are the lab build's, with the console's lab routes, as
/// `ob image --lab` builds them: an update holds only the files that
/// differ from the slot it is staged from, so one made from the other
/// build's `systools` names a file the lab machine does not have.
pub fn lab_updates(ctx: &Ctx, profile: crate::config::Profile) -> Result<PathBuf> {
    step("Building the test updates, for the lab's update tests");
    let built = Built {
        kernel: kernel::build(ctx, profile)?,
        programs: userspace::build_for(ctx, profile, userspace::For::Lab)?,
    };
    let dir = ctx.out.join("lab");
    process::create_dir(&dir)?;
    make_test_updates(ctx, &built, &dir)?;
    make_update_server(ctx, &built, &updates_dir(&dir))?;
    Ok(updates_dir(&dir))
}

/// Makes the repositories of [`TEST_UPDATES`], and [`CURRENT_RELEASE`], in
/// [`updates_dir`] of `dir`, with the slot staged from `built` as the one
/// installed.
fn make_test_updates(ctx: &Ctx, built: &Built, dir: &Path) -> Result<()> {
    let out = updates_dir(dir);
    if out.exists() {
        std::fs::remove_dir_all(&out).context(|| format!("removing {}", out.display()))?;
    }
    let staging = dir.join("updates-staging");
    if staging.exists() {
        std::fs::remove_dir_all(&staging).context(|| format!("removing {}", staging.display()))?;
    }
    let base = staging.join("installed");
    image::stage_system(ctx, &built.kernel, &built.programs, None, &base)?;
    let installed = file_hashes(ctx, &base)?;
    for update in &TEST_UPDATES {
        let tree = staging.join(update.name);
        process::run(ctx, std::process::Command::new("cp").arg("-a").arg(&base).arg(&tree))?;
        let version = test_update_version(update.name);
        let about = slots::about::About { version: version.clone(), flags: update.flags.into() };
        let path = tree.join(image::SLOT_STARTUP).join(image::SLOT_ABOUT);
        std::fs::write(&path, about.encode()).context(|| format!("writing {}", path.display()))?;
        if let Some(command) = update.broken {
            let path = tree.join(command);
            std::fs::remove_file(&path).context(|| format!("removing {}", path.display()))?;
            std::os::unix::fs::symlink("/system/commands/missing", &path)
                .context(|| format!("linking {}", path.display()))?;
        }
        // The slot's startup image carries the version and flags the
        // boot manager shows and starts it with, and Rescue's names the
        // archive of the changed tree.
        let stub = if update.revoked_stub { 0 } else { crate::boot::STUB_SBAT_GENERATION };
        image::restage_startup_of_stub(ctx, &tree, &version, update.flags, stub)?;
        let repository = out.join(update.name);
        crate::release::make_as(ctx, &tree, &repository, &version, VERSION)?;
        keep_new_files(&repository, &installed)?;
    }
    let current = out.join(CURRENT_RELEASE);
    crate::release::make(ctx, &base, &current)?;
    keep_new_files(&current, &installed)?;
    make_test_firmware(ctx, &staging.join("firmware"), &out.join(TEST_FIRMWARE_REPO))?;
    std::fs::remove_dir_all(&staging).context(|| format!("removing {}", staging.display()))
}

/// Removes from the store of `repository` the files whose names `installed`
/// holds, which the installed slot has already.
fn keep_new_files(repository: &Path, installed: &std::collections::HashSet<String>) -> Result<()> {
    let store = repository.join("files");
    for entry in std::fs::read_dir(&store).context(|| format!("reading {}", store.display()))? {
        let entry = entry.context(|| format!("reading {}", store.display()))?;
        if installed.contains(&entry.file_name().to_string_lossy().into_owned()) {
            std::fs::remove_file(entry.path())
                .context(|| format!("removing {}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// Makes the repository of [`TEST_FIRMWARE`] at `out`, signed with this
/// machine's release keys, from microcode files written in `staging`.
fn make_test_firmware(ctx: &Ctx, staging: &Path, out: &Path) -> Result<()> {
    let keys = crate::release::keys(ctx)?;
    for (name, version) in TEST_FIRMWARE {
        let dir = staging.join(name);
        process::create_dir(&dir)?;
        let microcode = dir.join("intel-ucode.bin");
        let bytes = if name == "broken" { broken_microcode() } else { test_microcode() };
        std::fs::write(&microcode, bytes).context(|| format!("writing {}", microcode.display()))?;
        step(&format!("Signing firmware set {version} into {}", ctx.display(out)));
        let (out, keys, microcode) = (out.as_os_str(), keys.as_os_str(), microcode.as_os_str());
        crate::release::system_release(
            ctx,
            &[
                "firmware".as_ref(),
                "--repo".as_ref(),
                out,
                "--keys".as_ref(),
                keys,
                "--version".as_ref(),
                version.as_ref(),
                "--microcode".as_ref(),
                microcode,
                "--license".as_ref(),
                "LicenseRef-Test".as_ref(),
            ],
        )?;
    }
    Ok(())
}

/// The boot tests' update server (ADRs 0466 and 0467), as
/// [`make_update_server`] lays it out in the boot tests' folder:
/// `server/`, a stand-in for the update server's `/`, where its own
/// scripts published and signed what it serves; `system/`, a link to the
/// repository it serves; `keys/`, the release keys; `stale-timestamp.json`,
/// a timestamp it signed before its newest, to replay; `expected.toml`,
/// how many files each update fetches; `repository-before-pull/` and
/// `repository-after-pull/`, the release keys' repository as it was before
/// the withdrawal and after it; `catalog-key/`, a catalog online key the
/// server never used; `DKSA-2026-9001/`, the security advisory the
/// release keys signed after the withdrawal; and the bridge release's
/// update file.
pub const TEST_SERVER: &str = "update-server";

/// Why [`TEST_SERVER`]'s stable release is paused.
pub const TEST_PAUSE: &str = "a test pause";

/// Why the release keys withdrew it.
pub const TEST_PULL: &str = "a test withdrawal";

/// [`TEST_SERVER`]'s repository as it was served before the withdrawal.
pub const TEST_SERVER_BEFORE_PULL: &str = "system-before-pull";

/// The update repository the release keys signed, as it was before the
/// withdrawal, to deploy to another update server: the lab test that moves
/// [`TEST_SERVER`]'s releases to a Dukovo server sends it (`ob release
/// send`).
pub const TEST_SERVER_REPOSITORY: &str = "repository-before-pull";

/// The same repository after the withdrawal of the stable release, which
/// that test sends to see what a deploy not told ready leaves unpublished.
pub const TEST_SERVER_REPOSITORY_PULLED: &str = "repository-after-pull";

/// The security advisory the release keys sign after the withdrawal, in
/// the folder of that name (ADR 0534): every release before
/// [`TEST_SERVER`]'s stable one has its flaw.
pub const TEST_ADVISORY: &str = "DKSA-2026-9001";

/// [`TEST_ADVISORY`]'s summary.
pub const TEST_ADVISORY_SUMMARY: &str = "A test flaw that the stable release fixes";

/// [`TEST_ADVISORY`], as an OSV file that says `fixed` fixes it.
#[must_use]
pub fn test_advisory(fixed: &str) -> String {
    serde_json::json!({
        "schema_version": "1.6.0",
        "id": TEST_ADVISORY,
        "modified": "2026-11-15T09:00:00Z",
        "published": "2026-11-15T09:00:00Z",
        "summary": TEST_ADVISORY_SUMMARY,
        "details": "This advisory is part of the update tests and describes no real flaw.",
        "affected": [{
            "package": {"ecosystem": "Dukovo", "name": "dukovo"},
            "ranges": [{"type": "ECOSYSTEM", "events": [{"introduced": "0"}, {"fixed": fixed}]}]
        }],
        "database_specific": {"severity": "high"}
    })
    .to_string()
}

/// A catalog online key `catalog-repo` made for [`TEST_SERVER`], beside the
/// system's: the files of a server's setup take both, though the test never
/// deploys a catalog.
pub const TEST_SERVER_CATALOG_KEY: &str = "catalog-key";

/// The boot tests that read [`TEST_SERVER`] over the network.
const TEST_SERVER_CASES: [&str; 5] = [
    "update-online",
    "update-bad-network",
    "update-clock-ahead",
    "update-clock-behind",
    "admin-updates",
];

/// The releases the test update server offers, by their version's last
/// word: `bridge`, this build with three files added, which updates from
/// it; `year`, which updates only from `bridge` on, with one of them
/// changed, one moved and one added, as the stable channel's; and `old`,
/// a release before this build, as the beta channel's.
pub const TEST_SERVER_RELEASES: [&str; 3] = ["bridge", "year", "old"];

/// The version of the test update server's release `name`: as
/// [`test_update_version`], but `old` is before every build.
pub fn test_server_version(name: &str) -> String {
    if name == "old" { "0.0.1-test.old".into() } else { test_update_version(name) }
}

/// The name of the update file of the test update server's bridge
/// release.
pub fn test_update_file() -> String {
    format!("dukovo-{}.update", test_server_version("bridge"))
}

/// Makes [`TEST_SERVER`] in `dir` if a case of `cases` reads it.
fn test_update_server(ctx: &Ctx, built: &Built, dir: &Path, cases: &[&Case]) -> Result<()> {
    let wanted = cases.iter().any(|case| {
        TEST_SERVER_CASES.contains(&case.name)
            || case.disks.iter().any(|disk| disk.fat == UPDATE_FILE)
    });
    if wanted { make_update_server(ctx, built, dir) } else { Ok(()) }
}

/// Lays out [`TEST_SERVER`] in `dir`: a year of an update server's life,
/// as far as a machine running this build sees it. The release keys start
/// as this machine's, which the build trusts; the second root names the
/// server's online key for snapshot and timestamp, and the third replaces
/// the release keys' own timestamp key, so that a machine walks from the
/// first root to the third. The repository offers
/// [`TEST_SERVER_RELEASES`], with the stable channel on `year` and the
/// [`TEST_FIRMWARE`] set `good`, and the beta channel on `old`. It is deployed to the server as `ob release
/// deploy` deploys, and published, signed again after a timestamp was
/// kept to replay, its stable release paused, refused a damaged deploy
/// and then given the release keys' withdrawal of the stable release by
/// tools/update-server's own scripts, run in a folder standing in for the
/// server's `/`; what it served before the withdrawal is kept as
/// [`TEST_SERVER_BEFORE_PULL`].
fn make_update_server(ctx: &Ctx, built: &Built, dir: &Path) -> Result<()> {
    let out = dir.join(TEST_SERVER);
    for path in [&out, &dir.join("update-server-staging")] {
        if path.exists() {
            std::fs::remove_dir_all(path).context(|| format!("removing {}", path.display()))?;
        }
    }
    let staging = dir.join("update-server-staging");
    let base = staging.join("installed");
    image::stage_system(ctx, &built.kernel, &built.programs, None, &base)?;
    let keys = out.join("keys");
    process::create_dir(&keys)?;
    let own = crate::release::keys(ctx)?;
    for entry in std::fs::read_dir(&own).context(|| format!("reading {}", own.display()))? {
        let entry = entry.context(|| format!("reading {}", own.display()))?;
        process::copy(&entry.path(), &keys.join(entry.file_name()))?;
    }
    // The server, as setup.sh sets it up: its scripts, system-release and
    // its online key, which the release keys' next root names.
    let server = out.join("server");
    let home = server.join("var/lib/dukovo-system");
    let incoming = server.join("var/lib/dukovo-system-incoming");
    let lib = server.join("usr/local/lib/dukovo-system");
    for folder in [&home, &incoming, &lib, &server.join("srv/dukovo-system")] {
        process::create_dir(folder)?;
    }
    for script in ["system-site.sh", "system-publish.sh", "system-refresh.sh", "system-rollout.sh"]
    {
        process::copy(&ctx.root.join("tools/update-server").join(script), &lib.join(script))?;
    }
    process::copy(&crate::release::tool_for(ctx, false)?, &lib.join("system-release"))?;
    crate::catalog::test_online_key(ctx, &out.join(TEST_SERVER_CATALOG_KEY))?;
    let online = home.join("online.json");
    crate::release::system_release(
        ctx,
        &[
            "online-key".as_ref(),
            "--out".as_ref(),
            online.as_os_str(),
            home.join("online.key").as_os_str(),
        ],
    )?;
    crate::release::system_release(
        ctx,
        &["keys".as_ref(), "--online".as_ref(), online.as_os_str(), keys.as_os_str()],
    )?;
    crate::release::system_release(
        ctx,
        &["keys".as_ref(), "--rotate".as_ref(), "timestamp".as_ref(), keys.as_os_str()],
    )?;
    // The releases' trees: this build's slot, then bridge's changes, then
    // year's on top of bridge's.
    let write = |path: PathBuf, bytes: &[u8]| -> Result<()> {
        if let Some(parent) = path.parent() {
            process::create_dir(parent)?;
        }
        std::fs::write(&path, bytes).context(|| format!("writing {}", path.display()))
    };
    let data: Vec<u8> =
        (0..256 * 1024_u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    let mut hashes = Vec::new();
    for name in TEST_SERVER_RELEASES {
        let tree = staging.join(name);
        let from = if name == "year" { staging.join("bridge") } else { base.clone() };
        process::run(ctx, std::process::Command::new("cp").arg("-a").arg(&from).arg(&tree))?;
        let version = test_server_version(name);
        let about = slots::about::About { version: version.clone(), flags: String::new() };
        write(tree.join(image::SLOT_STARTUP).join(image::SLOT_ABOUT), &about.encode())?;
        let notes = tree.join("resources/test-update");
        match name {
            "bridge" => {
                write(notes.join("notes.txt"), b"bridge\n")?;
                write(notes.join("data.bin"), &data)?;
            }
            "year" => {
                write(notes.join("notes.txt"), b"year\n")?;
                write(notes.join("year.txt"), b"a year on\n")?;
                process::create_dir(&notes.join("moved"))?;
                std::fs::rename(notes.join("data.bin"), notes.join("moved/data.bin"))
                    .context(|| "moving data.bin".to_string())?;
            }
            _ => {}
        }
        let updates_from = match name {
            "year" => test_server_version("bridge"),
            "old" => version.clone(),
            _ => VERSION.to_string(),
        };
        image::restage_startup(ctx, &tree, &version, "")?;
        let release = staging.join(format!("{name}-release"));
        crate::release::make_with(ctx, &keys, &tree, &release, &version, &updates_from)?;
        hashes.push(file_hashes(ctx, &tree)?);
    }
    let installed = file_hashes(ctx, &base)?;
    let expected = format!(
        "bridge = {}\nyear = {}\n",
        hashes[0].difference(&installed).count(),
        hashes[1].difference(&hashes[0]).count()
    );
    write(out.join("expected.toml"), expected.as_bytes())?;

    // The release keys' repository, then deployed to the server.
    let repo = staging.join("repository");
    let repo_args = |words: &[&str]| -> Vec<std::ffi::OsString> {
        let mut args: Vec<std::ffi::OsString> = vec![words[0].into()];
        args.extend(["--repo".into(), repo.clone().into_os_string()]);
        args.extend(["--keys".into(), keys.clone().into_os_string()]);
        args.extend(words[1..].iter().map(Into::into));
        args
    };
    for name in TEST_SERVER_RELEASES {
        let release = staging.join(format!("{name}-release"));
        crate::release::system_release(ctx, &repo_args(&["add", &release.display().to_string()]))?;
    }
    for (channel, name) in [("stable", "year"), ("beta", "old")] {
        let version = test_server_version(name);
        crate::release::system_release(ctx, &repo_args(&["channel", channel, &version]))?;
    }
    // The stable channel's firmware set, which goes out in waves of its
    // own (ADR 0544).
    let microcode = staging.join("intel-ucode.bin");
    write(microcode.clone(), &test_microcode())?;
    let set = test_firmware_version("good");
    let microcode = microcode.display().to_string();
    crate::release::system_release(
        ctx,
        &repo_args(&[
            "firmware",
            "--version",
            set,
            "--microcode",
            &microcode,
            "--license",
            "LicenseRef-Test",
        ]),
    )?;
    crate::release::system_release(ctx, &repo_args(&["channel", "--firmware", set, "stable"]))?;
    deploy_to_test_server(ctx, &repo, &incoming)?;
    server_script(ctx, &server, "system-publish.sh", &[], true)?;
    let served = out.join("system");
    std::os::unix::fs::symlink("server/srv/dukovo-system/system", &served)
        .context(|| format!("linking {}", served.display()))?;
    process::copy(&served.join("metadata/timestamp.json"), &out.join("stale-timestamp.json"))?;
    server_script(ctx, &server, "system-refresh.sh", &[], true)?;
    // The stable channel's release is paused on its first day: only the
    // canaries take it (ADR 0469).
    let year = test_server_version("year");
    server_script(ctx, &server, "system-rollout.sh", &["pause", &year, TEST_PAUSE], true)?;

    // A deploy with a file that is not what its name says: refused, and
    // the server serves what it did before.
    let before = std::fs::read(served.join("metadata/timestamp.json"))
        .context(|| "reading the served timestamp".to_string())?;
    let forged = incoming.join("files").join("0".repeat(64));
    write(forged.clone(), b"not this file\n")?;
    write(incoming.join("ready"), b"")?;
    server_script(ctx, &server, "system-publish.sh", &[], false)?;
    let after = std::fs::read(served.join("metadata/timestamp.json"))
        .context(|| "reading the served timestamp".to_string())?;
    if after != before {
        crate::bail!("the test update server served a deploy it refused");
    }
    std::fs::remove_file(&forged).context(|| format!("removing {}", forged.display()))?;

    // The served repository is kept as it is, and then the release keys
    // withdraw the stable release, which is deployed and published.
    let before = out.join(TEST_SERVER_BEFORE_PULL);
    process::create_dir(&before)?;
    process::run(
        ctx,
        std::process::Command::new("cp").arg("-al").arg(served.join(".")).arg(&before),
    )?;
    // The repository that signed it, which the keys' own folder does not
    // keep: files are written new, never changed, so links to them do.
    let kept = out.join(TEST_SERVER_REPOSITORY);
    process::run(ctx, std::process::Command::new("cp").arg("-al").arg(&repo).arg(&kept))?;
    crate::release::system_release(
        ctx,
        &repo_args(&["pull", "--version", &year, "--reason", TEST_PULL, "--advice", "rollback"]),
    )?;
    let pulled = out.join(TEST_SERVER_REPOSITORY_PULLED);
    process::run(ctx, std::process::Command::new("cp").arg("-al").arg(&repo).arg(&pulled))?;
    // Then the release keys sign an advisory that the stable release
    // fixes, deployed with the withdrawal (ADR 0534).
    let advisories = out.join(TEST_ADVISORY);
    write(advisories.join(format!("{TEST_ADVISORY}.json")), test_advisory(&year).as_bytes())?;
    crate::release::system_release(
        ctx,
        &repo_args(&["advisories", &advisories.display().to_string()]),
    )?;
    for folder in ["metadata", "targets", "files"] {
        let old = incoming.join(folder);
        if old.exists() {
            std::fs::remove_dir_all(&old).context(|| format!("removing {}", old.display()))?;
        }
    }
    deploy_to_test_server(ctx, &repo, &incoming)?;
    server_script(ctx, &server, "system-publish.sh", &[], true)?;

    let repo = served;
    let (_, root) = crate::release::trusted_root(ctx)?;
    let file = out.join(test_update_file());
    crate::release::system_release(
        ctx,
        &[
            "pack".as_ref(),
            "--repo".as_ref(),
            repo.as_os_str(),
            "--root".as_ref(),
            root.as_os_str(),
            "--version".as_ref(),
            test_server_version("bridge").as_ref(),
            "--out".as_ref(),
            file.as_os_str(),
        ],
    )?;
    std::fs::remove_dir_all(&staging).context(|| format!("removing {}", staging.display()))
}

/// Copies the update repository `repo` into the test update server's
/// folder `incoming`, as `ob release deploy` does: its metadata, targets
/// and files, as hard links.
fn deploy_to_test_server(ctx: &Ctx, repo: &Path, incoming: &Path) -> Result<()> {
    let mut cmd = std::process::Command::new("cp");
    cmd.arg("-al");
    for folder in ["metadata", "targets", "files"] {
        cmd.arg(repo.join(folder));
    }
    process::run(ctx, cmd.arg(incoming))?;
    let ready = incoming.join("ready");
    std::fs::write(&ready, b"").context(|| format!("writing {}", ready.display()))
}

/// Runs the update server's `script` with `args` in the test update
/// server whose `/` is `server`, as its systemd unit (or its owner) would,
/// and checks that it did what it should: published (or refreshed) when
/// `succeeds`, and said why it published nothing when not.
fn server_script(
    ctx: &Ctx,
    server: &Path,
    script: &str,
    args: &[&str],
    succeeds: bool,
) -> Result<()> {
    let path = server.join("usr/local/lib/dukovo-system").join(script);
    let mut cmd = std::process::Command::new("sh");
    cmd.arg(&path).args(args).env("DUKOVO_SERVER_ROOT", server);
    let output = cmd.output().context(|| format!("running {}", path.display()))?;
    if ctx.verbose || output.status.success() != succeeds {
        print!("{}", String::from_utf8_lossy(&output.stdout));
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    if output.status.success() != succeeds {
        crate::bail!(
            "the test update server's {script} {}",
            if succeeds { "failed" } else { "succeeded" }
        );
    }
    if script == "system-publish.sh" {
        let result = server.join("var/lib/dukovo-system-incoming/result");
        let text =
            std::fs::read_to_string(&result).context(|| format!("reading {}", result.display()))?;
        let wanted = if succeeds { "published" } else { "failed" };
        if text.lines().next() != Some(wanted) {
            crate::bail!("the test update server's result says {text:?}, not {wanted}");
        }
    }
    Ok(())
}

/// Makes an [`UPDATE_FILE`] disk: FAT32 holding the update file
/// [`make_update_server`] made in `server`.
fn make_update_file_disk(disk: &Disk, path: &Path, server: &Path) -> Result<(), String> {
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525448", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let image = path.display().to_string();
    host_tool(
        std::process::Command::new("mcopy")
            .args(["-i", &image])
            .arg(server.join(test_update_file()))
            .arg("::/"),
    )?;
    Ok(())
}

/// The SHA-256 of every file under `tree`, in hex, as a release's store
/// names them.
fn file_hashes(ctx: &Ctx, tree: &Path) -> Result<std::collections::HashSet<String>> {
    let mut find = std::process::Command::new("find");
    find.arg(tree).args(["-type", "f", "-exec", "sha256sum", "{}", "+"]);
    let out = process::output(ctx, &mut find)?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_string)
        .collect())
}

/// Puts after the partitions of the case's boot image at `image` what its
/// kind of image holds there: an installed system's Dukovo root, or the
/// install stick's DUKOVO_LIVE.
fn append_own(
    case: &Case,
    image: &Path,
    root: Option<&Path>,
    live: Option<&Path>,
) -> Result<(), String> {
    match case.image {
        TestImage::Installed => {
            let root = root.ok_or("the Dukovo root's filesystem was not made")?;
            image::append_root(image, root).map_err(|err| err.to_string())?;
        }
        TestImage::Cloud => {
            let root = root.ok_or("the cloud machine's root filesystem was not made")?;
            image::append_root(image, root).map_err(|err| err.to_string())?;
            // The cloud's disk is larger than the image: room to grow.
            std::fs::OpenOptions::new()
                .write(true)
                .open(image)
                .and_then(|file| {
                    let bytes = file.metadata()?.len();
                    file.set_len(bytes + CLOUD_ROOM)
                })
                .map_err(|err| format!("growing {}: {err}", image.display()))?;
        }
        TestImage::Live | TestImage::LiveMenu if !case.media.is_iso() => {
            let live = live.ok_or("the DUKOVO_LIVE filesystem was not made")?;
            image::append_live(image, live).map_err(|err| err.to_string())?;
        }
        _ => {}
    }
    Ok(())
}

/// `ob test boot --case <name> --image-only`: each case's boot image, its
/// command line in place, as `out/test/<name>.img` (or `.iso`), for a
/// machine to boot by itself, as CI's Windows job boots `smbd`'s.
fn case_images(ctx: &Ctx, built: &Built, cases: &[&Case]) -> Result<()> {
    let dir = ctx.out.join("test");
    process::create_dir(&dir)?;
    let roots = test_roots(ctx, built, &dir, cases)?;
    let live = test_live(ctx, built, &dir, cases)?;
    let images = test_images(ctx, built, &dir, cases, &roots)?;
    for case in cases {
        if upgrade::needs_fixture(case) {
            let image = upgrade::fixture_image(ctx, case).map_err(Error::new)?;
            step(&format!("{} boots {}, which it leaves as it is", case.name, ctx.display(&image)));
            continue;
        }
        let iso = case.media.is_iso();
        let base = &images.iter().find(|(made, _)| *made == (case.image, iso)).expect("built").1;
        let path = dir.join(format!("{}.{}", case.name, if iso { "iso" } else { "img" }));
        let image = with_cmdline(base, case.cmdline).map_err(Error::new)?;
        write_with_holes(&path, &image)
            .map_err(|err| Error::new(format!("writing {}: {err}", path.display())))?;
        let root = roots.of(case).map(|root| root.path.as_path());
        append_own(case, &path, root, live.as_deref()).map_err(Error::new)?;
        step(&format!("Wrote {}, which boots `{}`", ctx.display(&path), case.cmdline));
    }
    roots.remove();
    if let Some(live) = &live {
        let _ = std::fs::remove_file(live);
    }
    Ok(())
}

/// The file in out/test that names each boot test that failed once and
/// passed when `--retry` ran it again, with why it failed: CI shows it as
/// a warning on the run (.github/workflows/ci.yml).
const FLAKY_LIST: &str = "flaky.txt";

/// Runs `cases`, each limited to `timeout` or to what test/times.txt gives
/// it. With `retry`, a case that fails runs once more, and one that then
/// passes is reported as flaky in [`FLAKY_LIST`] instead of failing the run.
fn boot_tests(
    ctx: &Ctx,
    built: &Built,
    cases: &[&Case],
    timeout: Duration,
    retry: bool,
) -> Result<()> {
    qemu::require_qemu()?;
    let dir = ctx.out.join("test");
    process::create_dir(&dir)?;
    // The roots come first: an installed system's menu names its UUID.
    let roots = test_roots(ctx, built, &dir, cases)?;
    let live = test_live(ctx, built, &dir, cases)?;
    test_updates(ctx, built, &dir, cases)?;
    upgrade::make_full_repository(ctx, built, &dir, cases)?;
    test_update_server(ctx, built, &dir, cases)?;
    let images = test_images(ctx, built, &dir, cases, &roots)?;

    let kvm = qemu::kvm_available();
    step(&format!(
        "Running {} boot tests in QEMU ({})",
        cases.len(),
        if kvm { "KVM" } else { "no KVM, so each boot takes longer" }
    ));
    let flaky_list = dir.join(FLAKY_LIST);
    let _ = std::fs::remove_file(&flaky_list);
    let mut failures = 0;
    let mut flaky = String::new();
    for case in cases {
        let key = (case.image, case.media.is_iso());
        let base = &images.iter().find(|(made, _)| *made == key).expect("built above").1;
        let root = roots.of(case).map(|root| root.path.as_path());
        let budget = case_budget(case, timeout);
        let run = || {
            let started = Instant::now();
            let roots = (root, live.as_deref());
            let outcome = run_case(ctx, case, base, roots, &dir, (kvm, budget), None);
            (outcome, started.elapsed().as_secs_f32())
        };
        let (mut outcome, mut secs) = run();
        if retry && let Err(reason) = outcome.clone() {
            // The second boot writes the same serial log, so the first is
            // kept beside it, for the flaky test's own fix.
            let log = failed_log(&dir, case, &reason);
            print_failure(ctx, &log, case, &reason, secs);
            let first = log.with_file_name(format!(
                "{}-first.log",
                log.file_stem().unwrap_or_default().to_string_lossy()
            ));
            let _ = std::fs::rename(&log, &first);
            let _ = std::fs::rename(stall::report_path(&log), stall::report_path(&first));
            eprintln!("          running it once more (--retry)");
            (outcome, secs) = run();
            if outcome.is_ok() {
                eprintln!("    FLAKY {:<15} failed once, then passed ({secs:.1} s)", case.name);
                eprintln!("          first serial log: {}", ctx.display(&first));
                let first_line = reason.lines().next().unwrap_or_default();
                flaky.push_str(&format!("{}: {first_line}\n", case.name));
                continue;
            }
        }
        match outcome {
            Ok(()) => eprintln!("    PASS  {:<15} {} ({secs:.1} s)", case.name, case.about),
            Err(reason) => {
                failures += 1;
                print_failure(ctx, &failed_log(&dir, case, &reason), case, &reason, secs);
            }
        }
    }
    roots.remove();
    if let Some(live) = &live {
        let _ = std::fs::remove_file(live);
    }
    if !flaky.is_empty() {
        std::fs::write(&flaky_list, &flaky)
            .context(|| format!("writing {}", flaky_list.display()))?;
        step(&format!(
            "{} boot tests failed once and passed when run again; {} names them",
            flaky.lines().count(),
            ctx.display(&flaky_list)
        ));
    }
    if failures > 0 {
        crate::bail!("{failures} of {} boot tests failed", cases.len());
    }
    step(&format!("All {} boot tests passed", cases.len()));
    Ok(())
}

/// The serial log of `case`'s boot that failed for `reason`. A case that
/// failed after its reboot failed in the second boot, whose log is its own.
fn failed_log(dir: &Path, case: &Case, reason: &str) -> PathBuf {
    if reason.starts_with(AFTER_THE_REBOOT) {
        dir.join(format!("boot-{}-reboot.log", case.name))
    } else {
        dir.join(format!("boot-{}.log", case.name))
    }
}

/// Prints that `case` failed, why, and the lines of its serial `log` that
/// show where.
fn print_failure(ctx: &Ctx, log: &Path, case: &Case, reason: &str, secs: f32) {
    eprintln!("    FAIL  {:<15} {} ({secs:.1} s)", case.name, case.about);
    eprintln!("          {reason}");
    eprintln!("          serial log: {}", ctx.display(log));
    let text = clean_log(&std::fs::read_to_string(log).unwrap_or_default());
    // Where each thread waited is hundreds of lines, for a machine that hung;
    // any other failure is in what came before.
    let hung = reason.contains(STILL_RUNNING);
    for line in failure_lines(if hung { &text } else { before_the_nmi(&text) }) {
        eprintln!("          | {line}");
    }
}

/// The lines of `log` before the kernel's answer to the harness's NMI
/// ([`stall::write`]).
fn before_the_nmi(log: &str) -> &str {
    let end = log.find(NMI_ANSWER).map(|at| log[..at].rfind('\n').map_or(0, |line| line + 1));
    &log[..end.unwrap_or(log.len())]
}

/// The socket of case `name`'s braille display's line ([`BRAILLE_LINE`])
/// in the test's directory `dir`.
pub fn braille_line(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.braille"))
}

/// The socket of case `name`'s emulated USB CD drive ([`DISC_DRIVE_LINE`])
/// in the test's directory `dir`.
pub fn disc_drive_line(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.disc"))
}

/// The socket of case `name`'s virtual security key ([`SECURITY_KEY_LINE`])
/// in the test's directory `dir`.
pub fn security_key_line(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.key"))
}

/// The socket of case `name`'s virtio console port ([`PORT_LINE`]) in the
/// test's directory `dir`.
pub fn port_line(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.port"))
}

/// The socket of case `name`'s netdev [`ADDRESSES`] in the test's directory
/// `dir`.
pub fn addresses_line(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.addresses"))
}

/// Starts swtpm for case `name` in the test's directory `dir`, with no
/// state yet, and gives `-chardev`'s argument for it ([`TPM_LINE`]).
fn start_tpm(dir: &Path, name: &str) -> Result<String, String> {
    let state = dir.join(format!("{name}.tpm-state"));
    gone(std::fs::remove_dir_all(&state), name)?;
    std::fs::create_dir(&state).map_err(|err| format!("making {}: {err}", state.display()))?;
    run_tpm(dir, name)
}

/// That what was removed of the last TPM of `name` is gone.
fn gone(removed: std::io::Result<()>, name: &str) -> Result<(), String> {
    removed
        .or_else(|err| if err.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(err) })
        .map_err(|err| format!("removing the last TPM of {name}: {err}"))
}

/// Starts swtpm on the state it has, as a computer's TPM keeps its own over
/// a power off: for a case's second boot, on the first's socket.
fn run_tpm(dir: &Path, name: &str) -> Result<String, String> {
    let socket = dir.join(format!("{name}.tpm"));
    gone(std::fs::remove_file(&socket), name)?;
    let state = dir.join(format!("{name}.tpm-state"));
    let (socket, state) = (qemu::option_value(&socket), qemu::option_value(&state));
    // It answers as soon as the command returns, and goes when QEMU's
    // connection does.
    let mut swtpm = std::process::Command::new("swtpm");
    swtpm.args(["socket", "--tpm2", "--daemon", "--terminate"]);
    swtpm.args(["--tpmstate", &format!("dir={state}")]);
    swtpm.args(["--ctrl", &format!("type=unixio,path={socket}")]);
    host_tool(&mut swtpm).map_err(|err| format!("{err} (`ob doctor` says how to install it)"))?;
    Ok(format!("socket,id=tpm,path={socket}"))
}

/// A serial port of the machine's, through the Unix socket QEMU listens
/// on for its character device ([`SERIAL_LINE`], [`PORT_LINE`]): what the
/// port sends, as a thread collects it, and typing on it.
pub struct SocketLine {
    stream: UnixStream,
    /// What the port is, for a failure's message.
    what: &'static str,
    /// What the port sent so far.
    output: Arc<Mutex<Vec<u8>>>,
    /// End of the last match.
    cursor: usize,
    deadline: Instant,
}

impl SocketLine {
    /// Connects to the socket at `path`, as soon as QEMU listens on it:
    /// from its start, before the firmware runs, so what the port sends
    /// before is lost.
    pub fn connect(
        path: &Path,
        what: &'static str,
        deadline: Instant,
    ) -> Result<SocketLine, String> {
        let stream = loop {
            match UnixStream::connect(path) {
                Ok(stream) => break stream,
                Err(err) if Instant::now() >= deadline => {
                    return Err(format!("{}: {err}", path.display()));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        let mut reader = stream.try_clone().map_err(|err| err.to_string())?;
        let output = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&output);
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                sink.lock().expect("the line's lock is not poisoned").extend_from_slice(&buf[..n]);
            }
        });
        Ok(SocketLine { stream, what, output, cursor: 0, deadline })
    }

    /// Waits until the port has sent `needle` after the last match.
    pub fn expect(&mut self, needle: &str) -> Result<(), String> {
        loop {
            {
                let output = self.output.lock().expect("the line's lock is not poisoned");
                let found = output[self.cursor..]
                    .windows(needle.len())
                    .position(|window| window == needle.as_bytes());
                if let Some(at) = found {
                    self.cursor += at + needle.len();
                    return Ok(());
                }
                if Instant::now() >= self.deadline {
                    let text = String::from_utf8_lossy(&output);
                    let start = text.floor_char_boundary(text.len().saturating_sub(2000));
                    return Err(format!(
                        "{} never sent {needle:?}; its last bytes:\n{}",
                        self.what,
                        &text[start..]
                    ));
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits until the shell on the port is ready for a command: Nukesh
    /// ends each prompt with the mark terminals find prompts by, OSC
    /// 133;B, where a person's typing starts. Its prompt itself is
    /// coloured, so its `# ` is not in the bytes as one piece.
    pub fn expect_prompt(&mut self) -> Result<(), String> {
        self.expect("\x1b]133;B")
    }

    /// Everything the port has sent so far.
    pub fn sent(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().expect("the line's lock is not poisoned"))
            .into_owned()
    }

    /// Types `text` on the port, a byte at a time, as a person would.
    pub fn send(&mut self, text: &str) -> Result<(), String> {
        for byte in text.bytes() {
            self.stream
                .write_all(&[byte])
                .map_err(|err| format!("typing on {}: {err}", self.what))?;
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
}

/// How the reason a case's second boot failed starts.
const AFTER_THE_REBOOT: &str = "after the reboot";

fn run_case(
    ctx: &Ctx,
    case: &Case,
    base: &[u8],
    (root, live): (Option<&Path>, Option<&Path>),
    dir: &Path,
    (kvm, timeout): (bool, Duration),
    replaying: Option<&replay::Replaying>,
) -> Result<(), String> {
    let image = replaying.map_or_else(
        || dir.join(format!("{}.img", case.name)),
        |replaying| replaying.image.clone(),
    );
    // A fixture's disk is booted from a sparse copy with room after it:
    // QEMU keeps what the guest writes in a file of its own
    // (`snapshot=on`), and the fixture is never written.
    let fixture = if upgrade::needs_fixture(case) {
        Some(upgrade::grown_fixture(ctx, case, dir)?)
    } else {
        None
    };
    let image = fixture.clone().unwrap_or(image);
    let qmp = dir.join(format!("{}.qmp", case.name));
    let disks = make_disks(ctx, dir, case, base, root)?;
    let mut extra: Vec<String> = case.qemu.iter().map(ToString::to_string).collect();
    let socket = qemu::option_value(&dir.join(format!("{}.line", case.name)));
    let cable_path = dir.join(format!("{}.cable", case.name));
    let cable = qemu::option_value(&cable_path);
    let second_cable = dir.join(format!("{}.cable2", case.name));
    let cable2 = qemu::option_value(&second_cable);
    let dump = qemu::option_value(&dir.join(format!("{}.pcap", case.name)));
    for arg in &mut extra {
        if *arg == BRAILLE_LINE {
            let line = qemu::option_value(&braille_line(dir, case.name));
            *arg = format!("socket,id=braille,path={line},server=on,wait=off");
        } else if *arg == DISC_DRIVE_LINE {
            let line = qemu::option_value(&disc_drive_line(dir, case.name));
            *arg = format!("socket,id=discdrive,path={line},server=on,wait=off");
        } else if *arg == SECURITY_KEY_LINE {
            let line = qemu::option_value(&security_key_line(dir, case.name));
            *arg = format!("socket,id=securitykey,path={line},server=on,wait=off");
        } else if *arg == PORT_LINE {
            let line = qemu::option_value(&port_line(dir, case.name));
            *arg = format!("socket,id=port,path={line},server=on,wait=off");
        } else if *arg == TPM_LINE {
            *arg = start_tpm(dir, case.name)?;
        } else if *arg == SERIAL_LINE[0] {
            *arg = format!("socket,id=line0,path={socket},server=on,wait=off");
        } else if *arg == SERIAL_LINE[1] {
            *arg = format!("socket,id=line1,path={socket},reconnect=1");
        } else if *arg == CABLE[0] {
            *arg = format!("stream,id=cable,server=on,addr.type=unix,addr.path={cable}");
        } else if *arg == CABLE[1] {
            *arg = format!("stream,id=cable,server=off,addr.type=unix,addr.path={cable}");
        } else if let Some(end) = SECOND_CABLE.iter().position(|cable| arg == cable) {
            let server = if end == 0 { "on" } else { "off" };
            *arg = format!("stream,id=cable2,server={server},addr.type=unix,addr.path={cable2}");
        } else if *arg == ADDRESSES {
            let line = qemu::option_value(&addresses_line(dir, case.name));
            *arg = format!("stream,id=addresses,server=on,addr.type=unix,addr.path={line}");
        } else if *arg == CABLE_DUMP {
            *arg = format!("filter-dump,id=dump,netdev=cable,file={dump}");
        } else if let Some(view) = screens::view_argument(arg, dir, case.name) {
            *arg = view;
        } else if *arg == HUB_DUMP {
            *arg = format!("filter-dump,id=dump,netdev=hub0,file={dump}");
        } else if *arg == IPMI_BMC {
            *arg = ipmi_bmc_device(dir)?;
        }
    }
    let keeps_image = extra.iter().any(|arg| arg == KEEPS_DISK);
    extra.retain(|arg| arg != KEEPS_DISK);
    let hyperv = extra.iter().any(|arg| arg == HYPERV);
    extra.retain(|arg| arg != HYPERV);
    let hyperv = hyperv && kvm && case.cpu_model.is_none();
    if hyperv {
        extra.extend(HYPERV_DEVICES.map(String::from));
    }
    let cpu_model = if hyperv { Some(HYPERV_CPU) } else { case.cpu_model };
    let mut peer = extra.iter().position(|arg| arg == PEER).map(|at| extra.split_off(at));
    start_clocks_ahead(&mut extra);
    let first_only = extra.iter().position(|arg| arg == FIRST_BOOT_ONLY).map(|at| {
        let mut args = extra.split_off(at);
        args.remove(0);
        args
    });
    for arg in &mut extra {
        // The `apei` case's tables, and the files its `loader` devices put
        // in memory.
        if let Some((name, bytes, address)) = cases::apei::file_for(arg) {
            let path = dir.join(name);
            std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            let file = qemu::option_value(&path);
            *arg = match address {
                Some(address) => format!("loader,file={file},addr={address:#x},force-raw=on"),
                None => format!("file={file}"),
            };
            continue;
        }
        let (name, bytes) = match arg.as_str() {
            POWER_TABLE => ("power.aml", POWER_AML.to_vec()),
            THERMAL_TABLE => ("thermal.aml", THERMAL_AML.to_vec()),
            CROSEC_TABLE => ("crosec.aml", CROSEC_AML.to_vec()),
            GPIO_TABLE => ("gpio.aml", GPIO_AML.to_vec()),
            I2C_TABLE => ("i2c.aml", I2C_AML.to_vec()),
            UCSI_TABLE => ("ucsi.aml", UCSI_AML.to_vec()),
            SPCR_TABLE => ("spcr.acpi", spcr_table()),
            DDR4_DEVICE => ("ddr4.smbios", ddr4_device()),
            cases::hardware_topology::TABLES => {
                ("server.smbios", cases::hardware_topology::tables())
            }
            _ => continue,
        };
        let path = dir.join(name);
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        *arg = format!("file={}", qemu::option_value(&path));
    }
    if case.disks.iter().any(|disk| matches!(disk.bus, Bus::Sata | Bus::SataCd)) {
        extra.extend(["-device".into(), "ich9-ahci,id=sata".into()]);
    }
    if case.disks.iter().any(|disk| matches!(disk.bus, Bus::Ide | Bus::IdeCd | Bus::IdeCf)) {
        extra.extend(["-device".into(), "piix3-ide,id=pata".into()]);
    }
    let pvscsi = extra.iter().any(|arg| arg == PVSCSI);
    let megaraid = extra.iter().any(|arg| arg == MEGARAID);
    extra.retain(|arg| arg != PVSCSI && arg != MEGARAID);
    if case.disks.iter().any(|disk| matches!(disk.bus, Bus::Scsi(_))) {
        let adapter = match (pvscsi, megaraid) {
            (true, _) => "pvscsi,id=scsi0",
            (_, true) => "megasas-gen2,id=scsi0",
            _ => "virtio-scsi-pci,id=scsi0",
        };
        extra.extend(["-device".into(), adapter.into()]);
    }
    // First, so that a drive of the case's own arguments has its
    // controller.
    if case.disks.iter().any(|disk| matches!(disk.bus, Bus::Floppy)) {
        extra.splice(0..0, ["-device".to_string(), "isa-fdc,id=fdc".to_string()]);
    }
    // A reader for each card, before them; each card names its reader's
    // bus by its path, as every reader's is called `sd-bus`.
    let readers = case.disks.iter().filter(|disk| disk.bus == Bus::Sd);
    for (n, disk) in readers.enumerate() {
        extra.extend(["-device".into(), format!("sdhci-pci,id=sd{n}{}", disk.device)]);
    }
    let usb = |disk: &Disk| {
        matches!(disk.bus, Bus::Usb(_) | Bus::Uas(..) | Bus::UsbCd(_) | Bus::UasCd(..))
    };
    if case.disks.iter().any(usb) && case.media != Media::Usb {
        return Err("a case with USB disks boots from USB, whose controller they are on".into());
    }
    for port in uas_devices(case.disks) {
        extra.extend(["-device".into(), format!("usb-uas,bus=xhci.0,port={port},id=uas{port}")]);
    }
    // Each controller before its namespaces, in order, so that the
    // kernel finds them in that order.
    for n in nvme_controllers(case.disks) {
        extra.extend(["-device".into(), format!("nvme,id=nvme{n},serial=dukovo-test-{n}")]);
    }
    let mut namespaces = [0u32; 256];
    let (mut port, mut end, mut card, mut floppy) = (0, 0, 0, 0);
    for (i, (disk, image)) in case.disks.iter().zip(&disks).enumerate() {
        let mut file = qemu::option_value(&image.path);
        if disk.errors.is_some() {
            let rules = image.path.with_extension("blkdebug");
            file = format!("blkdebug:{}:{file}", qemu::option_value(&rules));
        }
        // Discards reach the disk's file as holes, which read as zeros.
        extra.push("-drive".into());
        let ro = if disk.read_only { ",readonly=on" } else { "" };
        let cd = if disk.optical() { ",media=cdrom" } else { "" };
        extra.push(format!("file={file},if=none,id=disk{i},format=raw,discard=unmap{ro}{cd}"));
        // A USB optical drive over Bulk-Only: the device, then its drive.
        if let Bus::UsbCd(port) = disk.bus {
            extra.extend(["-device".into(), format!("usb-bot,bus=xhci.0,port={port},id=bot{i}")]);
        }
        extra.push("-device".into());
        let device = match disk.sector {
            512 => disk.device.to_string(),
            size => format!(",logical_block_size={size},physical_block_size={size}{}", disk.device),
        };
        extra.push(match disk.bus {
            Bus::Virtio => format!("virtio-blk-pci,drive=disk{i}{device}"),
            Bus::Sata => {
                port += 1;
                format!("ide-hd,drive=disk{i},bus=sata.{}{device}", port - 1)
            }
            Bus::SataCd => {
                port += 1;
                format!("ide-cd,drive=disk{i},bus=sata.{}{device}", port - 1)
            }
            Bus::UsbCd(_) => format!("scsi-cd,drive=disk{i},bus=bot{i}.0{device}"),
            Bus::UasCd(port, lun) => {
                format!("scsi-cd,drive=disk{i},bus=uas{port}.0,scsi-id=0,lun={lun}{device}")
            }
            Bus::Ide | Bus::IdeCd | Bus::IdeCf => {
                end += 1;
                let (channel, unit) = ((end - 1) / 2, (end - 1) % 2);
                let kind = match disk.bus {
                    Bus::IdeCd => "ide-cd",
                    Bus::IdeCf => "ide-cf",
                    _ => "ide-hd",
                };
                format!("{kind},drive=disk{i},bus=pata.{channel},unit={unit}{device}")
            }
            Bus::Nvme(n) => {
                namespaces[usize::from(n)] += 1;
                let nsid = namespaces[usize::from(n)];
                format!("nvme-ns,drive=disk{i},bus=nvme{n},nsid={nsid}{device}")
            }
            Bus::Usb(port) => {
                format!("usb-storage,drive=disk{i},bus=xhci.0,port={port},id=stick{i}{device}")
            }
            Bus::Uas(port, lun) => {
                format!("scsi-hd,drive=disk{i},bus=uas{port}.0,scsi-id=0,lun={lun}{device}")
            }
            Bus::Sd => {
                card += 1;
                format!("sd-card,drive=disk{i},bus=pcie.0/sd{}/sd-bus", card - 1)
            }
            Bus::Scsi(target) => {
                format!(
                    "scsi-hd,drive=disk{i},bus=scsi0.0,channel=0,scsi-id={target},lun=0,\
                     serial=dukovo-scsi-{target}{device}"
                )
            }
            Bus::Floppy => {
                floppy += 1;
                format!("floppy,drive=disk{i},unit={},drive-type=144{device}", floppy - 1)
            }
        });
    }
    let ovmf = match case.firmware {
        Firmware::Uefi | Firmware::UefiSecure => Some(
            qemu::prepare_ovmf(ctx, case.firmware, &format!("test-{}", case.name))
                .map_err(|e| e.to_string())?,
        ),
        Firmware::Bios => None,
    };
    // A second boot from a copy of the test image, or from the disk
    // Dukovo was installed on, boots that disk alone.
    let from_disk = case
        .disks
        .first()
        .is_some_and(|disk| matches!(disk.fat, GRUBLESS | INSTALL_TARGET | INSTALL_BESIDE_WINDOWS));
    let disk_machine = from_disk.then(|| Machine {
        firmware: case.firmware,
        media: Media::Disk,
        ovmf: ovmf.clone(),
        image: disks[0].path.clone(),
        memory: case.memory.into(),
        cpus: case.cpus,
        kvm: kvm && case.cpu_model.is_none(),
        cpu_model: cpu_model.map(str::to_string),
        serial: Serial::Pipe,
        display: false,
        reboot: case.reboot,
        gdb: false,
        qmp: Some(qmp.clone()),
        extra: without_disk(&extra, 0),
        write_log: None,
        keeps_image,
        direct: None,
    });
    let machine_with = |extra: Vec<String>| Machine {
        firmware: case.firmware,
        media: case.media,
        ovmf: ovmf.clone(),
        image: image.clone(),
        memory: case.memory.into(),
        cpus: case.cpus,
        kvm: kvm && case.cpu_model.is_none(),
        cpu_model: cpu_model.map(str::to_string),
        serial: Serial::Pipe,
        display: false,
        reboot: case.reboot,
        gdb: false,
        qmp: Some(qmp.clone()),
        extra,
        write_log: replaying.and_then(|replaying| replaying.write_log.clone()),
        keeps_image: false,
        direct: None,
    };
    // The second boot's machine lacks what was the first boot's alone.
    let machine_again = first_only.is_some().then(|| machine_with(extra.clone()));
    let machine = machine_with([extra, first_only.unwrap_or_default()].concat());
    // The peer: a machine of its own, on its own copy of the image.
    let peer_image = dir.join(format!("{}-peer.img", case.name));
    if let Some(args) = peer.as_mut() {
        if args.len() < 2 {
            return Err(format!("{PEER} needs the peer's command line after it"));
        }
        let cmdline = args.remove(1);
        args.remove(0);
        std::fs::write(&peer_image, with_cmdline(base, &cmdline)?)
            .map_err(|err| format!("writing {}: {err}", peer_image.display()))?;
        append_own(case, &peer_image, root, live)?;
    }
    let peer_machine = |extra: &[String]| -> Result<Machine, String> {
        Ok(Machine {
            firmware: case.firmware,
            media: case.media,
            ovmf: match case.firmware {
                Firmware::Uefi | Firmware::UefiSecure => Some(
                    qemu::prepare_ovmf(ctx, case.firmware, &format!("test-{}-peer", case.name))
                        .map_err(|e| e.to_string())?,
                ),
                Firmware::Bios => None,
            },
            image: peer_image.clone(),
            memory: case.memory.into(),
            cpus: case.cpus,
            kvm: machine.kvm,
            cpu_model: machine.cpu_model.clone(),
            serial: Serial::Pipe,
            display: false,
            reboot: case.reboot,
            gdb: false,
            qmp: Some(dir.join(format!("{}-peer.qmp", case.name))),
            extra: extra.to_vec(),
            write_log: None,
            keeps_image: false,
            direct: None,
        })
    };
    let run = |machine: &Machine, name: &str, script: Script| -> Result<(), String> {
        let _ = std::fs::remove_file(&qmp);
        let _ = std::fs::remove_file(&cable_path);
        let _ = std::fs::remove_file(&second_cable);
        let mut vm = Vm::start(ctx, machine, dir, name, timeout)?;
        if let Some(extra) = &peer {
            vm.pending = Some(Box::new(Pending {
                machine: peer_machine(extra)?,
                name: format!("{name}-peer"),
                cable: cable_path.clone(),
                verbose: ctx.verbose,
            }));
        }
        let result = script(&mut vm, case)
            .and_then(|()| kernel_complaints(&vm, case))
            .and_then(|()| vm.peer.as_deref().map_or(Ok(()), |peer| kernel_complaints(peer, case)))
            .map_err(|err| {
                if vm.exited().is_some() {
                    return err;
                }
                // What the screen shows at the failure, which the test's
                // own screenshot may be from long before: a desktop says
                // little on the serial port.
                let screen = dir.join(format!("{name}-failed.ppm"));
                let err = match vm.keep_screen(&screen) {
                    Ok(()) => format!("{err}\n          screen: {}", ctx.display(&screen)),
                    Err(_) => err,
                };
                // A machine that still runs may have hung: where its CPUs
                // are. One whose test ran out of time was still working.
                if vm.late {
                    return err;
                }
                let report = stall::report_path(&dir.join(format!("boot-{name}.log")));
                let kernel = crate::kernel::installed(ctx);
                match stall::write(&mut vm, machine.cpus, &kernel, &report) {
                    Ok(summary) => {
                        let mut said =
                            format!("{err}\n          each CPU: {}", ctx.display(&report));
                        for line in summary.lines() {
                            said.push_str("\n          : ");
                            said.push_str(line);
                        }
                        said
                    }
                    Err(why) => format!("{err}\n          each CPU: not read ({why})"),
                }
            });
        vm.stop();
        result?;
        let log = vm.log();
        disks.iter().try_for_each(|disk| (disk.check)(disk, &log))
    };
    // A second boot by the stick's Boot from first disk.
    let first_disk = case.disks.first().is_some_and(|disk| disk.fat == INSTALL_FIRST_DISK);
    let prepared = replaying.is_some() || fixture.is_some();
    let boot = |name: &str, cmdline: &str, script: Script, again: bool| -> Result<(), String> {
        if prepared {
            return run(&machine, name, script);
        }
        let mut bytes = with_cmdline(base, cmdline)?;
        if again && first_disk {
            bytes = booting_first_disk(bytes)?;
        }
        write_with_holes(&image, &bytes)
            .map_err(|err| format!("writing {}: {err}", image.display()))?;
        append_own(case, &image, root, live)?;
        run(&machine, name, script)
    };
    let script = replaying.and_then(|replaying| replaying.script).unwrap_or(case.script);
    let mut result = boot(case.name, case.cmdline, script, false);
    if let (Ok(()), Some(second)) = (&result, &case.second) {
        let name = format!("{}-reboot", case.name);
        result = (second.before)(case, &disks)
            .and_then(|()| {
                if case.qemu.contains(&TPM_LINE) {
                    run_tpm(dir, case.name)?;
                }
                Ok(())
            })
            .and_then(|()| match &disk_machine {
                Some(machine) => run(machine, &name, second.script),
                None if second.cmdline == AS_IT_WAS => {
                    run(machine_again.as_ref().unwrap_or(&machine), &name, second.script)
                }
                None => boot(&name, second.cmdline, second.script, true),
            })
            .map_err(|err| {
                let log = dir.join(format!("boot-{name}.log"));
                format!("{AFTER_THE_REBOOT}: {err} (serial log: {})", ctx.display(&log))
            });
    }
    if !prepared {
        let _ = std::fs::remove_file(&image);
    }
    let _ = std::fs::remove_file(&peer_image);
    let _ = std::fs::remove_file(&cable_path);
    let _ = std::fs::remove_file(&second_cable);
    if result.is_ok() {
        for disk in &disks {
            let _ = std::fs::remove_file(&disk.path);
            let _ = std::fs::remove_file(disk.path.with_extension("blkdebug"));
        }
    }
    result
}

/// The first sector of a partitioned test disk's filesystem: 1 MiB in.
const PARTITION_START: u64 = 2048;

/// QEMU's `extra` arguments without those of the case's disk `n`: its
/// `-drive` and its `-device`.
fn without_disk(extra: &[String], n: usize) -> Vec<String> {
    let id = format!("id=disk{n},");
    let drive = format!("drive=disk{n}");
    let named = |arg: &String| arg.contains(&id) || arg.split(',').any(|part| part == drive);
    let mut kept = Vec::new();
    let mut args = extra.iter().peekable();
    while let Some(arg) = args.next() {
        if (arg == "-drive" || arg == "-device") && args.peek().is_some_and(|next| named(next)) {
            args.next();
            continue;
        }
        kept.push(arg.clone());
    }
    kept
}

/// Makes the case's disks afresh in `dir`: with `mkfs.fat` or
/// `mkfs.btrfs`, filled with [`storage_big_byte`]'s bytes, or as the
/// test image `base` with the Dukovo root's filesystem in the file `root`
/// after its partitions; and the configuration files of their errors.
fn make_disks(
    ctx: &Ctx,
    dir: &Path,
    case: &Case,
    base: &[u8],
    root: Option<&Path>,
) -> Result<Vec<DiskImage>, String> {
    let mut made = Vec::new();
    let mut raid = Vec::new();
    for (i, disk) in case.disks.iter().enumerate() {
        let path = dir.join(format!("{}-disk{i}.img", case.name));
        let _ = std::fs::remove_file(&path);
        let image = DiskImage {
            path,
            offset: 0,
            bytes: disk.kib * 1024,
            sector: disk.sector,
            check: disk.check,
            btrfs: None,
        };
        if let Some(rules) = disk.errors {
            let at = image.path.with_extension("blkdebug");
            std::fs::write(&at, rules(i))
                .map_err(|err| format!("writing {}: {err}", at.display()))?;
        }
        if matches!(disk.fat, INSTALL_TARGET | INSTALL_FIRST_DISK) {
            // Sparse, so that a disk an install fits on costs the host
            // only what the install writes.
            std::fs::File::create(&image.path)
                .and_then(|file| file.set_len(image.bytes))
                .map_err(|err| format!("writing {}: {err}", image.path.display()))?;
            let tool = btrfs::tool(ctx).map_err(|err| err.to_string())?;
            made.push(DiskImage { btrfs: Some(tool), ..image });
            continue;
        }
        if disk.fat == BLANK {
            std::fs::File::create(&image.path)
                .and_then(|file| file.set_len(image.bytes))
                .map_err(|err| format!("writing {}: {err}", image.path.display()))?;
            made.push(image);
            continue;
        }
        if disk.fat == INSTALL_BESIDE_WINDOWS {
            cases::install_beside::make(disk, &image.path)?;
            let tool = btrfs::tool(ctx).map_err(|err| err.to_string())?;
            made.push(DiskImage { btrfs: Some(tool), ..image });
            continue;
        }
        if disk.fat == 0 || disk.fat == BTRFS_BLANK {
            std::fs::write(&image.path, raw_bytes(image.bytes))
                .map_err(|err| format!("writing {}: {err}", image.path.display()))?;
            let tool = if disk.fat == BTRFS_BLANK {
                Some(btrfs::tool(ctx).map_err(|err| err.to_string())?)
            } else {
                None
            };
            made.push(DiskImage { btrfs: tool, ..image });
            continue;
        }
        if disk.fat == ZEROS {
            std::fs::File::create(&image.path)
                .and_then(|file| file.set_len(image.bytes))
                .map_err(|err| format!("making {}: {err}", image.path.display()))?;
            let tool = btrfs::tool(ctx).map_err(|err| err.to_string())?;
            made.push(DiskImage { btrfs: Some(tool), ..image });
            continue;
        }
        if disk.fat == SWAP {
            make_swap(disk, &image.path)?;
            made.push(image);
            continue;
        }
        if matches!(disk.fat, ROOT | ROOT_ROOM) {
            let root = root.ok_or("the Dukovo root's filesystem was not made")?;
            let first = if case.media.is_iso() {
                // A CD's test image is an ISO, with no GPT to add the
                // root to: the root is the whole disk, which Spark finds
                // as it finds a partition.
                (|| {
                    let mut from = std::fs::File::open(root)?;
                    let len = from.metadata()?.len().min(image::ROOT_BYTES);
                    let mut to = std::fs::File::create(&image.path)?;
                    to.set_len(image::ROOT_BYTES)?;
                    image::copy_sparse(&mut from, 0, &mut to, 0, len)
                })()
                .map_err(|err| format!("writing {}: {err}", image.path.display()))?;
                0
            } else {
                std::fs::write(&image.path, base)
                    .map_err(|err| format!("writing {}: {err}", image.path.display()))?;
                image::append_root(&image.path, root).map_err(|err| err.to_string())?
            };
            let mut bytes = image::ROOT_BYTES;
            if disk.fat == ROOT_ROOM {
                // The room goes at the disk's end, after the GPT's backup,
                // which `rdisk --grow` moves there as on a cloud machine's
                // disk; the root's check then reads to the end, which a root
                // grown over the room reaches.
                let room = disk.kib * 1024;
                bytes = std::fs::OpenOptions::new()
                    .write(true)
                    .open(&image.path)
                    .and_then(|file| {
                        let end = file.metadata()?.len() + room;
                        file.set_len(end)?;
                        Ok(end - first * 512)
                    })
                    .map_err(|err| format!("adding room to {}: {err}", image.path.display()))?;
            }
            let tool = btrfs::tool(ctx).map_err(|err| err.to_string())?;
            made.push(DiskImage { offset: first * 512, bytes, btrfs: Some(tool), ..image });
            continue;
        }
        if disk.btrfs() {
            let tool = btrfs::tool(ctx).map_err(|err| err.to_string())?;
            let image = DiskImage { btrfs: Some(tool), ..image };
            if disk.fat == BTRFS_LOG {
                let kept = ctx.root.join(fixture::FIXTURES).join("btrfs-log.sparse");
                std::fs::read(&kept)
                    .and_then(|bytes| fixture::write_sparse(&bytes, &image.path))
                    .map_err(|err| {
                    format!("writing {} from {}: {err}", image.path.display(), kept.display())
                })?;
                made.push(image);
                continue;
            }
            if disk.fat == BTRFS_RAID {
                // Made with the case's others, below.
                std::fs::File::create(&image.path)
                    .and_then(|file| file.set_len(image.bytes))
                    .map_err(|err| format!("making {}: {err}", image.path.display()))?;
                raid.push(image.path.clone());
                made.push(image);
                continue;
            }
            make_btrfs(ctx, disk, &image)?;
            made.push(image);
            continue;
        }
        if disk.exfat() {
            make_exfat(disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.ext4() {
            make_ext4(disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.ntfs() {
            make_ntfs(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == GRUBLESS {
            let cmdline = case.second.as_ref().map_or(case.cmdline, |second| second.cmdline);
            made.push(cases::rgrub_setup::make(base, cmdline, image)?);
            continue;
        }
        if disk.fat == BITLOCKER {
            cases::bitlocker::make(disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == LUKS {
            cases::luks::make(disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.disc() {
            make_disc(disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == BUNDLE_FILES {
            make_bundle_files(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == GO_APPS_FILES {
            make_bundle_disk(ctx, disk, &image.path, |name| {
                is_go_app_bundle(name) && !name.starts_with(cases::caddy::BUNDLE_PREFIX)
            })?;
            made.push(image);
            continue;
        }
        if disk.fat == DEV_TOOLS_FILES {
            cases::developer_tools::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == BUILD_TOOLS_FILES {
            cases::build_tools::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == COMPILERS_FILES {
            cases::compilers::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == QEMU_FILES {
            cases::qemu::make_disk(ctx, disk, &image.path, base)?;
            made.push(image);
            continue;
        }
        if disk.fat == SELF_BUILD_FILES {
            cases::self_build::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == CADDY_FILES {
            cases::caddy::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == GAMES_FILES {
            cases::games_play::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == OLLAMA_FILES {
            cases::ollama::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == HOLLAMA_FILES {
            cases::hollama::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == OPEN_WEBUI_FILES {
            cases::open_webui::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == PHP_FILES {
            cases::php::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == PYTHON_FILES {
            cases::python::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == PYTHON_WHEELS_FILES {
            cases::python_wheels::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == POSTGRESQL_FILES {
            cases::postgresql::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == POSTGRESQL_SERVICE_FILES {
            cases::postgresql_service::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == WEBSITES_FILES {
            cases::admin_websites::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == GO_TOOLCHAIN_FILES {
            cases::go_toolchain::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == GO_SUITE_FILES {
            go_suite::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == LINUX_SUITE_FILES {
            linux_suite::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == LINUX_BENCH_FILES {
            linux_bench::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == CONTAINER_BENCH_FILES {
            container_bench::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == CONTAINERS_FILES {
            cases::containers_validation::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == CONTAINER_IMAGES {
            cases::containers_runtime::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == PODMAN_FILES {
            cases::containers_podman::make_bundles_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == CONTAINER_ARCHIVES {
            cases::containers_podman::make_archives_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_FILES {
            cases::dukui_window::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_FRAMES_FILES {
            cases::dukui_frames::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_INPUT_FILES {
            cases::dukui_input::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_TEXT_FILES {
            cases::dukui_text::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_WIDGETS_FILES {
            cases::dukui_widgets::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_GAME_FILES {
            cases::dukui_game_canvas::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_RECONNECT_FILES {
            cases::dukui_reconnect::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DESKTOP_RESTART_FILES {
            cases::desktop_restart::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DESKTOP_YOURS_FILES {
            cases::desktop_yours::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_ACTIONS_FILES {
            cases::dukui_actions::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == ATLAS_APPS_FILES {
            cases::atlas_apps::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == ATLAS_IN_PLACE_FILES {
            cases::atlas_in_place::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == TEXT_SYSTEM_FILES {
            cases::text_system_file::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_PERMISSIONS_FILES {
            cases::dukui_permissions::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DESKTOP_PANE_FILES {
            cases::desktop_pane::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_GALLERY_FILES {
            cases::dukui_gallery::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == WINDOW_TABS_FILES {
            cases::window_tabs::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == SDK_WATCH_FILES {
            cases::sdk_watch::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == SDK_TRACE_FILES {
            cases::sdk_trace::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_DOCUMENTS_FILES {
            cases::dukui_documents::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == BUNDLE_FONTS_FILES {
            cases::bundle_fonts::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == SDK_PUBLISH_FILES {
            cases::sdk_publish::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == DUKUI_TIME_FILES {
            cases::dukui_time::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == GO_FILES {
            cases::go_runtime::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == LINUX_FILES {
            cases::linux_programs::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == LINUX_VIEW_FILES {
            cases::linux_view::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == BOX_FILES {
            cases::box_programs::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == AI_CLIENT_FILES {
            cases::ai_desktop::make_disk(disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == LINUX_NODE_FILES {
            cases::linux_node::make_disk(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == CATALOG_SITE {
            make_catalog_site(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == UPDATE_SITE {
            make_site(ctx, disk, &image.path, &UPDATE_BUNDLES, &["1.0.0"], None)?;
            made.push(image);
            continue;
        }
        if disk.fat == WAVES_SITE {
            make_site(ctx, disk, &image.path, &UPDATE_BUNDLES, &["1.0.0"], Some(WAVES_PAUSE))?;
            made.push(image);
            continue;
        }
        if disk.fat == WITHDRAW_SITE {
            make_withdraw_site(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == LINES_SITE {
            make_site(ctx, disk, &image.path, &LINE_BUNDLES, &["1.0.0", "2.0.0"], None)?;
            made.push(image);
            continue;
        }
        if disk.fat == SERVICE_FILES {
            make_service_files(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == CLOUD_CONFIG {
            cases::cloud_config::make(disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == FEED_FILES {
            make_feed_files(ctx, disk, &image.path)?;
            made.push(image);
            continue;
        }
        if disk.fat == UPDATE_RELEASES {
            make_update_releases(disk, &image.path, &updates_dir(dir))?;
            made.push(image);
            continue;
        }
        if disk.fat == UPDATE_FULL {
            upgrade::make_full_disk(disk, &image.path, &upgrade::full_dir(dir))?;
            made.push(image);
            continue;
        }
        if disk.fat == UPDATE_FILE {
            make_update_file_disk(disk, &image.path, &dir.join(TEST_SERVER))?;
            made.push(image);
            continue;
        }
        let path = &image.path;
        let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
        // A fixed volume ID, so that runs match.
        mkfs.args(["-F", &disk.fat.to_string(), "-n", disk.label, "-i", "4f525448"]);
        mkfs.args(["-S", &disk.sector.to_string()]);
        if disk.sector != 512 {
            // A sector a cluster: of the sectors a cluster `mkfs.fat` picks
            // for the size, 4 KiB ones would leave FAT16 too few clusters.
            mkfs.args(["-s", "1"]);
            if disk.fat != 32 {
                // A root directory of whole sectors, which `mkfs.fat` leaves
                // a floppy's 224 entries short of: Linux refuses a volume
                // whose root directory ends inside a sector, and mtools
                // reads one otherwise than the specification.
                mkfs.args(["-r", "512"]);
            }
        }
        let offset = if disk.table == Table::None {
            mkfs.arg("-C").arg(path).arg(disk.kib.to_string());
            0
        } else {
            let file = std::fs::File::create(path)
                .map_err(|err| format!("making {}: {err}", path.display()))?;
            file.set_len(disk.kib * 1024)
                .map_err(|err| format!("sizing {}: {err}", path.display()))?;
            if disk.table == Table::Gpt {
                write_gpt(path, disk.kib * 2, disk.sector)?;
            } else {
                write_mbr(path, disk.kib * 2)?;
            }
            // In the filesystem's sectors.
            mkfs.args(["--offset", &(PARTITION_START * 512 / disk.sector).to_string()]);
            mkfs.arg(path).arg((partition_sectors(disk) / 2).to_string());
            PARTITION_START * 512
        };
        host_tool(&mut mkfs)?;
        made.push(DiskImage { offset, ..image });
    }
    if let Some(first) = case.disks.iter().find(|disk| disk.fat == BTRFS_RAID) {
        make_btrfs_raid(ctx, first.label, &raid)?;
    }
    Ok(made)
}

/// What a raw test disk holds before the test: [`storage_big_byte`]'s
/// bytes.
fn raw_bytes(bytes: u64) -> Vec<u8> {
    (0..bytes as usize).map(storage_big_byte).collect()
}

/// Checks that a raw disk holds what it held before the boot.
fn raw_unchanged(disk: &DiskImage, _log: &str) -> Result<(), String> {
    raw_same(disk, &raw_bytes(disk.bytes))
}

/// Checks a disk of the `disk-raw` test: what [`RAW_WRITES`] wrote, the
/// write at the end, zeros where [`RAW_DISCARD`] discarded, and the bytes
/// it held before everywhere else.
fn raw_check(disk: &DiskImage, _log: &str) -> Result<(), String> {
    let mut want = raw_bytes(disk.bytes);
    let end = (disk.bytes - 10, 10);
    for &(offset, len) in RAW_WRITES.iter().chain([&end]) {
        for byte in &mut want[offset as usize..(offset + len) as usize] {
            *byte = !*byte;
        }
    }
    let (offset, len) = RAW_DISCARD;
    want[offset as usize..(offset + len) as usize].fill(0);
    raw_same(disk, &want)
}

/// Checks that a raw disk holds `want`, naming the first byte that
/// differs.
fn raw_same(disk: &DiskImage, want: &[u8]) -> Result<(), String> {
    let got = std::fs::read(&disk.path)
        .map_err(|err| format!("reading {}: {err}", disk.path.display()))?;
    match got.iter().zip(want).position(|(a, b)| a != b) {
        Some(at) => Err(format!(
            "{}: byte {at} is {:#04x}, not {:#04x}",
            disk.path.display(),
            got[at],
            want[at]
        )),
        None if got.len() != want.len() => {
            Err(format!("{} is {} bytes, not {}", disk.path.display(), got.len(), want.len()))
        }
        None => Ok(()),
    }
}

/// The size in sectors of a test disk's partition, which [`Table`] says.
fn partition_sectors(disk: &Disk) -> u64 {
    match disk.table {
        Table::None => 0,
        Table::Mbr => disk.kib * 2 - PARTITION_START,
        Table::Gpt => gpt_last(disk.kib * 2, disk.sector) + 1 - PARTITION_START,
    }
}

/// The name of a test disk's GPT partition.
const GPT_NAME: &str = "Dukovo test data";

/// The last sector of the GPT partition of a disk of `sectors` and of
/// logical blocks of `block` bytes: before the backup table (33 blocks of
/// 512 bytes, or 5 of 4 KiB), at the end of a whole MiB.
fn gpt_last(sectors: u64, block: u64) -> u64 {
    let backup = (1 + GPT_ENTRIES_BYTES / block) * (block / 512);
    (sectors - backup) / 2048 * 2048 - 1
}

/// The size of a GPT's 128 entries of 128 bytes.
const GPT_ENTRIES_BYTES: u64 = 128 * 128;

/// A GPT disk's tables (UEFI 2.10, section 5.3), for a disk of `sectors`
/// whose logical blocks, which a GPT counts in, are of `block` bytes: the
/// protective MBR, the primary header and its 128 entries (the first
/// blocks), and the backup entries and header (the last), with one basic
/// data partition from [`PARTITION_START`] to [`gpt_last`], named
/// [`GPT_NAME`], and fixed GUIDs so that runs match.
fn gpt_tables(sectors: u64, block: u64) -> (Vec<u8>, Vec<u8>) {
    let per_block = block / 512;
    let blocks = sectors / per_block;
    let table = GPT_ENTRIES_BYTES / block;
    let mut mbr = vec![0u8; block as usize];
    let entry = &mut mbr[446..462];
    entry[4] = 0xee;
    entry[8..12].copy_from_slice(&1u32.to_le_bytes());
    entry[12..16].copy_from_slice(&u32::try_from(blocks - 1).unwrap_or(u32::MAX).to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xaa;
    let mut entries = vec![0u8; GPT_ENTRIES_BYTES as usize];
    // The basic data partition type, EBD0A0A2-B9E5-4433-87C0-68B6B72699C7,
    // in its mixed-endian byte order, and a unique GUID of the test's own.
    entries[0..16].copy_from_slice(&[
        0xa2, 0xa0, 0xd0, 0xeb, 0xe5, 0xb9, 0x33, 0x44, 0x87, 0xc0, 0x68, 0xb6, 0xb7, 0x26, 0x99,
        0xc7,
    ]);
    entries[16..32].copy_from_slice(b"Dukovo test part");
    entries[32..40].copy_from_slice(&(PARTITION_START / per_block).to_le_bytes());
    entries[40..48]
        .copy_from_slice(&((gpt_last(sectors, block) + 1) / per_block - 1).to_le_bytes());
    for (i, c) in GPT_NAME.encode_utf16().enumerate() {
        entries[56 + 2 * i..58 + 2 * i].copy_from_slice(&c.to_le_bytes());
    }
    let entries_crc = crc32(&entries);
    let header = |at: u64, alternate: u64, entries_at: u64| {
        let mut h = vec![0u8; block as usize];
        h[0..8].copy_from_slice(b"EFI PART");
        h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        h[12..16].copy_from_slice(&92u32.to_le_bytes());
        h[24..32].copy_from_slice(&at.to_le_bytes());
        h[32..40].copy_from_slice(&alternate.to_le_bytes());
        h[40..48].copy_from_slice(&(2 + table).to_le_bytes());
        h[48..56].copy_from_slice(&(blocks - 2 - table).to_le_bytes());
        h[56..72].copy_from_slice(b"Dukovo test disk");
        h[72..80].copy_from_slice(&entries_at.to_le_bytes());
        h[80..84].copy_from_slice(&128u32.to_le_bytes());
        h[84..88].copy_from_slice(&128u32.to_le_bytes());
        h[88..92].copy_from_slice(&entries_crc.to_le_bytes());
        let crc = crc32(&h[..92]);
        h[16..20].copy_from_slice(&crc.to_le_bytes());
        h
    };
    let mut primary = mbr;
    primary.extend(header(1, blocks - 1, 2));
    primary.extend(&entries);
    let mut backup = entries;
    backup.extend(header(blocks - 1, 1, blocks - 1 - table));
    (primary, backup)
}

/// Writes [`gpt_tables`] to a disk of `sectors` and of logical blocks of
/// `block` bytes.
fn write_gpt(path: &Path, sectors: u64, block: u64) -> Result<(), String> {
    let (primary, backup) = gpt_tables(sectors, block);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|err| format!("opening {}: {err}", path.display()))?;
    file.write_all(&primary).map_err(|err| format!("writing {}: {err}", path.display()))?;
    file.seek(std::io::SeekFrom::Start(sectors * 512 - backup.len() as u64))
        .and_then(|_| file.write_all(&backup))
        .map_err(|err| format!("writing {}: {err}", path.display()))
}

/// Checks a GPT disk: both of its tables as [`write_gpt`] wrote them, and
/// its filesystem with [`fsck`].
fn fsck_gpt(disk: &DiskImage, _log: &str) -> Result<(), String> {
    let bytes = std::fs::read(&disk.path).map_err(|err| format!("reading a disk: {err}"))?;
    let (primary, backup) = gpt_tables(disk.bytes / 512, disk.sector);
    let end = bytes.len();
    if bytes.len() as u64 != disk.bytes
        || bytes[..primary.len()] != primary[..]
        || bytes[end - backup.len()..] != backup[..]
    {
        return Err(format!("{}: its GPT is not the one written", disk.path.display()));
    }
    fsck(disk, "")
}

/// Writes an MBR with one FAT32 (LBA) partition from [`PARTITION_START`]
/// to the end of a disk of `sectors`.
fn write_mbr(path: &Path, sectors: u64) -> Result<(), String> {
    let mut mbr = [0u8; 512];
    let entry = &mut mbr[446..462];
    entry[4] = 0x0c;
    entry[8..12].copy_from_slice(&(PARTITION_START as u32).to_le_bytes());
    entry[12..16].copy_from_slice(&((sectors - PARTITION_START) as u32).to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xaa;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|err| format!("opening {}: {err}", path.display()))?;
    file.write_all(&mbr).map_err(|err| format!("writing {}: {err}", path.display()))
}

/// Where a dosfstools program is: in `/usr/sbin` or `/sbin`, which a
/// user's PATH may leave out, or else wherever PATH finds it.
pub(crate) fn fat_tool(name: &str) -> PathBuf {
    ["/usr/sbin", "/sbin"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from(name))
}

/// Makes a swap area of `disk`'s size at `path` with the host's `mkswap`,
/// with a fixed UUID so that runs match.
fn make_swap(disk: &Disk, path: &Path) -> Result<(), String> {
    let file =
        std::fs::File::create(path).map_err(|err| format!("making {}: {err}", path.display()))?;
    file.set_len(disk.kib * 1024).map_err(|err| format!("sizing {}: {err}", path.display()))?;
    drop(file);
    host_tool(
        std::process::Command::new(fat_tool("mkswap"))
            .args(["-q", "-L", disk.label, "-U", SWAP_UUID])
            .arg(path),
    )
    .map(drop)
}

/// Runs a host program on a test disk; fails with what it said.
fn host_tool(cmd: &mut std::process::Command) -> Result<Vec<u8>, String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let output = cmd.env("MTOOLS_SKIP_CHECK", "1").output().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            format!("`{program}` is not installed; run `./ob doctor` to see what is missing")
        } else {
            format!("cannot run `{program}`: {err}")
        }
    })?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr);
        return Err(format!("`{program}` failed ({}): {}", output.status, said.trim()));
    }
    Ok(output.stdout)
}

/// Makes an exFAT test disk with exfatprogs' `mkfs.exfat`.
fn make_exfat(disk: &Disk, path: &Path) -> Result<(), String> {
    let file =
        std::fs::File::create(path).map_err(|err| format!("making {}: {err}", path.display()))?;
    file.set_len(disk.kib * 1024).map_err(|err| format!("sizing {}: {err}", path.display()))?;
    drop(file);
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.exfat"));
    mkfs.args(["-q", "-L", disk.label, "-c", &disk.cluster.to_string()]).arg(path);
    host_tool(&mut mkfs).map(drop)
}

/// Checks an exFAT disk with exfatprogs' `fsck.exfat`, changing nothing,
/// and that the volume is not left marked dirty, which `fsck.exfat` does
/// not mind: the program syncs what it wrote, and reads write nothing.
fn exfat_checked(disk: &DiskImage, _log: &str) -> Result<(), String> {
    host_tool(std::process::Command::new(fat_tool("fsck.exfat")).arg("-n").arg(&disk.path))
        .map_err(|err| format!("{} fails exfatprogs' fsck.exfat: {err}", disk.path.display()))?;
    let mut flags = [0u8; 2];
    std::fs::File::open(&disk.path)
        .and_then(|mut file| {
            file.seek(std::io::SeekFrom::Start(106))?;
            file.read_exact(&mut flags)
        })
        .map_err(|err| format!("reading {}: {err}", disk.path.display()))?;
    // VolumeFlags' VolumeDirty bit.
    if u16::from_le_bytes(flags) & 2 != 0 {
        return Err(format!("{} was left marked dirty", disk.path.display()));
    }
    Ok(())
}

/// Makes an ext4 disk with `mkfs.ext4`, holding only the host's file
/// ([`STORAGE_FROM_HOST_NAME`]): no tool on Linux writes a file to ext4
/// without mounting it, which takes the administrator, but `mkfs.ext4 -d`
/// copies a directory in. A fixed UUID, so that runs match.
fn make_ext4(disk: &Disk, path: &Path) -> Result<(), String> {
    let tree = path.with_extension("tree");
    if tree.exists() {
        std::fs::remove_dir_all(&tree)
            .map_err(|err| format!("removing {}: {err}", tree.display()))?;
    }
    std::fs::create_dir(&tree).map_err(|err| format!("making {}: {err}", tree.display()))?;
    let host = tree.join(STORAGE_FROM_HOST_NAME);
    std::fs::write(&host, STORAGE_FROM_HOST)
        .map_err(|err| format!("writing {}: {err}", host.display()))?;
    let file =
        std::fs::File::create(path).map_err(|err| format!("making {}: {err}", path.display()))?;
    file.set_len(disk.kib * 1024).map_err(|err| format!("sizing {}: {err}", path.display()))?;
    drop(file);
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.ext4"));
    mkfs.args(["-q", "-F", "-L", disk.label, "-b", &disk.cluster.to_string()]);
    mkfs.args(["-U", "4f525448-0000-4000-8000-000000000001", "-E", "root_owner=0:0", "-d"]);
    let made = host_tool(mkfs.arg(&tree).arg(path)).map(drop);
    let _ = std::fs::remove_dir_all(&tree);
    made
}

/// Makes an NTFS disk: for [`NTFS_3G`], the volume `ob fixture ntfs-3g`
/// keeps; for [`NTFS`], one `mkntfs` formats and `ntfscp` writes
/// [`ntfs_files`] to. Its SHA-256 is kept beside it, for
/// [`btrfs_unchanged`].
fn make_ntfs(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    if disk.fat == NTFS_3G {
        let kept = ctx.root.join(fixture::ntfs::FIXTURE);
        let bytes =
            std::fs::read(&kept).map_err(|err| format!("reading {}: {err}", kept.display()))?;
        std::fs::write(path, fixture::ntfs::image(&bytes))
            .map_err(|err| format!("writing {}: {err}", path.display()))?;
    } else {
        let file = std::fs::File::create(path)
            .map_err(|err| format!("making {}: {err}", path.display()))?;
        file.set_len(disk.kib * 1024).map_err(|err| format!("sizing {}: {err}", path.display()))?;
        drop(file);
        let mut mkntfs = std::process::Command::new(fat_tool("mkntfs"));
        mkntfs.args(["-q", "-F", "-Q", "-L", disk.label, "-s", &disk.sector.to_string()]);
        host_tool(mkntfs.args(["-c", &disk.cluster.to_string()]).arg(path))?;
        let source = path.with_extension("file");
        let files = if disk.fat == NTFS_EMPTY { Vec::new() } else { ntfs_files() };
        for (name, made) in files {
            std::fs::write(&source, made_bytes(&made))
                .map_err(|err| format!("writing {}: {err}", source.display()))?;
            // ntfscp takes names as the locale has them.
            let mut ntfscp = std::process::Command::new(fat_tool("ntfscp"));
            ntfscp.env("LC_ALL", "C.UTF-8").arg("-q").arg(path).arg(&source);
            host_tool(ntfscp.arg(format!("/{name}")))?;
        }
        let _ = std::fs::remove_file(&source);
    }
    let sum = host_tool(std::process::Command::new("sha256sum").arg(path))?;
    let sums = path.with_extension("sha256");
    std::fs::write(&sums, sum).map_err(|err| format!("writing {}: {err}", sums.display()))
}

/// What `ntfscp` writes to the `ntfs` test's disk of [`NTFS`]: files
/// small enough for their record, around a page and a cluster, and
/// larger, and a name that is not ASCII. `ntfscp` makes no directories.
fn ntfs_files() -> Vec<(String, Made)> {
    let bytes = |from: usize, len: usize| (from..from + len).map(storage_big_byte).collect();
    vec![
        ("hello.txt".to_string(), Made::File(b"Written by ntfscp.\n".to_vec())),
        ("empty".to_string(), Made::File(Vec::new())),
        ("resident.txt".to_string(), Made::File(b"resident ".repeat(40))),
        ("page.bin".to_string(), Made::File(bytes(3, 4096))),
        ("odd.bin".to_string(), Made::File(bytes(5, 4097))),
        ("big.bin".to_string(), Made::File(bytes(0, (1 << 20) + 123))),
        ("\u{dc}n\u{ef}c\u{f6}d\u{e9} \u{2713}.txt".to_string(), Made::File(bytes(9, 5000))),
    ]
}

/// Makes the disc image of [`disc_files`] at `path`: ISO 9660 with Rock
/// Ridge and Joliet from xorriso, or for [`UDF`] UDF with an ISO 9660
/// bridge from genisoimage, labelled as `disk` says and padded to its
/// size; with its SHA-256 beside it, for [`btrfs_unchanged`].
fn make_disc(disk: &Disk, path: &Path) -> Result<(), String> {
    let tree = path.with_extension("tree");
    let _ = std::fs::remove_dir_all(&tree);
    let failed = |at: &Path, err: std::io::Error| format!("writing {}: {err}", at.display());
    std::fs::create_dir_all(&tree).map_err(|err| failed(&tree, err))?;
    for (name, made) in disc_files(disk.fat) {
        let at = tree.join(&name);
        match made {
            Made::Dir => std::fs::create_dir(&at),
            Made::Link(target) => std::os::unix::fs::symlink(target, &at),
            made => std::fs::write(&at, made_bytes(&made)),
        }
        .map_err(|err| failed(&at, err))?;
    }
    let mut make = if disk.fat == ISO9660 {
        let mut xorriso = std::process::Command::new("xorriso");
        xorriso.args(["-as", "mkisofs", "-quiet", "-R", "-J", "-joliet-long"]);
        xorriso
    } else {
        let mut genisoimage = std::process::Command::new(fat_tool("genisoimage"));
        genisoimage.args(["-quiet", "-input-charset", "utf-8", "-udf", "-R", "-J"]);
        genisoimage
    };
    make.env("LC_ALL", "C.UTF-8").args(["-V", disk.label, "-o"]).arg(path).arg(&tree);
    host_tool(&mut make)?;
    let _ = std::fs::remove_dir_all(&tree);
    let file =
        std::fs::OpenOptions::new().write(true).open(path).map_err(|err| failed(path, err))?;
    let len = file.metadata().map_err(|err| failed(path, err))?.len();
    file.set_len(len.max(disk.kib * 1024)).map_err(|err| failed(path, err))?;
    let sum = host_tool(std::process::Command::new("sha256sum").arg(path))?;
    let sums = path.with_extension("sha256");
    std::fs::write(&sums, sum).map_err(|err| failed(&sums, err))
}

/// What the `discs` test's disc images hold, each path after its
/// directory: files around a sector and a page and larger, a name that
/// is not ASCII, directories in directories, and on the ISO 9660 one,
/// whose Rock Ridge keeps them, symbolic links.
fn disc_files(kind: u8) -> Vec<(String, Made)> {
    let bytes = |from: usize, len: usize| (from..from + len).map(storage_big_byte).collect();
    let file = |path: &str, made: Vec<u8>| (path.to_string(), Made::File(made));
    let dir = |path: &str| (path.to_string(), Made::Dir);
    let mut files = vec![
        file("hello.txt", b"Read from a disc.\n".to_vec()),
        file("empty", Vec::new()),
        file("sector.bin", bytes(3, 2048)),
        file("odd.bin", bytes(5, 4097)),
        file("big.bin", bytes(0, (1 << 20) + 123)),
        file("\u{dc}n\u{ef}c\u{f6}d\u{e9} \u{2713}.txt", bytes(9, 5000)),
        dir("Deep"),
        dir("Deep/er"),
        dir("Deep/er/still"),
        file("Deep/er/still/file.txt", b"deep\n".to_vec()),
    ];
    if kind == ISO9660 {
        files.push(("link to big".to_string(), Made::Link("big.bin")));
        files.push(("Deep/er/up".to_string(), Made::Link("../../hello.txt")));
    }
    files
}

/// The file of the `ntfs` test's disk of [`NTFS_3G`] whose data is
/// offline, elsewhere, which fails to read rather than read as zeros.
const NTFS_OFFLINE: &str = "cloud.txt";

/// What the `ntfs` test's disk of [`NTFS_3G`] holds, as `ob fixture
/// ntfs-3g` filled it (`fixture/ntfs.rs`), each path after its directory:
/// what the storage program lists, which leaves out the short name and
/// the system's files, and reads the links and the junction as on their
/// own volume.
fn ntfs_3g_files() -> Vec<(String, Made)> {
    use fixture::ntfs::{mixed, pattern, text};
    let file = |path: &str, bytes: &[u8]| (path.to_string(), Made::File(bytes.to_vec()));
    let dir = |path: &str| (path.to_string(), Made::Dir);
    let link = |path: &str, target: &'static str| (path.to_string(), Made::Link(target));
    let mut files = vec![
        dir("Documents"),
        file("Documents/report.txt", b"Written by ntfs-3g.\n"),
        file("Documents/big.bin", &pattern(1, 40_000)),
        file("Documents/\u{dc}n\u{ef}c\u{f6}d\u{e9} \u{2713}.txt", &pattern(3, 1000)),
        file("Documents/emoji \u{1f600}\u{1f680}.bin", b"emoji\n"),
        dir("Documents/Deep"),
        dir("Documents/Deep/er"),
        link("Documents/Deep/er/absolute link", "../../../Documents/Deep"),
        dir("Documents/Deep/er/still"),
        file("Documents/Deep/er/still/file.txt", b"deep\n"),
        file("empty", b""),
        dir("empty dir"),
        dir("many"),
    ];
    for i in 0..40 {
        files.push(file(&format!("many/file {i:02}.txt"), format!("file {i:02}\n").as_bytes()));
    }
    files.push(("report link.txt".to_string(), Made::Hard("Documents/report.txt")));
    files.push(file("linked.txt", b"linked\n"));
    files.push(dir("links"));
    for i in 0..30 {
        let name = format!("links/name number {i:02} of the linked file.txt");
        files.push((name, Made::Hard("linked.txt")));
    }
    let sparse = vec![
        (0, b"start".repeat(100)),
        (3 << 20, b"middle".repeat(100)),
        ((6 << 20) - 600, b"end.".repeat(150)),
    ];
    let pieces: Vec<u8> = (0..40u8).flat_map(|i| [0x40 + i; 512]).collect();
    files.extend([
        link("interix link", "Documents/report.txt"),
        link("windows link", "Documents/report.txt"),
        link("junction", "Documents"),
        link("wsl link", "Documents/report.txt"),
        dir("compressed"),
        file("compressed/text.txt", &text()),
        file("compressed/random.bin", &pattern(7, 12_000)),
        file("compressed/mixed.bin", &mixed()),
        ("sparse.bin".to_string(), Made::Sparse(6 << 20, sparse)),
        file("streams.txt", b"main\n"),
        file("read only.txt", b"ro\n"),
        file(NTFS_OFFLINE, b"in the cloud\n"),
        file("a long file name.txt", b"long\n"),
        file("Case.txt", b"upper\n"),
        file("case.txt", b"lower\n"),
        file("pieces.bin", &pieces),
    ]);
    files
}

/// Checks an ext4 disk with e2fsprogs' `e2fsck`, changing nothing, both
/// as it is and with its journal replayed as Linux would at its next
/// mount: Radix keeps the journal's last transaction there while the
/// volume is mounted, as Linux does, and after a sync its blocks are home
/// too.
fn ext4_checked(disk: &DiskImage, _log: &str) -> Result<(), String> {
    ext4_fsck(disk, &disk.path)?;
    ext4_replayed_fsck(disk)
}

/// Checks an ext4 disk with `e2fsck` after its journal is replayed only:
/// cut off while a commit's blocks were going home, as the disk is after
/// a power cut, it is whole only so, on Linux as on Radix.
fn ext4_replayed_fsck(disk: &DiskImage) -> Result<(), String> {
    let replayed = ext4_replayed(disk)?;
    let result = ext4_fsck(disk, &replayed);
    let _ = std::fs::remove_file(&replayed);
    result
}

/// Runs `e2fsck -fn` on `path`, the image of `disk` or a copy of it.
fn ext4_fsck(disk: &DiskImage, path: &Path) -> Result<(), String> {
    host_tool(std::process::Command::new(fat_tool("e2fsck")).arg("-fn").arg(path))
        .map(drop)
        .map_err(|err| format!("{} fails e2fsprogs' e2fsck: {err}", disk.path.display()))
}

/// A copy of an ext4 disk beside it, its journal replayed by `e2fsck` as
/// Linux would at its next mount, and nothing else changed.
fn ext4_replayed(disk: &DiskImage) -> Result<PathBuf, String> {
    let copy = disk.path.with_extension("replayed");
    std::fs::copy(&disk.path, &copy)
        .map_err(|err| format!("copying {}: {err}", disk.path.display()))?;
    let mut e2fsck = std::process::Command::new(fat_tool("e2fsck"));
    if let Err(err) = host_tool(e2fsck.args(["-y", "-E", "journal_only"]).arg(&copy)) {
        let _ = std::fs::remove_file(&copy);
        return Err(format!("{}: e2fsck cannot replay its journal: {err}", disk.path.display()));
    }
    Ok(copy)
}

/// An ext4 disk's files, copied out beside it by `debugfs` (`rdump`) after
/// its journal is replayed, but for `lost+found`.
fn ext4_dump(disk: &DiskImage) -> Result<PathBuf, String> {
    let replayed = ext4_replayed(disk)?;
    let to = disk.path.with_extension("restored");
    let result = (|| {
        if to.exists() {
            std::fs::remove_dir_all(&to)
                .map_err(|err| format!("removing {}: {err}", to.display()))?;
        }
        std::fs::create_dir(&to).map_err(|err| format!("making {}: {err}", to.display()))?;
        let mut debugfs = std::process::Command::new(fat_tool("debugfs"));
        debugfs.arg("-R").arg(format!("rdump / {}", to.display())).arg(&replayed);
        host_tool(debugfs.stdin(Stdio::null()))?;
        std::fs::remove_dir_all(to.join("lost+found"))
            .map_err(|err| format!("{}: no lost+found: {err}", disk.path.display()))
    })();
    let _ = std::fs::remove_file(&replayed);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&to);
    }
    result.map(|()| to)
}

/// Checks a disk's filesystem with `fsck.fat`, changing nothing: a
/// partition is copied out first, as `fsck.fat` reads whole files only.
fn fsck(disk: &DiskImage, _log: &str) -> Result<(), String> {
    let checked = if disk.offset == 0 {
        disk.path.clone()
    } else {
        let bytes = std::fs::read(&disk.path).map_err(|err| format!("reading a disk: {err}"))?;
        let part = disk.path.with_extension("part");
        std::fs::write(&part, &bytes[disk.offset as usize..])
            .map_err(|err| format!("writing {}: {err}", part.display()))?;
        part
    };
    let result =
        host_tool(std::process::Command::new(fat_tool("fsck.fat")).arg("-n").arg(&checked));
    if checked != disk.path {
        let _ = std::fs::remove_file(&checked);
    }
    result.map(drop).map_err(|err| format!("{} is damaged: {err}", disk.path.display()))
}

/// How the names of the bundles of fonts start: World Fonts, and the Chinese,
/// Japanese and Korean ones.
const FONT_BUNDLES: &str = "org.dukovo.fonts";

/// Makes a [`BUNDLE_FILES`] disk: FAT32 holding every `.dkv` file of
/// out/bundles but Go's, those of the programs built with it, the desktop
/// games', Ollama's, Hollama's, Open WebUI's, Podman's and Compose's, the
/// Linux bundles, the fonts' and Python's older line's, copied in with mtools. Go's
/// bundle, about 72 MiB, is on the disks of the two runs that install it
/// ([`GO_TOOLCHAIN_FILES`]), the programs' on the disks of theirs
/// ([`GO_APPS_FILES`]), the developer tools' on theirs
/// ([`DEV_TOOLS_FILES`]), the build tools' on theirs
/// ([`BUILD_TOOLS_FILES`]), the compilers' on theirs
/// ([`COMPILERS_FILES`]), QEMU's on its test's ([`QEMU_FILES`]), the
/// games' on theirs ([`GAMES_FILES`]),
/// Ollama's, Hollama's and Open WebUI's on their tests'
/// ([`OLLAMA_FILES`], [`HOLLAMA_FILES`], [`OPEN_WEBUI_FILES`]), the
/// Linux base's and Node.js's on the disks of the tests that run Linux
/// programs ([`LINUX_VIEW_FILES`], [`LINUX_NODE_FILES`]), and Python
/// 3.12's on the disk of the `python` test ([`PYTHON_FILES`]), so that the
/// disks of the others stay small: a disk 97% full is critical to
/// metricsd, whose alert then shows on the console over the prompt a test
/// waits for. The `ansible` test's `org.python.python-*` finds the one
/// file.
fn make_bundle_files(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| {
        !name.starts_with(cases::python::OLDER_LINE_PREFIX)
            && !name.starts_with(cases::go_toolchain::BUNDLE_PREFIX)
            && !name.starts_with(cases::ollama::BUNDLE_PREFIX)
            && !name.starts_with(cases::qemu::BUNDLE_PREFIX)
            && !name.starts_with(cases::linux_view::BUNDLE_PREFIX)
            && !name.starts_with(cases::linux_node::BUNDLE_PREFIX)
            && !name.starts_with(cases::hollama::BUNDLE_PREFIX)
            && !name.starts_with(cases::open_webui::BUNDLE_PREFIX)
            && !cases::containers_podman::BUNDLE_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix))
            && !cases::developer_tools::BUNDLE_PREFIXES
                .iter()
                .chain(&cases::build_tools::BUNDLE_PREFIXES)
                .chain(&cases::compilers::BUNDLE_PREFIXES)
                .any(|prefix| name.starts_with(prefix))
            && !is_go_app_bundle(name)
            && !cases::games_play::is_game(name)
            && !name.starts_with(FONT_BUNDLES)
    })
}

/// Makes the file `path` an empty FAT32 disk as `disk` says.
fn make_empty_fat(disk: &Disk, path: &Path) -> Result<(), String> {
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525448", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs).map(drop)
}

/// Makes a FAT32 disk holding the `.dkv` files of out/bundles whose names
/// `wanted` takes, copied in with mtools.
fn make_bundle_disk(
    ctx: &Ctx,
    disk: &Disk,
    path: &Path,
    wanted: impl Fn(&str) -> bool,
) -> Result<(), String> {
    let dir = crate::bundles::dir(ctx);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|err| format!("reading {}: {err} (run `./ob ports`)", dir.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|e| e == dkv::EXTENSION))
        .filter(|path| path.file_name().is_some_and(|name| wanted(&name.to_string_lossy())))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!(
            "{} holds none of the bundles wanted (run `./ob ports`)",
            dir.display()
        ));
    }
    make_empty_fat(disk, path)?;
    let image = path.display().to_string();
    for file in &files {
        host_tool(std::process::Command::new("mcopy").args(["-i", &image]).arg(file).arg("::/"))?;
    }
    Ok(())
}

/// Makes a [`BUNDLE_FILES`] disk that also holds `files`, each a name and
/// its text, beside the bundles: what a test would otherwise type, a key at
/// a time.
fn make_bundle_files_with(
    ctx: &Ctx,
    disk: &Disk,
    path: &Path,
    files: &[(&str, &str)],
) -> Result<(), String> {
    make_bundle_files(ctx, disk, path)?;
    add_disk_files(path, files)
}

/// Adds `files`, each a name and its contents, to the FAT32 disk image at
/// `path`, with mtools.
fn add_disk_files<T: AsRef<[u8]>>(path: &Path, files: &[(&str, T)]) -> Result<(), String> {
    let image = path.display().to_string();
    for (name, text) in files {
        let source = path.with_extension(name);
        std::fs::write(&source, text)
            .map_err(|err| format!("writing {}: {err}", source.display()))?;
        let copied = host_tool(
            std::process::Command::new("mcopy")
                .args(["-i", &image])
                .arg(&source)
                .arg(format!("::/{name}")),
        );
        let _ = std::fs::remove_file(&source);
        copied?;
    }
    Ok(())
}

/// Makes an [`UPDATE_RELEASES`] disk: FAT32 holding the repositories
/// [`test_updates`] made in `updates`, each in a folder of its name.
fn make_update_releases(disk: &Disk, path: &Path, updates: &Path) -> Result<(), String> {
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525448", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let image = path.display().to_string();
    let names = TEST_UPDATES.iter().map(|update| update.name);
    for name in names.chain([TEST_FIRMWARE_REPO, CURRENT_RELEASE]) {
        host_tool(
            std::process::Command::new("mcopy")
                .args(["-s", "-i", &image])
                .arg(updates.join(name))
                .arg(format!("::/{name}")),
        )?;
    }
    Ok(())
}

/// The ID of the bundle a [`CATALOG_SITE`] disk's catalog lists as one
/// whose publisher it vouches for (ADR 0592): ripgrep's, as the real
/// catalog does for the bundles of its ports.
const CATALOG_SITE_VERIFIED: &str = "io.github.burntsushi.ripgrep";

/// The seconds since 1970 at which the publisher of
/// [`CATALOG_SITE_MOVER`] signs its bundle with its new key and says it
/// moved there: 2026-10-26.
const CATALOG_SITE_MOVED: i64 = 1_793_000_000;

/// The ID of a bundle on a [`CATALOG_SITE`] disk that no catalog lists, in
/// a file of its first key and, once its publisher has moved it, of a
/// second.
const CATALOG_SITE_MOVER: &str = "org.example.mover";

/// A test bundle of `id` and `version` that prints `says`.
fn publisher_bundle(
    id: &'static str,
    version: &'static str,
    says: &'static str,
) -> crate::bundles::TestBundle {
    crate::bundles::TestBundle {
        id,
        version,
        script: says,
        permissions: "{}",
        services: "",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    }
}

/// A key for a test bundle's publisher, from `byte`: the files of a
/// [`CATALOG_SITE`] disk are signed by keys the catalog's disk shows, so
/// that nothing trusts them.
fn publisher_key(byte: u8) -> Result<dkv::minisign::SecretKey, String> {
    dkv::minisign::SecretKey::generate(&[byte; 40])
}

/// Packs the files a [`CATALOG_SITE`] disk holds of publishers other than
/// the build's (ADR 0592): two files of ripgrep's ID signed by keys the
/// catalog does not know, whose first is installed before the catalog is
/// added and whose second is refused after; and three of
/// [`CATALOG_SITE_MOVER`], the first and the last signed by its first
/// key and the second, version 2.0.0, by a second key with a rollover
/// file that the first key signed.
fn catalog_site_publishers(ctx: &Ctx) -> Result<Vec<PathBuf>, String> {
    let (first, second) = (publisher_key(0x21)?, publisher_key(0x22)?);
    let pack = |bundle: &crate::bundles::TestBundle, key, rollover: Option<&str>| {
        crate::bundles::pack_test_signed(ctx, bundle, key, CATALOG_SITE_MOVED, rollover)
            .map_err(|e| e.to_string())
    };
    let script = "#!/bin/sh\necho impostor\n";
    let impostor = |version| publisher_bundle(CATALOG_SITE_VERIFIED, version, script);
    let mover = |version| publisher_bundle(CATALOG_SITE_MOVER, version, "#!/bin/sh\necho mover\n");
    let link =
        dkv::rollover::link(&first, CATALOG_SITE_MOVER, &second.public(), CATALOG_SITE_MOVED);
    Ok(vec![
        pack(&impostor("0.0.1"), &publisher_key(0x11)?, None)?,
        pack(&impostor("0.0.2"), &publisher_key(0x12)?, None)?,
        pack(&mover("1.0.0"), &first, None)?,
        pack(&mover("2.0.0"), &second, Some(&link))?,
        pack(&mover("1.0.1"), &first, None)?,
    ])
}

/// Two advisories in the OSV format that the [`CATALOG_SITE`] disk's
/// catalog lists flaws from (ADR 0389): one in every version of a crate
/// ripgrep links below 999.0.0, rated high by its CVSS vector, and one in
/// another that no version fixes, rated low by its database.
const TEST_ADVISORIES: &str = r#"[
  {"id": "TEST-0001", "summary": "A test flaw in regex-automata",
   "severity": [{"type": "CVSS_V3", "score": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H"}],
   "affected": [{"package": {"ecosystem": "crates.io", "name": "regex-automata"},
     "ranges": [{"type": "SEMVER", "events": [{"introduced": "0"}, {"fixed": "999.0.0"}]}]}]},
  {"id": "TEST-0002", "summary": "A test flaw in memchr",
   "database_specific": {"severity": "LOW"},
   "affected": [{"package": {"ecosystem": "crates.io", "name": "memchr"},
     "ranges": [{"type": "SEMVER", "events": [{"introduced": "0"}]}]}]}
]"#;

/// Makes a [`CATALOG_SITE`] disk: the files of [`CATALOG_SITE_BUNDLES`],
/// then a test catalog that lists ripgrep's alone, so that bat's is a file
/// from no catalog, and the flaws of [`TEST_ADVISORIES`].
fn make_catalog_site(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| {
        CATALOG_SITE_BUNDLES.iter().any(|bundle| name.starts_with(bundle))
    })?;
    let bundles = crate::bundles::dir(ctx);
    let ripgrep = std::fs::read_dir(&bundles)
        .map_err(|err| format!("reading {}: {err}", bundles.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .find(|path| {
            path.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("io.github.burntsushi.ripgrep-"))
        })
        .ok_or_else(|| {
            format!("{} holds no ripgrep bundle (run `./ob ports`)", bundles.display())
        })?;
    let dir = crate::catalog::test_site(
        ctx,
        &[ripgrep],
        Some(TEST_ADVISORIES),
        None,
        &[],
        &[CATALOG_SITE_VERIFIED],
    )
    .map_err(|e| e.to_string())?;
    let image = path.display().to_string();
    host_tool(
        std::process::Command::new("mcopy")
            .args(["-s", "-i", &image])
            .arg(dir.join("site"))
            .arg("::/catalog"),
    )?;
    for file in catalog_site_publishers(ctx)? {
        host_tool(std::process::Command::new("mcopy").args(["-i", &image]).arg(file).arg("::/"))?;
    }
    host_tool(
        std::process::Command::new("mcopy")
            .args(["-i", &image])
            .arg(dir.join("root.json"))
            .arg("::/"),
    )
    .map(drop)
}

/// Makes an [`UPDATE_SITE`], [`WAVES_SITE`] or [`LINES_SITE`] disk: a test
/// catalog of `bundles`, which signs their rollouts, with one's waves
/// held, when `paused` names it (as [`crate::catalog::test_site`] says),
/// its root, and the versions `copied` as files.
fn make_site(
    ctx: &Ctx,
    disk: &Disk,
    path: &Path,
    bundles: &[crate::bundles::TestBundle],
    copied: &[&str],
    paused: Option<(&str, &str, &str)>,
) -> Result<(), String> {
    let files = bundles
        .iter()
        .map(|bundle| crate::bundles::pack_test(ctx, bundle))
        .collect::<Result<Vec<PathBuf>>>()
        .map_err(|e| e.to_string())?;
    // Each bundle's newest version goes out in waves just begun.
    let mut newest: Vec<&crate::bundles::TestBundle> = Vec::new();
    for bundle in bundles {
        match newest.iter_mut().find(|held| held.id == bundle.id) {
            Some(held) if version_numbers(held.version) >= version_numbers(bundle.version) => {}
            Some(held) => *held = bundle,
            None => newest.push(bundle),
        }
    }
    let begun: Vec<String> =
        newest.iter().map(|bundle| format!("{}/{}", bundle.id, bundle.version)).collect();
    let dir = crate::catalog::test_site(ctx, &files, None, paused, &begun, &[])
        .map_err(|e| e.to_string())?;
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525448", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let image = path.display().to_string();
    let mcopy = |args: &[&str], from: &Path, to: &str| {
        host_tool(std::process::Command::new("mcopy").args(args).arg(from).arg(to)).map(drop)
    };
    mcopy(&["-s", "-i", &image], &dir.join("site"), "::/catalog")?;
    mcopy(&["-i", &image], &dir.join("root.json"), "::/")?;
    for (bundle, file) in bundles.iter().zip(&files) {
        if copied.contains(&bundle.version) {
            mcopy(&["-i", &image], file, "::/")?;
        }
    }
    Ok(())
}

/// Makes a [`WITHDRAW_SITE`] disk: a test catalog of [`WITHDRAW_BUNDLES`]
/// with no rollouts, as `before/`; then tally 1.1.0 withdrawn as broken
/// and spinner 1.0.0 as malicious (ADR 0593), as `after/`; its root; and
/// the files of tally's two versions and spinner's first.
fn make_withdraw_site(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let files = WITHDRAW_BUNDLES
        .iter()
        .map(|bundle| crate::bundles::pack_test(ctx, bundle))
        .collect::<Result<Vec<PathBuf>>>()
        .map_err(|e| e.to_string())?;
    let dir =
        crate::catalog::test_site(ctx, &files, None, None, &[], &[]).map_err(|e| e.to_string())?;
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525448", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let image = path.display().to_string();
    let mcopy = |args: &[&str], from: &Path, to: &str| {
        host_tool(std::process::Command::new("mcopy").args(args).arg(from).arg(to)).map(drop)
    };
    mcopy(&["-s", "-i", &image], &dir.join("site"), "::/before")?;
    mcopy(&["-i", &image], &dir.join("root.json"), "::/")?;
    // The first three: tally's versions and spinner's first.
    for file in files.iter().take(3) {
        mcopy(&["-i", &image], file, "::/")?;
    }
    crate::catalog::test_withdraw(ctx, "org.example.tally", "1.1.0", "broken", "it loses tallies")
        .map_err(|e| e.to_string())?;
    crate::catalog::test_withdraw(
        ctx,
        "org.example.spinner",
        "1.0.0",
        "malicious",
        "it sends the keys away",
    )
    .map_err(|e| e.to_string())?;
    mcopy(&["-s", "-i", &image], &dir.join("site"), "::/after")
}

/// The numbers of a test bundle's version, such as 1.1.0, to compare.
fn version_numbers(version: &str) -> Vec<u64> {
    version.split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

/// Makes a [`SERVICE_FILES`] disk: the files of [`SERVICE_BUNDLES`].
fn make_service_files(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525448", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let image = path.display().to_string();
    for bundle in &SERVICE_BUNDLES {
        let file = crate::bundles::pack_test(ctx, bundle).map_err(|e| e.to_string())?;
        host_tool(std::process::Command::new("mcopy").args(["-i", &image]).arg(&file).arg("::/"))?;
    }
    Ok(())
}

/// The program QEMU runs for each connection to 10.0.2.100 port 80 in the
/// bundle-feed test: one HTTP request, answered with the file of its
/// `site` folder the path names.
const FEED_SERVER: &str = "#!/bin/sh
# One HTTP request a connection: the file of site/ that its path names.
cd \"$(dirname \"$0\")/site\" || exit 1
read -r method path rest
cr=$(printf '\\r')
while IFS= read -r line; do
  case \"$line\" in \"\" | \"$cr\") break ;; esac
done
path=${path#/}
case \"$path\" in *..* | \"\") path=missing ;; esac
if [ \"$method\" = GET ] && [ -f \"$path\" ]; then
  printf 'HTTP/1.1 200 OK\\r\\nContent-Length: %s\\r\\nConnection: close\\r\\n\\r\\n' \\
    \"$(wc -c < \"$path\" | tr -d ' ')\"
  cat \"$path\"
else
  printf 'HTTP/1.1 404 Not Found\\r\\nContent-Length: 0\\r\\nConnection: close\\r\\n\\r\\n'
fi
";

/// Makes a [`FEED_FILES`] disk, almanac 1.0.0's file, and what the host
/// serves of almanac's feed (ADR 0390), in out/test/bundle-feed: `serve`,
/// which QEMU runs; `feed`, the folder of the feed, which `bundle feed`
/// signed with the build key twice, listing 1.0.0 and 1.1.0, and
/// `site/almanac`, what it serves; and in `feeds`, what the test serves
/// in its place: `old`, as the feed was signed the first time; `rebuilt`,
/// signed a third time, adding 1.1.0_2, the build 2 of 1.1.0; and
/// `changed`, signed a fourth time on `rebuilt`, adding 1.2.0, whose file
/// served differs in a byte from the one it signs.
fn make_feed_files(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let files = FEED_BUNDLES
        .iter()
        .map(|bundle| crate::bundles::pack_test(ctx, bundle))
        .collect::<Result<Vec<PathBuf>>>()
        .map_err(|e| e.to_string())?;
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525448", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let image = path.display().to_string();
    host_tool(std::process::Command::new("mcopy").args(["-i", &image]).arg(&files[0]).arg("::/"))?;
    let dir = ctx.out.join("test/bundle-feed");
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("removing {}: {e}", dir.display()))?;
    }
    let failed = |what: &Path, e: std::io::Error| format!("writing {}: {e}", what.display());
    std::fs::create_dir_all(dir.join("feeds")).map_err(|e| failed(&dir, e))?;
    let serve = dir.join("serve");
    std::fs::write(&serve, FEED_SERVER).map_err(|e| failed(&serve, e))?;
    std::fs::set_permissions(&serve, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .map_err(|e| failed(&serve, e))?;
    let sign = |folder: &Path, files: &[PathBuf]| {
        crate::bundles::sign_test_feed(ctx, folder, files).map_err(|e| e.to_string())
    };
    let copy =
        |from: &Path, to: &Path| crate::ports::copy_tree(ctx, from, to).map_err(|e| e.to_string());
    let feed = dir.join("feed");
    sign(&feed, &files[..2])?;
    copy(&feed.join("site"), &dir.join("feeds/old"))?;
    sign(&feed, &[])?;
    copy(&feed.join("site"), &dir.join("site/almanac"))?;
    let rebuilt = dir.join("rebuilt");
    copy(&feed, &rebuilt)?;
    sign(&rebuilt, &files[3..])?;
    copy(&rebuilt.join("site"), &dir.join("feeds/rebuilt"))?;
    let changed = dir.join("changed");
    copy(&rebuilt, &changed)?;
    sign(&changed, &files[2..3])?;
    let name = files[2].file_name().map_or_default(|n| n.to_string_lossy().into_owned());
    let served = changed.join("site/targets/bundles");
    let file = std::fs::read_dir(&served)
        .map_err(|e| format!("reading {}: {e}", served.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&name)))
        .ok_or(format!("{} serves no {name}", served.display()))?;
    let mut bytes = std::fs::read(&file).map_err(|e| format!("reading {}: {e}", file.display()))?;
    if let Some(last) = bytes.last_mut() {
        *last ^= 1;
    }
    std::fs::write(&file, bytes).map_err(|e| failed(&file, e))?;
    copy(&changed.join("site"), &dir.join("feeds/changed"))?;
    Ok(())
}

/// The mtools name of a test disk's filesystem.
fn mtools_image(disk: &DiskImage) -> String {
    if disk.offset == 0 {
        disk.path.display().to_string()
    } else {
        format!("{}@@{}", disk.path.display(), disk.offset)
    }
}

/// A running test machine.
/// Kills QEMU from a thread of its own if a case runs long past its
/// deadline. [`Vm::expect`] already gives up at the deadline, but only
/// while the main thread is in it: a case whose main thread is blocked in
/// a host-side call the deadline cannot reach — unmounting an NFS share
/// whose server has gone away, say — could hang for as long as that call
/// does. Ending QEMU ends the guest, so the host's `soft` mount errors
/// out and its umount returns, and the next [`Vm::expect`] sees QEMU gone.
struct Watchdog {
    /// Set when the case finishes in time, so the thread kills nothing.
    disarmed: Arc<AtomicBool>,
    /// When it kills QEMU.
    fire: Arc<Mutex<Instant>>,
    thread: Option<JoinHandle<()>>,
}

impl Watchdog {
    /// Watches QEMU process `pid`, killing it at `fire` unless disarmed
    /// first. `fire` is well past the case's own deadline, so the watchdog
    /// only ever ends a case that is truly wedged, never one merely slow.
    fn arm(pid: u32, fire: Instant) -> Watchdog {
        let disarmed = Arc::new(AtomicBool::new(false));
        let watched = Arc::clone(&disarmed);
        let fire = Arc::new(Mutex::new(fire));
        let when = Arc::clone(&fire);
        let thread = std::thread::spawn(move || {
            while !watched.load(Ordering::Relaxed) {
                if Instant::now() >= *when.lock().unwrap() {
                    // `kill(1)`, not `Child::kill`: the main thread owns the
                    // child and may be blocked, so this thread ends it by id.
                    let _ = std::process::Command::new("kill")
                        .args(["-KILL", &pid.to_string()])
                        .status();
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        });
        Watchdog { disarmed, fire, thread: Some(thread) }
    }

    /// Kills QEMU `time` later than it would have.
    fn put_off(&self, time: Duration) {
        *self.fire.lock().unwrap() += time;
    }

    /// Stops watching: the case ended in time. Joins the thread first, so
    /// no `kill` can land on a process id reused after QEMU is reaped.
    fn disarm(&mut self) {
        self.disarmed.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub struct Vm {
    child: Child,
    /// QEMU's input, the serial port's: shared with the reader thread,
    /// which answers for [`Vm::serial_terminal`]'s terminal.
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    output: Arc<Mutex<Vec<u8>>>,
    /// The terminal at the serial port's far end, once the case asks for
    /// one: the reader thread feeds it what the port carries.
    terminal: Arc<Mutex<Option<crate::vt::Terminal>>>,
    reader: Option<JoinHandle<()>>,
    qmp: Option<PathBuf>,
    /// End of the last match in the cleaned log.
    cursor: usize,
    deadline: Instant,
    timeout: Duration,
    /// Whether a wait gave up because the boot's time had run out before
    /// it began: the test is slower than its time allows, and the
    /// machine, which was still working, did not hang.
    late: bool,
    /// Ends QEMU if the case runs far past its deadline while the main
    /// thread is blocked where the deadline cannot reach.
    watchdog: Option<Watchdog>,
    stderr_log: PathBuf,
    screenshot: PathBuf,
    /// Whether QEMU runs the guest with KVM.
    kvm: bool,
    /// The machine beside it, which a case's [`PEER`] boots.
    peer: Option<Box<Vm>>,
    /// That machine, until [`Vm::boot_peer`] boots it.
    pending: Option<Box<Pending>>,
    /// The write log of the machine's boot image, if it keeps one.
    write_log: Option<PathBuf>,
    /// Where the fonts of the image are on the host, for a script that
    /// draws what the desktop should show. A peer has none.
    fonts: PathBuf,
}

/// A peer machine (a case's [`PEER`]) not yet booted.
struct Pending {
    machine: Machine,
    /// Its name, for its logs.
    name: String,
    /// The cable's socket, which the first machine's QEMU makes.
    cable: PathBuf,
    verbose: bool,
}

impl Vm {
    pub fn start(
        ctx: &Ctx,
        machine: &Machine,
        dir: &Path,
        name: &str,
        timeout: Duration,
    ) -> Result<Vm, String> {
        let mut vm = Vm::spawn(ctx.verbose, machine, dir, name, timeout)?;
        vm.fonts = ctx.out.join("sysroot/system/resources/fonts");
        Ok(vm)
    }

    /// Where the fonts of the image the machine boots are on the host.
    pub fn fonts(&self) -> &Path {
        &self.fonts
    }

    fn spawn(
        verbose: bool,
        machine: &Machine,
        dir: &Path,
        name: &str,
        timeout: Duration,
    ) -> Result<Vm, String> {
        let log_path = dir.join(format!("boot-{name}.log"));
        let stderr_log = dir.join(format!("boot-{name}.qemu.log"));
        let stderr = std::fs::File::create(&stderr_log)
            .map_err(|err| format!("creating {}: {err}", stderr_log.display()))?;
        let mut log = std::fs::File::create(&log_path)
            .map_err(|err| format!("creating {}: {err}", log_path.display()))?;
        let mut cmd = machine.command(dir);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(stderr);
        if verbose {
            eprintln!("+ {}", process::render(&cmd));
        }
        let mut child = cmd.spawn().map_err(|err| format!("cannot start QEMU: {err}"))?;
        let mut stdout = child.stdout.take().expect("stdout is piped");
        let stdin = Arc::new(Mutex::new(child.stdin.take()));
        let output = Arc::new(Mutex::new(Vec::new()));
        let terminal: Arc<Mutex<Option<crate::vt::Terminal>>> = Arc::new(Mutex::new(None));
        let (sink, answers, keyboard) =
            (Arc::clone(&output), Arc::clone(&terminal), Arc::clone(&stdin));
        let reader = std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n @ 1..) = stdout.read(&mut buf) {
                let _ = log.write_all(&buf[..n]);
                // The terminal takes in what the log does, under the log's
                // lock, so that one made meanwhile sees each byte once.
                let replies = {
                    let mut sink = sink.lock().expect("the log lock is not poisoned");
                    sink.extend_from_slice(&buf[..n]);
                    let mut terminal = answers.lock().expect("the terminal is not poisoned");
                    terminal.as_mut().map(|terminal| {
                        terminal.feed(&buf[..n]);
                        terminal.take_replies()
                    })
                };
                // What it answers goes back at once, as a terminal's does.
                if let Some(replies) = replies.filter(|replies| !replies.is_empty())
                    && let Some(input) =
                        keyboard.lock().expect("the input is not poisoned").as_mut()
                {
                    let _ = input.write_all(&replies).and_then(|()| input.flush());
                }
            }
        });
        let deadline = Instant::now() + timeout;
        // The watchdog waits a second whole budget past the deadline, so a
        // case doing slow but honest work after its last `expect` is never
        // cut short; only a true wedge reaches it.
        let watchdog = Some(Watchdog::arm(child.id(), deadline + timeout));
        Ok(Vm {
            stdin,
            child,
            output,
            terminal,
            reader: Some(reader),
            qmp: machine.qmp.clone(),
            cursor: 0,
            deadline,
            timeout,
            late: false,
            watchdog,
            stderr_log,
            screenshot: dir.join(format!("{name}.ppm")),
            kvm: machine.kvm,
            peer: None,
            pending: None,
            write_log: machine.write_log.clone(),
            fonts: PathBuf::new(),
        })
    }

    /// Boots the machine beside this one, the case's [`PEER`], on the
    /// cable this one's QEMU listens on.
    pub fn boot_peer(&mut self) -> Result<(), String> {
        let mut pending = self.pending.take().ok_or("the case has no peer to boot")?;
        let deadline = Instant::now() + Duration::from_secs(20);
        while !pending.cable.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        start_clocks_ahead(&mut pending.machine.extra);
        let peer =
            Vm::spawn(pending.verbose, &pending.machine, self.dir(), &pending.name, self.timeout)?;
        self.peer = Some(Box::new(peer));
        Ok(())
    }

    /// Notes in the marks file beside the write log, as a line `name N`,
    /// how many entries the log holds, which `ob test replay` takes
    /// for a point in the run. A `sync` in the guest before it makes the
    /// count exact. A machine that keeps no write log notes nothing.
    pub fn mark_write_log(&self, name: &str) -> Result<(), String> {
        let Some(log) = &self.write_log else {
            return Ok(());
        };
        let entries =
            crate::writelog::Log::entries_at_superblock(log).map_err(|err| err.to_string())?;
        let marks = replay::marks_file(log);
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&marks)
            .map_err(|err| format!("opening {}: {err}", marks.display()))?;
        writeln!(file, "{name} {entries}")
            .map_err(|err| format!("writing {}: {err}", marks.display()))
    }

    /// The machine beside this one, once [`Vm::boot_peer`] has booted it.
    pub fn peer(&mut self) -> Result<&mut Vm, String> {
        self.peer.as_deref_mut().ok_or_else(|| "the peer has not booted".into())
    }

    /// The serial output so far, cleaned of escape sequences.
    pub fn log(&self) -> String {
        clean_log(&String::from_utf8_lossy(&self.output.lock().expect("not poisoned")))
    }

    /// QEMU's exit status, once it has exited. Finding that out reaps it,
    /// which frees its process id for another process, so the watchdog is
    /// disarmed then: a case that goes on after QEMU ends (`expect_exit`)
    /// must not leave a `kill` by that id armed until `stop`.
    fn exited(&mut self) -> Option<std::process::ExitStatus> {
        let status = self.child.try_wait().ok().flatten();
        if status.is_some()
            && let Some(mut watchdog) = self.watchdog.take()
        {
            watchdog.disarm();
        }
        status
    }

    /// What a wait says when the boot's time had run out before it
    /// began, and marks the boot late. Such a wait looks once and
    /// gives up, catching the machine in the middle of its work: the
    /// test needs more time (test/times.txt), and nothing hung.
    fn ran_out(&mut self) -> String {
        self.late = true;
        format!(
            "the boot's {} s had run out before this wait began; a test this slow needs its \
             time in test/times.txt",
            self.timeout.as_secs()
        )
    }

    fn qemu_stderr(&self) -> String {
        let text = std::fs::read_to_string(&self.stderr_log).unwrap_or_default();
        let text = text.trim();
        if text.is_empty() { String::new() } else { format!("; QEMU said: {text}") }
    }

    /// Waits until `needle` appears after the previous match.
    pub fn expect(&mut self, needle: &str) -> Result<(), String> {
        self.expect_first(&[needle]).map(|_| ())
    }

    /// Whether `needle` has appeared after the previous match, without
    /// waiting for it and without moving on past it.
    pub fn said(&self, needle: &str) -> bool {
        self.log().get(self.cursor..).is_some_and(|rest| rest.contains(needle))
    }

    /// Waits until one of `needles` appears after the previous match, and
    /// gives the place in `needles` of the one that comes first in the
    /// log: for a start that may take either of two ways.
    pub fn expect_first(&mut self, needles: &[&str]) -> Result<usize, String> {
        self.expect_first_in(needles, std::convert::identity)
    }

    /// [`Vm::expect_first`] in the log as `read` gives it, which keeps
    /// each byte in its place.
    fn expect_first_in(
        &mut self,
        needles: &[&str],
        read: fn(String) -> String,
    ) -> Result<usize, String> {
        let wanted = needles.iter().map(|needle| format!("\"{needle}\"")).collect::<Vec<_>>();
        let wanted = wanted.join(" or ");
        // How much QEMU had printed at the last look. The log is cleaned
        // and searched again only once there is more: cleaning all of a
        // Radix boot's log every 50 ms took 1 to 5 ms of a host CPU each
        // time, which the host took from the guest's CPUs when they were
        // all busy (ADR 0416).
        let mut looked = None;
        let late = Instant::now() >= self.deadline;
        loop {
            let printed = self.output.lock().expect("not poisoned").len();
            if looked != Some(printed) {
                looked = Some(printed);
                let log = read(self.log());
                let found = log.get(self.cursor..).and_then(|rest| {
                    let at = |(place, needle): (usize, &&str)| Some((rest.find(needle)?, place));
                    needles.iter().enumerate().filter_map(at).min()
                });
                if let Some((at, place)) = found {
                    self.cursor += at + needles[place].len();
                    return Ok(place);
                }
            }
            if let Some(status) = self.exited() {
                // Let the reader collect the last output, then look again.
                if let Some(reader) = self.reader.take() {
                    let _ = reader.join();
                    continue;
                }
                return Err(format!(
                    "QEMU exited ({status}) before printing {wanted}{}",
                    self.qemu_stderr()
                ));
            }
            if Instant::now() >= self.deadline {
                return Err(if late {
                    format!("no {wanted}: {}", self.ran_out())
                } else {
                    format!("no {wanted} within {} s", self.timeout.as_secs())
                });
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Moves the place [`Vm::expect`] reads from to the end of the log,
    /// after a pause for what the machine wrote just before it was reset,
    /// so that the next wait sees only what the machine says anew.
    pub fn skip_output(&mut self) {
        std::thread::sleep(Duration::from_millis(500));
        self.cursor = self.log().len();
    }

    /// Waits until `needle` appears anywhere in the log, for what a thread
    /// that runs alongside the boot says in an order of its own. The place
    /// [`Vm::expect`] reads from stays where it is.
    pub fn expect_anywhere(&mut self, needle: &str) -> Result<(), String> {
        let cursor = self.cursor;
        self.cursor = 0;
        let found = self.expect(needle);
        self.cursor = cursor;
        found
    }

    /// Waits until `needle` appears after the previous match, but leaves
    /// the place [`Vm::expect`] reads from where it was: for a line that
    /// may come after what another CPU printed meanwhile, which the next
    /// expectations read. Spark says it started a program once the program
    /// runs, and on another CPU the program may have printed lines by then.
    pub fn expect_ahead(&mut self, needle: &str) -> Result<(), String> {
        let cursor = self.cursor;
        let found = self.expect(needle);
        self.cursor = cursor;
        found
    }

    /// Types `text` on the serial port.
    pub fn send(&mut self, text: &str) -> Result<(), String> {
        // A terminal sends what is typed a key at a time; so does this, a
        // little apart, so the guest's 16-byte receive FIFO never overflows.
        // A key's bytes go together, as a terminal sends them: an arrow
        // key's escape sequence split in two would reach a program as Esc
        // and two letters.
        for key in keys_of(text.as_bytes()) {
            let mut stdin = self.stdin.lock().expect("the input is not poisoned");
            let stdin = stdin.as_mut().ok_or("QEMU's input is closed")?;
            stdin.write_all(key).and_then(|()| stdin.flush()).map_err(|e| e.to_string())?;
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    /// Puts a terminal of `cols` by `rows` at the serial port's far end,
    /// as a person with a terminal program would have, which takes in
    /// what the port carried so far and from now on, and answers cursor
    /// reports: serial-console asks the terminal's size with one (ADR
    /// 0318). [`Vm::expect_terminal`] reads it.
    pub fn serial_terminal(&mut self, cols: usize, rows: usize) {
        let output = self.output.lock().expect("the log lock is not poisoned");
        let mut terminal = crate::vt::Terminal::new(cols, rows);
        terminal.feed(&output);
        // What it would have answered before is long past.
        let _ = terminal.take_replies();
        *self.terminal.lock().expect("the terminal is not poisoned") = Some(terminal);
    }

    /// The serial port's terminal's rows, as [`Vm::serial_terminal`]
    /// made it.
    pub fn terminal_lines(&self) -> Result<Vec<String>, String> {
        let terminal = self.terminal.lock().expect("the terminal is not poisoned");
        terminal.as_ref().map(crate::vt::Terminal::lines).ok_or_else(|| {
            "the case has no terminal on the serial port (Vm::serial_terminal)".into()
        })
    }

    /// Waits until the serial port's terminal shows each of `needles`,
    /// for up to `seconds`.
    pub fn expect_terminal_within(&mut self, needles: &[&str], seconds: u64) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            let lines = self.terminal_lines()?;
            match screen_shows(&lines, needles) {
                Ok(()) => return Ok(()),
                Err(err) if Instant::now() >= deadline || self.exited().is_some() => {
                    return Err(format!("on the serial terminal, {err}"));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(200)),
            }
        }
    }

    /// Waits until the serial port's terminal shows each of `needles`,
    /// for up to 15 seconds, as [`Vm::expect_screen`] waits.
    pub fn expect_terminal(&mut self, needles: &[&str]) -> Result<(), String> {
        self.expect_terminal_within(needles, 15)
    }

    /// Presses keys on the PS/2 keyboard through QMP's `send-key`: each
    /// of `combos` is QEMU key codes held together, joined by `-`, such as
    /// `alt-f2` or `shift-a`.
    ///
    /// Each waits until the machine has read the ones before
    /// ([`Vm::keyboard_is_read`]).
    pub fn press(&mut self, combos: &[&str]) -> Result<(), String> {
        let socket = self.qmp.clone().ok_or("no QMP socket")?;
        let mut qmp = Qmp::connect(&socket)?;
        // What QEMU still takes for the combination before, which it holds
        // for [`KEY_TAKES`] a key.
        let mut rest = Duration::ZERO;
        let mut reads = true;
        for combo in combos {
            std::thread::sleep(rest);
            reads = self.keyboard_is_read(&mut qmp, reads)?;
            let keys: Vec<String> = combo
                .split('-')
                .map(|key| format!(r#"{{"type":"qcode","data":"{key}"}}"#))
                .collect();
            qmp.execute(&format!(
                r#"{{"execute":"send-key","arguments":{{"keys":[{}],"hold-time":{}}}}}"#,
                keys.join(","),
                KEY_TAKES.as_millis() / 2
            ))?;
            // The next key after this one's release, as a typist would.
            std::thread::sleep(KEY_TAKES);
            rest = KEY_TAKES * (keys.len() as u32 - 1);
        }
        Ok(())
    }

    /// Waits until the PS/2 controller has no byte left that the machine has
    /// not read: for up to [`READS_KEYS`] if `reads`, and else not at all.
    /// Returns whether it has none.
    ///
    /// QEMU keeps 16 bytes for a machine that reads none, eight letters, and
    /// drops the keys after them. A host that is short of memory can hold a
    /// virtual CPU up for longer than those take to type. A keyboard on a
    /// desk loses nothing there, as the machine it is plugged in to stops
    /// for no host. A wait that is long is told, since a kernel that keeps
    /// its interrupts masked looks the same.
    fn keyboard_is_read(&self, qmp: &mut Qmp, reads: bool) -> Result<bool, String> {
        const STATUS: &str =
            r#"{"execute":"human-monitor-command","arguments":{"command-line":"i /b 0x64"}}"#;
        let since = Instant::now();
        let read = loop {
            if !byte_waits(&qmp.execute_reply(STATUS)?) {
                break true;
            }
            if !reads || since.elapsed() >= READS_KEYS {
                break false;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        let waited = since.elapsed();
        if waited >= KEYS_WAIT_LONG {
            let log = self.stderr_log.file_name().unwrap_or_default().to_string_lossy();
            let name = log.trim_start_matches("boot-").trim_end_matches(".qemu.log");
            eprintln!("    HELD  {name:<15} it read no key for {} ms", waited.as_millis());
        }
        Ok(read)
    }

    /// Sends QEMU input events (QMP's InputEvent, as JSON) to the devices
    /// bound to the display `display`, through QMP's `input-send-event`;
    /// `send-key` reaches only the devices bound to none, the PS/2 ones.
    pub fn input_events(&mut self, display: &str, events: &[String]) -> Result<(), String> {
        let socket = self.qmp.clone().ok_or("no QMP socket")?;
        Qmp::connect(&socket)?.execute(&format!(
            r#"{{"execute":"input-send-event","arguments":{{"device":"{display}","events":[{}]}}}}"#,
            events.join(",")
        ))
    }

    /// What the host's KVM has counted for the machine's CPUs so far,
    /// summed over them, by counter: QMP's `query-stats`. Empty where
    /// QEMU emulates, which has nothing counted, or is older than the
    /// command (QEMU 7.1).
    pub fn host_counts(&mut self) -> Vec<(String, u64)> {
        let Some(socket) = self.qmp.clone() else { return Vec::new() };
        let reply = Qmp::connect(&socket).and_then(|mut qmp| {
            qmp.execute_reply(r#"{"execute":"query-stats","arguments":{"target":"vcpu"}}"#)
        });
        reply.map_or_default(|reply| host_counters(&reply))
    }

    /// Holds down, or lets go of, `keys` (QEMU key codes) on the keyboard
    /// bound to `display`.
    pub fn keys_on(&mut self, display: &str, keys: &[&str], down: bool) -> Result<(), String> {
        let events: Vec<String> = keys
            .iter()
            .map(|key| {
                format!(
                    r#"{{"type":"key","data":{{"down":{down},"key":{{"type":"qcode","data":"{key}"}}}}}}"#
                )
            })
            .collect();
        self.input_events(display, &events)
    }

    /// Types `text` on the keyboard bound to `display`, a key at a time on
    /// a US layout, as [`Vm::type_text`] does on the PS/2 one.
    pub fn type_on(&mut self, display: &str, text: &str) -> Result<(), String> {
        for c in text.chars() {
            let combo = key_combo(c)?;
            let keys: Vec<&str> = combo.split('-').collect();
            self.keys_on(display, &keys, true)?;
            std::thread::sleep(Duration::from_millis(20));
            let up: Vec<&str> = keys.iter().rev().copied().collect();
            self.keys_on(display, &up, false)?;
            std::thread::sleep(Duration::from_millis(40));
        }
        Ok(())
    }

    /// Gives QEMU the raw disk image `file` as the block node `node`, for
    /// a device plugged in with it: QMP's `blockdev-add`. The file is not
    /// locked: QEMU lets go of a device's file a while after it is
    /// unplugged, and the same file may be plugged in again before.
    pub fn add_disk_file(&mut self, node: &str, file: &Path) -> Result<(), String> {
        let socket = self.qmp.clone().ok_or("no QMP socket")?;
        Qmp::connect(&socket)?.execute(&format!(
            r#"{{"execute":"blockdev-add","arguments":{{"driver":"raw","node-name":{},"file":{{"driver":"file","filename":{},"locking":"off"}}}}}}"#,
            crate::bench::json_string(node),
            crate::bench::json_string(&file.display().to_string())
        ))
    }

    /// The directory of the run's logs, and of its cases' disks.
    pub fn dir(&self) -> &Path {
        self.stderr_log.parent().unwrap_or(Path::new("."))
    }

    /// Presses the machine's power button: QMP's `system_powerdown`, which
    /// raises ACPI's power button event.
    pub fn press_power_button(&mut self) -> Result<(), String> {
        let socket = self.qmp.clone().ok_or("no QMP socket")?;
        Qmp::connect(&socket)?.execute(r#"{"execute":"system_powerdown"}"#)
    }

    /// Leaves the machine to itself for `time`, which does not count
    /// towards what the case may take: for a wait whose length the case
    /// draws or is told, which its line in test/times.txt cannot know.
    pub fn leave_for(&mut self, time: Duration) {
        self.deadline += time;
        if let Some(watchdog) = &self.watchdog {
            watchdog.put_off(time);
        }
        std::thread::sleep(time);
    }

    /// Runs a command of QEMU's human monitor. QEMU prints nothing for
    /// the commands the tests use unless it refuses them, so anything
    /// printed is an error.
    pub fn monitor(&mut self, command: &str) -> Result<(), String> {
        let socket = self.qmp.clone().ok_or("no QMP socket")?;
        let reply = Qmp::connect(&socket)?.execute_reply(&format!(
            r#"{{"execute":"human-monitor-command","arguments":{{"command-line":{}}}}}"#,
            crate::bench::json_string(command)
        ))?;
        match reply.trim() {
            r#"{"return": ""}"# => Ok(()),
            other => Err(format!("QEMU's monitor, asked to `{command}`: {other}")),
        }
    }

    /// Plugs in `device`, in the words of QEMU's `device_add`. QEMU lets go of
    /// the drive of a device that was pulled out only a while after the guest
    /// saw it go, and until then refuses another device with that drive.
    pub fn plug_in(&mut self, device: &str) -> Result<(), String> {
        const LETS_GO_WITHIN: Duration = Duration::from_secs(30);
        let until = Instant::now() + LETS_GO_WITHIN;
        loop {
            match self.monitor(&format!("device_add {device}")) {
                Err(why) if why.contains("Permission conflict") && Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                plugged => return plugged,
            }
        }
    }

    /// Runs a human monitor command with `cpu` as the monitor's CPU, and
    /// returns what it printed.
    pub fn monitor_output(&mut self, command: &str, cpu: u32) -> Result<String, String> {
        let socket = self.qmp.clone().ok_or("no QMP socket")?;
        let reply = Qmp::connect(&socket)?.execute_reply(&format!(
            r#"{{"execute":"human-monitor-command","arguments":{{"command-line":{},"cpu-index":{cpu}}}}}"#,
            crate::bench::json_string(command)
        ))?;
        returned_string(&reply)
            .ok_or_else(|| format!("QEMU's monitor, asked to `{command}`: {}", reply.trim()))
    }

    /// Types `text` on the PS/2 keyboard, a key at a time on a US layout.
    pub fn type_text(&mut self, text: &str) -> Result<(), String> {
        let combos = text.chars().map(key_combo).collect::<Result<Vec<_>, _>>()?;
        self.press(&combos.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// Runs a `kdb` command and waits for each of `expected`, then for the
    /// next prompt.
    pub fn kdb(&mut self, command: &str, expected: &[&str]) -> Result<(), String> {
        self.send(command)?;
        self.send("\r")?;
        for needle in expected {
            self.expect(needle).map_err(|err| format!("kdb `{command}`: {err}"))?;
        }
        self.expect("kdb> ").map_err(|err| format!("kdb `{command}`: {err}"))
    }

    /// Waits for QEMU to exit and checks its status.
    pub fn expect_exit(&mut self, code: i32) -> Result<(), String> {
        let late = Instant::now() >= self.deadline;
        loop {
            if let Some(status) = self.exited() {
                return match status.code() {
                    Some(c) if c == code => Ok(()),
                    Some(QEMU_EXIT_PANIC) => Err("the kernel panicked".into()),
                    _ => Err(format!("QEMU exited with {status}{}", self.qemu_stderr())),
                };
            }
            if Instant::now() >= self.deadline {
                return Err(if late {
                    format!("QEMU still running: {}", self.ran_out())
                } else {
                    format!("{STILL_RUNNING}{} s", self.timeout.as_secs())
                });
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits until the framebuffer console shows each of `needles`. The
    /// serial port gets every message before the screen does, and drawing
    /// is slow under emulation, so this takes screenshots until the screen
    /// catches up or 15 seconds pass. It waits as long for the console's
    /// size in the log, which a line of another service's may come before.
    pub fn expect_screen(&mut self, needles: &[&str]) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if screen::Geometry::from_log(&self.log()).is_none() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            let screen = self.screen()?;
            match screen_shows(&screen, needles) {
                Ok(()) => return Ok(()),
                Err(err) if Instant::now() >= deadline => return Err(err),
                Err(_) => std::thread::sleep(Duration::from_millis(500)),
            }
        }
    }

    /// Waits until no line of the framebuffer console shows `needle`, for
    /// up to 15 seconds.
    pub fn expect_screen_without(&mut self, needle: &str) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let screen = self.screen()?;
            if !screen.iter().any(|line| line.contains(needle)) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("the screen still shows \"{needle}\""));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// Takes a screenshot and reads the framebuffer console's text.
    pub fn screen(&mut self) -> Result<Vec<String>, String> {
        let geometry = screen::Geometry::from_log(&self.log())
            .ok_or("the kernel did not report a framebuffer console")?;
        let image = self.screenshot()?;
        screen::read_text(&image, geometry)
    }

    /// Takes a screenshot, through QMP's `screendump`.
    pub fn screenshot(&mut self) -> Result<screen::Image, String> {
        let kept = self.screenshot.clone();
        self.keep_screen(&kept)?;
        let bytes =
            std::fs::read(&kept).map_err(|err| format!("reading {}: {err}", kept.display()))?;
        screen::Image::parse_ppm(&bytes)
    }

    /// Keeps what the screen shows now for a person to look at: beside the
    /// test's screenshot, with `what` at the end of its name.
    pub fn keep_picture(&self, what: &str) -> Result<(), String> {
        let name = self.screenshot.file_stem().unwrap_or_default().to_string_lossy();
        self.keep_screen(&self.screenshot.with_file_name(format!("{name}-{what}.ppm")))
    }

    /// Writes what the screen shows now to `to`, through QMP's
    /// `screendump`.
    fn keep_screen(&self, to: &Path) -> Result<(), String> {
        let socket = self.qmp.as_deref().ok_or("no QMP socket")?;
        let _ = std::fs::remove_file(to);
        let mut qmp = Qmp::connect(socket)?;
        qmp.execute(&format!(
            r#"{{"execute":"screendump","arguments":{{"filename":{}}}}}"#,
            crate::bench::json_string(&to.to_string_lossy())
        ))?;
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(peer) = self.peer.as_deref_mut() {
            peer.stop();
        }
        // Before reaping QEMU, so no late `kill` lands on a reused id.
        if let Some(mut watchdog) = self.watchdog.take() {
            watchdog.disarm();
        }
        if self.exited().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        *self.stdin.lock().expect("the input is not poisoned") = None;
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        // QEMU leaves its QMP socket behind.
        if let Some(socket) = &self.qmp {
            let _ = std::fs::remove_file(socket);
        }
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A connection to QEMU's machine protocol.
pub(crate) struct Qmp {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
}

impl Qmp {
    pub(crate) fn connect(path: &Path) -> Result<Qmp, String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let stream = loop {
            match UnixStream::connect(path) {
                Ok(stream) => break stream,
                Err(_) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(err) => return Err(format!("connecting to QMP at {}: {err}", path.display())),
            }
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        let mut qmp = Qmp { stream, reader };
        qmp.read_line()?; // the greeting
        qmp.execute(r#"{"execute":"qmp_capabilities"}"#)?;
        Ok(qmp)
    }

    fn read_line(&mut self) -> Result<String, String> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => Err("QMP closed the connection".into()),
            Ok(_) => Ok(line),
            Err(err) => Err(format!("reading from QMP: {err}")),
        }
    }

    /// Sends a command and waits for its reply, skipping events.
    fn execute(&mut self, command: &str) -> Result<(), String> {
        self.execute_reply(command).map(drop)
    }

    /// As [`Qmp::execute`], giving the reply's line.
    pub(crate) fn execute_reply(&mut self, command: &str) -> Result<String, String> {
        writeln!(self.stream, "{command}").map_err(|err| format!("writing to QMP: {err}"))?;
        loop {
            let line = self.read_line()?;
            if line.contains(r#""return""#) {
                return Ok(line);
            }
            if line.contains(r#""error""#) {
                return Err(format!("QMP: {}", line.trim()));
            }
        }
    }
}

/// The counters in a reply to QMP's `query-stats`, summed over the CPUs
/// it lists, in the order of their first mention: each object with a
/// `name` and a `value` of one whole number. A histogram, whose value is
/// a list, is left out.
pub(crate) fn host_counters(reply: &str) -> Vec<(String, u64)> {
    let mut counters: Vec<(String, u64)> = Vec::new();
    // A counter is an object with no object in it: from a `{` to the
    // first `}` after it.
    let objects = reply.split('{').filter_map(|rest| Some(rest.split_once('}')?.0));
    for object in objects {
        let (Some(name), Some(value)) = (member(object, "name"), member(object, "value")) else {
            continue;
        };
        let Ok(value) = value.parse::<u64>() else { continue };
        let name = name.trim_matches('"');
        match counters.iter_mut().find(|(known, _)| known == name) {
            Some((_, sum)) => *sum += value,
            None => counters.push((name.to_string(), value)),
        }
    }
    counters
}

/// The value of the member `key` of a JSON object's text `object`, up to
/// the next comma: for members whose values hold none.
fn member<'a>(object: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = object.split_once(&format!("\"{key}\":"))?;
    Some(rest.split(',').next()?.trim())
}

/// The string a QMP reply returns, unescaped: `{"return": "..."}`.
fn returned_string(reply: &str) -> Option<String> {
    let (_, rest) = reply.split_once(r#""return": ""#)?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let code: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&code, 16).ok()?)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// How long QEMU takes for a key of a combination: half of it from its press
/// to the next one's, and half after its release.
const KEY_TAKES: Duration = Duration::from_millis(40);

/// How long a key waits for the machine to read the ones before it. Later
/// ones go to a machine that reads none.
const READS_KEYS: Duration = Duration::from_secs(2);

/// A wait of the keyboard that the run's output names.
const KEYS_WAIT_LONG: Duration = Duration::from_millis(200);

/// Whether a byte waits in the PS/2 controller, by `reply`, QEMU's to a read
/// of its status port: `portb[0x0064] = 0x1c`. A machine without the
/// controller reads 0xff.
fn byte_waits(reply: &str) -> bool {
    let status =
        reply.split_once("= 0x").and_then(|(_, rest)| u8::from_str_radix(rest.get(..2)?, 16).ok());
    status.is_some_and(|status| status != 0xff && status & 1 != 0)
}

/// The QEMU key codes (`send-key`'s qcodes) that type `c` on a US
/// keyboard, joined by `-`.
fn key_combo(c: char) -> Result<String, String> {
    const PLAIN: [(char, &str); 15] = [
        (' ', "spc"),
        ('\n', "ret"),
        ('\t', "tab"),
        ('-', "minus"),
        ('=', "equal"),
        ('[', "bracket_left"),
        (']', "bracket_right"),
        (';', "semicolon"),
        ('\'', "apostrophe"),
        ('`', "grave_accent"),
        ('\\', "backslash"),
        (',', "comma"),
        ('.', "dot"),
        ('/', "slash"),
        ('\u{8}', "backspace"),
    ];
    // Each shifted character and the key it is on.
    const SHIFTED: [(char, &str); 21] = [
        ('!', "1"),
        ('@', "2"),
        ('#', "3"),
        ('$', "4"),
        ('%', "5"),
        ('^', "6"),
        ('&', "7"),
        ('*', "8"),
        ('(', "9"),
        (')', "0"),
        ('_', "minus"),
        ('+', "equal"),
        ('{', "bracket_left"),
        ('}', "bracket_right"),
        (':', "semicolon"),
        ('"', "apostrophe"),
        ('~', "grave_accent"),
        ('|', "backslash"),
        ('<', "comma"),
        ('>', "dot"),
        ('?', "slash"),
    ];
    if c.is_ascii_lowercase() || c.is_ascii_digit() {
        return Ok(c.to_string());
    }
    if c.is_ascii_uppercase() {
        return Ok(format!("shift-{}", c.to_ascii_lowercase()));
    }
    if let Some((_, key)) = PLAIN.iter().find(|&&(p, _)| p == c) {
        return Ok(key.to_string());
    }
    match SHIFTED.iter().find(|&&(s, _)| s == c) {
        Some((_, key)) => Ok(format!("shift-{key}")),
        None => Err(format!("no key types {c:?}")),
    }
}

/// The lines of a failed case's serial log worth printing: its last 15,
/// or, when the kernel panicked or the machine hung, the whole report of
/// that and the lines that led to it, so that a failure on CI says what
/// panicked, or what each thread waited for, without the log, which only
/// the job's artifacts keep. Before them come, from
/// earlier in the log, the out-of-memory policy's stops, as a service it
/// stopped early in the boot shows only as a wait that runs out minutes
/// later, and each failure a suite's tests told of with the lines that led
/// to it, as the suite's own end only counts them.
fn failure_lines(log: &str) -> Vec<&str> {
    const TAIL: usize = 15;
    const BEFORE: usize = 10;
    const MOST: usize = 100;
    /// Some six lines for each of a hundred threads.
    const MOST_OF_THREADS: usize = 600;
    const MOST_EARLIER: usize = 60;
    let lines: Vec<&str> = log.lines().collect();
    // The first report: the replay of one kept from the boot before has
    // the log's prefix in front of each line.
    let banner = lines.iter().position(|line| line.starts_with(PANIC_BANNER));
    let stuck = lines.iter().position(|line| line.contains(SLOW_END) || line.contains(NMI_ANSWER));
    let (from, most) = match (banner, stuck) {
        (Some(banner), _) => (banner.saturating_sub(BEFORE), MOST),
        (None, Some(stuck)) => (stuck.saturating_sub(BEFORE), MOST_OF_THREADS),
        (None, None) => (lines.len().saturating_sub(TAIL), MOST),
    };
    let mut worth: Vec<&str> = Vec::new();
    let mut shown = 0;
    for (at, line) in lines[..from].iter().enumerate() {
        let first = if line.contains(OUT_OF_MEMORY_STOP) {
            at
        } else if line.contains(TEST_FAILED) {
            shown.max(at.saturating_sub(BEFORE))
        } else {
            continue;
        };
        worth.extend(&lines[first..=at]);
        shown = at + 1;
        if worth.len() >= MOST_EARLIER {
            break;
        }
    }
    worth.extend(&lines[from..lines.len().min(from + most)]);
    worth
}

/// Removes carriage returns and terminal escape sequences from a serial log.
pub fn clean_log(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {}
            '\u{1b}' => {
                // CSI sequences end with a byte in 0x40..=0x7e.
                if chars.peek() == Some(&'[') {
                    chars.next();
                    for next in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&next) {
                            break;
                        }
                    }
                } else {
                    chars.next();
                }
            }
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// Fails unless some line of `screen` contains each of `needles`.
fn screen_shows(screen: &[String], needles: &[&str]) -> Result<(), String> {
    for needle in needles {
        if !screen.iter().any(|line| line.contains(needle)) {
            let shown: Vec<&str> =
                screen.iter().map(String::as_str).filter(|l| !l.is_empty()).collect();
            let tail = shown[shown.len().saturating_sub(8)..].join(" | ");
            return Err(format!("the screen does not show \"{needle}\"; its last lines: {tail}"));
        }
    }
    Ok(())
}

/// The random-number instructions a guest's CPU has.
#[derive(Clone, Copy)]
struct Instructions {
    rdseed: bool,
    rdrand: bool,
}

/// Whether the host's kernel lists `flag` among its CPU's features in
/// /proc/cpuinfo. A guest under KVM sees only what it lists. Where the file
/// cannot be read, the flag is taken as there.
fn host_cpu_has(flag: &str) -> bool {
    std::fs::read_to_string("/proc/cpuinfo").map_or(true, |info| {
        info.lines()
            .find_map(|line| line.strip_prefix("flags").and_then(|rest| rest.split_once(':')))
            .is_some_and(|(_, flags)| flags.split_ascii_whitespace().any(|have| have == flag))
    })
}

/// Checks the `Random:` line (after "Random: "). RDSEED and RDRAND must
/// pass their health tests where the guest's CPU has them (`cpu`). Timing
/// jitter must pass under QEMU's emulation, whose counter always varies
/// enough. Under KVM the counter is the host's, and some hosts keep the
/// work's timing so steady that the jitter fails its test (about half the
/// samples were stuck on an AMD EPYC 9V45), so there a failed jitter is
/// accepted as long as the line says so. Mixing it in does no harm either
/// way (see "Seeding" in docs/design/random.md).
fn check_random(line: &str, cpu: Instructions, kvm: bool) -> Result<(), String> {
    let names: Vec<&str> = [(cpu.rdseed, "RDSEED"), (cpu.rdrand, "RDRAND")]
        .into_iter()
        .filter_map(|(has, name)| has.then_some(name))
        .collect();
    let (passed, failed) = if names.is_empty() {
        (
            "from timing jitter (".to_string(),
            ", but no source passed its health test; failed its health test: timing jitter ("
                .to_string(),
        )
    } else {
        (
            format!("from {} and timing jitter (", names.join(", ")),
            format!("from {}; failed its health test: timing jitter (", names.join(" and ")),
        )
    };
    if line.contains(&passed) || kvm && line.contains(&failed) {
        return Ok(());
    }
    let or_failed = if kvm { format!(" or \"{failed}...)\"") } else { String::new() };
    Err(format!("the Random line should say \"{passed}...)\"{or_failed}, but it says: {line}"))
}

// ---- The test scripts ----

/// The checks every normal boot passes, in the order the kernel logs them,
/// up to the self-test (if any) that runs before "Boot complete.".
fn boot_report(vm: &mut Vm, case: &Case) -> Result<(), String> {
    vm.expect(&format!("Radix {VERSION} ({RELEASE} {VERSION})"))?;
    vm.expect(&format!("Firmware: {}", case.firmware))?;
    vm.expect("Memory: ")?;
    vm.expect(" MiB usable in ")?;
    vm.expect("Random: ChaCha20 seeded before KASLR")?;
    if case.cmdline.split_ascii_whitespace().any(|flag| flag == "nokaslr") {
        vm.expect("KASLR: off (nokaslr)")?;
    } else {
        vm.expect("KASLR: kernel moved by 0x")?;
    }
    // The whole `Random:` line has arrived now. The CPUs the cases use have
    // RDSEED and RDRAND unless the case emulates a model of its own, or KVM
    // runs it on a host whose kernel hides one: Linux hides RDSEED on Zen 5
    // CPUs whose microcode has its erratum.
    let log = vm.log();
    let random = log.split("Random: ").nth(1).and_then(|rest| rest.lines().next());
    let has = |flag| case.cpu_model.is_none() && (!vm.kvm || host_cpu_has(flag));
    let cpu = Instructions { rdseed: has("rdseed"), rdrand: has("rdrand") };
    check_random(random.unwrap_or_default(), cpu, vm.kvm)?;
    vm.expect("Layout: kernel at 0x")?;
    vm.expect("Paging: W^X holds")?;
    vm.expect("CPU: ")?;
    vm.expect("ACPI: RSDP")?;
    vm.expect("ACPI:   APIC at ")?;
    vm.expect("Memory: frame allocator took ")?;
    vm.expect("APIC: ")?;
    vm.expect("Time: TSC at ")?;
    vm.expect(" in the frame allocator's zones:")?;
    vm.expect(
        "Scheduler: EEVDF fair class (3 ms slices) and FIFO and round-robin real-time classes",
    )?;
    let flags: Vec<&str> = case.cmdline.split_ascii_whitespace().collect();
    if flags.contains(&"lockdep") || flags.contains(&"lockdep=on") {
        vm.expect("Lock checker: on; every spin lock and mutex is checked")?;
    } else if flags.contains(&"lockdep=off") {
        vm.expect("Lock checker: off")?;
    } else {
        vm.expect("Lock checker: ")?;
    }
    vm.expect("Capabilities: ready; 32 object kinds, 15 rights")?;
    vm.expect("User mode: SYSCALL/SYSRET entry, user half ")?;
    vm.expect("Files: the root is a tmpfs; Spark mounts the rest")?;
    // Every test image carries the user test programs.
    vm.expect("User: the usertests image is ")?;
    let cpus = case.cpus;
    vm.expect(&format!("CPUs: {cpus} of {cpus} online:"))?;
    for cpu in 0..cpus {
        vm.expect(&format!("cpu{cpu}: APIC ID "))?;
    }
    vm.expect(&format!("Scheduler: {cpus} CPUs run threads, on "))?;
    // After the PCI scan (ADR 0200).
    if flags.contains(&"aml=off") {
        vm.expect("ACPI: the firmware's AML is not run (`aml=off`)")?;
    } else {
        vm.expect("ACPI: uACPI 7.0.0 runs the firmware's AML")?;
    }
    // QEMU's CPUs pick no speed of their own, even under KVM (ADR 0202).
    vm.expect(
        "CPU frequency: left to the firmware: the CPUs have neither Intel's HWP nor AMD's CPPC",
    )?;
    vm.expect(&format!("Timer: all {cpus} CPUs take timer interrupts at 100 Hz"))?;
    if cpus > 1 {
        vm.expect(&format!("IPI: all {} other CPUs answered a ping", cpus - 1))?;
    }
    Ok(())
}

/// Fails if the kernel logged a problem no case looks for: a lock-checker
/// report, a thread that slept where it must not, a kernel stack nearly
/// used up, a thread freed in an interrupt handler, an error of uACPI's, or
/// a machine whose end hung, which the kernel ends all the same. A case may
/// seed one kind itself.
fn kernel_complaints(vm: &Vm, case: &Case) -> Result<(), String> {
    let seeded = match case.name {
        "lockdep" => Some(LOCK_CHECKER),
        "stuck-end" => Some(STUCK_END),
        _ => None,
    };
    match complaint(&vm.log(), seeded) {
        Some(said) => Err(format!("the kernel complained: {said}")),
        None => Ok(()),
    }
}

/// How a line of the lock checker's begins.
const LOCK_CHECKER: &str = "Lock checker: ";

/// The first problem in a serial log, with the lines of a lock-checker
/// report that tell which locks and where. Lines with `seeded` in them are
/// the case's own doing.
fn complaint(log: &str, seeded: Option<&str>) -> Option<String> {
    let lines: Vec<&str> = log.lines().collect();
    let at = lines.iter().position(|line| {
        let checker = line.contains(LOCK_CHECKER)
            && !line.contains("Lock checker: on; ")
            && !line.contains("Lock checker: off");
        let problem = checker
            || line.contains("with preemption held off")
            || line.contains("KiB kernel stack left")
            || line.contains("freed in an interrupt handler")
            || line.contains("ACPI: error: ")
            || line.contains(STUCK_END);
        problem && !seeded.is_some_and(|seeded| line.contains(seeded))
    })?;
    let mut said = vec![lines[at].trim()];
    if lines[at].contains(LOCK_CHECKER) {
        // The report's own lines follow its headline, perhaps between
        // lines of other CPUs; the next headline is another report's.
        let detail = lines[at + 1..]
            .iter()
            .take(REPORT_LINES_SEARCHED)
            .take_while(|line| !line.contains("Lock checker: possible"))
            .filter(|line| line.contains("Lock checker:   "))
            .map(|line| line.trim());
        said.extend(detail);
    }
    Some(said.join("\n          "))
}

/// How many lines after a lock-checker headline its report is looked for in.
const REPORT_LINES_SEARCHED: usize = 16;

/// Waits for the end of boot and checks that self-test `name` passed.
fn selftest_passed(vm: &mut Vm, name: &str) -> Result<(), String> {
    vm.expect("Boot complete.")?;
    let log = vm.log();
    if log.contains(&format!("selftest {name}: passed")) {
        return Ok(());
    }
    let prefix = format!("selftest {name}: ");
    let said: Vec<&str> = log.lines().filter(|line| line.contains(&prefix)).collect();
    Err(format!("selftest {name} did not pass: {}", said.join(" | ")))
}

fn boot(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    // KVM always offers x2APIC, which QEMU 8's TCG lacks, so with KVM these
    // cases cover the x2APIC path; make sure the kernel took it.
    if vm.kvm && !vm.log().contains("APIC: x2APIC mode") {
        return Err("the local APIC is not in x2APIC mode under KVM".into());
    }
    if case.cmdline.contains("nopcid") && !vm.log().contains("PCID off") {
        return Err("PCIDs are in use despite nopcid".into());
    }
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

fn boot_xapic(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    if !vm.log().contains("APIC: xAPIC mode") {
        return Err("the local APIC is not in xAPIC mode despite nox2apic".into());
    }
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

fn screen_log(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_screen(&["Timer: all 2 CPUs take timer interrupts", "Boot complete."])
}

/// The line in which Spark counts the services of the image. They are the
/// files in the tree, so one that is added there needs no change here.
fn services_counted() -> Result<String, String> {
    let folder =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../userspace/defaults/spark/services");
    let unread = |error: std::io::Error| format!("{}: {error}", folder.display());
    let (mut all, mut enabled) = (0, 0);
    for entry in std::fs::read_dir(&folder).map_err(unread)? {
        let path = entry.map_err(unread)?.path();
        if path.extension().is_none_or(|extension| extension != "toml") {
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(unread)?;
        let service: toml::Table =
            text.parse().map_err(|error| format!("{}: {error}", path.display()))?;
        all += 1;
        enabled += usize::from(service.get("enabled") != Some(&toml::Value::Boolean(false)));
    }
    Ok(format!("spark: {all} services in /system/settings/spark/services, {enabled} enabled"))
}

/// A normal boot: Spark starts consoled, which takes the screen and shows
/// a shell on tty1. Types a command on the PS/2 keyboard and reads its
/// answer off the screen, reads `/etc/os-release`, which scripts read to
/// tell which system they run on, switches to tty2, restarts consoled with
/// service(8), and powers the machine off from the shell.
fn consoles(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect("spark: Spark v2 is process ")?;
    vm.expect("spark: listening at /system/live/spark/control")?;
    vm.expect(&services_counted()?)?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect("consoled: console of ")?;
    vm.expect("consoled: started /system/commands/nukesh on tty1 as process ")?;
    vm.expect("consoled: 6 consoles; tty1 is shown")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    vm.type_text("echo $((6 * 7)) consoles\n")?;
    vm.expect_screen(&["# echo $((6 * 7)) consoles", "42 consoles"])?;
    // os-release(5): the link in /etc leads to the file the release carries.
    vm.type_text("clear; cat /etc/os-release\n")?;
    vm.expect_screen(&["ID=dukovo", &format!("PRETTY_NAME=\"Dukovo {VERSION}\"")])?;
    // notifyd's notifications on the bottom line (ADR 0212): one for its
    // time, a critical one until a key is pressed, and both in the list.
    vm.expect_anywhere("consoled: showing notifications from notifyd")?;
    vm.type_text("notify-send -t 4000 -a backup 'Backup done' 'All 3 disks'\n")?;
    vm.expect_screen(&["notify-send (backup): Backup done - All 3 disks"])?;
    vm.expect_screen_without("Backup done - All")?;
    vm.type_text("notify-send -u critical 'Disk full'\n")?;
    vm.expect_screen(&["notify-send: Disk full"])?;
    vm.press(&["shift"])?;
    vm.expect_screen_without("notify-send: Disk full")?;
    vm.type_text("notifications\n")?;
    vm.expect_screen(&[
        "  notify-send (backup): Backup done",
        "    All 3 disks",
        "  notify-send [critical]: Disk full",
    ])?;
    vm.press(&["alt-f2"])?;
    vm.expect("consoled: started /system/commands/nukesh on tty2 as process ")?;
    vm.expect_screen(&["(tty2)"])?;
    // The list of every service and consoled's status are more than a
    // screen together, so only consoled's line of the list is kept.
    vm.type_text("clear; service --status-all | grep consoled; service consoled status\n")?;
    vm.expect_screen(&[
        " [ + ]  consoled",
        "consoled - Virtual consoles",
        "Active: active (running)",
    ])?;
    // The German layout (ADR 0149), at once: Y and Z swap places, a dead
    // acute goes on the E after it, and AltGr+Q is @. The line is typed
    // before it takes effect.
    vm.type_text("keymap de; read -r line; printf '%s\\n' \"$line\" | xxd -p\n")?;
    vm.expect("spark: asked consoled to reload")?;
    vm.expect("consoled: the keys type in German (de)")?;
    vm.expect_screen(&["The consoles type in German (de) now."])?;
    vm.press(&["y", "equal", "e", "alt_r-q", "ret"])?;
    vm.expect_screen(&["7ac3a9400a"])?;
    // Its shells end with it, and Spark starts it again, in the layout
    // the setting names; this line has no Y or Z.
    vm.type_text("service consoled restart\n")?;
    vm.expect("spark: asked to restart consoled")?;
    vm.expect("spark: consoled (process ")?;
    vm.expect(" was ended by signal 15")?;
    vm.expect("spark: starting consoled again in ")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect("consoled: the keys type in German (de)")?;
    vm.expect("consoled: 6 consoles; tty1 is shown")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    // `keymap us`, typed on the German layout.
    vm.press(&["k", "e", "z", "m", "a", "p", "spc", "u", "s", "ret"])?;
    vm.expect("consoled: the keys type in English (US) (us)")?;
    vm.type_text("poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    // QEMU ends when the guest enters ACPI's S5.
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// A normal boot with [`HEALTH_DISKS`]: Spark starts diskhealth(8) as a
/// service, after consoled, and it logs each disk's verdict, in the
/// order of their names; at the console, diskhealth shows them in a
/// table, then the attributes of the SATA disk (ADR 0157).
fn disk_health(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect("spark: started diskhealth (/system/commands/diskhealth) as process ")?;
    vm.expect("diskhealth: nvme0n1: PASSED")?;
    vm.expect("diskhealth: sda: PASSED")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    // The sum, so that the needle is not in the typed line.
    vm.type_text("diskhealth; echo \"status $(( $? + 100 ))\"\n")?;
    vm.expect_screen(&[
        "nvme0n1    NVMe  PASSED",
        "sda        SATA  PASSED",
        "vda        -",
        "status 100",
    ])?;
    vm.type_text("clear; diskhealth -a sda nvme0n1 | head -8; diskhealth -a nvme0n1 | tail -14\n")?;
    vm.expect_screen(&["Health: PASSED", "Raw read error rate", "Percentage used:"])?;
    vm.type_text("poweroff\n")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// A normal boot with [`TOOLS_DISKS`]: at the console, lsblk(8),
/// blkid(8) and findmnt(8) name the disks, the partition table, the
/// filesystems and their mounts; fstrim(8) trims the Btrfs (ADR 0158),
/// not the FAT, and iostat(1) shows the Btrfs disk, whose `stat` has
/// counted the discards. Each command names the test's disks, so that the
/// boot stick does not change the columns. The host's `btrfs check` then
/// checks the trimmed disk.
fn storage_tools(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    // The sum, so that the needle is not in the typed line.
    vm.type_text(
        "lsblk -l -o NAME,TYPE,FSTYPE,LABEL,MOUNTPOINTS vda vdb; echo \"status $(( $? + 100 ))\"\n",
    )?;
    vm.expect_screen(&[
        "NAME TYPE FSTYPE LABEL      MOUNTPOINTS",
        "vda1 part vfat   RADIXPART  /volumes/vda1",
        "vdb  disk btrfs  RADIXBTRFS /volumes/vdb",
        "status 100",
    ])?;
    vm.type_text(
        "clear; blkid -s LABEL -s TYPE vda1 vdb; blkid -o value -s PTTYPE vda; blkid -L RADIXBTRFS; echo \"status $(( $? + 101 ))\"\n",
    )?;
    vm.expect_screen(&[
        "/devices/vda1: LABEL=\"RADIXPART\" TYPE=\"vfat\"",
        "/devices/vdb: LABEL=\"RADIXBTRFS\" TYPE=\"btrfs\"",
        "gpt",
        "/devices/vdb",
        "status 101",
    ])?;
    vm.type_text(
        "clear; findmnt -n -o SOURCE,FSTYPE,OPTIONS /volumes/vdb; findmnt -n -o TARGET -S vda1; findmnt -t xfs; echo \"status $(( $? + 102 ))\"\n",
    )?;
    vm.expect_screen(&["/devices/vdb btrfs rw", "/volumes/vda1", "status 103"])?;
    vm.type_text(
        "clear; fstrim -v /volumes/vdb; fstrim /volumes/vda1; echo \"status $(( $? + 104 ))\"\n",
    )?;
    vm.expect_screen(&[
        "/volumes/vdb: ",
        " bytes) trimmed",
        "fstrim: /volumes/vda1: the discard operation is not supported",
        "status 105",
    ])?;
    // replace(8) takes the control right too, as fstrim does: the kernel
    // gets as far as refusing a disk that is mounted.
    vm.type_text(
        "clear; replace start 1 /devices/vda1 /volumes/vdb; echo \"status $(( $? + 105 ))\"\n",
    )?;
    vm.expect_screen(&["replace: /devices/vda1 is mounted", "status 106"])?;
    vm.type_text(
        "clear; iostat -d vdb; set -- $(cat /kernel/block/vdb/stat); echo \"discards $(( ${12} > 0 ))\"\n",
    )?;
    vm.expect_screen(&[
        "Device             tps    kB_read/s    kB_wrtn/s",
        "vdb           ",
        "discards 1",
    ])?;
    vm.type_text("poweroff\n")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// QEMU with [`POWER_AML`] (ADR 0201): the kernel logs the battery, the
/// adapter, the lid and both power buttons; at the console, Linux's
/// `/sys/class/power_supply` and `/proc/acpi/button/lid` show them; the
/// fixed power button still powers off.
fn acpi_power(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    // Said after uACPI's line, before the boot report ends.
    for line in [
        "Power: BAT0: a Li-ion battery of 48000 mWh (50000 mWh new), 75 % charged, discharging",
        "Power: ADP1: an AC adapter, unplugged",
        "Lid: LID0 is open",
        "Power: the ACPI power button and PWRB (through uACPI) asks Spark to power the machine off",
    ] {
        vm.expect_anywhere(line)?;
    }
    vm.expect("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    // `is` between name and value, so that no needle is in a typed line.
    vm.type_text(
        "cd /sys/class/power_supply; for f in BAT0/status BAT0/capacity BAT0/energy_now \
         BAT0/power_now ADP1/type ADP1/online; do echo \"$f is $(cat $f)\"; done\n",
    )?;
    vm.expect_screen(&[
        "BAT0/status is Discharging",
        "BAT0/capacity is 75",
        "BAT0/energy_now is 36000000",
        "BAT0/power_now is 9000000",
        "ADP1/type is Mains",
        "ADP1/online is 0",
    ])?;
    vm.type_text(
        "clear; for f in type technology cycle_count model_name manufacturer serial_number \
         voltage_now capacity_level energy_full energy_full_design; do \
         echo \"$f is $(cat BAT0/$f)\"; done; cat /proc/acpi/button/lid/LID0/state\n",
    )?;
    vm.expect_screen(&[
        "type is Battery",
        "technology is Li-ion",
        "cycle_count is 42",
        "model_name is DUKOVO TEST",
        "manufacturer is Dukovo",
        "serial_number is 0042",
        "voltage_now is 12100000",
        "capacity_level is Normal",
        "energy_full is 48000000",
        "energy_full_design is 50000000",
        "state:      open",
    ])?;
    acpi_power_lid_and_supplies(vm)?;
    acpi_power_backlight(vm)?;
    vm.press_power_button()?;
    vm.expect("spark: the power button was pressed; powering off the machine")?;
    vm.expect("Power: powering off (ACPI S5, through uACPI)")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// The test hook's file, which runs the SSDT method named by what is
/// written to it (`selftest=acpi-method`).
const ACPI_METHOD: &str = "/kernel/test/acpi-method";

/// A shell command that runs the method `name` of [`POWER_AML`]'s test
/// device, which ends once the method has run; the notify it raises is
/// heard a moment later, in the kernel's notify thread.
fn run_method(name: &str) -> String {
    format!("echo -E '\\_SB.TEST.{name}' > {ACPI_METHOD}")
}

/// How a record of an input device reads through hexdump(1): the time in
/// hex, then the kind, the code and the value.
const EVENTS: &str = r#"'2/4 "%x" 1/2 " %u" 1/2 " %u" 1/4 " %d" "\n"'"#;

/// The lid and the supplies' changes of [`acpi_power`], moved by the
/// SSDT's test methods (`LIDC`, `LIDO`, `ACON`, `ACOF`).
///
/// The lid is an input device, `Lid Switch`, found by its name in the
/// input class's state. A reader that opened it before the lid closed
/// reads the switch, then the end of the report, as the lid closes; a
/// second notify that finds it closed still reports nothing; opening it is
/// the next two records, so a reader of four records sees only those.
///
/// `/kernel/supply_changes` moves by two as the adapter goes online: the
/// adapter, and the battery's status, which the kernel finds by reading
/// the battery again on the adapter's notify, as the firmware notifies
/// only the adapter. A battery file read after the notify cannot show that,
/// as it reads `_BST` again once a second has gone. The same when the
/// adapter is pulled, and not at all for a notify that finds it so.
fn acpi_power_lid_and_supplies(vm: &mut Vm) -> Result<(), String> {
    vm.type_text(
        "clear; lid=$(sed -n 's/^device \\([0-9]*\\) .*name=Lid Switch$/\\1/p' \
         /sys/class/input/state); echo \"lid seen $(grep -c 'place=acpi-LID0 .* sw=01 .* \
         name=Lid Switch$' /sys/class/input/state) times, file $(ls /devices/input/$lid | \
         wc -l)\"\n",
    )?;
    vm.expect_screen(&["lid seen 1 times, file 1"])?;
    // The shell holds the reader open on its descriptor 3 while the
    // methods run, then reads what it was sent: no job in the background.
    vm.type_text(&format!(
        "clear; exec 3</devices/input/$lid; {} && {} && {} && echo $((6 * 7)) methods ran; \
         dd bs=16 count=4 status=none <&3 | hexdump -v -e {EVENTS}; exec 3<&-\n",
        run_method("LIDC"),
        run_method("LIDC"),
        run_method("LIDO"),
    ))?;
    // The switch on and the switch off, each with the end of its report.
    vm.expect_screen(&[" 5 0 1", " 5 0 0", "42 methods ran"])?;
    let moved = "for i in 1 2 3 4 5 6 7 8 9 10; do a=$(cat /kernel/supply_changes); \
                 [ $((a - b)) -ge 2 ] && break; sleep 1; done";
    let shown = "echo \"supplies moved by $((a - b))\"; for f in ADP1/online BAT0/status; do \
                 echo \"$f is $(cat /sys/class/power_supply/$f)\"; done";
    for (method, online, status) in [("ACON", 1, "Charging"), ("ACOF", 0, "Discharging")] {
        vm.type_text(&format!(
            "clear; b=$(cat /kernel/supply_changes); {} && {moved}; {shown}\n",
            run_method(method)
        ))?;
        vm.expect_screen(&[
            "supplies moved by 2",
            &format!("ADP1/online is {online}"),
            &format!("BAT0/status is {status}"),
        ])?;
    }
    // The adapter is unplugged already: the notify changes nothing.
    vm.type_text(&format!(
        "clear; b=$(cat /kernel/supply_changes); {} && sleep 2; a=$(cat /kernel/supply_changes); \
         echo \"supplies moved by $((a - b)) again\"\n",
        run_method("ACOF")
    ))?;
    vm.expect_screen(&["supplies moved by 0 again"])
}

/// The backlight of [`POWER_AML`]'s video bus (ADR 1135), whose output
/// device `LCD0` has `_BCL` of ten entries, `_BCM`, and `_BQC` starting at
/// 60: the kernel logs the choice, `/sys/class/backlight/acpi_video0`
/// reads its seven levels (10, 20, 30, 40, 60, 80, 100) as indexes 0 to 6
/// with 60 at index 4, and a level set through `/devices/backlight`
/// shows in `actual_brightness` once the ACPI thread has written it.
/// QEMU's graphics device is not Intel's, so the firmware's backlight is
/// the one chosen.
fn acpi_power_backlight(vm: &mut Vm) -> Result<(), String> {
    for line in [
        "brightness levels, 10 to 100; its _BQC answers the level",
        "Backlight: acpi_video0 (firmware), levels 0 to 6, at 4, as there is no panel PWM, and \
         ACPI video's `_BQC` follows `_BCM`",
    ] {
        vm.expect_anywhere(line)?;
    }
    // `is` between the file and its value, after a word that keeps
    // `brightness` from being a part of `actual_brightness`'s line.
    vm.type_text(
        "clear; cd /sys/class/backlight/acpi_video0; for f in type max_brightness brightness \
         actual_brightness; do echo \"level $f is $(cat $f)\"; done\n",
    )?;
    vm.expect_screen(&[
        "level type is firmware",
        "level max_brightness is 6",
        "level brightness is 4",
        "level actual_brightness is 4",
    ])?;
    // The request returns at once and the kernel writes the level soon
    // after, so the program is followed by a wait for the file to say it.
    vm.type_text(
        "clear; /system/tests/posix/display-test backlight acpi_video0 1; timeout 20 sh -c \
         'until [ \"$(cat actual_brightness)\" = 1 ]; do sleep 0.2; done'; \
         echo \"level now $(cat actual_brightness) and set $(cat brightness)\"\n",
    )?;
    vm.expect_screen(&[
        "backlight: acpi_video0 asked for level 1",
        "display-test: passed",
        "level now 1 and set 1",
    ])?;
    // The test device's BRUP and BRDN raise the notifies 0x86 and 0x87 on
    // `LCD0`, which `Video Bus` says as KEY_BRIGHTNESSUP (225) and
    // KEY_BRIGHTNESSDOWN (224). The program says when it listens.
    vm.type_text(&format!(
        "clear; /system/tests/posix/display-test video-keys 30 > /tmp/video-keys & \
         timeout 20 sh -c 'until grep -qs listening /tmp/video-keys; do sleep 0.2; done'; \
         {}; {}; \
         timeout 20 sh -c 'until grep -qs \"key: -224\" /tmp/video-keys; do sleep 0.2; done'; \
         echo \"keys are $(grep 'video-key:' /tmp/video-keys | tr '\\n' ' ')\"\n",
        run_method("BRUP"),
        run_method("BRDN"),
    ))?;
    vm.expect_screen(&["keys are video-key: +225 video-key: -225 video-key: +224 video-key: -224"])
}

/// QEMU with [`THERMAL_AML`] (ADR 0203): the kernel logs the zone, Linux's
/// `/sys/class/thermal` and sensors(1) show it at the console, and once the console has
/// read its temperature twice it warms 5 °C a read: past its passive trip
/// point, where QEMU's CPUs cannot be slowed, its hot one, and to its
/// critical one, where Spark powers the machine off.
fn acpi_thermal(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect_anywhere(
        "Thermal: TZ00 is at 45 °C; critical at 80 °C; hot at 70 °C; passive at 60 °C; \
         looked at when the firmware says it changed",
    )?;
    vm.expect("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    // `is` between name and value, so that no needle is in a typed line.
    vm.type_text(
        "cd /sys/class/thermal/thermal_zone0; for f in type temp mode policy \
         trip_point_0_type trip_point_0_temp trip_point_1_type trip_point_1_temp \
         trip_point_2_type trip_point_2_temp trip_point_2_hyst; do echo \"$f is $(cat $f)\"; \
         done\n",
    )?;
    vm.expect_screen(&[
        "type is acpitz",
        "temp is 45000",
        "mode is enabled",
        "policy is step_wise",
        "trip_point_0_type is critical",
        "trip_point_0_temp is 80000",
        "trip_point_1_type is hot",
        "trip_point_1_temp is 70000",
        "trip_point_2_type is passive",
        "trip_point_2_temp is 60000",
        "trip_point_2_hyst is 0",
    ])?;
    // The zone as hwmon's `acpitz` shows it, through sensors(1): its
    // sixth read. The console's font has no degree sign.
    vm.type_text("clear; sensors\n")?;
    vm.expect_screen(&[
        "acpitz-acpi-0",
        "Adapter: ACPI interface",
        "temp1:        +45.0",
        "(crit = +80.0",
    ])?;
    // The zone's seventh read: it says it changed, and warms from there, so
    // fast that the machine may be off before a screenshot.
    vm.type_text("clear; cat /sys/class/thermal/thermal_zone0/temp\n")?;
    let slow = "the firmware picks the CPUs' speed, so the kernel cannot slow them";
    for line in [
        format!(
            "Thermal: TZ00 is at 60 °C, at or past its passive trip point, 60 °C: {slow} (1 of 3)"
        ),
        format!(
            "Thermal: TZ00 is at 65 °C, at or past its passive trip point, 60 °C: {slow} (2 of 3)"
        ),
        "Thermal: TZ00 is at 70 °C, at or past its hot trip point, 70 °C".into(),
        format!(
            "Thermal: TZ00 is at 70 °C, at or past its passive trip point, 60 °C: {slow} (3 of 3)"
        ),
        "Thermal: TZ00 is at 80 °C, at or past its critical trip point, 80 °C: powering off".into(),
        "Power: TZ00 is too hot; asking Spark to power the machine off".into(),
        "spark: the power button was pressed; powering off the machine".into(),
        "Power: `spark` asked to power off the machine; syncing the filesystems".into(),
        "Power: powering off (ACPI S5, through uACPI)".into(),
    ] {
        vm.expect(&line)?;
    }
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Spark powers the machine off when the ACPI power button is pressed:
/// heard through uACPI, which then powers off (ADR 0200), or with
/// `aml=off` by the kernel itself (ADR 0142).
fn power_button(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let uacpi = !case.cmdline.split_ascii_whitespace().any(|flag| flag == "aml=off");
    boot_report(vm, case)?;
    // Said before the boot report ends.
    let (button, off) = if uacpi {
        ("the ACPI power button (through uACPI)", "Power: powering off (ACPI S5, through uACPI)")
    } else {
        ("the ACPI power button", "Power: powering off (ACPI S5, sleep types ")
    };
    if !vm.log().contains(&format!("Power: {button} asks Spark to power the machine off")) {
        return Err(format!("the kernel does not say it hears {button}"));
    }
    vm.expect("Boot complete.")?;
    vm.expect("spark: listening at /system/live/spark/control")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect("consoled: 6 consoles; tty1 is shown")?;
    vm.press_power_button()?;
    vm.expect("Power: the power button was pressed")?;
    vm.expect("spark: the power button was pressed; powering off the machine")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect(off)?;
    // QEMU ends when the guest enters ACPI's S5.
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// QEMU's xHCI controller, with the boot stick on its first port, a
/// keyboard on the second, and a hub on the third with a mouse behind it
/// and a second hub with a keyboard behind that. QEMU gives each of its
/// four ports a USB 3 port (1-4) and a USB 2 one (5-8): the stick takes
/// the USB 3 one, the rest the USB 2 ones; its hub is a full-speed one.
/// lsusb(8) at the console lists them and their tree. A tablet is plugged in on the last root port, and another on the first
/// hub, and pulled out again; pulling out the second hub takes its
/// keyboard along. The power button, which halts the controller, ends the
/// test. The controller's thread runs alongside the boot, so what it says
/// at boot is looked for anywhere in the log.
fn usb_devices(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    for line in [
        "USB: bus 1 is the xHCI 1.0 controller at 0000:00:02.0: 8 ports (USB 3 on 1-4, USB 2 on 5-8), 64 device slots, MSI",
        "USB: bus 1 has no Debug Capability, so the console is not on it",
        "USB: 1-1: QEMU USB HARDDRIVE (46f4:0001, QEMU), mass storage, SuperSpeed",
        "USB: 1-6: QEMU USB Keyboard (0627:0001, QEMU), keyboard, high speed",
        "USB: 1-7: QEMU USB Hub (0409:55aa, QEMU), hub, full speed",
        "USB: 1-7: a hub of 8 ports",
        "USB: 1-7.1: QEMU USB Mouse (0627:0001, QEMU), mouse, full speed",
        "USB: 1-7.8: QEMU USB Hub (0409:55aa, QEMU), hub, full speed",
        "USB: 1-7.8.4: QEMU USB Keyboard (0627:0001, QEMU), keyboard, full speed",
    ] {
        vm.expect_anywhere(line)?;
    }
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    // lsusb(8), from /kernel/bus/usb: each device numbered as it was set
    // up, named from usb.ids, else by its own strings; then the tree.
    vm.type_text("lsusb\n")?;
    vm.expect_screen(&[
        "Bus 001 Device 002: ID 46f4:0001 QEMU QEMU USB HARDDRIVE",
        "Bus 001 Device 003: ID 0627:0001 Adomax Technology Co., Ltd QEMU Tablet",
        "Bus 001 Device 004: ID 0409:55aa NEC Corp. Hub",
        "Bus 001 Device 005: ID 0627:0001 Adomax Technology Co., Ltd QEMU Tablet",
        "Bus 001 Device 006: ID 0409:55aa NEC Corp. Hub",
        "Bus 001 Device 007: ID 0627:0001 Adomax Technology Co., Ltd QEMU Tablet",
    ])?;
    vm.type_text("clear; lsusb -t\n")?;
    vm.expect_screen(&[
        "/:  Bus 001.Port 001: Dev 001, Class=root_hub, Driver=xhci_hcd/8p, 5000M",
        "    |__ Port 001: Dev 002, If 0, Class=Mass Storage, Driver=usb-storage, 5000M",
        "    |__ Port 006: Dev 003, If 0, Class=Human Interface Device, Driver=usbhid, 480M",
        "    |__ Port 007: Dev 004, If 0, Class=Hub, Driver=hub/8p, 12M",
        "        |__ Port 001: Dev 005, If 0, Class=Human Interface Device, Driver=usbhid, 12M",
        "        |__ Port 008: Dev 006, If 0, Class=Hub, Driver=hub/8p, 12M",
        "            |__ Port 004: Dev 007, If 0, Class=Human Interface Device, Driver=usbhid, \
         12M",
    ])?;
    vm.monitor("device_add usb-tablet,bus=xhci.0,port=4,id=tablet")?;
    vm.expect("USB: 1-8: QEMU USB Tablet (0627:0001, QEMU), HID, high speed")?;
    vm.monitor("device_del tablet")?;
    vm.expect("USB: 1-8: QEMU USB Tablet was unplugged")?;
    vm.monitor("device_add usb-tablet,bus=xhci.0,port=3.5,id=tablet")?;
    vm.expect("USB: 1-7.5: QEMU USB Tablet (0627:0001, QEMU), HID, full speed")?;
    vm.monitor("device_del tablet")?;
    vm.expect("USB: 1-7.5: QEMU USB Tablet was unplugged")?;
    vm.monitor("device_del hub2")?;
    vm.expect("USB: 1-7.8: QEMU USB Hub was unplugged")?;
    vm.expect("USB: 1-7.8.4: QEMU USB Keyboard was unplugged")?;
    vm.press_power_button()?;
    vm.expect("Power: the power button was pressed")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// The display the USB devices of `usb-input` are bound to.
const VIDEO: &str = "video0";

/// How a line of `/devices/mouse`'s records reads through hexdump(1): the
/// time in hex, then dx, dy, wheel, pan, x, y, buttons and flags.
const MOTIONS: &str = r#"'2/4 "%x" 8/4 " %d" "\n"'"#;

/// A USB keyboard and mouse beside the PS/2 keyboard, on a normal boot.
/// Each USB keyboard's keys go where the PS/2 one's do: the test types on
/// the screen's shell with both. A key held on the USB keyboard repeats,
/// as the kernel repeats it, and stops when the keyboard is pulled out
/// with the key still down. A shell reads `/devices/mouse` a motion at a
/// time, with dd(1) and hexdump(1), while the mouse moves and clicks, and
/// while a tablet plugged in then points. QEMU hands a button to a pointer bound to the
/// display before any other, so the tablet comes after the mouse's
/// clicks. The controller's thread runs alongside the boot, so what it
/// says at boot is looked for anywhere in the log.
fn usb_input(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    for line in [
        "USB: 1-6: interface 0: a keyboard, read into /devices/kbd",
        "USB: 1-7: interface 0: a mouse, read into /devices/mouse",
    ] {
        vm.expect_anywhere(line)?;
    }
    vm.expect("consoled: 6 consoles; tty1 is shown")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    vm.type_on(VIDEO, "echo $((6 * 7)) usb\n")?;
    vm.expect_screen(&["# echo $((6 * 7)) usb", "42 usb"])?;
    vm.type_text("echo $((6 * 8)) ps2\n")?;
    vm.expect_screen(&["# echo $((6 * 8)) ps2", "48 ps2"])?;
    // Held for a second: down, then repeated after 250 ms and every 33 ms,
    // some 20 times; emulated, fewer, but more than ten.
    vm.type_on(VIDEO, "echo ")?;
    vm.keys_on(VIDEO, &["x"], true)?;
    std::thread::sleep(Duration::from_millis(1000));
    vm.keys_on(VIDEO, &["x"], false)?;
    vm.type_on(VIDEO, " held\n")?;
    vm.expect_screen(&["xxxxxxxxxx held"])?;
    // The mouse moves, then its left button goes down and up; a tablet
    // plugged in points at the right edge, halfway down.
    // A subshell opens the device before it says so, and what it says is
    // a product it works out, which the command echoed does not show: a
    // motion made before the device is opened is not read. dd(1) reads
    // one motion at a time, so each shows as it comes. The shell's own
    // descriptors from 3 up are its line editor's.
    let one = format!("dd bs=40 count=1 status=none | hexdump -v -e {MOTIONS}");
    vm.type_text(&format!(
        "(echo $((5 * 8)) opened; for i in 1 2 3 4; do {one}; done) </devices/mouse\n"
    ))?;
    vm.expect_screen(&["40 opened"])?;
    let rel = |axis: &str, value: i32| {
        format!(r#"{{"type":"rel","data":{{"axis":"{axis}","value":{value}}}}}"#)
    };
    let abs = |axis: &str, value: i32| {
        format!(r#"{{"type":"abs","data":{{"axis":"{axis}","value":{value}}}}}"#)
    };
    let button =
        |down: bool| format!(r#"{{"type":"btn","data":{{"down":{down},"button":"left"}}}}"#);
    // Time between them, for the device to report each on its own.
    vm.input_events(VIDEO, &[rel("x", 10), rel("y", -5)])?;
    std::thread::sleep(Duration::from_millis(200));
    vm.input_events(VIDEO, &[button(true)])?;
    std::thread::sleep(Duration::from_millis(200));
    vm.input_events(VIDEO, &[button(false)])?;
    vm.monitor("device_add usb-tablet,bus=xhci.0,port=4,id=tablet,display=video0")?;
    vm.expect("USB: 1-8: interface 0: a tablet, read into /devices/mouse")?;
    vm.input_events(VIDEO, &[abs("x", 0x7fff), abs("y", 0x4000)])?;
    // 0x4000 of QEMU's 0x7fff is 32768 of POSITION_MAX, 65535.
    vm.expect_screen(&[
        " 10 -5 0 0 0 0 0 0",
        " 0 0 0 0 0 0 1 0",
        " 0 0 0 0 0 0 0 0",
        " 0 0 0 0 65535 32768 0 1",
    ])?;
    // Pulled out with a key down: the key goes up, and stops repeating.
    vm.type_on(VIDEO, "echo ")?;
    vm.keys_on(VIDEO, &["y"], true)?;
    std::thread::sleep(Duration::from_millis(500));
    vm.monitor("device_del usbkbd")?;
    vm.expect("USB: 1-6: QEMU USB Keyboard was unplugged")?;
    let count = |vm: &mut Vm| -> Result<usize, String> {
        Ok(vm.screen()?.iter().map(|line| line.matches('y').count()).sum())
    };
    std::thread::sleep(Duration::from_millis(500));
    let before = count(vm)?;
    std::thread::sleep(Duration::from_millis(1000));
    if count(vm)? != before {
        return Err("the key of the keyboard pulled out went on repeating".into());
    }
    vm.type_text(" gone\n")?;
    vm.expect_screen(&["y gone"])?;
    vm.type_text("poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// QEMU's `mce` monitor command fills a bank as a CPU would. A corrected
/// error raises nothing: the kernel's next read of the banks finds it. An
/// uncorrected one with the processor's state corrupt raises #MC and the
/// kernel panics, restarting at once (`panic=0`); the bank keeps the
/// error across the restart, as on real machines, and the next boot finds
/// it. The power button ends the test.
fn machine_check(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    // Said before the boot report ends, with QEMU's 10 banks.
    if !vm.log().contains("Machine check: 10 banks on each CPU, read at boot and every 1 s") {
        return Err("the kernel did not turn machine-check reporting on".into());
    }
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    // CPU 1, bank 2: VAL, EN, MISCV and ADDRV; a level 0 data cache error
    // on a data read.
    vm.monitor("mce 1 2 0x9c00000000000134 0 0x12345000 0x86")?;
    vm.expect(
        "Machine check: CPU 1 bank 2: corrected data read error in the level 0 data cache, \
         address 0x12345000 (status 0x9c00000000000134, misc 0x86)",
    )?;
    // Memory controllers' errors are counted (ADR 0169): a corrected read
    // error on channel 1 of bank 3 from each CPU, and one of bank 4 that
    // names no channel.
    for cpu in [0, 1] {
        vm.monitor(&format!("mce {cpu} 3 0x9c00000000000091 0 0x20000000 0x86"))?;
        vm.expect(&format!(
            "Machine check: CPU {cpu} bank 3: corrected memory read error on channel 1, address \
             0x20000000 (status 0x9c00000000000091, misc 0x86)"
        ))?;
    }
    vm.monitor("mce 0 4 0x9c0000000000009f 0 0x20001000 0x86")?;
    vm.expect(
        "Machine check: CPU 0 bank 4: corrected memory read error, address 0x20001000 (status \
         0x9c0000000000009f, misc 0x86)",
    )?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    vm.type_text(
        "cd /kernel/devices/system/edac/mc/mc0; echo edac $(cat ce_count ce_noinfo_count \
         ue_count dimm1/dimm_ce_count dimm1/dimm_label dimm0/dimm_label) $(ls | wc -l) \
         $(ls -d dimm*)\n",
    )?;
    // dimm0 is QEMU's one memory device in its SMBIOS tables; the bank and
    // channel that had errors come after it.
    vm.expect_screen(&["edac 3 1 0 2 bank 3 channel 1 DIMM 0 8 dimm0 dimm1"])?;
    // CPU 0, bank 1: VAL, UC, EN, ADDRV and PCC, a memory read error, with
    // only MCIP in MCG_STATUS: the interrupted code cannot restart.
    let fatal = "bank 1: uncorrected memory read error, address 0x9876000; the processor's \
                 state is corrupt (status 0xb60000000000009f)";
    vm.monitor("mce 0 1 0xb60000000000009f 0x4 0x9876000 0")?;
    vm.expect("Radix panic on CPU 0")?;
    vm.expect("Machine check (#MC) at 0x")?;
    vm.expect(&format!("{fatal}; the interrupted code cannot restart"))?;
    vm.expect("Crash log: boot 2; the previous boot (1) ended with a kernel panic")?;
    vm.expect(&format!("Machine check: CPU 0 {}", fatal.replacen(':', ", at boot:", 1)))?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.press_power_button()?;
    vm.expect("spark: the power button was pressed; powering off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// The `machine-check-program` test (ADR 0168): memfail
/// (userspace/posix/memfail.c) reads a page of its own in a loop. With
/// the machine stopped where a CPU runs it in user mode, QEMU puts an
/// uncorrected data load error naming that page's physical address in a
/// bank of that CPU, as software error recovery reports one that requires
/// an action (SRAR), and raises #MC. The kernel logs the error, retires
/// the page, takes it out of memfail's memory and sends memfail SIGBUS
/// with BUS_MCEERR_AR; memfail's handler reads the page again, which
/// faults without another machine check, and memfail ends. A memory
/// scrubbing error the CPU went on after (SRAO), polled from its bank, has
/// its page retired too.
fn machine_check_program(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_ahead("spark: started /system/tests/posix/memfail as process ")?;
    vm.expect("memfail: hardware_corrupted: 0 KiB")?;
    let reading = program_line(vm, "memfail: reading ")?;
    let (virt, main) = reading.split_once(" from ").ok_or(format!("memfail: reading {reading}"))?;
    let hex = |text: &str| u64::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok();
    let (page, main) =
        hex(virt).zip(hex(main)).ok_or(format!("memfail: reading {reading}: not two addresses"))?;
    // An SRAO on CPU 0, bank 2: VAL, UC, EN, MISCV, ADDRV and S, a memory
    // scrubbing error, at a physical address valid to the cache line.
    vm.monitor("mce 0 2 0xbd000000000000cf 0x5 0x30000000 0x86")?;
    vm.expect(
        "Machine check: CPU 0 bank 2: uncorrected memory scrubbing error, address 0x30000000; \
         the CPU went on (status 0xbd000000000000cf, misc 0x86)",
    )?;
    let retired = program_line(vm, "Machine check: the page at 0x30000000 ")?;
    if retired != "is out of use for good" && retired != "leaves use for good once freed" {
        return Err(format!("the scrubbed page: {retired}"));
    }
    let cpu = stop_in(vm, case.cpus, main..main + 0x1000)?;
    let gpa = vm.monitor_output(&format!("gva2gpa {page:#x}"), cpu)?;
    let phys = gpa
        .trim()
        .strip_prefix("gpa: ")
        .and_then(hex)
        .ok_or(format!("QEMU's gva2gpa {page:#x}: {}", gpa.trim()))?;
    // VAL, UC, EN, MISCV, ADDRV, S and AR: a data load in the level 0
    // data cache, with EIPV and MCIP: the instruction met it.
    vm.monitor(&format!("mce {cpu} 1 0xbd80000000000134 0x6 {phys:#x} 0x86"))?;
    vm.monitor("cont")?;
    vm.expect(&format!(
        "Machine check: CPU {cpu} bank 1: uncorrected data read error in the level 0 data \
         cache, address {phys:#x}; the code that met it must not go on (status \
         0xbd80000000000134, misc 0x86)"
    ))?;
    vm.expect(&format!("Machine check: the page at {phys:#x} leaves use for good once freed"))?;
    // As memfail prints the page's address.
    let virt = virt.trim();
    vm.expect(&format!("memfail: SIGBUS, code 4, address {virt}, lsb 12"))?;
    vm.expect(&format!("memfail: SIGBUS again, code 4, address {virt}"))?;
    vm.expect("memfail: hardware_corrupted: 8 KiB")?;
    let code = program_line(vm, "(/system/tests/posix/memfail) exited with code ")?;
    if code != "0x0" {
        return Err(format!("memfail exited with code {code}"));
    }
    if vm.log().contains("Radix panic") {
        return Err("the kernel panicked".into());
    }
    vm.expect("spark: nothing more to do; waiting")
}

/// Stops the machine where one of its `cpus` runs code at `pc` in user
/// mode (code selector 0x2b), trying for up to a minute: that CPU.
fn stop_in(vm: &mut Vm, cpus: u32, pc: std::ops::Range<u64>) -> Result<u32, String> {
    for _ in 0..600 {
        vm.monitor("stop")?;
        for cpu in 0..cpus {
            let registers = vm.monitor_output("info registers", cpu)?;
            let rip = registers
                .split_once("RIP=")
                .and_then(|(_, rest)| u64::from_str_radix(rest.get(..16)?, 16).ok());
            if registers.contains("CS =002b") && rip.is_some_and(|rip| pc.contains(&rip)) {
                return Ok(cpu);
            }
        }
        vm.monitor("cont")?;
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("no CPU ran the code at {:#x} in user mode", pc.start))
}

fn watchdog_esb(vm: &mut Vm, case: &Case) -> Result<(), String> {
    watchdog_restarts(vm, case, "the Intel 6300ESB watchdog, with timeouts from 1 to 2082 s")
}

fn watchdog_tco(vm: &mut Vm, case: &Case) -> Result<(), String> {
    watchdog_restarts(vm, case, "the Intel ICH9 TCO timer, with timeouts from 2 to 613 s")
}

/// Spark, asked to stop responding, leaves the watchdog `found` unpetted,
/// and it restarts the machine. With `kdb` on the command line, kdb waits
/// at the end of each boot, and in the first pets the watchdog for twice
/// its timeout, until it is told to continue. The next boot says the
/// watchdog restarted it, Spark pets the watchdog for twice its timeout,
/// and the power button powers off.
fn watchdog_restarts(vm: &mut Vm, case: &Case, found: &str) -> Result<(), String> {
    let name = found.split(", with").next().unwrap_or(found);
    let started =
        format!("Watchdog: `spark` started {name}: the machine restarts unless petted every 12 s");
    let kdb = case.cmdline.starts_with("kdb ");
    for boot in 1..=2 {
        boot_report(vm, case)?;
        // Said before the boot report ends.
        let log = vm.log();
        if !log.contains(&format!("Watchdog: {found}; Spark starts it")) {
            return Err(format!("boot {boot}: the kernel did not find {name}"));
        }
        vm.expect("Boot complete.")?;
        if kdb {
            // kdb stops kmain's CPU; Spark runs on the other.
            vm.expect("kdb on CPU ")?;
        }
        vm.expect(&started)?;
        if boot == 1 {
            vm.expect("spark: not responding, as --test-hang asks, until the watchdog restarts")?;
        } else {
            vm.expect(
                "spark: the watchdog restarted the machine: the last boot stopped responding",
            )?;
        }
        if kdb {
            if boot == 1 {
                std::thread::sleep(Duration::from_secs(24));
                if vm.log().matches("Boot complete.").count() != 1 {
                    return Err("the watchdog restarted the machine while kdb petted it".into());
                }
            }
            vm.kdb("", &[])?;
            vm.send("continue\r")?;
            vm.expect("kdb: continuing")?;
        }
    }
    let restarted =
        format!("Watchdog: {name} restarted the machine: the boot before this one hung");
    if !vm.log().contains(&restarted) {
        return Err(format!(
            "the kernel does not say the watchdog restarted it: no \"{restarted}\""
        ));
    }
    // Petted, it lets the machine run on.
    std::thread::sleep(Duration::from_secs(24));
    let log = vm.log();
    if log.matches("Boot complete.").count() != 2 {
        return Err("the watchdog restarted a machine whose Spark petted it".into());
    }
    if !log.contains("consoled: 6 consoles; tty1 is shown") {
        return Err("the second boot did not start the consoles".into());
    }
    vm.press_power_button()?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

fn mm_stress(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    let log = vm.log();
    for needle in ["ACPI: SRAT: 4 CPUs", "in 2 proximity domains", "ACPI: SLIT", "on 2 NUMA nodes"]
    {
        if !log.contains(needle) {
            return Err(format!("the NUMA topology is not reported: no \"{needle}\""));
        }
    }
    vm.expect("selftest mm-stress: ")?;
    vm.expect(" objects allocated and ")?;
    selftest_passed(vm, "mm-stress")?;
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

fn tlb(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    selftest_passed(vm, "tlb")?;
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

/// QEMU with [`CROSEC_AML`] (ADR 0207): the kernel finds the EC's ACPI
/// device, and the memory map it reads at 0xe00 is the empty bus's.
fn framework_ec(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect_anywhere(
        "EC: the firmware names FRMWC004, but its memory map does not say EC at port 0xe00; \
         it is not used",
    )?;
    vm.expect("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    // consoled's file asks for admin.hardware, so root's shell holds the
    // platform capability: the kernel itself answers that there is no EC,
    // where a shell without it would be told it needs admin.hardware.
    vm.type_text("ectool fanduty 50\n")?;
    vm.expect_screen(&["ectool: the kernel drives no embedded controller"])?;
    vm.type_text("ectool pwmgetnumfans\n")?;
    vm.expect_screen(&["Number of fans = 0"])?;
    vm.type_text("poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

fn smbus(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    // Said after the PCI scan, among the lines the boot report reads past.
    vm.expect_anywhere(
        "SMBus: Intel's controller (8086:2930) at port 0x700 (SMBus I801 adapter at 0700); \
         memory modules' EEPROMs answer at 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57",
    )?;
    // SeaBIOS keeps the SMBIOS entry point in its area (ADR 0231).
    vm.expect_anywhere("DMI: QEMU Standard PC (Q35 + ICH9, 2009), BIOS ")?;
    // The tables' memory device says DDR4, so its module's EEPROM is an
    // EE1004 (ADR 0232).
    vm.expect_anywhere("SMBus: the DDR4 memory modules' SPD EEPROMs (ee1004) at 0x50")?;
    vm.expect("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    // `is` between name and value, so that no needle is in a typed line.
    vm.type_text("echo \"name is $(cat /sys/bus/i2c/devices/i2c-0/name)\"\n")?;
    vm.expect_screen(&["name is SMBus I801 adapter at 0700"])?;
    // Read for the first time: both pages of QEMU's 256-byte EEPROM.
    vm.type_text(
        "d=/sys/bus/i2c/devices/0-0050; echo \"spd is $(cat $d/name), $(wc -c < $d/eeprom) \
         bytes\"\n",
    )?;
    vm.expect_screen(&["spd is ee1004, 512 bytes"])?;
    vm.type_text("clear; hwinfo memory\n")?;
    vm.expect_screen(&[
        "Memory",
        "  DIMM 0:           1 GiB DDR4 SODIMM, 2666 MT/s, Dukovo DK-DDR4-1",
        "  SPD at 0x50:      blank",
    ])?;
    vm.type_text("poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    // QEMU ends when the guest enters ACPI's S5.
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// QEMU's BMC simulator with the sensor data repository and the FRU data
/// of [`cases::ipmi`], which it writes to files in `dir`.
fn ipmi_bmc_device(dir: &Path) -> Result<String, String> {
    let mut device = String::from("ipmi-bmc-sim,id=bmc0");
    for (option, name, bytes) in [
        ("sdrfile", "ipmi.sdr", cases::ipmi::sdr_file()),
        ("frudatafile", "ipmi.fru", cases::ipmi::fru_file()),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        device.push_str(&format!(",{option}={}", qemu::option_value(&path)));
    }
    Ok(device)
}

/// An SMBIOS memory device (type 17, of SMBIOS 2.8's 40 bytes): a 1 GiB
/// DDR4-2666 SO-DIMM in slot `DIMM 0`, made by `Dukovo`, part
/// `DK-DDR4-1`, of QEMU's memory array (handle 1000h).
fn ddr4_device() -> Vec<u8> {
    memory_device(0x1100, "DIMM 0", 1024)
}

/// An SMBIOS memory device (type 17) of DDR4 with this handle and place,
/// `mib` MiB in it: 0 for an empty slot.
fn memory_device(handle: u16, locator: &str, mib: u16) -> Vec<u8> {
    let mut bytes = vec![17, 0x28];
    bytes.extend_from_slice(&handle.to_le_bytes());
    bytes.extend_from_slice(&[0x00, 0x10, 0xfe, 0xff, 64, 0, 64, 0]);
    // The size, the form (SO-DIMM), the set, the locators, the kind (DDR4)
    // and its details (synchronous).
    bytes.extend_from_slice(&mib.to_le_bytes());
    bytes.extend_from_slice(&[0x0d, 0, 1, 0, 0x1a, 0x80, 0]);
    // The speed, the maker, serial number, asset tag and part number, the
    // rank, the extended size, the speed set, and the voltages (1.2 V).
    bytes.extend_from_slice(&2666u16.to_le_bytes());
    bytes.extend_from_slice(&[2, 0, 0, 3, 1, 0, 0, 0, 0]);
    bytes.extend_from_slice(&2666u16.to_le_bytes());
    for _ in 0..3 {
        bytes.extend_from_slice(&1200u16.to_le_bytes());
    }
    for string in [locator, "Dukovo", "DK-DDR4-1"] {
        bytes.extend_from_slice(string.as_bytes());
        bytes.push(0);
    }
    bytes.push(0);
    bytes
}

/// The Serial Port Console Redirection table a BMC's firmware gives
/// (revision 2, 80 bytes): the console is the 16550 at I/O port 0x2F8,
/// COM2's, on ISA interrupt 3, at 57600 baud, 8N1, with no flow control,
/// and not on PCI. QEMU's `-acpitable` takes it whole, header included,
/// so the checksum is made here.
fn spcr_table() -> Vec<u8> {
    let mut table = Vec::with_capacity(80);
    table.extend_from_slice(b"SPCR");
    table.extend_from_slice(&80u32.to_le_bytes());
    // The revision, the checksum, which is filled in below, and the OEM
    // fields as the test tables' SSDTs have them.
    table.extend_from_slice(&[2, 0]);
    table.extend_from_slice(b"DUKOVO");
    table.extend_from_slice(b"SPCR\0\0\0\0");
    table.extend_from_slice(&1u32.to_le_bytes());
    table.extend_from_slice(b"DKVO");
    table.extend_from_slice(&1u32.to_le_bytes());
    // The interface, a full 16550, with its three reserved bytes, and the
    // base address, a Generic Address Structure: I/O space, 8 bits wide,
    // at offset 0, byte accesses.
    table.extend_from_slice(&[0, 0, 0, 0]);
    table.extend_from_slice(&[1, 8, 0, 1]);
    table.extend_from_slice(&0x2F8u64.to_le_bytes());
    // The interrupt type (8259's), its IRQ and its global system interrupt.
    table.extend_from_slice(&[1, 3]);
    table.extend_from_slice(&3u32.to_le_bytes());
    // The speed (code 6 is 57600 baud), the parity, the stop bits, the flow
    // control, the terminal (VT-UTF8) and a reserved byte.
    table.extend_from_slice(&[6, 0, 1, 0, 2, 0]);
    // The PCI device and vendor, which 0xFFFF says there is none of, the
    // bus, device and function, the PCI flags, the segment and the rest.
    table.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0]);
    table.resize(80, 0);
    let sum = table.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
    table[9] = 0u8.wrapping_sub(sum);
    table
}

fn gpio(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect_anywhere("GPIO: AMD's controller \\_SB_.GPIO: 184 pins, interrupt 5 (rising edge)")?;
    vm.expect_anywhere(
        "GPIO: Intel Sunrise Point-LP's controller \\_SB_.GPI0: 152 pins, interrupt 6 (rising edge)",
    )?;
    vm.expect_anywhere("GPIO: the firmware's events on \\_SB_.GPIO: pins 9 (_E09), 42 (_EVT)")?;
    vm.expect_anywhere("GPIO: the firmware's events on \\_SB_.GPI0: pins 53 (_L35)")?;
    selftest_passed(vm, "gpio")?;
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

fn i2c(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect_anywhere(
        "I2C: Intel Sunrise Point's controller \\_SB_.I2C1 is i2c-1: fast mode (400 kHz), \
         64-byte FIFOs, the firmware's counts",
    )?;
    vm.expect_anywhere(
        "I2C: AMD's controller \\_SB_.I2CB is i2c-2: standard mode (100 kHz), 16-byte FIFOs, \
         counts for its 150 MHz clock",
    )?;
    vm.expect_anywhere("I2C: i2c-1 has \\_SB_.I2C1.TPD0 (DUKV0001) at 0x2c, up to 400 kHz")?;
    vm.expect_anywhere("I2C: i2c-2 has \\_SB_.SNSR (DUKV0002) at 0x48, up to 100 kHz")?;
    // The touchpad is found by its _CID and its _DSM read; the memory
    // never answers the read of its HID descriptor (ADR 0235).
    vm.expect_anywhere(
        "I2C-HID: \\_SB_.I2C1.TPD0 on i2c-1 at 0x2c: its HID descriptor at 0x0020 could not \
         be read (the transfer did not end in time); it is not used",
    )?;
    selftest_passed(vm, "i2c")?;
    if vm.log().contains("DUKV0003") {
        return Err("a device that is not there was found on a bus".to_string());
    }
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    // `is` between name and value, so that no needle is in a typed line.
    vm.type_text("echo \"bus is $(cat /sys/bus/i2c/devices/i2c-2/name)\"\n")?;
    vm.expect_screen(&["bus is Synopsys DesignWare I2C adapter"])?;
    vm.type_text("echo \"device is $(cat /sys/bus/i2c/devices/i2c-DUKV0001:00/name)\"\n")?;
    vm.expect_screen(&["device is DUKV0001:00"])?;
    vm.type_text("poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

fn smbios(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    // Said before the scheduler starts, among the lines the boot report
    // reads past.
    vm.expect_anywhere("SMBIOS 3.0.0 present.")?;
    vm.expect_anywhere("DMI: Dukovo Test Machine/Test Board, BIOS ")?;
    vm.expect_anywhere("DMI: Memory slots populated: 1/1")?;
    // QEMU's own memory device is of kind "RAM" (ADR 0232).
    vm.expect_anywhere("SMBus: RAM memory (kind 0x07) has no SPD EEPROM the kernel reads")?;
    vm.expect("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    // `is` between name and value, so that no needle is in a typed line.
    vm.type_text("echo \"product is $(cat /sys/class/dmi/id/product_name)\"\n")?;
    vm.expect_screen(&["product is Test Machine"])?;
    vm.type_text("test -e /sys/class/dmi/id/product_serial || echo \"no serial\" file\n")?;
    vm.expect_screen(&["no serial file"])?;
    // consoled's file asks for admin.hardware, so root's shell holds the
    // platform capability, and hwinfo reads the tables whole.
    vm.type_text("clear; hwinfo -s system board\n")?;
    vm.expect_screen(&[
        "System",
        "  Manufacturer:     Dukovo",
        "  Product:          Test Machine",
        "  Version:          2.0",
        "  Family:           Testers",
        "  SKU:              DK-T1",
        "  Serial number:    DK-0042",
        "Board",
        "  Product:          Test Board",
        "  Serial number:    DB-0042",
    ])?;
    vm.type_text("clear; hwinfo memory\n")?;
    vm.expect_screen(&[
        "Memory",
        "  Installed:        1 GiB in 1 of 1 slots",
        "  DIMM 0:           1 GiB RAM DIMM, 3200 MT/s, QEMU DK-RAM-1",
    ])?;
    vm.type_text("poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

fn msr(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    if vm.kvm {
        selftest_passed(vm, "msr")?;
    } else {
        // QEMU's emulation reads MSRs it does not know as 0, so only KVM,
        // as on CI, makes the read fault.
        vm.expect("selftest msr: skipped; MSR 2FFF_FFFFh, which no processor has, read as 0x0")?;
        vm.expect("Boot complete.")?;
    }
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

fn caps(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("selftest caps: ")?;
    vm.expect(" forgeries and ")?;
    vm.expect(" derivations by 3 other CPUs during a ")?;
    vm.expect(" operations on all CPUs at once in 8 rounds (")?;
    selftest_passed(vm, "caps")?;
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

fn net(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    selftest_passed(vm, "net")?;
    // The card is found during the PCI scan, among lines boot_report
    // reads past.
    let log = vm.log();
    let card = log
        .lines()
        .find_map(|line| line.find("Net: net0 is a virtio network card at ").map(|at| &line[at..]))
        .ok_or("the kernel never found the network card")?;
    let described =
        card.contains(", MAC 52:54:00:12:34:56, 256 receive and 256 transmit slots, MSI-X vector ");
    if !described {
        return Err(format!("the kernel described the card as \"{card}\""));
    }
    // Behind the IOMMU, as ACCESS_PLATFORM lets it be.
    let address = card.split(" at ").nth(1).and_then(|rest| rest.split(',').next());
    let confined = address.map(|address| format!("IOMMU: {address} reaches only what is mapped"));
    let mut needles = vec![
        confined.ok_or("the card's line names no address")?,
        "Net: net0 has the address 10.0.2.15/24, through the router 10.0.2.2".to_string(),
    ];
    needles.extend((1..=4).map(|seq| format!("Net: 10.0.2.2 answered ping {seq} in ")));
    needles.push("selftest net: passed; the router answered 4 pings, the fastest in ".into());
    for needle in &needles {
        if !log.contains(needle.as_str()) {
            return Err(format!("the kernel never said \"{needle}\""));
        }
    }
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

/// The port that the server of the `interfaces` test listens on, and how
/// many clients it answers (userspace/posix/interfaces.c).
const ANSWERS_PORT: u16 = 4000;
const ANSWERS_CLIENTS: usize = 100;

/// Connects the clients of the `interfaces` test's server, one after
/// another, through a port of the host's that QEMU forwards to it. Each
/// says a line that the server leaves unread as it closes, and is to have
/// the server's answer all the same.
fn each_client_has_its_answer(vm: &mut Vm) -> Result<(), String> {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .map_err(|err| format!("no free port: {err}"))?
        .port();
    vm.monitor(&format!("hostfwd_add n0 tcp:127.0.0.1:{port}-:{ANSWERS_PORT}"))?;
    let ask = || {
        let mut server = std::net::TcpStream::connect(("127.0.0.1", port))?;
        server.set_read_timeout(Some(Duration::from_secs(10)))?;
        server.write_all(b"a line that stays unread\n")?;
        let mut answer = Vec::new();
        // A reset after the answer is as good as an end.
        let end = server.read_to_end(&mut answer);
        if answer.is_empty() { end.map(|_| answer) } else { Ok(answer) }
    };
    let answers: Vec<std::io::Result<Vec<u8>>> = (0..ANSWERS_CLIENTS).map(|_| ask()).collect();
    let without: Vec<String> = answers
        .iter()
        .filter(|answer| !answer.as_ref().is_ok_and(|answer| answer == b"answer\n"))
        .map(|answer| format!("{answer:?}"))
        .collect();
    if without.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} of {ANSWERS_CLIENTS} clients had no answer from a server that closed with bytes \
         unread: {}",
        without.len(),
        without.join(", ")
    ))
}

/// The `interfaces` test (userspace/posix/interfaces.c): the card comes
/// up with no address, and ip(8) sets it up with what QEMU's DHCP server
/// offered.
fn interfaces(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_ahead("spark: started /system/tests/posix/interfaces as process ")?;
    if let Some(line) = vm.log().lines().find(|line| line.contains("Net: net0 has the address")) {
        return Err(format!("the card had an address before ip gave it one: {}", line.trim()));
    }
    vm.expect("interfaces: 10.0.2.2 offered 10.0.2.15 to net0, which had no address")?;
    vm.expect("interfaces: a connection from 10.0.2.15 to 10.0.2.100 port 7 echoed what it sent")?;
    vm.expect(&format!("interfaces: a server answers on port {ANSWERS_PORT}"))?;
    each_client_has_its_answer(vm)?;
    let code = program_line(vm, "(/system/tests/posix/interfaces) exited with code ")?;
    let log = vm.log();
    let failed: Vec<&str> =
        log.lines().filter(|line| line.contains("interfaces: FAILED: ")).collect();
    if !failed.is_empty() || !log.contains("interfaces: every check passed") || code != "0x0" {
        return Err(format!("the interfaces test failed ({code}): {}", failed.join("; ")));
    }
    // ip's changes, each as the kernel logs it: the address, the router,
    // the router gone and the address gone.
    let set = |what: &str| log.lines().filter(|line| line.trim_end().ends_with(what)).count();
    for (what, times) in [
        ("Net: net0 is set to 1 address", 2),
        ("Net: net0 is set to 1 address, with a router", 1),
        ("Net: net0 is set to 0 addresses", 1),
    ] {
        if set(what) != times {
            return Err(format!("the kernel logged \"{what}\" {} times, not {times}", set(what)));
        }
    }
    vm.expect("spark: nothing more to do; waiting")
}

/// Spark starts netd (userspace/spark/tests/services/dhcp) and
/// userspace/posix/dhcp.c beside it, on a virtio card with no address
/// (ADR 0191): netd's lease and what it said of it, netd started again
/// going on with the lease, and the settings file's address and DHCP's
/// again; the program checks what the card has at each step.
fn dhcp(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect("spark: 1 services in /system/tests/services/dhcp, 1 enabled")?;
    // netd and the program run at once: their lines are read ahead.
    for line in [
        "netd: net0: asking for an address by DHCP",
        "netd: net0 has 10.0.2.15/24 from 10.0.2.2 for 1 day, router 10.0.2.2, DNS 10.0.2.3",
        "dhcp: netd gave net0 10.0.2.15/24, the router and the DNS server",
        "netd: net0 goes on with its lease of 10.0.2.15/24 from 10.0.2.2",
        "netd: reading /system/settings/network again",
        "dhcp: the settings set net0 up, and DHCP again once they said nothing",
    ] {
        vm.expect_ahead(line)?;
    }
    let code = program_line(vm, "(/system/tests/posix/dhcp) exited with code ")?;
    let log = vm.log();
    let failed: Vec<&str> = log.lines().filter(|line| line.contains("dhcp: FAILED: ")).collect();
    if !failed.is_empty() || !log.contains("dhcp: every check passed") || code != "0x0" {
        return Err(format!("the dhcp test failed ({code}): {}", failed.join("; ")));
    }
    Ok(())
}

/// The `sockets` test (userspace/sockets): its program's steps over lo,
/// through the card and refused, and every network socket's memory back
/// in the kernel's.
fn sockets(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("spark: built the hierarchy of 9 directories and mounted 10 filesystems")?;
    // Both come during the PCI scan, among lines boot_report reads past.
    let log = vm.log();
    for needle in [
        "Net: lo is the loopback interface, at 127.0.0.1/8, 127.0.0.53, ::1 and every card's address",
        "Net: net0 has the address 10.0.2.15/24, through the router 10.0.2.2",
    ] {
        if !log.contains(needle) {
            return Err(format!("no \"{needle}\" in the boot log"));
        }
    }
    vm.expect("sockets: the network capability covers 65536 ports from 0")?;
    vm.expect(
        "sockets: derived one capability to connect out and one to listen on ports 8000-8009",
    )?;
    vm.expect("sockets: tcp: connected from port ")?;
    vm.expect(" to port 7000 over lo, and the connection taken")?;
    vm.expect(&format!("sockets: tcp: {} bytes went one way and came in order", 1 << 20))?;
    vm.expect("sockets: tcp: each end shut down in turn, and each read the end")?;
    vm.expect("sockets: tcp: a socket that does not wait connected, and said when it had")?;
    vm.expect(
        "sockets: pool: 40 connections were made to a socket that took none, then all taken",
    )?;
    vm.expect(
        "sockets: pool: a connection past a backlog of 2 waited, and was made once one was taken",
    )?;
    vm.expect("sockets: udp: datagrams went each way over lo, kept their bounds, and said where they came from")?;
    vm.expect("sockets: rights: each method refused what its capability does not allow")?;
    vm.expect("sockets: ipv6: a socket on [::] took connections from ::1 and from 127.0.0.1")?;
    vm.expect("sockets: ipv6: a datagram went between ports of ::1")?;
    vm.expect("sockets: ipv6: a v6-only socket shared its port with an IPv4 one")?;
    vm.expect(
        "sockets: virtio: a connection to 10.0.2.100 port 7 echoed what went through the card",
    )?;
    let verdict = program_line(vm, "sockets: ")?;
    let log = vm.log();
    let failed: Vec<&str> = log.lines().filter(|line| line.contains("sockets: FAILED: ")).collect();
    if !failed.is_empty() {
        return Err(format!("the sockets program failed: {}", failed.join("; ")));
    }
    if verdict != "every check passed" {
        return Err(format!("the sockets program did not pass: {verdict}"));
    }
    vm.expect("(/system/tests/sockets) exited with code 0x0")?;
    vm.expect("spark: nothing more to do; waiting")?;
    if let Some(line) = vm.log().lines().find(|line| line.contains("memory did not come back")) {
        return Err(format!("the kernel lost a socket's memory: {line}"));
    }
    Ok(())
}

fn stack_overflow(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("selftest stack-overflow: recursing until the stack guard page")?;
    vm.expect("Radix panic on CPU 0")?;
    vm.expect("Double fault (#DF)")?;
    vm.expect("a stack guard page: the kernel stack overflowed")?;
    vm.expect("Backtrace:")?;
    vm.expect("radix::selftest::recurse+0x")?;
    vm.expect_exit(QEMU_EXIT_PANIC)
}

/// Checks a SMEP or SMAP fault: `access` names the access to the test page.
fn user_page_fault(vm: &mut Vm, name: &str, access: &str, why: &str) -> Result<(), String> {
    vm.expect(&format!("selftest {name}: "))?;
    vm.expect("Radix panic on CPU 0")?;
    vm.expect("Page fault (#PF)")?;
    vm.expect(&format!("while {access} 0x40000000: the page does not allow this access"))?;
    vm.expect(why)?;
    vm.expect_exit(QEMU_EXIT_PANIC)
}

fn smep(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    user_page_fault(
        vm,
        "smep",
        "executing",
        "SMEP stopped the kernel from running code in a user page",
    )
}

fn smap(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    user_page_fault(vm, "smap", "reading", "SMAP stopped the kernel from touching a user page")
}

fn page_fault(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("selftest page-fault: touching an unmapped address")?;
    vm.expect("Radix panic on CPU 0")?;
    vm.expect("Page fault (#PF)")?;
    vm.expect("while writing 0xdead0000: the page is not mapped")?;
    vm.expect("Registers:")?;
    vm.expect("cr2 00000000dead0000")?;
    vm.expect("Backtrace:")?;
    vm.expect("self_test_fault")?;
    vm.expect("radix::selftest::fault+0x")?;
    vm.expect("radix_kernel_main+0x")?;
    vm.expect("Press a key to restart")?;
    vm.expect_screen(&[
        "RADIX KERNEL PANIC",
        "Radix panic on CPU 0",
        "Page fault (#PF)",
        "radix::selftest::fault+0x",
        "Recent kernel log:",
        "Press a key to restart",
    ])?;
    // A key on the serial port restarts the machine, which ends QEMU.
    vm.send("\r")?;
    vm.expect_exit(QEMU_EXIT_RESET)
}

fn crash_reboot(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let floor: u64 = if case.memory == "1G" { 64 << 20 } else { 1 << 32 };
    let first = crash_log_place(&reservations(vm)?, floor)?;
    vm.expect("Crash log: boot 1;")?;
    vm.expect("selftest crash-reboot: panicking now")?;
    vm.expect("Radix panic on CPU 0")?;
    vm.expect("selftest crash-reboot: deliberate panic")?;
    // The machine restarts and boots again, and finds the log where it
    // left it. The boot information may differ by a few bytes, as the
    // firmware's memory map can, but not the reservations it is placed by.
    let second = crash_log_place(&reservations(vm)?, floor)?;
    if second != first {
        return Err(format!(
            "the second boot reserved other memory, so its crash log moved from {:#x} to {:#x}",
            first.0, second.0
        ));
    }
    vm.expect("Crash log: boot 2; the previous boot (1) ended with a kernel panic")?;
    vm.expect("| [")?;
    vm.expect("selftest crash-reboot: deliberate panic")?;
    vm.expect("Crash log: the previous boot's dump is kept for dumps(8) (")?;
    vm.expect("selftest crash-reboot: passed")?;
    vm.expect("Boot complete.")?;
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

/// Where the crash log is, given the kernel's `reserved` ranges, after
/// checking that it is where it should go: at the first 2 MiB boundary
/// from `floor` clear of what the kernel reserved before it. The floor is
/// 4 GiB when there is RAM there, otherwise 64 MiB: under BIOS, GRUB loads
/// the boot archive below 64 MiB, and the archive reaches past it.
fn crash_log_place(reserved: &[(u64, u64)], floor: u64) -> Result<(u64, u64), String> {
    // The log's 1 MiB and the crash dumps' (ADR 0483).
    const SIZE: u64 = 2 << 20;
    let (place, before) = reserved.split_last().ok_or("the kernel reserved no crash log")?;
    let mut start = floor;
    while let Some(&(_, end)) = before.iter().find(|&&(s, e)| s < start + SIZE && start <= e) {
        start = (end + 1).next_multiple_of(2 << 20);
    }
    if *place != (start, start + SIZE - 1) {
        return Err(format!("the crash log is at {:#x}, not at {start:#x}", place.0));
    }
    Ok(*place)
}

/// The kernel's list of the memory it reserved at boot, up to the crash
/// log, which is last: each range's start and its last byte.
fn reservations(vm: &mut Vm) -> Result<Vec<(u64, u64)>, String> {
    vm.expect("Memory: reserved by the kernel:")?;
    let from = vm.cursor;
    vm.expect("  crash log")?;
    let hex = |text: &str| u64::from_str_radix(text.strip_prefix("0x")?, 16).ok();
    let log = vm.log();
    log[from..vm.cursor]
        .lines()
        .filter_map(|line| line.split_whitespace().find(|word| word.starts_with("0x")))
        .map(|range| {
            range
                .split_once('-')
                .and_then(|(start, end)| Some((hex(start)?, hex(end)?)))
                .ok_or_else(|| format!("a reserved range reads `{range}`"))
        })
        .collect()
}

fn kdb(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("selftest breakpoint: running a breakpoint instruction")?;
    vm.expect("kdb on CPU 0, breakpoint at ")?;
    vm.expect("kdb> ")?;
    vm.kdb("regs", &["rip", "rflags", "cr3"])?;
    vm.kdb("bt", &["radix::selftest::breakpoint", "radix_kernel_main"])?;
    vm.send("continue\r")?;
    vm.expect("kdb: continuing")?;
    vm.expect("selftest breakpoint: passed")?;
    vm.expect("Boot complete.")?;
    vm.expect("kdb on CPU 0, boot complete")?;
    vm.expect("kdb> ")?;

    let names: Vec<&str> = radix_kdb::COMMANDS.iter().map(|c| c.name).collect();
    vm.kdb("help", &names)?;
    vm.kdb("cpus", &["2 CPUs", "cpu0: APIC ID", "cpu1: APIC ID", "timer interrupts"])?;
    vm.kdb(
        "mem",
        &[
            "Memory map:",
            "usable",
            "Reserved by the kernel:",
            "kernel image",
            "Frame allocator zones:",
            "node 0 DMA32",
            "KASLR: kernel moved by",
            "Paging: W^X holds",
        ],
    )?;
    vm.kdb("heap", &["Heap: ", " objects in use"])?;
    vm.kdb("caps", &["Capabilities: 0 spaces with 0 slots, 0 capabilities to 0 objects"])?;
    vm.kdb("threads", &[" threads (id, name, CPU, state", "kmain", "idle/0", "reaper", "work/1"])?;
    vm.kdb("sched", &["Scheduler: ", "grace periods", "cpu0: ", "cpu1: "])?;
    vm.kdb(
        "domains",
        &["Domains (class, CPU weight", "system", "Out of memory: 0 domains stopped"],
    )?;
    vm.kdb("locks", &["Lock checker: "])?;
    vm.kdb("acpi", &["ACPI: RSDP", "APIC"])?;
    vm.kdb("log 4", &["Boot complete."])?;
    vm.kdb("trace", &["boot.entry", "events shown"])?;
    vm.kdb("regs", &["no saved registers"])?;
    vm.kdb("sym radix_kernel_main", &["radix_kernel_main is at 0x"])?;
    let log = vm.log();
    let address = log
        .rsplit("radix_kernel_main is at 0x")
        .next()
        .and_then(|rest| rest.split_whitespace().next())
        .ok_or("no address in the `sym` answer")?
        .to_string();
    vm.kdb(&format!("sym 0x{address}"), &["is radix_kernel_main"])?;
    vm.kdb(&format!("x 0x{address} 32"), &[&format!("{address:0>16} ")])?;
    vm.kdb("x 0xdead0000 16", &["not mapped"])?;
    vm.kdb("frobnicate", &["unknown command `frobnicate`"])?;
    vm.send("continue\r")?;
    vm.expect("kdb: continuing")?;
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

/// A scheduler self-test: the boot report, `what` in the result, a pass.
fn sched_case(vm: &mut Vm, case: &Case, name: &str, what: &str) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect(&format!("selftest {name}: "))?;
    selftest_passed(vm, name)?;
    if !vm.log().contains(what) {
        return Err(format!("selftest {name} passed, but its report lacks \"{what}\""));
    }
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

fn fpu(vm: &mut Vm, case: &Case) -> Result<(), String> {
    sched_case(vm, case, "fpu", "threads kept their vector registers through ")
}

fn sched_fair(vm: &mut Vm, case: &Case) -> Result<(), String> {
    sched_case(vm, case, "sched-fair", "4 equal threads got ")
}

fn sched_rt(vm: &mut Vm, case: &Case) -> Result<(), String> {
    sched_case(vm, case, "sched-rt", "wake-ups preempt by priority in 200 of 200 rounds")
}

fn sched_pi(vm: &mut Vm, case: &Case) -> Result<(), String> {
    sched_case(vm, case, "sched-pi", "the holder was lent priority 30")
}

fn sched_balance(vm: &mut Vm, case: &Case) -> Result<(), String> {
    sched_case(vm, case, "sched-balance", "threads started on CPU 3 spread ")
}

fn lockdep(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("selftest lockdep: seeding an AB-BA deadlock between spin locks")?;
    vm.expect("Lock checker: possible deadlock: two locks are taken in both orders")?;
    vm.expect("Lock checker:   taking ")?;
    vm.expect("Lock checker:   while holding ")?;
    vm.expect("selftest lockdep: seeding an AB-BA deadlock between mutexes")?;
    vm.expect("Lock checker: possible deadlock: two locks are taken in both orders")?;
    vm.expect("selftest lockdep: seeding a mutex taken under a spin lock")?;
    vm.expect("Lock checker: sleeping where it is not allowed")?;
    selftest_passed(vm, "lockdep")?;
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

fn user(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    selftest_passed(vm, "user")?;
    // The kernel reports each fault as it ends the program that made it.
    let log = vm.log();
    for fault in [
        "(fault) ended: page fault reading 0x0 (not mapped)",
        "(fault) ended: page fault writing ",
        "(fault) ended: page fault executing ",
        "(fault) ended: protection fault",
        "(fault) ended: invalid instruction",
        "(fault) ended: breakpoint",
        "(fault) ended: division error",
    ] {
        if !log.contains(fault) {
            return Err(format!("no fault report \"{fault}\""));
        }
    }
    // The probe's log lines: control characters and bad UTF-8 shown as
    // `?`, and a long line cut at 256 bytes.
    let cut = "]: probe: a line with a tab?and a bell?, cut past 256 bytes ";
    let Some(line) = log.lines().find(|line| line.contains(cut)) else {
        return Err("the probe's line with control characters is missing or unescaped".into());
    };
    let text = line.split_once("]: ").map_or("", |(_, text)| text);
    if text.len() != 256 {
        return Err(format!("the probe's long line is {} bytes, not cut at 256", text.len()));
    }
    if !log.contains("]: probe: bad UTF-8 ?? here") {
        return Err("the probe's line with bad UTF-8 is missing or unescaped".into());
    }
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

fn ipc(vm: &mut Vm, case: &Case) -> Result<(), String> {
    sched_case(vm, case, "ipc", "10 pairs of programs ping-ponged")
}

fn fuzz(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    let passed = selftest_passed(vm, "fuzz");
    let log = vm.log();
    // The fuzzers' lines name the call (and a fuzzer stopped while waiting
    // cannot report through its exit status). Only a line that starts with
    // the marker counts: the fuzzers also log text of their own.
    for (marker, what) in [
        ("fuzz: broken promise", "a failed call returned more than an error"),
        ("fuzz: undocumented error", "a call failed with an error its documentation does not list"),
    ] {
        let starts =
            |line: &&str| line.split_once("]: ").is_some_and(|(_, text)| text.starts_with(marker));
        if let Some(line) = log.lines().find(starts) {
            return Err(format!("{what}: {}", line.trim()));
        }
    }
    passed?;
    if !log.contains("fuzzers got through their calls") {
        return Err("selftest fuzz passed, but its report lacks the fuzzers' count".into());
    }
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

/// A program's line that starts with `start`: the rest of it, once the
/// line has ended.
fn program_line(vm: &mut Vm, start: &str) -> Result<String, String> {
    vm.expect(start)?;
    let from = vm.cursor;
    vm.expect("\n")?;
    Ok(vm.log()[from..vm.cursor].trim().to_string())
}

/// A program's bias from its "moved by 0x..." line: it must put the
/// program, linked at 0, in the image window of radix-startup(2).
fn image_bias(rest: &str, who: &str) -> Result<u64, String> {
    const IMAGE_BASE: u64 = 0x1000_0000_0000;
    const WINDOW: u64 = 0x100_0000_0000;
    let hex = rest.rsplit("0x").next().unwrap_or_default();
    let bias = u64::from_str_radix(hex.trim(), 16).map_err(|_| format!("{who}: bias `{rest}`"))?;
    if !(IMAGE_BASE..IMAGE_BASE + WINDOW).contains(&bias) || bias % 4096 != 0 {
        return Err(format!("{who} was placed at {bias:#x}, outside the image window"));
    }
    Ok(bias)
}

fn spark(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect("Init: the boot archive is ")?;
    vm.expect("Init: /system/commands/spark is process ")?;
    let rest = program_line(vm, "spark: Spark v2 is process ")?;
    let spark = image_bias(&rest, "Spark")?;
    vm.expect("spark: built the hierarchy of 9 directories and mounted 10 filesystems")?;
    // Spark's line and hello's first come in either order: hello may run
    // on another CPU before Spark logs that it started it.
    let from = vm.cursor;
    let number = program_line(vm, "spark: started /system/tests/hello as process ")?;
    vm.cursor = from;
    let args = program_line(vm, "hello: process ")?;
    if args != format!("{number}, arguments: /system/tests/hello one two") {
        return Err(format!("hello got `{args}`, not process {number} with its arguments"));
    }
    let rest = program_line(vm, "hello: placed at a random address, moved by ")?;
    let hello = image_bias(&rest, "hello")?;
    if hello == spark {
        return Err(format!("Spark and hello were both placed at {hello:#x}"));
    }
    vm.expect("hello: the heap holds 1000 numbers summing to 500500 and 458752 bytes of sevens")?;
    vm.expect("hello: goodbye")?;
    vm.expect(&format!("spark: process {number} (/system/tests/hello) exited with code 0x0"))?;
    vm.expect(&format!("spark: reaped process {number}; all of its memory came back"))?;
    vm.expect("spark: nothing more to do; waiting")
}

/// The POSIX test programs of userspace/posix: Spark starts their runner
/// on a pseudo-terminal, which runs each as a job of its own.
fn posix(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_ahead("spark: started /system/tests/posix/run as process ")?;
    vm.expect(", on a pseudo-terminal")?;
    let code = program_line(vm, "(/system/tests/posix/run) exited with code ")?;
    let log = vm.log();
    let failed: Vec<&str> =
        log.lines().filter(|line| line.contains(": FAILED")).map(str::trim).collect();
    if !failed.is_empty() {
        // What the kernel said of a test it ended: the fault, its address
        // and the program counter, which the runner's line does not give.
        let crashes: Vec<&str> = log
            .lines()
            .filter(|line| {
                line.contains("User: ")
                    && (line.contains(" ended: ")
                        || line.contains(" ended by signal ")
                        || line.contains(" has no stack for signal "))
            })
            .map(str::trim)
            .collect();
        let mut report = format!("POSIX tests failed: {}", failed.join("; "));
        if !crashes.is_empty() {
            report.push_str("; the kernel: ");
            report.push_str(&crashes.join("; "));
        }
        return Err(report);
    }
    let summary = log
        .lines()
        .find_map(|line| line.split("posix: ").nth(1).filter(|rest| rest.ends_with("tests passed")))
        .ok_or("the runner never said how many tests passed")?;
    let counts: Vec<&str> = summary.split(' ').collect();
    if counts.len() != 5 || counts[0] != counts[2] || code != "0x0" {
        return Err(format!("the runner said \"{summary}\" and exited with code {code}"));
    }
    vm.expect("spark: nothing more to do; waiting")
}

/// The kernel's lines for a case's disks, up to the end of the boot.
/// The disks are found while the other CPUs start, so their lines come
/// among those `boot_report` checks: looked for anywhere before here.
/// The failure of a boot whose kernel never said a line with `start`,
/// with the last lines it said of disks: a run on CI shows those without
/// the serial log, which only the job's artifacts keep.
fn never_said_of_disks(log: &str, start: &str) -> String {
    const MOST: usize = 16;
    let said: Vec<&str> =
        log.lines().filter_map(|line| line.find("Disk: ").map(|at| &line[at..])).collect();
    let last = &said[said.len().saturating_sub(MOST)..];
    format!("the kernel never said \"{start}...\"; of disks it said: {}", last.join(" | "))
}

fn disks_found(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    let log = vm.log();
    let line_of = |start: &str| {
        log.lines()
            .find_map(|line| line.find(start).map(|at| &line[at..]))
            .ok_or_else(|| never_said_of_disks(&log, start))
    };
    let lanes = case.cpus.clamp(1, 16);
    for n in nvme_controllers(case.disks) {
        let line = line_of(&format!("Disk: nvme{n} is an NVMe 1.4 controller at "))?;
        // QEMU's controller takes shadow doorbells and scatter gather
        // lists.
        let queues = if lanes == 1 {
            ", 1 I/O queue of 63 commands, one MSI-X vector, shadow doorbells, scatter gather \
             lists"
                .to_string()
        } else {
            format!(
                ", {lanes} I/O queues of 63 commands, an MSI-X vector for each of {lanes} CPUs, \
                 shadow doorbells, scatter gather lists"
            )
        };
        if !line.contains(": QEMU NVMe Ctrl, firmware ") || !line.ends_with(&queues) {
            return Err(format!("the kernel described nvme{n} as \"{line}\""));
        }
    }
    let (mut port, mut end) = (0, 0);
    for (disk, name) in case.disks.iter().zip(disk_names(case.disks)) {
        let size = disk_size(disk.kib);
        // A disk of 512-byte sectors says nothing of them.
        let sectors = match disk.sector {
            512 => String::new(),
            size => format!(", {size}-byte sectors"),
        };
        let ro = if disk.read_only { ", read-only" } else { "" };
        let (line, want) = match disk.bus {
            Bus::Virtio => (
                line_of(&format!("Disk: {name} is a virtio block device of {size} at "))?,
                format!(
                    ", {} bytes a block{sectors}{ro}, write cache, discards, MSI-X vector ",
                    disk.sector
                ),
            ),
            Bus::Sata => {
                port += 1;
                (
                    line_of(&format!(
                        "Disk: {name} is a SATA disk of {size} on AHCI port {}: QEMU HARDDISK, ",
                        port - 1
                    ))?,
                    "512 bytes a block, NCQ depth 32, write cache, TRIM".to_string(),
                )
            }
            Bus::Ide => {
                end += 1;
                let channel = if end <= 2 { "primary" } else { "secondary" };
                let unit = if end % 2 == 1 { "master" } else { "slave" };
                (
                    line_of(&format!(
                        "Disk: {name} is an ATA disk of {size} on the IDE {channel} channel at "
                    ))?,
                    format!(", {unit}: QEMU HARDDISK, 512 bytes a block, write cache"),
                )
            }
            // QEMU's card has no 48-bit addresses and no write cache, and
            // does not say whether it spins.
            Bus::IdeCf => {
                end += 1;
                let channel = if end <= 2 { "primary" } else { "secondary" };
                let unit = if end % 2 == 1 { "master" } else { "slave" };
                (
                    line_of(&format!(
                        "Disk: {name} is a CompactFlash card of {size} on the IDE {channel} \
                         channel at "
                    ))?,
                    format!(
                        ", {unit}: QEMU MICRODRIVE, 512 bytes a block, solid state, 28-bit \
                         addresses, by PIO"
                    ),
                )
            }
            Bus::IdeCd => {
                end += 1;
                let channel = if end <= 2 { "primary" } else { "secondary" };
                let unit = if end % 2 == 1 { "master" } else { "slave" };
                (
                    line_of(&format!(
                        "Disk: {name} is a DVD drive on the IDE {channel} channel at "
                    ))?,
                    format!(", {unit}: QEMU DVD-ROM "),
                )
            }
            Bus::Nvme(_) => (
                line_of(&format!("Disk: {name} is an NVMe namespace of {size}: QEMU NVMe Ctrl, "))?,
                format!("{} bytes a block{sectors}{ro}, write cache, deallocates", disk.sector),
            ),
            Bus::Usb(port) => (
                line_of(&format!(
                    "Disk: {name} is a USB disk of {size} on {}: QEMU QEMU HARDDISK ",
                    usb_place(port)
                ))?,
                format!("{} bytes a block{sectors}{ro}, write cache", disk.sector),
            ),
            Bus::Uas(port, lun) => (
                line_of(&format!(
                    "Disk: {name} is a USB disk of {size} on {}: QEMU QEMU HARDDISK ",
                    uas_place(case.disks, port, lun)
                ))?,
                format!(
                    "{} bytes a block{sectors}{ro}, write cache, USB Attached SCSI",
                    disk.sector
                ),
            ),
            // QEMU's cards up to 2 GiB are of standard capacity, and its
            // reader's 52 MHz clock is halved twice for the 25 the card
            // takes.
            Bus::Sd => (
                line_of(&format!(
                    "Disk: {name} is an SD card of {size} in the SD card reader at "
                ))?,
                format!(
                    ", slot 1: QEMU!, High Speed at 26 MHz on a 4-bit bus{}, a version 2.00 \
                     reader{}",
                    if disk.read_only { ", write-protected" } else { "" },
                    if disk.device == SDMA_READER { " moving data by SDMA" } else { "" },
                ),
            ),
            // QEMU's ATAPI drive says it reads DVDs; its SCSI one, which
            // says the same, names itself a CD-ROM.
            Bus::SataCd => {
                port += 1;
                (
                    line_of(&format!("Disk: {name} is a DVD drive on AHCI port {} at ", port - 1))?,
                    ": QEMU DVD-ROM ".to_string(),
                )
            }
            Bus::UsbCd(port) => (
                line_of(&format!("Disk: {name} is a USB optical drive on {}: ", usb_place(port)))?,
                ": QEMU QEMU CD-ROM ".to_string(),
            ),
            Bus::UasCd(port, lun) => (
                line_of(&format!(
                    "Disk: {name} is a USB optical drive on {}: ",
                    uas_place(case.disks, port, lun)
                ))?,
                ", USB Attached SCSI".to_string(),
            ),
            Bus::Scsi(target) if case.qemu.contains(&PVSCSI) => (
                line_of(&format!(
                    "Disk: {name} is a SCSI disk of {size} on the VMware PVSCSI adapter at "
                ))?,
                format!(
                    ", target {target} LUN 0: QEMU QEMU HARDDISK, {} bytes a \
                     block{sectors}{ro}, write cache, MSI",
                    disk.sector
                ),
            ),
            // A volume of the controller's: QEMU's MFI models keep no cache
            // the host flushes.
            Bus::Scsi(target) if case.qemu.contains(&MEGARAID) => (
                line_of(&format!(
                    "Disk: {name} is volume {target} of {size} on the MegaRAID controller at "
                ))?,
                format!(": QEMU QEMU HARDDISK, {} bytes a block{sectors}{ro}, MSI", disk.sector),
            ),
            Bus::Scsi(target) => (
                line_of(&format!(
                    "Disk: {name} is a SCSI disk of {size} on the virtio SCSI adapter at "
                ))?,
                format!(
                    ", target {target} LUN 0: QEMU QEMU HARDDISK, {} bytes a \
                     block{sectors}{ro}, write cache, MSI-X vector ",
                    disk.sector
                ),
            ),
            Bus::Floppy => (
                line_of(&format!("Disk: {name} is a 3.5-inch 1.44 MB floppy drive, drive "))?,
                " of the floppy disk controller".to_string(),
            ),
        };
        // Only a SATA or IDE disk's line says whether it is solid state.
        let says_solid = matches!(disk.bus, Bus::Sata | Bus::Ide) && disk.solid();
        if !line.contains(&want) || line.ends_with(", solid state") != says_solid {
            return Err(format!("the kernel described {name} as \"{line}\""));
        }
        // A disc is read whole, with no partition table looked for. QEMU
        // says a disc of up to a CD's 360,000 blocks is a CD-ROM.
        if disk.optical() {
            let kind = if disk.kib > 720_000 { "dvd-rom" } else { "cd-rom" };
            line_of(&format!("Disk: {name}: a disc of data ({kind}) of {size} "))?;
            continue;
        }
        // A floppy disk is used whole too, with no table looked for.
        if disk.bus == Bus::Floppy {
            let format = if disk.kib == 720 { "720 KB" } else { "1.44 MB" };
            let ro = if disk.read_only { ", write-protected" } else { "" };
            line_of(&format!("Disk: {name}: a {format} disk went in{ro}"))?;
            continue;
        }
        let part = partition_name(&name, 1);
        let size = disk_size(partition_sectors(disk) / 2);
        match disk.table {
            Table::None => {
                line_of(&format!("Disk: {name} has no partition table; it is used whole"))?;
            }
            Table::Mbr => {
                line_of(&format!("Disk: {name} has an MBR with 1 partition"))?;
                line_of(&format!("Disk: {part}: {size} from sector {PARTITION_START}, type 0x0c"))?;
            }
            Table::Gpt => {
                line_of(&format!("Disk: {name} has a GPT with 1 partition"))?;
                line_of(&format!(
                    "Disk: {part}: {size} from sector {PARTITION_START}, GPT \"{GPT_NAME}\""
                ))?;
            }
        }
    }
    let on = |bus: Bus| case.disks.iter().filter(|disk| disk.bus == bus).count();
    let plural =
        |count: usize, what: &str| format!("{count} {what}{}", if count == 1 { "" } else { "s" });
    let mut ide = match on(Bus::Ide) + on(Bus::IdeCf) {
        0 => String::new(),
        count => format!(", {}", plural(count, "IDE disk")),
    };
    if on(Bus::Sd) > 0 {
        ide += &format!(", {}", plural(on(Bus::Sd), "SD card"));
    }
    let scsi = case.disks.iter().filter(|disk| matches!(disk.bus, Bus::Scsi(_))).count();
    if scsi > 0 {
        ide += &format!(", {}", plural(scsi, "SCSI disk"));
    }
    let drives = on(Bus::SataCd) + on(Bus::IdeCd);
    if drives > 0 {
        ide += &format!(", {}", plural(drives, "optical drive"));
    }
    line_of(&format!(
        "; {}, {}, {}{ide}",
        plural(on(Bus::Virtio), "virtio disk"),
        plural(on(Bus::Sata), "SATA disk"),
        plural(nvme_controllers(case.disks).len(), "NVMe controller")
    ))?;
    Ok(())
}

/// The kernel's and Spark's lines for the storage test's disks, up to
/// the start of the program.
fn storage_boot(vm: &mut Vm, case: &Case) -> Result<(), String> {
    volumes_mounted(vm, case)?;
    vm.expect_ahead("spark: started /system/tests/storage as process ")
}

/// The disks found, and Spark mounting each one's filesystem at
/// `/volumes/<name>`, in the order the kernel found them, which is not the
/// case's where their drivers differ.
fn volumes_mounted(vm: &mut Vm, case: &Case) -> Result<(), String> {
    disks_found(vm, case)?;
    // Spark mounts the disks while it builds the hierarchy, to find
    // Dukovo's root among them (ADR 0137).
    for (disk, name) in case.disks.iter().zip(volume_names(case.disks)) {
        let label = disk.label;
        let (kind, said) = disk.kind();
        vm.expect_ahead(&format!(
            "Files: mounted {kind} from {name} on /volumes/{name}, labelled {label}"
        ))?;
        vm.expect_ahead(&format!(
            "spark: mounted the {said} filesystem of {name} at /volumes/{name}"
        ))?;
    }
    vm.expect("spark: built the hierarchy of 9 directories and mounted 10 filesystems")
}

/// The end of the storage program: no failed checks, and exit code 0.
/// Its verdict is read once its whole line has arrived: the serial port
/// may have brought only the start of it when that is first seen.
fn storage_end(vm: &mut Vm, mode: &str) -> Result<(), String> {
    let verdict = program_line(vm, &format!("storage: {mode}: "))?;
    let log = vm.log();
    let failed: Vec<&str> = log.lines().filter(|line| line.contains("storage: FAILED: ")).collect();
    if !failed.is_empty() {
        return Err(format!("the storage program failed: {}", failed.join("; ")));
    }
    if verdict != "every check passed" {
        return Err(format!("the storage program did not pass every check of `{mode}`: {verdict}"));
    }
    vm.expect("(/system/tests/storage) exited with code 0x0")?;
    vm.expect("spark: nothing more to do; waiting")
}

/// A disk's size as the kernel logs it: in the largest binary unit it
/// reaches, with a tenth when it is not a whole number of them.
fn disk_size(kib: u64) -> String {
    let (unit, shift) = if kib >= 1 << 20 { ("GiB", 20) } else { ("MiB", 10) };
    let (whole, tenths) = (kib >> shift, ((kib & ((1 << shift) - 1)) * 10) >> shift);
    if tenths == 0 { format!("{whole} {unit}") } else { format!("{whole}.{tenths} {unit}") }
}

/// The first boot of `btrfs-stress`: torture (userspace/posix/torture.c)
/// has two workers on each volume make random changes for two minutes,
/// all four at once, each checking what it did and syncing it.
fn torture_run(vm: &mut Vm, case: &Case) -> Result<(), String> {
    volumes_mounted(vm, case)?;
    vm.expect_ahead("spark: started /system/tests/posix/torture as process ")?;
    vm.expect("torture: 4 workers making changes for 120 s, seed 0x5eed")?;
    vm.expect("torture: done in ")?;
    torture_end(vm, case, "everything checked and synced")
}

/// The second boot of `btrfs-stress`: torture works out each worker's
/// changes again, checks that the volumes hold what they left, and
/// removes it all.
fn torture_check(vm: &mut Vm, case: &Case) -> Result<(), String> {
    volumes_mounted(vm, case)?;
    vm.expect_ahead("spark: started /system/tests/posix/torture as process ")?;
    torture_end(vm, case, "removed")
}

/// The end of torture: each worker's last line, which ends with `done`,
/// whatever order the workers ended in; no failed checks, and exit code
/// 0.
fn torture_end(vm: &mut Vm, case: &Case, done: &str) -> Result<(), String> {
    let code = program_line(vm, "(/system/tests/posix/torture) exited with code ")?;
    let log = vm.log();
    let failed: Vec<&str> = log.lines().filter(|line| line.contains("torture: FAILED: ")).collect();
    if !failed.is_empty() {
        return Err(format!("torture failed: {}", failed.join("; ")));
    }
    for name in volume_names(case.disks) {
        for worker in 0..2 {
            let start = format!("torture: /volumes/{name}/torture/w{worker}: ");
            if !log.lines().any(|line| line.contains(&start) && line.trim_end().ends_with(done)) {
                return Err(format!("torture's worker did not say \"{start}...{done}\""));
            }
        }
    }
    if code != "0x0" || !log.contains("torture: every check passed") {
        return Err(format!("torture exited with code {code}"));
    }
    vm.expect("spark: nothing more to do; waiting")
}

/// Nothing to do between the boots.
fn nothing_between(_: &Case, _: &[DiskImage]) -> Result<(), String> {
    Ok(())
}

/// The first boot: the program writes its files to every volume.
fn storage_write(vm: &mut Vm, case: &Case) -> Result<(), String> {
    storage_boot(vm, case)?;
    let volumes = volume_names(case.disks);
    let filesystems: Vec<&Disk> = case.disks.iter().filter(|disk| disk.fat != 0).collect();
    for (name, disk) in volumes.iter().zip(&filesystems) {
        let (kind, _) = disk.kind();
        vm.expect(&format!("storage: /volumes/{name}: {kind}, "))?;
        vm.expect(&format!("storage: /volumes/{name}: wrote "))?;
    }
    vm.expect("storage: /tmp: a 10000-byte file written, read back and removed")?;
    vm.expect("storage: /devices: ")?;
    vm.expect(" of them disks; zero, random and null work")?;
    for (name, disk) in volumes.iter().zip(&filesystems) {
        vm.expect(&format!("storage: /kernel/block/{name}/size: "))?;
        let model = match disk.bus {
            Bus::Sata | Bus::Ide => "QEMU HARDDISK",
            Bus::IdeCf => "QEMU MICRODRIVE",
            Bus::Nvme(_) => "QEMU NVMe Ctrl",
            Bus::Usb(_) | Bus::Uas(..) | Bus::Scsi(_) => "QEMU QEMU HARDDISK",
            Bus::Sd => "QEMU!",
            Bus::SataCd | Bus::IdeCd => "QEMU DVD-ROM",
            Bus::UsbCd(_) | Bus::UasCd(..) => "QEMU QEMU CD-ROM",
            // A floppy drive says nothing of itself, as a virtio disk.
            Bus::Virtio | Bus::Floppy => "",
        };
        if disk.table == Table::None && !model.is_empty() {
            vm.expect(&format!("storage: /kernel/block/{name}/device: {model}, serial "))?;
        }
        if disk.table != Table::None {
            vm.expect(&format!(
                "storage: /kernel/block/{name}: partition 1 from sector {PARTITION_START}"
            ))?;
        }
    }
    vm.expect(&format!("storage: /kernel/version: Radix {VERSION} ({RELEASE} {VERSION})"))?;
    vm.expect("storage: /kernel/bus/pci/devices: ")?;
    let cpus = if case.cpus > 1 { format!("0-{}", case.cpus - 1) } else { "0".into() };
    vm.expect(&format!(
        "storage: /kernel/devices/system/cpu: possible {cpus}, present {cpus}, online {cpus}"
    ))?;
    // QEMU's CPUs pick no speed of their own, even under KVM.
    vm.expect("storage: /kernel/devices/system/cpu/cpufreq: 0 policies")?;
    vm.expect("storage: /processes lists ")?;
    vm.expect("1 spark (running)")?;
    vm.expect("storage (running)")?;
    // Spark's eleven, and the volumes.
    let fat = filesystems.iter().filter(|disk| disk.kind().0 == "fat").count();
    vm.expect(&format!(
        "storage: /processes/mounts lists {} mounts, {fat} of them FAT",
        11 + volumes.len()
    ))?;
    vm.expect("storage: /processes/meminfo: ")?;
    storage_end(vm, "write")
}

/// Between the boots: the host reads what the program wrote, with
/// mtools from a FAT disk, to which it then writes a file of its own,
/// from beside the disks in out/test (not the shared temporary directory,
/// where another user could put a link in its place); from an exFAT disk
/// with The Sleuth Kit; from a Btrfs disk with Linux's `btrfs restore`,
/// whose file of the host's `mkfs.btrfs` put there; and from an ext4 disk
/// with `debugfs`, whose file `mkfs.ext4` put there.
fn storage_host(case: &Case, disks: &[DiskImage]) -> Result<(), String> {
    let Some(first) = disks.first() else { return Err("the case has no disks".into()) };
    let source = first.path.with_file_name("storage-from-host.txt");
    std::fs::write(&source, STORAGE_FROM_HOST)
        .map_err(|err| format!("writing {}: {err}", source.display()))?;
    let filesystems = case.disks.iter().filter(|disk| disk.fat != 0);
    let result = disks.iter().zip(filesystems).zip(volume_names(case.disks)).try_for_each(
        |((disk, made), name)| {
            if made.btrfs() {
                btrfs_written(disk, &name)
            } else if made.exfat() {
                exfat_written(disk, &name)
            } else if made.ext4() {
                ext4_written(disk, &name)
            } else if made.ntfs() {
                phase11::ntfs_written(disk, &name, &source)
            } else {
                fat_written(disk, &name, &source)
            }
        },
    );
    let _ = std::fs::remove_file(&source);
    result
}

/// [`storage_host`] for a FAT disk.
fn fat_written(disk: &DiskImage, name: &str, source: &Path) -> Result<(), String> {
    let image = mtools_image(disk);
    let read = |path: &str| {
        host_tool(std::process::Command::new("mtype").args(["-i", &image, &format!("::/{path}")]))
    };
    let listing =
        host_tool(std::process::Command::new("mdir").args(["-i", &image, "-b", "::/many"]))?;
    // FAT names match without regard to case.
    let txt =
        |line: &&str| Path::new(line).extension().is_some_and(|e| e.eq_ignore_ascii_case("txt"));
    let many = String::from_utf8_lossy(&listing).lines().filter(txt).count();
    storage_written(&image, name, &read, many)?;
    let to = format!("::/{STORAGE_FROM_HOST_NAME}");
    host_tool(std::process::Command::new("mcopy").args(["-i", &image]).arg(source).arg(to))?;
    Ok(())
}

/// [`storage_host`] for an exFAT disk: its files as The Sleuth Kit, an
/// exFAT reader of its own, reads them (`fls` lists them and `icat`
/// copies each out), and none of those the program renamed or removed.
/// The host writes no file of its own there: no tool on Linux writes to
/// exFAT without mounting it, which takes the administrator.
fn exfat_written(disk: &DiskImage, name: &str) -> Result<(), String> {
    let image = disk.path.display().to_string();
    let mut fls = std::process::Command::new("fls");
    fls.args(["-r", "-p", "-u", "-F", "-f", "exfat"]).arg(&disk.path);
    let listing = String::from_utf8_lossy(&host_tool(&mut fls)?).into_owned();
    // `r/r 323:\tnotes/final.txt`: the entry's number, then its path.
    let files: BTreeMap<&str, &str> = listing
        .lines()
        .filter_map(|line| {
            let (number, path) = line.split_once(":\t")?;
            Some((path, number.rsplit(' ').next()?))
        })
        .collect();
    let read = |path: &str| {
        let number =
            files.get(path).ok_or_else(|| format!("{image}: The Sleuth Kit finds no {path}"))?;
        host_tool(
            std::process::Command::new("icat").args(["-f", "exfat"]).arg(&disk.path).arg(number),
        )
    };
    let many = files
        .keys()
        .filter(|path| {
            path.strip_prefix("many/")
                .is_some_and(|name| Path::new(name).extension() == Some("txt".as_ref()))
        })
        .count();
    storage_written(&image, name, &read, many)?;
    for gone in ["draft.txt", "scratch.txt"] {
        if files.contains_key(gone) {
            return Err(format!("{image}: {gone} is still there"));
        }
    }
    Ok(())
}

/// [`storage_host`] for an ext4 disk: its files as `debugfs` copies them
/// out, the host's file too, and none of those the program renamed or
/// removed.
fn ext4_written(disk: &DiskImage, name: &str) -> Result<(), String> {
    let restored = ext4_dump(disk)?;
    let image = disk.path.display().to_string();
    let read = |path: &str| {
        std::fs::read(restored.join(path))
            .map_err(|err| format!("{image}: {path}, as debugfs copies it out: {err}"))
    };
    let result = (|| {
        let many = std::fs::read_dir(restored.join("many"))
            .map_err(|err| format!("{image}: many/: {err}"))?
            .filter(|entry| {
                entry
                    .as_ref()
                    .is_ok_and(|e| Path::new(&e.file_name()).extension() == Some("txt".as_ref()))
            })
            .count();
        storage_written(&image, name, &read, many)?;
        if read(STORAGE_FROM_HOST_NAME)? != STORAGE_FROM_HOST {
            return Err(format!("{image}: the host's file is not as mkfs.ext4 wrote it"));
        }
        for gone in ["draft.txt", "scratch.txt"] {
            if restored.join(gone).exists() {
                return Err(format!("{image}: {gone} is still there"));
            }
        }
        storage_access(&image, &ext4_access(disk)?)
    })();
    let _ = std::fs::remove_dir_all(&restored);
    result
}

/// The mode, owner and group of each file the storage program gives one
/// (ADR 0213), as Linux's tools read them, and as the program set them:
/// its set-user-ID bit gone after the chown, and the set-group-ID
/// directory's group on what is made in it.
const STORAGE_ACCESS: [(&str, u32, u32, u32); 5] = [
    ("hello.txt", 0o644, 0, 0),
    ("notes/final.txt", 0o640, 1000, 100),
    ("cut.txt", 0o755, 1000, 0),
    ("many", 0o2755, 0, 100),
    ("many/file-07.txt", 0o644, 0, 100),
];

/// Checks that `found` has each of [`STORAGE_ACCESS`]'s files with its
/// mode, owner and group; `image` names the disk.
fn storage_access(image: &str, found: &BTreeMap<String, (u32, u32, u32)>) -> Result<(), String> {
    for (path, mode, owner, group) in STORAGE_ACCESS {
        match found.get(path) {
            Some(&got) if got == (mode, owner, group) => {}
            Some((m, o, g)) => {
                return Err(format!(
                    "{image}: {path} has mode {m:o}, owner {o} and group {g}, not {mode:o}, \
                     {owner} and {group}"
                ));
            }
            None => return Err(format!("{image}: Linux's tools find no {path}")),
        }
    }
    Ok(())
}

/// The permission bits, owner and group of each of [`STORAGE_ACCESS`]'s
/// files on an ext4 disk, as `debugfs`'s `stat` reads them once its
/// journal is replayed: `Mode:  0640` and `User:  1000   Group:   100`.
fn ext4_access(disk: &DiskImage) -> Result<BTreeMap<String, (u32, u32, u32)>, String> {
    let replayed = ext4_replayed(disk)?;
    let result = STORAGE_ACCESS
        .iter()
        .map(|&(path, ..)| {
            let mut debugfs = std::process::Command::new(fat_tool("debugfs"));
            debugfs.arg("-R").arg(format!("stat /{path}")).arg(&replayed);
            let said = host_tool(debugfs.stdin(Stdio::null()))?;
            let said = String::from_utf8_lossy(&said);
            let words: Vec<&str> = said.split_whitespace().collect();
            let after = |label: &str, radix: u32| {
                let at = words.iter().position(|word| *word == label)?;
                u32::from_str_radix(words.get(at + 1)?, radix).ok()
            };
            match (after("Mode:", 8), after("User:", 10), after("Group:", 10)) {
                (Some(mode), Some(owner), Some(group)) => {
                    Ok((path.to_string(), (mode, owner, group)))
                }
                _ => Err(format!("{}: debugfs's stat of {path} says {said}", disk.path.display())),
            }
        })
        .collect();
    let _ = std::fs::remove_file(&replayed);
    result
}

/// The permission bits, owner and group of the files on a Btrfs disk's
/// top subvolume, by name (a path for [`STORAGE_ACCESS`]'s), as `btrfs
/// inspect-internal dump-tree` prints its inode items and their names:
/// `key (258 INODE_ITEM 0)`, then `... mode 100640 links 1 uid 1000 gid
/// 100 ...`, and `key (258 INODE_REF 257)`, then `... name: final.txt`.
fn btrfs_access(disk: &DiskImage) -> Result<BTreeMap<String, (u32, u32, u32)>, String> {
    let tool = disk.btrfs.as_ref().ok_or("a Btrfs disk was made without the btrfs tool")?;
    let mut cmd = std::process::Command::new(tool);
    cmd.args(["inspect-internal", "dump-tree", "-t", "fs"]).arg(&disk.path);
    let dump = host_tool(cmd.stdin(Stdio::null()))?;
    let dump = String::from_utf8_lossy(&dump);
    let mut inodes: BTreeMap<u64, (u32, u32, u32)> = BTreeMap::new();
    let mut names: BTreeMap<String, u64> = BTreeMap::new();
    let mut key: Option<(u64, &str)> = None;
    for line in dump.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if let Some(at) = words.iter().position(|word| *word == "key") {
            let number = words.get(at + 1).and_then(|w| w.trim_start_matches('(').parse().ok());
            key = number.zip(words.get(at + 2).copied());
            continue;
        }
        let after = |label: &str, radix: u32| {
            let at = words.iter().position(|word| *word == label)?;
            u32::from_str_radix(words.get(at + 1)?, radix).ok()
        };
        match key {
            Some((ino, "INODE_ITEM")) => {
                if let (Some(mode), Some(uid), Some(gid)) =
                    (after("mode", 8), after("uid", 10), after("gid", 10))
                {
                    inodes.insert(ino, (mode & 0o7777, uid, gid));
                }
            }
            Some((ino, "INODE_REF")) => {
                if let Some(at) = line.find("name: ") {
                    names.insert(line[at + 6..].to_string(), ino);
                }
            }
            _ => {}
        }
    }
    // Each of the program's files by its last name, which is unique.
    Ok(STORAGE_ACCESS
        .iter()
        .filter_map(|&(path, ..)| {
            let name = path.rsplit('/').next()?;
            Some((path.to_string(), *inodes.get(names.get(name)?)?))
        })
        .collect())
}

/// [`storage_host`] for a Btrfs disk: its files as `btrfs restore` copies
/// them out, `grow.bin` and the host's file too, and none of those the
/// program renamed or removed.
fn btrfs_written(disk: &DiskImage, name: &str) -> Result<(), String> {
    let restored = btrfs_restore(disk)?;
    let image = disk.path.display().to_string();
    let read = |path: &str| {
        std::fs::read(restored.join(path))
            .map_err(|err| format!("{image}: {path}, as btrfs restore copies it out: {err}"))
    };
    let result = (|| {
        let many = std::fs::read_dir(restored.join("many"))
            .map_err(|err| format!("{image}: many/: {err}"))?
            .filter(|entry| {
                entry
                    .as_ref()
                    .is_ok_and(|e| Path::new(&e.file_name()).extension() == Some("txt".as_ref()))
            })
            .count();
        storage_written(&image, name, &read, many)?;
        let grow: Vec<u8> =
            (0..STORAGE_GROW).map(|at| storage_big_byte(at).wrapping_add(1)).collect();
        if read("grow.bin")? != grow {
            return Err(format!(
                "{image}: grow.bin as btrfs restore copies it out is not as written"
            ));
        }
        let words: Vec<u8> = (0..STORAGE_WORDS).map(storage_words_byte).collect();
        if read("words.txt")? != words {
            return Err(format!(
                "{image}: words.txt as btrfs restore copies it out is not as written"
            ));
        }
        if read(STORAGE_FROM_HOST_NAME)? != STORAGE_FROM_HOST {
            return Err(format!("{image}: the host's file is not as mkfs.btrfs wrote it"));
        }
        // The second name of hello.txt (`btrfs check` counts its names).
        if read("notes/hello-again.txt")? != STORAGE_HELLO {
            return Err(format!("{image}: hello.txt's second name is not as written"));
        }
        if btrfs_zstd(disk)? != (name == BTRFS_COMPRESSED) {
            return Err(format!(
                "{image}: the superblock's zstd feature is not set if and only if Spark had \
                 the disk compress"
            ));
        }
        for gone in ["draft.txt", "scratch.txt"] {
            if restored.join(gone).exists() {
                return Err(format!("{image}: {gone} is still there"));
            }
        }
        storage_access(&image, &btrfs_access(disk)?)
    })();
    let _ = std::fs::remove_dir_all(&restored);
    result
}

/// Checks what the storage program's `write` wrote to volume `name`, as
/// `read` reads a file of it on the host, with `many` text files in its
/// `many/`; `image` names the disk.
fn storage_written(
    image: &str,
    name: &str,
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    many: usize,
) -> Result<(), String> {
    let same = |path: &str, want: &[u8]| -> Result<(), String> {
        let got = read(path)?;
        if got != want {
            return Err(format!(
                "{image}: {path} holds {} bytes on the host, not the {} written",
                got.len(),
                want.len()
            ));
        }
        Ok(())
    };
    same("hello.txt", STORAGE_HELLO)?;
    same(&format!("notes/{STORAGE_LONG_NAME}"), format!("Saved on {name}.\n").as_bytes())?;
    same("notes/final.txt", b"final\n")?;
    same("log.txt", b"one\ntwo\n")?;
    same("cut.txt", &[b'x'; 1000])?;
    let big = read("big.bin")?;
    let want: Vec<u8> = (0..STORAGE_BIG).map(storage_big_byte).collect();
    if big != want {
        let at =
            big.iter().zip(&want).position(|(a, b)| a != b).unwrap_or(big.len().min(want.len()));
        return Err(format!("{image}: big.bin as the host reads it differs at byte {at}"));
    }
    if many != STORAGE_MANY {
        return Err(format!("{image}: the host finds {many} files in many/, not {STORAGE_MANY}"));
    }
    Ok(())
}

/// Whether a Btrfs disk's superblock has the `COMPRESS_ZSTD` feature,
/// which Radix sets at its first extent compressed with zstd.
fn btrfs_zstd(disk: &DiskImage) -> Result<bool, String> {
    let mut features = [0; 8];
    std::fs::File::open(&disk.path)
        .and_then(|file| {
            std::os::unix::fs::FileExt::read_exact_at(&file, &mut features, 0x10000 + 0xbc)
        })
        .map_err(|err| format!("reading the superblock of {}: {err}", disk.path.display()))?;
    Ok(u64::from_le_bytes(features) & 1 << 4 != 0)
}

/// The byte at `offset` of the program's `words.txt`: lines of 64 bytes,
/// each its number in eight digits and [`STORAGE_WORDS_LINE`].
fn storage_words_byte(offset: usize) -> u8 {
    let (line, at) = (offset / 64, offset % 64);
    match at.checked_sub(8) {
        Some(at) => STORAGE_WORDS_LINE[at],
        None => b'0' + (line / 10usize.pow(7 - at as u32) % 10) as u8,
    }
}

/// The byte at `offset` of the program's `big.bin`, and of a raw test
/// disk before its test.
fn storage_big_byte(offset: usize) -> u8 {
    (offset as u32).wrapping_mul(2_654_435_761).wrapping_add((offset / 4096) as u32).to_le_bytes()
        [3]
}

/// The second boot: the program reads every file back.
fn storage_check(vm: &mut Vm, case: &Case) -> Result<(), String> {
    storage_boot(vm, case)?;
    for name in volume_names(case.disks) {
        vm.expect(&format!("storage: /volumes/{name}: "))?;
        vm.expect(" files read back after the reboot, every byte as written")?;
    }
    vm.expect("storage: /processes lists ")?;
    storage_end(vm, "check")
}

/// The second boot of `storage-usb`: the storage test's check, then the
/// first stick is pulled out, its filesystem still mounted, and plugged
/// in again: it goes, with its name, and comes back under the same name,
/// the lowest free.
fn storage_usb_check(vm: &mut Vm, case: &Case) -> Result<(), String> {
    storage_check(vm, case)?;
    let (disk, name) = (&case.disks[0], &disk_names(case.disks)[0]);
    let Bus::Usb(port) = disk.bus else { return Err("the first disk is not a USB one".into()) };
    let place = usb_place(port);
    vm.monitor("device_del stick0")?;
    vm.expect(&format!("USB: {place}: QEMU USB HARDDRIVE was unplugged"))?;
    vm.expect(&format!("Disk: {name} is gone with its USB device"))?;
    let file = vm.dir().join(format!("{}-disk0.img", case.name));
    vm.add_disk_file("again", &file)?;
    vm.monitor(&format!("device_add usb-storage,drive=again,bus=xhci.0,port={port},id=again"))?;
    vm.expect(&format!(
        "Disk: {name} is a USB disk of {} on {place}: QEMU QEMU HARDDISK ",
        disk_size(disk.kib)
    ))?;
    vm.expect(&format!("Disk: {name} has no partition table; it is used whole"))?;
    Ok(())
}

/// The second boot of `storage-uas`: the storage test's check, then the
/// device with two logical units is pulled out, their filesystems still
/// mounted: both disks go.
fn storage_uas_check(vm: &mut Vm, case: &Case) -> Result<(), String> {
    storage_check(vm, case)?;
    let Bus::Uas(port, _) = case.disks[0].bus else {
        return Err("the first disk is not a UAS one".into());
    };
    let names = disk_names(case.disks);
    vm.monitor(&format!("device_del uas{port}"))?;
    vm.expect(&format!("USB: 1-{port}: USB Attached SCSI HBA was unplugged"))?;
    for (disk, name) in case.disks.iter().zip(&names) {
        if matches!(disk.bus, Bus::Uas(p, _) if p == port) {
            vm.expect(&format!("Disk: {name} is gone with its USB device"))?;
        }
    }
    Ok(())
}

/// The `volumes` test: volumed(8) takes the stick Spark mounted at boot
/// as done; pulled out, its volume is unmounted, and plugged in again it
/// is mounted at its label, where volumetest (userspace/posix/volumetest.c)
/// writes a file and ejects it with eject(1). The host reads the file
/// back from the stick's image once it is pulled out again.
fn volumes(vm: &mut Vm, case: &Case) -> Result<(), String> {
    disks_found(vm, case)?;
    let (disk, name) = (&case.disks[0], &disk_names(case.disks)[0]);
    let Bus::Usb(port) = disk.bus else { return Err("the disk is not a USB one".into()) };
    let (place, label) = (usb_place(port), disk.label);
    vm.expect(&format!("spark: mounted the FAT filesystem of {name} at /volumes/{name}"))?;
    // The program may start waiting before volumed has looked.
    let waiting = format!("volumetest: waiting for /volumes/{label}");
    vm.expect("volumed: watching for volumes; ")?;
    if !vm.log().contains(&waiting) {
        vm.expect(&waiting)?;
    }
    vm.monitor("device_del stick0")?;
    vm.expect(&format!("USB: {place}: QEMU USB HARDDRIVE was unplugged"))?;
    vm.expect(&format!("volumed: {name} is gone; unmounted /volumes/{name}"))?;
    let file = vm.dir().join(format!("{}-disk0.img", case.name));
    vm.add_disk_file("again", &file)?;
    vm.monitor(&format!("device_add usb-storage,drive=again,bus=xhci.0,port={port},id=again"))?;
    // The program writes as soon as the volume is there, which may be
    // before volumed's own line about it reaches the log.
    vm.expect_ahead(&format!("volumed: mounted the FAT filesystem of {name} at /volumes/{label}"))?;
    vm.expect(&format!("volumetest: wrote /volumes/{label}/ejected.txt"))?;
    vm.expect(&format!("volumetest: ejected /volumes/{label}"))?;
    vm.expect("volumetest: every check passed")?;
    let code = program_line(vm, "(/system/tests/posix/volumetest) exited with code ")?;
    if code != "0x0" {
        return Err(format!("volumetest exited with code {code}"));
    }
    vm.monitor("device_del again")?;
    vm.expect(&format!("USB: {place}: QEMU USB HARDDRIVE was unplugged"))?;
    vm.expect(&format!("Disk: {name} is gone with its USB device"))?;
    let image = file.display().to_string();
    let read =
        host_tool(std::process::Command::new("mtype").args(["-i", &image, "::/ejected.txt"]))?;
    if read != VOLUME_TEXT {
        return Err(format!(
            "the stick's ejected.txt holds {:?}, not what was written",
            String::from_utf8_lossy(&read)
        ));
    }
    Ok(())
}

/// The `disk-raw` test: the program reads, writes and discards each disk
/// raw, and asks it Linux's block requests; the host then checks its
/// bytes ([`raw_check`]).
fn disk_raw(vm: &mut Vm, case: &Case) -> Result<(), String> {
    disks_found(vm, case)?;
    vm.expect_ahead("spark: started /system/tests/storage as process ")?;
    for (disk, name) in case.disks.iter().zip(disk_names(case.disks)) {
        let (rotational, sector) = (u8::from(!disk.solid()), disk.sector);
        vm.expect(&format!(
            "storage: /devices/{name}: {} bytes, {} sectors of {sector} bytes, physical blocks of \
             {sector}, minimum and optimal I/O {sector} and 0, alignment 0, read-only 0, \
             rotational {rotational}, discarded sectors read as zeros 0",
            disk.kib * 1024,
            disk.kib * 2
        ))?;
        vm.expect(&format!(
            "storage: /devices/{name}: raw reads at odd offsets read what it holds"
        ))?;
        vm.expect(&format!("storage: /devices/{name}: raw writes at odd offsets read back"))?;
        vm.expect(&format!(
            "storage: /devices/{name}: raw transfers straight between the disk and anonymous memory"
        ))?;
        vm.expect(&format!("storage: /devices/{name}: discards, flushes and refusals work"))?;
    }
    storage_end(vm, "raw")
}

/// The `iommu` test (ADR 0164, 0166): the `disk-raw` checks, every
/// disk's and the boot stick's DMA and interrupts going through QEMU's
/// VT-d unit, then what the kernel said of the unit and of the edu
/// device's self-test, whose two copies to a page it was not given the
/// unit stopped, as it did the interrupt edu raised with another
/// function's message. The power button's interrupt, through the I/O
/// APIC's entry, powers the machine off.
fn iommu(vm: &mut Vm, case: &Case) -> Result<(), String> {
    disk_raw(vm, case)?;
    let log = vm.log();
    let unit = log
        .lines()
        .find_map(|line| line.find("IOMMU: VT-d ").map(|at| &line[at..]))
        .ok_or("the kernel never said it took over the IOMMU")?;
    // QEMU's DMAR names each device the unit translates. Under KVM the
    // entries name 32-bit APIC IDs.
    let described = unit.contains(" devices: 3-level page tables, ")
        && unit.contains(", queued invalidation, interrupt remapping");
    if !described {
        return Err(format!("the kernel described the IOMMU as \"{unit}\""));
    }
    for needle in ["selftest iommu: passed", " reaches only what is mapped for it (domain "] {
        if !log.contains(needle) {
            return Err(format!("the kernel never said \"{needle}\""));
        }
    }
    let stopped = log.matches(" was stopped writing to 0x").count();
    if stopped != 2 {
        return Err(format!("the IOMMU stopped {stopped} writes, not edu's 2"));
    }
    // edu's interrupt with the host bridge's message: its requester ID is
    // not the entry's.
    let blocked = log.matches(" was stopped raising an interrupt: ").count();
    if blocked != 1 {
        return Err(format!("the IOMMU stopped {blocked} interrupts, not edu's 1"));
    }
    power_off_by_button(vm)
}

/// Presses the power button, whose interrupt comes through the I/O APIC,
/// and waits for Spark to power the machine off.
fn power_off_by_button(vm: &mut Vm) -> Result<(), String> {
    vm.press_power_button()?;
    vm.expect("Power: the power button was pressed")?;
    vm.expect("spark: the power button was pressed; powering off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// The `iommu-amd` test (ADR 0165, 0166): the `iommu` test behind QEMU's
/// AMD-Vi IOMMU. QEMU's IOMMU logs no event for a page that is not mapped
/// or an interrupt that is blocked, so those show only in edu's
/// self-test, which reads the page back and counts the interrupts.
fn iommu_amd(vm: &mut Vm, case: &Case) -> Result<(), String> {
    disk_raw(vm, case)?;
    let log = vm.log();
    let unit = log
        .lines()
        .find_map(|line| line.find("IOMMU: AMD-Vi ").map(|at| &line[at..]))
        .ok_or("the kernel never said it took over the IOMMU")?;
    let described = unit.starts_with("IOMMU: AMD-Vi unit 0 at 0xfed80000 translates ")
        && unit.contains(" device IDs: 4-level page tables, 65536 domains, command buffer ")
        && unit.contains(", interrupt remapping");
    if !described {
        return Err(format!("the kernel described the IOMMU as \"{unit}\""));
    }
    for needle in ["selftest iommu: passed", " reaches only what is mapped for it (domain "] {
        if !log.contains(needle) {
            return Err(format!("the kernel never said \"{needle}\""));
        }
    }
    power_off_by_button(vm)
}

/// The `disk-check` test: after the kernel's benchmarks, with no disk
/// mounted, disktest (userspace/posix/disktest.c, ADR 0122) finds the
/// NVMe disk by its serial number, writes its places, reads them back,
/// measures and saves its report, and then adds the kernel's and the
/// POSIX benchmarks' lines to it (ADR 0124); the host then runs Linux's
/// side.
fn disk_check(vm: &mut Vm, case: &Case) -> Result<(), String> {
    disks_found(vm, case)?;
    // The benchmarks end before `Boot complete.`, which disks_found waits
    // for.
    if !vm.log().contains("selftest bench: passed") {
        return Err("the kernel's benchmarks did not pass".into());
    }
    vm.expect("spark: leaving every disk's filesystems unmounted")?;
    vm.expect_ahead("spark: started /system/tests/posix/disktest as process ")?;
    vm.expect(&format!(
        "disktest: /devices/nvme0n1 on Dukovo: QEMU NVMe Ctrl, serial dukovo-test-0, {} bytes, \
         512-byte sectors, 512-byte blocks, solid state",
        CHECK_KIB * 1024
    ))?;
    vm.expect("disktest: a write of 3 bytes off a sector's boundary: passed")?;
    vm.expect("disktest: 64 of 64 places read back as written")?;
    vm.expect("disktest: 1 MiB write: ")?;
    vm.expect("lines of the kernel's benchmarks")?;
    vm.expect("posix-bench: done")?;
    vm.expect("disktest: passed; the report is saved on the disk")?;
    vm.expect("(/system/tests/posix/disktest) exited with code 0x0")?;
    Ok(())
}

/// Linux's side of the disk check, on the `disk-check` test's disk file:
/// built for the host from the same source, it must find Dukovo's report,
/// read back every place Dukovo wrote, and give the lines of Dukovo's
/// benchmarks, the kernel's and the POSIX ones, after its version.
fn linux_disk_check(disk: &DiskImage, _log: &str) -> Result<(), String> {
    let (program, source) = (disk.path.with_extension("disktest"), disk.path.with_extension("c"));
    let bench = disk.path.with_extension("bench");
    std::fs::write(&source, include_str!("../../../userspace/posix/disktest.c"))
        .map_err(|err| format!("writing {}: {err}", source.display()))?;
    let compiler = crate::ports::find_clang()
        .map(|(clang, _)| clang)
        .or_else(|| crate::process::find_program("cc"))
        .ok_or("no C compiler is installed, for Linux's side of the disk check")?;
    let built = host_tool(
        std::process::Command::new(compiler)
            .args(["-std=c11", "-D_GNU_SOURCE", "-O2", "-Wall", "-o"])
            .arg(&program)
            .arg(&source),
    );
    let _ = std::fs::remove_file(&source);
    built?;
    let ran = std::process::Command::new(&program)
        .args(["--yes-erase", "--bench-out"])
        .arg(&bench)
        .arg("--device")
        .arg(&disk.path)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|err| format!("running {}: {err}", program.display()));
    let _ = std::fs::remove_file(&program);
    let ran = ran?;
    let text = String::from_utf8_lossy(&ran.stdout);
    if !ran.status.success()
        || !text.contains("| Linux reads what Dukovo wrote, after a restart | 64 of 64 |")
    {
        return Err(format!("Linux's side of the disk check failed:\n{text}"));
    }
    let lines = std::fs::read_to_string(&bench);
    let _ = std::fs::remove_file(&bench);
    let lines = lines.map_err(|err| format!("reading {}: {err}", bench.display()))?;
    let version = concat!("dukovo: system Radix ", env!("CARGO_PKG_VERSION"), " ");
    for want in [version, "dukovo: BENCH name=syscall_null ", "dukovo: BENCH name=posix_signal "] {
        if !lines.lines().any(|line| line.starts_with(want)) {
            return Err(format!("Linux's side gave no line `{want}...` of Dukovo's benchmarks"));
        }
    }
    Ok(())
}

/// What a path of the `btrfs` test's tree is.
enum Made {
    Dir,
    File(Vec<u8>),
    /// A file of this many bytes, these pieces written into it and holes
    /// elsewhere.
    Sparse(u64, Vec<(u64, Vec<u8>)>),
    Link(&'static str),
    /// Another name of the file at this path, which is made first.
    Hard(&'static str),
    Pipe,
}

/// The file whose second sector [`make_btrfs`] damages on the disk, which
/// then fails to read.
const BTRFS_DAMAGED: &str = "damaged.bin";

/// The subvolume of the `btrfs` test's disks.
const BTRFS_SUBVOLUME: &str = "sub";

/// What the `btrfs` test's disks hold, from the top, each path after its
/// directory: files around the inline and sector sizes, a sparse one,
/// links of both kinds, a FIFO, deep and wide directories, a name that is
/// not ASCII, and a subvolume.
fn btrfs_files() -> Vec<(String, Made)> {
    let bytes = |from: usize, len: usize| (from..from + len).map(storage_big_byte).collect();
    let mut files = vec![
        ("hello.txt".to_string(), Made::File(b"Written by Linux's mkfs.btrfs.\n".to_vec())),
        ("empty".to_string(), Made::File(Vec::new())),
        ("inline.txt".to_string(), Made::File(b"inline ".repeat(15))),
        ("text.txt".to_string(), Made::File(btrfs_text())),
        ("big.bin".to_string(), Made::File(bytes(0, (1 << 20) + 123))),
        (
            "sparse.bin".to_string(),
            Made::Sparse(
                4 << 20,
                vec![(1 << 20, bytes(7, 4096)), ((4 << 20) - 100, bytes(9, 100))],
            ),
        ),
        (BTRFS_DAMAGED.to_string(), Made::File(btrfs_noise(12_345, 3 * 4096))),
        ("docs".to_string(), Made::Dir),
        ("docs/deep".to_string(), Made::Dir),
        ("docs/deep/deeper".to_string(), Made::Dir),
        ("docs/deep/deeper/note.txt".to_string(), Made::File(b"At the bottom.\n".to_vec())),
        ("hard.txt".to_string(), Made::Hard("docs/deep/deeper/note.txt")),
        ("link".to_string(), Made::Link("hello.txt")),
        ("dangling".to_string(), Made::Link("no/such/file")),
        ("na\u{ef}ve.txt".to_string(), Made::File(b"Not ASCII.\n".to_vec())),
        ("pipe".to_string(), Made::Pipe),
        ("many".to_string(), Made::Dir),
        (BTRFS_SUBVOLUME.to_string(), Made::Dir),
        (format!("{BTRFS_SUBVOLUME}/inside.txt"), Made::File(b"In a subvolume.\n".to_vec())),
        (format!("{BTRFS_SUBVOLUME}/nested"), Made::Dir),
        (format!("{BTRFS_SUBVOLUME}/nested/deep.txt"), Made::File(bytes(77, 5000))),
    ];
    for n in 0..100 {
        files.push((format!("many/file-{n:03}"), Made::File(format!("file {n}\n").into_bytes())));
    }
    files
}

/// `len` bytes of noise from `seed` (SplitMix64), which no other file of
/// the test holds and no compressor shrinks, so that [`make_btrfs`] finds
/// the damaged file's sector on the disk, as it is, wherever `mkfs.btrfs`
/// put the files.
fn btrfs_noise(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out.extend_from_slice(&(z ^ (z >> 31)).to_le_bytes());
    }
    out.truncate(len);
    out
}

/// Text that compresses, of many extents.
fn btrfs_text() -> Vec<u8> {
    (0..8000)
        .flat_map(|n| format!("line {n}: Dukovo reads compressed Btrfs extents.\n").into_bytes())
        .collect()
}

/// A file's bytes, holes and all.
fn made_bytes(made: &Made) -> Vec<u8> {
    match made {
        Made::File(bytes) => bytes.clone(),
        Made::Sparse(len, pieces) => {
            let mut bytes = vec![0; *len as usize];
            for (at, piece) in pieces {
                bytes[*at as usize..*at as usize + piece.len()].copy_from_slice(piece);
            }
            bytes
        }
        _ => Vec::new(),
    }
}

/// Makes the `btrfs` test's tree of files in `dir`, afresh.
fn write_btrfs_tree(dir: &Path) -> Result<(), String> {
    let failed = |what: &Path, err: std::io::Error| format!("making {}: {err}", what.display());
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|err| failed(dir, err))?;
    }
    std::fs::create_dir_all(dir).map_err(|err| failed(dir, err))?;
    for (path, made) in btrfs_files() {
        let at = dir.join(&path);
        match made {
            Made::Dir => std::fs::create_dir(&at).map_err(|err| failed(&at, err))?,
            Made::File(_) | Made::Sparse(..) => {
                use std::io::SeekFrom;
                let mut file = std::fs::File::create(&at).map_err(|err| failed(&at, err))?;
                let pieces = match &made {
                    Made::Sparse(len, pieces) => {
                        file.set_len(*len).map_err(|err| failed(&at, err))?;
                        pieces.clone()
                    }
                    _ => vec![(0, made_bytes(&made))],
                };
                for (offset, piece) in pieces {
                    file.seek(SeekFrom::Start(offset)).map_err(|err| failed(&at, err))?;
                    file.write_all(&piece).map_err(|err| failed(&at, err))?;
                }
            }
            Made::Link(target) => {
                std::os::unix::fs::symlink(target, &at).map_err(|err| failed(&at, err))?;
            }
            Made::Hard(first) => {
                std::fs::hard_link(dir.join(first), &at).map_err(|err| failed(&at, err))?;
            }
            Made::Pipe => {
                host_tool(std::process::Command::new("mkfifo").arg(&at))?;
            }
        }
    }
    Ok(())
}

/// Makes a Btrfs test disk. One of the `btrfs` test ([`BTRFS`]):
/// `mkfs.btrfs` puts [`btrfs_files`] on it, with [`BTRFS_SUBVOLUME`] a
/// subvolume, compressed, as the disk's sectors say ([`BTRFS_DISKS`]),
/// the damaged file's noise kept as it is; then a byte of
/// [`BTRFS_DAMAGED`]'s second sector is changed on the disk, and the
/// disk's SHA-256 kept beside it for [`btrfs_unchanged`]. One to write
/// ([`BTRFS_NEW`]): `mkfs.btrfs` puts the host's file on it, the disk's
/// sectors choosing the rest as for the `btrfs` test.
fn make_btrfs(ctx: &Ctx, disk: &Disk, image: &DiskImage) -> Result<(), String> {
    let tree = image.path.with_extension("tree");
    if disk.fat == BTRFS {
        write_btrfs_tree(&tree)?;
    } else {
        if tree.exists() {
            std::fs::remove_dir_all(&tree)
                .map_err(|err| format!("removing {}: {err}", tree.display()))?;
        }
        std::fs::create_dir(&tree).map_err(|err| format!("making {}: {err}", tree.display()))?;
        let host = tree.join(STORAGE_FROM_HOST_NAME);
        std::fs::write(&host, STORAGE_FROM_HOST)
            .map_err(|err| format!("writing {}: {err}", host.display()))?;
    }
    let path = &image.path;
    let file =
        std::fs::File::create(path).map_err(|err| format!("making {}: {err}", path.display()))?;
    file.set_len(image.bytes).map_err(|err| format!("sizing {}: {err}", path.display()))?;
    let mkfs = btrfs::mkfs(ctx).map_err(|err| err.to_string())?;
    let mut cmd = std::process::Command::new(mkfs);
    cmd.args(["-q", "-f", "-L", disk.label, "--rootdir"]).arg(&tree);
    if disk.sector == 4096 {
        cmd.args(["--csum", "blake2", "--nodesize", "4096", "-m", "single"]);
    }
    if disk.fat == BTRFS {
        cmd.args(["--subvol", &format!("rw:{BTRFS_SUBVOLUME}")]);
        if disk.sector == 4096 {
            cmd.args(["--compress", "zstd", "-O", "^no-holes"]);
        } else {
            cmd.args(["--compress", "zlib"]);
        }
    }
    let made = host_tool(cmd.arg(path).stdin(Stdio::null()));
    let _ = std::fs::remove_dir_all(&tree);
    made?;
    if disk.fat == BTRFS_NEW {
        return Ok(());
    }
    let mut bytes =
        std::fs::read(path).map_err(|err| format!("reading {}: {err}", path.display()))?;
    let damaged = btrfs_files()
        .into_iter()
        .find(|(name, _)| name == BTRFS_DAMAGED)
        .map_or_else(Vec::new, |(_, made)| made_bytes(&made));
    let second = &damaged[4096..4096 + 64];
    let at = bytes.windows(second.len()).position(|w| w == second).ok_or_else(|| {
        format!("{BTRFS_DAMAGED}'s second sector is nowhere on {}", path.display())
    })?;
    if bytes[at + 1..].windows(second.len()).any(|w| w == second) {
        return Err(format!("{BTRFS_DAMAGED}'s second sector is on {} twice", path.display()));
    }
    bytes[at + 100] ^= 0x40;
    std::fs::write(path, &bytes).map_err(|err| format!("writing {}: {err}", path.display()))?;
    let sum = host_tool(std::process::Command::new("sha256sum").arg(path))?;
    let sums = path.with_extension("sha256");
    std::fs::write(&sums, sum).map_err(|err| format!("writing {}: {err}", sums.display()))
}

/// Checks a Btrfs disk with Linux's `btrfs check`, the data's checksums
/// too.
fn btrfs_checked(disk: &DiskImage, _log: &str) -> Result<(), String> {
    let tool = disk.btrfs.as_ref().ok_or("a Btrfs disk was made without the btrfs tool")?;
    let mut cmd = std::process::Command::new(tool);
    cmd.args(["check", "--check-data-csum"]).arg(&disk.path).stdin(Stdio::null());
    host_tool(&mut cmd)
        .map(drop)
        .map_err(|err| format!("{} fails Linux's btrfs check: {err}", disk.path.display()))
}

/// Checks the Dukovo root partition of the `root` test's disk with
/// Linux's `btrfs check`, as [`btrfs_checked`] does, on a copy of it
/// beside the disk.
fn root_checked(disk: &DiskImage, log: &str) -> Result<(), String> {
    let copy = DiskImage {
        path: disk.path.with_extension("root"),
        offset: 0,
        bytes: disk.bytes,
        sector: disk.sector,
        check: disk.check,
        btrfs: disk.btrfs.clone(),
    };
    let checked = (|| {
        let mut from = std::fs::File::open(&disk.path)?;
        let mut to = std::fs::File::create(&copy.path)?;
        to.set_len(disk.bytes)?;
        image::copy_sparse(&mut from, disk.offset, &mut to, 0, disk.bytes)
    })()
    .map_err(|err| format!("copying the root partition of {}: {err}", disk.path.display()))
    .and_then(|()| btrfs_checked(&copy, log));
    let _ = std::fs::remove_file(&copy.path);
    checked
}

/// The `root` test's first boot: Spark finds Dukovo's root on the disk,
/// mounts its subvolumes and copies the default settings in; the program
/// checks the mounts and that `/system` refuses changes, writes a file to
/// each of the others, and makes a read-only snapshot of `/users` that
/// keeps its file as it was (ADR 0138).
fn root_write(vm: &mut Vm, _: &Case) -> Result<(), String> {
    root_boot(vm, true)?;
    vm.expect("storage: /system: writes fail with read_only")?;
    vm.expect("storage: a snapshot of /users keeps its file as /users changes it")?;
    vm.expect("storage: a clone in /users took no room and kept its data")?;
    storage_end(vm, "root")
}

/// The `root` test's second boot: the same, with no default settings to
/// add, and the program reads the files back, the snapshot's too,
/// removes the snapshot, and scrubs the filesystem.
fn root_read(vm: &mut Vm, _: &Case) -> Result<(), String> {
    root_boot(vm, false)?;
    vm.expect("storage: /system: writes fail with read_only")?;
    vm.expect("storage: the snapshot of /users kept its file, and went")?;
    vm.expect("storage: a scrub of Dukovo's root found no errors")?;
    vm.expect("storage: a scrub through /system may not mend: missing_rights")?;
    storage_end(vm, "rooted")
}

/// What Spark says of the `root` test's disk: it mounts its Btrfs, then
/// again to compress, as nothing asked it to; then mounts the subvolumes,
/// adds the default settings the `first` boot only, and starts the
/// program.
fn root_boot(vm: &mut Vm, first: bool) -> Result<(), String> {
    let name = &disk_names(ROOT_DISKS)[0];
    // The image's EFI system partition is no volume.
    let efi = partition_name(name, 2);
    vm.expect(&format!("spark: {efi} is an EFI system partition; left alone"))?;
    let disk = partition_name(name, 3);
    let mounted = format!("spark: mounted the Btrfs filesystem of {disk} at /volumes/{disk}");
    vm.expect(&mounted)?;
    vm.expect(&format!("{mounted}, compressed (zstd)"))?;
    vm.expect(&format!("spark: /system is Dukovo's root on {disk}, compressed (zstd)"))?;
    vm.expect("spark: built the hierarchy of 9 directories and mounted 14 filesystems")?;
    let added = program_line(vm, "spark: added ")?;
    if (added == "0 default settings to /system/settings") == first {
        return Err(format!("Spark added {added}"));
    }
    vm.expect_ahead("spark: started /system/tests/storage as process ")
}

/// Copies the files of a Btrfs disk's top subvolume out with Linux's
/// `btrfs restore`, into a directory beside it made afresh, which the
/// caller removes.
fn btrfs_restore(disk: &DiskImage) -> Result<PathBuf, String> {
    let tool = disk.btrfs.as_ref().ok_or("a Btrfs disk was made without the btrfs tool")?;
    let to = disk.path.with_extension("restored");
    if to.exists() {
        std::fs::remove_dir_all(&to).map_err(|err| format!("removing {}: {err}", to.display()))?;
    }
    std::fs::create_dir(&to).map_err(|err| format!("making {}: {err}", to.display()))?;
    let mut cmd = std::process::Command::new(tool);
    cmd.arg("restore").arg(&disk.path).arg(&to).stdin(Stdio::null());
    if let Err(err) = host_tool(&mut cmd) {
        let _ = std::fs::remove_dir_all(&to);
        return Err(err);
    }
    Ok(to)
}

/// The size of the storage program's churn file of round `round`.
fn churn_size(round: usize) -> usize {
    1 + round * 37_813 % (192 * 1024)
}

/// The byte at `offset` of the churn file of round `round`.
fn churn_byte(round: usize, offset: usize) -> u8 {
    storage_big_byte(offset + round * 4099)
}

/// The round of a churn file's name, and whether it is the one before
/// the rename (`temp-N`).
fn churn_name(name: &str) -> Option<(usize, bool)> {
    let (number, temp) = match name.strip_prefix("file-") {
        Some(number) => (number, false),
        None => (name.strip_prefix("temp-")?, true),
    };
    Some((number.parse().ok()?, temp))
}

/// How many files the storage program's churn keeps, as it has it: each
/// round removes the file of the round this many before, after the
/// round's line `synced`.
const CHURN_KEEP: usize = 8;

/// The rounds of the churn's lines `storage: churn: <what> file-NNNN` in
/// `log`; a line the power cut short, without its four digits, is not
/// counted.
fn churn_rounds(log: &str, what: &str) -> Vec<usize> {
    let start = format!("storage: churn: {what} file-");
    log.lines()
        .filter_map(|line| line.split_once(start.as_str()))
        .map(|(_, number)| number.trim())
        .filter(|number| number.len() == 4)
        .filter_map(|number| number.parse().ok())
        .collect()
}

/// Checks the `btrfs-power-cut` test's disk after a boot: Linux's
/// `btrfs check` finds nothing wrong; and after the boot whose power was
/// cut, as `btrfs restore` copies the files out, each file the program
/// said it synced is whole unless it said it removed it, each it said it
/// removed has gone, every other `file-N` is whole and every `temp-N` a
/// start of itself. The file the churn removes after the last round it
/// said it synced may have gone too, with no line to say so: the power
/// may go after the removal's sync and before or during its line.
fn btrfs_cut(disk: &DiskImage, log: &str) -> Result<(), String> {
    btrfs_checked(disk, log)?;
    let synced = churn_rounds(log, "synced");
    let Some(&last) = synced.last() else { return Ok(()) };
    let removed = churn_rounds(log, "removed");
    let restored = btrfs_restore(disk)?;
    let result = churn_left(&restored, &synced, &removed, last.checked_sub(CHURN_KEEP));
    let _ = std::fs::remove_dir_all(&restored);
    result.map_err(|err| {
        format!("{}: {err}, after a power cut after file-{last:04} was synced", disk.path.display())
    })
}

/// Checks the `ext4-power-cut` test's disk after a boot as [`btrfs_cut`]
/// checks Btrfs: with its journal replayed, `e2fsck` finds nothing wrong,
/// and the files are as the churn left them.
fn ext4_cut(disk: &DiskImage, log: &str) -> Result<(), String> {
    ext4_replayed_fsck(disk)?;
    let synced = churn_rounds(log, "synced");
    let Some(&last) = synced.last() else { return Ok(()) };
    let removed = churn_rounds(log, "removed");
    let restored = ext4_dump(disk)?;
    let result = churn_left(&restored, &synced, &removed, last.checked_sub(CHURN_KEEP));
    let _ = std::fs::remove_dir_all(&restored);
    result.map_err(|err| {
        format!("{}: {err}, after a power cut after file-{last:04} was synced", disk.path.display())
    })
}

/// [`btrfs_cut`]'s check of the files copied out to `dir`; the file of
/// round `removing` may have gone unsaid.
fn churn_left(
    dir: &Path,
    synced: &[usize],
    removed: &[usize],
    removing: Option<usize>,
) -> Result<(), String> {
    let mut found = BTreeMap::new();
    let entries = std::fs::read_dir(dir).map_err(|err| format!("listing it: {err}"))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("listing it: {err}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let bytes = std::fs::read(entry.path()).map_err(|err| format!("reading {name}: {err}"))?;
        found.insert(name, bytes);
    }
    for (name, bytes) in &found {
        if name == STORAGE_FROM_HOST_NAME {
            if bytes != STORAGE_FROM_HOST {
                return Err(format!("{name} is not as the host's mkfs wrote it"));
            }
            continue;
        }
        let Some((round, temp)) = churn_name(name) else {
            return Err(format!("it holds {name}, which the churn never made"));
        };
        let size = churn_size(round);
        let start = bytes.iter().enumerate().all(|(at, &byte)| byte == churn_byte(round, at));
        if !start || bytes.len() > size || (!temp && bytes.len() != size) {
            return Err(format!(
                "{name} holds {} bytes, not what the churn wrote ({size} bytes)",
                bytes.len()
            ));
        }
        if temp && synced.contains(&round) {
            return Err(format!("{name} is still there, though it was renamed and synced"));
        }
    }
    for round in
        synced.iter().filter(|&&round| !removed.contains(&round) && Some(round) != removing)
    {
        if !found.contains_key(&format!("file-{round:04}")) {
            return Err(format!("file-{round:04} has gone, though it was synced"));
        }
    }
    for round in removed {
        if found.contains_key(&format!("file-{round:04}")) {
            return Err(format!(
                "file-{round:04} is still there, though it was removed and synced"
            ));
        }
    }
    Ok(())
}

/// The `btrfs-power-cut` test's first boot: the program churns files on
/// the disk until the host cuts the power, 0 to 1.5 seconds after the
/// program said it synced round [`CUT_AFTER`]'s; then [`btrfs_cut`]
/// checks the disk.
fn power_cut(vm: &mut Vm, case: &Case) -> Result<(), String> {
    storage_boot(vm, case)?;
    vm.expect(&format!("storage: churn: synced file-{:04}", CUT_AFTER - 1))?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.subsec_nanos());
    std::thread::sleep(Duration::from_millis(u64::from(nanos % 1500)));
    if vm.log().contains("storage: churn: done") {
        return Err("the churn ended before the power was cut".into());
    }
    Ok(())
}

/// Between the boots of the `btrfs-power-cut` and `root` tests: nothing,
/// as the disk's check reads it.
fn power_cut_host(_: &Case, _: &[DiskImage]) -> Result<(), String> {
    Ok(())
}

/// The `btrfs-power-cut` test's second boot: the program finds the
/// churn's files whole or a start of themselves, removes them, and
/// writes the volume again.
fn power_cut_check(vm: &mut Vm, case: &Case) -> Result<(), String> {
    storage_boot(vm, case)?;
    for name in volume_names(case.disks) {
        vm.expect(&format!("storage: /volumes/{name}: after the power cut, "))?;
        vm.expect(&format!("storage: /volumes/{name}: written again after the power cut"))?;
    }
    vm.expect("storage: /processes lists ")?;
    storage_end(vm, "churned")
}

/// Checks that a Btrfs or NTFS disk is as [`make_btrfs`] or [`make_ntfs`]
/// made it.
fn btrfs_unchanged(disk: &DiskImage, _log: &str) -> Result<(), String> {
    let sums = disk.path.with_extension("sha256");
    let made = std::fs::read(&sums).map_err(|err| format!("reading {}: {err}", sums.display()))?;
    let now = host_tool(std::process::Command::new("sha256sum").arg(&disk.path))?;
    if now != made {
        return Err(format!("{} changed, though it was only read", disk.path.display()));
    }
    Ok(())
}

/// The lines the storage program's `list` prints for a volume of the
/// `btrfs` test ([`btrfs_files`]): as Linux would list them, but for the
/// damaged file, which fails with `io`.
fn btrfs_listing(volume: &str) -> Vec<String> {
    let mut lines = listing(&btrfs_files(), volume, &[(BTRFS_DAMAGED, "io")]);
    lines.push(format!("storage: list {volume}: writes fail with read_only"));
    lines
}

/// The lines the storage program's `list` prints for the volume `volume`
/// that holds `files`, each path after its directory, up to its count of
/// entries: but for the files `unreadable` names, which fail with the
/// error it gives.
fn listing(files: &[(String, Made)], volume: &str, unreadable: &[(&str, &str)]) -> Vec<String> {
    let mut lines = Vec::new();
    // The first path of each file with more than one name.
    let mut first: BTreeMap<&str, String> = BTreeMap::new();
    fn walk<'a>(
        files: &'a [(String, Made)],
        at: &str,
        volume: &str,
        unreadable: &[(&str, &str)],
        first: &mut BTreeMap<&'a str, String>,
        lines: &mut Vec<String>,
    ) {
        let mut inside: Vec<&(String, Made)> = files
            .iter()
            .filter(|(path, _)| match at {
                "" => !path.contains('/'),
                _ => path
                    .strip_prefix(at)
                    .and_then(|p| p.strip_prefix('/'))
                    .is_some_and(|p| !p.contains('/')),
            })
            .collect();
        inside.sort_by(|a, b| a.0.cmp(&b.0));
        for (path, made) in inside {
            let line = |what: String| format!("storage: list {volume}: {what}");
            match made {
                Made::Dir => {
                    lines.push(line(format!("dir /{path}")));
                    walk(files, path, volume, unreadable, first, lines);
                }
                Made::Link(target) => lines.push(line(format!("link /{path} -> {target}"))),
                Made::Pipe => lines.push(line(format!("pipe /{path}"))),
                Made::Hard(of) => match first.get(*of) {
                    Some(seen) => {
                        lines.push(line(format!("file /{path}: the same file as {seen}")));
                    }
                    None => {
                        first.insert(of, format!("/{path}"));
                        let bytes = files.iter().find(|(p, _)| p == of).map(|(_, m)| made_bytes(m));
                        lines.push(line(file_line(path, &bytes.unwrap_or_default())));
                    }
                },
                Made::File(_) | Made::Sparse(..) => match first.get(path.as_str()) {
                    Some(seen) => {
                        lines.push(line(format!("file /{path}: the same file as {seen}")));
                    }
                    None => {
                        first.insert(path.as_str(), format!("/{path}"));
                        match unreadable.iter().find(|(name, _)| name == path) {
                            Some((_, error)) => lines.push(line(format!("file /{path}: {error}"))),
                            None => lines.push(line(file_line(path, &made_bytes(made)))),
                        }
                    }
                },
            }
        }
    }
    /// A file's line: its size and FNV-1a hash.
    fn file_line(path: &str, bytes: &[u8]) -> String {
        let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        format!("file /{path}: {} bytes, FNV-1a {hash:016x}", bytes.len())
    }
    walk(files, "", volume, unreadable, &mut first, &mut lines);
    lines.push(format!("storage: list {volume}: {} entries", files.len()));
    lines
}

/// The `btrfs` test: Spark mounts each disk read-only, the first as Radix
/// does not write it yet and the second as the disk refuses writes, and
/// the storage program lists every volume as [`btrfs_listing`] says.
fn btrfs_list(vm: &mut Vm, case: &Case) -> Result<(), String> {
    disks_found(vm, case)?;
    let volumes = volume_names(case.disks);
    for (disk, name) in case.disks.iter().zip(&volumes) {
        let label = disk.label;
        vm.expect(&format!(
            "Files: mounted btrfs from {name} on /volumes/{name}, read-only, labelled {label}"
        ))?;
        vm.expect(&format!(
            "spark: mounted the Btrfs filesystem of {name} at /volumes/{name}, read-only"
        ))?;
    }
    vm.expect("spark: built the hierarchy of 9 directories and mounted 10 filesystems")?;
    vm.expect_ahead("spark: started /system/tests/storage as process ")?;
    // The program lists the volumes in name order.
    let mut sorted = volumes.clone();
    sorted.sort();
    for name in &sorted {
        for line in btrfs_listing(name) {
            vm.expect(&line)?;
        }
    }
    storage_end(vm, "list")
}

/// Linux's lists of the `btrfs-log` test's disk, before and after its
/// replay, as `ob fixture btrfs-log` keeps them.
const LOG_LISTS: &str = include_str!("../../../kernel/fs/btrfs/src/tests/fixtures/btrfs-log.txt");

/// The lines the storage program's `replayed` prints for the volume
/// `volume` of the `btrfs-log` test: Linux's list after its replay, a
/// file with more than one name listed once, then the write it takes.
fn log_listing(volume: &str) -> Vec<String> {
    let mut lines = Vec::new();
    // The hash and first path of each file with more than one name.
    let mut first: Vec<(&str, &str)> = Vec::new();
    let replayed = LOG_LISTS
        .lines()
        .skip_while(|line| *line != "LIST replayed")
        .skip(1)
        .take_while(|line| *line != "LIST end");
    for entry in replayed {
        // LIST <path> <kind> <mode> <uid> <gid> <links> <size> <what> <xattrs>
        let fields: Vec<&str> = entry.split(' ').collect();
        let ["LIST", path, kind, _, _, _, links, size, what, _] = fields[..] else { continue };
        let what = match kind {
            _ if path == "/" => continue,
            "dir" => format!("dir {path}"),
            "link" => format!("link {path} -> {what}"),
            _ => match first.iter().find(|(hash, _)| links != "1" && *hash == what) {
                Some((_, seen)) => format!("file {path}: the same file as {seen}"),
                None => {
                    if links != "1" {
                        first.push((what, path));
                    }
                    format!("file {path}: {size} bytes, FNV-1a {what}")
                }
            },
        };
        lines.push(format!("storage: list {volume}: {what}"));
    }
    lines.push(format!("storage: list {volume}: {} entries", lines.len()));
    lines.push(format!("storage: list {volume}: takes writes"));
    lines
}

/// The `btrfs-log` test: Spark mounts the disk, which replays Linux's
/// log of fsyncs (ADR 0151), and the storage program lists it as
/// [`log_listing`] says, then writes to it.
fn btrfs_log(vm: &mut Vm, case: &Case) -> Result<(), String> {
    storage_boot(vm, case)?;
    for name in volume_names(case.disks) {
        for line in log_listing(&name) {
            vm.expect(&line)?;
        }
    }
    storage_end(vm, "replayed")
}

/// Makes a Btrfs RAID1 of data and metadata across the images at `paths`,
/// labelled `label`. It holds no file of the host's: `mkfs.btrfs` fills
/// a filesystem of one disk only.
fn make_btrfs_raid(ctx: &Ctx, label: &str, paths: &[PathBuf]) -> Result<(), String> {
    let mkfs = btrfs::mkfs(ctx).map_err(|err| err.to_string())?;
    let mut cmd = std::process::Command::new(mkfs);
    cmd.args(["-q", "-f", "-L", label, "-d", "raid1", "-m", "raid1"]);
    host_tool(cmd.args(paths).stdin(Stdio::null())).map(drop)
}

/// Where a Btrfs disk's superblock is.
const BTRFS_SUPERBLOCK: u64 = 0x10000;

/// The ID of the Btrfs whose superblock the image at `path` holds.
fn btrfs_id(path: &Path) -> Option<[u8; 16]> {
    let file = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 72];
    std::os::unix::fs::FileExt::read_exact_at(&file, &mut head, BTRFS_SUPERBLOCK).ok()?;
    (&head[64..] == b"_BHRfS_M").then(|| head[32..48].try_into().unwrap_or_default())
}

/// Checks the Btrfs RAID1 of the `btrfs-raid` test with Linux's `btrfs
/// check`, the data's checksums too, from its first disk still there,
/// given each of its disks still there; then from each of them alone, as
/// Linux reads a RAID1 with the others missing, so that every disk must
/// hold a copy of everything. A disk pulled out, or taken out and wiped,
/// is passed over; the case's first disk, which `mkfs.btrfs` made, checks
/// them even then. After a boot that lost a disk while it ran
/// ([`PULL_WARNING`]), the disks are checked alone only: the one lost
/// holds the filesystem as it was then, which the other has moved on
/// from.
fn raid_checked(disk: &DiskImage, log: &str) -> Result<(), String> {
    let image = disk.path.display().to_string();
    let prefix = image.rsplit_once("-disk").map_or(image.as_str(), |(prefix, _)| prefix);
    let paths: Vec<PathBuf> =
        (0..RAID_DISKS.len()).map(|i| PathBuf::from(format!("{prefix}-disk{i}.img"))).collect();
    if paths.first() != Some(&disk.path) {
        return Ok(());
    }
    let Some(id) = paths.iter().find_map(|path| btrfs_id(path)) else { return Ok(()) };
    let disks: Vec<PathBuf> = paths.into_iter().filter(|path| btrfs_id(path) == Some(id)).collect();
    let tool = disk.btrfs.as_ref().ok_or("a Btrfs disk was made without the btrfs tool")?;
    let lost = log.contains(PULL_WARNING);
    let mut sets = if lost { Vec::new() } else { vec![&disks[..]] };
    if disks.len() > 1 {
        sets.extend(disks.iter().map(std::slice::from_ref));
    }
    for set in sets {
        btrfs_check_of(tool, &id, set, &disk.path.with_extension("blkid"))?;
    }
    Ok(())
}

/// Runs Linux's `btrfs check`, the data's checksums too, on the Btrfs
/// `id` from the first of the images `disks`, given them all in a blkid
/// cache written to `tab` (`BLKID_FILE`), where `btrfs check` finds a
/// filesystem's other disks.
fn btrfs_check_of(tool: &Path, id: &[u8; 16], disks: &[PathBuf], tab: &Path) -> Result<(), String> {
    use std::fmt::Write as _;
    let uuid = id.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    });
    let uuid = format!(
        "{}-{}-{}-{}-{}",
        &uuid[..8],
        &uuid[8..12],
        &uuid[12..16],
        &uuid[16..20],
        &uuid[20..]
    );
    let cache = disks.iter().enumerate().fold(String::new(), |mut out, (n, path)| {
        let _ = writeln!(
            out,
            "<device DEVNO=\"0x07{n:02x}\" TIME=\"1.1\" TYPE=\"btrfs\" UUID=\"{uuid}\">{}</device>",
            path.display()
        );
        out
    });
    std::fs::write(tab, cache).map_err(|err| format!("writing {}: {err}", tab.display()))?;
    let first = disks.first().ok_or("no disk to check")?;
    let mut cmd = std::process::Command::new(tool);
    cmd.args(["check", "--readonly", "--check-data-csum"]).arg(first);
    let checked = host_tool(cmd.env("BLKID_FILE", tab).stdin(Stdio::null()));
    // libblkid keeps the cache it rewrote as `<file>.old`.
    let _ = std::fs::remove_file(tab);
    let _ = std::fs::remove_file(format!("{}.old", tab.display()));
    checked.map(drop).map_err(|err| {
        let names: Vec<String> = disks.iter().map(|path| path.display().to_string()).collect();
        format!("the RAID1 of {} fails Linux's btrfs check: {err}", names.join(", "))
    })
}

/// What the kernel says once a disk of a Btrfs fails while it runs.
const PULL_WARNING: &str = "a disk failed and was left out; 1 of its 2 disks missing now";

/// Which disk the `btrfs-raid-pull` test pulls out, and after how many of
/// its writes: picked once a run, from the clock.
fn pull_at() -> (usize, u32) {
    static AT: std::sync::OnceLock<(usize, u32)> = std::sync::OnceLock::new();
    *AT.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.subsec_nanos());
        ((nanos & 1) as usize, PULL_FIRST + (nanos >> 1) % PULL_SPAN)
    })
}

/// QEMU's blkdebug rules for disk `i` of the `btrfs-raid-pull` test: the
/// disk [`pull_at`] picks counts its writes, from state 1 up, and from
/// the last fails every read, write and flush with `EIO`, as a disk
/// pulled out fails them; the other, none.
fn pull_rules(i: usize) -> String {
    use std::fmt::Write as _;
    let (disk, writes) = pull_at();
    let mut rules = String::new();
    if i != disk {
        return rules;
    }
    for state in 1..=writes {
        let _ = write!(
            rules,
            "[set-state]\nevent = \"write_aio\"\nstate = \"{state}\"\nnew_state = \"{}\"\n\n",
            state + 1
        );
    }
    for event in ["read_aio", "write_aio", "flush_to_disk"] {
        let _ = write!(
            rules,
            "[inject-error]\nevent = \"{event}\"\nstate = \"{}\"\nerrno = \"5\"\n\n",
            writes + 1
        );
    }
    rules
}

/// Between the boots of the `btrfs-raid-pull` test: the disk pulled out
/// is back, failing nothing.
fn raid_back(_: &Case, disks: &[DiskImage]) -> Result<(), String> {
    for disk in disks {
        let at = disk.path.with_extension("blkdebug");
        std::fs::write(&at, "").map_err(|err| format!("writing {}: {err}", at.display()))?;
    }
    Ok(())
}

/// The `btrfs-raid-pull` test's first boot: the program writes its files
/// to the RAID1 while one of its disks fails, which the kernel leaves out
/// and warns of.
fn raid_pulled(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let (disk, writes) = pull_at();
    let names = disk_names(case.disks);
    let pulled = || format!("with {} pulled out after {writes} writes", names[disk]);
    raid_boot(vm, case, false, false).map_err(|err| format!("{err}, {}", pulled()))?;
    let first = &names[0];
    let written = vm
        .expect(&format!("storage: /volumes/{first}: wrote "))
        .and_then(|()| storage_end(vm, "write"))
        .and_then(|()| vm.expect_anywhere(&format!("Btrfs: {first}: {PULL_WARNING}")));
    written.map_err(|err| format!("{err}, {}", pulled()))
}

/// The `btrfs-raid-pull` test's second boot, with the disk pulled out
/// back: the kernel warns that it missed changes, the program reads every
/// file back, and its scrub catches the disk up.
fn raid_caught_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    raid_boot(vm, case, false, true)?;
    let first = &disk_names(case.disks)[0];
    vm.expect(&format!("storage: /volumes/{first}: "))?;
    vm.expect(" files read back after the reboot, every byte as written")?;
    vm.expect(&format!("storage: /volumes/{first}: a scrub read "))?;
    storage_end(vm, "check")
}

/// Between the boots of the `btrfs-raid` test: its second disk is pulled
/// out, as Btrfs sees it, its superblock wiped.
fn raid_pull(_: &Case, disks: &[DiskImage]) -> Result<(), String> {
    let disk = disks.get(1).ok_or("the case has one disk")?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&disk.path)
        .and_then(|file| {
            std::os::unix::fs::FileExt::write_all_at(&file, &[0; 4096], BTRFS_SUPERBLOCK)
        })
        .map_err(|err| format!("wiping {}: {err}", disk.path.display()))
}

/// What the kernel and Spark say of the `btrfs-raid` test's disks: Spark
/// mounts the RAID1 from the first, and leaves the second alone, as in
/// use, or once `pulled` as holding nothing, when the kernel warns that
/// the first mounted without it; and a third, raw, alone. A disk
/// `behind`, back after it was lost, has the kernel warn too.
fn raid_boot(vm: &mut Vm, case: &Case, pulled: bool, behind: bool) -> Result<(), String> {
    disks_found(vm, case)?;
    let names = disk_names(case.disks);
    let (first, second) = (&names[0], &names[1]);
    if pulled {
        vm.expect(&format!(
            "Btrfs: {first}: 1 of its 2 disks missing; mounted from the copies on the others. \
             Replace the missing (device ID 2), or a disk more lost may lose data"
        ))?;
    }
    if behind {
        vm.expect(&format!(
            "Btrfs: {first}: 1 of its 2 disks missed changes; read from the others until a scrub \
             catches them up"
        ))?;
    }
    let label = case.disks[0].label;
    vm.expect(&format!("Files: mounted btrfs from {first} on /volumes/{first}, labelled {label}"))?;
    vm.expect(&format!("spark: mounted the Btrfs filesystem of {first} at /volumes/{first}"))?;
    if pulled {
        vm.expect(&format!(
            "spark: {second} holds no FAT, exFAT, NTFS, Btrfs, ext4, UDF or ISO 9660 filesystem; left alone"
        ))?;
    } else {
        vm.expect(&format!("spark: {second} is in use already; left alone"))?;
    }
    for other in names.iter().skip(2) {
        vm.expect(&format!(
            "spark: {other} holds no FAT, exFAT, NTFS, Btrfs, ext4, UDF or ISO 9660 filesystem; left alone"
        ))?;
    }
    vm.expect("spark: built the hierarchy of 9 directories and mounted 10 filesystems")?;
    vm.expect_ahead("spark: started /system/tests/storage as process ")?;
    Ok(())
}

/// The `btrfs-raid` test's first boot: the program writes its files to
/// the RAID1.
fn raid_write(vm: &mut Vm, case: &Case) -> Result<(), String> {
    raid_boot(vm, case, false, false)?;
    let first = &disk_names(case.disks)[0];
    vm.expect(&format!("storage: /volumes/{first}: btrfs, "))?;
    vm.expect(&format!("storage: /volumes/{first}: wrote "))?;
    storage_end(vm, "write")
}

/// The `btrfs-raid` test's second boot, with the second disk pulled out:
/// the program reads every file back from the first, writes more than the
/// chunks there have room for (ADR 1344), puts the third disk in the place
/// of the second (device 2), which the kernel rebuilds from the first's
/// copies, adds the fourth (device 3), moves every chunk, and takes the
/// first out (device 1), its chunks moved to the others, reading every file
/// back after each.
fn raid_check(vm: &mut Vm, case: &Case) -> Result<(), String> {
    raid_boot(vm, case, true, false)?;
    let names = disk_names(case.disks);
    let (first, third, fourth) = (&names[0], &names[2], &names[3]);
    let read_back = |vm: &mut Vm| {
        vm.expect(&format!("storage: /volumes/{first}: "))?;
        vm.expect(" files read back after the reboot, every byte as written")
    };
    read_back(vm)?;
    vm.expect(&format!("storage: /volumes/{first}: simple quotas on"))?;
    vm.expect(&format!("storage: /volumes/{first}: {} bytes more written", 128 << 20))?;
    vm.expect(&format!(
        "Btrfs: disk 2 replaced by {third}, and rebuilt from the other disks' copies; 0 errors \
         no copy mends"
    ))?;
    vm.expect(&format!("storage: /volumes/{first}: disk 2 replaced by {third}, rebuilt from "))?;
    read_back(vm)?;
    vm.expect(&format!("Btrfs: {fourth} added as disk 3"))?;
    vm.expect(&format!("storage: /volumes/{first}: {fourth} added as disk 3"))?;
    read_back(vm)?;
    vm.expect(&format!("storage: /volumes/{first}: a balance moved "))?;
    read_back(vm)?;
    vm.expect(&format!("storage: /volumes/{first}: disk 1 removed"))?;
    read_back(vm)?;
    vm.expect(&format!("storage: /volumes/{first}: quota group 0/5 counts "))?;
    vm.expect(&format!("storage: /volumes/{first}: {} bytes more read back", 128 << 20))?;
    storage_end(vm, "check")
}

/// The `swap` test: swaptest (userspace/posix/swaptest.c) turns on the
/// area with swapon(8), fills more memory than the machine has and reads
/// it back, through a fork too, and turns the area off with swapoff(8)
/// while some of it is still out there; no domain may be stopped for
/// want of memory meanwhile.
fn swap(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect(
        "spark: vda holds no FAT, exFAT, NTFS, Btrfs, ext4, UDF or ISO 9660 filesystem; left alone",
    )?;
    vm.expect_ahead("spark: started /system/tests/posix/swaptest as process ")?;
    let slots = SWAP_KIB / 4 - 1;
    vm.expect(&format!("Swap: vda: {} MiB in {slots} slots, priority -2", slots * 4 / 1024))?;
    vm.expect(&format!("swaptest: swap is on, {} KiB", slots * 4))?;
    vm.expect("swaptest: filled 1152 MiB")?;
    vm.expect("swaptest: read it back, ")?;
    vm.expect("swaptest: a child changed its copy")?;
    vm.expect("Swap: vda: off")?;
    vm.expect("swaptest: swap is off")?;
    vm.expect("swaptest: every check passed")?;
    let code = program_line(vm, "(/system/tests/posix/swaptest) exited with code ")?;
    if code != "0x0" {
        return Err(format!("swaptest exited with code {code}"));
    }
    let log = vm.log();
    if let Some(line) = log
        .lines()
        .find(|line| line.contains("Out of memory") || line.contains("no memory for a page"))
    {
        return Err(format!("memory ran out though swap was on: {}", line.trim()));
    }
    vm.expect("spark: nothing more to do; waiting")
}

/// Checks that the `swap` test's area is as `mkswap` made it: Linux's
/// header, with its last page, UUID and label.
fn swap_kept(disk: &DiskImage, _: &str) -> Result<(), String> {
    let mut page = [0; 4096];
    std::fs::File::open(&disk.path)
        .and_then(|file| std::os::unix::fs::FileExt::read_exact_at(&file, &mut page, 0))
        .map_err(|err| format!("reading {}: {err}", disk.path.display()))?;
    let word = |at: usize| u32::from_le_bytes([page[at], page[at + 1], page[at + 2], page[at + 3]]);
    let label = &page[1052..1052 + 8];
    if &page[4086..] != b"SWAPSPACE2"
        || word(1024) != 1
        || u64::from(word(1028)) != SWAP_KIB / 4 - 1
        || label != b"SWAPTEST"
    {
        return Err(format!("{}: the swap area's header changed", disk.path.display()));
    }
    Ok(())
}

/// Checks that the replay was committed, the superblock naming no log,
/// and that Linux's `btrfs check` passes ([`btrfs_checked`]).
fn btrfs_replayed(disk: &DiskImage, log: &str) -> Result<(), String> {
    let mut root = [0; 8];
    std::fs::File::open(&disk.path)
        .and_then(|file| std::os::unix::fs::FileExt::read_exact_at(&file, &mut root, 0x1_0060))
        .map_err(|err| format!("reading {}: {err}", disk.path.display()))?;
    if u64::from_le_bytes(root) != 0 {
        return Err(format!("{} still names a log to replay", disk.path.display()));
    }
    btrfs_checked(disk, log)
}

/// The `disk-errors` test: the reads and writes of [`ERROR_DISKS`]'s
/// errors, each tried again by the kernel, up to five times: the SATA
/// disk's after recovering the port, which QEMU's AHCI disk stops for an
/// aborted command, and the NVMe disk's at once, which QEMU's controller
/// fails as a media error without Do Not Retry.
fn disk_errors(vm: &mut Vm, case: &Case) -> Result<(), String> {
    disks_found(vm, case)?;
    vm.expect_ahead("spark: started /system/tests/storage as process ")?;
    for name in disk_names(case.disks) {
        for line in [
            "a read of sector 6000, which fails once, reads what it holds",
            "a read of sector 10000, which always fails, fails with io",
            "a read up to sector 10000 ends short, after 65536 bytes",
            "a write of sector 12000, which always fails, fails with io",
            "reads and writes elsewhere work after the errors",
        ] {
            vm.expect(&format!("storage: /devices/{name}: {line}"))?;
        }
    }
    storage_end(vm, "errors")?;
    // The first read failed once and then worked; each of the others
    // went five times.
    let log = vm.log();
    let errors = log.matches("Disk: sda: an error stopped its port (status ").count();
    if errors != 1 + 5 * 3 {
        return Err(format!("the kernel recovered sda's port {errors} times, not 16"));
    }
    if !log.contains("; it runs again (16 errors since boot)") || log.contains("the disk is gone") {
        return Err("the kernel did not recover sda's port every time".into());
    }
    // Each disk's failed requests are logged, with what the NVMe
    // controller said.
    for (name, read, write) in [
        ("sda", "an I/O error", "an I/O error"),
        ("nvme0n1", "unrecovered read error", "write fault"),
    ] {
        for line in [
            format!(
                "Disk: {name}: a read of 8 sectors from sector 10000 failed after 5 tries: {read}"
            ),
            format!(
                "Disk: {name}: a read of 128 sectors from sector 10000 failed after 5 tries: {read}"
            ),
            format!(
                "Disk: {name}: a write of 8 sectors from sector 12000 failed after 5 tries: {write}"
            ),
        ] {
            if !log.contains(&line) {
                return Err(format!("the kernel never said \"{line}\""));
            }
        }
        if log.matches(&format!("Disk: {name}: a ")).count() != 3 {
            return Err(format!("the kernel logged other failures of {name}"));
        }
    }
    Ok(())
}

fn rcu(vm: &mut Vm, case: &Case) -> Result<(), String> {
    sched_case(vm, case, "rcu", "freed by deferred calls, none too early")
}

fn oom(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("selftest oom: an app runs the machine out of memory")?;
    vm.expect("Out of memory: stopped domain `oom-app` (app class")?;
    vm.expect("selftest oom: a service runs the machine out of memory while another app runs")?;
    vm.expect("Out of memory: stopped domain `oom-app2` (app class")?;
    vm.expect("Out of memory: stopped domain `oom-service` (service class")?;
    vm.expect("Out of memory: restarting domain `oom-service`")?;
    selftest_passed(vm, "oom")?;
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

/// Spark supervises `hog`, which takes memory until the out-of-memory
/// policy stops its domain: Spark sees it end as stopped by the policy and
/// starts it again in the same domain, after a wait that doubles when it
/// happens again soon.
fn spark_oom(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("spark: 1 services in /system/tests/services, 1 enabled")?;
    vm.expect("Domains: `spark` made domain `hog` below `services` (service class, weight 100)")?;
    vm.expect("spark: started hog (/system/tests/posix/hog) as process ")?;
    // Spark copies the program's own lines into the log when it reads
    // them, which may be after the kernel's line that stops it (as under
    // KVM), so each round looks only for the kernel's lines and Spark's.
    for wait in ["0.1", "0.2"] {
        vm.expect("Out of memory: stopped domain `hog` (service class")?;
        vm.expect("spark: hog (process ")?;
        vm.expect(" was ended by signal 9 (stopped by the out-of-memory policy)")?;
        vm.expect(&format!("spark: starting hog again in {wait} s"))?;
        vm.expect("spark: started hog (/system/tests/posix/hog) as process ")?;
    }
    if !vm.log().contains("hog: taking memory") {
        return Err("the log does not show hog's own line, \"hog: taking memory\"".into());
    }
    Ok(())
}

/// The `logging` test: logd(8) starts with the services and keeps the
/// kernel log; logtest (userspace/posix/logtest.c) checks what log(1),
/// journalctl(1) and dmesg(1) show of it, and that logd started again
/// keeps no record twice (ADR 0210).
fn logging(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_anywhere("logd: keeping the log in /system/state/log")?;
    vm.expect_ahead("spark: started /system/tests/posix/logtest as process ")?;
    let code = program_line(vm, "(/system/tests/posix/logtest) exited with code ")?;
    let log = vm.log();
    let failed: Vec<&str> =
        log.lines().filter(|line| line.contains("logtest: FAILED")).map(str::trim).collect();
    if !failed.is_empty() {
        return Err(format!("logtest failed: {}", failed.join("; ")));
    }
    if code != "0x0" || !log.contains("logtest: every check passed") {
        return Err(format!("logtest exited with code {code}"));
    }
    // Spark goes on supervising the services: no line ends the boot.
    vm.expect_anywhere("logd: keeping the log in /system/state/log, after record ")
}

/// The `principals` test: Spark starts principals
/// (userspace/posix/principals.c) as root with the names capability,
/// which starts itself as bob and as alice, each with a root of their own
/// name, and checks the second gate between them (ADR 0214), then as
/// carol, whom it ends (ADR 0220).
fn principals(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_ahead("spark: started /system/tests/posix/principals as process ")?;
    let code = program_line(vm, "(/system/tests/posix/principals) exited with code ")?;
    let log = vm.log();
    let failed: Vec<&str> =
        log.lines().filter(|line| line.contains("principals: FAILED")).map(str::trim).collect();
    if !failed.is_empty() {
        return Err(format!("principals failed: {}", failed.join("; ")));
    }
    if code != "0x0" || !log.contains("principals: every check passed") {
        return Err(format!("principals exited with code {code}"));
    }
    vm.expect("spark: nothing more to do; waiting")
}

/// The `services` test: Spark starts the shipped services from their
/// TOML files and servicetest (userspace/posix/servicetest.c), which
/// checks them, has Spark convert an old file, writes and edits a new one,
/// and breaks one under its running service (ADR 0216).
fn services(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_anywhere(&services_counted()?)?;
    vm.expect_ahead("spark: started /system/tests/posix/servicetest as process ")?;
    let code = program_line(vm, "(/system/tests/posix/servicetest) exited with code ")?;
    let log = vm.log();
    // The inside service's lines are Spark's copies of its output.
    let failed: Vec<&str> = log
        .lines()
        .filter(|line| {
            ["servicetest: FAILED", "inside: FAILED", "is in its view"]
                .iter()
                .any(|f| line.contains(f))
        })
        .map(str::trim)
        .collect();
    if !failed.is_empty() {
        return Err(format!("servicetest failed: {}", failed.join("; ")));
    }
    if code != "0x0" || !log.contains("servicetest: every check passed") {
        return Err(format!("servicetest exited with code {code}"));
    }
    for said in [
        "inside: every check passed",
        "spark: could not start inside: its secret token is not set: set it with `service secret \
         set inside token`",
        "spark: converted /system/settings/spark/services/legacy.service to legacy.toml; the old \
         file is legacy.service.old",
        "spark: /system/settings/spark/services/fresh.toml: line 5: restart must be always, \
         on-failure or never, not `sometimes`; it is not started",
        "spark: /system/settings/spark/services/demo.toml: line 5: restart must be always, \
         on-failure or never, not `sometimes`; it runs its last good copy",
    ] {
        if !log.contains(said) {
            return Err(format!("Spark did not say \"{said}\""));
        }
    }
    Ok(())
}

/// The `accounts` test: Spark starts the services, authd among them,
/// and accounttest (userspace/posix/accounttest.c) as root with the
/// names capability, which makes accounts with user(8), checks what
/// authd wrote and how it answers, and starts itself as alice
/// (ADR 0218); then changes, disables, renames and removes accounts
/// (ADR 0220).
fn accounts(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_anywhere("authd: 0 accounts; answering at /system/live/authd/socket")?;
    vm.expect_ahead("spark: started /system/tests/posix/accounttest as process ")?;
    let code = program_line(vm, "(/system/tests/posix/accounttest) exited with code ")?;
    let log = vm.log();
    let failed: Vec<&str> =
        log.lines().filter(|line| line.contains("accounttest: FAILED")).map(str::trim).collect();
    if !failed.is_empty() {
        return Err(format!("accounttest failed: {}", failed.join("; ")));
    }
    if code != "0x0" || !log.contains("accounttest: every check passed") {
        return Err(format!("accounttest exited with code {code}"));
    }
    // What authd did is in the audit log: the accounts it made, the
    // wrong passwords, the password changed, and the accounts changed,
    // disabled, enabled, renamed and removed, the end date, the policy.
    for said in [
        "authd: made the account alice (1000), an administrator's, for process ",
        "authd: made the account bob (1001), a Standard account, for process ",
        "authd: a wrong password for alice, from process ",
        "authd: a wrong password for nobody, from process ",
        "authd: disabled the account bob (1001), for process ",
        "authd: refused bob to process ",
        "authd: enabled the account bob, for process ",
        "authd: renamed the account bob (1001) to robert, its home /users/robert, for process ",
        "authd: removed the account robert (1001), for process ",
        "authd: changed the account bob (1001): an administrator, for process ",
        "authd: changed the account bob (1001): ended after 2020-01-01, 2 of its processes ended, \
         for process ",
        "): the account ended after 2020-01-01",
        "authd: turned the password policy on: least 8, common passwords refused, the account's \
         name refused, for process ",
        "authd: turned the password policy off, for process ",
        "authd: made the account erin (1006), a Standard account, which ends after 2099-12-31, \
         which asks for a new password at its first sign-in, for process ",
    ] {
        if !log.contains(said) {
            return Err(format!("authd did not say \"{said}\""));
        }
    }
    Ok(())
}

/// The `signin` test (ADR 0250): a machine with no account shows the
/// owner's sign-in on tty1, where alice's account is made and she is
/// signed in; signintest (userspace/posix/signintest.c), as root, then
/// makes bob, who signs in on tty2. Each sees only their own home, `who`
/// lists both, signing out brings the sign-in back, and a wrong password
/// is refused after a wait. Signed in again, bob is told of his last
/// sign-in and the wrong password since, and last, lastb and lastlog show
/// him his own sign-ins alone, and alice, through elevate, every wrong
/// password (ADR 0254). Bob's /tmp is his own, kept from one of his
/// sessions to the next, and in neither alice's view nor the system's
/// (ADR 0255). His session listens on port 8080 but not on port 80 (ADR
/// 0257). Last, alice marks bob's account to have its password changed
/// at the next sign-in, and he changes it at the console (ADR 1115). The
/// power button ends it.
fn signin(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    // tty ends its line, as GNU's does.
    answer_prompt(
        vm,
        "$",
        "clear; id; pwd; echo \"$USER $HOME $SHELL\"; tty; echo \"tty $(tty | wc -l) line\"",
    )?;
    vm.expect_screen(&[
        "uid=1000(alice) gid=1000(alice) groups=1000(alice),10(admins)",
        "alice /users/alice /system/commands/nukesh",
        "/devices/pts/",
        "tty 1 line",
    ])?;
    bob_signs_in(vm)?;
    // Which pseudo-terminals the consoles got depends on what opened one
    // first; signintest checks that they differ.
    vm.expect_anywhere("signintest: alice on pts/")?;
    vm.expect_anywhere("signintest: every check passed")?;
    // Each is themself, and alice's home is closed to bob.
    answer_prompt(vm, "$", "clear; id; ls /users/alice; echo \"status $?\"; who")?;
    vm.expect_screen(&[
        "uid=1001(bob) gid=1001(bob) groups=1001(bob)",
        "cannot open directory '/users/alice': Permission denied",
        "status 2",
        "alice    pts/",
        "bob      pts/",
    ])?;
    // His session's root holds no control right: he mounts on /tmp and
    // unmounts /processes for no one.
    answer_prompt(vm, "$", "clear; /system/tests/posix/signintest mount")?;
    vm.expect_screen(&["signintest-mount: every check passed"])?;
    // His session uses the network as anyone may on Linux: it listens on
    // port 8080 and connects to it, but not on port 80 (ADR 0257).
    answer_prompt(vm, "$", "clear; /system/tests/posix/signintest network")?;
    vm.expect_screen(&["signintest-network: every check passed"])?;
    // His /tmp is his own (ADR 0255): his, mode 1777, and what he leaves
    // there is in no one else's.
    answer_prompt(
        vm,
        "$",
        "clear; echo 'tea party' > /tmp/note; ls -ld /tmp | cut -c1-10; stat -c '%U' /tmp",
    )?;
    vm.expect_screen(&["drwxrwxrwt", "bob"])?;
    // The log is for administrators (ADR 0252). Bob reads his own
    // programs' records alone, with a hint unless -q, and the kernel log
    // and the audit log are refused him.
    answer_prompt(
        vm,
        "$",
        "clear; logger -t mine 'a line of bob'; sleep 2; log; echo \"records $(log -q | wc -l)\"",
    )?;
    vm.expect_screen(&[
        "Hint: you see only the records of your own programs.",
        " mine[",
        "]: a line of bob",
        "records 1",
    ])?;
    answer_prompt(vm, "$", "clear; dmesg; echo \"dmesg $?\"; log --audit; echo \"audit $?\"")?;
    vm.expect_screen(&[
        "dmesg: the kernel log is for administrators: run elevate dmesg",
        "dmesg 1",
        "log: the audit log is for administrators: run it with elevate",
        "audit 1",
    ])?;
    // Bob signs out, and the sign-in comes back on a clear screen. A name
    // that is no account's fails as a wrong password does; a wrong
    // password then waits and fails, and the right one signs him in
    // again, told of his last sign-in and of the wrong one since (ADR
    // 0254).
    answer_prompt(vm, "$", "clear; exit")?;
    vm.expect_anywhere("authd: bob signed out on pts/")?;
    answer_prompt(vm, "Name:", "nobody")?;
    answer_prompt(vm, "Password:", "dormouse")?;
    vm.expect_anywhere("authd: a wrong password for nobody, from process ")?;
    vm.expect_screen(&["The name or the password is wrong."])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", "cheshire cat")?;
    vm.expect_anywhere("authd: a wrong password for bob, from process ")?;
    vm.expect_screen(&["The name or the password is wrong."])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", "white rabbit")?;
    vm.expect_screen(&[
        "Last sign-in: ",
        "Since then, 1 wrong password was typed for bob, the last on ",
    ])?;
    // His /tmp outlived his first session, as tmux's sockets must.
    answer_prompt(vm, "$", "clear; whoami; cat /tmp/note")?;
    vm.expect_screen(&["bob", "tea party"])?;
    // His sign-ins are his to read, and only his: the session that runs,
    // the one before, the computer's start, the wrong password, and his
    // last sign-in, each with a hint that an administrator sees all.
    answer_prompt(
        vm,
        "$",
        "clear; last; echo \"alice $(last 2>/dev/null | grep -c alice) wrong $(lastb 2>/dev/null \
         | grep -c '^bob ')\"; lastlog 2>/dev/null",
    )?;
    vm.expect_screen(&[
        "Hint: you see only your own sign-ins.",
        "still logged in",
        "reboot   system boot",
        "still running",
        "sign-in records begin ",
        "alice 0 wrong 1",
        "Username         Port     From             Latest",
        "bob              pts/",
    ])?;
    vm.expect_screen_without("nobody")?;
    // Back on tty1, alice's session ran on through all of it. Through
    // elevate she reads every wrong password, the name with no account
    // too.
    vm.press(&["alt-f1"])?;
    answer_prompt(
        vm,
        "$",
        "clear; ls /users/bob; echo \"status $?\"; echo 'queen of hearts' | elevate -S lastb -R",
    )?;
    vm.expect_screen(&[
        "cannot open directory '/users/bob': Permission denied",
        "status 2",
        "bob      pts/",
        "nobody   pts/",
    ])?;
    vm.expect_screen_without("Hint:")?;
    // Bob's note is in neither her /tmp nor the system's, which elevate
    // sees; root finds it at its real path.
    answer_prompt(
        vm,
        "$",
        "clear; cat /tmp/note; echo 'queen of hearts' | elevate -S test -e /tmp/note; echo \
         \"system $?\"; echo 'queen of hearts' | elevate -S cat /system/live/authd/tmp/1001/note",
    )?;
    vm.expect_screen(&["cat: /tmp/note: No such file or directory", "system 1", "tea party"])?;
    // Alice shares a folder with bob through access lists (ADR 0256): he
    // may pass through her home without reading it, read what she shares,
    // and write what she makes in the folder after, which takes its
    // default list, and the umask has no say.
    answer_prompt(
        vm,
        "$",
        "clear; cd; mkdir shared; echo 'drink me' > shared/bottle; setfacl -m u:bob:x .; \
         setfacl -m u:bob:rx shared; setfacl -m u:bob:r shared/bottle; setfacl -d -m u:bob:rw \
         shared; echo 'eat me' > shared/cake; getfacl shared/cake",
    )?;
    vm.expect_screen(&[
        "# file: shared/cake",
        "# owner: alice",
        "user::rw-",
        "user:bob:rw-",
        "group::r-x",
        "#effective:r--",
        "mask::rw-",
        "other::r--",
    ])?;
    vm.press(&["alt-f2"])?;
    answer_prompt(
        vm,
        "$",
        "clear; cat /users/alice/shared/bottle; ls /users/alice; echo 'and more' >> \
         /users/alice/shared/cake; cat /users/alice/shared/cake; echo spilt > \
         /users/alice/shared/bottle; echo \"listed $(ls /users/alice/shared | tr '\\n' ' ')\"",
    )?;
    vm.expect_screen(&[
        "drink me",
        "cannot open directory '/users/alice': Permission denied",
        "eat me",
        "and more",
        "/users/alice/shared/bottle: Permission denied",
        "listed bottle cake",
    ])?;
    marked_account_signs_in(vm)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// The last part of the `signin` test (ADR 1115): alice marks bob's
/// account to have its password changed at its next sign-in, and he,
/// signed out, is asked for his current password and a new one twice
/// before his shell starts. The mark is gone then, and the new password,
/// one that is neither short nor common so that no question comes, signs
/// him in with nothing asked.
fn marked_account_signs_in(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["alt-f1"])?;
    answer_prompt(
        vm,
        "$",
        "clear; echo 'queen of hearts' | elevate -S user set --change-password bob",
    )?;
    vm.expect_screen(&["bob is changed: asks for a new password at its next sign-in."])?;
    vm.press(&["alt-f2"])?;
    answer_prompt(vm, "$", "clear; exit")?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", "white rabbit")?;
    vm.expect_screen(&["The password of bob must be changed now, before this session starts."])?;
    answer_prompt(vm, "Current password:", "white rabbit")?;
    answer_prompt(vm, "New password:", "violet-otter-42")?;
    answer_prompt(vm, "The same again:", "violet-otter-42")?;
    vm.expect_screen(&["The password of bob is changed."])?;
    vm.expect_anywhere(
        "authd: the password of bob was changed, as its next sign-in asked, by process ",
    )?;
    answer_prompt(vm, "$", "echo \"signed in as $(whoami)\"")?;
    vm.expect_screen(&["signed in as bob"])?;
    // The mark is gone, as authd says.
    vm.press(&["alt-f1"])?;
    answer_prompt(
        vm,
        "$",
        "clear; echo 'queen of hearts' | elevate -S user show --json bob | grep -o \
         '\"change_password\":[a-z]*'",
    )?;
    vm.expect_screen(&["\"change_password\":false"])?;
    // The new password opens his account, and nothing is asked first.
    vm.press(&["alt-f2"])?;
    answer_prompt(vm, "$", "clear; exit")?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", "violet-otter-42")?;
    answer_prompt(vm, "$", "echo \"signed in as $(whoami)\"")?;
    vm.expect_screen(&["signed in as bob"])?;
    vm.expect_screen_without("must be changed now")
}

/// The start of the `signin` and `elevate` tests: the machine boots with
/// no account, so tty1 asks for its owner's, and the test makes alice's,
/// an administrator's, and signs her in.
fn owner_signs_in(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    owner_made(vm)
}

/// [`owner_signs_in`] after the kernel's report: tty1 asks for the owner's
/// account, and the test makes alice's and signs her in. The installed
/// image carries no user test programs, which the report names, so a test
/// of that image begins here.
fn owner_made(vm: &mut Vm) -> Result<(), String> {
    vm.expect("Boot complete.")?;
    vm.expect_anywhere("authd: 0 accounts; answering at /system/live/authd/socket")?;
    vm.expect_anywhere("consoled: started /system/commands/login on tty1 as process ")?;
    // No account can sign in yet: the owner's comes first.
    vm.expect_screen(&[
        &format!("{RELEASE} {VERSION}"),
        "This computer has no account yet: make yours, the owner's,",
    ])?;
    answer_prompt(vm, "Name:", "alice")?;
    answer_prompt(vm, "Full name (may be empty):", "Alice Liddell")?;
    answer_prompt(vm, "New password:", "queen of hearts")?;
    answer_prompt(vm, "The same again:", "queen of hearts")?;
    vm.expect_anywhere("authd: made the account alice (1000), an administrator's, for process ")?;
    vm.expect_anywhere("authd: alice signed in on pts/")?;
    vm.expect_screen(&["Made alice, number 1000, home /users/alice"])
}

/// The `startup-trouble` test (ADR 0253): the computer starts as from its
/// boot menu's startup-trouble entry, so tty1's sign-in shows that menu
/// first. With no account there is no password to reset; signing in
/// makes alice's, the owner's. Signed out, the menu comes back and resets
/// her password: the old one no longer opens her account, the new one
/// does, and she is told so once. The menu then powers the computer off.
fn startup_trouble(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_anywhere("authd: 0 accounts; answering at /system/live/authd/socket")?;
    vm.expect_screen(&[
        &format!("{RELEASE} {VERSION}"),
        "Startup trouble: this computer was started from its boot menu's",
        "1  Reset an administrator's password",
        "4  Power off",
    ])?;
    answer_prompt(vm, "Choose 1 to 4:", "1")?;
    vm.expect_screen(&["No administrator's account yet: signing in makes the owner's."])?;
    answer_prompt(vm, "Choose 1 to 4:", "2")?;
    answer_prompt(vm, "Name:", "alice")?;
    answer_prompt(vm, "Full name (may be empty):", "Alice Liddell")?;
    answer_prompt(vm, "New password:", "queen of hearts")?;
    answer_prompt(vm, "The same again:", "queen of hearts")?;
    vm.expect("authd: alice signed in on pts/")?;
    answer_prompt(vm, "$", "exit")?;
    vm.expect("authd: alice signed out on pts/")?;
    // The menu comes back with the sign-in, and resets her password.
    answer_prompt(vm, "Choose 1 to 4:", "1")?;
    vm.expect_screen(&["Administrators: alice"])?;
    answer_prompt(vm, "Whose password?", "alice")?;
    answer_prompt(vm, "New password:", "march hare")?;
    answer_prompt(vm, "The same again:", "march hare")?;
    vm.expect("authd: the password of alice was reset from the startup-trouble menu, by process ")?;
    vm.expect_screen(&["The password of alice is reset."])?;
    // The old password opens nothing now; the new one does, and she is
    // told what happened, once.
    answer_prompt(vm, "Choose 1 to 4:", "2")?;
    answer_prompt(vm, "Name:", "alice")?;
    answer_prompt(vm, "Password:", "queen of hearts")?;
    vm.expect("authd: a wrong password for alice, from process ")?;
    vm.expect_screen(&["The name or the password is wrong."])?;
    answer_prompt(vm, "Name:", "alice")?;
    answer_prompt(vm, "Password:", "march hare")?;
    vm.expect("authd: alice signed in on pts/")?;
    vm.expect_screen(&["Your password was reset from the startup-trouble menu on "])?;
    answer_prompt(vm, "$", "exit")?;
    vm.expect("authd: alice signed out on pts/")?;
    // Signed in again, on a cleared console, she is not told twice.
    answer_prompt(vm, "Choose 1 to 4:", "2")?;
    answer_prompt(vm, "Name:", "alice")?;
    answer_prompt(vm, "Password:", "march hare")?;
    answer_prompt(vm, "$", "whoami")?;
    vm.expect_screen(&["alice"])?;
    vm.expect_screen_without("was reset")?;
    answer_prompt(vm, "$", "exit")?;
    answer_prompt(vm, "Choose 1 to 4:", "4")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Bob, whom signintest made once alice was, signs in on the second
/// console.
fn bob_signs_in(vm: &mut Vm) -> Result<(), String> {
    vm.expect_anywhere("signintest: bob is made")?;
    vm.press(&["alt-f2"])?;
    vm.expect_anywhere("consoled: started /system/commands/login on tty2 as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION}")])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", "white rabbit")?;
    vm.expect_anywhere("authd: bob signed in on pts/")
}

/// The `elevate` test (ADR 0219): alice, the owner and an administrator,
/// and bob, who is not one, sign in as in `signin`. Bob cannot elevate.
/// Alice types her password once on tty1 and runs commands as root, with
/// root's environment and the fixed path, and reads what only root
/// reads; Ctrl+C stops an elevated command, an elevated shell runs on a
/// terminal of its own, `elevate -k` locks the pane again, `-n` will not
/// ask for the password, and a wrong one is asked again. authd's audit
/// lines say each time. Alice disables bob's account, which ends his
/// session at once and keeps him out until she enables it (ADR 0220),
/// but not her own. Through elevate she reads everyone's sign-ins (ADR
/// 0254), and listens on port 80 (ADR 0257). The power button ends it.
fn elevate(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    bob_signs_in(vm)?;
    vm.expect_anywhere("signintest: every check passed")?;
    // Bob is no administrator: refused before any password, and logged.
    answer_prompt(vm, "$", "clear; elevate id -u; echo \"status $?\"; sudo -l")?;
    vm.expect_screen(&[
        "elevate: bob is not an administrator: only members of the admins group may elevate",
        "status 1",
        "User bob is not an administrator, and may not elevate",
    ])?;
    vm.expect_anywhere("authd: bob, not an administrator, asked to elevate on pts/")?;
    // Alice, on tty1, types her password once for that pane, at the
    // console's own prompt on the bottom line (ADR 0251). What she typed
    // first goes when she presses Ctrl+Alt+Delete, and none of it reaches
    // her shell.
    vm.press(&["alt-f1"])?;
    vm.expect_anywhere("consoled: asking for passwords on the consoles for authd")?;
    answer_prompt(vm, "$", "clear; cat /system/state/authd/passwords; elevate id")?;
    vm.expect_screen(&["[elevate] Password for alice, to run /system/commands/id:"])?;
    vm.type_text("mad hatter")?;
    vm.press(&["ctrl-alt-delete"])?;
    answer_prompt(vm, "to run /system/commands/id:", "queen of hearts")?;
    vm.expect_anywhere("authd: alice elevated on pts/")?;
    vm.expect_anywhere("(password typed): process ")?;
    vm.expect_screen(&[
        "cat: /system/state/authd/passwords: Permission denied",
        "uid=0(root) gid=0(root)",
    ])?;
    vm.expect_screen_without("hatter")?;
    vm.expect_screen_without("queen")?;
    // Within the 15 minutes the pane asks no more: sudo, root's
    // environment with the fixed path, and what only root reads.
    answer_prompt(
        vm,
        "$",
        "clear; sudo whoami; elevate env | sort; elevate cut -c1-13 /system/state/authd/passwords",
    )?;
    vm.expect_screen(&[
        "root",
        "HOME=/",
        "LOGNAME=root",
        "PATH=/system/commands:/applications/commands",
        "SUDO_USER=alice",
        "USER=root",
        "alice:$argon2",
        "bob:$argon2id",
    ])?;
    vm.expect_anywhere("(unlocked): process ")?;
    vm.expect_anywhere("authd: alice's elevated process ")?;
    // The kernel log and the audit log are hers through elevate (ADR
    // 0252); the brackets keep the command line itself from matching.
    answer_prompt(
        vm,
        "$",
        "clear; elevate dmesg | grep -m1 -o 'authd: alice elevat[e]d on'; elevate log -q --audit \
         | grep -c 'alice elevat[e]d' | sed 's/^[1-9][0-9]*$/audited/'",
    )?;
    vm.expect_screen(&["authd: alice elevated on", "audited"])?;
    // An elevated command has the network as root has it: it listens on
    // port 80 too (ADR 0257).
    answer_prompt(vm, "$", "clear; elevate /system/tests/posix/signintest network --low")?;
    vm.expect_screen(&["signintest-network-elevated: every check passed"])?;
    // Ctrl+C reaches the elevated command through its own terminal.
    answer_prompt(vm, "$", "clear; elevate sleep 1000; echo \"status $?\"")?;
    vm.expect_anywhere("runs /system/commands/sleep 1000, for process ")?;
    std::thread::sleep(Duration::from_secs(1));
    vm.press(&["ctrl-c"])?;
    vm.expect_screen(&["status 130"])?;
    // An elevated shell: root's, marked by its prompt, on a terminal of
    // its own.
    answer_prompt(vm, "$", "clear; elevate -s")?;
    answer_prompt(vm, "#", "clear; echo \"id $(id -u)\"; tty; exit")?;
    vm.expect_screen(&["id 0", "/devices/pts/"])?;
    // Locked again: -n will not ask, and a wrong password is asked again.
    answer_prompt(vm, "$", "clear; elevate -k; elevate -n true; echo \"status $?\"")?;
    vm.expect_screen(&["a password is needed, and -n says not to ask for one", "status 1"])?;
    answer_prompt(vm, "$", "clear; sudo true; echo \"status $?\"")?;
    answer_prompt(vm, "to run /system/commands/true:", "cheshire cat")?;
    vm.expect_anywhere("authd: a wrong password for alice, from process ")?;
    vm.expect_screen(&["Sorry, try again."])?;
    answer_prompt(vm, "to run /system/commands/true:", "queen of hearts")?;
    vm.expect_screen(&["Sorry, try again.", "status 0"])?;
    // Esc closes the prompt, and elevate says no password was typed;
    // with -S it reads the password itself, from its input.
    answer_prompt(vm, "$", "clear; elevate -k; elevate true; echo \"status $?\"")?;
    vm.expect_screen(&["to run /system/commands/true:"])?;
    vm.press(&["esc"])?;
    vm.expect_screen(&["elevate: no password was typed", "status 1"])?;
    answer_prompt(
        vm,
        "$",
        "clear; echo 'queen of hearts' | elevate -S whoami; echo \"status $?\"",
    )?;
    vm.expect_screen(&["root", "status 0"])?;
    // Ctrl+Alt+Delete with no prompt: consoled's own menu. Esc closes it;
    // Enter shows the sign-in on a console where nobody is signed in,
    // tty3, as alice is on tty1 and bob on tty2.
    vm.press(&["ctrl-alt-delete"])?;
    vm.expect_screen(&["Ctrl+Alt+Delete    Enter: sign in    R: restart    P: power off"])?;
    vm.press(&["esc"])?;
    vm.expect_screen_without("Enter: sign in")?;
    vm.press(&["ctrl-alt-delete"])?;
    vm.expect_screen(&["Enter: sign in"])?;
    vm.press(&["ret"])?;
    vm.expect_anywhere("consoled: Ctrl+Alt+Delete menu: sign-in on tty3")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION}"), "Name:"])?;
    // Disabling bob's account ends his session on tty2 at once, and he
    // cannot sign in again until it is enabled (ADR 0220); alice's own is
    // another administrator's to disable.
    vm.press(&["alt-f1"])?;
    answer_prompt(
        vm,
        "$",
        "clear; echo 'queen of hearts' | elevate -S user disable alice; elevate user disable bob",
    )?;
    vm.expect_screen(&[
        "user: alice is the account you are signed in with: another administrator disables it",
        "bob is disabled: ",
        " of its processes ended. user enable bob enables it again.",
    ])?;
    vm.expect_anywhere("authd: disabled the account bob (1001), for process ")?;
    vm.expect_anywhere("authd: bob signed out on pts/")?;
    vm.press(&["alt-f2"])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", "white rabbit")?;
    vm.expect_screen(&[
        "The account bob is disabled: an administrator enables it with elevate user enable bob.",
    ])?;
    vm.expect_anywhere("authd: refused bob to process ")?;
    vm.press(&["alt-f1"])?;
    answer_prompt(vm, "$", "clear; elevate user enable bob")?;
    vm.expect_screen(&["bob is enabled again."])?;
    vm.press(&["alt-f2"])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", "white rabbit")?;
    answer_prompt(vm, "$", "clear; echo \"back $(id -un)\"")?;
    vm.expect_screen(&["back bob"])?;
    // An administrator reads everyone's sign-ins (ADR 0254): bob's that
    // runs, the one disabling ended, alice's, the computer's start, and
    // each account's last, root's never.
    vm.press(&["alt-f1"])?;
    answer_prompt(
        vm,
        "$",
        "clear; elevate last -R; echo \"bob $(elevate last | grep -c '^bob ')\"; elevate lastlog",
    )?;
    vm.expect_screen(&[
        "alice    pts/",
        "still logged in",
        "reboot   system boot",
        "bob 2",
        "Username         Port     From             Latest",
        "root                                       **Never signed in**",
        "alice            pts/",
        "bob              pts/",
    ])?;
    vm.expect_screen_without("Hint:")?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Waits, for up to a minute, until the last line on the screen with
/// anything on it ends with `prompt`, then types `text` and Enter. Waiting
/// for the prompt itself, not text anywhere on the screen, keeps a line
/// from being typed before the program reads it: a password typed before
/// its prompt turns echo off would show.
fn answer_prompt(vm: &mut Vm, prompt: &str, text: &str) -> Result<(), String> {
    answer_prompt_within(vm, prompt, text, 60)
}

/// [`answer_prompt`], waiting up to `seconds` for the prompt.
fn answer_prompt_within(vm: &mut Vm, prompt: &str, text: &str, seconds: u64) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let screen = vm.screen()?;
        let (ready, last) = prompt_waits(&screen, prompt);
        if ready {
            return vm.type_text(&format!("{text}\n"));
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "the screen does not end with the prompt \"{prompt}\"; its last line: {last}"
            ));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Whether the last line of `screen` with anything on it is `prompt`
/// waiting for a line, and that line as [`answer_prompt`] reads it.
///
/// The cursor's block, after the prompt, reads as no character: `?`.
/// Nukesh's right prompt (how long the last command took, the jobs) sits
/// after a wide gap at the line's end: it is not the prompt's end. On an
/// empty line nukesh may show, faded, the command usually run next or a
/// failed one fixed (ADR 0280): the cursor then stands on the hint's first
/// letter, right after the prompt and its space, and nothing is typed yet.
/// A hint longer than the screen is wide goes on over the lines below, none
/// of them longer than the prompt's.
fn prompt_waits(screen: &[String], prompt: &str) -> (bool, String) {
    let shown = |line: &str| {
        let line = line.trim_end();
        let line = line.split("      ").next().unwrap_or(line).trim_end();
        line.strip_suffix('?').unwrap_or(line).trim_end().to_string()
    };
    let lines: Vec<String> = screen.iter().map(|line| shown(line)).collect();
    let Some(end) = lines.iter().rposition(|line| !line.is_empty()) else {
        return (false, String::new());
    };
    let cursor = format!("{prompt} ?");
    let hinted = lines[..=end].iter().rposition(|line| line.contains(&cursor)).is_some_and(|at| {
        lines[at + 1..=end].iter().all(|line| !line.is_empty() && line.len() <= lines[at].len())
    });
    let last = lines[end].clone();
    (last.ends_with(prompt) || hinted, last)
}

/// Types `command` after the prompt, and waits for up to `seconds` until it
/// has run: the shell then prints a line of its own, `ran-` and a number
/// that the typed text spells with a command, so that the echo of the typed
/// text cannot be taken for it. Waiting for the prompt alone is not enough
/// after a long command: the echo of what was typed is slow under
/// emulation, and the line it has reached can end in a `$`, as the prompt
/// does, before the whole of it is there.
fn run_within(vm: &mut Vm, command: &str, seconds: u64) -> Result<(), String> {
    static RUNS: AtomicU32 = AtomicU32::new(0);
    let n = RUNS.fetch_add(1, Ordering::Relaxed);
    answer_prompt(vm, "$", &format!("{command}; echo ran-$(echo {n})"))?;
    let marker = format!("ran-{n}");
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let screen = vm.screen()?;
        if screen.iter().any(|line| line.trim() == marker) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return screen_shows(&screen, &[&marker]);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Runs one step of a script on a test's disk of bundles, `sh script name`,
/// which prints the checks it makes, `ok-<name>` for each that held, and
/// then a line `name N of M`, N of its M checks having held, and waits up to
/// `seconds` for the step to end with all `checks` of them holding.
fn run_step(
    vm: &mut Vm,
    script: &str,
    name: &str,
    checks: usize,
    seconds: u64,
) -> Result<(), String> {
    run_within(vm, &format!("clear; sh {script} {name}"), seconds)?;
    vm.expect_screen(&[&format!("{name} {checks} of {checks}")])
}

/// Unlocks elevate in the pane, or keeps it unlocked for 15 minutes more,
/// asking the password if it is locked: a long step may take it from the
/// pane.
fn unlock(vm: &mut Vm) -> Result<(), String> {
    static UNLOCKS: AtomicU32 = AtomicU32::new(0);
    let n = UNLOCKS.fetch_add(1, Ordering::Relaxed);
    let marker = format!("unlocked-{n}");
    answer_prompt(vm, "$", &format!("clear; elevate -v; echo unlocked-$(echo {n})"))?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut answered = false;
    loop {
        let screen = vm.screen()?;
        if screen.iter().any(|line| line.trim() == marker) {
            return Ok(());
        }
        if !answered && screen.iter().any(|line| line.contains("to unlock elevate in this pane")) {
            // Not by `answer_prompt`: the question is not the screen's end
            // for somebody who has a security key.
            vm.type_text("queen of hearts\n")?;
            answered = true;
        }
        if Instant::now() >= deadline {
            return screen_shows(&screen, &[&marker]);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Types `command`, which runs a command of a catalog bundle, and answers
/// the question that the first run of such a command asks, if it asks it,
/// with `a` for always, until the screen shows `needle`, for up to
/// `seconds`.
fn run_answering_until(
    vm: &mut Vm,
    command: &str,
    needle: &str,
    seconds: u64,
) -> Result<(), String> {
    answer_prompt(vm, "$", command)?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut answered = false;
    loop {
        let screen = vm.screen()?;
        if screen.iter().any(|line| line.contains(needle)) {
            return Ok(());
        }
        if !answered && screen.iter().any(|line| line.contains("A: always")) {
            vm.type_text("a")?;
            answered = true;
        }
        if Instant::now() >= deadline {
            return screen_shows(&screen, &[needle]);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The `views` test: Spark starts views (userspace/posix/views.c) as
/// root with the names capability, which builds a view for alice as
/// authd will build a session's and starts itself as alice in it
/// (ADR 0215).
fn views(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_ahead("spark: started /system/tests/posix/views as process ")?;
    let code = program_line(vm, "(/system/tests/posix/views) exited with code ")?;
    let log = vm.log();
    let failed: Vec<&str> =
        log.lines().filter(|line| line.contains("views: FAILED")).map(str::trim).collect();
    if !failed.is_empty() {
        return Err(format!("views failed: {}", failed.join("; ")));
    }
    // Alice's run and root's each say so.
    if code != "0x0" || log.matches("views: every check passed").count() != 2 {
        return Err(format!("views exited with code {code}"));
    }
    vm.expect("spark: nothing more to do; waiting")
}

/// Spark starts two services that check the network capabilities they
/// got (userspace/spark/tests/services/network), both netgrant
/// (userspace/posix/netgrant.c): `granted` asks to connect out and to
/// listen on ports 8000 to 8009 and 9000, `none` for nothing.
fn spark_network(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("spark: 2 services in /system/tests/services/network, 2 enabled")?;
    // The two run at once, so their lines are read from the whole log.
    for (name, said) in [
        (
            "granted",
            "netgrant: Spark gave it the network to connect out and to listen on ports \
             8000-8009 and 9000",
        ),
        ("none", "netgrant: Spark gave it no network"),
    ] {
        vm.expect_ahead(&format!("{name}: netgrant: done"))?;
        vm.expect_ahead(&format!("spark: {name} (process "))?;
        let log = vm.log();
        let lines: Vec<&str> =
            log.lines().filter(|line| line.contains(&format!("{name}: netgrant: "))).collect();
        if let Some(failed) = lines.iter().find(|line| line.contains("FAILED")) {
            return Err(format!("the {name} service failed: {}", failed.trim()));
        }
        for needle in [said, "netgrant: every check passed"] {
            if !lines.iter().any(|line| line.contains(needle)) {
                return Err(format!("the {name} service never said \"{needle}\""));
            }
        }
    }
    let log = vm.log();
    for name in ["granted", "none"] {
        let ended = log
            .lines()
            .find_map(|line| line.split(&format!("spark: {name} (process ")).nth(1))
            .unwrap_or_default();
        if !ended.contains(") exited with code 0x0") {
            return Err(format!("the {name} service ended: {ended}"));
        }
    }
    Ok(())
}

/// Spark supervises five services: `stubborn` ignores SIGTERM, so 5 s
/// after `service stubborn restart`, and again after `stop`, Spark stops
/// its domain; `leaver` ends and leaves a process in its domain, which
/// Spark stops; `polite` and `deaf` stop with SIGINT and 2 s, their
/// files' `[stop]` (ADR 0477): polite ends on SIGINT, and deaf, which
/// ignores it, is ended 2 s after the stop, not 5; `driver` makes the
/// requests and powers the machine off.
fn spark_stop(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("spark: 5 services in /system/tests/services/stop, 5 enabled")?;
    vm.expect("spark: started leaver (/system/commands/nukesh) as process ")?;
    vm.expect("spark: started stubborn (/system/commands/nukesh) as process ")?;
    vm.expect("spark: started driver (/system/commands/nukesh) as process ")?;
    vm.expect("spark: asked to restart stubborn")?;
    vm.expect("spark: stubborn did not end in 5 s; stopping its domain")?;
    vm.expect("spark: stubborn (process ")?;
    vm.expect(" was ended by signal 9")?;
    vm.expect("spark: starting stubborn again in 0.1 s")?;
    vm.expect("spark: started stubborn (/system/commands/nukesh) as process ")?;
    vm.expect("spark: asked to stop stubborn")?;
    vm.expect("spark: stubborn did not end in 5 s; stopping its domain")?;
    vm.expect(" was ended by signal 9")?;
    vm.expect("stops with SIGINT, then ends it after 2 s")?;
    vm.expect("spark: asked to stop polite")?;
    vm.expect("spark: polite (process ")?;
    vm.expect(") exited with code 0x0")?;
    vm.expect("spark: asked to stop deaf")?;
    vm.expect("spark: deaf did not end in 2 s; stopping its domain")?;
    vm.expect(" was ended by signal 9")?;
    vm.expect("driver:  [ - ]  deaf")?;
    vm.expect("driver:  [ - ]  stubborn")?;
    vm.expect("driver:    Active: inactive (dead)")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)?;
    // leaver's lines come whenever it ends, among the others.
    let log = vm.log();
    for line in [
        "leaver: left",
        "polite: asked",
        "spark: leaver (process ",
        "spark: leaver left 1 thread behind; stopping its domain",
        "stubborn: up",
    ] {
        if !log.contains(line) {
            return Err(format!("the log does not show \"{line}\""));
        }
    }
    // Spark's own lines: `service restart` waits, and the driver passes on
    // what Spark tells it, so its log has the same words after `driver:`.
    if log.contains("spark: starting leaver again")
        || log.matches("spark: starting stubborn again").count() != 1
    {
        return Err("a service was started again that should not have been".into());
    }
    Ok(())
}

/// The `service-graph` test (ADR 0470, ADR 0471, ADR 0472, ADR 0473):
/// graphtest (userspace/posix/graphtest.c) writes services that name each
/// other and checks what `service` says of them, how it waits and how a
/// change is tried with an undo, and what the view of a service holds of
/// the disks and the processes; the log holds Spark's side of each step,
/// and shutting down stops g-web before g-db, which it requires.
fn service_graph(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect_ahead("spark: started /system/tests/posix/graphtest as process ")?;
    vm.expect("spark: g-db is ready (listening on 7001) ")?;
    vm.expect("spark: started g-web (/system/tests/posix/graphtest) as process ")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)?;
    let log = vm.log();
    let failed: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("graphtest: FAILED") || line.contains("status never said"))
        .map(str::trim)
        .collect();
    if !failed.is_empty() {
        return Err(format!("graphtest failed: {}", failed.join("; ")));
    }
    if !log.contains("graphtest: every check passed") {
        return Err("graphtest did not pass every check".into());
    }
    for said in [
        "spark: stopping g-needs: it requires g-broken, which is stopped",
        "spark: stopping g-top: it requires g-base, which was stopped",
        "spark: g-sick failed its health check (exited with code 0x1: no \
         /system/settings/g-sick-ok)",
        "spark: g-sick failed its health check 2 times in a row; restarting it",
        "spark: gave up on g-sick after 2 failed starts in a row",
        "spark: g-a and g-b wait for each other",
        "spark: not starting g-a: it waits for itself, through g-a and g-b",
        "spark: g-setup is done",
        // Changes tried with an undo (ADR 0472).
        "spark: began the trial service.g-try of /system/settings/spark/services/g-try.toml \
         for 10 s, by process ",
        "spark: undid service.g-try (g-try failed with the change): put back \
         /system/settings/spark/services/g-try.toml; restarted g-try",
        "spark: undid service.g-try (it was not kept in time): put back \
         /system/settings/spark/services/g-try.toml; restarted g-try",
        "spark: kept the trial service.g-try, by process ",
    ] {
        if !log.contains(said) {
            return Err(format!("the log does not show \"{said}\""));
        }
    }
    // At shutdown, g-web, which requires g-db, ends first.
    let ended = |name: &str| log.rfind(&format!("spark: {name} (process "));
    match (ended("g-web"), ended("g-db")) {
        (Some(web), Some(db)) if web < db => Ok(()),
        _ => Err("shutting down did not stop g-web before g-db".into()),
    }
}

fn microcode(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // The boot CPU loads microcode before anything else, so these lines
    // come before the kernel's banner.
    let module = test_microcode().len();
    vm.expect(&format!(
        "microcode: module of {module} bytes with 2 Intel updates and 0 AMD patches; CPU \
         signature {MICROCODE_SIGNATURE:#x}"
    ))?;
    // QEMU accepts the update but cannot apply it, so the revision stays.
    vm.expect(&format!("microcode: revision {MICROCODE_REVISION:#x} did not take effect"))?;
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    if !vm.log().contains("(GenuineIntel, family 0x6, model 0x5e, stepping 3, microcode revision") {
        return Err("the CPU line does not show the emulated Intel CPU".into());
    }
    vm.expect_exit(QEMU_EXIT_SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hosts_counters_are_summed_over_the_cpus_whatever_the_members_order() {
        // QEMU writes an object's members in no fixed order.
        let reply = concat!(
            r#"{"return": [{"provider": "kvm", "qom-path": "/machine/unattached/device[0]", "#,
            r#""stats": [{"name": "exits", "value": 40}, {"value": 7, "name": "halt_exits"}, "#,
            r#"{"name": "halt_wait_hist", "value": [1, 2, 3]}, {"name": "guest_mode", "value": false}]}, "#,
            r#"{"stats": [{"value": 2, "name": "exits"}, {"name": "io_exits","value":5}], "#,
            r#""provider": "kvm", "qom-path": "/machine/unattached/device[1]"}]}"#,
        );
        assert_eq!(
            host_counters(reply),
            [("exits".to_string(), 42), ("halt_exits".to_string(), 7), ("io_exits".to_string(), 5)]
        );
        // QEMU without KVM counts nothing.
        assert_eq!(host_counters(r#"{"return": []}"#), []);
    }

    #[test]
    fn a_lock_report_is_told_with_its_locks() {
        let log = "\
[    5.1] Lock checker: possible deadlock: a lock is taken in interrupt handlers and with interrupts on (CPU 0)
[    5.1] Lock checker:   taking class 7 (net), taken at kernel/net/src/a.rs:10:5
[    5.1] cpu1: Net: net0 is up
[    5.1] Lock checker:   taken in an interrupt handler at kernel/a.rs:1:1, and with interrupts on at kernel/b.rs:2:2
[    5.1] Lock checker: turned off after this report
[    6.0] Lock checker: possible deadlock: two locks are taken in both orders (CPU 1)
[    6.0] Lock checker:   taking class 9 (other), taken at kernel/c.rs:3:3
";
        let said = complaint(log, None).unwrap();
        let lines: Vec<&str> = said.lines().map(str::trim).collect();
        assert_eq!(lines.len(), 3, "{said}");
        assert!(lines[0].ends_with("with interrupts on (CPU 0)"));
        assert!(lines[1].starts_with("[    5.1] Lock checker:   taking class 7"));
        assert!(lines[2].contains("with interrupts on at kernel/b.rs:2:2"));
        assert_eq!(complaint(log, Some(LOCK_CHECKER)), None, "the lockdep case seeds reports");
        let stack = "[ 1.0] Lock checker: on; every lock\n[ 2.0] radix: 3 KiB kernel stack left\n";
        assert_eq!(
            complaint(stack, None).as_deref(),
            Some("[ 2.0] radix: 3 KiB kernel stack left")
        );
        assert_eq!(
            complaint(stack, Some(LOCK_CHECKER)).as_deref(),
            Some("[ 2.0] radix: 3 KiB kernel stack left"),
            "a case that seeds one problem still has the others told"
        );
        let slow = format!("[ 90.0] Power: the power-off{SLOW_END}90 s; this log says\n");
        assert_eq!(complaint(&slow, None), None, "a slow disk is no fault");
        let stuck = format!("Power: nothing is at work{STUCK_END}the power-off");
        assert_eq!(complaint(&format!("{slow}{stuck}\n"), None), Some(stuck.clone()));
        assert_eq!(complaint(&stuck, Some(STUCK_END)), None, "the stuck-end case seeds one");
    }

    #[test]
    fn the_images_services_are_counted_from_their_files() {
        let line = services_counted().unwrap();
        let counts: Vec<usize> = line.split(' ').filter_map(|word| word.parse().ok()).collect();
        let [all, enabled] = counts[..] else { panic!("no two counts in {line}") };
        // Some are shipped disabled.
        assert!(0 < enabled && enabled < all, "{line}");
        assert_eq!(
            line,
            format!("spark: {all} services in /system/settings/spark/services, {enabled} enabled")
        );
    }

    #[test]
    fn each_kind_of_disk_has_a_number_of_its_own() {
        // A number two kinds share makes `make_disks` make each disk of the
        // one it checks later as the other: each constant of this file
        // whose doc names `Disk::fat` has a number of its own, and none is
        // a FAT width.
        let mut kind_doc = false;
        let mut kinds: Vec<(u8, &str)> = Vec::new();
        for line in include_str!("test.rs").lines() {
            if line.starts_with("///") {
                kind_doc |= line.contains("[`Disk::fat`]");
                continue;
            }
            if kind_doc
                && let Some((name, value)) = line
                    .strip_prefix("const ")
                    .and_then(|rest| rest.strip_suffix(';'))
                    .and_then(|rest| rest.split_once(": u8 = "))
            {
                kinds.push((value.parse().unwrap(), name));
            }
            kind_doc = false;
        }
        assert!(kinds.iter().any(|&(kind, _)| kind == UPDATE_FULL), "{kinds:?}");
        kinds.sort_unstable();
        for pair in kinds.windows(2) {
            assert_ne!(pair[0].0, pair[1].0, "{} and {} share a number", pair[0].1, pair[1].1);
        }
        for (kind, name) in &kinds {
            assert!(![12, 16, 32].contains(kind), "{name} is the number of FAT{kind}");
        }
    }

    #[test]
    fn each_case_that_starts_the_test_update_server_has_it_made() {
        let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/cases");
        let mut starting = Vec::new();
        for entry in std::fs::read_dir(&cases).unwrap() {
            let path = entry.unwrap().path();
            let source = std::fs::read_to_string(&path).unwrap();
            if source.contains("Server::start(") {
                let name = path.file_stem().unwrap().to_str().unwrap().to_string();
                starting.push(name);
            }
        }
        starting.sort();
        let mut made = TEST_SERVER_CASES.to_vec();
        made.sort_unstable();
        assert_eq!(starting, made);
        for name in TEST_SERVER_CASES {
            assert!(all_cases().any(|case| case.name == name), "{name} is no case");
        }
    }

    #[test]
    fn a_prompt_waits_with_or_without_the_shells_hint() {
        let screen = |lines: &[&str]| lines.iter().copied().map(String::from).collect::<Vec<_>>();
        // A prompt with the cursor after it, and a right prompt past a gap.
        let plain =
            screen(&["alice@dukovo ~ $ ls", "a  b", "alice@dukovo ~ $ ?            took 3.1s", ""]);
        assert_eq!(prompt_waits(&plain, "$"), (true, "alice@dukovo ~ $".to_string()));
        // The faded hint of what usually comes next, the cursor on its first letter.
        let hinted =
            screen(&["alice@dukovo ~ $ ?at /system/settings/admin.toml | nc -N 10.0.2.2 34269"]);
        assert!(prompt_waits(&hinted, "$").0);
        // A hint wider than the screen, the third time a long command came
        // after the one before it: the prompt's line is the widest.
        let hint =
            format!("alice@studio ~ $ ?lear; echo \"host: $(hostname)\"; {}", "x".repeat(60));
        let wrapped = screen(&["prompt: 1", &hint, &"y".repeat(hint.len()), "vice sshd status"]);
        assert_eq!(prompt_waits(&wrapped, "$"), (true, "vice sshd status".to_string()));
        // A command whose typed line wraps, running, and output after a gap.
        let running = screen(&[&format!("alice@studio ~ $ echo {}", "x".repeat(70)), "xx", "?"]);
        assert!(!prompt_waits(&running, "$").0);
        assert!(!prompt_waits(&screen(&["alice@studio ~ $ ?at x", "", "out"]), "$").0);
        assert!(!prompt_waits(&screen(&["alice@studio ~ $ ?at x", &"z".repeat(40)]), "$").0);
        // A typed line that has not ended, and a command that runs, are no prompt.
        assert!(
            !prompt_waits(&screen(&["alice@dukovo ~ $ cat /system/settings/admin.toml?"]), "$").0
        );
        assert!(!prompt_waits(&screen(&["alice@dukovo ~ $ sleep 5", "?"]), "$").0);
        assert_eq!(prompt_waits(&screen(&["", " "]), "$"), (false, String::new()));
        // A password's prompt, which echoes nothing.
        assert!(prompt_waits(&screen(&["Password: ?"]), "Password:").0);
    }

    #[test]
    fn a_keys_bytes_go_to_the_serial_port_together() {
        // Esc pressed alone, then Down, goes as two keys.
        let keys = keys_of("a\x1b[A\x1b[1;5C\x1bOP\x1bx\x1b\x1b[B·\r".as_bytes());
        let expected: [&[u8]; 9] = [
            b"a",
            b"\x1b[A",
            b"\x1b[1;5C",
            b"\x1bOP",
            b"\x1bx",
            b"\x1b",
            b"\x1b[B",
            "·".as_bytes(),
            b"\r",
        ];
        assert_eq!(keys, expected);
        // A sequence cut short at the end goes as it is.
        assert_eq!(keys_of(b"\x1b[1;"), [b"\x1b[1;"]);
    }

    #[test]
    fn the_firmwares_console_table_is_whole() {
        let table = spcr_table();
        assert_eq!(&table[..4], b"SPCR");
        assert_eq!(table.len(), 80);
        assert_eq!(u32::from_le_bytes(table[4..8].try_into().unwrap()), 80);
        assert_eq!(table.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte)), 0);
        // Interface 0, I/O space at 0x2F8, speed code 6 (57600 baud), and no PCI device.
        assert_eq!(table[36], 0);
        assert_eq!(table[40], 1);
        assert_eq!(u64::from_le_bytes(table[44..52].try_into().unwrap()), 0x2F8);
        assert_eq!(table[58], 6);
        assert_eq!(&table[64..66], [0xFF, 0xFF]);
    }

    /// Polls `child` until it exits or `within` passes; whether it exited.
    fn exits_within(child: &mut Child, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if child.try_wait().ok().flatten().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn the_watchdog_ends_a_wedged_process_and_spares_one_that_finishes() {
        // A process that would far outlast the test stands in for a wedged
        // QEMU. Past its fire time the watchdog kills it.
        let mut wedged = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let mut watchdog = Watchdog::arm(wedged.id(), Instant::now() + Duration::from_millis(50));
        assert!(exits_within(&mut wedged, Duration::from_secs(5)), "the watchdog ends a wedge");
        watchdog.disarm();

        // Disarmed before it fires, the watchdog kills nothing.
        let mut spared = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let mut watchdog = Watchdog::arm(spared.id(), Instant::now() + Duration::from_secs(30));
        watchdog.disarm();
        assert!(spared.try_wait().unwrap().is_none(), "a disarmed watchdog spares the process");

        // Put off, it lets the process run as much longer.
        let mut watchdog = Watchdog::arm(spared.id(), Instant::now() + Duration::from_millis(50));
        watchdog.put_off(Duration::from_secs(60));
        assert!(!exits_within(&mut spared, Duration::from_millis(500)), "a watchdog put off waits");
        watchdog.disarm();
        let _ = spared.kill();
        let _ = spared.wait();
    }

    /// Every member of the kernel workspace with host tests is in
    /// KERNEL_LIBRARIES, so that `ob test unit` runs them and `ob lint`
    /// lints them.
    #[test]
    fn every_kernel_library_with_tests_is_tested() {
        #[derive(serde::Deserialize)]
        struct Manifest {
            workspace: Option<Workspace>,
            package: Option<Package>,
        }
        #[derive(serde::Deserialize)]
        struct Workspace {
            members: Vec<String>,
        }
        #[derive(serde::Deserialize)]
        struct Package {
            name: String,
        }
        fn has_tests(dir: &Path) -> bool {
            std::fs::read_dir(dir).unwrap().flatten().any(|entry| {
                let path = entry.path();
                if path.is_dir() {
                    return has_tests(&path);
                }
                path.extension().is_some_and(|e| e == "rs")
                    && std::fs::read_to_string(&path).unwrap().contains("#[cfg(test)]")
            })
        }
        let kernel = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kernel");
        let read = |path: &Path| -> Manifest {
            toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
        };
        let members = read(&kernel.join("Cargo.toml")).workspace.unwrap().members;
        assert!(members.len() > 40);
        for member in members {
            let dir = kernel.join(&member);
            let name = read(&dir.join("Cargo.toml")).package.unwrap().name;
            if has_tests(&dir.join("src")) {
                assert!(
                    KERNEL_LIBRARIES.contains(&name.as_str()),
                    "{name} is not in KERNEL_LIBRARIES"
                );
            }
        }
    }

    #[test]
    fn a_clock_started_ahead_is_given_to_qemu_as_a_date() {
        // QEMU's -rtc base= takes `YYYY-MM-DDThh:mm:ss`, in UTC.
        assert_eq!(rtc_base(1_794_560_400 + 3600), "base=2026-11-13T10:00:00");
        assert_eq!(rtc_base(0), "base=1970-01-01T00:00:00");
        assert_eq!(rtc_base(951_782_399), "base=2000-02-28T23:59:59");
        assert_eq!(clock_text(951_782_399), "2000-02-28 23:59:59");
        assert!(rtc_ahead(3600).starts_with("base=20"));
        // A year behind and a year ahead are 730 days apart, a year of 365
        // days each way.
        let (behind, ahead) = (host_time_ahead(-A_YEAR), host_time_ahead(A_YEAR));
        assert_eq!(ahead - behind, 2 * 365 * 86_400);
        let mut args = [RTC_A_YEAR_BEHIND, "-x", RTC_A_YEAR_AHEAD].map(String::from);
        start_clocks_ahead(&mut args);
        assert!(args[0].starts_with("base=20") && args[2].starts_with("base=20"));
        assert_eq!(args[1], "-x");
    }

    #[test]
    fn a_churn_cut_short_may_have_removed_one_file_unsaid() {
        // Rounds 0 to 9 synced, round 8 removed file-0000, and the power
        // went as round 9's removal of file-0001 was said.
        let mut log = String::new();
        for round in 0..10 {
            log += &format!("storage: churn: synced file-{round:04}\n");
            if round == 8 {
                log += "storage: churn: removed file-0000\n";
            }
        }
        log += "storage: churn: removed fi";
        let (synced, removed) = (churn_rounds(&log, "synced"), churn_rounds(&log, "removed"));
        assert_eq!(synced, (0..10).collect::<Vec<_>>());
        assert_eq!(removed, [0]);
        let dir = std::env::temp_dir().join(format!("churn-left-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for round in 1..10 {
            let bytes: Vec<u8> = (0..churn_size(round)).map(|at| churn_byte(round, at)).collect();
            std::fs::write(dir.join(format!("file-{round:04}")), bytes).unwrap();
        }
        let removing = synced.last().and_then(|last| last.checked_sub(CHURN_KEEP));
        assert_eq!(removing, Some(1));
        // file-0001 may stay, whole, or have gone.
        assert_eq!(churn_left(&dir, &synced, &removed, removing), Ok(()));
        std::fs::remove_file(dir.join("file-0001")).unwrap();
        assert_eq!(churn_left(&dir, &synced, &removed, removing), Ok(()));
        // Any other synced file may not.
        std::fs::remove_file(dir.join("file-0002")).unwrap();
        assert!(churn_left(&dir, &synced, &removed, removing).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn types_on_a_us_keyboard() {
        assert_eq!(key_combo('a').unwrap(), "a");
        assert_eq!(key_combo('Q').unwrap(), "shift-q");
        assert_eq!(key_combo('$').unwrap(), "shift-4");
        assert_eq!(key_combo('-').unwrap(), "minus");
        assert_eq!(key_combo('\n').unwrap(), "ret");
        assert!(key_combo('é').is_err());
    }

    #[test]
    fn a_byte_waits_while_the_controller_says_so() {
        let reply = |status: &str| format!("{{\"return\": \"portb[0x0064] = {status}\\r\\n\"}}\n");
        assert!(byte_waits(&reply("0x1d")));
        assert!(byte_waits(&reply("0x3d")), "a mouse's byte is one too");
        assert!(!byte_waits(&reply("0x1c")));
        assert!(!byte_waits(&reply("0xff")), "a machine without the controller");
        assert!(!byte_waits("{\"return\": \"\"}\n"));
    }

    #[test]
    fn disk_sizes_read_as_the_kernel_logs_them() {
        assert_eq!(disk_size(1440), "1.4 MiB");
        assert_eq!(disk_size(32 * 1024), "32 MiB");
        assert_eq!(disk_size(48 * 1024 - 1024), "47 MiB");
        assert_eq!(disk_size(3 << 19), "1.5 GiB");
    }

    #[test]
    fn gpt_test_tables_are_whole() {
        // The CRC's check value (the CRC catalogue's CRC-32/ISO-HDLC).
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        let sectors = 48 * 1024 * 2;
        assert_eq!(gpt_last(sectors, 512), 96_255);
        // In blocks of 4 KiB, the backup's 5 blocks end at the same MiB.
        assert_eq!(gpt_last(sectors, 4096), 96_255);
        for block in [512, 4096] {
            let b = block as usize;
            let table = 128 * 128 / b;
            let blocks = sectors / (block / 512);
            let (primary, backup) = gpt_tables(sectors, block);
            assert_eq!((primary.len(), backup.len()), ((2 + table) * b, (1 + table) * b));
            // Each header's CRC covers its 92 bytes with the CRC field as 0,
            // and the entries' CRC the 128 entries.
            for (header, at) in [(&primary[b..2 * b], 1), (&backup[table * b..], blocks - 1)] {
                let mut copy = header[..92].to_vec();
                copy[16..20].fill(0);
                assert_eq!(crc32(&copy).to_le_bytes(), header[16..20]);
                assert_eq!(header[24..32], u64::to_le_bytes(at));
                assert_eq!(crc32(&backup[..table * b]).to_le_bytes(), header[88..92]);
            }
            assert_eq!(primary[2 * b..], backup[..table * b]);
            // The partition, in blocks: from 1 MiB to the last whole MiB.
            let entry = &primary[2 * b..2 * b + 128];
            let per_mib = (1 << 20) / block;
            assert_eq!(entry[32..40], u64::to_le_bytes(per_mib));
            assert_eq!(entry[40..48], u64::to_le_bytes((96_256 / 2048) * per_mib - 1));
        }
    }

    #[test]
    fn strips_escapes() {
        assert_eq!(clean_log("\u{1b}[1;1HRadix\r\n\u{1b}[=3hok"), "Radix\nok");
    }

    #[test]
    fn a_failure_shows_the_whole_panic_report() {
        let numbered =
            |count: usize| (0..count).map(|i| format!("line {i}\n")).collect::<Vec<_>>().concat();
        // No panic: the last 15 lines.
        let log = numbered(40);
        let lines = failure_lines(&log);
        assert_eq!((lines.len(), lines[0]), (15, "line 25"));
        // A panic: from 10 lines before its report to the end.
        let report =
            format!("{PANIC_BANNER} ====================\nRadix panic on CPU 0\n{}", numbered(30));
        let log = format!("{}{report}", numbered(40));
        let lines = failure_lines(&log);
        assert_eq!((lines.len(), lines[0]), (42, "line 30"));
        assert!(lines[10].starts_with(PANIC_BANNER));
        // The first report, not the replay of one kept from the boot
        // before, and at most 100 lines.
        let log = format!("{}[    0.000000]   | {report}{report}{}", numbered(3), numbered(200));
        let lines = failure_lines(&log);
        assert_eq!((lines.len(), lines[0]), (100, "line 20"));
        assert!(lines[10].starts_with(PANIC_BANNER));
        // An end that hung: from 10 lines before the report of where each
        // thread waits to its end, unless a panic came of it.
        let hung = format!("[ 95.0] Power: the power-off{SLOW_END}90 s; this log says\n");
        let log = format!("{}{hung}{}", numbered(40), numbered(300));
        let lines = failure_lines(&log);
        assert_eq!((lines.len(), lines[0]), (311, "line 30"));
        assert!(lines[10].contains(SLOW_END));
        assert_eq!(failure_lines(&format!("{log}{report}")).len(), 42);
        // The answer to an NMI likewise, and the log without it.
        let asked = format!("{}[ 300.0] {NMI_ANSWER}this log says\n", numbered(40));
        let lines_asked = format!("{asked}{}", numbered(300));
        assert_eq!(failure_lines(&lines_asked).len(), 311);
        assert_eq!(before_the_nmi(&lines_asked), numbered(40));
        assert_eq!(before_the_nmi(&log), log);
        // A stop of the out-of-memory policy long before the end comes
        // first, and one among the last lines only there.
        let stop = |name: &str| format!("{OUT_OF_MEMORY_STOP}{name}` (service class)\n");
        let log = format!("{}{}{}{}", stop("authd"), numbered(40), stop("certd"), numbered(3));
        let lines = failure_lines(&log);
        assert_eq!(lines.len(), 16);
        assert!(lines[0].contains("`authd`"), "{lines:?}");
        assert_eq!(lines[1], "line 29");
        assert_eq!(lines.iter().filter(|line| line.contains("`certd`")).count(), 1);
        // A test's failure comes with the 10 lines before it, and none of
        // them twice when the next one follows closely.
        let failed = "fork: FAILED: fork.c:7: a == b\nposix: fork FAILED: it exited with 1\n";
        let log = format!("{}{failed}{}", numbered(20), numbered(40));
        let lines = failure_lines(&log);
        assert_eq!((lines.len(), lines[0], lines[9]), (27, "line 10", "line 19"));
        assert!(lines[10].starts_with("fork: FAILED"), "{lines:?}");
        assert!(lines[11].starts_with("posix: fork FAILED"), "{lines:?}");
        assert_eq!(lines[12], "line 25");
        // However many fail, the end of the log follows them.
        let log = format!("{}{}", failed.repeat(200), numbered(40));
        let lines = failure_lines(&log);
        assert_eq!((lines.len(), lines[60]), (75, "line 25"));
    }

    #[test]
    fn an_image_written_with_holes_reads_back_as_its_bytes() {
        let dir = std::env::temp_dir().join(format!("ob-holes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("image");
        // A MiB of data, two of zeros, and a short tail of data.
        let mut bytes = vec![7u8; 1 << 20];
        bytes.extend(vec![0u8; 2 << 20]);
        bytes.extend(b"tail");
        write_with_holes(&path, &bytes).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        // Written again over a longer file, it is no longer.
        write_with_holes(&path, b"short").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"short");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fills_the_command_line_slot() {
        let slot = cmdline_slot();
        let image = format!("....multiboot2 /boot/radix {slot}\n....").into_bytes();
        let filled = with_cmdline(&image, "qemu-exit kdb").unwrap();
        let text = String::from_utf8(filled).unwrap();
        assert!(text.contains("/boot/radix qemu-exit kdb   "));
        assert_eq!(text.len(), image.len());
        assert!(with_cmdline(b"no slot", "x").is_err());
        // Both menu entries' slots are filled, but no more are taken.
        let twice = format!("radix {slot}\nradix startup-trouble {slot}\n").into_bytes();
        let filled = String::from_utf8(with_cmdline(&twice, "kdb").unwrap()).unwrap();
        assert_eq!(filled.matches("kdb ").count(), 2);
        assert!(filled.contains("radix startup-trouble kdb "));
        // The live menu's six entries that start Dukovo are filled too,
        // and the boot manager's startup image's flags: seven in all.
        let seven_times = slot.repeat(7).into_bytes();
        assert_eq!(
            String::from_utf8(with_cmdline(&seven_times, "x").unwrap())
                .unwrap()
                .matches("x ")
                .count(),
            7
        );
        assert!(with_cmdline(&slot.repeat(8).into_bytes(), "x").is_err());
        // Padded by bytes, so a line with wider characters fills it too.
        let wide = String::from_utf8(with_cmdline(&image, "hostname=Dukovó").unwrap()).unwrap();
        assert_eq!(wide.len(), image.len());
        assert!(with_cmdline(&image, &"é".repeat(CMDLINE_SLOT)).is_err());
    }

    #[test]
    fn case_files_are_named_as_their_cases_and_describe_them() {
        for &(name, case, text) in cases::FILES {
            assert_eq!(case.name, name, "test/cases/{name}.rs holds the case `{}`", case.name);
            let doc = file_doc(text);
            assert!(!doc.is_empty(), "test/cases/{name}.rs has no `//!` description");
            // dukovo-boot-tests(7) indents each line, and scdoc takes an
            // indented line that starts with a backtick for a literal block.
            let quoted = doc.lines().find(|line| line.starts_with('`'));
            assert!(
                quoted.is_none(),
                "test/cases/{name}.rs: a `//!` line starts with `: {quoted:?}"
            );
            // scdoc's bold runs from one `*` to the next within a
            // paragraph, and refuses a paragraph that leaves one open.
            let open = doc.split("\n\n").find(|paragraph| paragraph.matches('*').count() % 2 == 1);
            assert!(
                open.is_none(),
                "test/cases/{name}.rs: a paragraph has an odd number of *: {open:?}"
            );
        }
        assert_eq!(file_doc("// SPDX\n\n//! One\n//!\n//! two\nuse x;"), "One\n\ntwo");
    }

    #[test]
    fn a_slow_test_waits_three_times_its_line_and_others_the_timeout() {
        let case = |name: &str| all_cases().find(|case| case.name == name).unwrap();
        let timeout = Duration::from_secs(300);
        // Three times its 480 seconds.
        assert_eq!(case_budget(case("crontab"), timeout), Duration::from_mins(24));
        assert_eq!(case_budget(case("consoles"), timeout), timeout);
        assert_eq!(
            case_budget(case("crontab"), Duration::from_secs(5000)),
            Duration::from_secs(5000)
        );
    }

    #[test]
    fn shards_split_the_cases_between_them() {
        let cases: Vec<&Case> = all_cases().collect();
        let place = |case: &Case| cases.iter().position(|other| other.name == case.name).unwrap();
        let slowest = cases.iter().map(|case| case_seconds(case)).max().unwrap();
        for parts in [1, 3, 5] {
            let mut seen: Vec<&str> = Vec::new();
            let mut busy = Vec::new();
            for part in 1..=parts {
                let shard = in_shard(cases.clone(), part, parts);
                let places: Vec<usize> = shard.iter().map(|case| place(case)).collect();
                assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{part}/{parts} order");
                busy.push(cases_seconds(&shard));
                seen.extend(shard.iter().map(|case| case.name));
            }
            seen.sort_unstable();
            let mut all: Vec<&str> = cases.iter().map(|case| case.name).collect();
            all.sort_unstable();
            assert_eq!(seen, all, "each case in exactly one of {parts} shards");
            // Longest first ends with no shard more than one test, and what
            // is made for it, behind.
            let spread = busy.iter().max().unwrap() - busy.iter().min().unwrap();
            let preparing: u32 = PREPARATIONS.iter().map(|preparation| preparation.seconds).sum();
            assert!(spread <= slowest + preparing, "{parts} shards take {busy:?} seconds");
        }
        assert_eq!(parse_shard("2/3").unwrap(), (2, 3));
        for bad in ["0/3", "4/3", "3", "a/b", "1/0"] {
            assert!(parse_shard(bad).is_err(), "{bad}");
        }
    }

    /// The fewest of [`affected::MOST_PARTS`] shards that hold the tests that
    /// build DukUI's programs, each with its own build of them, when `cases`
    /// take `seconds` and no shard has more than an even share of that.
    fn fewest_shards(cases: &[&Case], seconds: &[u32]) -> usize {
        let share = seconds.iter().sum::<u32>() / affected::MOST_PARTS as u32;
        let building = cases.iter().zip(seconds).filter(|(case, _)| needs_dukui_programs(case));
        let tests: u32 = building.map(|(_, long)| long).sum();
        let text = cases.iter().copied().find(|case| case.name == "dukui-text").unwrap();
        let build = cases_seconds(&[text]) - case_seconds(text);
        tests.div_ceil(share - build) as usize
    }

    #[test]
    fn tests_that_build_the_same_programs_share_as_few_shards_as_hold_them() {
        let cases: Vec<&Case> = all_cases().collect();
        let seconds: Vec<u32> = cases.iter().map(|case| case_seconds(case)).collect();
        let building = (1..=affected::MOST_PARTS)
            .filter(|&part| {
                let shard = in_shard(cases.clone(), part, affected::MOST_PARTS);
                shard.iter().any(|case| needs_dukui_programs(case))
            })
            .count();
        assert_eq!(building, fewest_shards(&cases, &seconds));
    }

    /// A test that packs the programs and is left out has its shard build
    /// them again, for 15 minutes that test/times.txt knows nothing of.
    #[test]
    fn each_test_that_packs_the_window_tests_programs_is_counted_among_them() {
        let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/cases");
        let mut packing = 0;
        for case in all_cases() {
            // A test with no file of its own packs nothing of theirs.
            let file = cases.join(format!("{}.rs", case.name));
            let code = std::fs::read_to_string(file).unwrap_or_default();
            let packs = ["make_disk_with(", "make_disk_of("].iter().any(|made| code.contains(made));
            assert_eq!(needs_dukui_programs(case), packs, "{}", case.name);
            packing += usize::from(packs);
        }
        assert!(packing > 1, "none of the tests' files was found");
    }

    #[test]
    fn tests_that_build_the_same_programs_stay_together_whatever_one_of_them_takes() {
        let cases: Vec<&Case> = all_cases().collect();
        let mut seconds: Vec<u32> = cases.iter().map(|case| case_seconds(case)).collect();
        let place = cases.iter().position(|case| case.name == "desktop-yours").unwrap();
        assert!(needs_dukui_programs(cases[place]));
        // Beyond that they take more than an even share, and are shared out.
        for measured in 1..=200 {
            seconds[place] = measured;
            let shard_of = shards_of(&cases, &seconds, affected::MOST_PARTS);
            let builds = |&(case, _): &(&&Case, usize)| needs_dukui_programs(case);
            let building: std::collections::BTreeSet<usize> =
                cases.iter().zip(shard_of).filter(builds).map(|(_, shard)| shard).collect();
            let fewest = fewest_shards(&cases, &seconds);
            assert_eq!(
                building.len(),
                fewest,
                "at {measured} s they are in the shards {building:?}"
            );
        }
    }

    #[test]
    fn tests_that_take_more_than_their_share_of_the_machines_are_split_between_them() {
        let cases: Vec<&Case> = all_cases().filter(|case| needs_dukui_programs(case)).collect();
        let shards = [1, 2].map(|part| in_shard(cases.clone(), part, 2));
        assert!(shards.iter().all(|shard| !shard.is_empty()));
    }

    #[test]
    fn a_boot_archive_too_large_for_a_machine_names_its_test() {
        assert_eq!(memory_mib("512M"), 512);
        assert_eq!(memory_mib("2G"), 2048);
        let kept = MIB_BESIDE_ARCHIVE;
        let least = all_cases()
            .filter(|case| holds_archive_in_memory(case.image))
            .map(|case| memory_mib(case.memory))
            .min()
            .unwrap();
        assert!(check_memory_beside_archive((least - kept) << 20).is_ok());
        let refused = check_memory_beside_archive(((least - kept) << 20) + 1).unwrap_err();
        assert!(refused.to_string().contains("swap (1G)"), "{refused}");
        // An installed system's machine never holds the archive.
        assert!(!refused.to_string().contains("installed-uefi"), "{refused}");
    }

    #[test]
    fn times_file_names_each_test_once_with_its_seconds() {
        let mut named: Vec<&str> = Vec::new();
        for (name, seconds) in timed_cases() {
            assert!(seconds.is_some(), "test/times.txt: `{name}` needs `<name> <seconds>`");
            assert!(all_cases().any(|case| case.name == name), "test/times.txt: no test `{name}`");
            assert!(!named.contains(&name), "test/times.txt names `{name}` twice");
            named.push(name);
        }
    }

    #[test]
    fn case_names_are_unique_and_command_lines_fit() {
        let cases: Vec<&Case> = all_cases().collect();
        for (i, case) in cases.iter().enumerate() {
            assert!(cases[..i].iter().all(|other| other.name != case.name), "{}", case.name);
            assert!(case.cmdline.len() <= CMDLINE_SLOT);
            crate::config::validate_cmdline(case.cmdline).unwrap();
        }
    }

    #[test]
    fn a_failed_jitter_test_is_accepted_only_under_kvm() {
        let both = Instructions { rdseed: true, rdrand: true };
        let neither = Instructions { rdseed: false, rdrand: false };
        let all = "ChaCha20 seeded before KASLR from RDSEED, RDRAND and timing jitter \
                   (4096 samples, 37 stuck)";
        // From a boot test on an AMD EPYC 9V45 CI runner.
        let steady = "ChaCha20 seeded before KASLR from RDSEED and RDRAND; failed its \
                      health test: timing jitter (4096 samples, 2079 stuck)";
        for kvm in [false, true] {
            assert!(check_random(all, both, kvm).is_ok());
        }
        assert!(check_random(steady, both, true).is_ok());
        assert!(check_random(steady, both, false).is_err());

        // RDSEED and RDRAND must pass wherever the CPU has them.
        let bad_rdrand = "ChaCha20 seeded before KASLR from RDSEED and timing jitter \
                          (4096 samples, 37 stuck); failed its health test: RDRAND";
        let missing = "ChaCha20 seeded before KASLR from timing jitter (4096 samples, \
                       134 stuck); the CPU has no RDSEED or RDRAND";
        for kvm in [false, true] {
            assert!(check_random(bad_rdrand, both, kvm).is_err());
            assert!(check_random(missing, both, kvm).is_err());
            assert!(check_random("", both, kvm).is_err());
        }

        // An emulated CPU without them seeds from the jitter alone.
        assert!(check_random(missing, neither, false).is_ok());
        let none = "ChaCha20 seeded before KASLR, but no source passed its health test; \
                    failed its health test: timing jitter (4096 samples, 2079 stuck); the \
                    CPU has no RDSEED or RDRAND";
        assert!(check_random(none, neither, false).is_err());
        assert!(check_random(none, neither, true).is_ok());
    }

    #[test]
    fn a_host_that_hides_rdseed_leaves_rdrand_to_pass() {
        let rdrand = Instructions { rdseed: false, rdrand: true };
        let both = Instructions { rdseed: true, rdrand: true };
        // From a boot test under KVM on a Ryzen 9 9900X3D, whose Linux hides
        // RDSEED for the Zen 5 erratum.
        let hidden = "ChaCha20 seeded before KASLR from RDRAND and timing jitter (4096 \
                      samples, 841 stuck); the CPU has no RDSEED";
        let steady = "ChaCha20 seeded before KASLR from RDRAND; failed its health test: \
                      timing jitter (4096 samples, 2079 stuck); the CPU has no RDSEED";
        let all = "ChaCha20 seeded before KASLR from RDSEED, RDRAND and timing jitter \
                   (4096 samples, 37 stuck)";
        assert!(check_random(hidden, rdrand, true).is_ok());
        assert!(check_random(steady, rdrand, true).is_ok());
        assert!(check_random(steady, rdrand, false).is_err());
        // Where the host lists RDSEED, the guest must have it pass.
        assert!(check_random(hidden, both, true).is_err());
        assert!(check_random(all, rdrand, true).is_err());
        let bad_rdrand = "ChaCha20 seeded before KASLR from timing jitter (4096 samples, \
                          37 stuck); failed its health test: RDRAND; the CPU has no RDSEED";
        assert!(check_random(bad_rdrand, rdrand, true).is_err());
    }

    #[test]
    fn test_microcode_parses() {
        let file = test_microcode();
        assert_eq!(radix_microcode::updates(&file).flatten().count(), 2);
        // The broken firmware set's: its first update fails its checks.
        let broken = broken_microcode();
        assert!(radix_microcode::updates(&broken).next().is_some_and(|update| update.is_err()));
        let cpu = radix_microcode::CpuId { signature: MICROCODE_SIGNATURE, platform: 1 };
        assert_eq!(radix_microcode::find(&file, cpu).unwrap().revision(), MICROCODE_REVISION);
    }
}
