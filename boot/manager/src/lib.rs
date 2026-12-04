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
//! the screen, the serial ports and step 1c's speech say the same.
//!
//! The program (`src/main.rs`) reads the partition, asks these modules and
//! does what they say. Everything here is tested on the host.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod menu;
pub mod plan;
pub mod words;
