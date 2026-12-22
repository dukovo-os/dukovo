// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/kernel`: the kernel's view of the hardware and its settings, one
//! value per file. `/sys`, Linux's name for it, is a link to it.
//!
//! The layout follows Linux's where both have a thing, so that ported
//! tools find it where they look (lspci reads `/sys/bus/pci/devices`):
//!
//! - `/kernel/version`, `/kernel/cmdline` (without the flags lockdown
//!   refused, ADR 0968), `/kernel/cpus`;
//! - `/kernel/security/lockdown`: whether the kernel is locked down under
//!   Secure Boot, as Linux's file says it (ADR 0968);
//! - `/kernel/device_changes`: how many times the devices the kernel
//!   shows, or what is mounted, have changed, which a service polls to
//!   wait for the next change (Radix's own, ADR 0821,
//!   [`super::device_changes`]);
//! - `/kernel/supply_changes`: how many times a power supply has
//!   changed, read and polled as `device_changes` is (Radix's own, ADR
//!   1136): an adapter went online or offline, a battery's status or
//!   whole percent changed, a battery came or went, or a UPS did one of
//!   them;
//! - `/kernel/test/acpi-method`, the root's, in a kernel started with
//!   `selftest=acpi-method` only: the path of an AML method written to it
//!   is run ([`crate::acpi::hook`]). Such a kernel's sysfs is not
//!   read-only, which would refuse the write; its other files and its
//!   directories refuse changes themselves;
//! - `/kernel/test/ps2-pad`, the root's, in a kernel started with
//!   `selftest=ps2-pad` only: a simulated touchpad's kind written to it
//!   is put behind the second PS/2 port and probed, `play` and a stream's
//!   name has it send the stream, and `device` gives the port back
//!   ([`crate::input::ps2hook`]);
//! - `/kernel/settings/<name>`: each of the kernel's settings' value
//!   ([`crate::settings`], ADR 0476);
//! - `/kernel/block/<name>/size` (in 512-byte sectors) and `ro` (0 or 1),
//!   for every disk and partition; for a partition, its number in its
//!   disk's table (`partition`), its first sector (`start`) and its type
//!   as lsblk gives it (`parttype`, Radix's own); and for a
//!   disk, in its `queue`, the sizes and flags of radix-block(2)'s
//!   requests as Linux names them (`rotational`, `logical_block_size`,
//!   `discard_max_bytes` and the rest), and in its `device` the `model`,
//!   `serial` and `firmware_rev` it gives, for SATA, NVMe and USB disks;
//!   and its `stat`, what it has done, in the 17 numbers of Linux's
//!   `/sys/block/<disk>/stat` (block/stat.rst), which iostat(1) reads;
//!   and `removable`, 1 for a drive whose medium comes and goes, which
//!   has `media_changes` too, how many times one went in or came out
//!   (Radix's own, which volumed(8) watches, ADR 0430), and for a CD,
//!   DVD or Blu-ray drive `disc`, what is in it (`none`, `dvd-rom data`,
//!   `cd-rom audio`, `dvd+r blank`, `unreadable`; ADR 0431), and for a
//!   floppy drive `formats`, the sizes of disk it formats (`1.44M 720K`;
//!   ADR 0436);
//! - `/kernel/bus/pci/devices/<address>/vendor`, `device`, `class`,
//!   `revision`, `subsystem_vendor` and `subsystem_device`, in
//!   hexadecimal, and `numa_node` in decimal (`-1` when the firmware
//!   names none), for every PCI function the scan found, with its PCIe
//!   error files ([`crate::pcie`], ADR 0663): `error_state`, and Linux's
//!   `aer_dev_correctable`, `aer_dev_nonfatal`, `aer_dev_fatal`, `aer_owner`
//!   and a root port's `aer_rootport_total_err_*`, and for an enabled onboard device
//!   the firmware's SMBIOS tables name, Linux's `label` (`Integrated NIC
//!   1 Port 1-1`) and `index` ([`crate::dmi`], ADR 0666);
//! - `/kernel/bus/usb/devices`: each controller's root hub (`usb1`),
//!   each USB device (`1-3.2`) and each of its interfaces (`1-3.2:1.0`),
//!   with Linux's files (ADR 0230, [`usb`]);
//! - `/kernel/bus/i2c/devices/i2c-0/name`, when the kernel drives the
//!   chipset's SMBus host controller (ADR 0206), as Linux names its
//!   adapter (`SMBus I801 adapter at <port>`, or `SMBus PIIX4 adapter
//!   port 0 at <port>` for AMD's FCH);
//! - `/kernel/bus/i2c/devices/0-00<address>/name` and `eeprom`, for each
//!   memory module's SPD EEPROM on it (ADR 0232): its kind, as Linux
//!   names its driver (`spd`, `ee1004` or `spd5118`), and its bytes,
//!   read the first time the file is opened ([`crate::i2c`]);
//! - `/kernel/bus/hid/devices/<bus>:<vendor>:<product>.<n>`, as
//!   `0018:04F3:30C4.0001` (upper-case hexadecimal; `n` counts from 1 and
//!   is never given again), for each HID device whose report descriptor a
//!   driver keeps ([`crate::hid::keep`], [`hid`]): `report_descriptor`,
//!   its bytes as the device gave them, `place` (`i2c-1-002c`,
//!   `usb-1-2/0`) and `input`, its input device's number, for a device
//!   the kernel reads input from;
//! - `/kernel/bus/i2c/devices/i2c-<n>/name` for each DesignWare I2C bus
//!   from 1 (ADR 0234), `Synopsys DesignWare I2C adapter` as on Linux,
//!   and `i2c-<_HID>:<nn>/name` for each device the firmware names on
//!   one, its ACPI name (`PNP0C50:00`, the `nn`th of its `_HID`);
//! - `/kernel/raid/<n>`, for each RAID controller the kernel drives
//!   (ADR 0664, [`raid`]): its `controller`, `volumes`, `disks`,
//!   `battery` and `events`, as its firmware last told them, and each
//!   physical disk's `health/<device id>`, asked when opened;
//! - `/kernel/firmware/memmap/<n>/start`, `end` (its last byte, in
//!   hexadecimal) and `type` (Linux's names: `System RAM`, `Reserved`,
//!   `ACPI Tables`...), for each range of the firmware's memory map
//!   (ADR 0144);
//! - `/kernel/firmware/slots`, where the firmware has SMBIOS tables (ADR
//!   0666): a line for each system slot they list, its name, type, width,
//!   use and the address of the PCI device in it, split by tabs
//!   ([`slots`]);
//! - `/kernel/firmware/microcode`: what became of the CPU microcode the
//!   boot loader handed over, if it handed any (ADRs 0468, 0792): its
//!   `size`, the `vendor` whose pieces this CPU reads, how many
//!   `updates` of that vendor it holds, and the `result`;
//! - `/kernel/firmware/acpi/tables/<signature>`, where the firmware has
//!   ACPI tables: each table the XSDT (or the RSDT) lists, and the DSDT and
//!   FACS the FADT points to, as the firmware gave it, header and bytes
//!   unchanged, read from the firmware's memory when read (`SSDT1`,
//!   `SSDT2`... for a signature that more than one table has); only root
//!   reads them ([`acpi_tables`]);
//! - `/kernel/fs/btrfs/<uuid>`, for each Btrfs filesystem mounted, by its
//!   ID as Linux's `/sys/fs/btrfs` names it (ADR 0484): its `label`, and
//!   how many `disks` it has, how many of them are `missing` (missing at
//!   the mount or failed since, ADR 0153) and how many are `behind` (they
//!   missed changes, until a scrub catches them up), which metricsd(8)
//!   watches, and its `profiles`, a line for each kind of block group in
//!   use (`data raid1`; two words after the kind while a balance converts
//!   it), which `storage show` reads;
//! - `/kernel/fs/space`: how full each mounted filesystem is (ADR 0484),
//!   which metricsd(8) reads, as its view holds `/kernel` but not every
//!   mount that statvfs(3) would need;
//! - `/kernel/class/dmi/id`, where the firmware has SMBIOS tables
//!   (ADR 0231): Linux's files of the names the firmware gives the
//!   machine, its board, chassis and firmware (`sys_vendor`,
//!   `product_name`, `board_name`, `bios_version`, `chassis_type`...),
//!   those it gives, without the serial numbers and the UUID
//!   ([`crate::dmi`]);
//! - `/kernel/class/watchdog/watchdog0`, when the kernel drives a hardware
//!   watchdog (ADR 0143): its `identity`, its `state` (`active` or
//!   `inactive`), its `timeout`, `min_timeout` and `max_timeout` in
//!   seconds, and its `bootstatus`, 32 (Linux's WDIOF_CARDRESET) if it
//!   restarted the machine at the end of the boot before, else 0;
//! - `/kernel/class/power_supply/<name>`, for each battery and AC adapter
//!   of the firmware's (ADR 0201), as Linux's ACPI drivers show them: an
//!   adapter's `type` (`Mains`) and `online`; a battery's `type`
//!   (`Battery`), `present`, `status`, `capacity` (percent),
//!   `capacity_level`, `technology`, `cycle_count`, `voltage_min_design`
//!   and `voltage_now` (µV), `energy_full_design`, `energy_full`,
//!   `energy_now` (µWh) and `power_now` (µW), or for a battery that
//!   counts in amperes `charge_*` (µAh) and `current_now` (µA), and
//!   `model_name`, `manufacturer` and `serial_number`. A value the
//!   battery does not know, as the rest while its bay is empty, fails to
//!   read (EIO), as Linux's do (ENODEV); and for each USB-C port the
//!   firmware's UCSI device has (ADR 0248), Linux's
//!   `ucsi-source-psy-USBC000:00<n>`: its `type` (`USB`), `online` (a
//!   supply powers the machine through it), `voltage_now` (µV),
//!   `current_now` and `current_max` (µA);
//! - `/kernel/class/backlight/<name>`, for the one backlight the kernel
//!   drives the laptop panel with (ADR 1135, [`crate::backlight`]):
//!   `acpi_video0` or `intel_backlight`, with Linux's `type`
//!   (`firmware` or `raw`), `max_brightness`, `brightness` (the level
//!   last set) and `actual_brightness` (what the hardware says, which
//!   fails to read when it does not say). The levels are indexes into
//!   ACPI video's list for `acpi_video0`, and the PWM's duty for
//!   `intel_backlight`. The files are read-only, as the whole tree is; a
//!   level is set through `/devices/backlight/<name>`;
//! - `/kernel/class/typec/port<n>`, for each such port, from 0: its
//!   `data_role` (`[host] device`), `power_role` (`[source] sink`),
//!   `port_type` (`[dual] source sink`) and `power_operation_mode`
//!   (`default`, `1.5A`, `3.0A` or `usb_power_delivery`), as Linux's
//!   `typec` class has them, the role now in brackets;
//! - `/kernel/class/thermal/thermal_zone<n>`, for each of the firmware's
//!   thermal zones (ADR 0203), as Linux's ACPI thermal driver shows them:
//!   its `type` (`acpitz`), `temp` (thousandths of a degree Celsius, read
//!   from the zone when opened), `mode` (`enabled`), `policy` and
//!   `available_policies` (`step_wise`), and each trip point's
//!   `trip_point_<k>_type`, `_temp` and `_hyst` (0), critical, hot and
//!   passive in that order; and where the CPUs pick their own speed, a
//!   `cooling_device<n>` for each (`type` `Processor`, `max_state` 3 and
//!   `cur_state`, the steps passive cooling slows them by);
//! - `/kernel/class/hwmon/hwmon<n>`, for the temperature sensors
//!   (ADR 0205), as Linux's hwmon class shows them: an `acpitz` for the
//!   thermal zones, a `temp<k>_input` (and `temp<k>_crit`) each; AMD's
//!   processor sensors, `k10temp`, with `temp<k>_input` and
//!   `temp<k>_label` (`Tctl`, `Tccd1`...); and a `coretemp` for each of
//!   Intel's packages, with each sensor's `temp<k>_label` (`Package id
//!   0`, `Core 0`...), `temp<k>_input`, `temp<k>_crit` (TjMax),
//!   `temp<k>_max` where the processor gives it and `temp<k>_crit_alarm`;
//!   and `cros_ec`, Framework's embedded controller's (ADR 0207), with
//!   each fan's `fan<k>_input` and `fan<k>_fault` and each sensor's
//!   `temp<k>_input`, `temp<k>_fault` and `temp<k>_label`.
//!   Each `name` says which, and a sensor that gives no reading fails to
//!   read (EIO);
//! - `/kernel/class/powercap/intel-rapl:<n>`, for each processor package
//!   that counts the energy it uses (ADR 1186), and `intel-rapl:<n>:<m>` for
//!   its cores, graphics, memory and platform, as Linux names them for
//!   AMD's processors too: a `name`, the `energy_uj` used since the counter
//!   last came back to 0, and the `max_energy_range_uj` where it does;
//! - `/kernel/class/tty/ttyS<n>`, for each serial port (ADR 0480), as
//!   Linux's `tty` class shows them: its first I/O `port` (`0x2F8`) and
//!   whether it is a `console` (`Y` or `N`), here whether it carries the
//!   kernel log (`serial-log=`); and Radix's own `kind` (`com1` to
//!   `com4`, `amt-sol`, `ax99100`, `qemu` or `pci`), `pci`, its
//!   function's address, for a port on PCI, `interrupt`, how typing
//!   reaches the kernel (`isa 3`, `msi` or `polled`), and
//!   `firmware_console`, on the port the firmware sends its console to
//!   (ACPI's SPCR), its line as `console=` options (`57600n8`, ADR 0481)
//!   ([`crate::serial::ports`]);
//! - `/kernel/class/net/<name>`, for each network interface (ADR 0190,
//!   [`net`]): its `ifindex`, `address`, `mtu`, `flags`, `operstate`,
//!   `statistics` and the rest of Linux's files, and Radix's `ipv4`, its
//!   addresses;
//! - `/kernel/devices/system/cpu`: `possible`, `present` and `online`, the
//!   CPUs as Linux's lists (`0-7`), and where the CPUs pick their own
//!   speed (ADR 0202), each CPU's `cpufreq/policy<n>`, as Linux's
//!   `intel_pstate` and `amd-pstate-epp` drivers have them, with
//!   `cpu<n>/cpufreq` a link to it ([`crate::pstate::files`]), and
//!   `vulnerabilities/<flaw>`, a line each on how the processor stands
//!   against a speculative-execution flaw (ADR 0790);
//! - `/kernel/devices/system/edac/mc/mc0`, while the machine-check banks
//!   are read (ADR 0169): Linux's EDAC counts of the memory errors they
//!   reported, `ce_count` and `ue_count`, `ce_noinfo_count` and
//!   `ue_noinfo_count` for those without a channel, and a `dimm<n>`
//!   (`dimm_label`, `dimm_location`, `dimm_ce_count`, `dimm_ue_count`) for
//!   each populated memory device the SMBIOS tables list, in their order,
//!   whose counts are the errors the firmware's reports name it for, and
//!   then for each bank and channel that had an error, in the order they
//!   first did.
//! - `/kernel/ras`: `errors`, a line for each of the last 256 hardware
//!   errors reported, by the machine-check banks, the firmware or PCIe
//!   devices (its number, its time in seconds since boot, the source,
//!   the severity, the kind, how many errors it stands for, the memory
//!   device if known, the part, and what it was), the oldest first, and
//!   `counts`, the errors counted since boot, in all, by severity and by
//!   kind, recorded and dropped, and for each memory device (its SMBIOS
//!   handle and locator) ([`crate::ras`]).
//!
//! Every file but `report_descriptor` and the ACPI tables, whose bytes are
//! the device's and the firmware's own, ends with a newline. The tree is
//! read-only.

