// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The encrypted mirror of *encrypted-mirror* with the second disk taken
//! out instead of the first: the passphrase is typed at the first's
//! question on the screen, and it starts from its copy.

use super::super::*;
use super::encrypted_mirror::{DISKS, install, runs_on_one_disk};
use super::encrypted_root::{PASSPHRASE, PROMPT};

pub const CASE: Case = Case {
    name: "encrypted-mirror-second",
    about: "The encrypted mirror of encrypted-mirror with its second disk taken out: the first asks for the passphrase on the screen, where it is typed, and starts from its copy (ADRs 0315, 0978 and 0980)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // The live menu entry has its own flags before these.
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Live,
    cpu_model: None,
    qemu: &[],
    script: install,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "", before: second_disk_dies, script: at_the_screen }),
};

/// Between the boots: the second disk dies, and a blank one is in its place.
fn second_disk_dies(_case: &Case, disks: &[DiskImage]) -> Result<(), String> {
    let [_, second] = disks else { return Err("the case has two disks".into()) };
    std::fs::File::create(&second.path)
        .and_then(|blank| blank.set_len(second.bytes))
        .map_err(|err| format!("blanking {}: {err}", second.path.display()))
}

/// The second boot, from the first disk alone, opened at the screen.
fn at_the_screen(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    // Every place asks at once. The serial console's keeps the log off the
    // port, and the screen draws its own a little later.
    vm.expect(PROMPT)?;
    std::thread::sleep(Duration::from_secs(3));
    vm.keep_picture("asks")?;
    let asks = vm.screenshot()?;
    vm.type_text(PASSPHRASE)?;
    // A dot for each character, drawn as the keys arrive.
    let until = Instant::now() + Duration::from_secs(20);
    while vm.screenshot()? == asks {
        if Instant::now() > until {
            return Err("nothing that was typed shows at the question on the screen".into());
        }
    }
    vm.keep_picture("typed")?;
    vm.type_text("\n")?;
    vm.expect("unlock-root: opened at the screen")?;
    runs_on_one_disk(vm)
}
