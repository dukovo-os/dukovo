// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whose a USB drive is (ADR 1223): the person's at the screen when it is
//! plugged in, who writes it without an administrator, and no other
//! account's. The first boot sets the machine up as session-sign-in's
//! does, with idle locking and the screens' timeouts off; the second boot
//! is the test. Bob, the person at the screen, is no administrator, and
//! alice is one.
//!
//! Two FAT sticks are in from the start, sdb and sdc, and Spark mounts
//! them as root's, which all may read, as alice sees at console 1, where a
//! program of hers then holds sdc open. Bob signs in at the screen: volumed
//! mounts sdb again, as his, and leaves sdc, which is in use, as it was. A FAT, an exFAT and an NTFS stick plugged in after
//! that are mounted as his at once.
//!
//! At console 2 bob writes a file to each of his four and reads it back;
//! each is his alone (his number and mode 0700), and findmnt gives the
//! owner among the options. At console 1 alice, without elevate, is
//! refused what he wrote and a name that is not there alike, and may make
//! no file there; sdc she still reads. She ejects the three sticks with
//! elevate, as before; they are pulled out, and the host reads bob's file
//! from each, with the checks of dosfstools and exfatprogs passed.
//!
//! Not checked here: a drive that stays its owner's when another person
//! takes the screen, and one inside the machine, which stays as it is, both
//! left to volumed's unit tests; and Windows, which reads the file from the
//! three as the host does.

use super::super::*;
use super::session_sign_in::{ALICE_PASSWORD, BOB_PASSWORD, opened, set_up};

/// Dukovo's root, as session-sign-in's, and the two sticks that are in from
/// the start: sdb and sdc.
const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    fat_disk(32 * 1024, 16, "ATSTART", Table::None, Bus::Usb("2")),
    fat_disk(32 * 1024, 16, "KEPTOPEN", Table::None, Bus::Usb("3")),
];

/// The graphics card and the tablet, as desktop-windows has them, and a hub
/// for the sticks plugged in, as the controller has four ports.
const DEVICES: &[&str] = &[
    "-vga",
    "none",
    "-device",
    "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
    "-device",
    "virtio-tablet-pci,display=gpu0",
    "-device",
    "usb-hub,bus=xhci.0,port=4",
];

pub const CASE: Case = Case {
    name: "atlas-drives",
    about: "whose a USB drive is (ADR 1223): a FAT stick in from the start is root's until bob, a Standard account, signs in at the graphical sign-in, and is mounted again as his, but one that a program has open is left as it was; a FAT, an exFAT and an NTFS stick plugged in then are his at once; he writes all four without an administrator, alice is refused what is on them and may write nothing there, eject unmounts them as before, and the host reads what he wrote",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: DEVICES,
    script: set_up_first,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: drives }),
};

/// A stick plugged in while bob is at the screen.
struct Stick {
    /// Its label, where volumed mounts it.
    label: &'static str,
    /// Its filesystem, as volumed says it.
    said: &'static str,
    /// Its filesystem, as The Sleuth Kit calls it.
    kind: &'static str,
    /// The name the kernel gives it.
    name: &'static str,
    /// Its port of the hub.
    port: &'static str,
}

/// The sticks, in the order they are plugged in.
const STICKS: &[Stick] = &[
    Stick { label: "PLUGFAT", said: "FAT", kind: "fat16", name: "sdd", port: "4.1" },
    Stick { label: "PLUGEXFAT", said: "exFAT", kind: "exfat", name: "sde", port: "4.2" },
    Stick { label: "PLUGNTFS", said: "NTFS", kind: "ntfs", name: "sdf", port: "4.3" },
];

/// The size of a stick, in bytes.
const SIZE: u64 = 32 << 20;

/// What bob writes to each, as its shell line makes it.
const TEXT: &str = "by bob\n";

impl Stick {
    /// The file with its bytes.
    fn image(&self, vm: &Vm) -> PathBuf {
        vm.dir().join(format!("atlas-drives-{}.img", self.label))
    }

    /// Makes its filesystem on the whole of the file at `path`, as the
    /// tools of Linux do.
    fn make(&self, path: &Path) -> Result<(), String> {
        std::fs::File::create(path)
            .and_then(|file| file.set_len(SIZE))
            .map_err(|err| format!("making {}: {err}", path.display()))?;
        let mut make = match self.kind {
            "fat16" => {
                let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
                mkfs.args(["-F", "16", "-n", self.label]);
                mkfs
            }
            "exfat" => {
                let mut mkfs = std::process::Command::new(fat_tool("mkfs.exfat"));
                mkfs.args(["-q", "-L", self.label]);
                mkfs
            }
            _ => {
                let mut mkntfs = std::process::Command::new(fat_tool("mkntfs"));
                mkntfs.args(["-q", "-F", "-Q", "-L", self.label]);
                mkntfs
            }
        };
        host_tool(make.arg(path)).map(drop)
    }

    /// Plugs it in, and waits until volumed says that it is mounted as
    /// bob's.
    fn plug(&self, vm: &mut Vm) -> Result<(), String> {
        let (path, Stick { label, said, name, port, .. }) = (self.image(vm), self);
        self.make(&path)?;
        vm.add_disk_file(label, &path)?;
        vm.monitor(&format!(
            "device_add usb-storage,drive={label},bus=xhci.0,port={port},id=stick-{label}"
        ))?;
        vm.expect(&format!(
            "volumed: mounted the {said} filesystem of {name} at /volumes/{label}, for bob"
        ))
    }