use core::fmt::{self, Write};

use radix_block::DeviceRef;
use radix_hal::cmdline::CommandLine;
use radix_hal::lockdown::{self, Lockdown};
use radix_hal::{Cpu, Devices, MemoryKind, MemoryRegion, Smp, Watchdog};
use radix_klog::TextBuf;
use radix_sensors::energy::Domain;
use radix_sync::Once;
use radix_vfs::synthetic::{FixedDir, Generated, Generator, Link, ListedDir, Listing, SyntheticFs};
use radix_vfs::{Access, Error, FsKind, FsRef, KArc, Kind, NodeRef, Result, Text, mem, next_id};

use radix_uacpi::thermal::STEPS;

use super::disk;
use super::disk::removable::Disc;
use crate::acpi::{devices, thermal, ucsi};

mod acpi_tables;
mod hid;
mod net;
mod raid;
mod usb;
use crate::pcie::{self, Class};
use crate::{Arch, energy, hwmon, i2c, pstate, serial};

static COMMAND_LINE: Once<&'static str> = Once::new();
static ROOT: Once<KArc<FixedDir>> = Once::new();

/// Records the kernel's command line, for `/kernel/cmdline`.
pub fn set_command_line(line: &'static str) {
    let _ = COMMAND_LINE.set(line);
}

