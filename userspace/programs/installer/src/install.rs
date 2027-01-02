// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The install itself, step by step, as the approved design lists the
//! steps (ADR 0309): check the release's signatures, partition the disk,
//! make its filesystems and subvolumes, copy the system into its slot,
//! checking every file, write the settings and accounts, put the boot
//! loaders on the disk with the start settings that start the slot (ADR
//! 0307), and save the answers and the install log in the new system. The
//! boot manager starts a UEFI machine and GRUB a BIOS one, and each disk
//! has both sets of files, so that it starts on either. Next to Windows,
//! its volume is shrunk before the disk is partitioned, and the firmware's
//! boot entry for Dukovo comes first, whose menu starts Windows too (ADR
//! 0314). The mirror layout gives two disks the same partitions and boot
//! loaders, and makes their roots one Btrfs RAID1 (ADR 0315). An
//! encrypted install makes each root partition a LUKS2 volume and the
//! Btrfs on its unlocked device (ADR 0978). Each step
//! runs the system's own tools (resize-ntfs, rdisk, mkfs-fat, mkswap,
//! mkfs-btrfs, device, balance, mount, subvolume, rgrub-setup and
//! boot-setup), so the log shows each command as it ran.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use system_release::list::Release;

use crate::answers::{Answers, Change, Format, Layout, Role};
use crate::bundles::Coming;
use crate::copy;
use crate::disks;
use crate::encryption::{self, Volumes};
use crate::features;
use crate::log::{Log, Step};
use crate::machine::{self, DiskInfo};
use crate::messages::{self, Arg};
use crate::plan;
use crate::settings::{self, Target};

/// The root a system trusts releases by (system-release(8)).
pub const TRUSTED_ROOT: &str = "/system/resources/updates/root.json";

/// Where the installer keeps its layout files and mounts the new disk.
pub(crate) const WORK: &str = "/tmp/install";

/// The label of the FAT32 filesystem on the EFI system partitions it
/// makes, and Repair startup makes again.
pub(crate) const ESP_LABEL: &str = "DUKOVO_EFI";

/// The Dukovo root's subvolumes, as `./ob image` makes them, but for the
/// slot, which is copied into `@system.new` and kept read-only as
/// `@system.a`.
const SUBVOLUMES: [&str; 6] =
    ["@settings", "@state", "@applications", "@users", "@shared", "@snapshots"];

/// Where the release was found and what it is.
pub struct Source {
    /// The repository: the `release` folder of the stick's DUKOVO_LIVE
    /// partition or of the install DVD.
    pub repo: PathBuf,
    /// The disk the live system started from, the stick or the DVD's
    /// drive, which is never installed onto.
    pub stick: Option<String>,
    /// Whether that is the install DVD's drive, which the messages call a
    /// disc.
    pub disc: bool,
    /// The release, its signatures checked.
    pub release: Release,
}

impl Source {
    /// What the messages call the medium the live system started from:
    /// `disc` for the install DVD, `stick` otherwise.
    #[must_use]
    pub fn medium(&self) -> &'static str {
        if self.disc { "disc" } else { "stick" }
    }
}

/// A disk the install changes: what it is now, the change, and the
/// table it has after.
struct Planned {
    disk: DiskInfo,
    change: Change,
    after: disk::Table,
}

/// The install's partitions, by their names in `/devices`: the disks
/// that start the system, the root, and the mirror layout's second root.
struct Parts {
    /// The target, then the mirror layout's second disk: each gets the
    /// boot loaders and the menu, so that either starts the system alone.
    boot: Vec<BootDisk>,
    root: String,
    /// The second disk's root partition, which the root's Btrfs takes as
    /// its mirror.
    mirror: Option<String>,
}

/// A disk that starts the system: its EFI system partition, and whether
/// it has a BIOS boot partition for GRUB.
pub(crate) struct BootDisk {
    pub(crate) disk: String,
    pub(crate) efi: String,
    pub(crate) bios_boot: bool,
}

/// GRUB's environment block on the EFI system partition, where the menu
/// keeps the entry chosen last: 1024 bytes, as `grub-editenv` makes it.
const GRUBENV: &str = "boot/grub/grubenv";

/// Finds the release, in `release` or on the stick or DVD, and checks it
/// against the root the system trusts: every signature and version, and
/// the list's hash. Its files are checked as they are copied. A
/// repository that lists several releases names the one to install in
/// its `version` file.
///
/// # Errors
///
/// If there is no release, or it is not signed by the trusted root.
pub fn find_release(release: Option<&Path>, log: &mut Log) -> Result<Source, String> {
    log.step(Step::Release);
    let (repo, medium) = match release {
        Some(dir) => (dir.to_path_buf(), disks::live_medium().ok()),
        None => {
            let medium = disks::live_medium()?;
            (medium.mounted.join("release"), Some(medium))
        }
    };
    let disc = medium.as_ref().is_some_and(|medium| medium.disc);
    let stick = medium.map(|medium| medium.disk);
    let root =
        fs::read(TRUSTED_ROOT).map_err(|err| format!("the trusted root {TRUSTED_ROOT}: {err}"))?;
    // The project's sticks carry the update server's metadata, which lists
    // every release it offers, and name their own (ADR 0779).
    let opened = system_release::repo::open_named(&repo, &root, None)?;
    log.note(&format!(
        "release {} ({}), built {} from commit {}, {} files of {} MiB, in {}",
        opened.release.version,
        &opened.name[..16],
        opened.release.built,
        opened.release.commit,
        opened.release.files.iter().filter(|entry| entry.file().is_some()).count(),
        opened.release.bytes() >> 20,
        repo.display()
    ));
    Ok(Source { repo, stick, disc, release: opened.release })
}

/// The program a slot's startup opens an encrypted root with.
const UNLOCKER: &str = "/system/commands/unlock-root";

