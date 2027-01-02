// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernel command line.
//!
//! GRUB passes everything after the kernel path on its `multiboot2` line.
//! Flags are separated by spaces and are either a bare name (`kdb`) or
//! `name=value` (`loglevel=debug`). Unknown flags are reported and
//! otherwise ignored. A lone `--` ends the flags: the words after it are
//! the first program's arguments ([`CommandLine::init_args`]), as on
//! Linux. Every flag in [`FLAGS`] is documented in dukovo-boot(7); `ob
//! docs --check` enforces that.
//!
//! Under lockdown ([`crate::lockdown`], ADR 0968) the flags that would
//! weaken the kernel are ignored, each as its [`Locked`] says: every
//! accessor passes over them, and `/kernel/cmdline` leaves them out
//! ([`CommandLine::taken`]), so the programs that read their flags there
//! do not see them either. The kernel logs each one
//! ([`CommandLine::refused`]).

use crate::lockdown::{self, Lockdown};

/// One flag the kernel understands.
#[derive(Clone, Copy, Debug)]
pub struct Flag {
    /// Name before any `=`.
    pub name: &'static str,
    /// Placeholder for the value, or `None` for a bare flag.
    pub value: Option<&'static str>,
    /// One-line description.
    pub summary: &'static str,
    /// Whether lockdown ignores it.
    pub locked: Locked,
}

/// What lockdown does with a flag. Every flag says, so a flag cannot be
/// added without a choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locked {
    /// It is taken under lockdown as at any time.
    Allowed,
    /// It is ignored under lockdown, in any form: it reads or changes the
    /// kernel's memory (`kdb`), turns off a protection (`nokaslr`), or is
    /// for tests and development (`selftest`, `init`).
    Refused,
    /// It is ignored under lockdown with one of these values, which turn a
    /// protection off; a value that leaves the kernel as strong or
    /// stronger is taken (`mitigations=auto,nosmt`).
    RefusedValues(&'static [&'static str]),
}