/// A `sys` filesystem: every mount shows the same tree. Kept out of line,
/// so that [`super::make`]'s frame, under every mount and the deep ones
/// like a Btrfs disk's, does not carry its own.
#[inline(never)]
pub fn make() -> Result<FsRef> {
    if let Some(root) = ROOT.get() {
        return filesystem(root.clone());
    }
    let root = FixedDir::new(next_id())?;
    root.add("version", Generated::from_fn(next_id(), version)?)?;
    root.add("cmdline", Generated::from_fn(next_id(), cmdline)?)?;
    root.add("cpus", Generated::from_fn(next_id(), cpus)?)?;
    let security = root.add_dir("security", next_id())?;
    security.add("lockdown", Generated::from_fn(next_id(), lockdown_levels)?)?;
    root.add("device_changes", super::device_changes::ChangesFile::make(next_id(), false)?)?;
    root.add("supply_changes", super::device_changes::ChangesFile::make(next_id(), true)?)?;
    // Only a kernel started with `selftest=acpi-method` or
    // `selftest=ps2-pad` has them, for the `acpi-power` and
    // `input-ps2-pads` boot tests.
    if test_hooks() {
        let test = root.add_dir("test", next_id())?;
        if crate::acpi::hook::allowed() {
            test.add("acpi-method", crate::acpi::hook::node()?)?;
        }
        if crate::input::ps2_pad_hook_allowed() {
            test.add("ps2-pad", crate::input::ps2_pad_hook_node()?)?;
        }
    }
    let boot = root.add_dir("boot", next_id())?;
    boot.add("times", Generated::from_fn(next_id(), boot_times)?)?;
    // The memory test's result, there only when `memtest=` ran it.
    if crate::memtest::ran() {
        boot.add("memtest", value(crate::memtest::write)?)?;
    }
    // The kernel's settings, which everyone reads (ADR 0476).
    let settings = root.add_dir("settings", next_id())?;
    for index in 0..crate::settings::count() {
        let Some(name) = crate::settings::name(index) else { break };
        let file = value(move |text| {
            crate::settings::value(index, text)?;
            text.write_char('\n')
        })?;
        settings.add(name, file)?;
    }
    let block: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(Blocks)?;
    root.add("block", ListedDir::make(next_id(), block)?)?;
    let bus = root.add_dir("bus", next_id())?;
    let pci = bus.add_dir("pci", next_id())?;
    let devices: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(PciDevices)?;
    pci.add("devices", ListedDir::make(next_id(), devices)?)?;
    usb::add(&bus)?;
    hid::add(&bus)?;
    if i2c::found() {
        i2c_bus(&bus)?;
    }
    raid::add(&root)?;
    let filesystems = root.add_dir("fs", next_id())?;
    let btrfs: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(BtrfsVolumes)?;
    filesystems.add("btrfs", ListedDir::make(next_id(), btrfs)?)?;
    filesystems.add("space", value(space)?)?;
    firmware(&root)?;
    let usb_c = ucsi::ports().next().is_some();
    let thermal = thermal::zones().next().is_some();
    let mut monitors = false;
    hwmon::devices(&mut |_| monitors = true);
    let mut counters = false;
    energy::zones(&mut |_| counters = true);
    let dmi = crate::dmi::found();
    // Every machine has `lo`, so `class` has `net` at least.
    let class = root.add_dir("class", next_id())?;
    net::add(&class)?;
    // The screens, as one file: a card comes and goes while the system
    // runs, and the file is there on a machine with none.
    class.add_dir("display", next_id())?.add("state", value(crate::display::report)?)?;
    // The input devices, likewise.
    class.add_dir("input", next_id())?.add("state", value(crate::input::report)?)?;
    if let Some(found) = crate::watchdog::found() {
        watchdog_class(&class, found)?;
    }
    if dmi {
        dmi_class(&class)?;
    }
    // Always there, as a UPS may be plugged in at any time.
    let supplies: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(PowerSupplies)?;
    class.add("power_supply", ListedDir::make(next_id(), supplies)?)?;
    // Always there, as the backlight is chosen after the tree may be made.
    let backlights: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(Backlights)?;
    class.add("backlight", ListedDir::make(next_id(), backlights)?)?;
    if thermal {
        thermal_class(&class)?;
    }
    if usb_c {
        typec_class(&class)?;
    }
    if monitors {
        hwmon_class(&class)?;
    }
    if counters {
        powercap_class(&class)?;
    }
    let serial = crate::serial::ports();
    if serial.iter().any(Option::is_some) {
        tty_class(&class, &serial)?;
    }
    let system = root.add_dir("devices", next_id())?.add_dir("system", next_id())?;
    cpu(&system)?;
    if crate::mce::on() || crate::apei::on() {
        let mc = system.add_dir("edac", next_id())?.add_dir("mc", next_id())?;
        let mc0: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(MemoryController)?;
        mc.add("mc0", ListedDir::make(next_id(), mc0)?)?;
    }
    // The record is there whether or not anything reports to it, so that
    // a reader can tell "no errors" from "not read".
    let ras = root.add_dir("ras", next_id())?;
    ras.add("errors", value(crate::ras::write_errors)?)?;
    ras.add("counts", value(crate::ras::write_counts)?)?;
    // Another thread may have made one meanwhile; either will do.
    let root = match ROOT.set(root) {
        Ok(root) => root.clone(),
        Err(root) => root,
    };
    filesystem(root)
}

/// The filesystem of the tree at `root`: read-only, but in a kernel with
/// a test hook, which is written to.
fn filesystem(root: NodeRef) -> Result<FsRef> {
    if test_hooks() {
        SyntheticFs::written(FsKind::Sys, root)
    } else {
        SyntheticFs::make(FsKind::Sys, root)
    }
}

/// Whether the kernel has a test hook: `/kernel/test` and its files.
fn test_hooks() -> bool {
    crate::acpi::hook::allowed() || crate::input::ps2_pad_hook_allowed()
}

/// `/kernel/bus/i2c/devices`: the SMBus adapter, and the memory modules'
/// SPD EEPROMs on it; the DesignWare buses, and the devices the firmware
/// names on them.
fn i2c_bus(bus: &FixedDir) -> Result<()> {
    let devices = bus.add_dir("i2c", next_id())?.add_dir("devices", next_id())?;
    let adapter = devices.add_dir("i2c-0", next_id())?;
    adapter.add(
        "name",
        value(|text| {
            Arch::smbus_name(text)?;
            writeln!(text)
        })?,
    )?;
    let mut result = Ok(());
    i2c::spds(&mut |index, address, eeprom| {
        let mut name = TextBuf::<16>::new();
        let _ = write!(name, "0-{address:04x}");
        result = result.and_then(|()| {
            let dir = devices.add_dir(name.as_str(), next_id())?;
            let kind = eeprom.name();
            dir.add("name", value(move |text| writeln!(text, "{kind}"))?)?;
            dir.add(
                "eeprom",
                value(move |text| i2c::read_spd(index, |bytes| text.write_bytes(bytes)))?,
            )
        });
    });
    // As Linux names them: the adapter by its driver, and a device the
    // ACPI namespace names by its ACPI name, as `i2c-PNP0C50:00`.
    i2c::designware::buses(&mut |number| {
        let mut name = TextBuf::<16>::new();
        let _ = write!(name, "i2c-{number}");
        result = result.and_then(|()| {
            devices
                .add_dir(name.as_str(), next_id())?
                .add("name", value(|text| writeln!(text, "Synopsys DesignWare I2C adapter"))?)
        });
    });
    i2c::designware::devices(&mut |device| {
        let Some(hid) = device.hid else { return };
        let mut acpi = TextBuf::<24>::new();
        let _ = write!(acpi, "{hid}:{:02x}", device.instance);
        let mut name = TextBuf::<32>::new();
        let _ = write!(name, "i2c-{acpi}");
        result = result.and_then(|()| {
            devices
                .add_dir(name.as_str(), next_id())?
                .add("name", value(move |text| writeln!(text, "{acpi}"))?)
        });
    });
    result
}

fn version(text: &mut Text) -> fmt::Result {
    writeln!(text, "{}", crate::BANNER)
}

/// The command line without the flags lockdown refused (ADR 0968), so that
/// the programs that read their flags here (Spark's `test-hang`) do not
/// take them either; the log has it whole.
fn cmdline(text: &mut Text) -> fmt::Result {
    let line = CommandLine::new(COMMAND_LINE.get().copied().unwrap_or(""));
    if lockdown::lockdown() == Lockdown::Off {
        return writeln!(text, "{}", line.as_str());
    }
    for (index, word) in line.taken().enumerate() {
        if index > 0 {
            text.write_char(' ')?;
        }
        text.write_str(word)?;
    }
    text.write_char('\n')
}

