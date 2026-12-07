// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a chosen entry writes and starts, in GRUB's order (design 3.6.2 and
//! 3.6.6), and what the edit screen may change (3.6.5).
//!
//! The order is the Dukovo entry's in `menu.cfg`: `grubenv`'s `saved_entry`
//! when it changes, then the try of changes bisect taken and read back, then
//! the slot state over the older copy, then the start. The requests are made
//! by `startup_image::cmdline`'s builders, so the words and their order are
//! the ones `command_line_order` holds to `menu.cfg`.

use alloc::format;
use alloc::string::{String, ToString};

use slots::state::{Copy as WhichCopy, Slot, State};
use slots::trial::Trial;
use startup_image::cmdline::{SlotStart, rescue_start, slot_start, stick_start, trial_start};
use startup_image::request::Request;

use super::{Action, MemtestFrom, Plan, SavedEntry, SlotRun, Word, Write};

/// The text `Word` puts first on the kernel's command line.
fn word_text(word: Word) -> String {
    match word {
        Word::Usual => String::new(),
        Word::Fallback(slot) => format!("fallback={}", slot.letter()),
        Word::StartupTrouble => String::from("startup-trouble"),
        Word::Essentials => String::from("essentials"),
        Word::NoDesktop => String::from("no-desktop"),
        Word::FirmwareFrom(slot) => format!("firmware-from={}", slot.letter()),
    }
}

/// The kernel word that starts the stick's live system speaking: the
/// screen reader, and the installer with it (ADR 0324).
const SPEECH: &str = "speech";

/// A slot state to write, whole, over the copy `over`: the program encodes
/// `state` with `State::encode` and writes it to `over.path()` in place. A
/// write that cannot be made is a write that did not happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateWrite {
    /// The state, with the next generation.
    pub state: State,
    /// The copy it goes over: the older, or the one that is not whole.
    pub over: WhichCopy,
}

/// What is started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launch {
    /// A startup image: `LoadImage` of `path` and `StartImage` with the
    /// request in its `LoadOptions`.
    Image {
        /// From the partition's root, `\`-separated.
        path: String,
        /// What the stub is told.
        request: Request,
    },
    /// Windows Boot Manager, with no options.
    Windows,
    /// An EFI program with `options` as its command line: memtest86+.
    Memtest {
        /// From the partition's root, `\`-separated.
        path: String,
        /// `memtest_console`, or empty.
        options: String,
    },
    /// Set bit 0 of `OsIndications` and reset.
    FirmwareSettings,
    /// The first disk that is not the stick's own.
    FirstDisk,
}

impl Launch {
    /// The slot whose startup image this starts, if it is one.
    #[must_use]
    pub fn slot(&self) -> Option<Slot> {
        let Launch::Image { path, .. } = self else { return None };
        let letter = path.strip_prefix("\\EFI\\Dukovo\\")?.strip_suffix("\\startup.efi")?;
        Slot::named(letter)
    }
}

/// A slot write and a start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The slot state to write first; none for a start that writes nothing,
    /// or when neither copy is whole.
    pub slot_write: Option<StateWrite>,
    /// What starts after it.
    pub launch: Launch,
    /// What starts instead when `slot_write` is `State::started`'s and could
    /// not be made: the default, since a try that could not be counted is not
    /// started (`slot_started` in `menu.cfg`). None when the start is the
    /// default already.
    pub if_unwritten: Option<Launch>,
}

/// A try of changes bisect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrialStep {
    /// The try's number: the program writes `trial_taken` as this number,
    /// reads the block back through the disk and takes the step only if the
    /// try reads back whole and taken (`trial_take`).
    pub number: u8,
    /// The step when it did: the start marked, and the try's slot started.
    pub step: Step,
}

/// What a chosen entry does, in GRUB's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    /// `grubenv`'s `saved_entry` to write first, when the file is there and
    /// holds another value.
    pub saved_entry: Option<SavedEntry>,
    /// The try that is taken before the usual start, when one is pending.
    pub trial: Option<TrialStep>,
    /// The start, or the usual start when the try could not be taken.
    pub step: Step,
}

/// Why the edit screen does not open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditRefused {
    /// Secure Boot is on: the start's words are checked against a list in
    /// step 1b, and no one may change them (design 3.6.5).
    SecureBoot,
    /// The entry starts no kernel: Windows, the memory test, the firmware's
    /// settings or the first disk.
    NotEditable,
}

