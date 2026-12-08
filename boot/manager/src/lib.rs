// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dukovo's boot manager (ADR 0960): the decisions, with no firmware calls.
//!
//! [`plan`] decides from what the partition holds which entries the menu
//! has, which is the default, whether the menu shows and what is written
//! before a start, keeping every rule of GRUB's `installed.cfg.in`,
//! `menu.cfg`, `rescue.cfg` and `live.cfg.in`. [`menu`] is the menu's
//! state: the chosen entry, the countdown and what each key does.
//! [`words`] holds every sentence the boot manager shows, in one table, so
//! the screen, the serial ports and step 1c's speech say the same. [`text`]
//! turns the menu into lines of ASCII for the serial ports and the text
//! console, [`keys`] reads a serial port's bytes as keys, and [`ports`]
//! names the serial ports the menu runs on and reads ACPI's SPCR table.
//! [`sbat`] decides whether a startup image's stub has been revoked, and
//! what the machine's revocation level is. [`speech`] is the recorded
//! voice: the texts that have a recording, how a sentence is made of them
//! and how the recordings are kept.
//! [`first_disk`] says which of the firmware's boot options the stick's
//! *Boot from first disk* may start, and [`clock`] counts the time between
//! the menu's looks at its keys.
//!
//! The program (`src/main.rs`) reads the partition, asks these modules and
//! does what they say. Everything here is tested on the host.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod clock;
pub mod first_disk;
pub mod keys;
pub mod look;
pub mod menu;
pub mod plan;
pub mod ports;
pub mod sbat;
pub mod sheet;
pub mod speech;
pub mod text;
pub mod tune;
pub mod words;
