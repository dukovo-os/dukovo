// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernel's settings (ADR 0476): the few values that change how it
//! runs and that a machine's work may want otherwise, which tune(8) sets
//! from a profile through radix-kernel-settings(2) and everyone reads in
//! `/kernel/settings/`.
//!
//! Each takes a list of words or a range of whole numbers, and changes
//! what runs from then on:
//!
//! - `cpu.energy_preference`: what HWP or CPPC weighs the CPUs' speed
//!   against their power with ([`pstate::set_preference`]);
//! - `cpu.boost`: whether the CPUs may run above their base frequency
//!   ([`pstate::set_boost`]);
//! - `cpu.speed`: whether each CPU picks its own speed or is held at the
//!   highest it may run at ([`pstate::set_held`]);
//! - `sched.slice_us`: the fair class's base slice, each thread's from its
//!   next turn ([`sched::set_slice_ns`]);
//! - `pci.link_power`: whether a PCI Express link with nothing to carry
//!   rests ([`link::set_power`]);
//! - `sata.link_power`: whether a SATA disk's link does
//!   ([`ahci::set_links_rest`]);
//! - `nvme.idle_power`: whether an NVMe controller rests while it is idle
//!   ([`nvme::set_idle_rest`]);
//! - `usb.unused`: whether a USB device that no driver runs is suspended
//!   ([`unused::set_suspended`]);
//! - `disk.read_ahead_kib`: the page cache's read-ahead
//!   ([`radix_vfs::cache::set_read_ahead`]);
//! - `net.congestion`: the congestion control of new TCP sockets
//!   ([`radix_net::set_congestion`]).
//!
//! The value each had when the kernel started is kept, for tune(8) to put
//! back. Nothing is kept across a restart.

use core::fmt::{self, Write};

use radix_klog::{TextBuf, info};
use radix_net::Congestion;
use radix_pstate::Preference;
use radix_sync::Once;

use crate::fs::disk::{ahci, nvme};
use crate::pcie::link::{self, Power};
use crate::usb::unused;
use crate::{pstate, sched};

/// What a setting takes.
enum Takes {
    /// One of these words, separated by single spaces.
    Words(&'static str),
    /// A whole number from `min` to `max`, a multiple of `step`.
    Range { min: u64, max: u64, step: u64 },
}

impl Takes {
    /// Whether it takes `value`, written as `list` writes values: a word
    /// of the list, or a number in decimal with no sign and no leading 0.
    fn takes(&self, value: &str) -> bool {
        match *self {
            Takes::Words(words) => words.split(' ').any(|word| word == value),
            Takes::Range { min, max, step } => {
                let canonical = !value.is_empty()
                    && value.bytes().all(|b| b.is_ascii_digit())
                    && (value == "0" || !value.starts_with('0'));
                canonical
                    && value.parse::<u64>().is_ok_and(|n| (min..=max).contains(&n) && n % step == 0)
            }
        }
    }

