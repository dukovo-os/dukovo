// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Every sentence and title the boot manager shows or writes on a serial
//! port, in one place (ADR 0964).
//!
//! The screen, the serial ports' text menu and step 1c's speech all say what
//! this module says, so a word is changed here once. Sentences that never
//! change are [`Fixed`], [`Hint`] and the other enums; sentences that hold a
//! name, a version or a number are functions. The titles are `menu.cfg`'s,
//! `rescue.cfg`'s, `live.cfg.in`'s and `grub.cfg.in`'s word for word, with the
//! previous version's release date added.
//!
//! Speech says these sentences too, through the recordings of
//! [`crate::speech`] (design 4.2): it reads a sentence's words from the
//! vocabulary, so a title is changed here once. Where the written form uses
//! symbols or abbreviations that read badly aloud, this module also holds
//! the spoken one ([`Hint::spoken`], [`spoken_countdown`]), and the few
//! sentences only speech says ([`Spoken`], [`seconds_left`], [`place`]).
//! [`spoken_all`] lists them as [`all`] lists the screen's, for the
//! vocabulary's tests.
//!
//! A title that reads differently from what the boot test expects is
//! compared against this file first: `boot-manager-menu` and the `update-*`
//! cases match these words on the serial port.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use slots::once::Choice;

use crate::speech::vocabulary::REASONS;

/// What a system is called when its image names none, as `menu.cfg` names a
/// slot with no `slot.env`.
pub const DEFAULT_NAME: &str = "Dukovo Server";

/// How a sentence is written: with the screen's typography, or in ASCII for
/// a serial port, where each line is at most 80 columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// The screen's text, which may use `·` and arrows.
    Screen,
    /// The serial ports' text.
    Serial,
}

/// The line of keys under a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    /// The top level of the menu.
    Menu,
    /// The Troubleshooting list.
    Troubleshooting,
    /// The start-trouble screen.
    StartTrouble,
    /// The install stick's menu.
    Stick,
    /// The edit line.
    Edit,
}

impl Hint {
    /// The hint in `form`, without the countdown.
    #[must_use]
    pub const fn text(self, form: Form) -> &'static str {
        match (self, form) {
            (Hint::Menu, Form::Screen) => "↑ ↓ choose · Enter start · E edit",
            (Hint::Menu, Form::Serial) => "Up/Down choose, Enter start, Right more, e edit.",
            (Hint::Troubleshooting, Form::Screen) => "↑ ↓ choose · Enter start · Esc back",
            (Hint::Troubleshooting, Form::Serial) => "Up/Down choose, Enter start, Left back.",
            (Hint::StartTrouble, Form::Screen) => "↑ ↓ choose · Enter start",
            (Hint::StartTrouble, Form::Serial) => "Up/Down choose, Enter start.",
            (Hint::Stick, Form::Screen) => "↑ ↓ choose · Enter start · S, R or M start at once",
            (Hint::Stick, Form::Serial) => "Up/Down choose, Enter start, S, R or M start at once.",
            (Hint::Edit, Form::Screen) => "← → move · Enter start once · Esc back",
            (Hint::Edit, Form::Serial) => "Left/Right move, Enter start once, Esc back.",
        }
    }
}

impl Hint {
    /// The hint as it is said, with no countdown: the keys by name, which
    /// the arrows and the dots of [`Hint::text`] cannot be.
    #[must_use]
    pub const fn spoken(self) -> &'static str {
        match self {
            Hint::Menu => "Up and down choose. Enter starts. E edits.",
            Hint::Troubleshooting => "Up and down choose. Enter starts. Escape goes back.",
            Hint::StartTrouble => "Up and down choose. Enter starts.",
            Hint::Stick => "Up and down choose. Enter starts. S, R or M start at once.",
            Hint::Edit => "Left and right move. Enter starts once. Escape goes back.",
        }
    }
}

/// The countdown that follows a hint: "starts in 9 s", or, on the
/// start-trouble screen, where the default is the usual start, "starts
/// normally in 9 s".
#[must_use]
pub fn countdown(seconds: u32, normally: bool, form: Form) -> String {
    let how = if normally { "normally " } else { "" };
    match form {
        Form::Screen => format!(" · starts {how}in {seconds} s"),
        Form::Serial => format!(" Starts {how}in {seconds} s."),
    }
}