/// Installs the release onto the disk the answers name. With `speech`, the
/// installer was started with speech, and the installed system's boot menu
/// speaks from its first start (`start_speech`). An encrypted disk gets a
/// keyslot for `recovery`, the recovery key's text, if a person is there to
/// be shown it. Secure Boot is turned on last, if the answers ask.
///
/// # Errors
///
/// The step that failed and why. The disk is then not ready to start:
/// the installer must run again.
pub fn install(
    answers: &Answers,
    source: &Source,
    speech: bool,
    recovery: Option<&str>,
    log: &mut Log,
) -> Result<(), String> {
    let disk = answers.target();
    log.installing(&answers.disks(), &source.release.version);
    log.step(Step::Disk);
    // The live system is the release copied: what it lacks, the new
    // system would too, and this is the last moment nothing is written.
    features::check(answers, Path::new("/system"))?;
    if answers.encryption.is_some() {
        encryption::check(machine::boot_entries(), Path::new(UNLOCKER).is_file())?;
    }
    let coming = Coming::find(answers, &source.release, &source.repo)?;
    let planned = plan_disks(answers, source, coming.room())?;
    fs::create_dir_all(WORK).map_err(|err| format!("making {WORK}: {err}"))?;
    shrink(&planned, log)?;
    let mut parts = partition(&planned, disk, log)?;
    format(&planned, disk, answers.encryption.is_some(), log)?;
    let mut volumes = encrypt(answers, &mut parts, recovery, log)?;
    let done = on_root(answers, (source, &coming), &parts, volumes.as_mut(), speech, log);
    // Locked again whatever happened, so that a second try finds the disks
    // free.
    if let Some(volumes) = &volumes {
        volumes.lock(log);
    }
    done
}

/// Encrypts the root partitions of `parts`, if the answers say, and names
/// their unlocked devices in `parts` in their place.
fn encrypt(
    answers: &Answers,
    parts: &mut Parts,
    recovery: Option<&str>,
    log: &mut Log,
) -> Result<Option<Volumes>, String> {
    let Some(wanted) = &answers.encryption else { return Ok(None) };
    log.step(Step::Encrypt);
    let roots: Vec<&str> =
        std::iter::once(parts.root.as_str()).chain(parts.mirror.as_deref()).collect();
    let volumes = Volumes::make(&roots, wanted, recovery, log)?;
    parts.root = encryption::unlocked(&parts.root);
    parts.mirror = parts.mirror.as_deref().map(encryption::unlocked);
    Ok(Some(volumes))
}

/// Makes the root's Btrfs if it is on `volumes`, which [`format`] left, and
/// fills it.
fn on_root(
    answers: &Answers,
    (source, coming): (&Source, &Coming),
    parts: &Parts,
    mut volumes: Option<&mut Volumes>,
    speech: bool,
    log: &mut Log,
) -> Result<(), String> {
    if volumes.is_some() {
        log.run("mkfs-btrfs", &root_mkfs(&path(&disks::device(&parts.root))))?;
    }
    let root = Path::new(WORK).join("root");
    mount(&parts.root, &root, &["-t", "btrfs", "-o", "compress"], log)?;
    let done = mirror(parts, &root, log)
        .and_then(|()| match volumes.as_deref_mut() {
            Some(volumes) => volumes.holds(answers, &btrfs_uuid(&parts.root)?, speech),
            None => Ok(()),
        })
        .and_then(|()| fill_root(answers, (source, coming), parts, volumes, &root, speech, log));
    // The root is unmounted whatever happened, so that its writes reach
    // the disk and the installer can run again.
    let unmounted = run_when_free(log, "umount", &[&path(&root)]);
    done.and(unmounted)
}

/// The arguments of mkfs-btrfs(8) that make the root on `device`.
fn root_mkfs(device: &str) -> [&str; 4] {
    ["-f", "-L", "dukovo-root", device]
}

/// The command that turns Secure Boot on with Dukovo's certificate and
/// Microsoft's, which the firmware's setup mode lets it, as the answers
/// ask.
const ENROLL: [&str; 4] = ["enroll", "dukovo", "--microsoft", "--yes"];

/// Turns Secure Boot on if the answers ask, after the install and before
/// the restart, and says how it went in the log and on the last page.
/// What fails, a firmware that is not in setup mode among it, does not fail
/// the install: the system then starts with Secure Boot off, as it was.
/// Whether it is on from the next start.
fn secure_boot(answers: &Answers, log: &mut Log) -> bool {
    secure_boot_by(answers, log, |log| log.run("secureboot", &ENROLL))
}

/// As [`secure_boot`], with `enroll` the command that turns it on.
fn secure_boot_by(
    answers: &Answers,
    log: &mut Log,
    enroll: impl FnOnce(&mut Log) -> Result<String, String>,
) -> bool {
    if !answers.secure_boot {
        return false;
    }
    log.note(&messages::text("secure-boot-enrolling"));
    let outcome = match enroll(log) {
        Ok(_) => Ok(messages::text("secure-boot-done")),
        Err(why) => Err(messages::with("secure-boot-failed", &[("why", Arg::Text(&why))])),
    };
    let is_on = outcome.is_ok();
    log.secure_boot(outcome);
    is_on
}