/// The edit screen's line: `before`, the image's flags between, then
/// `after`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// The kernel words before the image's flags.
    pub before: String,
    /// The image's own flags, shown and never changed.
    pub flags: String,
    /// The kernel words after them.
    pub after: String,
}

impl Plan {
    /// What choosing `action` writes and starts once a person turned speech
    /// on in the menu: the stick's live system then starts with the kernel
    /// word `speech`, as its *Install Dukovo with speech* entry starts it,
    /// so that the screen reader and the installer speak (design 1.2 step
    /// 1c, 2 and 6). Every other start is [`Plan::start`]'s.
    #[must_use]
    pub fn start_spoken(&self, action: &Action) -> Start {
        let mut start = self.start(action);
        if let Action::Live { words } = action
            && !words.split(' ').any(|word| word == SPEECH)
            && let Launch::Image { request, .. } = &mut start.step.launch
        {
            let words =
                if words.is_empty() { String::from(SPEECH) } else { format!("{words} {SPEECH}") };
            *request = stick_start(&words, &self.context.machine_flags);
        }
        start
    }

    /// What choosing `action` writes and starts.
    #[must_use]
    pub fn start(&self, action: &Action) -> Start {
        let step = |launch| Step { slot_write: None, launch, if_unwritten: None };
        let saved = |entry| {
            let context = &self.context;
            (context.grubenv_exists
                && context.saved_entry != Some(entry)
                && !(context.once_windows && entry == SavedEntry::Windows))
                .then_some(entry)
        };
        let plain = |launch| Start { saved_entry: None, trial: None, step: step(launch) };
        match action {
            Action::Dukovo { run, trial } => Start {
                saved_entry: saved(SavedEntry::Dukovo),
                trial: trial.as_ref().map(|trial| self.trial_step(trial)),
                step: self.slot_step(*run),
            },
            Action::Slot(run) => {
                Start { saved_entry: None, trial: None, step: self.slot_step(*run) }
            }
            Action::Windows => Start {
                saved_entry: saved(SavedEntry::Windows),
                trial: None,
                step: step(Launch::Windows),
            },
            Action::Memtest(from) => plain(self.memtest(*from)),
            Action::FirmwareSettings => plain(Launch::FirmwareSettings),
            Action::FirstDisk => plain(Launch::FirstDisk),
            Action::Rescue | Action::Live { .. } | Action::Tests { .. } => {
                plain(self.image_launch(action))
            }
        }
    }

    fn slot_step(&self, run: SlotRun) -> Step {
        let state = self.context.basis.state;
        let next = state.and_then(|state| match run.write {
            Write::Started => Some(state.started()),
            Write::Chose => Some(state.chose(run.slot)),
            Write::Nothing => None,
        });
        let if_unwritten = state
            .filter(|state| run.write == Write::Started && run.slot != state.default)
            .map(|state| self.slot_launch(SlotRun { slot: state.default, ..run }));
        Step {
            slot_write: next.map(|state| StateWrite { state, over: self.context.basis.over }),
            launch: self.slot_launch(run),
            if_unwritten,
        }
    }

    fn trial_step(&self, trial: &Trial) -> TrialStep {
        let context = &self.context;
        let mut request = trial_start(
            &trial.number.to_string(),
            &context.root,
            trial.slot.letter(),
            &trial.options,
        );
        request.microcode = self.microcode(trial.slot);
        request.manager = self.manager();
        let launch = Launch::Image { path: slot_image_path(trial.slot), request };
        let slot_write = context
            .basis
            .state
            .map(|state| StateWrite { state: state.chose(trial.slot), over: context.basis.over });
        TrialStep { number: trial.number, step: Step { slot_write, launch, if_unwritten: None } }
    }

    fn slot_launch(&self, run: SlotRun) -> Launch {
        let context = &self.context;
        let word = word_text(run.word);
        let mut request = slot_start(&SlotStart {
            word: &word,
            root: &context.root,
            slot: run.slot.letter(),
            quiet: run.quiet,
            console: &context.console,
            machine_flags: &context.machine_flags,
        });
        request.microcode = self.microcode(run.firmware_from.unwrap_or(run.slot));
        request.manager = self.manager();
        Launch::Image { path: slot_image_path(run.slot), request }
    }

