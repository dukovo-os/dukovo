// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The plan: every decision the boot manager makes from what the partition
//! holds, as pure functions over plain data (design 3.6.3).
//!
//! [`decide`] keeps each rule of `installed.cfg.in`, `menu.cfg`, `rescue.cfg`,
//! `live.cfg.in` and `grub.cfg.in` in the order GRUB applies it: the slot
//! state and which copy is written over, the default slot's image, the
//! titles, the try of changes bisect, how long and whether the menu shows,
//! Rescue's count of starts that were not seen through, and the entries.
//! [`Plan::start`] says what a chosen entry writes and starts, in GRUB's
//! order, as plain values the program encodes with `slots` and writes
//! through `fatmap`. [`Plan::after_failure`] says what follows a start that
//! returned. Nothing here calls the firmware.
//!
//! The slot state's writes are `State::started` and `State::chose` of the
//! `slots` crate, which the TLA+ model in `slots/tla/SlotState.tla` checks
//! against power cuts; the `plan_matches_the_slots_model` test holds the plan
//! to them for every state. When the boot manager starts something other
//! than what the menu said, compare the entry's [`Action`] with the
//! [`Start`] it makes first.

use alloc::string::String;
use alloc::vec::Vec;

use slots::once::Once;
use slots::state::{Copy as WhichCopy, Slot, State};
use slots::trial::Trial;
use startup_image::about::About;

use crate::words::Fixed;

mod failure;
mod installed;
mod live;
mod settings;
mod start;

pub use failure::{Attempt, Next, SECONDS as FAILURE_SECONDS};
pub use settings::{Extra, Kind, LiveDefault, MAX_EXTRAS, Settings};
pub use start::{Edit, EditRefused, Launch, Start, StateWrite, Step, TrialStep};

#[cfg(test)]
pub(crate) mod tests;

/// The firmware entry the menu remembers, in `grubenv`'s `saved_entry`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedEntry {
    /// The Dukovo entry.
    Dukovo,
    /// Windows Boot Manager.
    Windows,
}

impl SavedEntry {
    /// The value `grubenv` holds, which is also the entry's GRUB id.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            SavedEntry::Dukovo => "dukovo",
            SavedEntry::Windows => "windows",
        }
    }

    /// The entry `value` names, if it names one.
    #[must_use]
    pub fn named(value: &str) -> Option<SavedEntry> {
        [SavedEntry::Dukovo, SavedEntry::Windows].into_iter().find(|entry| entry.id() == value)
    }
}

/// What a startup image says of itself: its `.about` and its `.flags`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// The `.about` section.
    pub about: About,
    /// The `.flags` section: the kernel words the image always starts with.
    pub flags: String,
}

/// A slot's folder, `EFI/Dukovo/<slot>`, read whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotImage {
    /// `startup.efi`.
    pub image: Image,
    /// The firmware set the slot names, which the program reads from the
    /// slot's `.about` or the stage's record; none for a release without one.
    pub firmware: Option<String>,
    /// Whether the folder holds `microcode`, the firmware set's CPU
    /// microcode (ADR 0468).
    pub microcode: bool,
    /// Whether the folder holds `memtest.efi`.
    pub memtest: bool,
}

/// What a slot's folder is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlotFiles {
    /// A release, whole: its image reads and its kernel and archive are
    /// there.
    Whole(SlotImage),
    /// Missing, being rebuilt or damaged, with the reason in words.
    Unreadable(String),
}

impl SlotFiles {
    fn whole(&self) -> Option<&SlotImage> {
        match self {
            SlotFiles::Whole(image) => Some(image),
            SlotFiles::Unreadable(_) => None,
        }
    }

    /// What the menu calls the system in the folder: its name and version,
    /// or the default name when the folder cannot be read.
    fn name(&self) -> String {
        let about = self.whole().map(|whole| &whole.image.about);
        crate::words::system_name(
            about.and_then(|about| about.name.as_deref()),
            about.and_then(|about| about.version.as_deref()),
        )
    }
}

/// Rescue's files: `boot/rescue`, or `boot/rescue.old` while a new copy is
/// switched in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RescueFiles {
    /// Whether the files are in `boot/rescue.old`.
    pub old: bool,
    /// `startup/live.efi`.
    pub image: Image,
    /// Whether `startup/memtest` is there.
    pub memtest: bool,
}

/// A try of changes bisect as `boot/grub/trial` holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrialRead {
    /// The try, whole.
    pub trial: Trial,
    /// Whether the menu has taken it.
    pub taken: bool,
}