/// `/kernel/security/lockdown`: the levels, with the kernel's in brackets,
/// as Linux's file has them (`[none] integrity confidentiality`), but for
/// confidentiality, which Radix does not have.
fn lockdown_levels(text: &mut Text) -> fmt::Result {
    match lockdown::lockdown() {
        Lockdown::Off => writeln!(text, "[none] integrity"),
        Lockdown::Integrity => writeln!(text, "none [integrity]"),
    }
}

/// `/kernel/boot/times` (ADR 0474): how long the firmware took to start
/// the boot loader, how long the loader took until the firmware's boot
/// services ended, and when, by the kernel's clock, the kernel started
/// Spark; in nanoseconds, a line each, where known. Linux shows the first
/// two at `/sys/firmware/acpi/fpdt/boot/`.
fn boot_times(text: &mut Text) -> fmt::Result {
    let firmware = Arch::firmware_boot_times().unwrap_or_default();
    let times = [
        ("firmware_ns", firmware.firmware_ns),
        ("loader_ns", firmware.loader_ns),
        ("spark_ns", crate::user::init::spark_started_ns()),
    ];
    for (name, ns) in times {
        if let Some(ns) = ns {
            writeln!(text, "{name} {ns}")?;
        }
    }
    Ok(())
}

fn cpus(text: &mut Text) -> fmt::Result {
    writeln!(text, "{}", crate::sched::online().len())
}

/// `/kernel/class/power_supply`: the firmware's batteries, AC adapters
/// and USB-C ports, and the UPSes plugged in by USB, which come and go.
struct PowerSupplies;

/// The name of USB-C port `number`'s supply, as Linux's.
fn ucsi_name(number: u8) -> TextBuf<40> {
    let mut name = TextBuf::<40>::new();
    let _ = write!(name, "ucsi-source-psy-USBC000:{number:03}");
    name
}

impl Listing for PowerSupplies {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        let firmware = devices::batteries()
            .map(devices::Battery::name)
            .chain(devices::adapters().map(devices::Adapter::name));
        for name in firmware {
            if !f(name, Kind::Directory) {
                return;
            }
        }
        for port in ucsi::ports() {
            if !f(ucsi_name(port.number).as_str(), Kind::Directory) {
                return;
            }
        }
        crate::ups::names(&mut |name| f(name, Kind::Directory));
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let dir = FixedDir::new(next_id())?;
        if let Some(battery) = devices::batteries().find(|battery| battery.name() == name) {
            for &(name, file) in devices::battery_files(battery) {
                dir.add(
                    name,
                    value(move |text| devices::write_battery_file(battery, file, text))?,
                )?;
            }
        } else if let Some(adapter) = devices::adapters().find(|adapter| adapter.name() == name) {
            dir.add("type", value(|text| writeln!(text, "Mains"))?)?;
            dir.add(
                "online",
                value(move |text| {
                    writeln!(text, "{}", u8::from(adapter.online().ok_or(fmt::Error)?))
                })?,
            )?;
        } else if let Some(port) =
            ucsi::ports().find(|port| ucsi_name(port.number).as_str() == name)
        {
            dir.add("type", value(|text| writeln!(text, "USB"))?)?;
            dir.add(
                "online",
                value(move |text| writeln!(text, "{}", u8::from(ucsi::supply(port).0)))?,
            )?;
            dir.add("voltage_now", value(move |text| writeln!(text, "{}", ucsi::supply(port).1))?)?;
            dir.add("current_now", value(move |text| writeln!(text, "{}", ucsi::supply(port).2))?)?;
            dir.add("current_max", value(move |text| writeln!(text, "{}", ucsi::supply(port).3))?)?;
        } else if crate::ups::find(name).is_some() {
            let mut ups_name = TextBuf::<8>::new();
            ups_name.push_str(name);
            for &(file, write) in UPS_FILES {
                let ups_name = ups_name.clone();
                // Read when opened; one unplugged since fails to read.
                let file_value = value(move |text| {
                    let ups = crate::ups::find(ups_name.as_str()).ok_or(fmt::Error)?;
                    write(&ups, text)
                })?;
                dir.add(file, file_value)?;
            }
        } else {
            return Err(Error::NotFound);
        }
        Ok(dir)
    }
}

/// `/kernel/class/backlight`: the panel's backlight, once the kernel has
/// chosen one.
struct Backlights;

impl Listing for Backlights {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        if let Some(backlight) = crate::backlight::chosen() {
            f(backlight.name(), Kind::Directory);
        }
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let backlight = crate::backlight::chosen().filter(|backlight| backlight.name() == name);
        let backlight = backlight.ok_or(Error::NotFound)?;
        let dir = FixedDir::new(next_id())?;
        dir.add("type", value(move |text| writeln!(text, "{}", backlight.class_text()))?)?;
        dir.add(
            "max_brightness",
            value(move |text| writeln!(text, "{}", backlight.max_brightness()))?,
        )?;
        dir.add("brightness", value(move |text| writeln!(text, "{}", backlight.brightness()))?)?;
        dir.add(
            "actual_brightness",
            value(move |text| {
                writeln!(text, "{}", backlight.actual_brightness().ok_or(fmt::Error)?)
            })?,
        )?;
        Ok(dir)
    }
}

/// A UPS's file: writes its value, or fails, as Linux's do, for one the
/// UPS does not say or has not said yet.
type UpsFile = fn(&crate::ups::Ups, &mut Text) -> fmt::Result;

/// A UPS's files (ADR 0741), as Linux's power supply class names them,
/// with `load`, `time_to_empty_alert_min` and `shuts_down` of Dukovo's
/// own.
const UPS_FILES: &[(&str, UpsFile)] = &[
    ("type", |_, text| writeln!(text, "UPS")),
    ("scope", |_, text| writeln!(text, "System")),
    ("status", |ups, text| writeln!(text, "{}", read(ups)?.status().as_str())),
    ("online", |ups, text| writeln!(text, "{}", u8::from(!read(ups)?.on_battery()))),
    ("capacity", |ups, text| writeln!(text, "{}", read(ups)?.percent().ok_or(fmt::Error)?)),
    ("capacity_level", |ups, text| {
        let state = read(ups)?;
        let percent = state.percent().ok_or(fmt::Error)?;
        let level = if state.low() {
            "Critical"
        } else if percent <= state.low_percent() {
            "Low"
        } else if percent >= 100 {
            "Full"
        } else {
            "Normal"
        };
        writeln!(text, "{level}")
    }),
    ("capacity_alert_min", |ups, text| writeln!(text, "{}", read(ups)?.low_percent())),
    ("time_to_empty_now", |ups, text| writeln!(text, "{}", read(ups)?.run_time.ok_or(fmt::Error)?)),
    ("time_to_empty_alert_min", |ups, text| writeln!(text, "{}", read(ups)?.low_seconds())),
    ("load", |ups, text| writeln!(text, "{}", read(ups)?.load.ok_or(fmt::Error)?)),
    ("health", |ups, text| {
        let replace = read(ups)?.need_replacement.ok_or(fmt::Error)?;
        writeln!(text, "{}", if replace { "Dead" } else { "Good" })
    }),
    ("shuts_down", |_, text| writeln!(text, "{}", u8::from(crate::ups::shuts_down()))),
    ("model_name", |ups, text| writeln!(text, "{}", ups.model)),
    ("manufacturer", |ups, text| writeln!(text, "{}", ups.maker)),
];

/// What a UPS said, once its reports were read.
fn read(ups: &crate::ups::Ups) -> core::result::Result<radix_hid::power::State, fmt::Error> {
    if ups.read { Ok(ups.state) } else { Err(fmt::Error) }
}

/// `/kernel/firmware`: the memory map, what became of the CPU microcode
/// the boot loader handed over, if it handed any (ADR 0468), the slots the
/// firmware's tables list, and its ACPI tables. Out of line, so that the
/// report's buffer is not in [`make`]'s frame, which a mount's system call
/// has.
#[inline(never)]
fn firmware(root: &FixedDir) -> Result<()> {
    let firmware = root.add_dir("firmware", next_id())?;
    let memmap: radix_vfs::mem::KBox<dyn Listing> = mem::boxed(MemoryMap)?;
    firmware.add("memmap", ListedDir::make(next_id(), memmap)?)?;
    if Arch::microcode_report(&mut TextBuf::<256>::new()).is_ok() {
        firmware.add("microcode", value(|text| Arch::microcode_report(text))?)?;
    }
    if crate::dmi::found() {
        firmware.add("slots", value(slots)?)?;
    }
    acpi_tables::add(&firmware)?;
    Ok(())
}

