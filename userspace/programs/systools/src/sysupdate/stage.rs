// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `sysupdate stage`: a signed release built into the spare slot (ADR
//! 0451). The release comes from the update server, the files this
//! system lacks fetched first (ADR 0466), or from a repository folder or
//! an update file the owner names. The spare starts as a snapshot of the
//! running slot, `@system.new`, and only the files the release changes
//! are written into it, so a repository needs to hold only those; what
//! the release no longer has is removed. Before the first write, the
//! sizes of the files it changes and a margin for Btrfs's metadata are
//! checked against the root's free space ([`super::space`]). Then every
//! file is read back against the signed list, and the slot is sealed
//! read-only in the spare's place. The settings and the state are
//! snapshotted for a fallback (ADR 0454), and last the slot state names
//! the spare as the update to try. Until that last write the running
//! slot is the one that starts, whatever happens; a slot left half built
//! is removed at the next start, by the health check.
//!
//! Where the firmware starts only programs the owner's own Secure Boot
//! key signed, the last write waits ([`finish`]): the spare's folder on
//! the EFI system partitions is Dukovo's signature alone, which the
//! firmware would refuse. The stage writes a note ([`super::held`]) and
//! says so, and `secureboot sign` calls [`offer_held`] once it has added
//! the owner's signature to the folder.

use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use slots::Slot;
use slots::restore;
use slots::version::{Version, is_test_machine};
use system_release::archive::Archive;
use system_release::list::{Entry, Kind, Release, sha256_file};
use system_release::store::Store;

use super::esp_slot::{self, Disk, Listed, Partition, Prepared};
use super::held::{self, Update};
use super::online::{self, Plan};
use super::place::{self, BUILDING, Root};
use super::space;
use super::{firmware, keep_rescue};
use crate::secureboot::own;
use crate::subvolume;
use crate::util::{Fail, fail};

/// The root this system trusts to sign its releases (ADR 0308).
pub(crate) const TRUSTED_ROOT: &str = "/system/resources/updates/root.json";

/// A step after which a boot test can have the stage stop, as a power cut
/// there would (`--test-stop-after`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// `@system.new` is built, and not yet sealed.
    Built,
}

/// What `sysupdate stage` was asked.
pub struct Asked<'a> {
    /// Where the release is: a folder with its TUF metadata and its store,
    /// as `ob release` makes one, or an update file; with neither, the
    /// update server, and the release the channel offers.
    pub repo: Option<&'a Path>,
    /// The release's version, when the repository has more than one.
    pub version: Option<&'a str>,
    /// Where to stop, for a boot test.
    pub stop: Option<Stop>,
}

/// Says what the stage is doing.
pub(crate) fn say(what: &str) {
    let line = format!("sysupdate: {what}");
    println!("{line}");
    super::request::record(&line);
}

/// Keeps the troubleshoot signatures an update file or repository
/// carries, if they are newer than those in use (ADR 0474): a release
/// brought on a stick brings them as a daily check would.
fn keep_signatures(offered: Option<&[u8]>) {
    if let Some(said) = offered.and_then(crate::troubleshoot::signatures::offered) {
        say(&said);
    }
}