/// Works out the change of each disk the answers' layout touches (ADR
/// 0311), and checks it against the disk as it is now: each a whole disk
/// that is not the stick, each change fitting, the root on a GPT and big
/// enough for the release, `room` more for the bundles that come with it,
/// and room to spare.
fn plan_disks(answers: &Answers, source: &Source, room: u64) -> Result<Vec<Planned>, String> {
    let target =
        machine::read_disk(answers.target()).map_err(|why| format!("disk.target: {why}"))?;
    let header = if answers.encryption.is_some() { encryption::HEADER } else { 0 };
    let root_bytes = source.release.bytes() + room + plan::ROOM + header;
    let swap_gib = answers.disk.swap_gib;
    let changes = match answers.disk.layout {
        Layout::Guided => vec![plan::guided(&target, swap_gib)?],
        Layout::Free => vec![plan::free_space(&target, swap_gib, root_bytes)?],
        Layout::Manual => answers.disk.changes.clone(),
        Layout::Beside => {
            let space = u64::from(answers.disk.space_gib.unwrap_or(0)) << 30;
            let entries = machine::boot_entries();
            vec![
                plan::beside(&target, entries, swap_gib, space, root_bytes)
                    .map_err(|why| format!("disk: {why}"))?,
            ]
        }
        Layout::Mirror => {
            let name = answers.mirror().ok_or("disk.mirror: no second disk")?;
            let second = machine::read_disk(name).map_err(|why| format!("disk.mirror: {why}"))?;
            plan::mirror(&target, &second, swap_gib, root_bytes)
                .map_err(|why| format!("disk: {why}"))?
                .into()
        }
    };
    let mut planned = Vec::new();
    for change in changes {
        let disk = if change.disk == target.name {
            target.clone()
        } else {
            machine::read_disk(&change.disk).map_err(|why| format!("disk.changes: {why}"))?
        };
        if source.stick.as_deref() == Some(disk.name.as_str()) {
            return Err(format!("disk: {} is the install stick this system runs from", disk.name));
        }
        let after = plan::after(&disk, &change).map_err(|why| format!("disk: {why}"))?;
        planned.push(Planned { disk, change, after });
    }
    let on_target = planned.iter().find(|p| p.disk.name == target.name);
    let root = on_target.and_then(|p| {
        let part = p.change.partitions.iter().find(|part| part.role == Role::Root)?;
        p.after.get(part.number).map(|root| (p, root.sectors() * u64::from(p.after.sector_size)))
    });
    let Some((p, bytes)) = root else {
        return Err(format!("disk: no root partition on the target, {}", target.name));
    };
    if p.after.scheme != disk::Scheme::Gpt {
        return Err(format!(
            "disk: {} has an MBR table, and Dukovo's disk needs a GPT",
            target.name
        ));
    }
    plan::check_bios_boot(&target.name, &p.after).map_err(|why| format!("disk: {why}"))?;
    if bytes < root_bytes {
        return Err(format!(
            "disk.target: the root on {} holds {} MiB, and this install needs {} MiB",
            target.name,
            bytes >> 20,
            root_bytes.div_ceil(1 << 20)
        ));
    }
    Ok(planned)
}

/// Shrinks Windows' volume, on a disk whose change shrinks its partition,
/// with resize-ntfs(8): checked before and after, its files kept. The
/// volume is left marked for Windows to check at its next start, as after
/// `ntfsresize`; the partition is shrunk to match when the table is
/// written.
fn shrink(planned: &[Planned], log: &mut Log) -> Result<(), String> {
    for p in planned {
        let Some(shrink) = p.change.shrink else { continue };
        log.step(Step::Shrink);
        let partition = disks::partition(&p.disk.name, shrink.number);
        let device = path(&disks::device(&partition));
        let bytes = shrink.sectors * u64::from(p.disk.sector_size);
        log.note(&format!(
            "shrinking Windows' volume on {partition} to {bytes} bytes ({} MiB)",
            bytes >> 20
        ));
        log.run("resize-ntfs", &["--check", &device])?;
        log.run("resize-ntfs", &["--no-progress-bar", "--size", &bytes.to_string(), &device])?;
        log.run("resize-ntfs", &["--check", &device])?;
    }
    Ok(())
}

/// Writes each disk's new table with rdisk(8), from a layout file that
/// gives every new partition's place, and waits for its partitions.
fn partition(planned: &[Planned], target: &str, log: &mut Log) -> Result<Parts, String> {
    log.step(Step::Partition);
    for p in planned {
        let name = &p.disk.name;
        let layout = Path::new(WORK).join(format!("layout-{name}.json"));
        let text = plan::layout_text(&p.disk, &p.change)?;
        fs::write(&layout, &text).map_err(|err| format!("writing {}: {err}", layout.display()))?;
        log.note(&format!("{}: {}", layout.display(), text.split_whitespace().collect::<String>()));
        log.run("rdisk", &["--script", &path(&layout), &path(&disks::device(name))])?;
        for part in &p.change.partitions {
            let partition = disks::partition(name, part.number);
            match p.after.get(part.number) {
                // In 512-byte sectors, as the kernel counts.
                Some(made) => {
                    let first = made.first * u64::from(p.after.sector_size) / 512;
                    disks::wait_for_start(&partition, first)?;
                }
                None => disks::wait_for(&partition)?,
            }
        }
    }
    let p = planned.iter().find(|p| p.disk.name == target).ok_or("the target is not changed")?;
    let root = numbered(p, Role::Root).ok_or("no root partition")?;
    let mut parts =
        Parts { boot: vec![boot_disk(p)?], root: disks::partition(target, root), mirror: None };
    // The mirror layout's second disk has a root too, and starts the
    // system as the target does.
    for other in planned.iter().filter(|other| other.disk.name != target) {
        if let Some(number) = numbered(other, Role::Root) {
            parts.mirror = Some(disks::partition(&other.disk.name, number));
            parts.boot.push(boot_disk(other)?);
        }
    }
    Ok(parts)
}

/// The number of the partition for `role` that `p`'s change makes or
/// formats, if it has one.
fn numbered(p: &Planned, role: Role) -> Option<u32> {
    p.change.partitions.iter().find(|part| part.role == role).map(|part| part.number)
}