/// `/kernel/class/watchdog/watchdog0`: the watchdog the kernel found, as
/// Linux's files describe it. Out of line, as [`firmware`] is.
#[inline(never)]
fn watchdog_class(class: &FixedDir, found: &Watchdog) -> Result<()> {
    let dir = class.add_dir("watchdog", next_id())?.add_dir("watchdog0", next_id())?;
    let Watchdog { name, min_seconds, max_seconds, restarted } = *found;
    dir.add("identity", value(move |text| writeln!(text, "{name}"))?)?;
    dir.add(
        "state",
        value(|text| {
            let active = crate::watchdog::state().0;
            writeln!(text, "{}", if active { "active" } else { "inactive" })
        })?,
    )?;
    dir.add("timeout", value(|text| writeln!(text, "{}", crate::watchdog::state().1))?)?;
    dir.add("min_timeout", value(move |text| writeln!(text, "{min_seconds}"))?)?;
    dir.add("max_timeout", value(move |text| writeln!(text, "{max_seconds}"))?)?;
    let status = if restarted { 32 } else { 0 };
    dir.add("bootstatus", value(move |text| writeln!(text, "{status}"))?)?;
    Ok(())
}

/// `/kernel/class/typec`: the firmware's USB-C ports.
fn typec_class(class: &FixedDir) -> Result<()> {
    let dir = class.add_dir("typec", next_id())?;
    for port in ucsi::ports() {
        let mut name = TextBuf::<16>::new();
        let _ = write!(name, "port{}", port.number - 1);
        let port_dir = dir.add_dir(name.as_str(), next_id())?;
        port_dir.add("data_role", value(move |text| ucsi::write_data_role(port, text))?)?;
        port_dir.add("power_role", value(move |text| ucsi::write_power_role(port, text))?)?;
        port_dir.add("port_type", value(move |text| ucsi::write_port_type(port, text))?)?;
        port_dir.add(
            "power_operation_mode",
            value(move |text| writeln!(text, "{}", port.reading().status.power.as_str()))?,
        )?;
    }
    Ok(())
}

/// `/kernel/class/thermal`: the firmware's thermal zones, and the CPUs
/// their passive cooling slows.
fn thermal_class(class: &FixedDir) -> Result<()> {
    let dir = class.add_dir("thermal", next_id())?;
    if pstate::driver().is_some() {
        for (index, _) in pstate::cpus().enumerate() {
            let mut name = TextBuf::<24>::new();
            let _ = write!(name, "cooling_device{index}");
            let device = dir.add_dir(name.as_str(), next_id())?;
            device.add("type", value(|text| writeln!(text, "Processor"))?)?;
            device.add("max_state", value(|text| writeln!(text, "{STEPS}"))?)?;
            device.add("cur_state", value(|text| writeln!(text, "{}", pstate::step()))?)?;
        }
    }
    for (index, zone) in thermal::zones().enumerate() {
        let mut name = TextBuf::<24>::new();
        let _ = write!(name, "thermal_zone{index}");
        let zone_dir = dir.add_dir(name.as_str(), next_id())?;
        zone_dir.add("type", value(|text| writeln!(text, "acpitz"))?)?;
        zone_dir.add(
            "temp",
            value(move |text| {
                let now = zone.temperature().ok_or(fmt::Error)?;
                writeln!(text, "{}", now.millicelsius())
            })?,
        )?;
        zone_dir.add("mode", value(|text| writeln!(text, "enabled"))?)?;
        zone_dir.add("policy", value(|text| writeln!(text, "step_wise"))?)?;
        zone_dir.add("available_policies", value(|text| writeln!(text, "step_wise"))?)?;
        for (trip, (kind, _)) in zone.trips().listed().enumerate() {
            let mut name = TextBuf::<32>::new();
            let _ = write!(name, "trip_point_{trip}_type");
            zone_dir.add(name.as_str(), value(move |text| writeln!(text, "{kind}"))?)?;
            name.clear();
            let _ = write!(name, "trip_point_{trip}_temp");
            // As the firmware last said, which it may change (0x81).
            let temp = move |text: &mut Text| {
                let (_, at) =
                    zone.trips().listed().find(|&(now, _)| now == kind).ok_or(fmt::Error)?;
                writeln!(text, "{}", at.millicelsius())
            };
            zone_dir.add(name.as_str(), value(temp)?)?;
            name.clear();
            let _ = write!(name, "trip_point_{trip}_hyst");
            zone_dir.add(name.as_str(), value(|text| writeln!(text, "0"))?)?;
        }
    }
    Ok(())
}

/// `/kernel/class/tty`: the serial ports.
fn tty_class(class: &FixedDir, ports: &[Option<serial::About>]) -> Result<()> {
    let dir = class.add_dir("tty", next_id())?;
    for about in ports.iter().flatten().copied() {
        let port = dir.add_dir(about.name().as_str(), next_id())?;
        port.add("port", value(move |text| writeln!(text, "0x{:X}", about.base))?)?;
        let console = if about.log { 'Y' } else { 'N' };
        port.add("console", value(move |text| writeln!(text, "{console}"))?)?;
        port.add("kind", value(move |text| writeln!(text, "{}", about.kind.word()))?)?;
        if let serial::Kind::Pci { address, .. } = about.kind {
            port.add("pci", value(move |text| writeln!(text, "{address}"))?)?;
        }
        port.add("interrupt", value(move |text| writeln!(text, "{}", about.interrupt))?)?;
        if let Some(line) = about.firmware {
            port.add("firmware_console", value(move |text| writeln!(text, "{}n8", line.rate))?)?;
        }
    }
    Ok(())
}

/// `/kernel/class/dmi/id`: the firmware's names for the machine.
fn dmi_class(class: &FixedDir) -> Result<()> {
    let id = class.add_dir("dmi", next_id())?.add_dir("id", next_id())?;
    let mut result = Ok(());
    crate::dmi::files(&mut |name, file| {
        if result.is_ok() {
            result =
                value(move |text| writeln!(text, "{file}")).and_then(|node| id.add(name, node));
        }
    });
    result
}

/// `/kernel/class/hwmon`: the temperature sensors.
fn hwmon_class(class: &FixedDir) -> Result<()> {
    let dir = class.add_dir("hwmon", next_id())?;
    let mut index = 0;
    let mut result = Ok(());
    hwmon::devices(&mut |device| {
        if result.is_ok() {
            result = hwmon_device(&dir, index, device);
            index += 1;
        }
    });
    result
}

/// `hwmon<index>`, for `device`.
fn hwmon_device(dir: &FixedDir, index: usize, device: hwmon::Device) -> Result<()> {
    let mut name = TextBuf::<16>::new();
    let _ = write!(name, "hwmon{index}");
    let device_dir = dir.add_dir(name.as_str(), next_id())?;
    let device_name = device.name();
    device_dir.add("name", value(move |text| writeln!(text, "{device_name}"))?)?;
    let mut result = Ok(());
    hwmon::channels(device, &mut |channel| {
        for &file in channel.files() {
            if result.is_err() {
                return;
            }
            let mut name = TextBuf::<32>::new();
            let _ = write!(name, "{}{}_{}", channel.kind(), channel.number(), file.suffix());
            result = value(move |text| hwmon::write_file(channel, file, text))
                .and_then(|generated| device_dir.add(name.as_str(), generated));
        }
    });
    result
}

/// `/kernel/class/powercap`: the processor packages' energy counters. Only
/// root reads them: how fast they go up tells of what other programs compute
/// (Platypus, CVE-2020-8694).
fn powercap_class(class: &FixedDir) -> Result<()> {
    let dir = class.add_dir("powercap", next_id())?;
    let root = Access { owner: 0, group: 0, mode: 0o400 };
    let mut result = Ok(());
    // What is in a package is numbered from 0.
    let mut inner = 0;
    energy::zones(&mut |zone| {
        if result.is_err() {
            return;
        }
        let mut name = TextBuf::<24>::new();
        let _ = match zone.domain {
            Domain::Package => {
                inner = 0;
                write!(name, "intel-rapl:{}", zone.package)
            }
            _ => {
                inner += 1;
                write!(name, "intel-rapl:{}:{}", zone.package, inner - 1)
            }
        };
        result = powercap_zone(&dir, name.as_str(), zone, root);
    });
    result
}

/// `name` in `/kernel/class/powercap`, for `zone`.
fn powercap_zone(dir: &FixedDir, name: &str, zone: energy::Zone, access: Access) -> Result<()> {
    let files = dir.add_dir(name, next_id())?;
    files.add(
        "name",
        value(move |text| {
            energy::write_name(zone, text)?;
            writeln!(text)
        })?,
    )?;
    let used = move |text: &mut Text| {
        let count = energy::read(zone).ok_or(fmt::Error)?;
        writeln!(text, "{}", count.microjoules)
    };
    files.add("energy_uj", Generated::with_access(next_id(), mem::boxed(used)?, access)?)?;
    let range =
        move |text: &mut Text| writeln!(text, "{}", energy::read(zone).ok_or(fmt::Error)?.range);
    files.add("max_energy_range_uj", value(range)?)
}