/// Stages the release `asked` names in the spare slot.
///
/// # Errors
///
/// What stopped it, in words for the administrator: the slot state
/// refuses (an update is being tried, or this is not the default), the
/// release is not signed by the trusted root, is not newer, or needs a
/// file its repository lacks, the root has too little room free for the
/// files it changes, or a write failed. The running slot and
/// the slot state are untouched by a stage that fails.
pub fn stage(root: &Root, asked: &Asked<'_>) -> Result<(), Fail> {
    if let Some(about) = root.about(root.running) {
        updates(&about.version)?;
    }
    let _lock = place::lock()?;
    let (copies, state) = place::state(root)?;
    // Refused now, before anything is built, as it would be at the end.
    let next = state.stage(root.running).map_err(|why| fail(why.to_string()))?;
    let spare = root.running.other();

    let (release, store) = match asked.repo {
        Some(repo) => {
            say("checking the release against the root this system trusts");
            let trusted = std::fs::read(TRUSTED_ROOT)
                .map_err(|err| crate::util::failed(&TRUSTED_ROOT, err))?;
            if repo.is_file() {
                let (published, archive) =
                    system_release::updates::open_file(repo, &trusted, asked.version)
                        .map_err(fail)?;
                keep_signatures(published.signatures.as_deref());
                (published.release, Files::Archive(archive))
            } else {
                let published =
                    system_release::repo::open(repo, &trusted, asked.version).map_err(fail)?;
                keep_signatures(published.signatures.as_deref());
                (published.release, Files::Store(Store::at(&repo.join("files"))))
            }
        }
        None => (fetch(root, asked.version)?, Files::Store(Store::at(&online::downloads()))),
    };
    newer(root, &release)?;

    let building = root.path(BUILDING);
    if building.exists() {
        say("removing a slot an earlier stage left half built");
        subvolume::remove(&building)?;
    }
    // Before anything is written: a stage that cannot finish for want of
    // room leaves the slot state and the running slot as they are.
    let changes = changes(&root.slot(root.running), &release)?;
    space::check(changes.bytes, space::free(&root.path(""))?)?;
    say(&format!(
        "building slot {} from slot {} and the release's changes",
        spare.letter().to_ascii_uppercase(),
        root.running.letter().to_ascii_uppercase()
    ));
    subvolume::snapshot_to(&root.slot(root.running), &building, false)?;
    let changed = build(&building, &release, &store, Some(&changes))?;
    say(&format!("wrote {changed} changed files; reading the slot back against the signed list"));
    check(&building, &release)?;
    // The new version starts with the firmware the running one does: a
    // firmware set changes in a stage of its own (ADR 0468).
    let firmware = super::firmware::named(&root.slot(root.running));
    super::firmware::name(&building, firmware.as_ref())?;
    if asked.stop == Some(Stop::Built) {
        say("stopped after building, as --test-stop-after asks");
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    seal(root, &copies, state)?;
    // The boot manager starts the slot from its folder on the EFI system
    // partitions, which is whole before the state names the slot.
    say("writing the slot's startup files on the EFI system partitions");
    esp_slot::put(root, spare, &release)?;
    // Before the state names it, so that no start of it finds the disk's
    // secret sealed to what was in the slot before.
    if let Some(why) = crate::encrypt::follow(root) {
        say(&why);
    }
    // The slot holds them now; the state's snapshot below need not.
    if asked.repo.is_none() {
        online::clear_downloads();
    }

    say("snapshotting the settings and the state, for a fallback");
    let from = root.about(root.running).map_or_default(|about| about.version);
    snapshot_for_fallback(root, &from, &release.version)?;

    let held = finish(root, next)?;
    // Rescue is written from it once it proves itself (ADR 0543).
    let source = match (asked.repo, &store) {
        (Some(_), Files::Archive(archive)) => keep_rescue::Source::File(archive),
        (Some(repo), _) => keep_rescue::Source::Folder(repo),
        (None, _) => keep_rescue::Source::Server,
    };
    keep_rescue::keep(&source, &release);
    if let Some(held) = held {
        say_held(&held);
        return Ok(());
    }
    say(&format!(
        "staged Dukovo {} in slot {}: it starts at the next restart, with {} tries to prove \
         itself, and Dukovo {} starts again if it does not",
        release.version,
        spare.letter().to_ascii_uppercase(),
        slots::state::TRIES,
        root.about(root.running).map_or_else(|| "of the running slot".into(), |a| a.version)
    ));
    Ok(())
}

/// The last write of a stage, where the spare is built, sealed and written
/// on the EFI system partitions: the slot state names it as the update to
/// try ([`offer`]), and `None` is given back. Where only the owner's
/// signature starts a program, the state is left as it is and the spare is
/// noted instead, as what is returned: it is offered by [`offer_held`]
/// once `secureboot sign` has signed its folder.
///
/// # Errors
///
/// If the slot state or the note cannot be written, or the spare does not
/// say its version, which the note names it by.
pub(crate) fn finish(root: &Root, next: slots::State) -> Result<Option<Update>, Fail> {
    finish_with(Path::new(held::FOLDER), own::holds_for_signature(), Update::of_spare(root), || {
        offer(root, next)
    })
}

/// As [`finish`], with the folder of the notes, whether the owner's
/// signature is awaited, what the spare holds, and the write that offers
/// the spare.
fn finish_with(
    folder: &Path,
    awaiting_signature: bool,
    spare: Option<Update>,
    offer: impl FnOnce() -> Result<(), Fail>,
) -> Result<Option<Update>, Fail> {
    if !awaiting_signature {
        offer()?;
        return Ok(None);
    }
    let spare = spare.ok_or_else(|| {
        fail("the spare slot does not say its version (startup/slot.env): it cannot be held".into())
    })?;
    held::hold_update(folder, &spare)
        .map_err(|err| crate::util::failed(&folder.join(held::UPDATE).display(), err))?;
    Ok(Some(spare))
}

/// Writes the slot state `next`, which names the spare as the update to
/// try, and removes the firmware sets no slot names.
fn offer(root: &Root, next: slots::State) -> Result<(), Fail> {
    let (copies, _) = place::state(root)?;
    place::write(&copies, next)?;
    firmware::collect(root);
    Ok(())
}

/// Says that `held` is built and waits for the owner's signature, and
/// tells whoever is signed in.
pub(crate) fn say_held(held: &Update) {
    say(&format!(
        "staged {}, held until it is signed for Secure Boot: run `secureboot sign`",
        held.describe()
    ));
    let ready = "The update is ready: sign it for Secure Boot with `secureboot sign`";
    if let Err(why) = crate::notifyd::send("sysupdate", ready, "", crate::notifyd::Urgency::Normal)
    {
        say(&format!("cannot tell the consoles: {}", why.message));
    }
}

/// Offers the update held for the owner's signature, if one is: the slot
/// state names the spare as the update to try, as the stage that built it
/// would have, and the note is removed. For `secureboot sign`, last, once
/// every boot program on every EFI system partition has the owner's
/// signature.
///
/// The note is checked first: the spare must still hold the version or
/// firmware set it names, and its folder must be on each partition. A note
/// that no longer matches is removed and said, and nothing is offered.
/// Takes the stage's lock, which the caller does not hold.
///
/// Gives what was offered, as `Dukovo 1.2.1 in slot B`, or `None` when
/// nothing was held or the note did not match.
///
/// # Errors
///
/// If the lock is taken, the slot state refuses (an update is being tried,
/// or this is not the default slot) or cannot be written, or a partition
/// cannot be read. The note stays then, and `sign` can be run again.
pub(crate) fn offer_held(root: &Root) -> Result<Option<String>, Fail> {
    let _lock = place::lock()?;
    let folder = Path::new(held::FOLDER);
    let Some(note) = held::update(folder) else { return Ok(None) };
    let spare = root.running.other();
    let files = esp_slot::prepare(&root.path(""), &root.slot(spare), &Listed::Held);
    let names = place::partitions(root)?;
    let partitions: Vec<Disk> = names.iter().map(|name| Disk::of(name)).collect();
    let partitions: Vec<&dyn Partition> = partitions.iter().map(|p| p as &dyn Partition).collect();
    let checked = files.map_err(|why| why.message).and_then(|files| {
        still_holds(&note, spare, Update::of_spare(root).as_ref(), &files, &partitions)
    });
    if let Err(why) = checked {
        held::clear(folder, held::UPDATE)
            .map_err(|err| crate::util::failed(&folder.join(held::UPDATE).display(), err))?;
        say(&format!(
            "the update held for the owner's signature is not offered, and is forgotten: {why}; \
             stage it again"
        ));
        return Ok(None);
    }
    let (_, state) = place::state(root)?;
    let next = state.stage(root.running).map_err(|why| fail(why.to_string()))?;
    offer(root, next)?;
    held::clear(folder, held::UPDATE)
        .map_err(|err| crate::util::failed(&folder.join(held::UPDATE).display(), err))?;
    Ok(Some(note.describe()))
}

/// Why `note` no longer matches, if it does not: the spare slot `spare`,
/// which holds `held_now`, is not what the note names, or its folder, as
/// `files` say it is, is not on each of `partitions`, as the release's or
/// with signatures added.
fn still_holds(
    note: &Update,
    spare: Slot,
    held_now: Option<&Update>,
    files: &[Prepared],
    partitions: &[&dyn Partition],
) -> Result<(), String> {
    let letter = spare.letter().to_ascii_uppercase();
    if note.slot != spare {
        return Err(format!(
            "the note names slot {}, and the spare is slot {letter}",
            note.slot.letter()
        ));
    }
    match held_now {
        Some(now) if now == note => {}
        Some(now) => return Err(format!("slot {letter} holds {} now", now.describe())),
        None => return Err(format!("slot {letter} holds nothing now")),
    }
    for partition in partitions {
        esp_slot::holds(*partition, spare, files)?;
    }
    Ok(())
}

/// Seals the slot built in [`BUILDING`] in the spare's place, read-only.
/// What the spare held, the version before the running one or an update
/// not tried, goes, once no copy of the slot state names it, the older
/// included, so that no start goes to it while it is rebuilt
/// (SlotState.tla).
///
/// # Errors
///
/// If the slot state or a subvolume cannot be written.
pub(crate) fn seal(root: &Root, copies: &[place::Copies], state: slots::State) -> Result<(), Fail> {
    let spare = root.running.other();
    let building = root.path(BUILDING);
    // What an earlier stage held is replaced, and the note names it.
    held::clear(Path::new(held::FOLDER), held::UPDATE)
        .map_err(|err| crate::util::failed(&held::UPDATE, err))?;
    let named = copies
        .iter()
        .flat_map(|esp| [esp.first, esp.second])
        .flatten()
        .any(|copy| copy.names(spare));
    if named {
        say(&format!(
            "slot {} is no longer offered at startup while it is rebuilt",
            spare.letter().to_ascii_uppercase()
        ));
        place::write_both(root, state.forget(spare))?;
    }
    let slot = root.slot(spare);
    if slot.exists() {
        subvolume::remove(&slot)?;
    }
    subvolume::snapshot_to(&building, &slot, true)?;
    subvolume::remove(&building)
}

/// Reads the update server for the release to stage, the channel's or
/// `version`, or the bridge to it, and fetches the files this system
/// lacks (ADR 0466).
fn fetch(root: &Root, version: Option<&str>) -> Result<Release, Fail> {
    let running = running_version(root)?;
    let settings = online::Settings::load()?;
    say(&format!("reading {} against the root this system trusts", settings.server));
    let mut client = online::Client::connect(settings)?;
    let release = match online::plan(&mut client, &running, version)? {
        Plan::Current { offered } => {
            return Err(fail(format!(
                "nothing to stage: {}, and this system runs Dukovo {running}",
                online::offers(&client.settings, version, &offered)
            )));
        }
        Plan::Waiting { offered, day, held } => {
            let why = online::waiting(&offered, day, held.as_deref()).join("; ");
            return Err(fail(format!("Dukovo {offered}: {why}")));
        }
        Plan::Withdrawn { offered, reason } => {
            return Err(fail(format!("Dukovo {offered} was withdrawn: {reason}")));
        }
        Plan::Held { offered, held } => {
            return Err(fail(format!(
                "Dukovo {offered} is held back, as Dukovo {held} is: `update unhold system` lifts \
                 the hold, and `sysupdate stage --version {offered}` takes it now"
            )));
        }
        Plan::Update { offered, from, release } => {
            if release.version != offered {
                say(&format!(
                    "Dukovo {offered} updates only from {from} on: Dukovo {} comes first",
                    release.version
                ));
            }
            release
        }
    };
    let needed = online::needed(&root.slot(root.running), &release)?;
    say(&format!(
        "fetching {} files of Dukovo {}, {}; this system holds the rest",
        needed.fetch.len(),
        release.version,
        online::mib(needed.bytes)
    ));
    online::fetch(&client, &needed)?;
    Ok(release)
}

/// The running slot's version.
pub(crate) fn running_version(root: &Root) -> Result<String, Fail> {
    root.about(root.running)
        .map(|about| about.version)
        .ok_or_else(|| fail("the running slot does not say its version (startup/slot.env)".into()))
}

/// Refuses to update a system of version `running` that is the SDK's test
/// machine (ADR 1243): a release in its place would keep its account and
/// settings, which let anyone in who reaches it.
fn updates(running: &str) -> Result<(), Fail> {
    if is_test_machine(running) {
        return Err(fail(format!(
            "this is the SDK's test machine, Dukovo {running}, which is not updated: a newer SDK \
             has a newer one (`dukovo sdk` on your own computer)"
        )));
    }
    Ok(())
}

/// Refuses a release that is not newer than the running slot's, or one
/// the running version cannot update to directly.
fn newer(root: &Root, release: &Release) -> Result<(), Fail> {
    let running = running_version(root)?;
    let (Some(from), Some(to)) = (Version::parse(&running), Version::parse(&release.version))
    else {
        return Err(fail(format!(
            "cannot compare the versions {} and {}",
            running, release.version
        )));
    };
    // By precedence: a build of the same version is not newer.
    if to <= from {
        return Err(fail(format!(
            "the release is Dukovo {}, not newer than the running {}",
            release.version, running
        )));
    }
    if let Some(oldest) = Version::parse(&release.updates_from)
        && from < oldest
    {
        return Err(fail(format!(
            "Dukovo {} updates only from {} on; stage a release between them first",
            release.version, release.updates_from
        )));
    }
    Ok(())
}

/// Where the files a slot is built from are.
pub enum Files<'a> {
    /// A repository's store, which holds the files an update changes, or
    /// the files fetched from the update server.
    Store(Store),
    /// An update file, which holds the whole release (ADR 0466).
    Archive(Archive),
    /// Rescue, which holds the whole release: its startup folder in
    /// `rescue`, and the rest in `system`, the boot archive it runs from
    /// (ADR 0460).
    Rescue { rescue: &'a Path, system: &'a Path },
}

