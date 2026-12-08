// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot manager's menu on two serial ports at once, under UEFI (design
//! 1.2 step 1a, 3.6.7 and 7): COM1, and a PCI UART at 00:16.3, where Intel
//! AMT's Serial-over-LAN port is. QEMU's *pci-serial* is put there (with a
//! second at function 0, which firmware finds a multifunction device by)
//! and its character device is a socket the test reads, as *pci-serial*
//! does. An installed system, which the boot manager shows both ports
//! unless *serial.env* says otherwise, is started and cut short; the
//! start-trouble screen's words come on both ports. A key stops the
//! countdown so that the screen stays still, and each port has then drawn
//! the screen as many times as the other: COM1 never twice, as it would
//! if OVMF's own console on COM1 were drawn on too.

use super::super::*;
use super::start_menu::cut_short;
use super::update_stage::{power_off, started};

/// The test.
pub const CASE: Case = Case {
    name: "boot-manager-serial-amt",
    about: "the start-trouble screen on COM1 and on a PCI UART at 00:16.3 where Intel AMT's port is, each port once and COM1 never twice (design 1.2 step 1a)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[
        "-chardev",
        SERIAL_LINE[0],
        "-device",
        "pci-serial,id=amt-first,addr=16.0,multifunction=on",
        "-device",
        "pci-serial,chardev=line0,addr=16.3",
    ],
    script: boot_manager_serial_amt,
    disks: &[],
    second: None,
};

/// How many times `port` and COM1 drew the screen's title.
const TITLE: &str = "did not finish starting";

/// The `boot-manager-serial-amt` test.
fn boot_manager_serial_amt(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // QEMU listens on the port's socket from its start, before the
    // firmware runs; what the port sends before the test connects is lost.
    let line = vm.dir().join(format!("{}.line", case.name));
    let mut port = SocketLine::connect(&line, "the PCI serial port", vm.deadline)?;
    cut_short(vm)?;
    for word in [TITLE, "Start normally", "More choices"] {
        port.expect(word)?;
    }

    // The screen held still, each port has it once.
    vm.press(&["down"])?;
    vm.press(&["up"])?;
    std::thread::sleep(Duration::from_secs(3));
    let (pci, com1) = (port.sent().matches(TITLE).count(), vm.log().matches(TITLE).count());
    if pci == 0 || pci != com1 {
        return Err(format!(
            "the screen's title came {com1} times on COM1 and {pci} times on the PCI port at \
             00:16.3, not the same number of times, once each"
        ));
    }
    vm.press(&["ret"])?;
    started(vm, 'a')?;
    power_off(vm)
}
