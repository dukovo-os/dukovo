// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The plan of an installed system's partition: `installed.cfg.in`, the
//! default slot's `menu.cfg` and `rescue.cfg`, in the order GRUB runs them.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use slots::once::Choice;
use slots::rescue::AFTER;
use slots::state::{Copy as WhichCopy, Slot, State, newest};
use slots::trial::Trial;

use super::{
    Action, Basis, Context, Entry, Inputs, Item, MemtestFrom, Notice, Plan, SavedEntry, Settings,
    Show, SlotFiles, SlotRun, Trouble, Word, Write, countdown,
};
use crate::words::{self, Fixed, UpdateKind};

/// The state GRUB goes by when neither copy is whole: slot A starts and B is
/// offered, the start counted as not seen through so that the menu shows, and
/// nothing is written.
const UNREAD: State = State {
    generation: 0,
    default: Slot::A,
    previous: Some(Slot::B),
    trying: None,
    tries: 0,
    boot: Some(Slot::A),
};

/// Whether the menu is drawn and how long it waits, as GRUB's `timeout_style`
/// and `timeout` stand after each block of the menu's files.
struct Timing {
    menu: bool,
    seconds: u32,
    still: bool,
}

impl Timing {
    /// Quiet boot (ADR 0426): hidden for a second, or no wait at all with a
    /// timeout of 0; Shift held shows the menu for the whole timeout.
    fn quiet(timeout: u32, shift_held: bool) -> Timing {
        if shift_held {
            Timing { menu: true, seconds: timeout, still: false }
        } else {
            Timing { menu: false, seconds: u32::from(timeout != 0), still: false }
        }
    }

    /// After a start that was not seen through, and for Rescue chosen.
    fn trouble(&mut self, timeout: u32) {
        self.menu = true;
        self.seconds = countdown(timeout);
    }

    /// With Windows here the menu shows long enough to choose (ADR 0314).
    fn windows(&mut self) {
        self.menu = true;
        self.seconds = self.seconds.max(5);
    }

    /// Nothing on the menu starts a system: it shows and waits for a person,
    /// where GRUB would count down to the firmware's settings.
    fn still(&mut self) {
        self.menu = true;
        self.still = true;
    }

    fn show(&self) -> Show {
        match (self.seconds, self.menu) {
            _ if self.still => Show::Wait,
            (0, _) => Show::Now,
            (timeout, true) => Show::Menu { timeout },
            (seconds, false) => Show::Hidden { seconds },
        }
    }
}

/// The slot state and the slots' folders as the entries read them.
struct View<'a> {
    state: State,
    files: &'a [SlotFiles; 2],
}

impl View<'_> {
    fn files(&self, slot: Slot) -> &SlotFiles {
        &self.files[usize::from(slot == Slot::B)]
    }

    fn whole(&self, slot: Slot) -> bool {
        self.files(slot).whole().is_some()
    }

    fn name(&self, slot: Slot) -> String {
        self.files(slot).name()
    }

    fn version(&self, slot: Slot) -> Option<&str> {
        self.files(slot).whole()?.image.about.version.as_deref()
    }

    fn date(&self, slot: Slot) -> Option<&str> {
        self.files(slot).whole()?.image.about.date.as_deref()
    }

    fn firmware(&self, slot: Slot) -> Option<&str> {
        self.files(slot).whole()?.firmware.as_deref()
    }

    /// The version before the default, when it is a release that starts.
    fn previous(&self) -> Option<Slot> {
        self.state.previous.filter(|&previous| previous != self.state.default)
    }
}

fn run(slot: Slot, word: Word, quiet: bool, write: Write) -> SlotRun {
    SlotRun { slot, word, quiet, firmware_from: None, write }
}

fn entry(id: &'static str, title: String, action: Action) -> Entry {
    Entry { id, title, hotkey: None, item: Item::Start(action) }
}