/// `/kernel/devices/system/cpu`: the CPUs' lists, each CPU's frequency's
/// policy where they pick their own speed (ADR 0202), each CPU's idle
/// states (ADR 0795), and the processor's flaws.
fn cpu(system: &FixedDir) -> Result<()> {
    let dir = system.add_dir("cpu", next_id())?;
    let present = |text: &mut Text| match Arch::cpu_count() {
        0 | 1 => writeln!(text, "0"),
        count => writeln!(text, "0-{}", count - 1),
    };
    dir.add("possible", value(present)?)?;
    dir.add("present", value(present)?)?;
    dir.add("online", value(|text| writeln!(text, "{}", crate::sched::online()))?)?;
    cpu_flaws(&dir)?;
    let idle = dir.add_dir("cpuidle", next_id())?;
    // Linux's names: its ACPI driver, or none where C1 is all there is.
    let firmware = Arch::idle_states(0).len() > 1;
    idle.add(
        "current_driver",
        value(move |text| writeln!(text, "{}", if firmware { "acpi_idle" } else { "none" }))?,
    )?;
    let driver = pstate::driver();
    let cpufreq = match driver {
        Some(_) => Some(dir.add_dir("cpufreq", next_id())?),
        None => None,
    };
    for cpu in 0..Arch::cpu_count() {
        let mut name = TextBuf::<16>::new();
        let _ = write!(name, "cpu{cpu}");
        let cpu_dir = dir.add_dir(name.as_str(), next_id())?;
        cpu_idle(&cpu_dir, cpu)?;
        let (Some(driver), Some(cpufreq)) = (driver, &cpufreq) else { continue };
        if !pstate::cpus().any(|on| on == cpu) {
            continue;
        }
        let mut name = TextBuf::<16>::new();
        let _ = write!(name, "policy{cpu}");
        let policy = cpufreq.add_dir(name.as_str(), next_id())?;
        for &(file_name, file) in pstate::files(driver) {
            policy.add(file_name, value(move |text| pstate::write_file(cpu, file, text))?)?;
        }
        let mut target = TextBuf::<32>::new();
        let _ = write!(target, "../cpufreq/policy{cpu}");
        cpu_dir.add("cpufreq", Link::make(next_id(), target.as_str())?)?;
    }
    Ok(())
}

/// `cpu<cpu>/cpuidle`: a directory for each of the CPU's idle states,
/// shallowest first, with the files Linux's have: the state's name and
/// description, its exit latency and target residency in microseconds,
/// how often the CPU entered it and the microseconds it stayed (ADR 0795).
fn cpu_idle(cpu_dir: &FixedDir, cpu: usize) -> Result<()> {
    let dir = cpu_dir.add_dir("cpuidle", next_id())?;
    for (index, &state) in Arch::idle_states(cpu).iter().enumerate() {
        let mut name = TextBuf::<16>::new();
        let _ = write!(name, "state{index}");
        let state_dir = dir.add_dir(name.as_str(), next_id())?;
        let used = move || crate::sched::idle_state_use(cpu, index);
        state_dir.add("name", value(move |text| writeln!(text, "{}", state.name))?)?;
        state_dir.add("desc", value(move |text| writeln!(text, "{}", state.how))?)?;
        state_dir
            .add("latency", value(move |text| writeln!(text, "{}", state.exit_ns / 1_000))?)?;
        state_dir.add(
            "residency",
            value(move |text| writeln!(text, "{}", state.residency_ns / 1_000))?,
        )?;
        state_dir.add("usage", value(move |text| writeln!(text, "{}", used().0))?)?;
        state_dir.add("time", value(move |text| writeln!(text, "{}", used().1 / 1_000))?)?;
        state_dir.add("disable", value(|text| writeln!(text, "0"))?)?;
    }
    Ok(())
}

/// `/kernel/devices/system/cpu/vulnerabilities`: a file for each
/// speculative-execution flaw the processor can have, named and worded as
/// Linux's `/sys/devices/system/cpu/vulnerabilities` has them (ADR 0790).
/// A machine that knows none has no directory.
fn cpu_flaws(cpu: &FixedDir) -> Result<()> {
    let names = Arch::cpu_flaws();
    if names.is_empty() {
        return Ok(());
    }
    let dir = cpu.add_dir("vulnerabilities", next_id())?;
    for &name in names {
        dir.add(name, value(move |text| Arch::cpu_flaw(name, text))?)?;
    }
    Ok(())
}

/// A file of one value, written when it is opened.
fn value(generate: impl Fn(&mut Text) -> fmt::Result + Send + Sync + 'static) -> Result<NodeRef> {
    let generate: Generator = mem::boxed(generate)?;
    Generated::make(next_id(), generate)
}

/// `/kernel/fs/space`: a line for each filesystem mounted, in the order of
/// `/processes/mounts`: where it is mounted, escaped as there, the size of
/// its blocks in bytes, how many blocks it has and how many are free, and
/// how many files it can hold and how many more, zero for a filesystem
/// that keeps no count. The kernel's own filesystems (`/processes`,
/// `/kernel`, `/devices`, pipes) hold nothing, and a FUSE filesystem's
/// answer comes from a program that may never give it, so they are left
/// out.
fn space(text: &mut Text) -> fmt::Result {
    let Some(vfs) = super::vfs() else { return Ok(()) };
    // The filesystems are asked once the mount table is let go, as one may
    // wait for its disk to answer.
    let mut mounts = mem::vec();
    let mut short = false;
    vfs.mounts(|mount| {
        let kind = mount.fs.kind();
        let held_nothing =
            matches!(kind, FsKind::Proc | FsKind::Sys | FsKind::Dev | FsKind::Pipe | FsKind::Fuse);
        if short || held_nothing {
            return;
        }
        let held = mem::copy(mount.path().as_bytes())
            .and_then(|path| mem::push(&mut mounts, (path, mount.fs.clone())));
        short = held.is_err();
    });
    // A list with mounts left out would read as one without them.
    if short {
        return Err(fmt::Error);
    }
    for (path, fs) in &mounts {
        let info = fs.info();
        text.write_char('/')?;
        let path = core::str::from_utf8(path).unwrap_or("?");
        super::procfs::write_escaped_str(text, path, b" \t\n\\")?;
        writeln!(
            text,
            " {} {} {} {} {}",
            info.block_size, info.blocks, info.free, info.files, info.free_files
        )?;
    }
    Ok(())
}

/// `/kernel/fs/btrfs`: a directory per Btrfs filesystem mounted, named by
/// its ID as a UUID.
struct BtrfsVolumes;

/// A Btrfs filesystem's ID as Linux writes it: `xxxxxxxx-xxxx-xxxx-xxxx-
/// xxxxxxxxxxxx`, in lower case.
fn uuid_text(id: &[u8; 16]) -> TextBuf<36> {
    let mut text = TextBuf::new();
    for (at, byte) in id.iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            let _ = text.write_char('-');
        }
        let _ = write!(text, "{byte:02x}");
    }
    text
}

impl Listing for BtrfsVolumes {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        for (id, _) in &super::btrfs_volumes() {
            if !f(uuid_text(id).as_str(), Kind::Directory) {
                return;
            }
        }
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let volumes = super::btrfs_volumes();
        let (_, fs) =
            volumes.iter().find(|(id, _)| uuid_text(id).as_str() == name).ok_or(Error::NotFound)?;
        let dir = FixedDir::new(next_id())?;
        // Each file reads the filesystem when it is opened, so that a disk
        // failing shows at once; one unmounted since fails to read.
        let count = |pick: fn(&radix_btrfs::BtrfsFs) -> usize| {
            let fs = fs.clone();
            value(move |text| writeln!(text, "{}", pick(&*fs.upgrade().ok_or(fmt::Error)?)))
        };
        dir.add("disks", count(|fs| fs.disks().0)?)?;
        dir.add("missing", count(|fs| fs.disks().1)?)?;
        dir.add("behind", count(radix_btrfs::BtrfsFs::behind)?)?;
        // A line for each kind of block group, with its profiles.
        let profiled = fs.clone();
        let profiles =
            value(move |text| profiled.upgrade().ok_or(fmt::Error)?.profiles().write(text))?;
        dir.add("profiles", profiles)?;
        // The disks and partitions it is on, a name a line, as Linux's
        // `devices` folder has them: which disks a volume uses is told to
        // anyone, who may not open a disk to read it there.
        let held = fs.clone();
        let devices = value(move |text| {
            let fs = held.upgrade().ok_or(fmt::Error)?;
            let mut written = Ok(());
            disk::for_each(|entry| {
                if written.is_ok() && fs.has_disk(&entry.device) {
                    written = writeln!(text, "{}", entry.name.as_str());
                }
            });
            written
        })?;
        dir.add("devices", devices)?;
        let fs = fs.clone();
        let label = value(move |text| {
            radix_vfs::FileSystem::label(&*fs.upgrade().ok_or(fmt::Error)?, text)?;
            writeln!(text)
        })?;
        dir.add("label", label)?;
        Ok(dir)
    }
}

