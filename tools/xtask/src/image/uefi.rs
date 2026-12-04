// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a UEFI image holds beside GRUB's files (ADR 0960): Dukovo's boot
//! manager at the firmware's fallback path, the startup image it starts, and
//! `boot/grub/start.env`, which says what the partition starts. A BIOS
//! starts the same images with GRUB, so every file here is written in
//! addition to GRUB's, never in place of them.
//!
//! The release's own startup images, `startup/dukovo.efi` and
//! `startup/live.efi`, are made here too ([`restage_startup`]), as is the
//! hash of Rescue's boot archive that the second names. When an image does
//! not start under UEFI, read `start.env` and the `.modules` of its startup
//! image first: the boot manager shows what it could not read.

use std::path::Path;

use slots::envblock;
use startup_image::about::Kind;
use system_release::list;

use super::{
    BENCH_PROGRAM, DISK_CHECK_PROGRAM, ImageSpec, LiveStart, Menu, SLOT_ARCHIVE, SLOT_KERNEL,
    image_time, uuid_text,
};
use crate::boot::{self, Boot, Part, Release, Source};
use crate::process;
use crate::release::UPDATES_FROM;
use crate::userspace::BOOTFS_WORD;
use crate::{Context, Ctx, Error, Result, VERSION, kernel, release, secure_boot};

/// The slot's startup image in the slot's startup folder.
pub(super) const SLOT_IMAGE: &str = "dukovo.efi";

/// The live system's startup image in the slot's startup folder.
pub(super) const LIVE_IMAGE: &str = "live.efi";

/// Where the boot manager is on every UEFI image, the path firmware tries
/// when no entry names one.
pub(super) const FALLBACK: &str = "EFI/BOOT/BOOTX64.EFI";

/// Where an installed system's boot manager is, the path its firmware
/// entry names.
const INSTALLED_MANAGER: &str = "EFI/Dukovo/boot.efi";

/// The folder of the boot menu's speech file, on the partition the manager
/// started from, whether as [`INSTALLED_MANAGER`] or as [`FALLBACK`].
const SPEECH_FOLDER: &str = "EFI/Dukovo";

/// What an ISO's EFI image copies from the staging beside the startup
/// image: the kernel, the live system's archives, the memory test and the
/// microcode, as the start menu's entries and `.modules` name them.
pub(super) const ISO_BOOT_FILES: [&str; 5] = [
    "boot/radix",
    "boot/memtest",
    "boot/usertests",
    "boot/bootfs",
    "boot/firmware/intel-ucode.bin",
];

/// Where `start.env` is.
const START_ENV: &str = "boot/grub/start.env";

/// Slot A's folder on an installed system's EFI system partition.
const SLOT_A: &str = "EFI/Dukovo/a";

/// The name of Rescue's boot archive, which `startup/live.efi` names though
/// the archive is not beside it.
const RESCUE_ARCHIVE: &str = "system";

/// The words after the image's own flags that start the disk check of the
/// disk with serial number `serial` (ADR 0122): the kernel's benchmarks,
/// then the check's program under Spark with no disk mounted, which also
/// runs the POSIX benchmarks (ADR 0124).
pub(super) fn disk_check_flags(serial: &str) -> String {
    format!(
        "selftest=bench init-after-selftest -- --no-volumes --posix {DISK_CHECK_PROGRAM} \
         --yes-erase {serial} --bench {BENCH_PROGRAM}"
    )
}

/// The entry's title in the disk check's menu.
pub(super) fn disk_check_title(serial: &str) -> String {
    format!("Dukovo disk check: erases the disk with serial {serial}")
}

/// What a stick, a DVD or a test image holds for the boot manager: its
/// startup image, which sits beside the kernel in `boot/`, and `start.env`.
pub(super) struct StartFiles {
    image_path: &'static str,
    image: Vec<u8>,
    env: [u8; envblock::BLOCK],
}

/// A `start.env` block of `variables`.
fn start_env(variables: &[(&str, &str)]) -> Result<[u8; envblock::BLOCK]> {
    envblock::write(&["# The boot manager's start settings (dukovo-start(5))."], variables)
        .ok_or_else(|| Error::new("start.env does not fit in its 1024 bytes"))
}

/// Writes `bytes` at `path`, with its folders.
fn put(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        process::create_dir(parent)?;
    }
    std::fs::write(path, bytes).context(|| format!("writing {}", path.display()))
}

/// Puts the boot menu's speech file, under the name the manager looks for,
/// in `dir`, the root of an EFI system partition. It goes before the manager
/// does, so that a partition that is half written never has a manager that
/// names a file it lacks.
fn put_speech(boot: &Boot, dir: &Path) -> Result<()> {
    let speech =
        std::fs::read(&boot.speech).context(|| format!("reading {}", boot.speech.display()))?;
    put(&dir.join(SPEECH_FOLDER).join(&boot.speech_name), &speech)
}