/// Every flag the kernel understands.
pub const FLAGS: &[Flag] = &[
    Flag {
        name: "loglevel",
        value: Some("level"),
        summary: "lowest message level shown on the consoles: error, warn, info or debug",
        locked: Locked::Allowed,
    },
    Flag {
        name: "kdb",
        value: None,
        summary: "start the kernel debugger on the debug console",
        locked: Locked::Refused,
    },
    Flag {
        name: "dbc",
        value: None,
        summary: "put the console on the first USB controller's Debug Capability, for a debug host",
        locked: Locked::Allowed,
    },
    Flag {
        name: "trace",
        value: None,
        summary: "record trace points from the start of boot",
        locked: Locked::Allowed,
    },
    Flag {
        name: "panic",
        value: Some("seconds"),
        summary: "restart this many seconds after a panic instead of waiting for a key",
        locked: Locked::Allowed,
    },
    Flag {
        name: "quiet",
        value: None,
        summary: "show the startup screen in place of the log until the console starts; Esc shows the log",
        locked: Locked::Allowed,
    },
    Flag {
        name: "nosmp",
        value: None,
        summary: "start only the boot CPU",
        locked: Locked::Allowed,
    },
    Flag {
        name: "mitigations",
        value: Some("mode"),
        summary: "how the kernel closes the processor's speculative-execution flaws: auto, off (only what another flag asks for with on, ibrs or ibpb) or auto,nosmt",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "nosmt",
        value: None,
        summary: "keep the second hardware thread of each core off",
        locked: Locked::Allowed,
    },
    Flag {
        name: "nospectre_v1",
        value: None,
        summary: "leave out the interrupt entry's fence after its SWAPGS choice",
        locked: Locked::Refused,
    },
    Flag {
        name: "spectre_v2",
        value: Some("mode"),
        summary: "how programs are kept from steering the kernel's indirect branches: auto, off, on, ibrs or retpoline",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "nospectre_v2",
        value: None,
        summary: "same as spectre_v2=off",
        locked: Locked::Refused,
    },
    Flag {
        name: "spectre_v2_user",
        value: Some("mode"),
        summary: "whether programs are kept from steering each other's indirect branches: auto, off or on",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "spec_store_bypass_disable",
        value: Some("mode"),
        summary: "whether every load waits for older stores' addresses (SSBD): auto (off), off or on",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "nospec_store_bypass_disable",
        value: None,
        summary: "same as spec_store_bypass_disable=off",
        locked: Locked::Refused,
    },
    Flag {
        name: "retbleed",
        value: Some("mode"),
        summary: "how returns are kept from being predicted from the branch target buffer: auto, off, ibpb or unret",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "spec_rstack_overflow",
        value: Some("mode"),
        summary: "how AMD's return stack overflow is closed: auto, off, ibpb or safe-ret",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "indirect_target_selection",
        value: Some("mode"),
        summary: "keep Intel's indirect branches and returns out of the lower half of a cache line: on or off",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "pti",
        value: Some("mode"),
        summary: "unmap the kernel from programs' page tables while they run, against Meltdown: auto, off or on",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag { name: "nopti", value: None, summary: "same as pti=off", locked: Locked::Refused },
    Flag {
        name: "tsx",
        value: Some("mode"),
        summary: "whether Intel's transactional memory is on: auto (off where the CPU can turn it off), off or on",
        locked: Locked::RefusedValues(&["on"]),
    },
    Flag {
        name: "mds",
        value: Some("mode"),
        summary: "clear the CPU's buffers on return to a program, against microarchitectural data sampling: auto or off",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "tsx_async_abort",
        value: Some("mode"),
        summary: "clear the CPU's buffers against TSX asynchronous abort: auto or off",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "mmio_stale_data",
        value: Some("mode"),
        summary: "clear the CPU's buffers against stale data from device memory: auto or off",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "reg_file_data_sampling",
        value: Some("mode"),
        summary: "clear the CPU's register file against register file data sampling: auto or off",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "tsa",
        value: Some("mode"),
        summary: "clear the CPU's buffers against AMD's transient scheduler attacks: auto or off",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "srbds",
        value: Some("mode"),
        summary: "protect the random number instructions against special register buffer data sampling: auto or off",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "gather_data_sampling",
        value: Some("mode"),
        summary: "protect vector gathers against gather data sampling: auto or off",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "nokaslr",
        value: None,
        summary: "keep the kernel, the direct map and the mapping window at fixed addresses",
        locked: Locked::Refused,
    },
    Flag {
        name: "norandmaps",
        value: None,
        summary: "put programs' stacks, images and anonymous memory in the same places every boot",
        locked: Locked::Refused,
    },
    Flag {
        name: "nopcid",
        value: None,
        summary: "do not tag TLB entries with process-context identifiers (PCIDs)",
        locked: Locked::Allowed,
    },
    Flag {
        name: "noinvpcid",
        value: None,
        summary: "do not flush a PCID's TLB entries with INVPCID, even if the CPU has it",
        locked: Locked::Allowed,
    },
    Flag {
        name: "nox2apic",
        value: None,
        summary: "drive the local APIC in xAPIC mode even if x2APIC is available",
        locked: Locked::Allowed,
    },
    Flag {
        name: "mce",
        value: Some("off"),
        summary: "do not turn machine-check reporting on",
        locked: Locked::Allowed,
    },
    Flag {
        name: "usb",
        value: Some("off"),
        summary: "leave the USB controllers as the firmware left them",
        locked: Locked::Allowed,
    },
    Flag {
        name: "i2c-hid.touchpads",
        value: Some("off"),
        summary: "leave the touchpads on I2C unbound and unpowered, so that one that also answers \
                  on PS/2 can be tried there",
        locked: Locked::Allowed,
    },
    Flag {
        name: "i8042.aux",
        value: Some("on|off"),
        summary: "turn the PS/2 controller's second port on or off, whatever ACPI says of a PS/2 mouse",
        locked: Locked::Allowed,
    },
    Flag {
        name: "i8042.touchpad",
        value: Some("mouse"),
        summary: "read a Synaptics or Elantech touchpad on the PS/2 controller's second port as a \
                  mouse, not in its own protocol",
        locked: Locked::Allowed,
    },
    Flag {
        name: "ups",
        value: Some("show"),
        summary: "show the UPSes plugged in by USB, but do not shut the machine down when one's \
                  battery is low",
        locked: Locked::Allowed,
    },
    Flag {
        name: "tpm",
        value: Some("off"),
        summary: "leave the TPM alone: no /devices/tpm0 and no /kernel/tpm",
        locked: Locked::Allowed,
    },
    Flag {
        name: "aml",
        value: Some("off"),
        summary: "run none of the firmware's AML: no uACPI, and the kernel hears the ACPI power \
                  button itself",
        locked: Locked::Allowed,
    },
    Flag {
        name: "sleep.firmware",
        value: Some("off"),
        summary: "do not tell the firmware's power engine when the machine goes to sleep, for a \
                  machine that does not wake again",
        locked: Locked::Allowed,
    },
    Flag {
        name: "backlight",
        value: Some("video|native"),
        summary: "drive the laptop panel's brightness with ACPI video (video) or the graphics \
                  device's own PWM (native), where the kernel would choose the other or none",
        locked: Locked::Allowed,
    },
    Flag {
        name: "idle",
        value: Some("mode"),
        summary: "how idle CPUs wait: halt keeps them in C1, with HLT; nomwait uses no MWAIT, \
                  so C1 is HLT and deeper states are the firmware's I/O-port ones",
        locked: Locked::Allowed,
    },
    Flag {
        name: "max_cstate",
        value: Some("count"),
        summary: "the most idle states a CPU uses, C1 first: 1 keeps it in C1",
        locked: Locked::Allowed,
    },
    Flag {
        name: "pstate",
        value: Some("off"),
        summary: "leave the CPUs' speed to the firmware, though they have Intel's HWP or AMD's CPPC",
        locked: Locked::Allowed,
    },
    Flag {
        name: "hybrid",
        value: Some("off"),
        summary: "place threads on performance and efficient cores alike, as on a processor whose \
                  cores are all of one kind",
        locked: Locked::Allowed,
    },
    Flag {
        name: "tick",
        value: Some("always"),
        summary: "keep the timer's tick on idle CPUs, which otherwise pause it until they have \
                  a thread to run",
        locked: Locked::Allowed,
    },
    Flag {
        name: "epp",
        value: Some("preference"),
        summary: "the energy preference the CPUs are asked for: performance, balance_performance, \
                  balance_power or power",
        locked: Locked::Allowed,
    },
    Flag {
        name: "iommu",
        value: Some("off"),
        summary: "leave the IOMMU's DMA remapping off, so that every device reaches all memory",
        locked: Locked::RefusedValues(&["off"]),
    },
    Flag {
        name: "mce-poll",
        value: Some("seconds"),
        summary: "read the CPUs' machine-check banks this often (300 by default)",
        locked: Locked::Allowed,
    },
    Flag {
        name: "memreserve",
        value: Some("start,length"),
        summary: "keep the kernel off this range of physical memory, such as 0x20000000,4M; \
                  several ranges are separated by ; or given by repeating the flag",
        locked: Locked::Allowed,
    },
    Flag {
        name: "ip",
        value: Some("address/prefix"),
        summary: "give the first network card this IPv4 address, such as 10.0.2.15/24",
        locked: Locked::Allowed,
    },
    Flag {
        name: "gateway",
        value: Some("address"),
        summary: "send IPv4 packets for other networks through this router",
        locked: Locked::Allowed,
    },
    Flag {
        name: "e1000",
        value: Some("driver"),
        summary: "program leaves the Intel e1000 and e1000e network cards that an IOMMU \
                  isolates to a driver program, e1000d; kernel, the default, drives them in \
                  the kernel",
        locked: Locked::Allowed,
    },
    Flag {
        name: "font",
        value: Some("size"),
        summary: "the kernel console's font: 8x16, 12x24 or 16x32",
        locked: Locked::Allowed,
    },
    Flag {
        name: "virtio-gpu",
        value: Some("store|shared"),
        summary: "store gives each picture a virtio graphics card keeps a store of its own, \
                  in place of the card's text band; shared has the host show the guest's \
                  own pages where it offers to, for the lab; both with a comma between",
        locked: Locked::Allowed,
    },
    Flag {
        name: "memtest",
        value: Some("once|fault"),
        summary: "test the free memory once before the first program, and take the pages \
                  with errors out of use; fault plants one error, for the boot tests",
        locked: Locked::Allowed,
    },
    Flag {
        name: "crashlog",
        value: Some("off"),
        summary: "do not keep the log in memory for the next boot",
        locked: Locked::Allowed,
    },
    Flag {
        name: "crashdump",
        value: Some("off"),
        summary: "write no crash dump when the kernel panics (ADR 0483)",
        locked: Locked::Allowed,
    },
    Flag {
        name: "selftest",
        value: Some("name"),
        summary: "run a self-test at the end of boot: page-fault, crash-reboot, breakpoint, \
                  mm-stress, stack-overflow, smep, smap, tlb, msr, copy, caps, fpu, sched-fair, \
                  sched-rt, sched-pi, sched-balance, lockdep, rcu, oom, user, ipc, fuzz, bench, \
                  iommu, net, gpio, i2c, acpi-method, ps2-pad, stuck-end or slow-end",
        locked: Locked::Refused,
    },
    Flag {
        name: "init-after-selftest",
        value: None,
        summary: "start the first program after the self-test of selftest=, as after a boot without one",
        locked: Locked::Refused,
    },
    Flag {
        name: "fuzz-seed",
        value: Some("number"),
        summary: "the first seed selftest=fuzz gives its programs, to repeat a run; random by \
                  default",
        locked: Locked::Refused,
    },
    Flag {
        name: "lockdep",
        value: Some("on|off"),
        summary: "turn the lock-order checker on or off; it is on by default in debug builds only",
        locked: Locked::Allowed,
    },
    Flag {
        name: "init",
        value: Some("path"),
        summary: "the first program, from the boot archive (/system/commands/spark if not given); \
                  the words after a lone -- are its arguments",
        locked: Locked::Refused,
    },
    Flag {
        name: "qemu-exit",
        value: None,
        summary: "leave QEMU through isa-debug-exit when boot finishes or the kernel panics",
        locked: Locked::Refused,
    },
    Flag {
        name: "console-sign-in",
        value: Some("off"),
        summary: "for consoled, not the kernel: root's shell on each console with no sign-in, \
                  as the boot tests run it",
        locked: Locked::Allowed,
    },
    Flag {
        name: "console",
        value: Some("ttySn,options"),
        summary: "run serial port ttySn at Linux's console options, such as 57600n8 (115200n8 when \
                  none are given), from boot, and give it a sign-in through serial-console; the \
                  last is the primary console. May be given for several ports",
        locked: Locked::Allowed,
    },
    Flag {
        name: "serial-log",
        value: Some("ports"),
        summary: "the serial ports that carry the kernel log, kdb and a panic report: all (the \
                  default), none, or names such as ttyS0,ttyS4",
        locked: Locked::Allowed,
    },
    Flag {
        name: "spcr",
        value: Some("off"),
        summary: "do not make the serial port the firmware's console redirection names (ACPI \
                  SPCR) a console, as the kernel does when no console= is given",
        locked: Locked::Allowed,
    },
    Flag {
        name: "serial-console",
        value: Some("any"),
        summary: "for serial-console, not the kernel: every serial port offers the installer, \
                  which runs on the first where Enter is pressed, as the install stick's serial \
                  console entry starts it",
        locked: Locked::Allowed,
    },
    Flag {
        name: "netlog",
        value: Some("host:port"),
        summary: "for netlog, not the kernel: send the log over UDP to this host as it is \
                  written, to port 6666 if no port is given",
        locked: Locked::Allowed,
    },
    Flag {
        name: "startup-trouble",
        value: None,
        summary: "for login and authd, not the kernel: the consoles' sign-in offers the \
                  startup-trouble menu, which resets an administrator's password; the boot \
                  menu's startup-trouble entry sets it",
        locked: Locked::Allowed,
    },
    Flag {
        name: "essentials",
        value: None,
        summary: "for Spark, not the kernel: only the system's own services start, none an app \
                  or an administrator added; the boot menu's Troubleshooting sets it",
        locked: Locked::Allowed,
    },
    Flag {
        name: "no-desktop",
        value: None,
        summary: "for desktop, not the kernel: no desktop starts at a sign-in, which leaves a \
                  person at their console's prompt, where `desktop` starts it by hand; the boot \
                  menu's Troubleshooting sets it",
        locked: Locked::Allowed,
    },
    Flag {
        name: "firmware-from",
        value: Some("slot"),
        summary: "for the health check, not the kernel: the boot menu's Troubleshooting started \
                  this slot with the CPU microcode of the other slot's firmware set",
        locked: Locked::Allowed,
    },
    Flag {
        name: "root",
        value: Some("UUID=uuid"),
        summary: "for Spark, not the kernel: the Btrfs UUID of the Dukovo root to run the system \
                  from, which an installed system's boot menu gives; Spark mounts no other \
                  disk's root",
        locked: Locked::Allowed,
    },
    Flag {
        name: "slot",
        value: Some("a|b"),
        summary: "for Spark, not the kernel: the system slot GRUB started, which Spark mounts on \
                  /system; slot A without it",
        locked: Locked::Allowed,
    },
    Flag {
        name: "loader",
        value: Some("name"),
        summary: "for Spark, not the kernel: the boot loader that started the system: `dukovo` for \
                  Dukovo's boot manager",
        locked: Locked::Allowed,
    },
    Flag {
        name: "image",
        value: Some("version"),
        summary: "for Spark, not the kernel: the version of the startup image the system started \
                  from",
        locked: Locked::Allowed,
    },
    Flag {
        name: "fallback",
        value: Some("slot"),
        summary: "for Spark, not the kernel: the update in this slot failed, so the version \
                  before started; Spark puts the settings from before the update back",
        locked: Locked::Allowed,
    },
    Flag {
        name: "trial",
        value: Some("number"),
        summary: "for Spark and the health check, not the kernel: the boot menu started this try \
                  of changes bisect, once, in place of the usual start; Spark leaves out the \
                  services the try lists",
        locked: Locked::Allowed,
    },
    Flag {
        name: "test-hang",
        value: None,
        summary: "for Spark, not the kernel: Spark stops responding at every start, as an update \
                  that hangs does, for the update-hang boot test",
        locked: Locked::Refused,
    },
    Flag {
        name: "live",
        value: None,
        summary: "for Spark, not the kernel: the live system, as the install stick's boot menu \
                  starts it: /system stays the boot archive, no disk is the root, and no disk is \
                  mounted but the stick's DUKOVO_LIVE, read-only",
        locked: Locked::Allowed,
    },
    Flag {
        name: "install",
        value: None,
        summary: "for consoled, not the kernel: tty1 runs the installer's screens, as the install \
                  stick's Install Dukovo entry starts them, and root's shell once they end",
        locked: Locked::Allowed,
    },
    Flag {
        name: "rescue",
        value: Some("uuid"),
        summary: "for Spark, consoled and dukovo-rescue, not the kernel: with live, this is \
                  Rescue, for the Dukovo root of this Btrfs UUID: only the consoles, the log and \
                  the reader start, and the consoles run dukovo-rescue",
        locked: Locked::Allowed,
    },
    Flag {
        name: "speech",
        value: None,
        summary: "for readerd, not the kernel: the screen reader speaks from the first screen, \
                  whatever reader.toml says, as the install stick's Install with speech entry \
                  starts it",
        locked: Locked::Allowed,
    },
    Flag {
        name: "reader-log",
        value: None,
        summary: "for readerd, not the kernel: log what the screen reader says, for the boot tests",
        locked: Locked::Allowed,
    },
];

/// The self-tests `selftest=name` runs; radix-debug(7) describes them.
pub const SELFTESTS: &[&str] = &[
    "page-fault",
    "crash-reboot",
    "breakpoint",
    "mm-stress",
    "stack-overflow",
    "smep",
    "smap",
    "tlb",
    "msr",
    "copy",
    "caps",
    "fpu",
    "sched-fair",
    "sched-rt",
    "sched-pi",
    "sched-balance",
    "lockdep",
    "rcu",
    "oom",
    "user",
    "ipc",
    "fuzz",
    "bench",
    "iommu",
    "net",
    "gpio",
    "i2c",
    "acpi-method",
    "ps2-pad",
    "stuck-end",
    "slow-end",
];

/// Why a `memreserve=` value is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemReserveError {
    /// A range is not `start,length`.
    Shape,
    /// A number is not decimal or `0x` hex, with an optional K, M or G.
    Number,
    /// The length is zero, or the range ends past the address space.
    Range,
}

