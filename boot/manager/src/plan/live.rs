// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The plan of an install stick or DVD (`live.cfg.in`) and of a boot test's
//! image (`grub.cfg.in`): fixed menus with a countdown and no slot state.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use slots::state::Copy as WhichCopy;

use super::{
    Action, Basis, Context, Entry, Inputs, Item, Kind, LiveDefault, MemtestFrom, Plan, Settings,
    Show,
};
use crate::words::{self, Fixed, StickEntry};

const EXTRA_IDS: [&str; super::MAX_EXTRAS] = ["extra-1", "extra-2", "extra-3", "extra-4"];

fn entry(id: &'static str, title: String, hotkey: Option<char>, action: Action) -> Entry {
    Entry { id, title, hotkey, item: Item::Start(action) }
}

pub(super) fn decide(inputs: &Inputs<'_>) -> Plan {
    let fallback = Settings::fallback(inputs.kind);
    let settings = inputs.settings.unwrap_or(&fallback);
    let about = inputs.image.as_ref().map(|image| &image.about);
    let version = about.and_then(|about| about.version.as_deref());
    let (entries, default) = if inputs.kind == Kind::Live {
        let entries = stick_entries(version);
        let id = if settings.default == LiveDefault::Try { "try" } else { "install" };
        let default = entries.iter().position(|entry| entry.id == id).unwrap_or(0);
        (entries, default)
    } else {
        let name = words::system_name(about.and_then(|about| about.name.as_deref()), version);
        (tests_entries(&name, settings), 0)
    };
    let show = match settings.timeout {
        0 => Show::Now,
        timeout => Show::Menu { timeout },
    };
    let basis = Basis { state: None, over: WhichCopy::First };
    Plan {
        entries,
        default,
        show,
        notice: None,
        trouble: None,
        rescue_count_write: None,
        once_clear: None,
        context: Context::new(inputs, settings, basis),
    }
}

/// `live.cfg.in`'s entries and hotkeys, in its order: Try first, then
/// the installs, then the rest (ADR 1063). `install` installs the
/// Desktop edition and `install-server` the Server one: the
/// installer's Software page starts on the edition the kernel's
/// `edition=` names. The other entries name none, and the page starts on
/// Server, as it did before the editions.
fn stick_entries(version: Option<&str>) -> Vec<Entry> {
    let title = |kind| words::stick_title(kind, version);
    let live = |words| Action::Live { words };
    vec![
        entry("try", title(StickEntry::Try), None, live("")),
        entry("install", title(StickEntry::InstallDesktop), None, live("install edition=desktop")),
        entry(
            "install-server",
            title(StickEntry::InstallServer),
            None,
            live("install edition=server"),
        ),
        entry(
            "install-speech",
            title(StickEntry::InstallWithSpeech),
            Some('s'),
            live("install speech"),
        ),
        entry(
            "install-serial",
            title(StickEntry::InstallSerial),
            None,
            live("install serial-console=any"),
        ),
        entry(
            "repair-startup",
            title(StickEntry::RepairStartup),
            Some('r'),
            live("install repair-startup"),
        ),
        entry(
            "memory-test",
            String::from(Fixed::MemoryTest.text()),
            Some('m'),
            Action::Memtest(MemtestFrom::Stick),
        ),
        entry("first-disk", String::from(Fixed::BootFromFirstDisk.text()), None, Action::FirstDisk),
    ]
}

/// `grub.cfg.in`'s two entries, then the disk check's.
fn tests_entries(name: &str, settings: &Settings) -> Vec<Entry> {
    let mut entries = vec![
        entry("tests", words::tests_title(name), None, Action::Tests { before: "", extra: None }),
        entry(
            "startup-trouble",
            words::startup_trouble(name),
            None,
            Action::Tests { before: "startup-trouble", extra: None },
        ),
    ];
    for (index, extra) in settings.extras.iter().enumerate() {
        entries.push(entry(
            EXTRA_IDS[index],
            extra.title.clone(),
            None,
            Action::Tests { before: "", extra: Some(index) },
        ));
    }
    entries
}