/// `/kernel/block`: a directory per disk and partition.
struct Blocks;

impl Listing for Blocks {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        let mut more = true;
        disk::for_each(|entry| {
            if more {
                more = f(entry.name.as_str(), Kind::Directory);
            }
        });
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let mut found: Option<(DeviceRef, Option<disk::Place>, Option<disk::Ident>)> = None;
        disk::for_each(|entry| {
            if entry.name.as_str() == name {
                found = Some((entry.device.clone(), entry.place, entry.ident));
            }
        });
        let (device, place, ident) = found.ok_or(Error::NotFound)?;
        let dir = FixedDir::new(next_id())?;
        let info = device.info();
        dir.add("size", value(move |text| writeln!(text, "{}", info.sectors))?)?;
        dir.add("ro", value(move |text| writeln!(text, "{}", u8::from(info.read_only)))?)?;
        // A partition has its number and first sector, and its disk the
        // queue, as on Linux; its type and PARTUUID, which Linux has only
        // through udev, are here too.
        if let Some(place) = place {
            dir.add("partition", value(move |text| writeln!(text, "{}", place.number))?)?;
            dir.add("start", value(move |text| writeln!(text, "{}", place.first))?)?;
            dir.add("parttype", value(move |text| writeln!(text, "{}", place.kind))?)?;
            dir.add("partuuid", value(move |text| writeln!(text, "{}", place.unique))?)?;
            return Ok(dir);
        }
        // Whether its medium comes and goes, as Linux has it; for a drive
        // whose does, how many times one went in or came out since it was
        // found, which volumed(8) watches (ADR 0430).
        let drive = disk::removable::find(name);
        let removable = u8::from(drive.is_some());
        dir.add("removable", value(move |text| writeln!(text, "{removable}"))?)?;
        if let Some(drive) = drive {
            // An optical drive says what disc is in it (ADR 0431), and
            // how many times its eject button was pressed while its disc
            // was locked in, which volumed(8) watches too (ADR 0432).
            if drive.disc().is_some() {
                let disc = drive.clone();
                let what =
                    value(move |text| writeln!(text, "{}", disc.disc().unwrap_or(Disc::None)))?;
                dir.add("disc", what)?;
                let pressed = drive.clone();
                let count = value(move |text| writeln!(text, "{}", pressed.eject_requests()))?;
                dir.add("eject_requests", count)?;
            }
            // A floppy drive says what sizes of disk it formats, which
            // floppy(1) reads (ADR 0436).
            if drive.kind() == disk::removable::Kind::Floppy {
                let sizes = drive.formats();
                let formats = value(move |text| {
                    for (at, size) in sizes.iter().enumerate() {
                        write!(text, "{}{}", if at == 0 { "" } else { " " }, size.name)?;
                    }
                    writeln!(text)
                })?;
                dir.add("formats", formats)?;
            }
            dir.add("media_changes", value(move |text| writeln!(text, "{}", drive.changes()))?)?;
        }
        // What the disk says it is, where Linux has an NVMe controller's.
        if let Some(ident) = ident {
            let device = dir.add_dir("device", next_id())?;
            device.add("model", value(move |text| writeln!(text, "{}", ident.model()))?)?;
            device.add("serial", value(move |text| writeln!(text, "{}", ident.serial()))?)?;
            let firmware = value(move |text| writeln!(text, "{}", ident.firmware()))?;
            device.add("firmware_rev", firmware)?;
        }
        if device.stats().is_some() {
            let device = device.clone();
            dir.add("stat", value(move |text| stat(text, &device.stats().unwrap_or_default()))?)?;
        }
        let queue = dir.add_dir("queue", next_id())?;
        let (sector, logical) = (radix_block::SECTOR, u64::from(info.logical_block));
        for (name, number) in [
            ("logical_block_size", logical),
            ("physical_block_size", u64::from(info.block_size)),
            ("minimum_io_size", u64::from(info.block_size)),
            ("optimal_io_size", 0),
            ("rotational", u64::from(info.rotational)),
            ("discard_granularity", if info.discard_sectors > 0 { logical } else { 0 }),
            ("discard_max_bytes", info.discard_sectors.saturating_mul(sector)),
        ] {
            queue.add(name, value(move |text| writeln!(text, "{number}"))?)?;
        }
        Ok(dir)
    }
}

/// A disk's `stat`, as Linux writes it: reads, reads merged, sectors
/// read and milliseconds reading; the same of writes; requests in
/// flight, milliseconds busy and milliseconds of every request; the same
/// four of discards; flushes and milliseconds flushing. Radix merges no
/// requests, so those are 0.
fn stat(text: &mut Text, stats: &radix_block::Stats) -> fmt::Result {
    use radix_block::Stats;
    let ms = |ns: u64| ns / 1_000_000;
    let all_ns: u64 = stats.ns.iter().sum();
    let fields = [
        stats.requests[Stats::READ],
        0,
        stats.sectors[Stats::READ],
        ms(stats.ns[Stats::READ]),
        stats.requests[Stats::WRITE],
        0,
        stats.sectors[Stats::WRITE],
        ms(stats.ns[Stats::WRITE]),
        stats.in_flight,
        ms(stats.busy_ns),
        ms(all_ns),
        stats.requests[Stats::DISCARD],
        0,
        stats.sectors[Stats::DISCARD],
        ms(stats.ns[Stats::DISCARD]),
        stats.requests[Stats::FLUSH],
        ms(stats.ns[Stats::FLUSH]),
    ];
    for (i, field) in fields.iter().enumerate() {
        let gap = if i == 0 { "" } else { " " };
        write!(text, "{gap}{field:>8}")?;
    }
    text.write_char('\n')
}

/// `/kernel/firmware/memmap`: a directory per range of the firmware's
/// memory map, numbered in its order.
struct MemoryMap;

/// The firmware's memory map, as the kernel was given it.
fn memory_map() -> &'static [MemoryRegion] {
    crate::boot_summary().map_or(&[], |boot| boot.memory_map)
}

/// Linux's name for a kind of memory, as its `/sys/firmware/memmap`
/// gives it.
fn linux_name(kind: MemoryKind) -> &'static str {
    match kind {
        MemoryKind::Usable => "System RAM",
        MemoryKind::Reserved => "Reserved",
        MemoryKind::AcpiReclaimable => "ACPI Tables",
        MemoryKind::AcpiNvs => "ACPI Non-volatile Storage",
        MemoryKind::Defective => "Unusable memory",
    }
}

impl Listing for MemoryMap {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        for index in 0..memory_map().len() {
            let mut name = TextBuf::<8>::new();
            let _ = write!(name, "{index}");
            if !f(name.as_str(), Kind::Directory) {
                break;
            }
        }
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let index: usize = name.parse().map_err(|_| Error::NotFound)?;
        // "1" and not "01": one name for each.
        if name.len() > 1 && name.starts_with('0') {
            return Err(Error::NotFound);
        }
        let region = *memory_map().get(index).ok_or(Error::NotFound)?;
        let dir = FixedDir::new(next_id())?;
        dir.add("start", value(move |text| writeln!(text, "{:#x}", region.start))?)?;
        dir.add("end", value(move |text| writeln!(text, "{:#x}", region.end - 1))?)?;
        dir.add("type", value(move |text| writeln!(text, "{}", linux_name(region.kind)))?)?;
        Ok(dir)
    }
}

/// `/kernel/bus/pci/devices`: a directory per PCI function.
struct PciDevices;

fn address_of(function: &disk::PciFunction) -> TextBuf<16> {
    let mut name = TextBuf::<16>::new();
    let _ = write!(name, "{}", function.address);
    name
}