/// What the Dukovo entry starts and is called (`State::starts`): the update
/// being tried while it has tries left, else the default, told which update
/// failed. An update of the same version that names another firmware set is
/// a firmware update.
fn usual(view: &View<'_>) -> (SlotRun, String) {
    let state = view.state;
    let default = state.default;
    let Some(trying) = state.trying else {
        return (run(default, Word::Usual, true, Write::Started), view.name(default));
    };
    let (kind, to) = update_of(view, trying);
    if state.tries == 0 {
        let title = words::update_failed(&view.name(default), kind, to);
        (run(default, Word::Fallback(trying), true, Write::Started), title)
    } else {
        let title = words::update_try(&view.name(trying), kind, state.tries);
        (run(trying, Word::Usual, true, Write::Started), title)
    }
}

/// What the update in `trying` is, and what it would make the system: a
/// release's version, or a firmware update's firmware set.
fn update_of<'a>(view: &'a View<'_>, trying: Slot) -> (UpdateKind, Option<&'a str>) {
    let default = view.state.default;
    let firmware = view.firmware(trying);
    let firmware_update = firmware.is_some()
        && view.version(trying) == view.version(default)
        && firmware != view.firmware(default);
    if firmware_update {
        (UpdateKind::FirmwareUpdate, firmware)
    } else {
        (UpdateKind::Update, view.version(trying))
    }
}

/// A try of changes bisect that starts in place of the usual start (ADR
/// 0475): whole, not taken, with no update being tried, of the default or
/// the previous version, whose slot holds a release.
fn pending_trial(inputs: &Inputs<'_>, view: &View<'_>, slot_ok: bool) -> Option<Trial> {
    let read = inputs.trial.as_ref()?;
    let slot = read.trial.slot;
    let allowed = slot == view.state.default || Some(slot) == view.state.previous;
    (slot_ok && !read.taken && view.state.trying.is_none() && allowed && view.whole(slot))
        .then(|| read.trial.clone())
}