impl Files<'_> {
    /// Copies `entry`, a file of SHA-256 `sha256`, to `to`.
    fn copy(&self, entry: &Entry, sha256: &str, to: &Path) -> Result<(), Fail> {
        let from = match self {
            Files::Store(store) => store.path(sha256),
            Files::Rescue { rescue, system } => {
                system_release::rescue::source(rescue, system, entry)
            }
            Files::Archive(archive) => {
                let name = format!("files/{sha256}");
                if archive.size(&name).is_none() {
                    return Err(fail(self.missing(entry, sha256)));
                }
                return archive.copy_to(&name, to).map_err(fail);
            }
        };
        if !from.is_file() {
            return Err(fail(self.missing(entry, sha256)));
        }
        std::fs::copy(&from, to).map_err(|err| crate::util::failed(&to.display(), err))?;
        Ok(())
    }

    /// Why `entry`, a file of SHA-256 `sha256`, cannot be had.
    fn missing(&self, entry: &Entry, sha256: &str) -> String {
        match self {
            Files::Store(_) => format!(
                "the repository does not hold /system/{} ({sha256}), which this system's differs \
                 from: it was made for an update from another version",
                entry.path
            ),
            Files::Rescue { .. } => {
                format!("Rescue does not hold /system/{} ({sha256}): it is damaged", entry.path)
            }
            Files::Archive(_) => format!(
                "the update file does not hold /system/{} ({sha256}): it is damaged",
                entry.path
            ),
        }
    }
}

