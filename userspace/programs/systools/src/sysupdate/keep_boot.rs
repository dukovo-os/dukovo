// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot manager kept current, and the move from GRUB (design 1.2 step
//! 1a, 3.7.3 and 3.8; ADR 0963). Once a start of the release that runs is
//! seen through, the health check calls [`follow`] before it asks for
//! Rescue to be written ([`super::keep_rescue`]), and [`follow`] does what
//! the machine needs of the boot manager:
//!
//! - started by the boot manager, it replaces `EFI/Dukovo/boot.efi` and
//!   then `EFI/BOOT/BOOTX64.EFI` with the running release's `boot.efi`
//!   where they differ: the new file is written beside the old, read back,
//!   the old removed and the new renamed, so one of the two paths is whole
//!   at every moment and the firmware has both ([`replace`]), with the
//!   release's voice written before them and the voices of other boot
//!   managers removed after them ([`super::speech_file`]);
//! - started by GRUB on a UEFI machine whose slots all hold a startup
//!   image, it makes the move, in the five steps of the design
//!   ([`write_everything`], [`try_once`], [`keep_it`], [`give_up`],
//!   [`without_variables`]), with its state in [`MOVE`].
//!
//! Where the firmware starts only programs the owner's own Secure Boot key
//! signed ([`own::holds_for_signature`]), a boot manager that differs from
//! the release's by more than signatures is not written: [`follow`] notes
//! that a newer one waits ([`super::held`]), says so, and sends one
//! notification for each release, and the move from GRUB does not begin.
//! `secureboot sign` then calls [`put_signed`], which signs the release's
//! boot manager and writes it as [`follow`] would have. A file that
//! differs from the release's only by signatures added to it is the
//! release's ([`own::signed_alike`]) and is never written again for them.
//!
//! The steps work on [`Partition`]s and [`Variables`], so the tests give
//! them a partition in memory and variables in memory, with and without
//! the ability to write them. When a machine will not move, `boot-setup
//! status` says where the move is, and this module's lines in `log
//! sysupdate` say what each step did.

use std::path::Path;
use std::time::Duration;

use radix_abi::Status;
use slots::Slot;

use super::esp_slot::{self, Disk, Listed, Partition, Prepared};
use super::held;
use super::place::{self, Root};
use super::speech_file::{self, Voice};
use super::stage;
use crate::boot_setup::{self, ENTRY_LABEL, ENTRY_LOADER, Settings};
use crate::efiboot::{self, Firmware, Variables};
use crate::secureboot::own;
use crate::util::{self, Fail};

/// Where the move's state is kept.
pub const MOVE: &str = "/system/state/boot/move";

/// The folder of the boot manager of the release that runs, and its voice.
const RELEASE_DIR: &str = "/system/boot/dukovo";

/// The boot manager of the release that runs.
const RELEASE_MANAGER: &str = "/system/boot/dukovo/boot.efi";

/// The boot manager's file on a partition, which the firmware's "Dukovo"
/// entry starts.
pub const MANAGER: &str = "EFI/Dukovo/boot.efi";

/// Where a new copy of it is written before it takes the name.
const MANAGER_NEW: &str = "EFI/Dukovo/boot.new";

/// The firmware's fallback path, where GRUB is until the move is kept.
pub const FALLBACK: &str = "EFI/BOOT/BOOTX64.EFI";

/// Where a new copy of it is written.
const FALLBACK_NEW: &str = "EFI/BOOT/BOOTX64.NEW";

/// Made when this start set the move's one start through `BootNext`, in
/// this start's notes, which go with it: a second health check of the
/// same start (`sysupdate health` run by hand) must not take the try for
/// a start GRUB saw through.
const TRIED_THIS_START: &str = "/system/live/sysupdate/boot-move-tried";

/// How long the health check waits for a stage that holds the lock.
const LOCK_WAIT: Duration = Duration::from_secs(60);

/// Where the move from GRUB is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Not begun.
    None,
    /// The boot manager of `version` is set to start once, through
    /// `BootNext`, as the firmware entry `entry` if there is one.
    Tried { version: String, entry: Option<u16> },
    /// The boot manager is the default.
    Done { version: String },
    /// A start seen through by GRUB after the try: the boot manager did
    /// not start on this computer, and the move waits for a newer one.
    GaveUp { version: String },
}

impl Move {
    /// What the state file `text` says; a file that says nothing sensible
    /// is no move.
    #[must_use]
    pub fn parse(text: &str) -> Move {
        let value = |key: &str| {
            text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(" = ")).map(str::trim)
        };
        let Some(version) = value("version").map(str::to_string) else { return Move::None };
        match value("state") {
            Some("tried") => Move::Tried {
                version,
                entry: value("entry").and_then(|n| u16::from_str_radix(n, 16).ok()),
            },
            Some("done") => Move::Done { version },
            Some("gave-up") => Move::GaveUp { version },
            _ => Move::None,
        }
    }

    /// The state file's text.
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Move::None => String::new(),
            Move::Tried { version, entry } => {
                let entry = entry.map_or_else(String::new, |n| format!("entry = {n:04X}\n"));
                format!("state = tried\nversion = {version}\n{entry}")
            }
            Move::Done { version } => format!("state = done\nversion = {version}\n"),
            Move::GaveUp { version } => format!("state = gave-up\nversion = {version}\n"),
        }
    }

    /// The state kept in [`MOVE`].
    #[must_use]
    pub fn read() -> Move {
        Move::parse(&std::fs::read_to_string(MOVE).unwrap_or_default())
    }

    /// Keeps the state in [`MOVE`].
    fn write(&self) -> Result<(), Fail> {
        let path = Path::new(MOVE);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|err| util::failed(&folder.display(), err))?;
        }
        util::replace_whole(path, &self.text(), 0o644).map_err(|err| util::failed(&MOVE, err))
    }
}

/// Replaces the file `path` of `partition` with `bytes` where it differs
/// by more than signatures added to it ([`own::signed_alike`]): writes
/// `temp` beside it, reads that back, removes `path` and renames `temp` to
/// its name. A cut leaves `path` whole, or gone with `temp` whole, which
/// the next call finishes.
///
/// # Errors
///
/// What failed, with the partition and the path.
pub fn replace(
    partition: &mut dyn Partition,
    path: &str,
    temp: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let name = partition.name().to_string();
    let failed = |at: &str, why: String| format!("{name}: {at}: {why}");
    let held = partition.read(path, own::PROGRAM_MOST).map_err(|why| failed(path, why))?;
    if held.is_some_and(|held| own::signed_alike(&held, bytes)) {
        return Ok(());
    }
    boot_setup::write_checked(partition, temp, bytes)?;
    partition.remove_file(path).map_err(|why| failed(path, why))?;
    let to = path.rsplit('/').next().unwrap_or(path);
    partition.rename(temp, to).map_err(|why| failed(temp, why))
}

/// Replaces the boot manager of each partition: the release's `voice`
/// first, then `boot.efi` and, when `fallback`, the firmware's fallback
/// path, and last the voices of other boot managers are removed. A
/// partition where a write failed keeps its old voices, which an older boot
/// manager there still reads.
fn keep(
    partitions: &mut [Box<dyn Partition>],
    manager: &[u8],
    voice: Option<&Voice>,
    fallback: bool,
) -> Result<(), String> {
    let mut problems = Vec::new();
    for partition in partitions {
        let partition = partition.as_mut();
        if let Err(why) = keep_on(partition, manager, voice, fallback) {
            problems.push(why);
        }
    }
    if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
}