/// A number of seconds in words: "1 second", "10 seconds".
#[must_use]
pub fn seconds_left(seconds: u32) -> String {
    let unit = if seconds == 1 { "second" } else { "seconds" };
    format!("{seconds} {unit}")
}

/// The countdown as it is said: "Starts in 10 seconds.", or, where the
/// default is the usual start, "Starts normally in 10 seconds."
#[must_use]
pub fn spoken_countdown(seconds: u32, normally: bool) -> String {
    let how = if normally { "normally " } else { "" };
    format!("Starts {how}in {}.", seconds_left(seconds))
}

/// Where the chosen row is in its list, as it is said: "2 of 4".
#[must_use]
pub fn place(row: usize, of: usize) -> String {
    format!("{row} of {of}")
}

/// `said`, a hint or a note, with the countdown after it when one is
/// running: `seconds` is what it shows, and `normally` says the start is the
/// usual one.
#[must_use]
pub fn with_countdown(said: &str, seconds: Option<u32>, normally: bool, form: Form) -> String {
    let counting = seconds.map_or_else(String::new, |seconds| countdown(seconds, normally, form));
    format!("{said}{counting}")
}

/// A sentence or title that holds no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixed {
    /// The serial menu's heading.
    SerialHeading,
    /// The submenu's title, `menu.cfg`'s.
    Troubleshooting,
    /// `menu.cfg`'s first Troubleshooting entry.
    FullMessages,
    /// `menu.cfg`'s Troubleshooting entry for the essentials.
    Essentials,
    /// `menu.cfg`'s Troubleshooting entry for no desktop.
    NoDesktop,
    /// The memory test's entry, on every menu that has it.
    MemoryTest,
    /// The entry that starts Windows.
    WindowsBootManager,
    /// The entry that restarts into the firmware's settings.
    FirmwareSettings,
    /// The install stick's last entry.
    BootFromFirstDisk,
    /// The start-trouble screen's first choice.
    StartNormally,
    /// The start-trouble screen's essentials choice.
    StartTroubleEssentials,
    /// The start-trouble screen's Rescue choice.
    RescueRepair,
    /// The start-trouble screen's last choice, which shows the whole menu.
    MoreChoices,
    /// The could-not-start screen's second choice.
    ShowTheMenu,
    /// The line under the start-trouble screen's title.
    NothingChanged,
    /// The line in its place when the update being tried used up its tries.
    UpdateSetAside,
    /// The line in its place when a firmware update used up its tries.
    FirmwareUpdateSetAside,
    /// The edit screen's heading.
    StartOptions,
    /// The install stick's heading, beside "Dukovo" on the screen.
    InstallStick,
    /// What the edit screen says when the image has no flags of its own.
    NoReleaseFlags,
    /// What `e` answers while Secure Boot is on.
    SecureBootNote,
    /// `installed.cfg.in`'s second sentence for a machine with no system.
    NoSystemAdvice,
    /// `rescue.cfg`'s sentence when no system can start.
    RescueStartsNoSystem,
    /// `rescue.cfg`'s sentence after three starts that were not seen through.
    RescueStartsAfterThree,
    /// The notice when `start.env` is missing or broken.
    SettingsMissing,
    /// `live.cfg.in`'s sentence when no other disk has a boot manager.
    NoOtherDisk,
    /// The could-not-start screen's line when it cannot say more.
    NoReason,
    /// The note when a choice of `reboot --into` cannot be cleared, so it
    /// is not taken.
    OnceNotCleared,
    /// The could-not-start line for a startup image whose stub's SBAT
    /// generation is below the machine's level.
    StubRevoked,
    /// The could-not-start line for a startup image whose `.sbat` cannot be
    /// read while Secure Boot is on.
    StubSbatUnreadable,
    /// The could-not-start line for an image the firmware refused under
    /// Secure Boot, whichever status it gave.
    SecureBootRefused,
}