impl core::fmt::Display for MemReserveError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            MemReserveError::Shape => "a range is not start,length",
            MemReserveError::Number => {
                "a number is not decimal or 0x hex with an optional K, M or G"
            }
            MemReserveError::Range => "a range is empty or ends past the address space",
        })
    }
}

/// A number of `memreserve=`: decimal or `0x` hex, then an optional K, M
/// or G (powers of 1024, either case).
fn memreserve_number(text: &str) -> Result<u64, MemReserveError> {
    let (digits, scale) = match text.as_bytes().last() {
        Some(b'k' | b'K') => (&text[..text.len() - 1], 1 << 10),
        Some(b'm' | b'M') => (&text[..text.len() - 1], 1 << 20),
        Some(b'g' | b'G') => (&text[..text.len() - 1], 1 << 30),
        _ => (text, 1),
    };
    let value = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) if hex.bytes().all(|b| b.is_ascii_hexdigit()) => u64::from_str_radix(hex, 16),
        Some(_) => return Err(MemReserveError::Number),
        None if digits.bytes().all(|b| b.is_ascii_digit()) => digits.parse(),
        None => return Err(MemReserveError::Number),
    };
    value.ok().and_then(|value| value.checked_mul(scale)).ok_or(MemReserveError::Number)
}

/// One `start,length` of `memreserve=`, as the pages it covers: the range
/// is rounded outward to whole 4 KiB pages.
fn memreserve_range(item: &str) -> Result<core::ops::Range<u64>, MemReserveError> {
    let (start, length) = item.split_once(',').ok_or(MemReserveError::Shape)?;
    let (start, length) = (memreserve_number(start)?, memreserve_number(length)?);
    let end = start.checked_add(length).filter(|_| length > 0).ok_or(MemReserveError::Range)?;
    let end = end.checked_add(0xfff).ok_or(MemReserveError::Range)? & !0xfff;
    Ok((start & !0xfff)..end)
}

