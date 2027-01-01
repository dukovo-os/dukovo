// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A disk that a key server opens (ADRs 0983 and 0984), with two machines
//! from the install stick. The first installs Dukovo onto an encrypted disk.
//! The second runs the stick's live system beside it, where `key-server on`
//! makes the server. The first is bound to it with the thumbprint the second
//! shows, and not with another one; its next start waits for nobody. While the
//! server is off, a start asks for the passphrase on the serial console, and
//! opens by itself once the server is on again. After `key-server rotate`
//! the running system moves its binding to the new key, so that the old one
//! can go. With the server taken out again a start asks, though the server
//! answers. The host's *cryptsetup* then opens the disk with the passphrase.

use super::super::*;
use super::encrypted_root::{
    LONG_SECONDS, PROMPT, as_root, install_with, open_at_start, power_off, restart, sign_in, target,
};
use super::install_uefi::live_shell;

pub const CASE: Case = Case {
    name: "key-server",
    about: "a disk that a key server opens (ADRs 0983 and 0984), with a second machine as the server: an encrypted install is bound to it by its thumbprint and its next start waits for nobody; while the server is off the start asks, and opens by itself once it is on again; after key-server rotate the binding moves to the new key and the old one is forgotten; without the binding the start asks",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // The live menu entry has its own flags before these.
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Live,
    cpu_model: None,
    // A hub joins this machine's card, the cable and the harness, which
    // gives both machines their addresses. QEMU's user network would reset
    // their connections to each other ([`super::super::addresses`]).
    qemu: &[
        KEEPS_DISK,
        "-netdev",
        ADDRESSES,
        "-netdev",
        "hubport,id=port0,hubid=0,netdev=addresses",
        "-netdev",
        CABLE[0],
        "-netdev",
        "hubport,id=port1,hubid=0,netdev=cable",
        "-netdev",
        "hubport,id=hub0,hubid=0",
        "-device",
        "virtio-net-pci,netdev=hub0,mac=52:54:00:12:34:b4",
        PEER,
        "",
        "-netdev",
        CABLE[1],
        "-device",
        "virtio-net-pci,netdev=cable,mac=52:54:00:12:34:b5",
    ],
    script: install,
    disks: &[target("")],
    second: Some(SecondBoot { cmdline: "", before: super::install_uefi::nothing, script: bound }),
};

/// The first boot, from the stick.
fn install(vm: &mut Vm, case: &Case) -> Result<(), String> {
    addresses::give(&addresses_line(vm.dir(), case.name))?;
    install_with(vm, "encrypted-rescue.json", "vda", &["vda4 is encrypted"])
}

/// A command on the server, whose live system's shell is root's, and what
/// its screen then shows.
fn on_server(vm: &mut Vm, command: &str, shown: &[&str]) -> Result<Vec<String>, String> {
    let server = vm.peer()?;
    server.type_text(&format!("clear; {command}\n"))?;
    server.expect_screen(shown).map_err(|err| format!("the server, `{command}`: {err}"))?;
    server.screen()
}

/// Starts the key server, and gives its address and its key's thumbprint.
fn serve(vm: &mut Vm) -> Result<(String, String), String> {
    vm.boot_peer()?;
    live_shell(vm.peer()?)?;
    on_server(vm, "key-server on", &["The key server is on, now and at each start."])?;
    let screen = on_server(vm, "key-server status", &["The key server is on.", " today"])?;
    let mut words = screen.iter().flat_map(|line| line.split_whitespace());
    let url = words.find(|word| word.starts_with("http://10.0.2."));
    let url = url.ok_or_else(|| format!("the server has no address: {}", screen.join(" | ")))?;
    Ok((url.to_owned(), thumbprint(&screen)?))
}

/// The thumbprint of the key in use, on the line after its heading.
fn thumbprint(screen: &[String]) -> Result<String, String> {
    let heading = screen.iter().position(|line| line.starts_with("Key (compare"));
    let under = heading.and_then(|at| screen.get(at + 1)).map(|line| line.trim());
    under
        .filter(|name| name.len() == 43)
        .map(str::to_owned)
        .ok_or_else(|| format!("the server shows no thumbprint: {}", screen.join(" | ")))
}

/// Waits until the key server at `address` opened the disk, with nobody to
/// answer the question, and signs in.
fn opened_by(vm: &mut Vm, address: &str) -> Result<(), String> {
    vm.expect(&format!("Unlocked by the key server at {address}."))?;
    vm.expect("spark: /system is Dukovo's root on ")?;
    sign_in(vm)
}

/// The second boot, from the installed disk.
fn bound(vm: &mut Vm, case: &Case) -> Result<(), String> {
    addresses::give(&addresses_line(vm.dir(), case.name))?;
    open_at_start(vm)?;
    let (url, key) = serve(vm)?;
    let address = url.trim_start_matches("http://").trim_end_matches(":7500").to_owned();
    sign_in(vm)?;
    let wrong = "A".repeat(43);
    as_root(
        vm,
        &format!("encrypt key-server add {url} --thumbprint {wrong}; echo wrong $?"),
        &["has no key with the thumbprint", "wrong 1"],
        60,
    )?;
    as_root(
        vm,
        &format!("encrypt key-server add {url} --thumbprint {key}; echo bound $?"),
        &["The system's disk opens by itself while", "bound 0"],
        LONG_SECONDS,
    )?;
    restart(vm)?;
    opened_by(vm, &address)?;

    // Off: the start asks, and the server opens it once it is on again.
    on_server(vm, "key-server off", &["The key server is off."])?;
    restart(vm)?;
    vm.expect(PROMPT)?;
    on_server(vm, "key-server on", &["The key server is on, now and at each start."])?;
    opened_by(vm, &address)?;

    // New keys: the running system moves on to them, with a minute for the
    // network and the first look after the start.
    let screen = on_server(vm, "key-server rotate; key-server status", &["New key: ", "Old keys "])?;
    let new = thumbprint(&screen)?;
    if new == key {
        return Err("key-server rotate left the key in use".into());
    }
    restart(vm)?;
    opened_by(vm, &address)?;
    as_root(
        vm,
        "i=0; while [ $i -lt 90 ] && ! journal encryption | grep -q \"bound to the new keys\"; do \
         sleep 1; i=$((i + 1)); done; journal encryption | grep -c \"bound to the new keys\"; \
         echo moved $?",
        &["moved 0"],
        120,
    )?;
    on_server(vm, &format!("key-server forget {key}"), &["Removed "])?;
    restart(vm)?;
    opened_by(vm, &address)?;

    as_root(
        vm,
        &format!("encrypt key-server remove {url}; echo removed $?"),
        &["is not opened by", "removed 0"],
        60,
    )?;
    restart(vm)?;
    open_at_start(vm)?;
    sign_in(vm)?;
    power_off(vm)
}