/// The disk `p` changes as one that starts the system.
fn boot_disk(p: &Planned) -> Result<BootDisk, String> {
    let name = &p.disk.name;
    let efi = numbered(p, Role::Efi).ok_or_else(|| format!("no EFI system partition on {name}"))?;
    let bios_boot = disk::types::parse("bios-boot", disk::Scheme::Gpt);
    Ok(BootDisk {
        disk: name.clone(),
        efi: disks::partition(name, efi),
        bios_boot: p.after.partitions.iter().any(|part| Some(part.kind) == bios_boot),
    })
}

/// Makes the filesystems each change asks for: FAT32 on the EFI system
/// partition, swap, the root's Btrfs on the `target`, and those of data
/// partitions. The mirror layout's second root is left for [`mirror`], and
/// an `encrypted` root for [`on_root`].
fn format(planned: &[Planned], target: &str, encrypted: bool, log: &mut Log) -> Result<(), String> {
    log.step(Step::Format);
    for p in planned {
        for part in &p.change.partitions {
            if part.role == Role::Root && (encrypted || p.disk.name != target) {
                continue;
            }
            let device = path(&disks::device(&disks::partition(&p.disk.name, part.number)));
            let (program, args): (&str, &[&str]) = match (part.role, part.format) {
                (Role::Efi, _) => ("mkfs-fat", &["-F", "32", "-n", ESP_LABEL]),
                (Role::Swap, _) => ("mkswap", &["-L", "swap"]),
                (Role::Root, _) => {
                    log.run("mkfs-btrfs", &root_mkfs(&device))?;
                    continue;
                }
                (Role::Data, Some(Format::Fat32)) => ("mkfs-fat", &["-F", "32"]),
                (Role::Data, Some(Format::Exfat)) => ("mkfs-exfat", &[]),
                (Role::Data, Some(Format::Btrfs)) => ("mkfs-btrfs", &["-f"]),
                (Role::BiosBoot, _) | (Role::Data, None) => continue,
            };
            let mut args = args.to_vec();
            args.push(&device);
            log.run(program, &args)?;
        }
    }
    Ok(())
}

/// Makes the root's Btrfs, mounted at `root`, a RAID1 of two disks, for
/// the mirror layout: device(8) adds the second disk's root partition,
/// and balance(8) converts the chunks the new filesystem has, of data,
/// metadata and the chunk tree, to RAID1, a copy on each disk. The root
/// is all but empty, so the balance moves a few MiB; every chunk written
/// after is RAID1 too. Either disk then holds every byte, and the system
/// starts from either alone (ADR 0153).
fn mirror(parts: &Parts, root: &Path, log: &mut Log) -> Result<(), String> {
    let Some(second) = &parts.mirror else { return Ok(()) };
    log.step(Step::Mirror);
    let root = path(root);
    // -f: the partition is new, but may hold an earlier install's root.
    log.run("device", &["add", "-f", &path(&disks::device(second)), &root])?;
    log.run("balance", &["start", "-dconvert=raid1", "-mconvert=raid1", &root])?;
    log.note(&format!("the root is a Btrfs RAID1 of {} and {second}", parts.root));
    Ok(())
}

/// Fills the mounted root: subvolumes, the system and the bundles that come
/// with it, settings, GRUB, and the saved answers and log.
fn fill_root(
    answers: &Answers,
    (source, coming): (&Source, &Coming),
    parts: &Parts,
    volumes: Option<&mut Volumes>,
    root: &Path,
    speech: bool,
    log: &mut Log,
) -> Result<(), String> {
    log.step(Step::Subvolumes);
    for name in SUBVOLUMES.iter().chain(&["@system.new"]) {
        log.run("subvolume", &["create", &path(&root.join(name))])?;
    }
    copy_system(source, coming, root, log)?;
    log.step(Step::Settings);
    let target = Target {
        slot: &root.join("@system.a"),
        settings: &root.join("@settings"),
        state: &root.join("@state"),
    };
    settings::write(answers, &target)?;
    features::turn_on(answers, &target, log)?;
    features::set_web_console(answers, &target, log)?;
    features::set_graphical_sign_in(answers, &target, log)?;
    let console = answers.serial_console(machine::on_serial_console());
    install_startup(parts, root, console, speech, log)?;
    install_rescue(&parts.boot, source, log)?;
    let is_new_to_secure_boot = secure_boot(answers, log);
    if let (Some(volumes), Some(wanted)) = (volumes, &answers.encryption) {
        volumes.keep(wanted, target.state, target.slot, is_new_to_secure_boot, log)?;
    }
    save(answers, &target, log)
}

/// Copies the release into `@system.new`, checking every file, then
/// keeps it as the read-only slot `@system.a`; then the files of the
/// bundles that come with it, `coming`, into its state.
fn copy_system(source: &Source, coming: &Coming, root: &Path, log: &mut Log) -> Result<(), String> {
    log.step(Step::Copy);
    let new = root.join("@system.new");
    let system = source.release.bytes();
    let total = system + coming.bytes();
    let copied =
        copy::release(&source.repo, &source.release, &new, &mut |done| log.copied(done, total))?;
    log.note(&format!(
        "copied {} files of {} MiB, each matching the signed list",
        copied.files,
        copied.bytes >> 20
    ));
    log.run("subvolume", &["snapshot", "-r", &path(&new), &path(&root.join("@system.a"))])?;
    run_when_free(log, "subvolume", &["delete", &path(&new)])?;
    coming.copy(&root.join("@state"), log, &mut |log, done| log.copied(system + done, total))
}