/// Makes the tree at `slot`, a writable snapshot of a slot or empty, the
/// release's: what it does not list is removed, and each file it lists
/// whose contents differ is written from `files`. With `known`, the
/// [`changes`] found in the slot `slot` is a snapshot of, those are the
/// files written, and the others are not read again. Returns how many
/// files were written.
pub fn build(
    slot: &Path,
    release: &Release,
    files: &Files<'_>,
    known: Option<&Changes>,
) -> Result<usize, Fail> {
    let listed: HashSet<&str> = release.files.iter().map(|e| e.path.as_str()).collect();
    // Directories writable while the slot is built; the release's modes
    // come last.
    let mut found = Vec::new();
    walk(slot, "", &mut found)?;
    // A folder comes before what is in it, which goes with it.
    let mut gone: Option<&str> = None;
    for (path, is_dir) in &found {
        if gone.is_some_and(|folder| Path::new(path).starts_with(folder)) {
            continue;
        }
        let full = slot.join(path);
        if !listed.contains(path.as_str()) {
            let removed =
                if *is_dir { std::fs::remove_dir_all(&full) } else { std::fs::remove_file(&full) };
            removed.map_err(|err| crate::util::failed(&full.display(), err))?;
            gone = Some(path);
        } else if *is_dir {
            set_mode(&full, 0o755)?;
        }
    }
    let mut written = 0;
    for entry in &release.files {
        let full = slot.join(&entry.path);
        let there = std::fs::symlink_metadata(&full).ok();
        match entry.kind {
            Kind::Directory => {
                if there.as_ref().is_some_and(|m| !m.is_dir()) {
                    remove(&full)?;
                }
                if !full.is_dir() {
                    std::fs::create_dir(&full)
                        .map_err(|err| crate::util::failed(&full.display(), err))?;
                    set_mode(&full, 0o755)?;
                }
            }
            Kind::Link => {
                let target = entry.target.as_deref().unwrap_or_default();
                let same = std::fs::read_link(&full).is_ok_and(|t| t == Path::new(target));
                if !same {
                    if there.is_some() {
                        remove(&full)?;
                    }
                    std::os::unix::fs::symlink(target, &full)
                        .map_err(|err| crate::util::failed(&full.display(), err))?;
                }
            }
            Kind::File => {
                let (sha256, size) =
                    entry.file().ok_or_else(|| fail(format!("{}: no hash", entry.path)))?;
                let write = match known {
                    Some(changes) => changes.paths.contains(&entry.path),
                    None => !holds(there.as_ref(), &full, sha256, size),
                };
                if write {
                    if there.is_some() {
                        remove(&full)?;
                    }
                    files.copy(entry, sha256, &full)?;
                    written += 1;
                }
                set_mode(&full, entry.mode_bits())?;
            }
        }
    }
    // The directories' own modes, deepest first.
    for entry in release.files.iter().rev().filter(|e| e.kind == Kind::Directory) {
        set_mode(&slot.join(&entry.path), entry.mode_bits())?;
    }
    Ok(written)
}

