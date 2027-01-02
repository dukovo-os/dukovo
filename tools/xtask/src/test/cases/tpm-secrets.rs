// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Secrets sealed by the TPM (ADR 0985), on an installed system with a TPM
//! behind the FIFO interface. A service reads its secret before `tpm secrets
//! on`, and again after a restart, once the service `secrets` has opened it;
//! the file on the disk then holds no plain secret. `tpm secrets off` puts
//! it back.

use super::super::*;
use super::update_stage::{power_off, restart, run, seen_through, started};

/// The test.
pub const CASE: Case = Case {
    name: "tpm-secrets",
    about: "an installed system with a TPM: a service reads its secret, tpm secrets on seals the file on the disk, the service reads it again after a restart, and tpm secrets off puts it back",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[
        "-chardev",
        TPM_LINE,
        "-tpmdev",
        "emulator,id=tpm0,chardev=tpm",
        "-device",
        "tpm-tis,tpmdev=tpm0",
    ],
    script: secrets,
    disks: &[],
    second: None,
};

/// The secret's file on the disk.
const FILE: &str = "/system/state/spark/secrets/keeper/password";

/// A setup step that says its secret. The secret is set from a sum, and
/// looked for with a pattern, so that what the screen shows of it was read by
/// the service and typed by nobody.
const SERVICE: &str = "service_version = 2\\nprogram = \"/system/commands/cat\"\\narguments = \
                       [\"/system/state/spark/secrets/keeper/password\"]\\nsecrets = \
                       [\"password\"]\\nrestart = \"never\"\\n[ready]\\nwhen = \"ended\"\\n";

/// The service started at boot and read its secret.
fn read(vm: &mut Vm) -> Result<(), String> {
    run(
        vm,
        "i=0; while [ $i -lt 60 ] && ! service keeper logs | grep -q 'hunter24[2]'; do sleep 1; \
         i=$((i + 1)); done; service keeper logs | grep 'hunter24[2]'",
        &["hunter242"],
    )
}

fn secrets(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    started(vm, 'a')?;
    run(
        vm,
        &format!(
            "printf '{SERVICE}' > /system/settings/spark/services/keeper.toml && echo \
             hunter2$((6 * 7)) | service secret set keeper password && service keeper start"
        ),
        &["set keeper's secret password"],
    )?;
    read(vm)?;
    run(
        vm,
        &format!(
            "tpm secrets on --yes; echo \"on: $?\"; head -n 1 {FILE}; echo \"plain: $(grep -c \
             hunter2 {FILE})\""
        ),
        &["on: 0", "dukovo-sealed 1", "plain: 0"],
    )?;
    seen_through(vm)?;

    restart(vm)?;
    started(vm, 'a')?;
    run(vm, "tpm secrets status", &["sealed by the TPM, and open"])?;
    read(vm)?;
    run(
        vm,
        &format!("tpm secrets off --yes; echo \"off: $?\"; echo \"plain: $(grep -c hunter2 {FILE})\""),
        &["off: 0", "plain: 1"],
    )?;
    seen_through(vm)?;
    power_off(vm)
}
