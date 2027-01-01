// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two encrypted disks (ADRs 0975 to 0977). The first is a USB stick that
//! QEMU's tools made a LUKS1 volume, with code of their own, of a FAT holding
//! a file. Spark must find it locked and say how to unlock it; *unlock* must
//! refuse a wrong passphrase and take the right one, showing neither; and
//! the file must read back from where volumed mounts the volume. The second
//! disk *encrypt* makes a LUKS2 volume: a Btrfs on it must hold a program's
//! bytes over a lock and an unlock, with a passphrase added and the first one
//! removed between them.
//!
//! On the host, QEMU's tools must decrypt the stick and mtools find in it both
//! the file it had and the one Dukovo wrote; cryptsetup must open the second
//! disk with the passphrase it has now and not with the one it had; and no
//! plain byte of what was written may be on either.

use std::process::{Command, Stdio};

use super::super::*;
use super::update_stage::{power_off, run, type_command};

/// The test.
pub const CASE: Case = Case {
    name: "luks",
    about: "a USB stick that QEMU's tools encrypted as LUKS1: Spark finds it locked, unlock refuses a wrong passphrase and takes the right one, showing neither, and volumed mounts it; and a disk that encrypt makes LUKS2, whose Btrfs keeps a program's bytes over a lock, a passphrase added and the first removed; the host's QEMU and cryptsetup open both (ADRs 0975 to 0977)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: luks,
    disks: LUKS_DISKS,
    second: None,
};

const LUKS_DISKS: &[Disk] = &[
    Disk {
        kib: 32 * 1024,
        fat: LUKS,
        cluster: 2048,
        label: "LOCKED",
        table: Table::None,
        bus: Bus::Usb("2"),
        sector: 512,
        device: "",
        errors: None,
        read_only: false,
        check: stick_decrypted,
    },
    Disk {
        kib: 256 * 1024,
        fat: 0,
        cluster: 0,
        label: "",
        table: Table::None,
        bus: Bus::Virtio,
        sector: 512,
        device: "",
        errors: None,
        read_only: false,
        check: disk_opens,
    },
];

/// The stick's passphrase.
const PASSPHRASE: &str = "correct horse battery staple";
/// The second disk's first passphrase, which is removed, and the one it has
/// in the end.
const FIRST: &str = "first of two";
const SECOND: &str = "second of two";
/// What the stick's file holds.
const HELLO: &str = "Locked away by LUKS.\n";
/// What the test writes to both disks, at the console.
const WRITTEN: &str = "42 written on Dukovo\n";

/// Runs qemu-img with the stick's passphrase as its secret `key`.
fn qemu_img(args: &[&str]) -> Result<(), String> {
    let secret = format!("secret,id=key,data={PASSPHRASE}");
    let mut qemu_img = Command::new("qemu-img");
    host_tool(qemu_img.args(["convert", "--object", &secret]).args(args)).map(drop)
}

/// What QEMU puts before the data of a LUKS1 volume with a key of 512 bits:
/// the header and room for eight keyslots.
const HEADER_KIB: u64 = 2020;

/// Makes the stick at `path`: a FAT holding `hello.txt`, and a LUKS1 volume
/// of it, which with its header has the disk's size.
pub fn make(disk: &Disk, path: &Path) -> Result<(), String> {
    let plain = path.with_extension("plain");
    let _ = std::fs::remove_file(&plain);
    let mut mkfs = Command::new(fat_tool("mkfs.fat"));
    let room = disk.kib - HEADER_KIB;
    mkfs.args(["-F", "16", "-n", disk.label, "-C"]).arg(&plain).arg(room.to_string());
    host_tool(&mut mkfs)?;
    let source = path.with_extension("hello");
    std::fs::write(&source, HELLO).map_err(|err| format!("writing {}: {err}", source.display()))?;
    let mut mcopy = Command::new("mcopy");
    host_tool(mcopy.arg("-i").arg(&plain).arg(&source).arg("::/hello.txt"))?;
    let _ = std::fs::remove_file(path);
    let options = "key-secret=key,cipher-alg=aes-256,iter-time=100";
    let (from, to) = (plain.display().to_string(), path.display().to_string());
    qemu_img(&["-f", "raw", "-O", "luks", "-o", options, &from, &to])?;
    for made in [&plain, &source] {
        let _ = std::fs::remove_file(made);
    }
    // The kernel is expected to say the size that the case gives.
    match std::fs::metadata(path) {
        Ok(made) if made.len() == disk.kib * 1024 => Ok(()),
        Ok(made) => Err(format!("{to} has {} bytes: HEADER_KIB is not right", made.len())),
        Err(err) => Err(format!("{to}: {err}")),
    }
}