/// What the partition holds, read into plain data by the program.
#[derive(Clone, Debug)]
pub struct Inputs<'a> {
    /// What the partition starts.
    pub kind: Kind,
    /// `start.env`, or none when it is missing or broken.
    pub settings: Option<&'a Settings>,
    /// `serial.env`'s `dukovo_console`, which takes the place of
    /// `start_console` when the file is there.
    pub serial_console: Option<&'a str>,
    /// The memory test's console flag: `console=ttyS0,115200` for the first
    /// of the menu's ports that is COM1 to COM4, or empty.
    pub memtest_console: &'a str,
    /// The boot manager's version, which each request carries.
    pub manager_version: &'a str,
    /// The slot state's two copies, decoded; none for one that is not whole.
    pub copies: [Option<State>; 2],
    /// `boot/grub/trial`.
    pub trial: Option<TrialRead>,
    /// `rescue.env`'s count, or none when the file is not there.
    pub rescue_starts: Option<u8>,
    /// Whether `boot/grub/grubenv` is there, which saves are made in.
    pub grubenv_exists: bool,
    /// The entry `grubenv` remembers.
    pub saved_entry: Option<SavedEntry>,
    /// `boot/grub/once`, when the block is there.
    pub once: Option<Once>,
    /// Each slot's folder, A then B.
    pub slots: [SlotFiles; 2],
    /// Rescue's files, if it has any.
    pub rescue: Option<RescueFiles>,
    /// The stick's or the test image's own image.
    pub image: Option<Image>,
    /// Whether Windows Boot Manager is on some partition.
    pub windows: bool,
    /// `OsIndicationsSupported` bit 0.
    pub firmware_settings: bool,
    /// Whether Secure Boot is on.
    pub secure_boot: bool,
    /// Whether Shift is held as the computer starts.
    pub shift_held: bool,
}

/// How the menu shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// Nothing is drawn for `seconds`, in which Esc, F4 or Shift shows the
    /// menu; then the default starts.
    Hidden {
        /// The wait.
        seconds: u32,
    },
    /// The menu shows and the default starts after `timeout` seconds.
    Menu {
        /// The countdown.
        timeout: u32,
    },
    /// The default starts at once, with no wait.
    Now,
    /// The menu shows and waits for a person: nothing on it starts a system.
    Wait,
}

/// A message the menu shows with its entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// Neither slot can be read. `rescue` says whether Rescue starts.
    NoSystem {
        /// Whether Rescue is there to start.
        rescue: bool,
    },
    /// `start.env` is missing or broken.
    SettingsMissing,
    /// Three starts in a row were not seen through, and Rescue is chosen.
    ThreeUnfinished,
    /// The start `reboot --into` asked for is not here.
    OnceMissing(slots::once::Choice),
}

/// The start-trouble screen, shown in place of the menu after a start that
/// was not seen through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    /// How many starts in a row were not seen through, 1 to 3.
    pub starts: u8,
    /// The choices, the last one showing the whole menu.
    pub entries: Vec<Entry>,
    /// The choice that starts when nobody answers.
    pub default: usize,
    /// The line under the title: that nothing has been changed, or, when
    /// the update being tried used up its tries, that Start normally goes
    /// back to the version or the firmware before it.
    pub line: Fixed,
}

/// What the plan decided, before any draw or write.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The top level of the menu, in order.
    pub entries: Vec<Entry>,
    /// The entry that starts when nobody chooses, an index of `entries`.
    pub default: usize,
    /// Whether and how long the menu shows.
    pub show: Show,
    /// What the menu says besides its entries.
    pub notice: Option<Notice>,
    /// The start-trouble screen, when it replaces the menu.
    pub trouble: Option<Trouble>,
    /// Rescue's new count, to write to `rescue.env` before the menu shows,
    /// as `rescue.cfg` does when GRUB reads the menu, so that a start that
    /// hangs at the menu still counts.
    pub rescue_count_write: Option<u8>,
    /// The serial number of a `once` choice that was there. The program
    /// writes `slots::once::cleared(serial)` first and flushes it, before
    /// anything else, so that a choice that fails is never tried again.
    pub once_clear: Option<u32>,
    context: Context,
}

/// A line of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// GRUB's `--id` for the entry, which `grubenv` and the boot tests use.
    pub id: &'static str,
    /// The words on the line.
    pub title: String,
    /// The key that starts the entry at once, on the stick's menu.
    pub hotkey: Option<char>,
    /// What the line does.
    pub item: Item,
}

/// What an entry does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// Starts something.
    Start(Action),
    /// Opens a list of entries of its own: Troubleshooting.
    Submenu(Vec<Entry>),
    /// Shows the whole menu: the start-trouble screen's last choice.
    MoreChoices,
}

/// The word a slot's start puts first on the kernel's command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// None: the usual start.
    Usual,
    /// `fallback=<slot>`: an update of that slot ran out of tries.
    Fallback(Slot),
    /// `startup-trouble`.
    StartupTrouble,
    /// `essentials`.
    Essentials,
    /// `no-desktop`.
    NoDesktop,
    /// `firmware-from=<slot>`.
    FirmwareFrom(Slot),
}

/// What a start writes to the slot state before it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
    /// `State::started`: a try taken, and the start marked.
    Started,
    /// `State::chose`: the start marked only.
    Chose,
    /// Nothing, as the startup-trouble entry.
    Nothing,
}