pub(super) fn decide(inputs: &Inputs<'_>) -> Plan {
    let missing = inputs.settings.is_none();
    let fallback = Settings::fallback(inputs.kind);
    let settings = inputs.settings.unwrap_or(&fallback);

    let read = newest(inputs.copies[0], inputs.copies[1]);
    let slot_ok = read.is_some();
    let mut state = read.map_or(UNREAD, |(state, _)| state);
    let over = read.map_or(WhichCopy::First, |(_, from)| from.other());

    // With the default's folder unreadable the other slot is the default, in
    // memory only: the update's tries and the previous version go with it.
    let probe = View { state, files: &inputs.slots };
    let rescue_now = !probe.whole(state.default) && !probe.whole(state.default.other());
    if !probe.whole(state.default) && !rescue_now {
        state = State {
            default: state.default.other(),
            previous: None,
            trying: None,
            tries: 0,
            ..state
        };
    }
    let basis = Basis { state: slot_ok.then_some(state), over };
    let view = View { state, files: &inputs.slots };
    let timeout = settings.timeout;

    // GRUB's order: quiet boot, then the slot's menu after a start not seen
    // through (an update's own try too, which Rescue's count leaves out),
    // then Windows, then Rescue chosen.
    let mut timing = Timing::quiet(timeout, inputs.shift_held);
    if !rescue_now && state.boot.is_some() {
        timing.trouble(timeout);
    }
    let mut entries = Vec::new();
    if !rescue_now {
        slot_entries(inputs, &view, slot_ok, &mut entries);
    }
    if inputs.windows {
        timing.windows();
        entries.push(entry(
            "windows",
            String::from(Fixed::WindowsBootManager.text()),
            Action::Windows,
        ));
    }
    if !rescue_now {
        entries.push(entry(
            "startup-trouble",
            words::startup_trouble(&view.name(state.default)),
            Action::Slot(run(state.default, Word::StartupTrouble, false, Write::Nothing)),
        ));
        entries.push(Entry {
            id: "troubleshooting",
            title: String::from(Fixed::Troubleshooting.text()),
            hotkey: None,
            item: Item::Submenu(troubleshooting(&view)),
        });
    }
    // The state's own record of the start is what counts: a start of the
    // update being tried is counted by its tries, not here.
    let unfinished = state.boot.is_some() && state.boot != state.trying;
    let mut starts = inputs.rescue_starts.unwrap_or(0);
    let mut rescue_count_write = None;
    if unfinished {
        starts = (starts + 1).min(AFTER);
        rescue_count_write = inputs.rescue_starts.map(|_| starts);
    }
    let mut rescue_chosen = false;
    if let Some(rescue) = &inputs.rescue {
        let version = rescue.image.about.version.as_deref();
        entries.push(entry("rescue", words::rescue(version), Action::Rescue));
        if rescue_now && rescue.memtest {
            entries.push(entry(
                "memory-test",
                String::from(Fixed::MemoryTest.text()),
                Action::Memtest(MemtestFrom::Rescue { old: rescue.old }),
            ));
        }
        rescue_chosen = rescue_now || starts == AFTER;
    }
    if inputs.firmware_settings {
        entries.push(entry(
            "uefi-settings",
            String::from(Fixed::FirmwareSettings.text()),
            Action::FirmwareSettings,
        ));
    }

    let mut default = match inputs.saved_entry {
        Some(SavedEntry::Windows) => entries.iter().position(|entry| entry.id == "windows"),
        _ => None,
    }
    .unwrap_or(0);
    let rescue_index = entries.iter().position(|entry| entry.id == "rescue");
    if rescue_chosen {
        timing.trouble(timeout);
        default = rescue_index.unwrap_or(default);
    }

    let mut notice = None;
    if rescue_chosen && !rescue_now {
        notice = Some(Notice::ThreeUnfinished);
    }
    let mut trouble = (slot_ok && state.boot.is_some() && !rescue_now)
        .then(|| trouble_screen(&entries, &view, starts.max(1), rescue_chosen));
    let mut once_clear = None;
    let mut once_windows = false;
    if let Some(once) = inputs.once {
        once_clear = once.choice.map(|_| once.serial);
    }
    if let Some(choice) = inputs.once.and_then(|once| once.choice) {
        let id = match choice {
            Choice::Previous => "dukovo-previous",
            Choice::Rescue => "rescue",
            Choice::Windows => "windows",
        };
        if let Some(index) = entries.iter().position(|entry| entry.id == id) {
            once_windows = choice == Choice::Windows;
            default = index;
            trouble = None;
            timing = Timing::quiet(timeout, inputs.shift_held);
        } else {
            notice = Some(Notice::OnceMissing(choice));
            timing.trouble(timeout);
        }
    }
    if rescue_now {
        notice = Some(Notice::NoSystem { rescue: rescue_index.is_some() });
        timing.menu = true;
        // Windows, offered here where GRUB's menu offered nothing but Rescue,
        // starts after its countdown; with neither, nothing starts by itself.
        if rescue_index.is_none() && !inputs.windows {
            timing.still();
        }
    }
    if missing {
        notice = Some(Notice::SettingsMissing);
        timing.trouble(timeout);
        default = rescue_index.unwrap_or(default);
        if let Some(trouble) = &mut trouble {
            trouble.default = trouble_default(&trouble.entries, true);
        }
    }

    let mut context = Context::new(inputs, settings, basis);
    context.once_windows = once_windows;
    Plan {
        entries,
        default,
        show: timing.show(),
        notice,
        trouble,
        rescue_count_write,
        once_clear,
        context,
    }
}

/// The Dukovo entry and the entries after it that `menu.cfg` shows before
/// Windows.
fn slot_entries(inputs: &Inputs<'_>, view: &View<'_>, slot_ok: bool, entries: &mut Vec<Entry>) {
    let state = view.state;
    let (usual_run, mut title) = usual(view);
    let trial = pending_trial(inputs, view, slot_ok);
    if let Some(trial) = &trial {
        title = words::changes_bisect(&view.name(trial.slot), trial.number);
    }
    entries.push(entry("dukovo", title, Action::Dukovo { run: usual_run, trial }));
    if state.trying.is_some() && state.tries != 0 {
        entries.push(entry(
            "dukovo-current",
            words::without_the_update(&view.name(state.default)),
            Action::Slot(run(state.default, Word::Usual, true, Write::Chose)),
        ));
    }
    if let Some(previous) = view.previous().filter(|&previous| view.whole(previous)) {
        entries.push(entry(
            "dukovo-previous",
            words::previous_version(&view.name(previous), view.date(previous)),
            Action::Slot(run(previous, Word::Usual, true, Write::Chose)),
        ));
    }
}

