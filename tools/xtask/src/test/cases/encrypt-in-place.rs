// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A plain install encrypted where it lies (ADRs 0978 and 0982). The stick
//! installs Dukovo as *install-uefi* does, with a serial console. From the
//! disk, alice keeps files and their sums, one with a text to look for, and
//! *encrypt system* sets the disk up. The next start asks for the
//! passphrase on the serial console, and the disk is encrypted while the
//! system runs. Files are written meanwhile, and the machine is reset twice
//! in the middle: each start asks again and the encryption goes on. At the
//! end *encrypt status system* says the disk is encrypted and the sums are
//! right. On the host, *cryptsetup* opens the root with the passphrase,
//! *btrfs check* finds what it holds sound, and the text is nowhere on the
//! disk.

use super::super::*;
use super::encrypted_root::*;
use super::install_uefi::nothing;
use super::rescue::alice_signs_in;

pub const CASE: Case = Case {
    name: "encrypt-in-place",
    about: "A plain install is encrypted where it lies: encrypt system, then the passphrase on the serial console, files written while it encrypts, the machine reset twice midway, and at the end encrypt status says encrypted and the files' sums are right; the host's cryptsetup opens the disk, btrfs check passes and a marker text is nowhere on it (ADRs 0978 and 0982)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // The live menu entry has its own flags before these.
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Live,
    cpu_model: None,
    qemu: &[],
    script: install,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "", before: nothing, script: encrypted }),
};

const DISKS: &[Disk] = &[Disk { check: converted, ..target("") }];

/// A text kept in a file before the disk is encrypted, which the host must
/// not find on it afterwards. The guest puts it together from two words, so
/// that no command holds it.
const MARKER: &str = "dukovo-plaintext-marker";

/// How long the encryption may take, in seconds: it rewrites the whole
/// root, and rests while the disk is in use.
const ENCRYPT_SECONDS: u64 = 900;

/// The first boot, from the stick: a plain install.
fn install(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    install_with(vm, "serial.json", "vda", &[])
}

/// Writes `MiB` of random bytes to the file `name` in /shared/enc and adds
/// its sum to /shared/sums.
fn write_file(vm: &mut Vm, name: &str, mib: u32) -> Result<(), String> {
    as_root(
        vm,
        &format!(
            "cd /shared/enc && head -c {mib}M /dev/urandom > {name} && sha256sum {name} >> \
             /shared/sums && sync && echo \"wrote: $((6 * 7))\""
        ),
        &["wrote: 42"],
        LONG_SECONDS,
    )
}

/// Waits until the encryption is under way, and then resets the machine, as
/// a power cut in the middle would. The start after it asks again.
fn reset_midway(vm: &mut Vm) -> Result<(), String> {
    as_root(
        vm,
        "until S=$(encrypt status system); echo \"$S\" | grep -q -e \"Done: *[1-9]\" -e \
         \"): encrypted\"; do sleep 1; done; echo \"$S\"",
        &["): being encrypted while it is used"],
        LONG_SECONDS,
    )?;
    vm.monitor("system_reset")?;
    open_at_start(vm)?;
    alice_signs_in(vm)
}

/// The second boot, from the installed disk, and the starts after it.
fn encrypted(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("spark: /system is Dukovo's root on ")?;
    vm.expect("sysupdate: this start of slot A (Dukovo ")?;
    alice_signs_in(vm)?;
    let (first, second) = MARKER.split_once('-').ok_or("the marker has no hyphen")?;
    as_root(
        vm,
        &format!(
            "printf \"stable = 10\\n\" > /system/settings/sysupdate/health.toml && mkdir \
             /shared/enc && printf \"%s-%s\\n\" {first} {second} > /shared/enc/marker && cd \
             /shared/enc && sha256sum marker > /shared/sums && echo \"kept: $((6 * 7))\""
        ),
        &["kept: 42"],
        60,
    )?;
    write_file(vm, "before", 256)?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; echo '{PASSPHRASE}' > /users/alice/pass"),
    )?;
    as_root(
        vm,
        "encrypt system --yes --no-tpm --passphrase-file /users/alice/pass && rm \
         /users/alice/pass && sync",
        &["Restart to begin."],
        LONG_SECONDS,
    )?;

    // The start from the volume, which asks.
    restart(vm)?;
    open_at_start(vm)?;
    alice_signs_in(vm)?;
    write_file(vm, "during-1", 32)?;
    reset_midway(vm)?;
    write_file(vm, "during-2", 32)?;
    reset_midway(vm)?;
    write_file(vm, "during-3", 32)?;

    as_root(
        vm,
        "until encrypt status system | grep -q \"): encrypted\"; do sleep 5; done; echo \
         \"all: $((6 * 7))\"",
        &["all: 42"],
        ENCRYPT_SECONDS,
    )?;
    as_root(
        vm,
        "cd /shared/enc && sha256sum -c /shared/sums; echo \"sums: $?\"",
        &["sums: 0"],
        LONG_SECONDS,
    )?;
    answer_prompt(vm, "$", "clear; echo \"pw\"\": $(ls /users/alice/pass 2>/dev/null | wc -l)\"")?;
    vm.expect_screen(&["pw: 0"])?;
    as_root(vm, "sync", &[], 60)?;
    power_off(vm)
}

/// The host's look at the disk: plain after the install, and after the
/// encryption a volume that cryptsetup opens, with a sound Btrfs and no
/// plain text of before.
fn converted(disk: &DiskImage, log: &str) -> Result<(), String> {
    if !log.contains("unlock-root: ") {
        return Ok(());
    }
    if !is_luks(disk)? {
        return Err("the root is not encrypted".into());
    }
    cryptsetup(disk, &["open", "--type", "luks2", "--test-passphrase"])?;
    // Rescue and the boot files are plain, and hold no file of a person.
    let mut grep = std::process::Command::new("grep");
    grep.args(["-aqF", MARKER]).arg(&disk.path);
    let found = grep.status().map_err(|err| format!("grep does not start: {err}"))?;
    if found.code() != Some(1) {
        return Err(format!("the disk holds {MARKER:?} in plain, or cannot be searched: {found}"));
    }
    let plain = disk.path.with_extension("plain");
    decrypt(disk, &plain)?;
    let bytes = std::fs::metadata(&plain).map_err(|err| err.to_string())?.len();
    let image = DiskImage {
        path: plain.clone(),
        offset: 0,
        bytes,
        sector: disk.sector,
        check: disk.check,
        btrfs: disk.btrfs.clone(),
    };
    let checked = btrfs_checked(&image, log);
    let _ = std::fs::remove_file(&plain);
    checked
}
