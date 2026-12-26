// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A phone on USB (ADR 1232): QEMU's `usb-mtp`, which speaks MTP as an
//! Android phone does and shows a folder of the host as its storage. The
//! first boot sets the machine up as session-sign-in's does, with idle
//! locking and the screens' timeouts off; the second boot is the test.
//!
//! The phone is plugged in while nobody has signed in. Bob, a Standard
//! account, then signs in at the screen, and at console 2 finds it in
//! his `/phones`: he reads a photo of 5 MiB, whose digest is the host's, and a
//! small file, and deletes that one, which the host then has no more. A file
//! that the host puts there while he looks shows up by itself, as the phone
//! tells of it. Alice, at console 1, has an empty `/phones`; the device's
//! file is root's, and even root may not open it while bob's server has it.
//!
//! Alice then signs in at the screen: the phone goes from bob's `/phones` to
//! hers with no more said. It is pulled out, and her folder is empty; it is
//! plugged in again, and is hers at once. When it is pulled out in the
//! middle of a read, the read ends with an error, and the next phone works.
//!
//! Not checked here: a phone that is locked or was not told to transfer
//! files, writing to one, which QEMU's cannot do as a phone's does, and small
//! pictures; these are left to phone-files' unit tests with a phone that has
//! the oddities of real ones, and to real phones and cameras.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::session_sign_in::{ALICE_PASSWORD, BOB_PASSWORD, DISKS, opened, set_up};

/// The test.
pub const CASE: Case = Case {
    name: "atlas-phone",
    about: "a phone on USB (ADR 1232), QEMU's usb-mtp: it is in /phones of the person at the screen and nobody else's; bob reads a photo of 5 MiB and a small file, deletes one, and sees one that comes; the device's file is root's and has one user; when alice takes the screen it goes to her; pulled out it is gone, in the middle of a read too, and plugged in again it is back",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up_first,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: phone }),
};

/// The bytes of the photo: enough for transfers of every size that
/// phone-files asks for.
const PHOTO: usize = 5 << 20;

/// The bytes of the video that is being read when the phone is pulled out.
const VIDEO: u64 = 2 << 30;

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    set_up(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])
}

/// What the phone shows, on the host.
fn storage(vm: &Vm) -> PathBuf {
    vm.dir().join("atlas-phone-storage")
}

/// Puts a photo, a video and a small file on it. Returns the digest of the
/// photo, as sha256sum(1) says it.
fn fill(vm: &Vm) -> Result<String, String> {
    let storage = storage(vm);
    let made = |err: std::io::Error| format!("making the phone's files: {err}");
    if storage.exists() {
        std::fs::remove_dir_all(&storage).map_err(made)?;
    }
    let camera = storage.join("DCIM/Camera");
    std::fs::create_dir_all(&camera).map_err(made)?;
    std::fs::create_dir(storage.join("Download")).map_err(made)?;
    std::fs::write(storage.join("Download/note.txt"), "from the phone\n").map_err(made)?;
    // No two parts of it are the same, so that one in the wrong place shows.
    let photo: Vec<u8> = (0..PHOTO as u32 / 4).flat_map(u32::to_le_bytes).collect();
    let path = camera.join("one.jpg");
    std::fs::write(&path, photo).map_err(made)?;
    let video = std::fs::File::create(camera.join("two.mp4")).map_err(made)?;
    video.set_len(VIDEO).map_err(made)?;
    let said = host_tool(std::process::Command::new("sha256sum").arg(&path))?;
    let said = String::from_utf8_lossy(&said).into_owned();
    said.split_whitespace().next().map(str::to_owned).ok_or_else(|| "no digest".to_owned())
}

/// Plugs the phone in as `id`.
fn plug(vm: &mut Vm, id: &str) -> Result<(), String> {
    let storage = storage(vm);
    vm.monitor(&format!(
        "device_add usb-mtp,id={id},bus=xhci.0,port=2,readonly=off,desc=Storage,rootdir={}",
        storage.display()
    ))?;
    vm.expect("a phone or camera, /devices/image0")
}

