// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Speech turned on at the install stick's menu goes on into the
//! installer, under UEFI (design 1.2 step 1c, 2 and 7.2). The stick's menu
//! waits for a person here, where the other cases' sticks start their
//! default entry at once, and its default is *Try Dukovo*. QEMU's Intel HD
//! Audio controller with an output codec is the sound card, as in
//! *boot-manager-speech*.
//!
//! Ctrl+Alt+S turns speech on, and the serial port names the codec the
//! menu plays through. Home and Down choose the second entry, *Install
//! Dukovo Desktop* (ADR 1063), and Enter starts it. The kernel's flags are *reader-log*, which logs what
//! the screen reader says, and what the entry and the boot manager add:
//! *install* is the entry's, and *speech* is what the boot manager adds
//! to a stick's live system once speech is on, as *Install Dukovo with
//! speech* has it in its own flags. Neither is in the case's command line,
//! so the installer can only be spoken if the boot manager carried speech
//! on. The installer starts on tty1 and its first page is said to the
//! screen reader, as readerd's log shows, as *install-speech* reads it.
//! The case ends there: the install itself is *install-speech*'s.
//!
//! What the case cannot tell is how the menu sounded before Enter, which
//! *boot-manager-speech* records on an installed system's menu.

use super::super::*;
use super::boot_manager_speech::HD_AUDIO;

/// The test.
pub const CASE: Case = Case {
    name: "boot-manager-speech-stick",
    about: "Ctrl+Alt+S at the install stick's menu turns speech on, and Install starts the installer with the screen reader, whose log shows the Welcome page said, with no speech word on the kernel's command line (design 1.2 step 1c)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // Readerd's log of what it says; the entry gives the rest.
    cmdline: "reader-log",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::LiveMenu,
    cpu_model: None,
    qemu: HD_AUDIO,
    script: boot_manager_speech_stick,
    disks: &[],
    second: None,
};

/// The `boot-manager-speech-stick` test.
fn boot_manager_speech_stick(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    // The stick's menu, on the serial port: its entries, the first of
    // them Try, the one the menu would start by itself.
    vm.expect("Try Dukovo")?;
    vm.expect("Install Dukovo Desktop")?;
    vm.expect("Boot from first disk")?;
    vm.press(&["ctrl-alt-s"])?;
    vm.expect("speech: playing through")?;

    // Install Dukovo Desktop, the second entry, in place of Try.
    vm.press(&["home", "down"])?;
    vm.press(&["ret"])?;
    vm.expect_anywhere("consoled: the screen reader is listening")?;
    vm.expect_anywhere("consoled: started /system/commands/dukovo-install on tty1 as process ")?;
    vm.expect(&format!(
        "readerd: says: Install Dukovo {VERSION}. Welcome, step 1 of 6. This installs Dukovo"
    ))
}