impl Fixed {
    /// Every sentence, for the screen's letters (`all`).
    pub const ALL: [Fixed; 31] = [
        Fixed::SerialHeading,
        Fixed::Troubleshooting,
        Fixed::FullMessages,
        Fixed::Essentials,
        Fixed::NoDesktop,
        Fixed::MemoryTest,
        Fixed::WindowsBootManager,
        Fixed::FirmwareSettings,
        Fixed::BootFromFirstDisk,
        Fixed::StartNormally,
        Fixed::StartTroubleEssentials,
        Fixed::RescueRepair,
        Fixed::MoreChoices,
        Fixed::ShowTheMenu,
        Fixed::NothingChanged,
        Fixed::UpdateSetAside,
        Fixed::FirmwareUpdateSetAside,
        Fixed::StartOptions,
        Fixed::InstallStick,
        Fixed::NoReleaseFlags,
        Fixed::SecureBootNote,
        Fixed::NoSystemAdvice,
        Fixed::RescueStartsNoSystem,
        Fixed::RescueStartsAfterThree,
        Fixed::SettingsMissing,
        Fixed::NoOtherDisk,
        Fixed::NoReason,
        Fixed::OnceNotCleared,
        Fixed::StubRevoked,
        Fixed::StubSbatUnreadable,
        Fixed::SecureBootRefused,
    ];

    /// The words.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Fixed::SerialHeading => "Dukovo start menu",
            Fixed::Troubleshooting => "Troubleshooting",
            Fixed::FullMessages => "Start with all of the kernel's messages",
            Fixed::Essentials => "Start only the essentials (no added apps or services)",
            Fixed::NoDesktop => "Start without the desktop (text consoles only)",
            Fixed::MemoryTest => "Test the memory (memtest86+)",
            Fixed::WindowsBootManager => "Windows Boot Manager",
            Fixed::FirmwareSettings => "UEFI firmware settings",
            Fixed::BootFromFirstDisk => "Boot from first disk",
            Fixed::StartNormally => "Start normally",
            Fixed::StartTroubleEssentials => "Start only the essentials",
            Fixed::RescueRepair => "Rescue: repair, restore or reinstall",
            Fixed::MoreChoices => "More choices",
            Fixed::ShowTheMenu => "Show the menu",
            Fixed::NothingChanged => "Nothing has been changed. Pick what to try:",
            Fixed::UpdateSetAside => {
                "The update did not finish starting, so Start normally goes back to the version \
                 before it. Pick what to try:"
            }
            Fixed::FirmwareUpdateSetAside => {
                "The firmware update did not finish starting, so Start normally goes back to the \
                 firmware before it. Pick what to try:"
            }
            Fixed::StartOptions => "Start options",
            Fixed::InstallStick => "Install stick",
            Fixed::NoReleaseFlags => "release flags: none",
            Fixed::SecureBootNote => "Start options cannot be changed while Secure Boot is on",
            Fixed::NoSystemAdvice => {
                "Check that its disk is connected, or start Rescue or Try Dukovo from an install \
                 stick."
            }
            Fixed::RescueStartsNoSystem => "Rescue starts, to repair the system or copy data off.",
            Fixed::RescueStartsAfterThree => {
                "Dukovo did not finish starting three times in a row: Rescue starts, to repair it."
            }
            Fixed::SettingsMissing => {
                "This computer's start settings are missing: Repair startup on an install stick \
                 puts them back"
            }
            Fixed::NoOtherDisk => {
                "No disk but the stick has an EFI system partition with EFI/BOOT/BOOTX64.EFI."
            }
            Fixed::NoReason => "The firmware gave no reason.",
            Fixed::OnceNotCleared => {
                "The start chosen by reboot --into is not taken: it could not be cleared."
            }
            Fixed::StubRevoked => "revoked: this version's startup image has a known flaw",
            Fixed::StubSbatUnreadable => {
                "refused: this startup image's .sbat section cannot be read, which Secure Boot \
                 needs"
            }
            Fixed::SecureBootRefused => {
                "refused by Secure Boot: its signature is not one this computer trusts, or the \
                 file was changed"
            }
        }
    }
}

/// A sentence that only speech says: the screens have no words for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spoken {
    /// Ctrl+Alt+S turned speech on.
    SpeechOn,
    /// Ctrl+Alt+S turned speech off.
    SpeechOff,
    /// Speech was turned on on an installed system, and stays on at each
    /// start.
    SpeechStays,
    /// The name of the installed system's menu, when it appears.
    BootMenu,
    /// The name of the start-trouble screen, when it appears.
    StartupTrouble,
    /// The edit line has opened.
    EditLine,
    /// The start the person chose is about to begin.
    Starting,
}