/// The files of a release that a slot built from a snapshot of another
/// writes, as [`changes`] finds them in that other slot, and their bytes
/// in all.
pub struct Changes {
    /// Each file's path in the release's list.
    paths: HashSet<String>,
    /// The files' sizes added up.
    pub bytes: u64,
}

/// The files of `release` that a slot built from a snapshot of `slot`
/// writes: each that `slot` does not hold as listed, by [`holds`]. Each
/// file of `slot` that the release lists at its size is read once, here,
/// and [`build`] given the result does not read it again.
///
/// # Errors
///
/// If the release lists a file without its hash.
pub fn changes(slot: &Path, release: &Release) -> Result<Changes, Fail> {
    let mut changes = Changes { paths: HashSet::new(), bytes: 0 };
    for entry in release.files.iter().filter(|entry| entry.kind == Kind::File) {
        let (sha256, size) =
            entry.file().ok_or_else(|| fail(format!("{}: no hash", entry.path)))?;
        let full = slot.join(&entry.path);
        let there = std::fs::symlink_metadata(&full).ok();
        if !holds(there.as_ref(), &full, sha256, size) {
            changes.paths.insert(entry.path.clone());
            changes.bytes = changes.bytes.saturating_add(size);
        }
    }
    Ok(changes)
}

/// Whether the file at `full`, whose metadata is `there` if it exists, is
/// the release's file of SHA-256 `sha256` and `size` bytes: the stage
/// leaves it as it is, and writes only a file that is not.
fn holds(there: Option<&std::fs::Metadata>, full: &Path, sha256: &str, size: u64) -> bool {
    there.is_some_and(|m| m.is_file() && m.len() == size)
        && sha256_file(full).is_ok_and(|h| h == sha256)
}