/// The page ranges a `memreserve=` value gives: `start,length` pairs
/// separated by `;`. A value with any malformed pair is refused whole, so
/// that no half of it is reserved.
pub fn parse_memreserve(
    value: &str,
) -> Result<impl Iterator<Item = core::ops::Range<u64>> + '_, MemReserveError> {
    for item in value.split(';') {
        memreserve_range(item)?;
    }
    Ok(value.split(';').filter_map(|item| memreserve_range(item).ok()))
}

/// A parsed view of the command line, under the kernel's lockdown as it
/// was when the view was made.
#[derive(Clone, Copy, Debug)]
pub struct CommandLine<'a> {
    text: &'a str,
    lockdown: Lockdown,
}

impl<'a> CommandLine<'a> {
    /// Wraps the raw command line, under the kernel's lockdown now.
    pub fn new(text: &'a str) -> Self {
        Self::under(text, lockdown::lockdown())
    }

    /// Wraps the raw command line, under `lockdown`.
    pub fn under(text: &'a str, lockdown: Lockdown) -> Self {
        Self { text, lockdown }
    }

    /// The raw text.
    pub fn as_str(&self) -> &'a str {
        self.text
    }

    /// Every flag as (name, value): the words up to a lone `--`, but for
    /// those lockdown refuses.
    pub fn flags(&self) -> impl Iterator<Item = (&'a str, Option<&'a str>)> + 'a {
        let lockdown = self.lockdown;
        words(self.text).filter(move |&word| !refuses(lockdown, word)).map(split)
    }

    /// The flags lockdown refused, as they were written, for the log.
    pub fn refused(&self) -> impl Iterator<Item = &'a str> + 'a {
        let lockdown = self.lockdown;
        words(self.text).filter(move |&word| refuses(lockdown, word))
    }

    /// The words the kernel took, for `/kernel/cmdline`: every word but the
    /// flags lockdown refused, and a lone `--` and the words after it as
    /// they are.
    pub fn taken(&self) -> impl Iterator<Item = &'a str> + 'a {
        let lockdown = self.lockdown;
        let mut arguments = false;
        self.text.split_ascii_whitespace().filter(move |&word| {
            arguments |= word == "--";
            arguments || !refuses(lockdown, word)
        })
    }

    /// The words after a lone `--`: the first program's arguments.
    pub fn init_args(&self) -> impl Iterator<Item = &'a str> + 'a {
        self.text.split_ascii_whitespace().skip_while(|&word| word != "--").skip(1)
    }

    /// Whether the bare flag `name` is present.
    pub fn has(&self, name: &str) -> bool {
        self.flags().any(|(flag, value)| flag == name && value.is_none())
    }

    /// The value of the last `name=value` flag.
    pub fn value(&self, name: &str) -> Option<&'a str> {
        self.flags().filter(|&(flag, _)| flag == name).filter_map(|(_, value)| value).last()
    }

    /// Every `memreserve=` value, in order: the flag may be repeated.
    pub fn memreserve_values(&self) -> impl Iterator<Item = &'a str> + 'a {
        self.flags().filter(|&(flag, _)| flag == "memreserve").filter_map(|(_, value)| value)
    }

    /// What the last `console=` flag for serial port `name` gives as its
    /// options: `Some(None)` for `console=ttyS1`, `Some(Some("57600n8"))`
    /// for `console=ttyS1,57600n8`, and `None` when no `console=` names
    /// the port. Names compare whole: `ttyS1` is not `ttyS10`.
    pub fn console_options(&self, name: &str) -> Option<Option<&'a str>> {
        self.flags()
            .filter(|&(flag, _)| flag == "console")
            .filter_map(|(_, value)| value)
            .filter_map(|value| match value.split_once(',') {
                Some((port, options)) => (port == name).then_some(Some(options)),
                None => (value == name).then_some(None),
            })
            .last()
    }

    /// The port the last `console=` flag names, without its options: the
    /// primary console, as Linux's `/dev/console` is.
    pub fn primary_console(&self) -> Option<&'a str> {
        let value =
            self.flags().filter(|&(flag, _)| flag == "console").filter_map(|(_, v)| v).last()?;
        Some(value.split_once(',').map_or(value, |(port, _)| port))
    }

    /// Whether serial port `name` carries the kernel log, `kdb` and a
    /// panic report, as `serial-log=` says: every port without it or with
    /// `all`, none with `none`, otherwise those its comma-separated list
    /// names.
    pub fn carries_log(&self, name: &str) -> bool {
        match self.value("serial-log") {
            None | Some("all") => true,
            Some("none") => false,
            Some(ports) => ports.split(',').any(|port| port == name),
        }
    }

    /// Whether the serial port the firmware sends its console to (ACPI's
    /// SPCR on a PC) is a console, run at the firmware's speed from boot
    /// and given a sign-in (ADR 0481): when no `console=` flag is given,
    /// as Linux takes it on Arm servers, and no `spcr=off`.
    pub fn firmware_console(&self) -> bool {
        self.value("spcr") != Some("off") && !self.flags().any(|(flag, _)| flag == "console")
    }

    /// Flags the kernel does not know, for a warning at boot.
    pub fn unknown(&self) -> impl Iterator<Item = &'a str> + 'a {
        self.flags()
            .map(|(name, _)| name)
            .filter(|name| !FLAGS.iter().any(|flag| flag.name == *name))
    }
}