    /// The launch of Rescue, the stick and the test image.
    fn image_launch(&self, action: &Action) -> Launch {
        let context = &self.context;
        let (path, mut request) = match action {
            Action::Live { words } => {
                (String::from("\\boot\\live.efi"), stick_start(words, &context.machine_flags))
            }
            Action::Tests { before, extra } => {
                let after = extra
                    .and_then(|index| context.extras.get(index))
                    .map_or_else(String::new, |extra| extra.flags.clone());
                let request =
                    Request { before: String::from(*before), after, ..Request::default() };
                (String::from("\\boot\\tests.efi"), request)
            }
            _ => {
                let folder = if context.rescue.as_ref().is_some_and(|rescue| rescue.old) {
                    "\\boot\\rescue.old"
                } else {
                    "\\boot\\rescue"
                };
                let mut request =
                    rescue_start(&context.root, &context.console, &context.machine_flags);
                request.files.insert(String::from("bootfs"), format!("{folder}\\system"));
                (format!("{folder}\\startup\\live.efi"), request)
            }
        };
        request.manager = self.manager();
        Launch::Image { path, request }
    }

    fn memtest(&self, from: MemtestFrom) -> Launch {
        let console = &self.context.memtest_console;
        match from {
            MemtestFrom::Slot(slot) => Launch::Memtest {
                path: format!("\\EFI\\Dukovo\\{}\\memtest.efi", slot.letter()),
                options: console.clone(),
            },
            MemtestFrom::Rescue { old } => {
                let folder = if old { "rescue.old" } else { "rescue" };
                Launch::Memtest {
                    path: format!("\\boot\\{folder}\\startup\\memtest"),
                    options: console.clone(),
                }
            }
            MemtestFrom::Stick => Launch::Memtest {
                path: String::from("\\boot\\memtest"),
                options: String::from("console=ttyS0,115200"),
            },
        }
    }

    /// The firmware set's microcode that `slot`'s folder holds, which the
    /// stage wrote there (design 3.7.1).
    fn microcode(&self, slot: Slot) -> Option<String> {
        let files = &self.context.slots[usize::from(slot == Slot::B)];
        files
            .whole()
            .filter(|whole| whole.microcode)
            .map(|_| format!("\\EFI\\Dukovo\\{}\\microcode", slot.letter()))
    }

    fn manager(&self) -> Option<String> {
        Some(self.context.manager.clone()).filter(|version| !version.is_empty())
    }

    /// The edit screen's line for `action`, or why there is none.
    ///
    /// The Dukovo entry edits its usual start; a try pending is left for the
    /// next start.
    ///
    /// # Errors
    ///
    /// [`EditRefused::NotEditable`] for an entry that starts no kernel, and
    /// [`EditRefused::SecureBoot`] while Secure Boot is on.
    pub fn edit(&self, action: &Action) -> Result<Edit, EditRefused> {
        let Some((request, flags)) = self.editable(action) else {
            return Err(EditRefused::NotEditable);
        };
        if self.context.secure_boot {
            return Err(EditRefused::SecureBoot);
        }
        Ok(Edit { before: request.before, flags, after: request.after })
    }

    /// The start of `action` with the words of `edit` in place of its own,
    /// once: nothing is saved, and a pending try is not taken.
    ///
    /// # Errors
    ///
    /// As [`Plan::edit`].
    pub fn start_edited(&self, action: &Action, edit: &Edit) -> Result<Start, EditRefused> {
        self.edit(action)?;
        let mut start = self.start(action);
        start.trial = None;
        for launch in
            [Some(&mut start.step.launch), start.step.if_unwritten.as_mut()].into_iter().flatten()
        {
            if let Launch::Image { request, .. } = launch {
                request.before.clone_from(&edit.before);
                request.after.clone_from(&edit.after);
            }
        }
        Ok(start)
    }

    /// The request of `action`'s image and the image's flags it starts with.
    fn editable(&self, action: &Action) -> Option<(Request, String)> {
        let context = &self.context;
        let image = match action {
            Action::Dukovo { run, .. } | Action::Slot(run) => {
                context.slots[usize::from(run.slot == Slot::B)].whole().map(|whole| &whole.image)
            }
            Action::Rescue => context.rescue.as_ref().map(|rescue| &rescue.image),
            Action::Live { .. } | Action::Tests { .. } => context.image.as_ref(),
            _ => return None,
        };
        let Launch::Image { request, .. } = self.start(action).step.launch else { return None };
        let flags = image
            .filter(|_| request.image_flags)
            .map_or_else(String::new, |image| image.flags.clone());
        Some((request, flags))
    }
}

fn slot_image_path(slot: Slot) -> String {
    format!("\\EFI\\Dukovo\\{}\\startup.efi", slot.letter())
}
