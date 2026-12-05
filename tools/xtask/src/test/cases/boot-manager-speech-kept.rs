// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Speech kept on in an installed system's *start.env*, under UEFI
//! (design 1.2 step 1c, 2 and 7.2). The first start is seen through, and
//! *boot-setup settings --speech on* writes *start_speech=on* with a menu
//! timeout of 0, and the root, serial console and flags *start.env* held,
//! in the first boot, as a person would on the system. The case does it
//! that way and does not write the file on the host before
//! the boot: the harness has no way to change an installed image's
//! *start.env* but its flags, and the command is what the setting is for.
//! QEMU's Intel HD Audio controller with an output codec is the sound
//! card, and the monitor's wavcapture records what the codec is given
//! from the restart on, as *boot-manager-speech* does.
//!
//! The next start presses no key. A timeout of 0 starts Dukovo at once
//! when speech is off; with speech on the menu is shown anyway, with a
//! countdown of 10 seconds, the serial port names the codec the menu
//! plays through, the countdown runs down to 5 seconds, and Dukovo starts
//! by itself. The recording holds sound.
//!
//! What the case cannot tell is that the countdown began after the first
//! announcement ended: a recording holds sound and no words, and the
//! countdown's seconds are the screen's. The host tests of the boot
//! manager's session check that the countdown is held until then.

use super::super::*;
use super::boot_manager_speech::{HD_AUDIO, holds_sound, listening};
use super::secure_boot::ESP;
use super::update_stage::{power_off, restart, run, started};

/// The test.
pub const CASE: Case = Case {
    name: "boot-manager-speech-kept",
    about: "speech kept on by boot-setup settings --speech on makes the boot manager show its menu with a timeout of 0 and speak without a key: the serial port names the codec, the countdown runs down and Dukovo starts by itself, and QEMU's HD Audio codec is given sound (design 1.2 step 1c)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: HD_AUDIO,
    script: boot_manager_speech_kept,
    disks: &[],
    second: None,
};

/// Writes *start.env* again with speech on and a timeout of 0, through
/// *boot-setup settings*, with the root, the serial console and the
/// machine's flags that *start.env* holds already.
fn keep_speech(vm: &mut Vm) -> Result<(), String> {
    run(
        vm,
        &format!(
            "mkdir -p /tmp/esp && mount -t fat {ESP} /tmp/esp && E=/tmp/esp/boot/grub/start.env \
             && R=$(sed -n 's/^start_root=//p' $E) && C=$(sed -n 's/^start_console=//p' $E) && \
             L=$(sed -n 's/^start_cmdline=//p' $E) && umount /tmp/esp && boot-setup settings \
             --root \"$R\" --console \"$C\" --cmdline \"$L\" --timeout 0 --speech on {ESP} && \
             echo \"kept: $((6 * 7))\""
        ),
        &["kept: 42"],
    )
}

/// The `boot-manager-speech-kept` test.
fn boot_manager_speech_kept(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    started(vm, 'a')?;
    // A start that was not seen through shows the start-trouble screen,
    // which is not the menu this case is about.
    vm.expect_anywhere(&format!(
        "sysupdate: this start of slot A (Dukovo {VERSION}) is seen through"
    ))?;
    keep_speech(vm)?;

    let heard = listening(vm, "speech-kept", |vm| {
        restart(vm)?;
        // No key from here on: the menu shows, speaks and counts down.
        // The countdown's line and the note below the menu are each drawn
        // where they go on the screen, so the note may come before or
        // after the first countdown line on the serial port.
        vm.expect("in 10 s")?;
        vm.expect_anywhere("speech: playing through")?;
        vm.expect("in 5 s")?;
        started(vm, 'a')
    })?;
    holds_sound(&heard, "from the restart to the start of slot A")?;
    power_off(vm)
}