/// Puts the boot loaders on each disk that starts the system
/// ([`Parts::boot`]): GRUB for a BIOS, if the disk has a BIOS boot
/// partition, and the boot manager on its EFI system partition for UEFI,
/// with the start settings that start slot A, which name the root by its
/// Btrfs UUID (ADR 0307). The two disks of a mirror have one UUID, so
/// either one's settings find the root on whichever disk is there. With
/// `serial_console`, the Dukovo entries start the kernel with `console=`
/// for the serial port the installer runs on, `console=ttyS0` on any
/// other, so that the system's sign-in is on that port too (ADRs 0318 and
/// 0480), and serial(8) writes the serial console's settings beside it,
/// which the boot loaders read, so that the port keeps the line the install
/// ran at (ADR 0481). With `speech`, the boot menu speaks from the first
/// start. Where the firmware's variables can be written, its entry for
/// Dukovo is made, first, for the first disk.
fn install_startup(
    parts: &Parts,
    root: &Path,
    serial_console: bool,
    speech: bool,
    log: &mut Log,
) -> Result<(), String> {
    log.step(Step::Startup);
    let uuid = btrfs_uuid(&parts.root)?;
    let slot = root.join("@system.a");
    let template = slot.join("boot/grub/installed.cfg");
    let menu =
        fs::read_to_string(&template).map_err(|err| format!("{}: {err}", template.display()))?;
    let console = serial_console.then(machine::serial_console_flag);
    let menu = fill_menu(&menu, &uuid, console.as_deref());
    if let Some(flag) = &console {
        log.note(&format!("the system keeps a console on the serial port: {flag}"));
    }
    let serial = serial_arguments(serial_console);
    let startup = Startup {
        slot: &slot,
        root,
        uuid: &uuid,
        menu: &menu,
        console: console.as_deref(),
        serial: &serial,
        keep_serial: false,
        speech,
    };
    let entries = machine::boot_entries();
    for (number, disk) in parts.boot.iter().enumerate() {
        startup_on(disk, &startup, entries && number == 0, log)?;
    }
    log.note(&format!("the start settings name the root {uuid}"));
    Ok(())
}

/// The installed system's menu, from the slot's template `template`: its
/// root `uuid`, and the serial console's kernel flag `console`, if it
/// keeps one, in their placeholders.
pub(crate) fn fill_menu(template: &str, uuid: &str, console: Option<&str>) -> String {
    let console = console.map_or_default(|flag| format!(" {flag}"));
    template.replace("@ROOT_UUID@", uuid).replace("@CONSOLE@", &console)
}

/// The serial(8) arguments that write the serial console's settings of a
/// system with a console on a serial port, if `serial_console`: the port
/// the installer runs on at the line it runs at, or the first port at the
/// kernel log's line when the installer is on a screen and the answers ask
/// for a serial console. Without one, the firmware's console port is the
/// console, if it names one (ADR 0481).
pub(crate) fn serial_arguments(serial_console: bool) -> Vec<String> {
    if !serial_console {
        return vec!["console".to_string(), "auto".to_string()];
    }
    let (port, options) = match machine::serial_port() {
        Some(port) => (port, machine::serial_options()),
        None => ("ttyS0".to_string(), None),
    };
    let options = options.unwrap_or_else(|| "115200n8".to_string());
    vec!["console".to_string(), format!("{port},{options}")]
}

/// What [`startup_on`] puts on a disk besides the boot loaders.
pub(crate) struct Startup<'a> {
    /// The slot whose GRUB, menu and Rescue entry are used.
    pub(crate) slot: &'a Path,
    /// The root's top level, mounted: the slots `boot-setup` reads.
    pub(crate) root: &'a Path,
    /// The root's Btrfs UUID.
    pub(crate) uuid: &'a str,
    /// The menu GRUB reads, filled in for the root.
    pub(crate) menu: &'a str,
    /// The serial console's kernel flag, if the system keeps one.
    pub(crate) console: Option<&'a str>,
    /// The serial(8) arguments that write the serial console's settings.
    pub(crate) serial: &'a [String],
    /// Whether a partition that has serial console settings keeps them, as
    /// a repair of a system's startup keeps what the system had.
    pub(crate) keep_serial: bool,
    /// Whether the installer or Repair startup was started with speech: the
    /// boot menu then speaks from the start. Without it, `boot-setup` keeps
    /// what the partition's start settings say, which a new install has off.
    pub(crate) speech: bool,
}

/// Puts the boot loaders and the start settings of `startup` on `disk`:
/// GRUB from the slot for a BIOS where the disk has a BIOS boot partition,
/// the boot manager, the slot's startup files and the start settings on its
/// EFI system partition for UEFI (boot-setup(8)), and `menu` with GRUB's
/// environment block and both copies of the slot state beside them: slot
/// A, the only one, started (ADR 0452). With `entry_first`, the firmware's
/// entry for Dukovo is made too, and put first. Each disk of a mirror has
/// its own copies, which the system keeps in step.
pub(crate) fn startup_on(
    disk: &BootDisk,
    startup: &Startup,
    entry_first: bool,
    log: &mut Log,
) -> Result<(), String> {
    let images = path(&startup.slot.join("boot/grub"));
    if disk.bios_boot {
        log.run("rgrub-setup", &["-d", &images, &path(&disks::device(&disk.disk))])?;
    } else {
        log.note(&format!(
            "{} has no BIOS boot partition: it starts by UEFI only, with no GRUB for a BIOS",
            disk.disk
        ));
    }
    boot_setup(disk, startup, entry_first, log)?;
    let esp = Path::new(WORK).join("esp");
    mount(&disk.efi, &esp, &["-t", "fat"], log)?;
    let written = settings::make_dir(&esp.join("boot/grub"), 0o755)
        .and_then(|()| settings::write_file(&esp.join("boot/grub/grub.cfg"), startup.menu, 0o644));
    // The menu remembers the entry chosen last in GRUB's environment
    // block, which must be there, whole, for GRUB to write it.
    let environment =
        written.and_then(|()| settings::write_file(&esp.join(GRUBENV), &grub_environment(), 0o644));
    let state = environment.and_then(|()| {
        let block = slot_state();
        slots::state::COPIES
            .iter()
            .try_for_each(|copy| settings::write_file(&esp.join(copy), &block, 0o644))
    });
    // Rescue's entry, which shows once Rescue's files are beside it, and
    // its count of starts not seen through (ADR 0460).
    let rescue = state.and_then(|()| {
        let entry = startup.slot.join("boot/grub/rescue.cfg");
        let text =
            fs::read_to_string(&entry).map_err(|err| format!("{}: {err}", entry.display()))?;
        settings::write_file(&esp.join("boot/grub/rescue.cfg"), &text, 0o644)?;
        let count = slots::rescue::encode(0);
        let count = String::from_utf8(count.to_vec()).expect("the count is ASCII");
        settings::write_file(&esp.join(slots::rescue::COUNT), &count, 0o644)
    });
    let settings =
        rescue.and_then(|()| serial_settings(&esp, startup.serial, startup.keep_serial, log));
    let unmounted = run_when_free(log, "umount", &[&path(&esp)]);
    settings.and(unmounted)
}