/// Checks the tree at `slot` against the release, file by file, read back
/// from the disk: every entry there, of its kind, each file's SHA-256 and
/// size, each link's target, each mode, and nothing more.
pub fn check(slot: &Path, release: &Release) -> Result<(), Fail> {
    let mut problems = Vec::new();
    for entry in &release.files {
        if let Err(why) = check_entry(&slot.join(&entry.path), entry) {
            problems.push(format!("/system/{}: {why}", entry.path));
        }
    }
    let mut found = Vec::new();
    walk(slot, "", &mut found)?;
    if found.len() != release.files.len() {
        problems.push(format!(
            "the slot holds {} entries, not the release's {}",
            found.len(),
            release.files.len()
        ));
    }
    if problems.is_empty() {
        return Ok(());
    }
    problems.truncate(10);
    Err(fail(format!("the slot read back is not the release: {}", problems.join("; "))))
}

/// Checks one entry of the slot read back.
fn check_entry(full: &Path, entry: &Entry) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(full).map_err(|err| err.to_string())?;
    match entry.kind {
        Kind::Directory if !meta.is_dir() => return Err("not a directory".into()),
        Kind::Link => {
            let target = std::fs::read_link(full).map_err(|err| err.to_string())?;
            if target != Path::new(entry.target.as_deref().unwrap_or_default()) {
                return Err(format!("leads to {}", target.display()));
            }
            return Ok(());
        }
        Kind::File => {
            let (sha256, size) = entry.file().ok_or("no hash")?;
            if !meta.is_file() || meta.len() != size || sha256_file(full)? != sha256 {
                return Err("not the file the release lists".into());
            }
        }
        Kind::Directory => {}
    }
    if meta.permissions().mode() & 0o7777 != entry.mode_bits() {
        return Err(format!("mode {:o}, not {}", meta.permissions().mode() & 0o7777, entry.mode));
    }
    Ok(())
}

/// Every entry beneath `dir`, as paths relative to the slot (`prefix`
/// and on), parents first, and whether each is a directory.
fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, bool)>) -> Result<(), Fail> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map_err(|err| crate::util::failed(&dir.display(), err))?
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names {
        let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        let full = dir.join(&name);
        let is_dir = std::fs::symlink_metadata(&full).is_ok_and(|m| m.is_dir());
        out.push((path.clone(), is_dir));
        if is_dir {
            walk(&full, &path, out)?;
        }
    }
    Ok(())
}

/// Removes what is at `path`: a directory with all it holds, or a file
/// or link.
fn remove(path: &Path) -> Result<(), Fail> {
    let removed = if std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    removed.map_err(|err| crate::util::failed(&path.display(), err))
}