fn phone(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("sessiond: the screens show the people")?;
    let digest = fill(vm)?;
    plug(vm, "first")?;
    // No one has signed in at the screen yet, so the tiles go by name.
    vm.press(&["right", "ret"])?;
    vm.expect("sessiond: the screens show the panel of bob")?;
    vm.type_text(&format!("{BOB_PASSWORD}\n"))?;
    let bob = opened(vm, "bob")?;
    vm.expect(&format!("sessiond: session {bob} is in front"))?;
    bob_uses_it(vm, &digest)?;
    alice_does_not(vm)?;
    alice_takes_the_screen(vm, bob)?;
    out_and_in(vm)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Waits in the shell until the phone's storage is there, and goes to it.
const TO_THE_PHONE: &str =
    "clear; until cd /phones/*/Storage 2> /dev/null; do sleep 1; done; pwd; ls; ";

/// Bob, at console 2, reads and deletes files on the phone, and sees one
/// that comes. The phone has its files deleted but not changed, so `rm`
/// would ask first.
fn bob_uses_it(vm: &mut Vm, digest: &str) -> Result<(), String> {
    vm.press(&["ctrl-alt-f2"])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", BOB_PASSWORD)?;
    let read = format!(
        "{TO_THE_PHONE} cat Download/note.txt; \
         echo \"sizes $(ls -l DCIM/Camera | grep -c -e {PHOTO} -e {VIDEO})\"; \
         sha256sum DCIM/Camera/one.jpg; rm -f Download/note.txt; echo \"removed $?\""
    );
    run_within(vm, &read, 60)?;
    vm.expect_screen(&[
        "/Storage",
        "DCIM",
        "Download",
        "from the phone",
        "sizes 2",
        digest,
        "removed 0",
    ])?;
    let storage = storage(vm);
    if storage.join("Download/note.txt").exists() {
        return Err("the file that bob deleted is still on the phone".into());
    }
    std::fs::write(storage.join("Download/new.txt"), "it came\n")
        .map_err(|err| format!("putting a file on the phone: {err}"))?;
    let comes = "clear; until [ -s Download/new.txt ]; do sleep 1; done; \
                 cat Download/new.txt; echo \"now $(ls Download | wc -l)\"; cd";
    run_within(vm, comes, 30)?;
    vm.expect_screen(&["it came", "now 1"])
}

/// Alice, at console 1, has no phone, and nobody reaches it past phone-files.
fn alice_does_not(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["alt-f1"])?;
    answer_prompt(vm, "Name:", "alice")?;
    answer_prompt(vm, "Password:", ALICE_PASSWORD)?;
    unlock(vm)?;
    let look = "clear; echo \"she has $(ls /phones | wc -l)\"; \
                stat -c 'the file %u %a' /devices/image0; \
                cat /devices/image0; elevate cat /devices/image0";
    run_within(vm, look, 60)?;
    vm.expect_screen(&["she has 0", "the file 0 600", "ermission denied", "busy"])
}

/// Alice signs in at the screen, where bob's session was in front: the phone
/// is hers, and bob has none.
fn alice_takes_the_screen(vm: &mut Vm, bob: u64) -> Result<(), String> {
    vm.press(&["alt-f7"])?;
    vm.expect(&format!("sessiond: session {bob} is in front"))?;
    vm.press(&["meta_l-l"])?;
    vm.expect(&format!("sessiond: session {bob} is locked"))?;
    vm.expect(&format!("sessiond: the screens show the lock of session {bob}"))?;
    // Tab goes from the password field to the Unlock button and on to
    // Switch user, which shows the tiles, bob's first, as he signed in last.
    vm.press(&["tab", "tab", "ret"])?;
    vm.expect("sessiond: the screens show the people")?;
    vm.press(&["right", "ret"])?;
    vm.expect("sessiond: the screens show the panel of alice")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    let alice = opened(vm, "alice")?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    vm.press(&["ctrl-alt-f1"])?;
    run_within(vm, &format!("{TO_THE_PHONE} cat Download/new.txt; cd"), 60)?;
    vm.expect_screen(&["/Storage", "it came"])?;
    vm.press(&["alt-f2"])?;
    answer_prompt(vm, "$", "clear; echo \"he has $(ls /phones | wc -l)\"")?;
    vm.expect_screen(&["he has 0"])
}

/// The phone is pulled out and plugged in again, once while it is read.
fn out_and_in(vm: &mut Vm) -> Result<(), String> {
    let gone = "clear; until [ $(ls /phones | wc -l) = 0 ]; do sleep 1; done; echo it is gone";
    vm.monitor("device_del first")?;
    vm.press(&["alt-f1"])?;
    run_within(vm, gone, 30)?;
    vm.expect_screen(&["it is gone"])?;
    plug(vm, "second")?;
    let reads = format!(
        "{TO_THE_PHONE} logger reads the video; cat DCIM/Camera/two.mp4 > /devices/null; \
         logger the read ended with $?; cd"
    );
    answer_prompt(vm, "$", &reads)?;
    vm.expect("reads the video")?;
    vm.monitor("device_del second")?;
    vm.expect("the read ended with 1")?;
    run_within(vm, gone, 30)?;
    vm.expect_screen(&["it is gone"])?;
    plug(vm, "third")?;
    run_within(vm, &format!("{TO_THE_PHONE} cat Download/new.txt; cd"), 60)?;
    vm.expect_screen(&["/Storage", "it came"])
}