/// A start of a slot's system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotRun {
    /// The slot.
    pub slot: Slot,
    /// The entry's word.
    pub word: Word,
    /// Whether the startup screen shows in place of the kernel's log.
    pub quiet: bool,
    /// The slot whose firmware set's microcode starts with it, if not its own.
    pub firmware_from: Option<Slot>,
    /// What is written first.
    pub write: Write,
}

/// Where a memory test's image is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemtestFrom {
    /// A slot's folder.
    Slot(Slot),
    /// Rescue's startup folder; `old` says `boot/rescue.old`.
    Rescue {
        /// Whether Rescue's files are in `boot/rescue.old`.
        old: bool,
    },
    /// The stick's `boot/memtest`.
    Stick,
}

/// What starting an entry does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// The Dukovo entry: a try of changes bisect if one is pending, else
    /// the slot the state names.
    Dukovo {
        /// The usual start.
        run: SlotRun,
        /// The try that takes its place while it is pending.
        trial: Option<Trial>,
    },
    /// A slot's system.
    Slot(SlotRun),
    /// Rescue's live system.
    Rescue,
    /// Windows Boot Manager.
    Windows,
    /// The memory test.
    Memtest(MemtestFrom),
    /// Restart into the firmware's settings.
    FirmwareSettings,
    /// An entry of the stick: its words after the image's own.
    Live {
        /// The entry's words.
        words: &'static str,
    },
    /// The test image, with `before` first and the extra entry's flags.
    Tests {
        /// A word before the image's flags: `startup-trouble` or none.
        before: &'static str,
        /// The extra entry, counted from 0.
        extra: Option<usize>,
    },
    /// The first disk that is not the stick.
    FirstDisk,
}

/// The slot state as the menu goes by it and writes it.
#[derive(Clone, Copy, Debug)]
struct Basis {
    /// The state with the default's fallback applied, or none when neither
    /// copy is whole, which writes nothing.
    state: Option<State>,
    /// The copy the next write goes over.
    over: WhichCopy,
}

/// What a start needs of the inputs, kept with the plan.
#[derive(Clone, Debug)]
struct Context {
    kind: Kind,
    root: String,
    console: String,
    machine_flags: String,
    manager: String,
    memtest_console: String,
    secure_boot: bool,
    basis: Basis,
    slots: [SlotFiles; 2],
    rescue: Option<RescueFiles>,
    image: Option<Image>,
    extras: Vec<Extra>,
    grubenv_exists: bool,
    saved_entry: Option<SavedEntry>,
    timeout: u32,
    /// Whether a `once` choice of Windows is being started, which leaves
    /// `grubenv`'s saved entry as it is.
    once_windows: bool,
    /// `start.env`'s `start_speech`.
    speech: bool,
}

impl Context {
    fn new(inputs: &Inputs<'_>, settings: &Settings, basis: Basis) -> Context {
        let console = inputs.serial_console.unwrap_or(&settings.console);
        Context {
            kind: inputs.kind,
            root: settings.root.clone(),
            console: String::from(console),
            machine_flags: settings.cmdline.clone(),
            manager: String::from(inputs.manager_version),
            memtest_console: String::from(inputs.memtest_console),
            secure_boot: inputs.secure_boot,
            basis,
            slots: inputs.slots.clone(),
            rescue: inputs.rescue.clone(),
            image: inputs.image.clone(),
            extras: settings.extras.clone(),
            grubenv_exists: inputs.grubenv_exists,
            saved_entry: inputs.saved_entry,
            timeout: settings.timeout,
            once_windows: false,
            speech: settings.speech,
        }
    }
}

/// How long the menu waits after something went wrong: 10 seconds, or the
/// menu's timeout if longer, and 1 where the timeout is 0, as in the boot
/// tests (ADR 0501).
#[must_use]
pub const fn countdown(timeout: u32) -> u32 {
    if timeout == 0 {
        1
    } else if timeout < 10 {
        10
    } else {
        timeout
    }
}

/// Decides everything the menu needs from what the partition holds.
#[must_use]
pub fn decide(inputs: &Inputs<'_>) -> Plan {
    match inputs.kind {
        Kind::Installed => installed::decide(inputs),
        Kind::Live | Kind::Tests => live::decide(inputs),
    }
}

impl Plan {
    /// Records a write of the slot state that was made, so that a start that
    /// follows a failed one goes over the other copy and carries the next
    /// generation, as GRUB's `slot_write` leaves its own variables. A write
    /// that could not be made is not recorded: the state stays as it was
    /// read, which the TLA+ model's `Grub` action also does.
    pub fn wrote(&mut self, write: &StateWrite) {
        self.context.basis = Basis { state: Some(write.state), over: write.over.other() };
    }

    /// What the partition starts.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.context.kind
    }

    /// Whether `start.env` asks for speech from the start.
    #[must_use]
    pub fn speech(&self) -> bool {
        self.context.speech
    }

    /// The entry with `id` at the top level.
    pub(crate) fn find(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.id == id)
    }
}