impl Spoken {
    /// Every sentence, for [`spoken_all`].
    pub const ALL: [Spoken; 7] = [
        Spoken::SpeechOn,
        Spoken::SpeechOff,
        Spoken::SpeechStays,
        Spoken::BootMenu,
        Spoken::StartupTrouble,
        Spoken::EditLine,
        Spoken::Starting,
    ];

    /// The words.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Spoken::SpeechOn => "Speech on.",
            Spoken::SpeechOff => "Speech off.",
            Spoken::SpeechStays => "Speech stays on at each start.",
            Spoken::BootMenu => "Boot menu",
            Spoken::StartupTrouble => "Startup trouble",
            Spoken::EditLine => "Edit line",
            Spoken::Starting => "Starting",
        }
    }
}

/// The line below the menu when the sound card stopped answering while
/// speech was on (design 1.2 step 1c, 3.3). Speech cannot say it, so it
/// has no recording and is not in [`all`].
pub const SPEECH_STOPPED: &str = "Speech stopped: the sound card did not answer.";

/// The line below the menu when speech was asked for and cannot play,
/// with the reason: no sound card that plays, or no speech file of this
/// boot manager. Not in [`all`], as [`SPEECH_STOPPED`].
#[must_use]
pub fn no_speech(reason: &str) -> String {
    format!("Speech cannot play: {reason}.")
}

/// The line below the menu that names the codec speech plays through
/// (vendor and device), which a lab run looks for in the serial log. Not
/// in [`all`]: it is not said.
#[must_use]
pub fn speech_plays(codec: &str) -> String {
    format!("speech: playing through {codec}")
}

/// `installed.cfg.in`'s first sentence for a machine whose root is not found.
#[must_use]
pub fn no_system(root: &str) -> String {
    format!("Dukovo cannot find its system on the root {root}.")
}

/// The start-trouble screen's title: the last start, or the last few, did
/// not finish.
#[must_use]
pub fn did_not_finish(starts: u8) -> String {
    if starts <= 1 {
        String::from("Dukovo did not finish starting last time")
    } else {
        format!("Dukovo did not finish starting the last {starts} times")
    }
}

/// The line shown when the start one `reboot --into` asked for is not here.
#[must_use]
pub const fn not_here(wanted: Choice) -> &'static str {
    match wanted {
        Choice::Previous => "There is no previous version to start, so the menu shows.",
        Choice::Rescue => "Rescue is not on this computer, so the menu shows.",
        Choice::Windows => "Windows is not on this computer, so the menu shows.",
    }
}

/// A system's name and version as `menu.cfg` writes them: "Dukovo Server
/// 1.2.1", or the name alone for an image with no version.
#[must_use]
pub fn system_name(name: Option<&str>, version: Option<&str>) -> String {
    let name = name.unwrap_or(DEFAULT_NAME);
    match version {
        Some(version) if !version.is_empty() => format!("{name} {version}"),
        _ => String::from(name),
    }
}

/// What an update being tried is called in a title: a firmware update is an
/// update of the same version that names another firmware set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateKind {
    /// A new release.
    Update,
    /// The same release with another firmware set (ADR 0468).
    FirmwareUpdate,
}

impl UpdateKind {
    const fn text(self) -> &'static str {
        match self {
            UpdateKind::Update => "update",
            UpdateKind::FirmwareUpdate => "firmware update",
        }
    }
}

/// The title of the slot being tried while it has tries left: "Dukovo Server
/// 1.2.1 (update, first try)", where `tries` is 3, 2 or 1 tries left.
#[must_use]
pub fn update_try(name: &str, kind: UpdateKind, tries: u8) -> String {
    let which = match tries {
        3 => "first try",
        2 => "second try",
        _ => "last try",
    };
    format!("{name} ({}, {which})", kind.text())
}

/// The default's title after the update ran out of tries or was given up:
/// "Dukovo Server 1.2.0 (the update to 1.2.1 failed)". `to` is what the
/// update would have made the system, if known.
#[must_use]
pub fn update_failed(name: &str, kind: UpdateKind, to: Option<&str>) -> String {
    match to {
        Some(to) if !to.is_empty() => format!("{name} (the {} to {to} failed)", kind.text()),
        _ => format!("{name} (the {} failed)", kind.text()),
    }
}