/// The words before a lone `--`.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split_ascii_whitespace().take_while(|&word| word != "--")
}

/// A flag's name and its value, if it has one.
fn split(flag: &str) -> (&str, Option<&str>) {
    match flag.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (flag, None),
    }
}

/// Whether `lockdown` refuses the flag `word`. A flag the kernel does not
/// know is not refused: it is reported as unknown.
fn refuses(lockdown: Lockdown, word: &str) -> bool {
    if lockdown == Lockdown::Off {
        return false;
    }
    let (name, value) = split(word);
    FLAGS.iter().find(|flag| flag.name == name).is_some_and(|flag| match flag.locked {
        Locked::Allowed => false,
        Locked::Refused => true,
        Locked::RefusedValues(values) => value.is_some_and(|value| values.contains(&value)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flaw_flags_match_the_ones_the_plan_reads() {
        for &(name, values) in radix_cpuflaws::FLAGS {
            let flag = FLAGS.iter().find(|flag| flag.name == name);
            let flag = flag.unwrap_or_else(|| panic!("{name} is not in FLAGS"));
            assert_eq!(flag.value.is_some(), !values.is_empty(), "{name}");
        }
        let linux = [
            "mitigations",
            "nosmt",
            "nospectre_v1",
            "spectre_v2",
            "nospectre_v2",
            "spectre_v2_user",
            "spec_store_bypass_disable",
            "nospec_store_bypass_disable",
            "retbleed",
            "spec_rstack_overflow",
            "tsx",
            "mds",
            "tsx_async_abort",
            "mmio_stale_data",
            "reg_file_data_sampling",
            "tsa",
            "srbds",
            "gather_data_sampling",
            "indirect_target_selection",
            "pti",
            "nopti",
            "l1tf",
            "nospectre_bhb",
            "spectre_bhi",
            "ssbd",
        ];
        for flag in FLAGS.iter().filter(|flag| linux.contains(&flag.name)) {
            let known = radix_cpuflaws::FLAGS.iter().any(|&(name, _)| name == flag.name);
            assert!(known, "{} is not in the cpuflaws list", flag.name);
        }
    }

    /// The flags lockdown refuses, and with which values: dukovo-boot(7)
    /// and ADR 0968 give the reasons.
    const REFUSED: [(&str, Option<&str>); 30] = [
        ("kdb", None),
        ("nokaslr", None),
        ("norandmaps", None),
        ("iommu", Some("off")),
        ("mitigations", Some("off")),
        ("nospectre_v1", None),
        ("spectre_v2", Some("off")),
        ("nospectre_v2", None),
        ("spectre_v2_user", Some("off")),
        ("spec_store_bypass_disable", Some("off")),
        ("nospec_store_bypass_disable", None),
        ("retbleed", Some("off")),
        ("spec_rstack_overflow", Some("off")),
        ("indirect_target_selection", Some("off")),
        ("pti", Some("off")),
        ("nopti", None),
        ("tsx", Some("on")),
        ("mds", Some("off")),
        ("tsx_async_abort", Some("off")),
        ("mmio_stale_data", Some("off")),
        ("reg_file_data_sampling", Some("off")),
        ("tsa", Some("off")),
        ("srbds", Some("off")),
        ("gather_data_sampling", Some("off")),
        ("selftest", None),
        ("init-after-selftest", None),
        ("fuzz-seed", None),
        ("qemu-exit", None),
        ("test-hang", None),
        ("init", None),
    ];

    #[test]
    fn every_flag_is_refused_under_lockdown_as_the_table_says() {
        for flag in FLAGS {
            let table =
                REFUSED.iter().find(|&&(name, _)| name == flag.name).map(|&(_, value)| value);
            match (flag.locked, table) {
                (Locked::Allowed, None) | (Locked::Refused, Some(None)) => {}
                (Locked::RefusedValues(values), Some(Some(value))) if values == [value] => {}
                (locked, table) => panic!("{}: {locked:?}, the table says {table:?}", flag.name),
            }
        }
        for (name, _) in REFUSED {
            assert!(FLAGS.iter().any(|flag| flag.name == name), "{name} is not in FLAGS");
        }
    }

    #[test]
    fn lockdown_refuses_every_cpu_flaw_flag_that_turns_a_protection_off() {
        for &(name, values) in radix_cpuflaws::FLAGS {
            let flag = FLAGS.iter().find(|flag| flag.name == name).unwrap();
            let weakening: &[&str] = match name {
                // Both keep the kernel as strong or stronger.
                "nosmt" => &[],
                "tsx" => &["on"],
                _ if values.is_empty() => {
                    assert_eq!(flag.locked, Locked::Refused, "{name}");
                    continue;
                }
                _ => &["off"],
            };
            for value in values {
                let word = format!("{name}={value}");
                let line = CommandLine::under(&word, Lockdown::Integrity);
                assert_eq!(line.refused().count() == 1, weakening.contains(value), "{word}");
            }
            if weakening.is_empty() {
                assert_eq!(flag.locked, Locked::Allowed, "{name}");
            }
        }
    }

    #[test]
    fn lockdown_ignores_the_flags_that_weaken_the_kernel() {
        let text = "kdb nokaslr iommu=off mitigations=auto,nosmt tsx=off tsx=on loglevel=debug \
                    selftest=mm-stress dbc -- kdb init=/x";
        let line = CommandLine::under(text, Lockdown::Integrity);
        assert!(!line.has("kdb") && !line.has("nokaslr") && line.has("dbc"));
        assert_eq!(line.value("iommu"), None);
        assert_eq!(line.value("selftest"), None);
        assert_eq!(line.value("mitigations"), Some("auto,nosmt"));
        // The stronger value given first is taken, the weaker one after it
        // is not.
        assert_eq!(line.value("tsx"), Some("off"));
        assert_eq!(
            line.refused().collect::<Vec<_>>(),
            ["kdb", "nokaslr", "iommu=off", "tsx=on", "selftest=mm-stress"]
        );
        assert_eq!(line.unknown().count(), 0);
        // The first program's words are its own.
        assert_eq!(line.init_args().collect::<Vec<_>>(), ["kdb", "init=/x"]);
        assert_eq!(
            line.taken().collect::<Vec<_>>(),
            ["mitigations=auto,nosmt", "tsx=off", "loglevel=debug", "dbc", "--", "kdb", "init=/x"]
        );

        let open = CommandLine::under(text, Lockdown::Off);
        assert!(open.has("kdb") && open.has("nokaslr"));
        assert_eq!(open.value("tsx"), Some("on"));
        assert_eq!(open.refused().count(), 0);
        assert!(open.taken().eq(text.split_ascii_whitespace()));
    }

    #[test]
    fn parses_flags_and_values() {
        let line = CommandLine::new("  qemu-exit loglevel=debug kdb  loglevel=warn x=1 ");
        assert!(line.has("qemu-exit"));
        assert!(line.has("kdb"));
        assert!(!line.has("loglevel"));
        assert_eq!(line.value("loglevel"), Some("warn"));
        assert_eq!(line.value("kdb"), None);
        assert_eq!(line.unknown().collect::<Vec<_>>(), ["x"]);
        assert_eq!(line.init_args().count(), 0);
    }

    #[test]
    fn words_after_a_lone_dash_dash_are_arguments() {
        let line = CommandLine::new("kdb init=/a -- /system/tests/hello -- kdb x=1");
        assert!(line.has("kdb"));
        assert_eq!(line.value("init"), Some("/a"));
        assert_eq!(line.unknown().count(), 0);
        let args: Vec<_> = line.init_args().collect();
        assert_eq!(args, ["/system/tests/hello", "--", "kdb", "x=1"]);
    }

    #[test]
    fn console_names_a_port_whole() {
        let line =
            CommandLine::new("console=tty0 console=ttyS1,9600 console=ttyS10 -- console=ttyS2");
        assert_eq!(line.console_options("ttyS1"), Some(Some("9600")));
        assert_eq!(line.console_options("ttyS10"), Some(None));
        assert_eq!(line.console_options("ttyS0"), None);
        assert_eq!(line.console_options("ttyS2"), None);
        // The last for a port counts, as for any flag.
        let line = CommandLine::new("console=ttyS1,9600 console=ttyS1,57600n8 console=ttyS1");
        assert_eq!(line.console_options("ttyS1"), Some(None));
    }

    #[test]
    fn the_last_console_is_the_primary() {
        assert_eq!(
            CommandLine::new("console=ttyS4 console=ttyS1,57600").primary_console(),
            Some("ttyS1")
        );
        assert_eq!(CommandLine::new("console=ttyS0 console=tty0").primary_console(), Some("tty0"));
        assert_eq!(CommandLine::new("quiet -- console=ttyS0").primary_console(), None);
        assert_eq!(CommandLine::new("console").primary_console(), None);
    }

    #[test]
    fn serial_log_chooses_ports() {
        assert!(CommandLine::new("quiet").carries_log("ttyS4"));
        assert!(CommandLine::new("serial-log=all").carries_log("ttyS4"));
        assert!(!CommandLine::new("serial-log=none").carries_log("ttyS0"));
        let line = CommandLine::new("serial-log=ttyS0,ttyS4");
        assert!(line.carries_log("ttyS0") && line.carries_log("ttyS4"));
        assert!(!line.carries_log("ttyS1") && !line.carries_log("ttyS40"));
        // The last counts.
        assert!(!CommandLine::new("serial-log=all serial-log=ttyS1").carries_log("ttyS0"));
        assert!(CommandLine::new("serial-log=all -- serial-log=none").carries_log("ttyS0"));
    }

    #[test]
    fn the_firmwares_console_counts_when_no_console_is_given() {
        assert!(CommandLine::new("quiet live install serial-console=any").firmware_console());
        assert!(!CommandLine::new("console=ttyS1,57600").firmware_console());
        // Any console, as on Linux: the screen's too.
        assert!(!CommandLine::new("console=tty0").firmware_console());
        assert!(!CommandLine::new("spcr=off").firmware_console());
        assert!(CommandLine::new("spcr=on -- console=ttyS0 spcr=off").firmware_console());
    }

    fn ranges_of(value: &str) -> Result<Vec<core::ops::Range<u64>>, MemReserveError> {
        parse_memreserve(value).map(Iterator::collect)
    }

    fn refused_by(value: &str) -> Option<MemReserveError> {
        parse_memreserve(value).err()
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn memreserve_takes_hex_decimal_and_suffixes() {
        let ranges = ranges_of;
        assert_eq!(ranges("0x1000,0x2000"), Ok(vec![0x1000..0x3000]));
        assert_eq!(ranges("4096,8192"), Ok(vec![0x1000..0x3000]));
        assert_eq!(ranges("512M,4k"), Ok(vec![0x2000_0000..0x2000_1000]));
        assert_eq!(ranges("0x1G,1m"), Ok(vec![0x4000_0000..0x4010_0000]));
        assert_eq!(ranges("0X2000K,1K"), Ok(vec![0x80_0000..0x80_1000]));
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn memreserve_rounds_outward() {
        let ranges = ranges_of;
        assert_eq!(ranges("0x1800,0x1000"), Ok(vec![0x1000..0x3000]));
        assert_eq!(ranges("0x1fff,1"), Ok(vec![0x1000..0x2000]));
        assert_eq!(ranges("0x2000,1"), Ok(vec![0x2000..0x3000]));
    }

    #[test]
    fn memreserve_takes_several_ranges() {
        let ranges = ranges_of;
        assert_eq!(ranges("0x1000,1;0x5000,0x2000"), Ok(vec![0x1000..0x2000, 0x5000..0x7000]));
        let line = CommandLine::new("memreserve=0x1000,1 kdb memreserve=0x5000,1;0x9000,1");
        assert_eq!(line.memreserve_values().collect::<Vec<_>>(), ["0x1000,1", "0x5000,1;0x9000,1"]);
        assert_eq!(line.unknown().count(), 0);
    }

    #[test]
    fn memreserve_refuses_malformed_values_whole() {
        let refused = refused_by;
        assert_eq!(refused(""), Some(MemReserveError::Shape));
        assert_eq!(refused("0x1000"), Some(MemReserveError::Shape));
        assert_eq!(refused("0x1000,"), Some(MemReserveError::Number));
        assert_eq!(refused("0x,4k"), Some(MemReserveError::Number));
        assert_eq!(refused("12ab,4k"), Some(MemReserveError::Number));
        assert_eq!(refused("1,2,3"), Some(MemReserveError::Number));
        assert_eq!(refused("-1,4k"), Some(MemReserveError::Number));
        assert_eq!(refused("0x1000,0"), Some(MemReserveError::Range));
        assert_eq!(refused("0xfffffffffffff000,0x2000"), Some(MemReserveError::Range));
        assert_eq!(refused("0xfffffffffffffff0,0x8"), Some(MemReserveError::Range));
        assert_eq!(refused("99999999999G,1"), Some(MemReserveError::Number));
        // One bad range refuses the good one before it.
        assert_eq!(refused("0x1000,1;oops"), Some(MemReserveError::Shape));
        assert_eq!(refused("0x1000,1;"), Some(MemReserveError::Shape));
    }

    #[test]
    fn flag_names_are_unique_and_simple() {
        for (i, flag) in FLAGS.iter().enumerate() {
            // A driver's own setting is named after it, as Linux names
            // one: `i8042.aux`, one dot between two simple words.
            let mut words = flag.name.split('.');
            let simple = |word: &str| {
                !word.is_empty()
                    && word.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'
                    })
            };
            assert!(words.next().is_some_and(simple), "{}", flag.name);
            assert!(words.next().is_none_or(simple), "{}", flag.name);
            assert!(words.next().is_none(), "{}", flag.name);
            assert!(FLAGS[i + 1..].iter().all(|other| other.name != flag.name));
        }
    }

    #[test]
    fn the_flags_ob_test_gives_are_known() {
        let line = CommandLine::new("selftest=crash-reboot init-after-selftest panic=0 qemu-exit");
        assert_eq!(line.unknown().count(), 0, "{:?}", line.unknown().collect::<Vec<_>>());
    }

    #[test]
    fn the_boot_managers_words_are_known() {
        let line = CommandLine::new("root=UUID=x slot=a loader=dukovo image=1.2.0 panic=10 quiet");
        assert_eq!(line.unknown().collect::<Vec<_>>(), Vec::<&str>::new());
        assert_eq!(line.value("loader"), Some("dukovo"));
        assert_eq!(line.value("image"), Some("1.2.0"));
    }

    #[test]
    fn selftest_summary_names_every_test() {
        let flag = FLAGS.iter().find(|flag| flag.name == "selftest").unwrap();
        for name in SELFTESTS {
            assert!(flag.summary.contains(name), "the selftest flag does not mention {name}");
        }
    }
}
