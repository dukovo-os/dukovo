// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboards (radix-input(2)), which unlock-root opens itself, since
//! inputd(8) does not run yet. Each is tied to the screens' holder, so that
//! its keys come only while the question is in front. Those plugged in later
//! are opened as the kernel tells of them.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::OpenOptionsExt as _;

use input::abi::{
    DEVICE_ADDED, DEVICE_REMOVED, EV_KEY, EV_SYN, InputChange, InputEvent, KEY_A, SYN_DROPPED,
    SYN_PAUSED,
};
use input::{Control, Device, kind, wire};
use sysapi::kernel;

const DEVICES: &str = "/devices/input";

/// A description of one of the input files.
struct Raw(File);

impl Control for Raw {
    fn control(&self, request: u32, argument: u64, buffer: &mut [u8]) -> io::Result<u64> {
        kernel::control(&self.0, request, argument, buffer).map_err(kernel::io_error)
    }
}

/// What a keyboard said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// The key of this code, with its value.
    Key(u16, i32),
    /// Events were lost: nothing is known to be held any more.
    Lost,
}

/// Every input device with keys.
pub struct Keyboards {
    /// _/devices/input/control_, which is read for what comes and goes.
    control: File,
    /// The holder the devices are tied to.
    holder: u32,
    devices: Vec<Keyed>,
}

/// An input device with keys.
struct Keyed {
    number: u32,
    device: Device<Raw>,
    /// Whether letters are among them: a power button has none.
    letters: bool,
}

fn open_file(path: &str) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK).open(path)
}

impl Keyboards {
    /// The devices there are, tied to the holder in slot `holder`.
    ///
    /// # Errors
    ///
    /// If the kernel's input cannot be opened or listed.
    pub fn open(holder: u32) -> io::Result<Keyboards> {
        let control = Raw(open_file(&format!("{DEVICES}/control"))?);
        let numbers = input::devices(&control)?;
        let mut keyboards = Keyboards { control: control.0, holder, devices: Vec::new() };
        for number in numbers {
            keyboards.add(number);
        }
        Ok(keyboards)
    }

    /// Whether a keyboard is there.
    pub fn any(&self) -> bool {
        self.devices.iter().any(|keyed| keyed.letters)
    }

    fn add(&mut self, number: u32) {
        if self.devices.iter().any(|known| known.number == number) {
            return;
        }
        // One that went again before it was opened is no error.
        let Ok(file) = open_file(&format!("{DEVICES}/{number}")) else { return };
        let device = Device::new(Raw(file));
        let keys = device.bits(EV_KEY).unwrap_or_default();
        if keys.iter().all(|&byte| byte == 0) {
            return;
        }
        if let Err(err) = device.tie(self.holder) {
            println!("unlock-root: input device {number} cannot be tied to the screens: {err}");
        }
        self.devices.push(Keyed { number, device, letters: kind::has(&keys, KEY_A) });
    }

    /// What to wait on: the control file, then each device.
    pub fn waited_on(&self) -> Vec<BorrowedFd<'_>> {
        let devices = self.devices.iter().map(|keyed| keyed.device.file().0.as_fd());
        std::iter::once(self.control.as_fd()).chain(devices).collect()
    }

    /// What was said by the files at the places `ready` names in
    /// [`Keyboards::waited_on`].
    pub fn read(&mut self, ready: &[usize]) -> Vec<Said> {
        let mut said = Vec::new();
        let mut gone = Vec::new();
        for Keyed { number, device, .. } in
            ready.iter().filter_map(|&at| at.checked_sub(1)).filter_map(|at| self.devices.get(at))
        {
            let mut bytes = [0u8; 64 * InputEvent::SIZE];
            match (&device.file().0).read(&mut bytes) {
                Ok(read) => said.extend(wire::events(&bytes[..read]).filter_map(heard)),
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                // It went: its file says so at every wait from here on.
                Err(_) => gone.push(*number),
            }
            bytes.fill(0);
        }
        if !gone.is_empty() {
            self.devices.retain(|keyed| !gone.contains(&keyed.number));
            said.push(Said::Lost);
        }
        if ready.contains(&0) {
            self.changes();
        }
        said
    }

    fn changes(&mut self) {
        let mut bytes = [0u8; 16 * InputChange::SIZE];
        while let Ok(read @ 1..) = (&self.control).read(&mut bytes) {
            for change in wire::changes(&bytes[..read]) {
                match change.what {
                    DEVICE_ADDED => self.add(change.device),
                    DEVICE_REMOVED => self.devices.retain(|keyed| keyed.number != change.device),
                    // Changes were lost: list them again.
                    _ => {
                        let control = Raw(match self.control.try_clone() {
                            Ok(file) => file,
                            Err(_) => return,
                        });
                        for number in input::devices(&control).unwrap_or_default() {
                            self.add(number);
                        }
                    }
                }
            }
        }
    }
}

fn heard(event: InputEvent) -> Option<Said> {
    match (event.kind, event.code) {
        (EV_KEY, code) => Some(Said::Key(code, event.value)),
        (EV_SYN, SYN_DROPPED | SYN_PAUSED) => Some(Said::Lost),
        _ => None,
    }
}