/// [`keep`] on one partition.
fn keep_on(
    partition: &mut dyn Partition,
    manager: &[u8],
    voice: Option<&Voice>,
    fallback: bool,
) -> Result<(), String> {
    if let Some((name, bytes)) = voice {
        speech_file::put(partition, name, bytes)?;
    }
    let mut paths = vec![(MANAGER, MANAGER_NEW)];
    if fallback {
        paths.push((FALLBACK, FALLBACK_NEW));
    }
    for (path, temp) in paths {
        replace(partition, path, temp, manager)?;
    }
    if let Some((name, _)) = voice {
        speech_file::forget_others(partition, name);
    }
    Ok(())
}

/// Reads one slot's startup files, checked.
pub(crate) type SlotFiles = Box<dyn Fn(Slot) -> Result<Vec<Prepared>, String>>;

/// What the move writes, read from the system.
pub(crate) struct Everything {
    /// Each slot that has a startup image.
    pub slots: Vec<Slot>,
    /// Reads a slot's files. Step 1 holds one slot's files at a time: a
    /// slot's kernel alone is about 15 MiB, and the health check's memory
    /// is limited (`sysupdate.toml`).
    pub files: SlotFiles,
    /// The start settings.
    pub settings: Settings,
}

/// Step 1: writes everything that starts nothing: both slots' folders,
/// `start.env` (with the speech each partition has now), the release's
/// `voice` and `EFI/Dukovo/boot.efi` (`manager`), on every partition, each
/// read back, and then removes the voices of other boot managers. GRUB
/// stays at the fallback path, so a slot whose files fail their check
/// stops the step with nothing started from what was written before it.
pub(crate) fn write_everything(
    partitions: &mut [Box<dyn Partition>],
    everything: &Everything,
    manager: &[u8],
    voice: Option<&Voice>,
) -> Result<(), String> {
    for &slot in &everything.slots {
        let files = (everything.files)(slot)?;
        for partition in partitions.iter_mut() {
            esp_slot::put_on(partition.as_mut(), slot, &files).map_err(|why| why.message)?;
        }
    }
    for partition in partitions {
        let partition = partition.as_mut();
        let speech = boot_setup::speech_on(partition);
        boot_setup::put_settings(partition, &Settings { speech, ..everything.settings.clone() })?;
        boot_setup::put_manager_file(partition, manager, voice)?;
        if let Some((name, _)) = voice {
            speech_file::forget_others(partition, name);
        }
    }
    Ok(())
}

/// Step 2: adds the firmware entry "Dukovo" for `path`, in no order yet,
/// and sets `BootNext` to it: the next start alone goes through the boot
/// manager. If the firmware's variables cannot be written, what was added
/// is taken away and the reason is the error, for step 5.
pub(crate) fn try_once(variables: &mut dyn Variables, path: Vec<u8>) -> Result<u16, String> {
    let number = entry_for(variables, path).map_err(|status| efiboot::refused(status).message)?;
    if let Err(status) = efiboot::start_next(variables, number) {
        let _ = efiboot::delete_entry(variables, number);
        return Err(efiboot::refused(status).message);
    }
    Ok(number)
}

/// The firmware's entry "Dukovo" for the device path `path`, which is made
/// if there is none.
pub(crate) fn entry_for(variables: &mut dyn Variables, path: Vec<u8>) -> Result<u16, Status> {
    let found = efiboot::entries(variables)?
        .into_iter()
        .find(|entry| entry.description == ENTRY_LABEL && entry.device_path == path);
    match found {
        Some(entry) => Ok(entry.number),
        None => efiboot::add_entry(variables, ENTRY_LABEL, path),
    }
}

/// Step 3: at the next start seen through with the boot manager, puts the
/// entry first in `BootOrder`, and then replaces the fallback path's GRUB
/// with the boot manager.
pub(crate) fn keep_it(
    partitions: &mut [Box<dyn Partition>],
    variables: &mut dyn Variables,
    number: u16,
    manager: &[u8],
    voice: Option<&Voice>,
) -> Result<(), String> {
    put_first_alone(variables, number).map_err(|status| efiboot::refused(status).message)?;
    keep(partitions, manager, voice, true)
}

/// Puts the entry `number` first in `BootOrder` and deletes the firmware's
/// other entries named "Dukovo", as an install always did: an earlier
/// install's, or the one that started GRUB's fallback path before the
/// move, which would show twice in the firmware's menu.
pub(crate) fn put_first_alone(variables: &mut dyn Variables, number: u16) -> Result<(), Status> {
    efiboot::put_first(variables, number)?;
    for entry in efiboot::entries(variables)? {
        if entry.number != number && entry.description == ENTRY_LABEL {
            efiboot::delete_entry(variables, entry.number)?;
        }
    }
    Ok(())
}

/// Step 4: a start seen through by GRUB after the try: takes the unused
/// entry away.
pub(crate) fn give_up(variables: &mut dyn Variables, number: Option<u16>) -> Result<(), String> {
    match number {
        Some(number) => efiboot::delete_entry(variables, number)
            .map_err(|status| efiboot::refused(status).message),
        None => Ok(()),
    }
}

/// Step 5: with no firmware variables to write, the fallback path takes
/// the boot manager at once, after step 1's files were read back.
pub(crate) fn without_variables(
    partitions: &mut [Box<dyn Partition>],
    manager: &[u8],
    voice: Option<&Voice>,
) -> Result<(), String> {
    keep(partitions, manager, voice, true)
}

/// What a health check says when the boot manager waits for the owner's
/// signature.
const WAITS: &str = "a newer boot manager waits: the firmware starts only programs the owner's key \
                      signed, and `secureboot sign` signs it and writes it";

/// What it says when the move from GRUB would begin.
const MOVE_WAITS: &str = "the move from GRUB waits: the firmware starts only programs the owner's \
                          key signed, and the boot manager it writes would be refused until \
                          `secureboot sign` has signed it";

