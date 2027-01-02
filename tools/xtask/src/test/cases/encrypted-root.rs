// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An installed system whose disk is encrypted and opened by the TPM
//! (ADRs 0978 to 0982). The install stick installs Dukovo onto a blank disk
//! under UEFI, on a computer with a TPM 2.0, as an answers file says: a
//! LUKS2 root, a passphrase and the TPM. From the disk alone the first start
//! asks nothing, and *encrypt status system* says the disk is encrypted and
//! the TPM opens it. An update staged into the other slot starts without
//! asking too, as the stage told the TPM of it. A word more on the kernel's
//! command line makes the start ask, on the serial console: a wrong
//! passphrase is refused and the right one opens the disk. On the host,
//! after each boot, *cryptsetup* opens the root partition with the
//! passphrase.
//!
//! What the other encrypted tests share is here: the passphrase, the
//! installer's and the start's questions, and the host's look at a disk.

use std::fs::File;
use std::io::Write as _;
use std::os::unix::fs::FileExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

use disk::{Scheme, types};

use super::super::*;
use super::install_uefi::{PASSWORD, live_shell, wait_for_screen};
use super::update_stage::HEALTH_CHECK_ENDED;

pub const CASE: Case = Case {
    name: "encrypted-root",
    about: "The stick installs Dukovo with an encrypted disk that the TPM opens, from an answers file: the first start asks nothing and encrypt status system says so; an update to the other slot starts without asking; with a word more on the kernel's line the serial console asks, refuses a wrong passphrase and takes the right one; the host's cryptsetup opens the disk (ADRs 0978 to 0982)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // The live menu entry has its own flags before these.
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Live,
    cpu_model: None,
    qemu: &[
        KEEPS_DISK,
        "-chardev",
        TPM_LINE,
        "-tpmdev",
        "emulator,id=tpm0,chardev=tpm",
        "-device",
        "tpm-tis,tpmdev=tpm0",
    ],
    script: install,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "", before: super::install_uefi::nothing, script: updated }),
};

/// The blank disk Dukovo is installed onto, and the test updates'.
const DISKS: &[Disk] = &[target(""), update_releases_disk(64 * 1024, "UPDATES")];

/// A blank disk of 4 GiB to install an encrypted Dukovo onto, with
/// `device` for QEMU.
pub const fn target(device: &'static str) -> Disk {
    Disk {
        kib: 4 * 1024 * 1024,
        fat: INSTALL_TARGET,
        cluster: 0,
        label: "",
        table: Table::None,
        bus: Bus::Virtio,
        sector: 512,
        device,
        errors: None,
        read_only: false,
        check: disk_opens,
    }
}

/// The passphrase of the encrypted disks, as the answers files in
/// userspace/programs/installer/tests/install give it.
pub const PASSPHRASE: &str = "correct horse battery staple";

/// What the start asks on a serial console.
pub const PROMPT: &str = "Passphrase or recovery key: ";

/// How long an install or a step that reads the whole system may take, in
/// seconds.
pub const LONG_SECONDS: u64 = 300;

/// Where the data of a LUKS2 volume starts, and what it is encrypted in.
const DATA: u64 = 16 << 20;
const UNIT: usize = 4096;