    /// Pulls it out, unmounted, and has the host check it and read what bob
    /// wrote.
    fn pull(&self, vm: &mut Vm) -> Result<(), String> {
        let (path, Stick { label, name, .. }) = (self.image(vm), self);
        vm.monitor(&format!("device_del stick-{label}"))?;
        vm.expect(&format!("Disk: {name} is gone with its USB device"))?;
        let checker = match self.kind {
            "fat16" => Some("fsck.fat"),
            "exfat" => Some("fsck.exfat"),
            _ => None,
        };
        if let Some(checker) = checker {
            let mut check = std::process::Command::new(fat_tool(checker));
            host_tool(check.arg("-n").arg(&path))
                .map_err(|err| format!("{label} fails {checker}: {err}"))?;
        }
        let mut fcat = std::process::Command::new("fcat");
        let read = host_tool(fcat.args(["-f", self.kind, "note"]).arg(&path))?;
        if read != TEXT.as_bytes() {
            return Err(format!(
                "{label}'s note holds {:?}, not what bob wrote",
                String::from_utf8_lossy(&read)
            ));
        }
        Ok(())
    }
}

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    set_up(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])
}

fn drives(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    for name in ["sdb", "sdc"] {
        vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of {name} at "))?;
    }
    vm.expect_anywhere("volumed: watching for volumes; ")?;
    vm.expect("sessiond: the screens show the people")?;
    alice_in_sdc(vm)?;
    bob_at_the_screen(vm)?;
    for stick in STICKS {
        stick.plug(vm)?;
    }
    bob_writes(vm)?;
    alice_is_refused(vm)?;
    ejected(vm)?;
    for stick in STICKS {
        stick.pull(vm)?;
    }
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Alice signs in at console 1, sees that the two sticks are root's, which
/// all may read, and has a program hold sdc open: that a shell is in a
/// folder keeps nothing in use, as its path is the shell's alone.
fn alice_in_sdc(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["ctrl-alt-f1"])?;
    answer_prompt(vm, "Name:", "alice")?;
    answer_prompt(vm, "Password:", ALICE_PASSWORD)?;
    let look = "clear; cd /volumes/sdc; \
                echo \"at start $(stat -c '%u %a' /volumes/sdb) and $(stat -c '%u %a' .)\"; \
                sleep 100000 < . & sleep 1; kill -0 $! && echo it is held";
    answer_prompt(vm, "$", look)?;
    vm.expect_screen(&["at start 0 755 and 0 755", "it is held"])
}

/// Bob signs in at the screen: sdb becomes his, and sdc, which alice's
/// program has open, does not.
fn bob_at_the_screen(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["alt-f7"])?;
    // What was typed stays on console 1's screen until the graphical
    // console is in front.
    vm.expect_screen_without("at start")?;
    // No one has signed in at the screen yet, so the tiles go by name.
    vm.press(&["right", "ret"])?;
    vm.expect("sessiond: the screens show the panel of bob")?;
    vm.type_text(&format!("{BOB_PASSWORD}\n"))?;
    let bob = opened(vm, "bob")?;
    // volumed hears of him as his session opens, before or after it is in
    // front.
    vm.expect_ahead("volumed: mounted /volumes/sdb again, for bob")?;
    vm.expect_ahead("volumed: cannot mount /volumes/sdc again for bob: ")?;
    vm.expect(&format!("sessiond: session {bob} is in front"))
}

/// Bob, at console 2, writes a file to each of his sticks and reads it back,
/// with no elevate.
fn bob_writes(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["ctrl-alt-f2"])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", BOB_PASSWORD)?;
    let write = "clear; for v in sdb PLUGFAT PLUGEXFAT PLUGNTFS; do \
                 echo \"by $(whoami)\" > /volumes/$v/note; \
                 echo \"$v $(cat /volumes/$v/note) $(stat -c '%u %a' /volumes/$v)\"; done; \
                 findmnt -n -o OPTIONS /volumes/PLUGNTFS";
    run_within(vm, write, 60)?;
    vm.expect_screen(&[
        "sdb by bob 1001 700",
        "PLUGFAT by bob 1001 700",
        "PLUGEXFAT by bob 1001 700",
        "PLUGNTFS by bob 1001 700",
        "rw,owner=1001",
    ])
}

/// Alice, at console 1 and without elevate, is refused what bob wrote and a
/// name that is not there with the same words, and a file of her own; the
/// stick her program has open is as it was.
fn alice_is_refused(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["alt-f1"])?;
    let look = "clear; for v in sdb PLUGFAT PLUGEXFAT PLUGNTFS; do \
                n=$(cat /volumes/$v/note /volumes/$v/none 2>&1 | grep -c 'Permission denied'); \
                cp /system/settings/passwd /volumes/$v/hers 2> /dev/null; \
                echo \"$v refused $n $?\"; done; \
                echo \"kept $(stat -c '%u %a' .)\"";
    run_within(vm, look, 60)?;
    vm.expect_screen(&[
        "sdb refused 2 1",
        "PLUGFAT refused 2 1",
        "PLUGEXFAT refused 2 1",
        "PLUGNTFS refused 2 1",
        "kept 0 755",
    ])
}

/// Alice ejects the three sticks, an administrator's to do as before.
fn ejected(vm: &mut Vm) -> Result<(), String> {
    unlock(vm)?;
    let eject = "clear; for v in PLUGFAT PLUGEXFAT PLUGNTFS; do \
                 elevate eject $v; echo \"ejected $v $?\"; done; \
                 echo \"left $(ls /volumes | grep -c PLUG)\"";
    run_within(vm, eject, 120)?;
    vm.expect_screen(&["ejected PLUGFAT 0", "ejected PLUGEXFAT 0", "ejected PLUGNTFS 0", "left 0"])
}