/// The title of a try of changes bisect (ADR 0475).
#[must_use]
pub fn changes_bisect(name: &str, number: u8) -> String {
    format!("{name} (changes bisect, try {number})")
}

/// The entry that starts the default while an update is tried.
#[must_use]
pub fn without_the_update(name: &str) -> String {
    format!("{name} (without the update)")
}

/// The entry for the version before the default: "Dukovo 1.2.0, previous
/// version (Dec 20)". An image that names no date gets `menu.cfg`'s title,
/// "Dukovo Server 1.2.0 (previous version)".
#[must_use]
pub fn previous_version(name: &str, date: Option<&str>) -> String {
    match date.and_then(short_date) {
        Some(date) => format!("{name}, previous version ({date})"),
        None => format!("{name} (previous version)"),
    }
}

/// The start-trouble screen's choice that goes back a version: "Go back to
/// the previous version (Dukovo 1.2.0, Dec 20)".
#[must_use]
pub fn go_back_to(name: &str, date: Option<&str>) -> String {
    match date.and_then(short_date) {
        Some(date) => format!("Go back to the previous version ({name}, {date})"),
        None => format!("Go back to the previous version ({name})"),
    }
}

/// The Troubleshooting entry for the previous version.
#[must_use]
pub fn start_previous_version(name: &str) -> String {
    format!("Start the previous version, {name}")
}

/// The Troubleshooting entry for the previous version's firmware set.
#[must_use]
pub fn start_previous_firmware(set: &str) -> String {
    format!("Start with the previous firmware, {set}")
}

/// The entry for a lost administrator's password (ADR 0253).
#[must_use]
pub fn startup_trouble(name: &str) -> String {
    format!("{name}: startup trouble")
}

/// Rescue's entry, with the release it belongs to when it names one.
#[must_use]
pub fn rescue(version: Option<&str>) -> String {
    match version {
        Some(version) if !version.is_empty() => format!("Rescue (Dukovo {version})"),
        _ => String::from("Rescue"),
    }
}

/// A title of the install stick's menu: `kind` is the entry's own words, and
/// `version` the stick's release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickEntry {
    /// Install the Desktop edition (ADR 1063).
    InstallDesktop,
    /// Install the Server edition.
    InstallServer,
    /// Install with the screen reader speaking.
    InstallWithSpeech,
    /// Put the boot manager back on an installed Dukovo.
    RepairStartup,
    /// A live console, installing nothing.
    Try,
    /// Install on a serial port.
    InstallSerial,
}

/// The install stick's title for `entry`: "Install Dukovo Desktop 1.2.1".
#[must_use]
pub fn stick_title(entry: StickEntry, version: Option<&str>) -> String {
    let release = match version {
        Some(version) if !version.is_empty() => format!(" {version}"),
        _ => String::new(),
    };
    match entry {
        StickEntry::InstallDesktop => format!("Install Dukovo Desktop{release}"),
        StickEntry::InstallServer => format!("Install Dukovo Server{release}"),
        StickEntry::InstallWithSpeech => format!("Install Dukovo{release} with speech"),
        StickEntry::RepairStartup => String::from("Repair startup of an installed Dukovo"),
        StickEntry::Try => format!("Try Dukovo{release} (live console)"),
        StickEntry::InstallSerial => format!("Install Dukovo{release} (serial console)"),
    }
}

/// The boot test image's first entry: "Dukovo Server 1.2.1 (Radix)".
#[must_use]
pub fn tests_title(name: &str) -> String {
    format!("{name} (Radix)")
}

/// The edit screen's line under its heading.
#[must_use]
pub fn edit_subtitle(title: &str) -> String {
    format!("{title}, for this start only. Nothing is saved.")
}

/// The could-not-start screen's title.
#[must_use]
pub fn could_not_start(title: &str) -> String {
    format!("{title} could not start")
}

/// The could-not-start screen's first choice.
#[must_use]
pub fn start_now(title: &str) -> String {
    format!("Start {title} now")
}

/// The could-not-start screen's line that says what starts next and when:
/// "Dukovo 1.2.0, the previous version, starts in 10 s."
#[must_use]
pub fn next_starts_in(title: &str, previous: bool, seconds: u32) -> String {
    if previous {
        format!("{title}, the previous version, starts in {seconds} s.")
    } else {
        format!("{title} starts in {seconds} s.")
    }
}