/// The stick, at the console as a person unlocks it.
fn unlock_stick(vm: &mut Vm, name: &str, label: &str) -> Result<(), String> {
    vm.type_text(&format!("unlock {name}\n"))?;
    vm.expect_screen(&[&format!("Passphrase for {name}:")])?;
    vm.type_text("not the passphrase\n")?;
    vm.expect_screen(&["that passphrase does not open it"])?;
    vm.type_text(&format!("{PASSPHRASE}\n"))?;
    vm.expect_screen(&[&format!("unlock: {name} is unlocked as /devices/{name}-unlocked")])?;
    vm.expect(&format!("Disk: {name}-unlocked: the encrypted volume on {name} unlocked, AES-XTS 256 "))?;
    vm.expect(&format!("volumed: mounted the FAT filesystem of {name}-unlocked at /volumes/{label}"))?;
    // Typed without an echo.
    vm.expect_screen_without(PASSPHRASE)?;
    vm.expect_screen_without("not the passphrase")
}

/// The second disk, encrypted, filled, given another passphrase and locked.
fn encrypt_disk(vm: &mut Vm, name: &str) -> Result<(), String> {
    run(
        vm,
        &format!(
            "umask 077; echo '{FIRST}' > /tmp/first; echo '{SECOND}' > /tmp/second; encrypt \
             format {name} --label DATA --yes --passphrase-file /tmp/first && encrypt status {name} \
             && blkid /devices/{name}"
        ),
        &[
            &format!("{name} is encrypted."),
            &format!("/devices/{name}: LUKS2, locked"),
            "Sectors:   4096 bytes, data from 16M",
            "Keyslot 0: argon2id, ",
            "TYPE=\"crypto_LUKS\"",
        ],
    )?;
    run(
        vm,
        &format!("unlock {name} < /tmp/first && mkfs-btrfs -L DATA /devices/{name}-unlocked > /tmp/made; echo \"made: $?\""),
        &[&format!("unlock: {name} is unlocked as /devices/{name}-unlocked"), "made: 0"],
    )?;
    vm.expect(&format!("volumed: mounted the Btrfs filesystem of {name}-unlocked at /volumes/DATA"))?;
    // In use, it is neither locked nor encrypted again.
    run(
        vm,
        &format!(
            "cp /system/commands/systools /volumes/DATA/program && echo \"$((6 * 7)) written on \
             Dukovo\" > /volumes/DATA/written.txt && sync; unlock --lock {name}; encrypt format \
             {name} --yes --passphrase-file /tmp/second; echo \"refused: $?\""
        ),
        &[&format!("{name}-unlocked is mounted"), "refused: 1"],
    )?;
    run(
        vm,
        &format!(
            "encrypt passphrase add {name} --passphrase-file /tmp/first --new-passphrase-file \
             /tmp/second && encrypt passphrase remove {name} --passphrase-file /tmp/first && umount \
             /volumes/DATA && unlock --lock {name}; ls /devices/{name}-unlocked"
        ),
        &[
            &format!("{name} has the passphrase in keyslot 1"),
            &format!("keyslot 0 of {name} is removed"),
            &format!("unlock: {name} is locked"),
            "No such file or directory",
        ],
    )
}