/// Puts the boot manager, each slot's startup folder and the start settings
/// on the EFI system partition of `disk`, as boot-setup(8) does.
fn boot_setup(
    disk: &BootDisk,
    startup: &Startup,
    entry_first: bool,
    log: &mut Log,
) -> Result<(), String> {
    let partition = path(&disks::device(&disk.efi));
    for arguments in boot_setup_arguments(&partition, startup, entry_first) {
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        log.run("boot-setup", &arguments)?;
    }
    Ok(())
}

/// The arguments of each boot-setup(8) command that puts `startup` on
/// `partition`, in the order they run: each slot's startup folder, the
/// start settings, then the boot manager, with the firmware's entry for it
/// first if `entry_first`. The start settings carry `--speech on` when
/// `startup` has speech, and nothing about speech otherwise. The boot manager comes last, so that an install
/// that stops part way never leaves a firmware entry, or the fallback path,
/// starting a boot manager with nothing to start.
fn boot_setup_arguments(partition: &str, startup: &Startup, entry_first: bool) -> [Vec<String>; 3] {
    let entry = if entry_first { "first" } else { "none" };
    let mut settings = vec!["settings".to_string(), "--root".to_string(), startup.uuid.to_string()];
    if let Some(flag) = startup.console {
        settings.extend(["--console".to_string(), flag.to_string()]);
    }
    // The release's own timeout and machine flags, which `ob` filled into
    // the slot's menu, start the boot manager's entries as they start GRUB's.
    if let Some(flags) = menu_value(startup.menu, "dukovo_cmdline").filter(|f| !f.is_empty()) {
        settings.extend(["--cmdline".to_string(), flags.to_string()]);
    }
    if let Some(seconds) = menu_value(startup.menu, "dukovo_timeout") {
        settings.extend(["--timeout".to_string(), seconds.to_string()]);
    }
    if startup.speech {
        settings.extend(["--speech".to_string(), "on".to_string()]);
    }
    settings.push(partition.to_string());
    [
        ["slots", "--root", &path(startup.root), partition].map(String::from).to_vec(),
        settings,
        ["put", "--entry", entry, partition].map(String::from).to_vec(),
    ]
}

/// What the filled menu `menu` sets `name` to, in a line `set name=…`
/// (installed.cfg.in), without its quotes.
fn menu_value<'m>(menu: &'m str, name: &str) -> Option<&'m str> {
    menu.lines().find_map(|line| {
        let value = line.trim().strip_prefix("set ")?.strip_prefix(name)?.strip_prefix('=')?;
        Some(value.trim().trim_matches('"').trim())
    })
}

/// Writes the serial console's settings on the EFI system partition
/// mounted at `esp`, as serial(8) with arguments `serial` does, unless
/// `keep` and it has them.
fn serial_settings(esp: &Path, serial: &[String], keep: bool, log: &mut Log) -> Result<(), String> {
    if keep && esp.join(slots::serial::PATH).is_file() {
        return Ok(());
    }
    let esp = path(esp);
    let mut arguments: Vec<&str> = serial.iter().map(String::as_str).collect();
    arguments.extend(["--esp", &esp]);
    log.run("serial", &arguments).map(|_| ())
}

/// Puts Rescue of the release on the EFI system partition of each of
/// the `boot` disks that start the system (ADR 0460): its startup
/// folder, its boot archive and its signed list, each file checked
/// against the list as it is written, so that the machine can be
/// repaired, and its system put back, with no stick. A partition it does
/// not fit leaves the system without it, which the log says. Repair
/// startup puts it back on a partition it made again (ADR 0503).
pub(crate) fn install_rescue(
    boot: &[BootDisk],
    source: &Source,
    log: &mut Log,
) -> Result<(), String> {
    log.step(Step::Rescue);
    let store = system_release::store::Store::at(&source.repo.join("files"));
    let file = |entry: &system_release::list::Entry| {
        store.path(entry.file().map_or("", |(sha256, _)| sha256))
    };
    let esp = Path::new(WORK).join("esp");
    for disk in boot {
        mount(&disk.efi, &esp, &["-t", "fat"], log)?;
        let written = system_release::rescue::write(&esp, &source.repo, &source.release, &file);
        let unmounted = run_when_free(log, "umount", &[&path(&esp)]);
        unmounted?;
        // A partition too small for it, as a layout made by hand can
        // have, leaves the system without Rescue, not uninstalled.
        match written {
            Ok(written) => log.note(&format!(
                "Rescue of Dukovo {} on {}: {} files of {} MiB, each matching the signed list",
                source.release.version,
                disk.efi,
                written.files,
                written.bytes >> 20
            )),
            Err(why) => log.note(&format!(
                "Rescue could not be put on {}: {why}; the system starts without it",
                disk.efi
            )),
        }
    }
    Ok(())
}

