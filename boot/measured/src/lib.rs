// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

#![forbid(unsafe_code)]
//! Measured boot (ADR 0973): what Dukovo measures into the TPM's platform
//! configuration registers, and the log that says what went into them.
//!
//! [`parts`] holds what is measured, so that the stub, which measures, and
//! whoever predicts or explains a register, such as `tpm`, cannot differ.
//! [`log`] reads the TCG event log the firmware keeps, which the stub hands
//! to the kernel and the kernel shows in `/kernel/tpm/event-log`.
//!
//! Nothing here calls the firmware or the TPM, so all of it is tested on the
//! host (`./ob test unit`), and the log's reader has a fuzz target. When a
//! register does not have the value expected of it, `tpm log` shows each
//! measurement and where the chip and the log disagree.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod log;
pub mod parts;
