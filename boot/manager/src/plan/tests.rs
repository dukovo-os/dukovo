// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The plan's tests: one for each rule of design section 2's table, of 3.6.6
//! and of 3.10. The expected titles and words are written out as `menu.cfg`,
//! `rescue.cfg`, `live.cfg.in` and `grub.cfg.in` make them.

use alloc::string::String;
use alloc::vec::Vec;

use slots::state::{Slot, State};
use slots::trial::Trial;
use startup_image::about::{About, Kind as ImageKind};
use startup_image::request::Request;

use super::*;

mod failure;
mod installed;
mod live;
mod model;
mod settings;
mod start;

pub(crate) const ROOT: &str = "0d6b1f1a-8e7c-4a0e-9d59-0f6f2f3b7a11";

pub(crate) fn image(kind: ImageKind, version: &str, date: Option<&str>, flags: &str) -> Image {
    Image {
        about: About {
            name: Some(String::from("Dukovo Server")),
            version: Some(String::from(version)),
            date: date.map(String::from),
            kind,
            other: Vec::new(),
        },
        flags: String::from(flags),
    }
}

pub(crate) fn slot_files(version: &str, date: &str) -> SlotFiles {
    SlotFiles::Whole(SlotImage {
        image: image(ImageKind::Slot, version, Some(date), ""),
        firmware: None,
        microcode: false,
        memtest: true,
    })
}

pub(crate) fn state() -> State {
    State {
        generation: 1,
        default: Slot::A,
        previous: Some(Slot::B),
        trying: None,
        tries: 0,
        boot: None,
    }
}

/// Everything a plan reads, with an installed system's usual values: slot A
/// is 1.2.1 and the default, slot B is 1.2.0 and the previous version, both
/// copies of the state hold the same whole state, and Rescue is there.
pub(crate) struct World {
    pub settings: Settings,
    pub serial_console: Option<String>,
    pub copies: [Option<State>; 2],
    pub trial: Option<TrialRead>,
    pub rescue_starts: Option<u8>,
    pub saved_entry: Option<SavedEntry>,
    pub once: Option<slots::once::Once>,
    pub slots: [SlotFiles; 2],
    pub rescue: Option<RescueFiles>,
    pub windows: bool,
    pub firmware_settings: bool,
    pub secure_boot: bool,
    pub shift_held: bool,
}

impl World {
    pub fn new() -> World {
        World {
            settings: Settings {
                kind: Kind::Installed,
                root: String::from(ROOT),
                console: String::from(" console=ttyS0"),
                cmdline: String::from("nokaslr"),
                timeout: 5,
                default: LiveDefault::Install,
                extras: Vec::new(),
                speech: false,
            },
            serial_console: None,
            copies: [Some(state()), Some(State { generation: 0, ..state() })],
            trial: None,
            rescue_starts: Some(0),
            saved_entry: None,
            once: None,
            slots: [slot_files("1.2.1", "2026-12-28"), slot_files("1.2.0", "2026-12-20")],
            rescue: Some(RescueFiles {
                old: false,
                image: image(ImageKind::Live, "1.2.1", None, "live"),
                memtest: true,
            }),
            windows: false,
            firmware_settings: false,
            secure_boot: false,
            shift_held: false,
        }
    }

    /// The state both copies hold, newest first.
    pub fn with_state(mut self, state: State) -> World {
        self.copies =
            [Some(state), Some(State { generation: (state.generation + 2) % 3, ..state })];
        self
    }

    pub fn plan(&self) -> Plan {
        decide(&Inputs {
            kind: Kind::Installed,
            settings: Some(&self.settings),
            serial_console: self.serial_console.as_deref(),
            memtest_console: "console=ttyS0,115200",
            manager_version: "1.2.1",
            copies: self.copies,
            trial: self.trial.clone(),
            rescue_starts: self.rescue_starts,
            grubenv_exists: true,
            saved_entry: self.saved_entry,
            once: self.once,
            slots: self.slots.clone(),
            rescue: self.rescue.clone(),
            image: None,
            windows: self.windows,
            firmware_settings: self.firmware_settings,
            secure_boot: self.secure_boot,
            shift_held: self.shift_held,
        })
    }
}

pub(crate) fn titles(entries: &[Entry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.title.as_str()).collect()
}

pub(crate) fn trial(number: u8, slot: Slot) -> TrialRead {
    TrialRead { trial: Trial::new(number, slot, "nomodeset").unwrap(), taken: false }
}

/// The request of the Dukovo entry's usual start.
pub(crate) fn request_of(launch: &Launch) -> &Request {
    match launch {
        Launch::Image { request, .. } => request,
        other => panic!("not an image: {other:?}"),
    }
}

pub(crate) fn action_of<'a>(plan: &'a Plan, id: &str) -> &'a Action {
    let entry = plan.entries.iter().find(|entry| entry.id == id).unwrap();
    match &entry.item {
        Item::Start(action) => action,
        other => panic!("{id} starts nothing: {other:?}"),
    }
}
