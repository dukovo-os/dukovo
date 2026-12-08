// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

#![forbid(unsafe_code)]
//! Dukovo's startup image (ADR 0961): the format of the small PE program the
//! firmware loads to start a system, and the decisions the stub and the boot
//! manager make from it.
//!
//! A startup image is the stub with four sections added by `ob`: `.about`,
//! `.flags`, `.modules` and `.sbat`. The stub reads them from its own memory
//! ([`pe`], [`about`], [`modules`]), reads the boot manager's [`request`], plans
//! the kernel's load ([`elf`], [`memory`]) and builds the Multiboot2 boot
//! information the kernel parses ([`mb2`], [`framebuffer`], [`cmdline`]). The
//! boot manager reads `.sbat` ([`sbat`]) before it starts an image, to
//! refuse a stub whose flaw a release has revoked.
//! Files are named by SHA-256 and checked as they are read ([`hash`]).
//!
//! Nothing here calls the firmware, so every part is tested on the host
//! (`./ob test unit`), and `ob` links the same code to build the images.
//! When a start fails, the stub's message names the part that refused: a
//! `PeError`, `ModulesError`, `ElfError` or `memory::Blocked` carries what
//! and where. The boot tests `boot-manager-fallback` and
//! `boot-manager-memory` cover the stub's use of them.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod about;
pub mod cmdline;
pub mod elf;
pub mod framebuffer;
pub mod hash;
mod le;
pub mod mb2;
pub mod memory;
pub mod modules;
pub mod pe;
pub mod request;
pub mod sbat;