impl Listing for PciDevices {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        let mut more = true;
        disk::pci_functions(|function| {
            if more {
                more = f(address_of(function).as_str(), Kind::Directory);
            }
        });
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let mut found = None;
        disk::pci_functions(|function| {
            if address_of(function).as_str() == name {
                found = Some(*function);
            }
        });
        let function = found.ok_or(Error::NotFound)?;
        let dir = FixedDir::new(next_id())?;
        dir.add("vendor", value(move |text| writeln!(text, "{:#06x}", function.vendor))?)?;
        dir.add("device", value(move |text| writeln!(text, "{:#06x}", function.device))?)?;
        dir.add("class", value(move |text| writeln!(text, "{:#08x}", function.class))?)?;
        dir.add("revision", value(move |text| writeln!(text, "{:#04x}", function.revision))?)?;
        let (vendor, device) = function.subsystem;
        dir.add("subsystem_vendor", value(move |text| writeln!(text, "{vendor:#06x}"))?)?;
        dir.add("subsystem_device", value(move |text| writeln!(text, "{device:#06x}"))?)?;
        // Read when asked: uACPI gives the nodes after the scan lists the
        // function.
        dir.add(
            "numa_node",
            value(move |text| match disk::numa_node(&function) {
                Some(node) => writeln!(text, "{node}"),
                None => writeln!(text, "-1"),
            })?,
        )?;
        add_error_files(&dir, function.address)?;
        if let Some((label, index)) = crate::dmi::onboard_at(function.address) {
            if let Some(label) = label {
                dir.add("label", value(move |text| writeln!(text, "{label}"))?)?;
            }
            dir.add("index", value(move |text| writeln!(text, "{index}"))?)?;
        }
        Ok(dir)
    }
}

/// `/kernel/firmware/slots`: a line for each system slot the SMBIOS
/// tables list, in their order: its name on the case, its type (as
/// dmidecode names it), its width (`x16`), its use (`available`,
/// `in-use`, `unavailable` or `unknown`) and the address of the PCI
/// device in it, split by tabs, with `-` for what the tables leave out.
/// A name's tab or other control character is a `?`, so a line keeps
/// its five fields.
fn slots(text: &mut Text) -> fmt::Result {
    use radix_smbios::slots::{slot_type_name, width_name};
    let mut result = Ok(());
    crate::dmi::slots(&mut |slot| {
        if result.is_err() {
            return;
        }
        result = (|| {
            match slot.designation {
                Some(name) => write!(text, "{name}\t")?,
                None => write!(text, "-\t")?,
            }
            let kind = slot_type_name(slot.kind).unwrap_or("unknown");
            let width = width_name(slot.width).unwrap_or("unknown");
            write!(text, "{kind}\t{width}\t{}\t", slot.usage.name())?;
            match slot.address {
                Some(address) => writeln!(text, "{address}"),
                None => writeln!(text, "-"),
            }
        })();
    });
    result
}

/// A PCI function's error files (ADR 0663): `error_state` on every one,
/// Linux's `aer_dev_*` counts and `aer_owner` on one with an AER
/// capability, and a root port's `aer_rootport_total_err_*`.
fn add_error_files(dir: &FixedDir, address: radix_hw::pci::Address) -> Result<()> {
    dir.add(
        "error_state",
        value(move |text| {
            writeln!(text, "{}", if pcie::failed(address) { "failed" } else { "normal" })
        })?,
    )?;
    let files = pcie::files(address);
    if files.counts {
        for (name, class) in [
            ("aer_dev_correctable", Class::Correctable),
            ("aer_dev_nonfatal", Class::Nonfatal),
            ("aer_dev_fatal", Class::Fatal),
        ] {
            dir.add(name, value(move |text| pcie::write_counts(address, class, text))?)?;
        }
        dir.add("aer_owner", value(move |text| writeln!(text, "{}", pcie::owner(address)))?)?;
    }
    if files.root {
        for (name, class) in [
            ("aer_rootport_total_err_cor", Class::Correctable),
            ("aer_rootport_total_err_fatal", Class::Fatal),
            ("aer_rootport_total_err_nonfatal", Class::Nonfatal),
        ] {
            dir.add(
                name,
                value(move |text| writeln!(text, "{}", pcie::root_total(address, class)))?,
            )?;
        }
    }
    Ok(())
}

/// `/kernel/devices/system/edac/mc/mc0`: the memory errors the
/// machine-check banks reported since boot (`crate::mce`), as one memory
/// controller whose DIMMs are the banks' channels.
struct MemoryController;

/// mc0's files, besides the `dimm<n>` directories.
const MC_FILES: [&str; 6] = [
    "mc_name",
    "seconds_since_reset",
    "ce_count",
    "ce_noinfo_count",
    "ue_count",
    "ue_noinfo_count",
];

/// A populated memory device's `dimm<n>`: its locator as its label and
/// location (its handle if the tables give none), and its errors, which the
/// firmware's reports name it for ([`crate::ras`]).
fn device_dir(device: crate::dmi::Dimm) -> Result<NodeRef> {
    let dir = FixedDir::new(next_id())?;
    let label = move |text: &mut Text| match device.locator {
        Some(locator) => writeln!(text, "{locator}"),
        None => writeln!(text, "handle {:#06x}", device.handle),
    };
    dir.add("dimm_label", value(label)?)?;
    dir.add("dimm_location", value(label)?)?;
    let counter = move |corrected: bool| {
        value(move |text| {
            let counts = crate::ras::dimm_counts(device.handle);
            writeln!(text, "{}", if corrected { counts.corrected } else { counts.uncorrected })
        })
    };
    dir.add("dimm_ce_count", counter(true)?)?;
    dir.add("dimm_ue_count", counter(false)?)?;
    Ok(dir)
}

/// How many memory devices the SMBIOS tables list as populated: the first
/// `dimm<n>` are theirs, and the rest the banks' channels.
fn devices() -> usize {
    crate::dmi::dimms().map_or(0, crate::dmi::Dimms::len)
}

/// The channel `dimm<n>` names: `n` without leading zeros.
fn dimm_index(name: &str) -> Option<usize> {
    let digits = name.strip_prefix("dimm")?;
    if digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    digits.parse().ok()
}

impl Listing for MemoryController {
    fn list(&self, f: &mut dyn FnMut(&str, Kind) -> bool) {
        for name in MC_FILES {
            if !f(name, Kind::File) {
                return;
            }
        }
        for index in 0..devices() + crate::mce::memory_errors().channels().len() {
            let mut name = TextBuf::<16>::new();
            let _ = write!(name, "dimm{index}");
            if !f(name.as_str(), Kind::Directory) {
                return;
            }
        }
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        use crate::mce::memory_errors;
        // The banks' counts and the firmware's, added.
        let count = |banks: fn(&crate::mce::MemoryErrors) -> u64,
                     firmware: fn(
            (radix_mca::record::Counts, radix_mca::record::Counts),
        ) -> u64| {
            value(move |text| {
                let total =
                    banks(&memory_errors()).saturating_add(firmware(crate::ras::memory_errors()));
                writeln!(text, "{total}")
            })
        };
        match name {
            "mc_name" => value(|text| {
                let name = match (crate::mce::on(), crate::apei::on()) {
                    (true, true) => "Machine check banks and firmware reports",
                    (false, true) => "Firmware reports",
                    _ => "Machine check banks",
                };
                writeln!(text, "{name}")
            }),
            "seconds_since_reset" => {
                value(|text| writeln!(text, "{}", crate::sched::now_ns() / 1_000_000_000))
            }
            "ce_count" => count(
                |errors| errors.corrected,
                |(placed, unplaced)| placed.corrected + unplaced.corrected,
            ),
            "ce_noinfo_count" => {
                count(|errors| errors.corrected_unplaced, |(_, unplaced)| unplaced.corrected)
            }
            "ue_count" => count(
                |errors| errors.uncorrected,
                |(placed, unplaced)| placed.uncorrected + unplaced.uncorrected,
            ),
            "ue_noinfo_count" => {
                count(|errors| errors.uncorrected_unplaced, |(_, unplaced)| unplaced.uncorrected)
            }
            _ => {
                let index = dimm_index(name).ok_or(Error::NotFound)?;
                if let Some(device) = crate::dmi::dimms().and_then(|dimms| dimms.nth(index)) {
                    return device_dir(*device);
                }
                let index = index - devices();
                let place = *memory_errors().channels().get(index).ok_or(Error::NotFound)?;
                let (bank, channel) = (place.bank, place.channel);
                let dir = FixedDir::new(next_id())?;
                let label = move |text: &mut Text| writeln!(text, "bank {bank} channel {channel}");
                dir.add("dimm_label", value(label)?)?;
                dir.add("dimm_location", value(label)?)?;
                let counter = move |corrected: bool| {
                    value(move |text| {
                        let errors = memory_errors();
                        let place = errors.channels().get(index).copied().unwrap_or_default();
                        let count = if corrected { place.corrected } else { place.uncorrected };
                        writeln!(text, "{count}")
                    })
                };
                dir.add("dimm_ce_count", counter(true)?)?;
                dir.add("dimm_ue_count", counter(false)?)?;
                Ok(dir)
            }
        }
    }
}