/// Whether any partition holds a boot manager, at either path, that is not
/// the release's `manager` or the same with signatures added.
fn differs(partitions: &[Box<dyn Partition>], manager: &[u8]) -> Result<bool, String> {
    for partition in partitions {
        for path in [MANAGER, FALLBACK] {
            let held = partition
                .read(path, own::PROGRAM_MOST)
                .map_err(|why| format!("{}: {path}: {why}", partition.name()))?;
            if !held.is_some_and(|held| own::signed_alike(&held, manager)) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// How the machine started and what the system can tell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Started {
    /// Whether the boot manager started this system.
    pub by_dukovo: bool,
    /// Whether the firmware's variables can be read, which only a
    /// computer started by UEFI has.
    pub uefi: bool,
    /// Whether every slot that exists holds a startup image, so that the
    /// spare slot holds a release with the boot manager (3.8.1).
    pub slots_ready: bool,
    /// Whether this same start set the move's try: the start after it has
    /// not come yet, so there is nothing to judge.
    pub tried_this_start: bool,
}

/// What the move needs from the system to go on.
pub(crate) struct Machine<'a> {
    pub partitions: &'a mut [Box<dyn Partition>],
    pub variables: &'a mut dyn Variables,
    /// Reads what step 1 writes; only asked when a move begins.
    pub everything: &'a dyn Fn() -> Result<Everything, String>,
    /// The device path of the boot manager on the first partition.
    pub entry_path: &'a dyn Fn() -> Result<Vec<u8>, String>,
    /// The running release's boot manager.
    pub manager: &'a [u8],
    /// Its voice, if the release has one.
    pub voice: Option<&'a Voice>,
    /// The running release's version, which names the boot manager.
    pub version: &'a str,
    /// Whether the firmware starts only programs the owner's own key
    /// signed, so that a boot manager written now would be refused.
    pub holding: bool,
}

/// What the state is after this start, and what was done.
pub(crate) struct Outcome {
    pub state: Move,
    pub said: Vec<String>,
    /// Whether a boot manager waits for the owner's signature, and was not
    /// written.
    pub waits: bool,
}

/// Does what this start calls for: keeps the boot manager current when it
/// started the system, or moves on in the move from GRUB.
///
/// # Errors
///
/// What failed, in words; the state stays as it was and the next start
/// tries again.
pub(crate) fn step(
    machine: &mut Machine<'_>,
    state: &Move,
    started: Started,
) -> Result<Outcome, String> {
    let keep_state = |state: &Move, line: &str| Outcome {
        state: state.clone(),
        said: if line.is_empty() { Vec::new() } else { vec![line.to_string()] },
        waits: false,
    };
    match (started.by_dukovo, state) {
        (true, _) if machine.holding && differs(machine.partitions, machine.manager)? => {
            let mut outcome = keep_state(state, WAITS);
            outcome.waits = true;
            Ok(outcome)
        }
        (true, Move::Tried { version, entry: Some(number) }) => {
            keep_it(
                machine.partitions,
                machine.variables,
                *number,
                machine.manager,
                machine.voice,
            )?;
            Ok(Outcome {
                state: Move::Done { version: version.clone() },
                said: vec![
                    "the boot manager started this system: it is first in the firmware's order, \
                     and takes the fallback path from GRUB"
                        .to_string(),
                ],
                waits: false,
            })
        }
        (true, Move::Tried { version, entry: None }) => {
            keep(machine.partitions, machine.manager, machine.voice, true)?;
            Ok(Outcome {
                state: Move::Done { version: version.clone() },
                said: vec![
                    "the boot manager started this system and holds the fallback path".into(),
                ],
                waits: false,
            })
        }
        (true, _) => {
            keep(machine.partitions, machine.manager, machine.voice, true)?;
            Ok(keep_state(state, ""))
        }
        (false, Move::Tried { .. }) if started.tried_this_start => Ok(keep_state(state, "")),
        (false, Move::Tried { version, entry }) => {
            give_up(machine.variables, *entry)?;
            Ok(Outcome {
                state: Move::GaveUp { version: version.clone() },
                said: vec![format!(
                    "the boot manager of Dukovo {version} did not start on this computer: the \
                     move from GRUB is given up, and GRUB stays until a newer boot manager comes"
                )],
                waits: false,
            })
        }
        (false, Move::GaveUp { version }) if version == machine.version => {
            Ok(keep_state(state, ""))
        }
        (false, _) if started.uefi && started.slots_ready && machine.holding => {
            Ok(keep_state(state, MOVE_WAITS))
        }
        (false, _) if started.uefi && started.slots_ready => begin(machine),
        (false, _) => Ok(keep_state(state, "")),
    }
}

/// Steps 1 and 2, or 1 and 5.
fn begin(machine: &mut Machine<'_>) -> Result<Outcome, String> {
    let everything = (machine.everything)()?;
    write_everything(machine.partitions, &everything, machine.manager, machine.voice)?;
    let mut said = vec![
        "the startup files of both slots, the start settings and the boot manager are on the EFI \
         system partitions, read back"
            .to_string(),
    ];
    let version = machine.version.to_string();
    let path = (machine.entry_path)()?;
    match try_once(machine.variables, path) {
        Ok(number) => {
            said.push(format!(
                "the next start goes through the boot manager once (firmware entry {number:04X}, \
                 through BootNext); GRUB stays the default until it is seen through"
            ));
            Ok(Outcome { state: Move::Tried { version, entry: Some(number) }, said, waits: false })
        }
        Err(why) => {
            said.push(format!(
                "the firmware's variables cannot be written ({why}): the boot manager takes the \
                 fallback path from GRUB now"
            ));
            without_variables(machine.partitions, machine.manager, machine.voice)?;
            Ok(Outcome { state: Move::Done { version }, said, waits: false })
        }
    }
}

/// The boot manager's lines of `grub.cfg`: `set dukovo_console="…"`,
/// `set dukovo_cmdline="…"` and `set dukovo_timeout=N`. GRUB has no speech:
/// [`write_everything`] keeps what each partition's `start.env` has.
///
/// # Errors
///
/// If the file has no timeout, which the installer always wrote.
pub(crate) fn settings_of(grub_cfg: &str, root: &str) -> Result<Settings, String> {
    let value = |name: &str| {
        grub_cfg.lines().find_map(|line| {
            let rest = line.trim().strip_prefix("set ")?.strip_prefix(name)?.strip_prefix('=')?;
            Some(rest.trim_matches('"').to_string())
        })
    };
    let timeout = value("dukovo_timeout")
        .and_then(|text| text.trim().parse().ok())
        .ok_or("boot/grub/grub.cfg has no `set dukovo_timeout=` line")?;
    Ok(Settings {
        root: root.to_string(),
        console: value("dukovo_console").unwrap_or_default(),
        cmdline: value("dukovo_cmdline").unwrap_or_default(),
        timeout,
        speech: false,
    })
}

/// For the health check, once a start of `root`'s running release is
/// seen through: keeps the boot manager current or takes the next step of
/// the move from GRUB, and says what it did. Never stops the start: what
/// fails is said, and the next start tries again.
pub fn follow(root: &Root) {
    let Ok(_lock) = place::lock_within(LOCK_WAIT) else {
        println!(
            "sysupdate: the boot manager is looked at again at a later start: a stage is at work"
        );
        return;
    };
    if let Err(why) = follow_locked(root) {
        println!(
            "sysupdate: the boot manager is left as it was ({why}); the next start tries again"
        );
    }
}

fn follow_locked(root: &Root) -> Result<(), String> {
    // Every release carries it, so a file that cannot be read is a fault
    // of this system (such as a view without its folder), and is said.
    let manager =
        std::fs::read(RELEASE_MANAGER).map_err(|err| format!("{RELEASE_MANAGER}: {err}"))?;
    let voice = speech_file::release_file(Path::new(RELEASE_DIR))?;
    let version = stage::running_version(root).map_err(|why| why.message)?;
    let names = place::partitions(root).map_err(|why| why.message)?;
    let mut partitions: Vec<Box<dyn Partition>> =
        names.iter().map(|name| Box::new(Disk::of(name)) as Box<dyn Partition>).collect();
    let mut variables = Firmware;
    let started = Started {
        by_dukovo: util::kernel_word("loader=").as_deref() == Some("dukovo"),
        uefi: Variables::names(&variables).is_ok(),
        slots_ready: [Slot::A, Slot::B]
            .into_iter()
            .map(|slot| root.slot(slot))
            .filter(|dir| dir.exists())
            .all(|dir| dir.join("startup/dukovo.efi").is_file()),
        tried_this_start: Path::new(TRIED_THIS_START).exists(),
    };
    let first = names.first().cloned().unwrap_or_default();
    let everything = || everything_of(root, &partitions_read(&first)?);
    let entry_path = || entry_path_of(&first);
    let state = Move::read();
    let mut machine = Machine {
        partitions: &mut partitions,
        variables: &mut variables,
        everything: &everything,
        entry_path: &entry_path,
        manager: &manager,
        voice: voice.as_ref(),
        version: &version,
        holding: own::holds_for_signature(),
    };
    let outcome = step(&mut machine, &state, started)?;
    for line in &outcome.said {
        println!("sysupdate: {line}");
    }
    if started.by_dukovo {
        match keep_note(Path::new(held::FOLDER), outcome.waits, &version) {
            Ok(true) => tell_it_waits(),
            Ok(false) => {}
            Err(err) => {
                println!("sysupdate: cannot keep the note of the boot manager that waits: {err}");
            }
        }
    }
    if outcome.state != state {
        outcome.state.write().map_err(|why| why.message)?;
        if matches!(outcome.state, Move::Tried { .. }) {
            // A note that cannot be made only risks a give-up too early,
            // which a newer boot manager undoes.
            let note = Path::new(TRIED_THIS_START);
            let made = note.parent().map_or(Ok(()), std::fs::create_dir_all);
            if let Err(err) = made.and_then(|()| util::replace_whole(note, "", 0o644)) {
                println!("sysupdate: cannot note the move's try for this start: {err}");
            }
        }
    }
    Ok(())
}

/// Keeps the note that a newer boot manager waits for the owner's
/// signature as the last look found it: written when the release's
/// `version` waits and the note does not name it yet, and removed when
/// nothing waits. Gives whether this is the first look at that release's
/// boot manager waiting, which is told once ([`follow`]).
fn keep_note(folder: &Path, waits: bool, version: &str) -> std::io::Result<bool> {
    if !waits {
        held::clear(folder, held::BOOT_MANAGER)?;
        return Ok(false);
    }
    if held::version(folder, held::BOOT_MANAGER).as_deref() == Some(version) {
        return Ok(false);
    }
    held::hold_version(folder, held::BOOT_MANAGER, version)?;
    Ok(true)
}

/// For `secureboot sign`: writes the boot manager that [`follow`] held for
/// the owner's signature, if a note says one waits, once `sign` has added
/// the owner's signature to the running release's: `sign` is given the
/// release's boot manager and gives it back signed. It is signed before
/// anything is written, so that a failure or a cut leaves each path as it
/// was, and then written as [`follow`] writes it, with the release's voice,
/// at `EFI/Dukovo/boot.efi` and the firmware's fallback path of each
/// partition, each replaced only once its new copy has read back. The note is removed once every
/// partition holds it.
///
/// Takes the stage's lock, which the caller does not hold. Gives `false`
/// when there was no note, and nothing was written.
///
/// # Errors
///
/// What failed: the lock, the release's boot manager, `sign`, or a
/// partition, with the partition and the path. The note stays then.
pub(crate) fn put_signed(root: &Root, sign: &Signer) -> Result<bool, String> {
    let _lock = place::lock().map_err(|why| why.message)?;
    let load = || {
        let manager =
            std::fs::read(RELEASE_MANAGER).map_err(|err| format!("{RELEASE_MANAGER}: {err}"))?;
        let voice = speech_file::release_file(Path::new(RELEASE_DIR))?;
        let names = place::partitions(root).map_err(|why| why.message)?;
        let partitions: Vec<Box<dyn Partition>> =
            names.iter().map(|name| Box::new(Disk::of(name)) as Box<dyn Partition>).collect();
        Ok(Loaded { manager, voice, partitions })
    };
    put_signed_with(Path::new(held::FOLDER), load, sign)
}

/// [`put_signed`] with the notes in `folder`, and `load` giving the
/// release's boot manager and the partitions once a note says one waits.
fn put_signed_with(
    folder: &Path,
    load: impl FnOnce() -> Result<Loaded, String>,
    sign: &Signer<'_>,
) -> Result<bool, String> {
    if held::version(folder, held::BOOT_MANAGER).is_none() {
        return Ok(false);
    }
    let Loaded { manager, voice, mut partitions } = load()?;
    put_signed_on(&mut partitions, &manager, voice.as_ref(), sign)?;
    held::clear(folder, held::BOOT_MANAGER)
        .map_err(|err| format!("{}: {err}", folder.join(held::BOOT_MANAGER).display()))?;
    Ok(true)
}

/// What adds the owner's signature to a boot program: its bytes, signed,
/// or why not.
pub(crate) type Signer<'a> = dyn Fn(&[u8]) -> Result<Vec<u8>, String> + 'a;

/// The release's boot manager and voice, and the partitions to put them
/// on.
struct Loaded {
    manager: Vec<u8>,
    voice: Option<Voice>,
    partitions: Vec<Box<dyn Partition>>,
}

/// Signs `manager` with `sign` and then writes it on `partitions` at both
/// paths. It is signed first: a failed signing must leave what is there.
fn put_signed_on(
    partitions: &mut [Box<dyn Partition>],
    manager: &[u8],
    voice: Option<&Voice>,
    sign: &Signer<'_>,
) -> Result<(), String> {
    let signed = sign(manager)?;
    keep(partitions, &signed, voice, true)
}

/// Tells whoever is signed in that a newer boot manager waits.
fn tell_it_waits() {
    let ready = "A newer boot manager is ready: sign it for Secure Boot with `secureboot sign`";
    if let Err(why) = crate::notifyd::send("sysupdate", ready, "", crate::notifyd::Urgency::Normal)
    {
        println!("sysupdate: cannot tell the consoles: {}", why.message);
    }
}

/// The text of `grub.cfg` on the partition `name`.
fn partitions_read(name: &str) -> Result<String, String> {
    let bytes = Disk::of(name)
        .read("boot/grub/grub.cfg", 1 << 20)?
        .ok_or("boot/grub/grub.cfg is not there")?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// What step 1 writes, from the slots of `root` and `grub_cfg`.
fn everything_of(root: &Root, grub_cfg: &str) -> Result<Everything, String> {
    let slots = [Slot::A, Slot::B].into_iter().filter(|&slot| root.slot(slot).exists()).collect();
    let (top, dirs) = (root.path(""), [Slot::A, Slot::B].map(|slot| (slot, root.slot(slot))));
    let files = move |slot: Slot| {
        let (_, dir) = dirs.iter().find(|(each, _)| *each == slot).ok_or("no such slot")?;
        esp_slot::prepare(&top, dir, &Listed::Held).map_err(|why| why.message)
    };
    Ok(Everything { slots, files: Box::new(files), settings: settings_of(grub_cfg, &root.uuid)? })
}

/// The firmware's device path for the boot manager on the partition
/// `name`, from what the kernel tells of it (radix-sysfs(5)): the health
/// check holds the EFI system partitions and not their disks, whose
/// tables `boot-setup` reads.
fn entry_path_of(name: &str) -> Result<Vec<u8>, String> {
    let read = |what: &str| {
        crate::probe::block_text(name, what)
            .ok_or_else(|| format!("/kernel/block/{name}/{what} cannot be read"))
    };
    let number = |what: &str| -> Result<u64, String> {
        read(what)?.parse().map_err(|_| format!("/kernel/block/{name}/{what} is no number"))
    };
    let part = u32::try_from(number("partition")?)
        .map_err(|_| format!("{name} is not a partition of a disk"))?;
    // The kernel counts 512-byte sectors, and a device path the disk's
    // logical blocks.
    let per_block =
        crate::probe::block_text(crate::probe::disk_of(name), "queue/logical_block_size")
            .and_then(|text| text.parse::<u64>().ok())
            .filter(|size| *size >= 512 && size % 512 == 0)
            .map_or(1, |size| size / 512);
    let (first, blocks) = (number("start")? / per_block, number("size")? / per_block);
    efiboot::partition_path_of(part, first, blocks, &read("partuuid")?, Some(ENTRY_LOADER))
}

#[cfg(test)]
mod tests {
    use authenticode::pe;
    use std::collections::BTreeMap;

    use radix_abi::errors::File as FileError;

    use super::esp_slot::fake::Fake;
    use super::*;

    /// The firmware's variables in memory.
    #[derive(Default)]
    struct Vars {
        set: BTreeMap<String, Vec<u8>>,
        /// A store that refuses every write, as some clouds' and a
        /// read-only OVMF store do.
        read_only: bool,
    }

    impl Variables for Vars {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Status> {
            Ok(self.set.get(name).cloned())
        }

        fn set(&mut self, name: &str, data: &[u8]) -> Result<(), Status> {
            if self.read_only {
                return Err(FileError::ReadOnly.status(0));
            }
            self.set.insert(name.into(), data.to_vec());
            Ok(())
        }

        fn delete(&mut self, name: &str) -> Result<(), Status> {
            if self.read_only {
                return Err(FileError::ReadOnly.status(0));
            }
            self.set.remove(name);
            Ok(())
        }

        fn names(&self) -> Result<Vec<String>, Status> {
            Ok(self.set.keys().cloned().collect())
        }
    }

    const PATH: &[u8] = b"\x04\x01\x2a\x00path-to-the-boot-manager\x7f\xff\x04\x00";

    fn grub(partition: &mut Fake) {
        partition.files.insert(FALLBACK.into(), b"grub".to_vec());
    }

    fn everything() -> Result<Everything, String> {
        let file = |name: &'static str| Prepared { name, bytes: name.as_bytes().to_vec() };
        Ok(Everything {
            slots: vec![Slot::A, Slot::B],
            files: Box::new(move |_| Ok(vec![file("startup.efi"), file("radix")])),
            settings: Settings {
                root: "uuid".into(),
                console: String::new(),
                cmdline: String::new(),
                timeout: 1,
                speech: false,
            },
        })
    }

    /// Runs one step of the move on `parts` and `variables`.
    fn go(
        parts: &mut Vec<Box<dyn Partition>>,
        variables: &mut Vars,
        state: &Move,
        by_dukovo: bool,
    ) -> Result<Outcome, String> {
        go_holding(parts, variables, state, by_dukovo, false)
    }

    /// As [`go`], on a machine that holds for the owner's signature or
    /// not.
    fn go_holding(
        parts: &mut Vec<Box<dyn Partition>>,
        variables: &mut Vars,
        state: &Move,
        by_dukovo: bool,
        holding: bool,
    ) -> Result<Outcome, String> {
        let entry_path = || Ok(PATH.to_vec());
        let mut machine = Machine {
            partitions: parts,
            variables,
            everything: &everything,
            entry_path: &entry_path,
            manager: b"manager 1.2",
            voice: None,
            version: "1.2.0",
            holding,
        };
        let started = Started { by_dukovo, uefi: true, slots_ready: true, tried_this_start: false };
        step(&mut machine, state, started)
    }

    fn two_partitions() -> Vec<Box<dyn Partition>> {
        let mut first = Fake::new("vda1");
        let mut second = Fake::new("vdb1");
        grub(&mut first);
        grub(&mut second);
        vec![Box::new(first), Box::new(second)]
    }

    fn file(parts: &[Box<dyn Partition>], at: usize, path: &str) -> Option<Vec<u8>> {
        parts[at].read(path, 1 << 20).unwrap()
    }

    #[test]
    fn step_1_writes_everything_and_changes_nothing_that_starts() {
        let mut parts = two_partitions();
        let all = everything().unwrap();
        write_everything(&mut parts, &all, b"manager 1.2", None).unwrap();
        for at in 0..2 {
            assert_eq!(file(&parts, at, "EFI/Dukovo/a/radix"), Some(b"radix".to_vec()));
            assert_eq!(file(&parts, at, "EFI/Dukovo/b/startup.efi"), Some(b"startup.efi".to_vec()));
            assert_eq!(
                file(&parts, at, "boot/grub/start.env"),
                Some(all.settings.block().unwrap().to_vec())
            );
            assert_eq!(file(&parts, at, "boot/grub/once"), Some(slots::once::cleared(0).to_vec()));
            assert_eq!(file(&parts, at, MANAGER), Some(b"manager 1.2".to_vec()));
            assert_eq!(file(&parts, at, FALLBACK), Some(b"grub".to_vec()));
        }
    }

    const VOICE: &str = "speech-0123456789abcdef.dat";
    const OLD_VOICE: &str = "EFI/Dukovo/speech-00112233445566ff.dat";

    fn voice() -> Voice {
        (VOICE.to_string(), b"voice".to_vec())
    }

    #[test]
    fn step_1_writes_the_voice_before_the_boot_manager_and_removes_the_old_one_after() {
        let mut part = Fake::new("vda1");
        part.files.insert(OLD_VOICE.into(), b"old voice".to_vec());
        let mut parts: Vec<Box<dyn Partition>> = vec![Box::new(part)];
        write_everything(&mut parts, &everything().unwrap(), b"manager 1.2", Some(&voice()))
            .unwrap();
        assert_eq!(file(&parts, 0, &format!("EFI/Dukovo/{VOICE}")), Some(b"voice".to_vec()));
        assert_eq!(file(&parts, 0, OLD_VOICE), None);
        assert_eq!(file(&parts, 0, MANAGER), Some(b"manager 1.2".to_vec()));
    }

    #[test]
    fn the_move_keeps_the_speech_each_partition_has_and_a_new_one_has_none() {
        let mut on = Fake::new("vda1");
        on.files.insert(boot_setup::START_ENV.into(), {
            Settings { speech: true, ..everything().unwrap().settings }.block().unwrap().to_vec()
        });
        let fresh = Fake::new("vdb1");
        let mut parts: Vec<Box<dyn Partition>> = vec![Box::new(on), Box::new(fresh)];
        write_everything(&mut parts, &everything().unwrap(), b"manager 1.2", None).unwrap();
        let speech = |at: usize| {
            let block = file(&parts, at, boot_setup::START_ENV).unwrap();
            let read = slots::envblock::parse(&block).unwrap();
            slots::envblock::get(&read, "start_speech") == Some("on")
        };
        assert!(speech(0));
        assert!(!speech(1));
    }

    #[test]
    fn the_voice_comes_first_and_the_old_one_goes_after_both_paths_of_the_boot_manager() {
        let mut part = Fake::new("vda1");
        part.files.insert(OLD_VOICE.into(), b"old voice".to_vec());
        part.files.insert(MANAGER.into(), b"manager 1.1".to_vec());
        part.files.insert(FALLBACK.into(), b"manager 1.1".to_vec());
        keep_on(&mut part, b"manager 1.2", Some(&voice()), true).unwrap();
        assert_eq!(
            part.changes,
            [
                format!("write EFI/Dukovo/{VOICE}"),
                format!("write {MANAGER_NEW}"),
                format!("remove {MANAGER}"),
                format!("rename {MANAGER_NEW} boot.efi"),
                format!("write {FALLBACK_NEW}"),
                format!("remove {FALLBACK}"),
                format!("rename {FALLBACK_NEW} BOOTX64.EFI"),
                format!("remove {OLD_VOICE}"),
            ]
        );
    }

    #[test]
    fn a_boot_manager_that_did_not_write_leaves_the_old_voice() {
        let mut part = Fake::new("vda1");
        part.files.insert(OLD_VOICE.into(), b"old voice".to_vec());
        part.files.insert(MANAGER.into(), b"manager 1.1".to_vec());
        part.corrupts = Some(FALLBACK_NEW.into());
        let why = keep_on(&mut part, b"manager 1.2", Some(&voice()), true).unwrap_err();
        assert!(why.contains("does not read back"), "{why}");
        assert_eq!(part.files[OLD_VOICE], b"old voice");
    }

    #[test]
    fn a_release_with_no_voice_writes_none_and_removes_none() {
        let mut part = Fake::new("vda1");
        part.files.insert(OLD_VOICE.into(), b"old voice".to_vec());
        keep_on(&mut part, b"manager 1.2", None, true).unwrap();
        assert!(!part.changes.iter().any(|change| change.contains("speech")), "{:?}", part.changes);
        assert_eq!(part.files[OLD_VOICE], b"old voice");
        let mut parts: Vec<Box<dyn Partition>> = vec![Box::new(Fake::new("vdb1"))];
        write_everything(&mut parts, &everything().unwrap(), b"manager 1.2", None).unwrap();
        assert_eq!(file(&parts, 0, MANAGER), Some(b"manager 1.2".to_vec()));
    }

    #[test]
    fn the_health_check_writes_the_voice_with_the_boot_manager_of_a_start_it_saw() {
        let mut parts = two_partitions();
        for part in &mut parts {
            part.write(MANAGER, b"manager 1.1").unwrap();
            part.write(FALLBACK, b"manager 1.1").unwrap();
            part.write(OLD_VOICE, b"old voice").unwrap();
        }
        let entry_path = || Ok(PATH.to_vec());
        let mut variables = Vars::default();
        let voice = voice();
        let mut machine = Machine {
            partitions: &mut parts,
            variables: &mut variables,
            everything: &everything,
            entry_path: &entry_path,
            manager: b"manager 1.2",
            voice: Some(&voice),
            version: "1.2.0",
            holding: false,
        };
        let started =
            Started { by_dukovo: true, uefi: true, slots_ready: true, tried_this_start: false };
        step(&mut machine, &Move::Done { version: "1.1.0".into() }, started).unwrap();
        for at in 0..2 {
            assert_eq!(file(&parts, at, &format!("EFI/Dukovo/{VOICE}")), Some(b"voice".to_vec()));
            assert_eq!(file(&parts, at, OLD_VOICE), None);
            assert_eq!(file(&parts, at, FALLBACK), Some(b"manager 1.2".to_vec()));
        }
    }

    #[test]
    fn step_1_reads_each_slot_s_files_once_and_stops_at_one_that_fails() {
        let asked = std::rc::Rc::new(std::cell::Cell::new(Vec::new()));
        let mut parts = two_partitions();
        let mut all = everything().unwrap();
        let seen = asked.clone();
        all.files = Box::new(move |slot| {
            let mut slots = seen.take();
            slots.push(slot);
            seen.set(slots);
            match slot {
                Slot::A => Ok(vec![Prepared { name: "radix", bytes: b"radix".to_vec() }]),
                Slot::B => Err("slot B's radix is not the file its startup image names".into()),
            }
        });
        let why = write_everything(&mut parts, &all, b"manager 1.2", None).unwrap_err();
        assert!(why.contains("slot B's radix"), "{why}");
        assert_eq!(asked.take(), [Slot::A, Slot::B], "each slot once, for both partitions");
        for at in 0..2 {
            assert_eq!(file(&parts, at, "EFI/Dukovo/a/radix"), Some(b"radix".to_vec()));
            assert_eq!(file(&parts, at, MANAGER), None, "nothing after the slot that failed");
            assert_eq!(file(&parts, at, FALLBACK), Some(b"grub".to_vec()));
        }
    }

    #[test]
    fn step_2_adds_the_entry_out_of_the_order_and_sets_bootnext() {
        let mut variables = Vars::default();
        variables.set.insert("BootOrder".into(), vec![3, 0]);
        let number = try_once(&mut variables, PATH.to_vec()).unwrap();
        assert_eq!(variables.set["BootNext"], number.to_le_bytes());
        assert_eq!(variables.set["BootOrder"], vec![3, 0], "the order is as it was");
        let entries = efiboot::entries(&variables).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].description, "Dukovo");
        // Again, the entry there is the one used.
        assert_eq!(try_once(&mut variables, PATH.to_vec()).unwrap(), number);
        assert_eq!(efiboot::entries(&variables).unwrap().len(), 1);
    }

    #[test]
    fn the_move_begins_with_everything_written_and_one_start_through_bootnext() {
        let (mut parts, mut variables) = (two_partitions(), Vars::default());
        let outcome = go(&mut parts, &mut variables, &Move::None, false).unwrap();
        assert_eq!(outcome.state, Move::Tried { version: "1.2.0".into(), entry: Some(0) });
        assert_eq!(file(&parts, 0, FALLBACK), Some(b"grub".to_vec()));
        assert_eq!(file(&parts, 1, FALLBACK), Some(b"grub".to_vec()));
        assert_eq!(file(&parts, 0, MANAGER), Some(b"manager 1.2".to_vec()));
        assert_eq!(variables.set["BootNext"], 0u16.to_le_bytes());
    }

    #[test]
    fn step_3_puts_the_entry_first_and_then_the_boot_manager_over_grub() {
        let (mut parts, mut variables) = (two_partitions(), Vars::default());
        // The entry an install made for GRUB at the fallback path.
        let grub = efiboot::add_entry(&mut variables, "Dukovo", b"grub path".to_vec()).unwrap();
        let state = go(&mut parts, &mut variables, &Move::None, false).unwrap().state;
        assert_eq!(state, Move::Tried { version: "1.2.0".into(), entry: Some(1) });
        variables.set.remove("BootNext");
        variables.set.insert("BootOrder".into(), [grub.to_le_bytes(), [2, 0]].concat());
        let outcome = go(&mut parts, &mut variables, &state, true).unwrap();
        assert_eq!(outcome.state, Move::Done { version: "1.2.0".into() });
        assert_eq!(variables.set["BootOrder"], vec![1, 0, 2, 0], "first, and GRUB's entry gone");
        let left: Vec<u16> =
            efiboot::entries(&variables).unwrap().iter().map(|e| e.number).collect();
        assert_eq!(left, [1]);
        for at in 0..2 {
            assert_eq!(file(&parts, at, FALLBACK), Some(b"manager 1.2".to_vec()));
            assert_eq!(file(&parts, at, "EFI/BOOT/BOOTX64.NEW"), None);
        }
    }

    #[test]
    fn step_4_gives_up_after_a_start_seen_through_by_grub_and_does_not_try_again() {
        let (mut parts, mut variables) = (two_partitions(), Vars::default());
        let state = go(&mut parts, &mut variables, &Move::None, false).unwrap().state;
        variables.set.remove("BootNext");
        let outcome = go(&mut parts, &mut variables, &state, false).unwrap();
        assert_eq!(outcome.state, Move::GaveUp { version: "1.2.0".into() });
        assert!(efiboot::entries(&variables).unwrap().is_empty(), "the unused entry is gone");
        assert!(outcome.said[0].contains("did not start on this computer"));
        assert_eq!(file(&parts, 0, FALLBACK), Some(b"grub".to_vec()));
        // The same boot manager is not tried again; a newer one is.
        let again = go(&mut parts, &mut variables, &outcome.state, false).unwrap();
        assert_eq!(again.state, outcome.state);
        assert!(!variables.set.contains_key("BootNext"));
        let newer = Move::GaveUp { version: "1.1.9".into() };
        let tried = go(&mut parts, &mut variables, &newer, false).unwrap();
        assert!(matches!(tried.state, Move::Tried { .. }));
    }

    #[test]
    fn a_second_health_check_of_the_start_that_tried_does_not_give_up() {
        let (mut parts, mut variables) = (two_partitions(), Vars::default());
        let tried = go(&mut parts, &mut variables, &Move::None, false).unwrap().state;
        let entry_path = || Ok(PATH.to_vec());
        let mut machine = Machine {
            partitions: &mut parts,
            variables: &mut variables,
            everything: &everything,
            entry_path: &entry_path,
            manager: b"manager 1.2",
            voice: None,
            version: "1.2.0",
            holding: false,
        };
        let same =
            Started { by_dukovo: false, uefi: true, slots_ready: true, tried_this_start: true };
        let outcome = step(&mut machine, &tried, same).unwrap();
        assert_eq!(outcome.state, tried);
        assert_eq!(variables.set["BootNext"], 0u16.to_le_bytes());
        assert_eq!(efiboot::entries(&variables).unwrap().len(), 1);
    }

    #[test]
    fn step_5_with_no_variables_replaces_the_fallback_path_at_once() {
        let mut parts = two_partitions();
        let mut variables = Vars { read_only: true, ..Vars::default() };
        let outcome = go(&mut parts, &mut variables, &Move::None, false).unwrap();
        assert_eq!(outcome.state, Move::Done { version: "1.2.0".into() });
        assert!(outcome.said.iter().any(|line| line.contains("cannot be written")));
        for at in 0..2 {
            assert_eq!(file(&parts, at, FALLBACK), Some(b"manager 1.2".to_vec()));
            assert_eq!(file(&parts, at, MANAGER), Some(b"manager 1.2".to_vec()));
        }
    }

    #[test]
    fn a_machine_that_is_not_ready_does_not_move() {
        let (mut parts, mut variables) = (two_partitions(), Vars::default());
        let entry_path = || Ok(PATH.to_vec());
        for started in [
            Started { by_dukovo: false, uefi: false, slots_ready: true, tried_this_start: false },
            Started { by_dukovo: false, uefi: true, slots_ready: false, tried_this_start: false },
        ] {
            let mut machine = Machine {
                partitions: &mut parts,
                variables: &mut variables,
                everything: &everything,
                entry_path: &entry_path,
                manager: b"manager 1.2",
                voice: None,
                version: "1.2.0",
                holding: false,
            };
            let outcome = step(&mut machine, &Move::None, started).unwrap();
            assert_eq!(outcome.state, Move::None);
        }
        assert_eq!(file(&parts, 0, MANAGER), None);
        assert!(variables.set.is_empty());
    }

    #[test]
    fn a_boot_manager_that_started_the_system_replaces_an_older_one_at_both_paths() {
        let mut parts = two_partitions();
        for part in &mut parts {
            part.write(MANAGER, b"manager 1.1").unwrap();
            part.write(FALLBACK, b"manager 1.1").unwrap();
        }
        let mut variables = Vars::default();
        let done = Move::Done { version: "1.1.0".into() };
        let outcome = go(&mut parts, &mut variables, &done, true).unwrap();
        assert_eq!(outcome.state, done);
        for at in 0..2 {
            assert_eq!(file(&parts, at, MANAGER), Some(b"manager 1.2".to_vec()));
            assert_eq!(file(&parts, at, FALLBACK), Some(b"manager 1.2".to_vec()));
            assert_eq!(file(&parts, at, MANAGER_NEW), None);
        }
    }

    #[test]
    fn a_new_copy_that_does_not_read_back_leaves_the_old_one_in_place() {
        let mut part = Fake::new("vda1");
        part.files.insert(MANAGER.into(), b"old".to_vec());
        part.corrupts = Some(MANAGER_NEW.into());
        let why = replace(&mut part, MANAGER, MANAGER_NEW, b"new").unwrap_err();
        assert!(why.contains("does not read back"), "{why}");
        assert_eq!(part.files[MANAGER], b"old");
    }

    #[test]
    fn the_state_file_reads_back_and_a_file_of_nonsense_is_no_move() {
        for state in [
            Move::Tried { version: "1.2.0".into(), entry: Some(0x1f) },
            Move::Tried { version: "1.2.0".into(), entry: None },
            Move::Done { version: "1.2.0".into() },
            Move::GaveUp { version: "1.2.0-alpha.1".into() },
        ] {
            assert_eq!(Move::parse(&state.text()), state);
        }
        assert_eq!(Move::parse(""), Move::None);
        assert_eq!(Move::parse("state = sideways\nversion = 1\n"), Move::None);
        assert_eq!(Move::None.text(), "");
    }

    #[test]
    fn the_settings_come_from_the_lines_of_grub_cfg() {
        let cfg = "set dukovo_timeout=5\nset dukovo_root=abc\nset dukovo_console=\" console=ttyS0\"\n\
                   set dukovo_cmdline=\"quiet foo=1\"\n";
        let found = settings_of(cfg, "uuid").unwrap();
        assert_eq!(
            found,
            Settings {
                root: "uuid".into(),
                console: " console=ttyS0".into(),
                cmdline: "quiet foo=1".into(),
                timeout: 5,
                speech: false,
            }
        );
        let bare = settings_of("set dukovo_timeout=0\n", "uuid").unwrap();
        assert_eq!((bare.console.as_str(), bare.cmdline.as_str(), bare.timeout), ("", "", 0));
        assert!(settings_of("set timeout=1\n", "uuid").is_err());
    }

    /// A boot manager of release `seed`, signed by Dukovo.
    fn release(seed: u8) -> Vec<u8> {
        crate::secureboot::own::testing::signed(&crate::secureboot::own::testing::program(seed))
    }

    fn signed_by_the_owner(image: &[u8]) -> Vec<u8> {
        own::testing::signed_again(image)
    }

    /// Two partitions that hold `old` at both paths.
    fn holding_both(old: &[u8]) -> Vec<Box<dyn Partition>> {
        let mut parts = two_partitions();
        for part in &mut parts {
            part.write(MANAGER, old).unwrap();
            part.write(FALLBACK, old).unwrap();
        }
        parts
    }

    fn run(parts: &mut Vec<Box<dyn Partition>>, manager: &[u8], holding: bool) -> Outcome {
        let mut variables = Vars::default();
        let entry_path = || Ok(PATH.to_vec());
        let mut machine = Machine {
            partitions: parts,
            variables: &mut variables,
            everything: &everything,
            entry_path: &entry_path,
            manager,
            voice: None,
            version: "1.2.0",
            holding,
        };
        let started =
            Started { by_dukovo: true, uefi: true, slots_ready: true, tried_this_start: false };
        let done = Move::Done { version: "1.1.0".into() };
        step(&mut machine, &done, started).unwrap()
    }

    #[test]
    fn a_boot_manager_the_owner_signed_is_the_release_and_is_not_written_again() {
        let current = release(1);
        let owned = signed_by_the_owner(&current);
        let mut part = Fake::new("vda1");
        part.files.insert(MANAGER.into(), owned.clone());
        replace(&mut part, MANAGER, MANAGER_NEW, &current).unwrap();
        assert_eq!(part.files[MANAGER], owned);
        assert!(!part.files.contains_key(MANAGER_NEW));
        // The release's own bytes, or another release's, are written over
        // what is not it.
        part.files.insert(MANAGER.into(), signed_by_the_owner(&release(0)));
        replace(&mut part, MANAGER, MANAGER_NEW, &current).unwrap();
        assert_eq!(part.files[MANAGER], current);
    }

    #[test]
    fn without_the_owners_keys_the_boot_manager_is_written_as_it_always_was() {
        let current = release(1);
        let mut parts = holding_both(&release(0));
        let outcome = run(&mut parts, &current, false);
        assert!(!outcome.waits);
        for at in 0..2 {
            assert_eq!(file(&parts, at, MANAGER), Some(current.clone()));
            assert_eq!(file(&parts, at, FALLBACK), Some(current.clone()));
        }
    }

    #[test]
    fn holding_for_the_owners_signature_writes_nothing_and_says_a_newer_one_waits() {
        let current = release(1);
        let old = signed_by_the_owner(&release(0));
        let mut parts = holding_both(&old);
        let outcome = run(&mut parts, &current, true);
        assert!(outcome.waits);
        assert_eq!(outcome.state, Move::Done { version: "1.1.0".into() });
        assert!(outcome.said[0].contains("newer boot manager waits"), "{:?}", outcome.said);
        assert!(outcome.said[0].contains("secureboot sign"));
        for at in 0..2 {
            assert_eq!(file(&parts, at, MANAGER), Some(old.clone()));
            assert_eq!(file(&parts, at, FALLBACK), Some(old.clone()));
            assert_eq!(file(&parts, at, MANAGER_NEW), None);
        }
        // One partition behind is enough to wait for.
        let mut parts = holding_both(&signed_by_the_owner(&current));
        parts[1].write(FALLBACK, &old).unwrap();
        assert!(run(&mut parts, &current, true).waits);
        assert_eq!(file(&parts, 1, FALLBACK), Some(old));
    }

    #[test]
    fn a_boot_manager_the_owner_signed_leaves_nothing_to_wait_for() {
        let current = release(1);
        let owned = signed_by_the_owner(&current);
        let mut parts = holding_both(&owned);
        let outcome = run(&mut parts, &current, true);
        assert!(!outcome.waits);
        assert!(outcome.said.is_empty(), "{:?}", outcome.said);
        for at in 0..2 {
            assert_eq!(file(&parts, at, MANAGER), Some(owned.clone()));
            assert_eq!(file(&parts, at, FALLBACK), Some(owned.clone()));
        }
    }

    #[test]
    fn the_move_from_grub_does_not_begin_while_holding_and_says_why() {
        let (mut parts, mut variables) = (two_partitions(), Vars::default());
        let outcome = go_holding(&mut parts, &mut variables, &Move::None, false, true).unwrap();
        assert_eq!(outcome.state, Move::None);
        assert!(outcome.said[0].contains("move from GRUB waits"), "{:?}", outcome.said);
        assert_eq!(file(&parts, 0, MANAGER), None);
        assert_eq!(file(&parts, 0, FALLBACK), Some(b"grub".to_vec()));
        assert!(variables.set.is_empty());
        // Where it began before, a start by GRUB is judged as it was.
        let tried = Move::Tried { version: "1.2.0".into(), entry: Some(3) };
        let outcome = go_holding(&mut parts, &mut variables, &tried, false, true).unwrap();
        assert!(matches!(outcome.state, Move::GaveUp { .. }));
    }

    #[test]
    fn the_note_of_a_boot_manager_that_waits_is_kept_and_told_once_for_each_release() {
        let folder = crate::secureboot::own::testing::scratch("keep-boot-note");
        assert!(keep_note(&folder, true, "1.2.0").unwrap(), "the first look tells");
        assert_eq!(held::version(&folder, held::BOOT_MANAGER).as_deref(), Some("1.2.0"));
        assert!(!keep_note(&folder, true, "1.2.0").unwrap(), "the same release is told once");
        assert!(keep_note(&folder, true, "1.2.1").unwrap(), "a newer release is told again");
        assert_eq!(held::version(&folder, held::BOOT_MANAGER).as_deref(), Some("1.2.1"));
        assert!(!keep_note(&folder, false, "1.2.1").unwrap());
        assert_eq!(held::version(&folder, held::BOOT_MANAGER), None);
        assert!(!keep_note(&folder, false, "1.2.1").unwrap(), "no note is nothing to remove");
    }

    /// Adds the owner's signature, as `secureboot sign` does.
    fn owner_signs(manager: &[u8]) -> Result<Vec<u8>, String> {
        Ok(signed_by_the_owner(manager))
    }

    #[test]
    fn put_signed_signs_before_it_writes_and_writes_both_paths_of_every_partition() {
        let current = release(1);
        let old = signed_by_the_owner(&release(0));
        let signs = std::cell::Cell::new(0);
        let sign = |bytes: &[u8]| {
            signs.set(signs.get() + 1);
            Ok(signed_by_the_owner(bytes))
        };
        let mut parts = holding_both(&old);
        put_signed_on(&mut parts, &current, None, &sign).unwrap();
        assert_eq!(signs.get(), 1);
        for at in 0..2 {
            for path in [MANAGER, FALLBACK] {
                let written = file(&parts, at, path).unwrap();
                assert!(own::signed_alike(&written, &current), "{at} {path}");
                assert_eq!(pe::signatures(&written).unwrap().len(), 2);
            }
        }
        // A signing that fails leaves every partition as it was.
        let mut parts = holding_both(&old);
        let refuse = |_: &[u8]| Err("the passphrase was wrong".to_string());
        let why = put_signed_on(&mut parts, &current, None, &refuse).unwrap_err();
        assert!(why.contains("passphrase"));
        for at in 0..2 {
            assert_eq!(file(&parts, at, MANAGER), Some(old.clone()));
            assert_eq!(file(&parts, at, FALLBACK), Some(old.clone()));
        }
    }

    #[test]
    fn put_signed_writes_the_voice_with_the_signed_boot_manager() {
        let current = release(1);
        let mut parts = holding_both(&signed_by_the_owner(&release(0)));
        parts[0].write(OLD_VOICE, b"old voice").unwrap();
        put_signed_on(&mut parts, &current, Some(&voice()), &owner_signs).unwrap();
        for at in 0..2 {
            assert_eq!(file(&parts, at, &format!("EFI/Dukovo/{VOICE}")), Some(b"voice".to_vec()));
        }
        assert_eq!(file(&parts, 0, OLD_VOICE), None);
    }

    #[test]
    fn put_signed_does_nothing_without_a_note_and_ends_the_note_after_a_write() {
        let folder = crate::secureboot::own::testing::scratch("keep-boot-put");
        let load = || -> Result<Loaded, String> { panic!("nothing waits, so nothing is loaded") };
        let never = |_: &[u8]| -> Result<Vec<u8>, String> { panic!("nothing waits") };
        assert_eq!(put_signed_with(&folder, load, &never), Ok(false));
        held::hold_version(&folder, held::BOOT_MANAGER, "1.2.0").unwrap();
        let failing = || Err("no boot manager".to_string());
        assert!(put_signed_with(&folder, failing, &owner_signs).is_err());
        assert_eq!(held::version(&folder, held::BOOT_MANAGER).as_deref(), Some("1.2.0"));
        let ready = || {
            Ok(Loaded { manager: release(1), voice: None, partitions: holding_both(&release(0)) })
        };
        assert_eq!(put_signed_with(&folder, ready, &owner_signs), Ok(true));
        assert_eq!(held::version(&folder, held::BOOT_MANAGER), None);
    }
}