/// `menu.cfg`'s Troubleshooting list.
fn troubleshooting(view: &View<'_>) -> Vec<Entry> {
    let state = view.state;
    let default = state.default;
    let chose = |word, quiet| Action::Slot(run(default, word, quiet, Write::Chose));
    let mut list = vec![
        entry("full-messages", String::from(Fixed::FullMessages.text()), chose(Word::Usual, false)),
        entry("essentials", String::from(Fixed::Essentials.text()), chose(Word::Essentials, true)),
        entry("no-desktop", String::from(Fixed::NoDesktop.text()), chose(Word::NoDesktop, true)),
    ];
    let previous = view.previous();
    if let Some(previous) = previous.filter(|_| state.trying.is_none()) {
        let firmware = view.firmware(previous);
        if let Some(set) = firmware.filter(|&set| Some(set) != view.firmware(default)) {
            let action = Action::Slot(SlotRun {
                firmware_from: Some(previous),
                ..run(default, Word::FirmwareFrom(previous), true, Write::Chose)
            });
            list.push(entry("previous-firmware", words::start_previous_firmware(set), action));
        }
    }
    if let Some(previous) = previous.filter(|&previous| view.whole(previous)) {
        list.push(entry(
            "previous",
            words::start_previous_version(&view.name(previous)),
            Action::Slot(run(previous, Word::Usual, true, Write::Chose)),
        ));
    }
    if view.files(default).whole().is_some_and(|whole| whole.memtest) {
        list.push(entry(
            "memory-test",
            String::from(Fixed::MemoryTest.text()),
            Action::Memtest(MemtestFrom::Slot(default)),
        ));
    }
    list
}

/// The start-trouble screen: the plan's start, the version before, only the
/// essentials, Rescue, and the whole menu.
fn trouble_screen(entries: &[Entry], view: &View<'_>, starts: u8, rescue_chosen: bool) -> Trouble {
    let find = |id: &str| entries.iter().find(|entry| entry.id == id);
    let mut list = Vec::new();
    if let Some(usual) = find("dukovo") {
        list.push(Entry {
            id: "trouble-normal",
            title: String::from(Fixed::StartNormally.text()),
            hotkey: None,
            item: usual.item.clone(),
        });
    }
    if let (Some(previous), Some(slot)) = (find("dukovo-previous"), view.previous()) {
        list.push(Entry {
            id: "trouble-previous",
            title: words::go_back_to(&view.name(slot), view.date(slot)),
            hotkey: None,
            item: previous.item.clone(),
        });
    }
    if view.whole(view.state.default) {
        let action = Action::Slot(run(view.state.default, Word::Essentials, true, Write::Chose));
        list.push(entry(
            "trouble-essentials",
            String::from(Fixed::StartTroubleEssentials.text()),
            action,
        ));
    }
    if let Some(rescue) = find("rescue") {
        list.push(Entry {
            id: "trouble-rescue",
            title: String::from(Fixed::RescueRepair.text()),
            hotkey: None,
            item: rescue.item.clone(),
        });
    }
    list.push(Entry {
        id: "more-choices",
        title: String::from(Fixed::MoreChoices.text()),
        hotkey: None,
        item: Item::MoreChoices,
    });
    let default = trouble_default(&list, rescue_chosen);
    // Start normally goes back from an update that used up its tries.
    let line = match view.state.trying {
        Some(trying) if view.state.tries == 0 => match update_of(view, trying).0 {
            UpdateKind::Update => Fixed::UpdateSetAside,
            UpdateKind::FirmwareUpdate => Fixed::FirmwareUpdateSetAside,
        },
        _ => Fixed::NothingChanged,
    };
    Trouble { starts, entries: list, default, line }
}

/// The choice that starts when nobody answers: the usual start, or Rescue
/// when it is chosen.
fn trouble_default(list: &[Entry], rescue_chosen: bool) -> usize {
    let rescue = list.iter().position(|entry| entry.id == "trouble-rescue");
    rescue.filter(|_| rescue_chosen).unwrap_or(0)
}
