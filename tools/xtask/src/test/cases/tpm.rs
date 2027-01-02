// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An installed system on a computer with a TPM 2.0 behind the FIFO
//! interface, as discrete chips have (ADRs 0972 and 0973). The kernel must
//! find it, *tpm* must say that the start was measured, and *tpm log* must
//! agree with every register of the chip: PCR 11 after the
//! *dukovo:root-open* that Spark extends, which the firmware's log does not
//! hold. What is sealed to PCR 11 must open at each usual start, so its value
//! comes out the same after a restart; and it must not open once somebody
//! with the disk changed the machine's flags, so with one more flag it comes
//! out different. The device has one holder at a time, and *tpm clear* clears
//! the chip once its words are typed.

use super::super::*;
use super::update_stage::{HEALTH_CHECK_ENDED, power_off, restart, run, seen_through, started};

/// The test.
pub const CASE: Case = Case {
    name: "tpm",
    about: "an installed system on a computer with a TPM 2.0 (TIS): the kernel finds it, tpm says the start was measured and tpm log agrees with every register, PCR 11 after dukovo:root-open; PCR 11 comes out the same after a restart and different with another machine flag, one program holds the chip at a time, and tpm clear clears it (ADRs 0972 and 0973)",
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
    script: tpm,
    disks: &[],
    second: None,
};

/// The installed disk's EFI system partition.
const ESP: &str = "sda2";

/// Waits for the kernel to find the TPM and for the system to start.
fn found(vm: &mut Vm) -> Result<(), String> {
    vm.expect("TPM: IBM 2.0, firmware ")?;
    vm.expect(", TIS at 0xFED40000")?;
    started(vm, 'a')
}

/// What the start measured must be what the chip's registers hold.
fn log_agrees(vm: &mut Vm) -> Result<(), String> {
    run(
        vm,
        "tpm log > /tmp/log; echo \"log: $? $(grep -c DISAGREE /tmp/log)\"; grep -E '^ +(8|9|11)  \
         agree' /tmp/log",
        &["log: 0 0", "8  agree", "9  agree", "11  agree, after dukovo:root-open"],
    )
}

/// Compares PCR 11 with the one the first start kept, which this keeps if
/// there is none yet, and says `same` or `different`.
fn compare(vm: &mut Vm, wanted: &str) -> Result<(), String> {
    run(
        vm,
        "K=/system/state/pcr11; tpm pcrs | grep '^11 ' > /tmp/pcr11; [ -e $K ] || cp /tmp/pcr11 \
         $K; cmp -s /tmp/pcr11 $K && echo \"PCR 11: same $((6 * 7))\" || echo \"PCR 11: \
         different $((6 * 7))\"",
        &[&format!("PCR 11: {wanted} 42")],
    )
}

fn tpm(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    // The first start.
    found(vm)?;
    run(vm, "tpm", &["Version:        2.0", "Interface:      tis", "Measured start: yes, "])?;
    log_agrees(vm)?;
    compare(vm, "same")?;
    // A shell holds the chip with GetRandom's command and its answer unread:
    // the tool waits for it, and says so when it does not go.
    run(
        vm,
        "sh -c 'exec 3<>/devices/tpm0; printf \"\\200\\001\\0\\0\\0\\014\\0\\0\\001\\173\\0\\010\" >&3; echo \
         \"held: $(cat /kernel/tpm/held)\"; tpm pcrs'; echo \"held: $(cat /kernel/tpm/held)\"",
        &["held: 1", "another program is using the TPM", "held: 0"],
    )?;
    seen_through(vm)?;

    // The second, a usual one: what was sealed to the first opens.
    restart(vm)?;
    found(vm)?;
    compare(vm, "same")?;
    // One more flag in the file that anyone with the disk can write.
    run(
        vm,
        &format!(
            "{HEALTH_CHECK_ENDED}; mkdir -p /tmp/esp && mount -t fat {ESP} /tmp/esp && \
             U=$(grep '^start_root=' /tmp/esp/boot/grub/start.env) && umount /tmp/esp && \
             boot-setup settings --root \"${{U#start_root=}}\" --cmdline \
             'console-sign-in=off nokaslr' --timeout 0 {ESP} && echo \
             \"flags: $((6 * 7))\""
        ),
        &["flags: 42"],
    )?;
    seen_through(vm)?;

    // The third: nothing sealed opens.
    restart(vm)?;
    found(vm)?;
    compare(vm, "different")?;
    log_agrees(vm)?;
    run(
        vm,
        "echo no | tpm clear; echo 'clear the TPM' | tpm clear; echo \"cleared: $?\"",
        &["nothing was cleared", "The TPM is cleared.", "cleared: 0"],
    )?;
    seen_through(vm)?;
    power_off(vm)
}