/// Installs from the live system's shell as the answers file `answers`
/// says, checks that the log says each of `logged`, and powers off.
pub fn install_with(vm: &mut Vm, answers: &str, on: &str, logged: &[&str]) -> Result<(), String> {
    live_shell(vm)?;
    vm.type_text(&format!(
        "dukovo-install --answers /system/tests/install/{answers} > /tmp/out 2>&1; echo \
         \"install: $((100 + $?))\"\n"
    ))?;
    wait_for_screen(vm, "install: 1", LONG_SECONDS)?;
    if !vm.screen()?.iter().any(|line| line.trim() == "install: 100") {
        vm.type_text("clear; tail -n 8 /tmp/install.log\n")?;
        let _ = vm.expect_screen(&["problem: "]);
        return Err(format!("dukovo-install failed: {}", vm.screen()?.join(" | ")));
    }
    vm.type_text("clear; cat /tmp/out\n")?;
    vm.expect_screen(&[&format!("is installed on {on}. Remove the install stick")])?;
    for line in logged {
        vm.type_text(&format!(
            "clear; echo \"log\"\"ged: $(grep -c '{line}' /tmp/install.log)\"\n"
        ))?;
        vm.expect_screen(&["logged: 1"]).map_err(|err| format!("the log, {line}: {err}"))?;
    }
    vm.type_text("poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Types `text` at the start's question on the serial console.
pub fn answer_start(vm: &mut Vm, text: &str) -> Result<(), String> {
    vm.expect(PROMPT)?;
    vm.send(&format!("{text}\r"))
}

/// Answers the start's question, which must come, and waits for the system.
/// That the disk is open is known by what the port is told: the log's line
/// that says so may come while the log is still kept off the port, in the
/// moment after the question's end.
pub fn open_at_start(vm: &mut Vm) -> Result<(), String> {
    answer_start(vm, PASSPHRASE)?;
    vm.expect("Unlocked on the serial console ttyS0.")?;
    vm.expect("spark: /system is Dukovo's root on ")?;
    // The installs of these tests all make a swap partition.
    vm.expect(", encrypted with a key of this start's own")
}

/// Signs alice in on tty1, whatever release the system is.
pub fn sign_in(vm: &mut Vm) -> Result<(), String> {
    answer_prompt_within(vm, "Name:", "alice", 120)?;
    answer_prompt(vm, "Password:", PASSWORD)?;
    vm.expect_screen(&["$"])
}

/// Runs `script` as root from alice's shell, and waits up to `seconds` for
/// the screen to show each of `shown`. The script may hold double quotes
/// and no single ones.
pub fn as_root(vm: &mut Vm, script: &str, shown: &[&str], seconds: u64) -> Result<(), String> {
    answer_prompt_within(
        vm,
        "$",
        &format!("clear; echo '{PASSWORD}' | elevate -S sh -c '{script}'"),
        seconds,
    )?;
    for needle in shown {
        wait_for_screen(vm, needle, seconds).map_err(|err| format!("`{script}`: {err}"))?;
    }
    Ok(())
}

/// Waits up to `seconds` until the kernel's log holds `text`, as alice's
/// shell sees it: the sign-in on the serial console keeps the log off the
/// port, so [`Vm::expect`] finds nothing that comes after it.
pub fn logged(vm: &mut Vm, text: &str, seconds: u64) -> Result<(), String> {
    as_root(
        vm,
        &format!(
            "until dmesg | grep -qF \"{text}\"; do sleep 1; done; echo \"logged: $((6 * 7))\""
        ),
        &["logged: 42"],
        seconds,
    )
}

/// Powers the machine off from alice's shell.
pub fn power_off(vm: &mut Vm) -> Result<(), String> {
    as_root(vm, "poweroff", &[], 60)?;
    // The first line that goes out beside the sign-in on the port.
    vm.expect("spark: shutting down to power off: stopping")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Restarts the machine from alice's shell.
pub fn restart(vm: &mut Vm) -> Result<(), String> {
    as_root(vm, "reboot", &[], 60)?;
    vm.expect("spark: shutting down to restart: stopping")
}

/// The first boot, from the stick.
fn install(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    install_with(
        vm,
        "encrypted.json",
        "vda",
        &["vda4 is encrypted", "the TPM opens the disk at each start"],
    )
}

/// Whether the start since place `at` of the log asked for nothing.
fn asked_nothing(vm: &Vm, at: usize) -> Result<(), String> {
    match vm.log().get(at..) {
        Some(since) if since.contains(PROMPT) => Err("the start asked for the passphrase".into()),
        _ => Ok(()),
    }
}

/// The second boot, from the installed disk, now a SATA disk.
fn updated(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let version = test_update_version("good");
    vm.expect("unlock-root: opened by the TPM")?;
    vm.expect("spark: /system is Dukovo's root on ")?;
    asked_nothing(vm, 0)?;
    sign_in(vm)?;
    as_root(
        vm,
        "encrypt status system",
        &["): encrypted", "TPM:          opens it at each start"],
        60,
    )?;
    as_root(
        vm,
        "printf \"stable = 10\\n\" > /system/settings/sysupdate/health.toml && sysupdate stage \
         /volumes/*/good",
        &[&format!("sysupdate: staged Dukovo {version} in slot B")],
        LONG_SECONDS,
    )?;

    // The other slot, which the stage told the TPM of.
    let at = vm.log().len();
    restart(vm)?;
    vm.expect("unlock-root: opened by the TPM")?;
    vm.expect("spark: started slot b, @system.b")?;
    asked_nothing(vm, at)?;
    sign_in(vm)?;
    logged(vm, &format!("sysupdate: slot B (Dukovo {version}) proved itself"), LONG_SECONDS)?;

    // A word more on the kernel's line, in the file that anyone with the
    // disk can write: the TPM gives no key.
    as_root(
        vm,
        &format!(
            "{HEALTH_CHECK_ENDED}; mkdir -p /tmp/esp && mount -t fat sda2 /tmp/esp && \
             U=$(grep \"^start_root=\" /tmp/esp/boot/grub/start.env) && umount /tmp/esp && \
             boot-setup settings --root \"${{U#start_root=}}\" --cmdline \"console=ttyS0 \
             nokaslr\" --timeout 0 sda2 && echo \"flags: $((6 * 7))\""
        ),
        &["flags: 42"],
        LONG_SECONDS,
    )?;
    restart(vm)?;
    vm.expect("does not unlock by itself")?;
    answer_start(vm, "not the passphrase")?;
    vm.expect("That passphrase is not right.")?;
    answer_start(vm, PASSPHRASE)?;
    vm.expect("Unlocked on the serial console ttyS0.")?;
    vm.expect("spark: started slot b, @system.b")?;
    sign_in(vm)?;
    power_off(vm)
}

/// The root partition of the disk image `disk`: its first byte and length.
pub fn root_partition(disk: &DiskImage) -> Result<(u64, u64), String> {
    let shown = disk.path.display();
    let file = File::open(&disk.path).map_err(|e| format!("opening {shown}: {e}"))?;
    let device = disk::Device::whole(file, disk.bytes, 512);
    let found = disk::read(&device).map_err(|e| format!("{shown}: {e}"))?;
    let table = found.table.ok_or_else(|| format!("{shown} has no partition table"))?;
    let kind = types::parse("dukovo-root", Scheme::Gpt).ok_or("no type of a Dukovo root")?;
    let root = table.partitions.iter().find(|part| part.kind == kind);
    let root = root.ok_or_else(|| format!("{shown} has no Dukovo root"))?;
    Ok((root.first * 512, root.sectors() * 512))
}

/// Whether the root partition of `disk` starts with a LUKS header.
pub fn is_luks(disk: &DiskImage) -> Result<bool, String> {
    let (offset, _) = root_partition(disk)?;
    let mut magic = [0; 6];
    File::open(&disk.path)
        .and_then(|file| file.read_exact_at(&mut magic, offset))
        .map_err(|e| format!("reading {}: {e}", disk.path.display()))?;
    Ok(&magic == b"LUKS\xba\xbe")
}

/// Runs cryptsetup with `args` and then the header of `disk`'s root, a copy
/// of its first 32 MiB, giving it the passphrase.
pub fn cryptsetup(disk: &DiskImage, args: &[&str]) -> Result<(), String> {
    let (offset, _) = root_partition(disk)?;
    let header = disk.path.with_extension("header");
    let mut bytes = vec![0; 2 * DATA as usize];
    File::open(&disk.path)
        .and_then(|file| file.read_exact_at(&mut bytes, offset))
        .and_then(|()| std::fs::write(&header, &bytes))
        .map_err(|e| format!("copying the header of {}: {e}", disk.path.display()))?;
    let mut child = Command::new("cryptsetup")
        .args(args)
        .args(["--batch-mode", "--disable-locks", "--key-file=-"])
        .arg(&header)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|err| format!("cryptsetup does not start: {err}"))?;
    // Dropped once written, which ends the passphrase.
    let written = child.stdin.take().map(|mut input| input.write_all(PASSPHRASE.as_bytes()));
    let status = child.wait().map_err(|err| format!("cryptsetup: {err}"))?;
    let _ = std::fs::remove_file(&header);
    match written {
        Some(Ok(())) if status.success() => Ok(()),
        _ => Err(format!("cryptsetup does not open {}: {status}", disk.path.display())),
    }
}

/// That Linux's cryptsetup opens the root of `disk` with the passphrase.
fn disk_opens(disk: &DiskImage, _log: &str) -> Result<(), String> {
    if !is_luks(disk)? {
        return Err(format!("the root of {} is not encrypted", disk.path.display()));
    }
    cryptsetup(disk, &["open", "--type", "luks2", "--test-passphrase"])
}

/// Decrypts the root of `disk` into the file `to`, with the volume key that
/// cryptsetup gives and the kernel's AES-XTS.
pub fn decrypt(disk: &DiskImage, to: &Path) -> Result<(), String> {
    let (offset, bytes) = root_partition(disk)?;
    let key_file = disk.path.with_extension("key");
    let _ = std::fs::remove_file(&key_file);
    let shown = key_file.display().to_string();
    cryptsetup(disk, &["luksDump", "--dump-volume-key", "--volume-key-file", &shown])?;
    let key = std::fs::read(&key_file).map_err(|e| format!("reading {shown}: {e}"))?;
    let _ = std::fs::remove_file(&key_file);
    let (data, tweak) = key.split_at(key.len() / 2);
    let halves = (radix_crypt::soft::Aes::new(data), radix_crypt::soft::Aes::new(tweak));
    let (Some(data), Some(tweak)) = halves else {
        return Err(format!("a volume key of {} bytes", key.len()));
    };
    let copy = || -> std::io::Result<()> {
        let from = File::open(&disk.path)?;
        let to = File::create(to)?;
        let length = bytes - DATA;
        to.set_len(length)?;
        let mut chunk = vec![0; 1 << 20];
        for at in (0..length).step_by(1 << 20) {
            let piece = &mut chunk[..(length - at).min(1 << 20) as usize];
            from.read_exact_at(piece, offset + DATA + at)?;
            // What the disk never got is a hole in its image, not zeros
            // encrypted.
            for (n, unit) in piece.chunks_mut(UNIT).enumerate() {
                if unit.iter().all(|&byte| byte == 0) {
                    continue;
                }
                let sector = (at + (n * UNIT) as u64) / 512;
                radix_crypt::soft::xts(&data, &tweak, sector, unit, false);
            }
            to.write_all_at(piece, at)?;
        }
        Ok(())
    };
    copy().map_err(|err| format!("decrypting the root of {}: {err}", disk.path.display()))
}