/// Every sentence the screen can show, with the fixed parts of those that
/// hold a name or a number, so that `ob` draws the letters they need and
/// says which sentence a letter the font lacks is in. Names and numbers are
/// samples; a character of a real name that the letters lack is shown as `?`.
#[must_use]
pub fn all() -> Vec<String> {
    let mut sentences: Vec<String> =
        Fixed::ALL.iter().map(|fixed| String::from(fixed.text())).collect();
    let hints = [Hint::Menu, Hint::Troubleshooting, Hint::StartTrouble, Hint::Stick, Hint::Edit];
    for hint in hints {
        for normally in [false, true] {
            sentences.push(with_countdown(
                hint.text(Form::Screen),
                Some(10),
                normally,
                Form::Screen,
            ));
        }
    }
    let (name, date, version) = ("Dukovo Server 1.2.1", Some("2026-12-20"), Some("1.2.1"));
    sentences.extend([
        no_system("0d6b1f1a-8e7c-4a0e-9d59-0f6f2f3b7a11"),
        did_not_finish(1),
        did_not_finish(3),
        String::from(not_here(Choice::Previous)),
        String::from(not_here(Choice::Rescue)),
        String::from(not_here(Choice::Windows)),
        system_name(None, version),
        system_name(None, Some("1.0.0-alpha.1")),
        system_name(None, Some("1.1.0-beta.2")),
        previous_version(name, date),
        previous_version(name, None),
        go_back_to(name, date),
        go_back_to(name, None),
        start_previous_version(name),
        start_previous_firmware("2026-11"),
        startup_trouble(name),
        rescue(version),
        rescue(None),
        tests_title(name),
        edit_subtitle(name),
        could_not_start(name),
        start_now(name),
        next_starts_in(name, true, 10),
        next_starts_in(name, false, 10),
        changes_bisect(name, 1),
        without_the_update(name),
        // What the look itself draws: the submenu's mark, the cut of a line
        // that is too long, and the mark of a letter it does not have.
        String::from("\u{203a}\u{2026}?"),
    ]);
    for kind in [UpdateKind::Update, UpdateKind::FirmwareUpdate] {
        sentences.extend([
            update_try(name, kind, 3),
            update_try(name, kind, 2),
            update_try(name, kind, 1),
            update_failed(name, kind, Some("1.2.2")),
            update_failed(name, kind, None),
        ]);
    }
    let stick = [
        StickEntry::InstallDesktop,
        StickEntry::InstallServer,
        StickEntry::InstallWithSpeech,
        StickEntry::RepairStartup,
        StickEntry::Try,
        StickEntry::InstallSerial,
    ];
    sentences.extend(stick.map(|entry| stick_title(entry, version)));
    sentences
}

/// Every sentence the boot manager says that the screen does not show
/// word for word, with sample values as [`all`] has, and a could-not-start
/// sentence with each reason the firmware can give. The screen's own
/// sentences, which speech reads as they are, are in [`all`].
#[must_use]
pub fn spoken_all() -> Vec<String> {
    let mut sentences: Vec<String> =
        Spoken::ALL.iter().map(|spoken| String::from(spoken.text())).collect();
    let hints = [Hint::Menu, Hint::Troubleshooting, Hint::StartTrouble, Hint::Stick, Hint::Edit];
    sentences.extend(hints.map(|hint| String::from(hint.spoken())));
    sentences.extend([
        spoken_countdown(10, false),
        spoken_countdown(10, true),
        spoken_countdown(1, false),
        seconds_left(5),
        seconds_left(1),
        place(2, 4),
        place(10, 12),
    ]);
    let stopped = could_not_start("Dukovo Server 1.2.1");
    sentences.extend(REASONS.iter().map(|reason| format!("{stopped}. {reason}")));
    sentences
}