/// The files `spec` boots a stick, a DVD or a test image from, as
/// [`write_start_files`] puts them. `modules` are the paths under `/boot`
/// and the words of the modules the kernel is started with, in order; the
/// kernel and the modules are in `spec.staging` already.
pub(super) fn start_files(
    ctx: &Ctx,
    spec: &ImageSpec<'_>,
    boot: &Boot,
    modules: &[(&str, &str)],
) -> Result<StartFiles> {
    let date = boot::date_of(image_time(ctx));
    let release = Release { version: VERSION, date: &date };
    let (kind, flags, image_path) = match spec.menu {
        Menu::Live(_) => (Kind::Live, "live", "boot/live.efi"),
        Menu::Tests => (Kind::Tests, spec.cmdline.trim(), "boot/tests.efi"),
        Menu::Installed(_) => unreachable!("an installed system's start files are made apart"),
    };
    let kernel = spec.staging.join("boot/radix");
    // The names are relative to boot/, where the image is.
    let named: Vec<(&str, &str, std::path::PathBuf)> = modules
        .iter()
        .map(|(path, word)| {
            let name = path.strip_prefix("/boot/").expect("a module is under /boot");
            (*word, name, spec.staging.join(path.trim_start_matches('/')))
        })
        .collect();
    let parts: Vec<(&str, Part<'_>)> = named
        .iter()
        .map(|(word, name, file)| (*word, Part { name, from: Source::File(file) }))
        .collect();
    let image = boot::startup_image(
        boot,
        kind,
        release,
        flags,
        Part { name: SLOT_KERNEL, from: Source::File(&kernel) },
        &parts,
    )?;
    // Every image starts under Secure Boot, a test build's stick and DVD
    // included; the release's own are signed again with the release.
    let image = secure_boot::sign_image(&secure_boot::test_key(ctx)?, &image)?;
    let timeout = spec.timeout.to_string();
    let cmdline = spec.cmdline.trim();
    let env = match spec.menu {
        Menu::Live(start) => start_env(&[
            ("start_kind", "live"),
            ("start_cmdline", cmdline),
            ("start_timeout", &timeout),
            ("start_default", live_default(start)),
        ])?,
        _ => tests_env(&timeout, spec.disk_check)?,
    };
    Ok(StartFiles { image_path, image, env })
}

/// `start_default`'s word for the entry a stick starts when nobody chooses.
fn live_default(start: LiveStart) -> &'static str {
    match start {
        LiveStart::Install => "install",
        LiveStart::Try => "try",
    }
}

/// A test image's `start.env`: its kind and timeout, and the disk check's
/// entry when the image has one.
fn tests_env(timeout: &str, disk_check: Option<&str>) -> Result<[u8; envblock::BLOCK]> {
    let (title, flags);
    let mut variables = vec![("start_kind", "tests"), ("start_timeout", timeout)];
    if let Some(serial) = disk_check {
        title = disk_check_title(serial);
        flags = disk_check_flags(serial);
        variables.extend([("start_extra1_title", title.as_str()), ("start_extra1_flags", &flags)]);
    }
    start_env(&variables)
}

/// Puts the boot manager, the startup image and `start.env` of `files` in
/// `dir`, the root of an EFI system partition.
pub(super) fn write_start_files(boot: &Boot, files: &StartFiles, dir: &Path) -> Result<()> {
    let manager =
        std::fs::read(&boot.manager).context(|| format!("reading {}", boot.manager.display()))?;
    put_speech(boot, dir)?;
    put(&dir.join(FALLBACK), &manager)?;
    put(&dir.join(files.image_path), &files.image)?;
    put(&dir.join(START_ENV), &files.env)
}

