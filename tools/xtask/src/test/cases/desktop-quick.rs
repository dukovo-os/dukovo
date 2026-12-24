// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The volume and the power mode of the person in front (ADR 1209). The
//! first boot sets the machine up as desktop-start's does. In the second,
//! with a virtio sound card, alice signs in and asks on sessiond's socket
//! from a terminal of hers: she sets the volume, one press of a volume key,
//! which her window server hears, is one step of it and no two, and the
//! mute key mutes and unmutes; she sets the power mode and reads it back.
//! The same volume is refused to her over SSH, and to a program of hers
//! once the screens show the people and her session is behind.

use super::super::*;
use super::desktop_start::{alice_has_a_desktop, boot_untouched};
use super::help_session::as_root;
use super::session_prompts::{rest_of_line, terminal};
use super::session_sign_in::{ALICE_PASSWORD, DISKS};

/// The test.
pub const CASE: Case = Case {
    name: "desktop-quick",
    about: "the volume and the power mode of the person in front (ADR 1209): alice sets both on sessiond's socket; one press of a volume key that her window server hears is one step; the mute key mutes and unmutes; the same is refused over SSH and while her session is behind",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[
        "-vga",
        "none",
        "-device",
        "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
        "-device",
        "virtio-tablet-pci,display=gpu0",
        "-audiodev",
        "none,id=snd0",
        "-device",
        "virtio-sound-pci,audiodev=snd0",
    ],
    script: boot_untouched,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: quick }),
};

/// The command that asks `request` of sessiond.
fn asking(request: &str) -> String {
    format!("echo '{request}' | nc -U /system/live/sessiond/socket")
}

/// Asks `request` from the shell that has the keyboard: sessiond's answer,
/// which is logged after `tag`.
pub(super) fn ask(vm: &mut Vm, tag: &str, request: &str) -> Result<String, String> {
    vm.type_text(&format!("logger {tag} \"$({})\"\n", asking(request)))?;
    vm.expect(&format!("alice: {tag} "))?;
    rest_of_line(vm)
}

/// Fails unless the answer to `request` begins with `begins`.
pub(super) fn answers(vm: &mut Vm, tag: &str, request: &str, begins: &str) -> Result<(), String> {
    let answer = ask(vm, tag, request)?;
    if !answer.starts_with(begins) {
        return Err(format!("`{request}` was answered `{answer}`, not `{begins}`"));
    }
    Ok(())
}

/// Has the shell ask `request` once the screens show the people, where it
/// is to be refused, and signs alice in again to session `alice`.
pub(super) fn refused_behind(vm: &mut Vm, alice: u64, request: &str) -> Result<(), String> {
    vm.type_text(&format!(
        "(sleep 10; logger behind \"$({})\") & {}\n",
        asking(request),
        asking("switch")
    ))?;
    // The people, who showed before alice came in too, are not told again.
    vm.expect(&format!("sessiond: session {alice} is locked"))?;
    vm.expect("alice: behind no only the person in front may ask that")?;
    vm.press(&["ret"])?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))
}

/// Turns the machine off from the shell.
pub(super) fn power_off(vm: &mut Vm) -> Result<(), String> {
    vm.type_text(&format!("{}\n", as_root("poweroff")))?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

fn quick(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    vm.expect_anywhere("audiod: playing through virtio0")?;
    terminal(vm, alice)?;

    answers(vm, "set", "volume 40%", "ok 40%")?;
    vm.press(&["volumeup"])?;
    vm.expect("audiod: volume 45%")?;
    // Two steps would be 50%.
    std::thread::sleep(Duration::from_secs(2));
    answers(vm, "stepped", "volume", "ok 45%")?;
    vm.press(&["audiomute"])?;
    vm.expect("audiod: volume 45%, muted")?;
    std::thread::sleep(Duration::from_secs(2));
    answers(vm, "muted", "volume", "ok 45% muted")?;
    vm.press(&["audiomute"])?;
    vm.expect("audiod: volume 45%\n")?;

    answers(vm, "mode", "power-mode saver", "ok")?;
    let mode = ask(vm, "read", "power-mode")?;
    if !mode.contains("\"profile\":\"power-saver\"") {
        return Err(format!("the power mode read back is `{mode}`"));
    }

    over_ssh(vm)?;
    refused_behind(vm, alice, "volume 10%")?;
    answers(vm, "kept", "volume", "ok 45%")?;
    power_off(vm)
}

/// A sign-in of hers over SSH is nobody in front.
fn over_ssh(vm: &mut Vm) -> Result<(), String> {
    vm.type_text(
        "mkdir -m 700 -p .ssh; ssh-keygen -q -t ed25519 -N '' -f .ssh/id_ed25519; cp \
         .ssh/id_ed25519.pub .ssh/authorized_keys; chmod 600 .ssh/authorized_keys\n",
    )?;
    vm.type_text(&format!("{}; logger sshd $?\n", as_root("service sshd enable > /dev/null")))?;
    vm.expect("alice: sshd 0")?;
    vm.type_text(
        "logger ssh \"$(ssh -o StrictHostKeyChecking=no localhost \"echo volume 10% | nc -U \
         /system/live/sessiond/socket\")\"\n",
    )?;
    vm.expect("alice: ssh ")?;
    let answer = rest_of_line(vm)?;
    if answer != "no only the person in front may ask that" {
        return Err(format!("over SSH the volume was answered `{answer}`"));
    }
    Ok(())
}