/// A release date, `YYYY-MM-DD`, as the menu shows it: "Dec 20".
fn short_date(date: &str) -> Option<String> {
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = date.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return None;
    }
    if !year.bytes().chain(month.bytes()).chain(day.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let month = MONTHS.get(usize::from(month.parse::<u8>().ok()?).checked_sub(1)?)?;
    let day = day.parse::<u8>().ok().filter(|day| (1..=31).contains(day))?;
    Some(format!("{month} {day}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_shown_short() {
        assert_eq!(short_date("2026-12-20").as_deref(), Some("Dec 20"));
        assert_eq!(short_date("2026-01-05").as_deref(), Some("Jan 5"));
        for odd in ["", "2026-12", "2026-13-01", "2026-00-01", "2026-12-32", "26-12-20", "x"] {
            assert_eq!(short_date(odd), None, "{odd}");
        }
    }

    #[test]
    fn every_fixed_sentence_is_in_the_screens_list() {
        // The match fails to compile when a sentence is added and not
        // listed in `Fixed::ALL`.
        fn listed(fixed: Fixed) -> bool {
            match fixed {
                Fixed::SerialHeading
                | Fixed::Troubleshooting
                | Fixed::FullMessages
                | Fixed::Essentials
                | Fixed::NoDesktop
                | Fixed::MemoryTest
                | Fixed::WindowsBootManager
                | Fixed::FirmwareSettings
                | Fixed::BootFromFirstDisk
                | Fixed::StartNormally
                | Fixed::StartTroubleEssentials
                | Fixed::RescueRepair
                | Fixed::MoreChoices
                | Fixed::ShowTheMenu
                | Fixed::NothingChanged
                | Fixed::UpdateSetAside
                | Fixed::FirmwareUpdateSetAside
                | Fixed::StartOptions
                | Fixed::InstallStick
                | Fixed::NoReleaseFlags
                | Fixed::SecureBootNote
                | Fixed::NoSystemAdvice
                | Fixed::RescueStartsNoSystem
                | Fixed::RescueStartsAfterThree
                | Fixed::SettingsMissing
                | Fixed::NoOtherDisk
                | Fixed::NoReason
                | Fixed::OnceNotCleared
                | Fixed::StubRevoked
                | Fixed::StubSbatUnreadable
                | Fixed::SecureBootRefused => Fixed::ALL.contains(&fixed),
            }
        }
        let sentences = all();
        for fixed in Fixed::ALL {
            assert!(listed(fixed), "{fixed:?} is not in Fixed::ALL");
            assert!(sentences.iter().any(|said| said == fixed.text()), "{fixed:?}");
        }
    }

    #[test]
    fn the_list_has_each_hint_with_its_countdown_and_each_function_s_sentences() {
        let sentences = all();
        let has = |text: &str| sentences.iter().any(|said| said == text);
        assert!(has(
            "\u{2191} \u{2193} choose \u{b7} Enter start \u{b7} E edit \u{b7} starts in 10 s"
        ));
        assert!(has("\u{2191} \u{2193} choose \u{b7} Enter start \u{b7} starts normally in 10 s"));
        assert!(has("Dukovo Server 1.2.1 could not start"));
        assert!(has("Go back to the previous version (Dukovo Server 1.2.1, Dec 20)"));
        assert!(has("Install Dukovo 1.2.1 with speech"));
        assert!(has("Dukovo Server 1.2.1 (firmware update, last try)"));
        assert!(has("Dukovo did not finish starting the last 3 times"));
        let letters: String = sentences.concat();
        for shown in ['\u{2192}', '\u{2190}', '\u{203a}', '\u{2026}', '?'] {
            assert!(letters.contains(shown), "{shown}");
        }
    }

    #[test]
    fn a_countdown_follows_a_hint_or_a_note_only_while_it_runs() {
        assert_eq!(with_countdown("Pick", Some(3), false, Form::Serial), "Pick Starts in 3 s.");
        assert_eq!(with_countdown("Pick", None, true, Form::Screen), "Pick");
        assert_eq!(
            with_countdown("Pick", Some(9), true, Form::Screen),
            "Pick \u{b7} starts normally in 9 s"
        );
    }

    #[test]
    fn every_serial_hint_fits_a_line_with_its_countdown() {
        let hints =
            [Hint::Menu, Hint::Troubleshooting, Hint::StartTrouble, Hint::Stick, Hint::Edit];
        for hint in hints {
            let line =
                format!("  {}{}", hint.text(Form::Serial), countdown(10, true, Form::Serial));
            assert!(line.is_ascii() && line.len() <= 80, "{line}");
        }
    }
}