/// A copy of the slot state an install leaves: slot A, the only one, as
/// text, as GRUB's environment blocks are.
fn slot_state() -> String {
    let block = slots::State::installed().encode();
    String::from_utf8(block.to_vec()).expect("the slot state is ASCII")
}

/// GRUB's empty environment block: its first line, then `#` to 1024
/// bytes.
fn grub_environment() -> String {
    let mut block = String::from("# GRUB Environment Block\n");
    block.push_str(&"#".repeat(1024 - block.len()));
    block
}

/// The UUID of the Btrfs on the partition `name`, from its superblock,
/// as GRUB's `search --fs-uuid` and the kernel's command line write it.
pub(crate) fn btrfs_uuid(name: &str) -> Result<String, String> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    // The superblock is at 64 KiB; its filesystem UUID is 32 bytes in.
    const FSID: u64 = 0x1_0000 + 0x20;
    let device = disks::device(name);
    let mut file = fs::File::open(&device).map_err(|err| format!("{}: {err}", device.display()))?;
    let mut uuid = [0u8; 16];
    file.seek(SeekFrom::Start(FSID))
        .and_then(|_| file.read_exact(&mut uuid))
        .map_err(|err| format!("reading the Btrfs UUID of {}: {err}", device.display()))?;
    let hex = system_release::list::hex(&uuid);
    Ok(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

/// Saves the answers, without passwords' hashes unless asked, and the
/// log so far, in the new system.
fn save(answers: &Answers, target: &Target, log: &mut Log) -> Result<(), String> {
    log.step(Step::Save);
    let install = target.settings.join("install");
    settings::make_dir(&install, 0o755)?;
    let mode = if answers.keep_password_hashes { 0o600 } else { 0o644 };
    let saved = String::from_utf8_lossy(&answers.to_saved()).into_owned();
    settings::write_file(&install.join("answers.json"), &saved, mode)?;
    let logs = target.state.join("log");
    settings::make_dir(&logs, 0o755)?;
    log.note("installed: the log ends here");
    let copy = logs.join("install.log");
    fs::copy(log.path(), &copy).map_err(|err| format!("writing {}: {err}", copy.display()))?;
    Ok(())
}

/// How long a step waits for what the command before it still holds.
const RELEASE_WAIT: Duration = Duration::from_secs(5);

/// Runs `program` as [`Log::run`] does, and again while it fails because
/// something is busy. Radix frees what a process held a moment after the
/// process has ended, not before its parent sees it end, so a subvolume
/// or a filesystem the last command used can still be in use: deleting
/// `@system.new` right after `subvolume snapshot` read it is refused
/// now and then (ADR 0309).
pub(crate) fn run_when_free(log: &mut Log, program: &str, args: &[&str]) -> Result<(), String> {
    let started = Instant::now();
    loop {
        match log.run(program, args) {
            Err(why) if why.contains("busy") && started.elapsed() < RELEASE_WAIT => {
                log.note("still in use; trying again");
                std::thread::sleep(Duration::from_millis(250));
            }
            done => return done.map(drop),
        }
    }
}

/// Mounts the partition `name` at `dir`, made if need be.
pub(crate) fn mount(name: &str, dir: &Path, options: &[&str], log: &mut Log) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|err| format!("making {}: {err}", dir.display()))?;
    let mut args = options.to_vec();
    let device = path(&disks::device(name));
    let dir = path(dir);
    args.extend([device.as_str(), dir.as_str()]);
    log.run("mount", &args).map(|_| ())
}