fn luks(vm: &mut Vm, case: &Case) -> Result<(), String> {
    disks_found(vm, case)?;
    let names = disk_names(case.disks);
    let (stick, label, disk) = (names[0].as_str(), case.disks[0].label, names[1].as_str());
    vm.expect(&format!("spark: {stick} is a locked LUKS volume; `unlock {stick}` unlocks it"))?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    unlock_stick(vm, stick, label)?;
    run(
        vm,
        &format!(
            "cat /volumes/{label}/hello.txt && echo \"$((6 * 7)) written on Dukovo\" > \
             /volumes/{label}/written.txt && sync && echo \"$((6 * 7)) synced\""
        ),
        &[HELLO.trim_end(), "42 synced"],
    )?;
    encrypt_disk(vm, disk)?;
    run(
        vm,
        &format!(
            "unlock {disk} < /tmp/first; echo \"first: $?\"; unlock {disk} < /tmp/second; echo \
             \"second: $?\""
        ),
        &["that passphrase does not open it", "first: 1", "second: 0"],
    )?;
    // Where it was before, though umount left its folder.
    vm.expect(&format!("volumed: mounted the Btrfs filesystem of {disk}-unlocked at /volumes/DATA\n"))?;
    run(
        vm,
        "cmp /system/commands/systools /volumes/DATA/program && cat /volumes/DATA/written.txt && \
         echo \"kept: $((6 * 7))\"",
        &[WRITTEN.trim_end(), "kept: 42"],
    )?;
    type_command(vm, "sync")?;
    power_off(vm)
}

/// That `needle` is nowhere in the file at `path`.
fn holds_no(path: &Path, needle: &str) -> Result<(), String> {
    let mut grep = Command::new("grep");
    grep.args(["-aqF", needle.trim_end()]).arg(path);
    let status = grep.status().map_err(|err| format!("grep does not start: {err}"))?;
    match status.code() {
        Some(1) => Ok(()),
        Some(0) => Err(format!("{} holds {needle:?} in plain", path.display())),
        _ => Err(format!("searching {}: {status}", path.display())),
    }
}

/// Checks the stick after the boot: QEMU's tools decrypt it, its FAT is
/// sound, and it holds the file it had and the one Dukovo wrote.
fn stick_decrypted(disk: &DiskImage, _log: &str) -> Result<(), String> {
    holds_no(&disk.path, HELLO)?;
    holds_no(&disk.path, WRITTEN)?;
    let plain = disk.path.with_extension("plain");
    let _ = std::fs::remove_file(&plain);
    let source =
        format!("driver=luks,key-secret=key,file.filename={}", qemu::option_value(&disk.path));
    qemu_img(&["--image-opts", "-O", "raw", &source, &plain.display().to_string()])?;
    host_tool(Command::new(fat_tool("fsck.fat")).arg("-n").arg(&plain))?;
    for (name, want) in [("hello.txt", HELLO), ("written.txt", WRITTEN)] {
        let mut mtype = Command::new("mtype");
        let got = host_tool(mtype.arg("-i").arg(&plain).arg(format!("::/{name}")))?;
        if got != want.as_bytes() {
            return Err(format!("{name} decrypted reads {:?}", String::from_utf8_lossy(&got)));
        }
    }
    let _ = std::fs::remove_file(&plain);
    Ok(())
}

/// Checks the second disk after the boot: cryptsetup opens it with the
/// passphrase it has now, and not with the one that was removed.
fn disk_opens(disk: &DiskImage, _log: &str) -> Result<(), String> {
    holds_no(&disk.path, WRITTEN)?;
    for (passphrase, opens) in [(SECOND, true), (FIRST, false)] {
        let mut cryptsetup = Command::new("cryptsetup")
            .args(["open", "--type", "luks2", "--test-passphrase", "--disable-locks", "--key-file=-"])
            .arg(&disk.path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("cryptsetup does not start: {err}"))?;
        // Dropped once written, which ends the passphrase.
        let written = cryptsetup.stdin.take().map(|mut input| input.write_all(passphrase.as_bytes()));
        let status = cryptsetup.wait().map_err(|err| format!("cryptsetup: {err}"))?;
        if !matches!(written, Some(Ok(()))) || status.success() != opens {
            return Err(format!("cryptsetup with {passphrase:?}: {status}, and it should open: {opens}"));
        }
    }
    Ok(())
}