    fn write(&self, out: &mut dyn Write) -> fmt::Result {
        match *self {
            Takes::Words(words) => out.write_str(words),
            Takes::Range { min, max, step: 1 } => write!(out, "{min}-{max}"),
            Takes::Range { min, max, step } => write!(out, "{min}-{max}/{step}"),
        }
    }
}

/// A setting.
struct Setting {
    name: &'static str,
    takes: Takes,
    /// Writes its value.
    get: fn(&mut dyn Write) -> fmt::Result,
    /// Sets it to a value it takes; false when this machine cannot have
    /// that value.
    set: fn(&str) -> bool,
}

/// Every setting, in the order `list` numbers them.
static SETTINGS: [Setting; 10] = [
    Setting {
        name: "cpu.energy_preference",
        takes: Takes::Words("firmware performance balance_performance balance_power power"),
        get: |out| out.write_str(pstate::preference().map_or("firmware", Preference::name)),
        set: |value| pstate::set_preference(Preference::parse(value)),
    },
    Setting {
        name: "cpu.boost",
        takes: Takes::Words("on off"),
        get: |out| out.write_str(if pstate::boost() { "on" } else { "off" }),
        set: |value| pstate::set_boost(value == "on"),
    },
    Setting {
        name: "cpu.speed",
        takes: Takes::Words("chosen highest"),
        get: |out| out.write_str(if pstate::held() { "highest" } else { "chosen" }),
        set: |value| pstate::set_held(value == "highest"),
    },
    Setting {
        name: "sched.slice_us",
        takes: Takes::Range { min: 500, max: 20_000, step: 1 },
        get: |out| write!(out, "{}", sched::slice_ns() / 1000),
        set: |value| {
            let us: u64 = value.parse().unwrap_or(0);
            sched::set_slice_ns(us * 1000);
            true
        },
    },
    Setting {
        name: "pci.link_power",
        takes: Takes::Words("firmware performance save"),
        get: |out| out.write_str(link::power().name()),
        set: |value| Power::parse(value).is_some_and(link::set_power),
    },
    Setting {
        name: "sata.link_power",
        takes: Takes::Words("performance save"),
        get: |out| out.write_str(if ahci::links_rest() { "save" } else { "performance" }),
        set: |value| {
            ahci::set_links_rest(value == "save");
            true
        },
    },
    Setting {
        name: "nvme.idle_power",
        takes: Takes::Words("performance save"),
        get: |out| out.write_str(if nvme::idle_rest() { "save" } else { "performance" }),
        set: |value| {
            nvme::set_idle_rest(value == "save");
            true
        },
    },
    Setting {
        name: "usb.unused",
        takes: Takes::Words("on suspended"),
        get: |out| out.write_str(if unused::suspended() { "suspended" } else { "on" }),
        set: |value| {
            unused::set_suspended(value == "suspended");
            true
        },
    },
    Setting {
        name: "disk.read_ahead_kib",
        takes: Takes::Range { min: 0, max: 1024, step: 4 },
        get: |out| write!(out, "{}", radix_vfs::cache::read_ahead() * 4),
        set: |value| {
            let kib: usize = value.parse().unwrap_or(0);
            radix_vfs::cache::set_read_ahead(kib / 4);
            true
        },
    },
    Setting {
        name: "net.congestion",
        takes: Takes::Words("cubic reno"),
        get: |out| out.write_str(radix_net::congestion().name()),
        set: |value| {
            if let Some(congestion) = Congestion::parse(value) {
                radix_net::set_congestion(congestion);
            }
            true
        },
    },
];

/// The values the settings had when the kernel started.
static STARTS: [Once<TextBuf<32>>; SETTINGS.len()] = [const { Once::new() }; SETTINGS.len()];

/// Keeps each setting's value at start. Called once the CPUs' speed
/// control has started, which the CPU settings depend on.
pub fn init() {
    for (setting, start) in SETTINGS.iter().zip(&STARTS) {
        let mut value = TextBuf::new();
        let _ = (setting.get)(&mut value);
        let _ = start.set(value);
    }
}

/// How many settings there are.
pub fn count() -> usize {
    SETTINGS.len()
}

/// Setting `index`'s name.
pub fn name(index: usize) -> Option<&'static str> {
    SETTINGS.get(index).map(|setting| setting.name)
}

/// Writes setting `index`'s value.
pub fn value(index: usize, out: &mut dyn Write) -> fmt::Result {
    (SETTINGS.get(index).ok_or(fmt::Error)?.get)(out)
}

/// Writes setting `index`'s line, as radix-kernel-settings(2)'s `list`
/// gives it: its name, value, value at start and the values it takes.
pub fn line(index: usize, out: &mut dyn Write) -> fmt::Result {
    let setting = SETTINGS.get(index).ok_or(fmt::Error)?;
    write!(out, "{} ", setting.name)?;
    (setting.get)(out)?;
    let start = STARTS[index].get().map_or("", |start| start.as_str());
    write!(out, " {start} ")?;
    setting.takes.write(out)
}

/// Why a setting was not set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No setting has the name.
    NoSuchSetting,
    /// The setting does not take the value.
    Value,
    /// This machine cannot have the value.
    NotHere,
}

/// Sets setting `name` to `value` for process `by`, and logs it.
pub fn set(name: &str, value: &str, by: &str) -> Result<(), Refused> {
    let setting = SETTINGS.iter().find(|s| s.name == name).ok_or(Refused::NoSuchSetting)?;
    if !setting.takes.takes(value) {
        return Err(Refused::Value);
    }
    if !(setting.set)(value) {
        return Err(Refused::NotHere);
    }
    info!("Kernel settings: `{by}` set {name} to {value}");
    Ok(())
}