/// A path as a command's argument.
pub(crate) fn path(path: &Path) -> String {
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn startup<'a>(slot: &'a Path, serial: &'a [String], console: Option<&'a str>) -> Startup<'a> {
        Startup {
            slot,
            root: Path::new("/tmp/install/root"),
            uuid: "90c9a303-3954-4174-8f8b-ee75a92a9eb0",
            menu: "",
            console,
            serial,
            keep_serial: false,
            speech: false,
        }
    }

    #[test]
    fn the_slots_the_settings_and_the_boot_manager_are_put_in_that_order() {
        let slot = Path::new("/tmp/install/root/@system.a");
        let serial = serial_arguments(false);
        let commands = boot_setup_arguments("/devices/vda2", &startup(slot, &serial, None), false);
        assert_eq!(
            commands,
            [
                vec!["slots", "--root", "/tmp/install/root", "/devices/vda2"],
                vec!["settings", "--root", "90c9a303-3954-4174-8f8b-ee75a92a9eb0", "/devices/vda2"],
                vec!["put", "--entry", "none", "/devices/vda2"],
            ]
        );
    }

    #[test]
    fn speech_goes_to_the_settings_only_when_the_installer_has_it() {
        let slot = Path::new("/tmp/install/root/@system.a");
        let serial = serial_arguments(false);
        let mut with = startup(slot, &serial, None);
        with.menu = "set dukovo_timeout=5\n";
        with.speech = true;
        let commands = boot_setup_arguments("/devices/vda2", &with, false);
        assert_eq!(
            commands[1],
            [
                "settings",
                "--root",
                "90c9a303-3954-4174-8f8b-ee75a92a9eb0",
                "--timeout",
                "5",
                "--speech",
                "on",
                "/devices/vda2"
            ]
        );
        with.speech = false;
        let commands = boot_setup_arguments("/devices/vda2", &with, false);
        assert!(!commands.iter().flatten().any(|argument| argument == "--speech"));
    }

    #[test]
    fn the_menus_timeout_and_machine_flags_go_to_the_settings() {
        let slot = Path::new("/tmp/install/root/@system.a");
        let serial = serial_arguments(false);
        let menu = "set dukovo_timeout=5\nif [ 5 -eq 0 ]; then\nfi\nset dukovo_root=x\n\
                    set dukovo_console=\"\"\nset dukovo_cmdline=\"qemu-exit lockdep\"\n";
        let mut on = startup(slot, &serial, None);
        on.menu = menu;
        let commands = boot_setup_arguments("/devices/vda2", &on, false);
        assert_eq!(
            commands[1],
            [
                "settings",
                "--root",
                "90c9a303-3954-4174-8f8b-ee75a92a9eb0",
                "--cmdline",
                "qemu-exit lockdep",
                "--timeout",
                "5",
                "/devices/vda2"
            ]
        );
        assert_eq!(menu_value(menu, "dukovo_console"), Some(""));
        assert_eq!(menu_value(menu, "dukovo_none"), None);
    }

    #[test]
    fn the_firmwares_entry_comes_first_and_the_serial_console_goes_to_the_settings() {
        let slot = Path::new("/tmp/install/root/@system.a");
        let serial = serial_arguments(true);
        let on = startup(slot, &serial, Some("console=ttyS0,115200n8"));
        let commands = boot_setup_arguments("/devices/sda1", &on, true);
        assert_eq!(commands[2], ["put", "--entry", "first", "/devices/sda1"]);
        assert_eq!(
            commands[1],
            [
                "settings",
                "--root",
                "90c9a303-3954-4174-8f8b-ee75a92a9eb0",
                "--console",
                "console=ttyS0,115200n8",
                "/devices/sda1"
            ]
        );
    }

    #[test]
    fn the_menu_keeps_the_serial_console_only_when_asked() {
        let template = "radix root=UUID=@ROOT_UUID@ panic=10@CONSOLE@ quiet\n";
        let uuid = "90c9a303-3954-4174-8f8b-ee75a92a9eb0";
        assert_eq!(
            fill_menu(template, uuid, None),
            format!("radix root=UUID={uuid} panic=10 quiet\n")
        );
        assert_eq!(
            fill_menu(template, uuid, Some("console=ttyS0,9600")),
            format!("radix root=UUID={uuid} panic=10 console=ttyS0,9600 quiet\n")
        );
    }

    #[test]
    fn the_serial_console_settings_follow_the_install() {
        // The tests run on no serial port, so a console asked for is COM1's.
        assert_eq!(serial_arguments(false), ["console", "auto"]);
        assert_eq!(serial_arguments(true), ["console", "ttyS0,115200n8"]);
    }

    #[test]
    fn grubs_environment_block_is_whole() {
        let block = grub_environment();
        assert_eq!(block.len(), 1024, "GRUB writes it only when it is 1024 bytes");
        assert!(block.starts_with("# GRUB Environment Block\n#"));
    }

    #[test]
    fn an_install_starts_slot_a() {
        let block = slot_state();
        assert_eq!(block.len(), 1024, "GRUB writes a copy only when it is whole");
        assert_eq!(slots::State::decode(block.as_bytes()), Some(slots::State::installed()));
    }

    /// The answers of the boot tests, asking for Secure Boot or not.
    fn answers(secure_boot: bool) -> Answers {
        let mut answers =
            Answers::parse(crate::answers::tests::EXAMPLE.as_bytes()).expect("the example parses");
        answers.secure_boot = secure_boot;
        answers
    }

    /// A log of the test's own, and what it holds after `work`.
    fn logged(name: &str, work: impl FnOnce(&mut Log)) -> String {
        let path = std::env::temp_dir().join(format!("install-{name}-{}.log", std::process::id()));
        let mut log = Log::create(&path, false).unwrap();
        work(&mut log);
        let text = fs::read_to_string(&path).unwrap();
        fs::remove_file(&path).unwrap();
        text
    }

    #[test]
    fn secure_boot_is_turned_on_only_when_the_answers_ask() {
        let mut asked = false;
        let log = logged("sb-off", |log| {
            assert!(!secure_boot_by(&answers(false), log, |_| {
                asked = true;
                Ok(String::new())
            }));
        });
        assert!(!asked);
        assert!(!log.contains("Secure Boot"), "{log}");
    }

    #[test]
    fn the_command_that_turns_it_on_is_the_one_the_design_names() {
        assert_eq!(ENROLL.join(" "), "enroll dukovo --microsoft --yes");
        let mut ran = 0;
        let log = logged("sb-on", |log| {
            assert!(secure_boot_by(&answers(true), log, |_| {
                ran += 1;
                Ok("done".into())
            }));
        });
        assert_eq!(ran, 1);
        assert!(log.contains("Turning on Secure Boot with Dukovo's certificate"), "{log}");
        assert!(log.contains("Secure Boot is on"), "{log}");
        assert!(!log.contains("problem:"), "{log}");
    }

    #[test]
    fn a_failure_is_shown_plainly_and_does_not_fail_the_install() {
        let (tell, events) = std::sync::mpsc::channel();
        let path = std::env::temp_dir().join(format!("install-sb-fail-{}.log", std::process::id()));
        let mut log = Log::create(&path, false).unwrap().watched(tell);
        let is_on = secure_boot_by(&answers(true), &mut log, |_| {
            Err("secureboot enroll failed (exit status: 1): the firmware is not in setup mode"
                .into())
        });
        assert!(!is_on);
        let text = fs::read_to_string(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(text.contains("problem: Secure Boot was not turned on"), "{text}");
        assert!(text.contains("the firmware is not in setup mode"), "{text}");
        let told: Vec<_> = events.try_iter().collect();
        let Some(crate::log::Event::SecureBoot(Err(why))) = told.last() else {
            panic!("the screens were not told how it went: {told:?}");
        };
        assert!(why.contains("the system starts with it off"), "{why}");
    }
}
