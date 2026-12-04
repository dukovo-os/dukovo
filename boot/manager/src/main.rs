// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dukovo's boot manager (ADR 0960): the program the firmware starts as
//! `EFI/BOOT/BOOTX64.EFI` or `EFI/Dukovo/boot.efi`, which reads the slot
//! state and the machine's start settings from the EFI system partition,
//! shows the start menu when it should, and starts a system's startup image.
//!
//! Every decision is the library's (`boot_manager`: `plan`, `menu`,
//! `words`); this program reads the partition into plain data ([`read`]),
//! asks, makes the writes the plan names in GRUB's order ([`disk`]), and
//! starts what it says ([`start`]). The start sequence is design 3.6.1:
//! the counter is read first, the partition is read, the serial ports are
//! opened, the plan is made, and the menu runs: hidden for a second, or
//! shown with its countdown. An image that comes back is shown by the
//! could-not-start screen and the plan says what follows, so a start that
//! fails never waits for a key.
//!
//! The menu is drawn with the look (`boot_manager::look`) on the firmware's
//! graphics output, from the letters `ob` draws into the program
//! (`build.rs`, `letters.bin`); a machine with no graphics output, or a
//! build without the letters, shows it as text.
//!
//! When a start does not do what the menu said, the serial log shows the
//! menu's text (`screen.rs`) and the notes below it for each write that
//! failed; compare the entry's [`Action`](boot_manager::plan::Action) with
//! the [`Start`] the plan makes. A host build of this crate is empty: the
//! program only runs on UEFI.

#![cfg_attr(target_os = "uefi", no_std)]
#![cfg_attr(target_os = "uefi", no_main)]
#![forbid(unsafe_code)]

#[cfg(target_os = "uefi")]
extern crate alloc;

#[cfg(target_os = "uefi")]
mod disk;
#[cfg(target_os = "uefi")]
mod input;
#[cfg(target_os = "uefi")]
mod read;
#[cfg(target_os = "uefi")]
mod screen;
#[cfg(target_os = "uefi")]
mod serial;
#[cfg(target_os = "uefi")]
mod session;
#[cfg(target_os = "uefi")]
mod sound;
#[cfg(target_os = "uefi")]
mod start;
#[cfg(target_os = "uefi")]
mod times;
#[cfg(target_os = "uefi")]
mod voice;

#[cfg(target_os = "uefi")]
mod program {
    use alloc::boxed::Box;
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;

    use boot_manager::{plan, ports, words};
    use efiapi::console::Console;
    use efiapi::input::Keyboard;
    use efiapi::{Firmware, Status, cpu, image};

    use crate::disk::Disk;
    use crate::input::Input;
    use crate::read;
    use crate::screen::{Drawer, GraphicsScreen, TextScreen};
    use crate::serial::Ports;
    use crate::session::{Session, Speaking};
    use crate::start::Starter;
    use crate::times::Times;

    /// The menu's letters, which `ob` draws and the build script puts here;
    /// empty in a build without them, which draws the text menu only.
    static LETTERS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/letters.bin"));

    #[global_allocator]
    static ALLOCATOR: efiapi::Allocator = efiapi::Allocator;

    #[panic_handler]
    fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
        efiapi::panic(info)
    }

    efiapi::entry!(main);

    /// Steps 1 to 7 of design 3.6.1. Returns only when the boot manager
    /// cannot even read its own partition, with the firmware's status.
    // `efiapi::entry!` hands `main` the token by value.
    #[allow(clippy::needless_pass_by_value)]
    fn main(firmware: Firmware) -> Status {
        let began = cpu::rdtsc();
        let firmware = &firmware;
        let console = Console::new(firmware);
        let Some(device) = image::own(firmware).ok().and_then(|own| own.device_handle) else {
            let _ = console.write("boot-manager: it was not started from a partition\n");
            return Status::NOT_FOUND;
        };
        let mut disk = match Disk::open(firmware, device) {
            Ok(disk) => disk,
            Err(status) => {
                let _ = console
                    .write(&format!("boot-manager: the partition cannot be read: {status}\n"));
                return status;
            }
        };
        let mut input = Input::new(Keyboard::open(firmware).ok());
        let mut found = read::read(firmware, &mut disk, input.shift_held());
        let sbat_level = read::sbat_level(firmware, &mut found.problems);

        let console_path = console.device_path().ok().flatten();
        let wanted = ports::wanted(found.kind, found.serial.as_ref());
        let ports = Ports::open(firmware, &wanted, console_path.as_ref());
        let memtest_console = ports::memtest_console(ports.answered());
        let mut notes: Vec<_> = found.problems.clone();
        notes.extend(ports.problems.iter().cloned());

        let mut plan = plan::decide(&found.inputs(&memtest_console));
        // The graphical menu when the screen has a graphics output and the
        // program has the letters; the text menu otherwise.
        let screen: Box<dyn Drawer<'_>> = match GraphicsScreen::open(firmware, ports, LETTERS) {
            Ok(graphics) => Box::new(graphics),
            Err(ports) => Box::new(TextScreen::new(firmware, ports)),
        };
        let mut session = Session {
            firmware,
            disk,
            starter: Starter::new(firmware, device, found.windows, sbat_level, found.secure_boot),
            screen,
            input,
            times: Times::new(began),
            root: found.settings.as_ref().map_or_default(|settings| settings.root.clone()),
            notes,
            printed: 0,
            tuned: false,
            speech: Speaking::off(),
        };
        if !session.clear_once(&plan) {
            // A choice of `reboot --into` that cannot be taken back would
            // be made again at every start, with nobody there to stop it:
            // the usual start is planned instead, and the note says why.
            found.once = None;
            plan = plan::decide(&found.inputs(&memtest_console));
            session.notes.push(String::from(words::Fixed::OnceNotCleared.text()));
        }
        session.count_rescue_starts(&plan);
        session.run(&mut plan)
    }
}

/// The host build has no firmware to call.
#[cfg(not(target_os = "uefi"))]
fn main() {}
