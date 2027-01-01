// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The measurements into the TPM (ADR 0973), once everything the start is
//! made of has been read and checked: the files into PCR 9, the kernel's
//! command line into PCR 8 and the image's own parts into PCR 11. What goes
//! where is `measured::parts`'.
//!
//! A computer with no TPM, or firmware with no TCG2 protocol, measures
//! nothing. A measurement that fails is said on the console and the start
//! goes on: the register then lacks what was expected of it, so what is
//! sealed to it stays sealed. `tpm log` shows what was measured.

use alloc::format;

use efiapi::Firmware;
use efiapi::tcg2::{self, LogCopy};
use measured::parts::{self, EV_IPL, Measurement};

use crate::load::Loaded;
use crate::message::say;
use crate::own::Own;

/// Measures the start and copies the firmware's event log; none with no TPM.
pub fn measure<'fw>(
    firmware: &'fw Firmware,
    own: &Own,
    loaded: &Loaded<'_>,
    command_line: &str,
) -> Option<LogCopy<'fw>> {
    if !tcg2::present(firmware) {
        return None;
    }
    extend(firmware, &parts::file(loaded.kernel.path(), loaded.kernel.bytes()));
    for module in &loaded.modules {
        extend(firmware, &parts::file(&module.path, module.bytes()));
    }
    extend(firmware, &parts::command_line(command_line));
    for measurement in &own.image_measurements {
        extend(firmware, measurement);
    }
    let log = tcg2::event_log(firmware);
    if log.is_none() {
        say(firmware, "The TPM's event log cannot be copied; the system will show none.");
    }
    log
}

/// Extends one measurement's register, or says that the TPM did not take it.
fn extend(firmware: &Firmware, measurement: &Measurement<'_>) {
    let Measurement { pcr, hashed, event } = measurement;
    if let Err(status) = tcg2::measure(firmware, *pcr, EV_IPL, hashed, event) {
        say(
            firmware,
            &format!(
                "The TPM did not record a measurement into PCR {pcr}: {status}. \
                 What is sealed to the TPM may not open."
            ),
        );
    }
}