/// Gives `path` the mode `mode`.
fn set_mode(path: &Path, mode: u32) -> Result<(), Fail> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|err| crate::util::failed(&path.display(), err))
}

/// Snapshots `@settings` and `@state`, read-only, into the update's
/// folder in `@snapshots`, in place of an earlier update's, with what
/// the update is: from `from` to `to`, as `sysupdate status` names them
/// (ADR 0454).
pub(crate) fn snapshot_for_fallback(root: &Root, from: &str, to: &str) -> Result<(), Fail> {
    let update = root.path(restore::UPDATE);
    clear_update(&update)?;
    std::fs::create_dir_all(&update).map_err(|err| crate::util::failed(&update.display(), err))?;
    subvolume::snapshot_to(
        &root.path(restore::SETTINGS),
        &update.join(restore::BEFORE_SETTINGS),
        true,
    )?;
    subvolume::snapshot_to(&root.path("@state"), &update.join(restore::BEFORE_STATE), true)?;
    let about = format!(
        "from = {from}\nto = {to}\nslot = {}\nstaged = {}\n",
        root.running.other().letter(),
        crate::util::now_ns() / 1_000_000_000
    );
    let path = update.join(restore::ABOUT);
    std::fs::write(&path, about).map_err(|err| crate::util::failed(&path.display(), err))
}

/// Removes an earlier update's folder: its snapshots, which are
/// subvolumes, then the rest.
pub fn clear_update(update: &Path) -> Result<(), Fail> {
    if !update.exists() {
        return Ok(());
    }
    for name in [restore::BEFORE_SETTINGS, restore::BEFORE_STATE, restore::FAILED_SETTINGS] {
        let path: PathBuf = update.join(name);
        if path.exists() {
            subvolume::remove(&path)?;
        }
    }
    std::fs::remove_dir_all(update).map_err(|err| crate::util::failed(&update.display(), err))
}

/// What the about file of the update's folder says, as `key = value`
/// lines, for `sysupdate status`.
pub fn about_update(root: &Root) -> Option<Vec<(String, String)>> {
    let text = std::fs::read_to_string(root.path(restore::UPDATE).join(restore::ABOUT)).ok()?;
    Some(
        text.lines()
            .filter_map(|line| line.split_once(" = "))
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
    )
}

/// Whether a fallback put the settings from before the update back.
pub fn restored(root: &Root) -> bool {
    root.path(restore::UPDATE).join(restore::RESTORED).exists()
}

#[cfg(test)]
mod tests {
    use system_release::list::About;

    use super::*;

