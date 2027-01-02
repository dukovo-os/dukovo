// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A TPM 2.0 behind a command response buffer, as the processors' own
//! (Intel's PTT, AMD's fTPM) have it (ADR 0972). The kernel must find it by
//! its ACPI table, and its registers must agree with what the start
//! measured, which takes a command and its answer for each.

use super::super::*;
use super::update_stage::{power_off, run};

/// The test.
pub const CASE: Case = Case {
    name: "tpm-crb",
    about: "a computer with a TPM 2.0 behind a command response buffer, as processors' own are: the kernel finds it, and tpm log agrees with every register (ADR 0972)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "console-sign-in=off",
    cpus: 1,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[
        "-chardev",
        TPM_LINE,
        "-tpmdev",
        "emulator,id=tpm0,chardev=tpm",
        "-device",
        "tpm-crb,tpmdev=tpm0",
    ],
    script: tpm_crb,
    disks: &[],
    second: None,
};

fn tpm_crb(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("TPM: IBM 2.0, firmware ")?;
    vm.expect(", CRB at 0xFED40040")?;
    vm.expect("; tty1 is shown")?;
    run(vm, "tpm", &["Version:        2.0", "Interface:      crb", "Measured start: yes, "])?;
    run(
        vm,
        "tpm log > /tmp/log; echo \"log: $? $(grep -c DISAGREE /tmp/log)\"; tail -n 2 /tmp/log",
        &["log: 0 0", "11  agree, after dukovo:root-open"],
    )?;
    power_off(vm)
}