/// An installed system's start files, written into `esp`, its EFI system
/// partition staged: slot A's folder, the boot manager at both of its
/// paths, `start.env` and the cleared `once`, beside GRUB's files. The
/// system's kernel and startup archive come from `spec`, as the slot's
/// are in the release.
pub(super) fn write_installed_start(
    ctx: &Ctx,
    spec: &ImageSpec<'_>,
    boot: &Boot,
    root: [u8; 16],
    esp: &Path,
) -> Result<()> {
    let programs = spec.programs.ok_or_else(|| {
        Error::new("an installed system's disk needs the startup archive, which no programs gave")
    })?;
    let folder = esp.join(SLOT_A);
    process::create_dir(&folder)?;
    let (kernel, archive) = (folder.join(SLOT_KERNEL), folder.join(SLOT_ARCHIVE));
    kernel::copy_for_image(ctx, spec.kernel, &kernel)?;
    process::copy(&programs.startup, &archive)?;
    process::copy(&crate::memtest::build(ctx)?.program, &folder.join("memtest.efi"))?;
    // The microcode `ob` was given goes with the slot, as the installed
    // menu loads it for BIOS. It names no firmware set, so there is no
    // `firmware.env`.
    if let Some(microcode) = &spec.microcode {
        put(&folder.join("microcode"), microcode)?;
    }
    let date = boot::date_of(image_time(ctx));
    let image = boot::startup_image(
        boot,
        Kind::Slot,
        Release { version: VERSION, date: &date },
        "",
        Part { name: SLOT_KERNEL, from: Source::File(&kernel) },
        &[(BOOTFS_WORD, Part { name: SLOT_ARCHIVE, from: Source::File(&archive) })],
    )?;
    // The firmware checks it as it checks the boot manager, under Secure
    // Boot.
    let image = secure_boot::sign_image(&secure_boot::test_key(ctx)?, &image)?;
    put(&folder.join("startup.efi"), &image)?;
    let manager =
        std::fs::read(&boot.manager).context(|| format!("reading {}", boot.manager.display()))?;
    put_speech(boot, esp)?;
    put(&esp.join(INSTALLED_MANAGER), &manager)?;
    put(&esp.join(FALLBACK), &manager)?;
    let (uuid, timeout) = (uuid_text(root), spec.timeout.to_string());
    let env = start_env(&[
        ("start_kind", "installed"),
        ("start_root", &uuid),
        ("start_console", ""),
        ("start_cmdline", spec.cmdline.trim()),
        ("start_timeout", &timeout),
    ])?;
    put(&esp.join(START_ENV), &env)?;
    put(&esp.join(slots::once::FILE), &slots::once::cleared(0))
}

/// Makes `startup/dukovo.efi` and `startup/live.efi` of the slot staged in
/// `system` (design 3.2.3), for the release `version` whose slot starts
/// with the kernel flags `flags`, from the kernel and the startup archive
/// beside them. The slot's image names the archive by its hash; Rescue's
/// names the boot archive the release makes, which is not a file here
/// ([`rescue_archive_hash`]).
///
/// Called again by each test that changes a staged slot (a version, a
/// file) before it signs it: the images name what is there when they are
/// made.
///
/// # Errors
///
/// When a file the images name is not there, or the release list cannot be
/// made of the tree.
pub fn restage_startup(ctx: &Ctx, system: &Path, version: &str, flags: &str) -> Result<()> {
    restage_startup_of_stub(ctx, system, version, flags, boot::STUB_SBAT_GENERATION)
}

/// [`restage_startup`] with a slot startup image whose stub has the SBAT
/// generation `stub_generation`. One below [`boot::STUB_SBAT_GENERATION`] is
/// a stub that this build's boot manager has revoked.
///
/// # Errors
///
/// As [`restage_startup`].
pub fn restage_startup_of_stub(
    ctx: &Ctx,
    system: &Path,
    version: &str,
    flags: &str,
    stub_generation: u32,
) -> Result<()> {
    let boot = boot::build(ctx)?;
    let dir = system.join(super::SLOT_STARTUP);
    let (kernel, archive) = (dir.join(SLOT_KERNEL), dir.join(SLOT_ARCHIVE));
    let time = image_time(ctx);
    let date = boot::date_of(time);
    let release = Release { version, date: &date };
    let kernel = Part { name: SLOT_KERNEL, from: Source::File(&kernel) };
    let slot = boot::startup_image_of_stub(
        &boot,
        Kind::Slot,
        release,
        flags,
        kernel,
        &[(BOOTFS_WORD, Part { name: SLOT_ARCHIVE, from: Source::File(&archive) })],
        stub_generation,
    )?;
    let rescue = rescue_archive_hash(ctx, system, version)?;
    let live = boot::startup_image(
        &boot,
        Kind::Live,
        release,
        "live",
        kernel,
        &[(BOOTFS_WORD, Part { name: RESCUE_ARCHIVE, from: Source::Hash(rescue) })],
    )?;
    let key = secure_boot::test_key(ctx)?;
    for (name, bytes) in [(SLOT_IMAGE, slot), (LIVE_IMAGE, live)] {
        let signed = secure_boot::sign_image(&key, &bytes)?;
        super::write_startup_file(&dir.join(name), &signed, time)?;
    }
    Ok(())
}

/// The SHA-256 of the boot archive Rescue is made of for the release the
/// slot staged in `system` becomes: `system_release::rescue::archive` over
/// the release's list and files, the same function that writes Rescue.
fn rescue_archive_hash(ctx: &Ctx, system: &Path, version: &str) -> Result<[u8; 32]> {
    let about = list::About {
        version: version.to_string(),
        commit: release::commit(ctx),
        toolchain: release::toolchain(ctx)?,
        built: i64::try_from(image_time(ctx))
            .map_err(|_| Error::new("the image's time is too late"))?,
        updates_from: UPDATES_FROM.to_string(),
    };
    let list = list::Release::of_tree(system, about)
        .map_err(|why| Error::new(format!("listing {}: {why}", system.display())))?;
    system_release::rescue::archive(&list, &|entry| system.join(&entry.path), &mut std::io::sink())
        .map_err(|why| Error::new(format!("Rescue's boot archive of {}: {why}", system.display())))
}