    /// Writes each of `files`, a path under `dir` and its bytes.
    fn tree(dir: &Path, files: &[(&str, &[u8])]) {
        for (path, bytes) in files {
            let full = dir.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, bytes).unwrap();
        }
    }

    #[test]
    fn the_sdks_test_machine_is_not_updated() {
        assert!(updates("1.0.0-alpha.1").is_ok());
        let why = updates("1.0.0-alpha.1-dev").unwrap_err().message;
        assert!(why.contains("the SDK's test machine, Dukovo 1.0.0-alpha.1-dev"), "{why}");
    }

    #[test]
    fn a_stage_writes_only_the_files_the_running_slot_does_not_hold() {
        let base = std::env::temp_dir().join(format!("sysupdate-changes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (running, next) = (base.join("running"), base.join("next"));
        tree(
            &running,
            &[
                ("same", b"kept"),
                ("edited", b"abcd"),
                ("grown", b"ab"),
                ("dropped", b"gone"),
                ("in/side", b"x"),
            ],
        );
        tree(
            &next,
            &[
                ("same", b"kept"),
                ("edited", b"abce"),
                ("grown", b"abc"),
                ("added", b"new!"),
                ("in/side", b"x"),
            ],
        );
        let about = About {
            version: "0.16.0".into(),
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
            toolchain: "1.95.0".into(),
            built: 0,
            updates_from: "0.15.0".into(),
        };
        let release = Release::of_tree(&next, about).unwrap();
        let found = changes(&running, &release).unwrap();
        let _ = std::fs::remove_dir_all(&base);
        let mut paths: Vec<&str> = found.paths.iter().map(String::as_str).collect();
        paths.sort_unstable();
        assert_eq!(paths, ["added", "edited", "grown"]);
        assert_eq!(found.bytes, 4 + 4 + 3);
    }

    #[test]
    fn a_folder_that_the_release_lacks_goes_with_all_that_is_in_it() {
        let base = std::env::temp_dir().join(format!("sysupdate-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (slot, next) = (base.join("slot"), base.join("next"));
        tree(
            &slot,
            &[
                ("commands/ls", b"ls"),
                ("tests/hello", b"x"),
                ("tests/posix/bench", b"x"),
                ("tests/posix/deep/file", b"x"),
                ("tests/posix-more", b"x"),
                ("text", b"kept"),
            ],
        );
        tree(&next, &[("commands/ls", b"ls"), ("tests/hello", b"x"), ("text", b"kept")]);
        let about = About {
            version: "0.16.0".into(),
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
            toolchain: "1.95.0".into(),
            built: 0,
            updates_from: "0.15.0".into(),
        };
        let release = Release::of_tree(&next, about).unwrap();
        let files = Files::Rescue { rescue: &next, system: &next };
        let built = build(&slot, &release, &files, None);
        let mut left = Vec::new();
        walk(&slot, "", &mut left).unwrap();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(built.unwrap(), 0);
        let left: Vec<&str> = left.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(left, ["commands", "commands/ls", "tests", "tests/hello", "text"]);
    }

    fn spare(version: &str) -> Update {
        Update { slot: Slot::B, version: version.into(), firmware: None }
    }

    #[test]
    fn a_stage_that_awaits_no_signature_offers_the_slot_and_writes_no_note() {
        let folder = crate::secureboot::own::testing::scratch("stage-offered");
        let offered = std::cell::Cell::new(false);
        let held = finish_with(&folder, false, Some(spare("1.2.1")), || {
            offered.set(true);
            Ok(())
        })
        .unwrap();
        assert_eq!(held, None);
        assert!(offered.get());
        assert_eq!(held::update(&folder), None);
    }

    #[test]
    fn a_stage_that_awaits_the_owner_s_signature_writes_the_note_and_offers_nothing() {
        let folder = crate::secureboot::own::testing::scratch("stage-held");
        let held = finish_with(&folder, true, Some(spare("1.2.1")), || {
            panic!("the slot state must not change")
        })
        .unwrap();
        assert_eq!(held, Some(spare("1.2.1")));
        assert_eq!(held::update(&folder), Some(spare("1.2.1")));
        // A newer stage replaces the note whole.
        finish_with(&folder, true, Some(spare("1.2.2")), || Ok(())).unwrap();
        assert_eq!(held::update(&folder), Some(spare("1.2.2")));
        // A spare that does not say what it is cannot be held.
        assert!(finish_with(&folder, true, None, || Ok(())).is_err());
    }

    fn files() -> Vec<Prepared> {
        vec![Prepared { name: "startup.efi", bytes: crate::secureboot::own::testing::program(3) }]
    }

    #[test]
    fn a_note_is_kept_while_the_spare_and_its_folder_are_what_it_names() {
        let mut part = esp_slot::fake::Fake::new("vda1");
        let prepared = files();
        esp_slot::put_on(&mut part, Slot::B, &prepared).unwrap();
        let note = spare("1.2.1");
        let at: [&dyn Partition; 1] = [&part];
        assert!(still_holds(&note, Slot::B, Some(&note), &prepared, &at).is_ok());
    }

    #[test]
    fn a_note_that_no_longer_matches_is_refused() {
        let mut part = esp_slot::fake::Fake::new("vda1");
        let prepared = files();
        esp_slot::put_on(&mut part, Slot::B, &prepared).unwrap();
        let note = spare("1.2.1");
        let at: [&dyn Partition; 1] = [&part];
        let refused = |note: &Update, spare: Slot, now: Option<&Update>, at: &[&dyn Partition]| {
            still_holds(note, spare, now, &prepared, at).unwrap_err()
        };
        assert!(refused(&note, Slot::B, Some(&spare("1.2.2")), &at).contains("holds Dukovo 1.2.2"));
        assert!(refused(&note, Slot::B, None, &at).contains("holds nothing"));
        assert!(refused(&note, Slot::A, Some(&note), &at).contains("names slot b"));
        let named = Update { firmware: Some("2026.1".into()), ..spare("1.2.1") };
        assert!(refused(&named, Slot::B, Some(&note), &at).contains("holds Dukovo 1.2.1"));
        let empty = esp_slot::fake::Fake::new("vdb1");
        assert!(refused(&note, Slot::B, Some(&note), &[&part, &empty]).contains("not there"));
        let mut other = esp_slot::fake::Fake::new("vdc1");
        let changed = [Prepared { name: "startup.efi", bytes: b"other".to_vec() }];
        esp_slot::put_on(&mut other, Slot::B, &changed).unwrap();
        assert!(refused(&note, Slot::B, Some(&note), &[&other]).contains("not the file"));
    }
}
