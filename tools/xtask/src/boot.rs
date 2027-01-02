// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot programs' workspace, `boot/` (ADR 0960): Dukovo's boot
//! manager and the startup image's stub, UEFI applications, and the
//! libraries they share with `ob`.
//!
//! The programs build for [`TARGET`]; the libraries that make no firmware
//! calls ([`HOST_LIBRARIES`]) are also built and tested on the host, by
//! `ob test unit` and `ob lint`.

use std::path::{Path, PathBuf};

use boot_manager::speech::data;
use startup_image::about::{self, About, Kind};
use startup_image::hash;
use startup_image::modules::{self, FileRef, Modules};
use startup_image::pe::{self, Layout};

use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result, VERSION, secure_boot};

/// The target the boot programs build for.
pub const TARGET: &str = "x86_64-unknown-uefi";

/// The boot workspace's libraries that make no firmware calls, tested on
/// the host.
pub const HOST_LIBRARIES: &[&str] = &["adpcm", "fatmap", "measured", "startup-image"];

/// The boot programs whose library holds their decisions: the host tests
/// it, with `--lib --tests`, since the program itself is UEFI only.
pub const HOST_PROGRAM_LIBRARIES: &[&str] = &["boot-manager"];

/// What the menu calls the system, as `image/grub/menu.cfg` does and the boot
/// manager's `words::DEFAULT_NAME` does for an image that names none.
pub const SYSTEM_NAME: &str = "Dukovo Server";

/// The first line of a startup image's `.sbat`, the header shim's SBAT
/// format defines.
const SBAT_HEADER: &str =
    "sbat,1,SBAT Version,sbat,1,https://github.com/rhboot/shim/blob/main/SBAT.md\n";

/// The generation of the `dukovo-stub` line of a startup image's `.sbat`
/// (ADR 0969). A release raises it when a flaw in the stub must not be
/// started again: the boot manager built from the same value refuses a
/// startup image below it, and remembers it in the firmware's `SbatLevel`.
pub const STUB_SBAT_GENERATION: u32 = 1;

/// `DllCharacteristics`: the image may be loaded at any address.
const DYNAMIC_BASE: u16 = 0x0040;

/// `DllCharacteristics`: the image runs with no page both writable and
/// executable.
const NX_COMPAT: u16 = 0x0100;

/// `IMAGE_SCN_MEM_EXECUTE` and `IMAGE_SCN_MEM_WRITE`.
const SECTION_EXECUTE: u32 = 0x2000_0000;
const SECTION_WRITE: u32 = 0x8000_0000;

/// A Cargo command for the boot workspace, with its own output directory.
pub fn cargo(ctx: &Ctx, subcommand: &str) -> std::process::Command {
    let mut cmd = process::cargo(ctx);
    cmd.args([subcommand, "--manifest-path", "boot/Cargo.toml"])
        .arg("--target-dir")
        .arg(ctx.target.join("boot"));
    cmd
}

/// The kernel the libraries' tests plan a load of, when the build has made
/// one: `elf_plan_the_kernel` reads it from `RADIX_KERNEL` and says it
/// skipped the test otherwise.
fn built_kernel(ctx: &Ctx) -> Option<PathBuf> {
    let kernel = ctx.out.join("sysroot/boot/radix");
    kernel.is_file().then(|| std::path::absolute(kernel).ok()).flatten()
}

/// The commands `ob test unit` runs for the boot workspace on the host: the
/// libraries, and the boot manager's library alone (`--lib --tests`: its
/// program is UEFI only).
pub fn host_tests(ctx: &Ctx) -> [std::process::Command; 2] {
    tests_with(ctx, [cargo(ctx, "test"), cargo(ctx, "test")])
}

/// [`host_tests`] made from `commands`, two that test the boot workspace.
pub fn tests_with(ctx: &Ctx, commands: [std::process::Command; 2]) -> [std::process::Command; 2] {
    let [mut libraries, mut manager] = commands;
    for library in HOST_LIBRARIES {
        libraries.args(["-p", library]);
    }
    for library in HOST_PROGRAM_LIBRARIES {
        manager.args(["-p", library]);
    }
    manager.args(["--lib", "--tests"]);
    if let Some(kernel) = built_kernel(ctx) {
        libraries.env("RADIX_KERNEL", kernel);
    }
    [libraries, manager]
}

/// The commands `ob lint` runs for the boot workspace's host code, with
/// the tests: the same two groups as [`host_tests`].
pub fn host_lints(ctx: &Ctx) -> Vec<std::process::Command> {
    let mut libraries = cargo(ctx, "clippy");
    let mut manager = cargo(ctx, "clippy");
    for library in HOST_LIBRARIES {
        libraries.args(["-p", library]);
    }
    libraries.args(["--all-targets", "--", "-D", "warnings"]);
    for library in HOST_PROGRAM_LIBRARIES {
        manager.args(["-p", library]);
    }
    manager.args(["--lib", "--tests", "--", "-D", "warnings"]);
    vec![libraries, manager]
}

/// The boot programs, built and checked.
pub struct Boot {
    /// `boot-manager.efi`, signed with the test key (a copy made beside
    /// cargo's output), which goes on every UEFI image and in each release
    /// as `system/boot/dukovo/boot.efi`.
    pub manager: PathBuf,
    /// `boot-stub.efi`, which every startup image is made from.
    pub stub: PathBuf,
    /// `speech.dat`, the boot menu's recorded voice, joined from the clips
    /// in `boot/speech`. The manager reads the file named by its hash
    /// ([`Boot::speech_name`]) from the partition it started from, so it
    /// goes beside the manager wherever the manager goes.
    pub speech: PathBuf,
    /// The name the file is put under, `speech-<first 16 hex digits of its
    /// SHA-256>.dat`, which is also built into the manager.
    pub speech_name: String,
}

/// Builds the boot manager and the stub for [`TARGET`] and checks each
/// (design 3.1). Cargo does nothing when they are built already.
///
/// # Errors
///
/// When a program does not build, or one is not marked as firmware that
/// enforces memory protection expects: `NX_COMPAT` and `DYNAMIC_BASE`
/// set, and no section both writable and executable.
pub fn build(ctx: &Ctx) -> Result<Boot> {
    step("Building the boot manager and the startup image's stub");
    let letters = write_letters(ctx)?;
    let (speech, speech_hash) = write_speech(ctx)?;
    let mut cmd = cargo(ctx, "build");
    // The menu's letters, which the manager's build script includes.
    cmd.env("DUKOVO_BOOT_ASSETS", &letters);
    // The hash of the speech file, which names the file the manager reads.
    cmd.env("DUKOVO_SPEECH_SHA256", hash::to_hex(&speech_hash));
    // The lowest generation of the stub's `.sbat` line the manager starts.
    cmd.env("DUKOVO_STUB_SBAT_GENERATION", STUB_SBAT_GENERATION.to_string());
    cmd.args(["-p", "boot-manager", "-p", "boot-stub", "--target", TARGET, "--release"]);
    // The checkout's, the crates' and Rust's paths, which panic messages
    // hold, written as names that are the same on every machine (ADR 0535).
    // The target's prebuilt `core` and `alloc` name their sources as
    // `/rustc/<commit>/library`, which rustc would otherwise write as the
    // path of this machine's rust-src.
    let mut flags = crate::repro::rustc_flags(ctx);
    flags.push(String::from("-Ztranslate-remapped-path-to-local-path=no"));
    cmd.arg("--config")
        .arg(format!("target.{TARGET}.rustflags={}", crate::repro::toml_array(&flags)));
    process::run(ctx, &mut cmd)?;
    let dir = ctx.target.join("boot").join(TARGET).join("release");
    let built = dir.join("boot-manager.efi");
    let stub = dir.join("boot-stub.efi");
    let sheet = std::fs::read(&letters).context(|| format!("reading {}", letters.display()))?;
    check_program(&built, Some(&sheet))?;
    check_program(&stub, None)?;
    // A copy beside cargo's output, which stays unsigned: cargo leaves
    // it alone when nothing changed, and signing it in place would add a
    // second signature at the next build.
    let manager = ctx.target.join("boot").join("signed").join("boot.efi");
    secure_boot::sign_copy(&secure_boot::test_key(ctx)?, &built, &manager)?;
    Ok(Boot { manager, stub, speech, speech_name: data::name_of(&speech_hash) })
}

/// Joins the boot menu's recordings into `target/boot/speech.dat`, after
/// checking that they are the vocabulary's, and returns where that is and
/// its SHA-256. The file is written only when it changes, so that the
/// system and the images, which copy it, are not made again for nothing.
fn write_speech(ctx: &Ctx) -> Result<(PathBuf, [u8; 32])> {
    let joined = crate::speech::join(ctx)?;
    let file = ctx.target.join("boot").join("speech.dat");
    if std::fs::read(&file).ok().as_deref() != Some(joined.bytes.as_slice()) {
        process::create_dir(&ctx.target.join("boot"))?;
        std::fs::write(&file, &joined.bytes).context(|| format!("writing {}", file.display()))?;
    }
    Ok((file, joined.hash))
}

/// Draws the boot menu's letters into `target/boot-assets/letters.bin`, and
/// returns where that is as an absolute path. The file is written only
/// when it changes, so that Cargo builds the manager again only then.
fn write_letters(ctx: &Ctx) -> Result<PathBuf> {
    let dir = ctx.target.join("boot-assets");
    let file = dir.join("letters.bin");
    let letters = crate::look::sheets(ctx)?;
    if std::fs::read(&file).ok().as_deref() != Some(letters.as_slice()) {
        std::fs::create_dir_all(&dir).context(|| format!("creating {}", dir.display()))?;
        std::fs::write(&file, &letters).context(|| format!("writing {}", file.display()))?;
    }
    std::path::absolute(&file).context(|| format!("finding {}", file.display()))
}

/// How many of the letters' first bytes the built manager must hold.
const LETTERS_CHECKED: usize = 64;

/// Checks the built program at `path` against what design 3.1 asks, and,
/// for the manager, that it holds the first bytes of the `letters` it was
/// built with (that they are in it, not an empty file's nothing).
fn check_program(path: &Path, letters: Option<&[u8]>) -> Result<()> {
    let shown = path.display();
    let bytes = std::fs::read(path).context(|| format!("reading {shown}"))?;
    let refused = |why: String| Error::new(format!("{shown}: {why}"));
    let flags = pe::dll_characteristics(&bytes).map_err(|why| refused(why.to_string()))?;
    for (bit, name) in [(NX_COMPAT, "NX_COMPAT"), (DYNAMIC_BASE, "DYNAMIC_BASE")] {
        if flags & bit == 0 {
            return Err(refused(format!("DllCharacteristics lacks {name}"))
                .hint("the program's build.rs passes /NXCOMPAT and /DYNAMICBASE to the linker"));
        }
    }
    let sections = pe::sections(&bytes, Layout::File).map_err(|why| refused(why.to_string()))?;
    for section in sections.iter() {
        if section.characteristics & SECTION_EXECUTE != 0
            && section.characteristics & SECTION_WRITE != 0
        {
            return Err(refused(format!(
                "the section {} is writable and executable",
                section.name
            )));
        }
    }
    if let Some(letters) = letters {
        let start = &letters[..letters.len().min(LETTERS_CHECKED)];
        if start.is_empty() || !bytes.windows(start.len()).any(|window| window == start) {
            return Err(refused("the menu's letters are not in it".into())
                .hint("the program's build.rs includes the file named by DUKOVO_BOOT_ASSETS"));
        }
    }
    Ok(())
}

/// Where the SHA-256 of a file a startup image names comes from.
#[derive(Clone, Copy)]
pub enum Source<'a> {
    /// The file on the build machine, read and hashed.
    File(&'a Path),
    /// The hash of a file that is made elsewhere: Rescue's boot archive,
    /// which is not beside Rescue's image.
    Hash([u8; 32]),
}

/// A file a startup image names.
#[derive(Clone, Copy)]
pub struct Part<'a> {
    /// The path relative to the image's folder, `/`-separated.
    pub name: &'a str,
    /// Where its hash comes from.
    pub from: Source<'a>,
}

/// What an image's `.about` says besides its kind.
#[derive(Clone, Copy)]
pub struct Release<'a> {
    /// The system's version.
    pub version: &'a str,
    /// The release's date, `YYYY-MM-DD`.
    pub date: &'a str,
}

/// The release's date as `.about` writes it, for `time` seconds since 1970.
pub fn date_of(time: u64) -> String {
    let (year, month, day) = crate::image::civil(time / 86_400);
    format!("{year:04}-{month:02}-{day:02}")
}

/// A startup image of `kind`: the stub with `.about`, `.flags`, `.modules`
/// and `.sbat`. `kernel` and each of `modules` (a word the kernel finds it
/// by, and the file) are named by SHA-256, read here from the files. The
/// same inputs give the same bytes.
///
/// # Errors
///
/// When a file cannot be read, a name or word breaks the format of
/// `.modules`, or the stub is not a PE file that takes added sections.
pub fn startup_image(
    boot: &Boot,
    kind: Kind,
    release: Release<'_>,
    flags: &str,
    kernel: Part<'_>,
    modules: &[(&str, Part<'_>)],
) -> Result<Vec<u8>> {
    startup_image_of_stub(boot, kind, release, flags, kernel, modules, STUB_SBAT_GENERATION)
}

/// [`startup_image`] whose `.sbat` gives the stub the generation
/// `stub_generation`: the Secure Boot boot tests make an image of a stub
/// that a release has revoked, which the boot manager refuses.
///
/// # Errors
///
/// As [`startup_image`].
pub fn startup_image_of_stub(
    boot: &Boot,
    kind: Kind,
    release: Release<'_>,
    flags: &str,
    kernel: Part<'_>,
    modules: &[(&str, Part<'_>)],
    stub_generation: u32,
) -> Result<Vec<u8>> {
    let reference = |part: Part<'_>| -> Result<FileRef> {
        let sha256 = match part.from {
            Source::Hash(sha256) => sha256,
            Source::File(file) => {
                let bytes =
                    std::fs::read(file).context(|| format!("reading {}", file.display()))?;
                let mut digest = hash::Sha256::default();
                digest.update(&bytes);
                digest.finish()
            }
        };
        Ok(FileRef { sha256, name: part.name.to_string() })
    };
    let listed = Modules {
        kernel: reference(kernel)?,
        modules: modules
            .iter()
            .map(|(word, part)| {
                Ok(modules::Module { word: (*word).to_string(), file: reference(*part)? })
            })
            .collect::<Result<_>>()?,
    };
    let about = About {
        name: Some(SYSTEM_NAME.to_string()),
        version: Some(release.version.to_string()),
        date: Some(release.date.to_string()),
        kind,
        other: Vec::new(),
    };
    let about = about::write(&about).map_err(|why| Error::new(format!(".about: {why}")))?;
    let listed = modules::write(&listed).map_err(|why| Error::new(format!(".modules: {why}")))?;
    let sbat = format!(
        "{SBAT_HEADER}dukovo-stub,{stub_generation},Dukovo,dukovo-stub,{VERSION},\
         https://dukovo.org\n"
    );
    let stub = std::fs::read(&boot.stub).context(|| format!("reading {}", boot.stub.display()))?;
    pe::with_sections(
        &stub,
        &[
            (".about", about.as_bytes()),
            (".flags", flags.as_bytes()),
            (".modules", listed.as_bytes()),
            (".sbat", sbat.as_bytes()),
        ],
    )
    .map_err(|why| {
        Error::new(format!("making a startup image from {}: {why}", boot.stub.display()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put16(bytes: &mut [u8], at: usize, value: u16) {
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put32(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// A PE32+ file with one section, `.text`, whose `DllCharacteristics`
    /// and section flags are as asked.
    fn program(dll: u16, flags: u32) -> Vec<u8> {
        let mut file = vec![0u8; 0x600];
        file[..2].copy_from_slice(b"MZ");
        put32(&mut file, 0x3c, 0x40);
        file[0x40..0x44].copy_from_slice(b"PE\0\0");
        put16(&mut file, 0x44, 0x8664);
        put16(&mut file, 0x46, 1);
        put16(&mut file, 0x44 + 16, 240);
        let optional = 0x44 + 20;
        put16(&mut file, optional, 0x20b);
        put32(&mut file, optional + 32, 0x1000);
        put32(&mut file, optional + 36, 0x200);
        put32(&mut file, optional + 56, 0x2000);
        put32(&mut file, optional + 60, 0x400);
        put16(&mut file, optional + 70, dll);
        put32(&mut file, optional + 108, 16);
        let table = optional + 240;
        file[table..table + 6].copy_from_slice(b".text\0");
        put32(&mut file, table + 8, 0x100);
        put32(&mut file, table + 12, 0x1000);
        put32(&mut file, table + 16, 0x200);
        put32(&mut file, table + 20, 0x400);
        put32(&mut file, table + 36, flags);
        file
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ob-boot-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn checked(name: &str, bytes: &[u8]) -> Result<()> {
        checked_with(name, bytes, None)
    }

    fn checked_with(name: &str, bytes: &[u8], letters: Option<&[u8]>) -> Result<()> {
        let dir = scratch(name);
        let path = dir.join("program.efi");
        std::fs::write(&path, bytes).unwrap();
        let result = check_program(&path, letters);
        std::fs::remove_dir_all(&dir).unwrap();
        result
    }

    #[test]
    fn a_program_with_both_marks_and_no_writable_code_passes() {
        let file = program(NX_COMPAT | DYNAMIC_BASE, 0x6000_0020);
        checked("passes", &file).unwrap();
    }

    #[test]
    fn a_program_without_nx_compat_or_dynamic_base_is_refused_by_name() {
        let without_nx = checked("no-nx", &program(DYNAMIC_BASE, 0x6000_0020));
        assert!(without_nx.unwrap_err().to_string().contains("NX_COMPAT"));
        let without_base = checked("no-base", &program(NX_COMPAT, 0x6000_0020));
        assert!(without_base.unwrap_err().to_string().contains("DYNAMIC_BASE"));
    }

    #[test]
    fn a_section_that_is_writable_and_executable_is_refused() {
        let file = program(NX_COMPAT | DYNAMIC_BASE, 0xe000_0020);
        let why = checked("wx", &file).unwrap_err().to_string();
        assert!(why.contains(".text") && why.contains("writable and executable"), "{why}");
    }

    #[test]
    fn a_manager_must_hold_the_start_of_the_letters() {
        let letters: Vec<u8> =
            (0..200u8).map(|byte| byte.wrapping_mul(7).wrapping_add(3)).collect();
        let mut file = program(NX_COMPAT | DYNAMIC_BASE, 0x6000_0020);
        file.extend_from_slice(&letters);
        checked_with("letters", &file, Some(&letters)).unwrap();
        let without = program(NX_COMPAT | DYNAMIC_BASE, 0x6000_0020);
        let why = checked_with("no-letters", &without, Some(&letters)).unwrap_err().to_string();
        assert!(why.contains("letters"), "{why}");
        let empty = checked_with("empty", &file, Some(&[])).unwrap_err().to_string();
        assert!(empty.contains("letters"), "{empty}");
    }

    #[test]
    fn a_startup_image_names_its_files_by_hash_and_is_the_same_each_time() {
        let dir = scratch("image");
        let stub = dir.join("stub.efi");
        std::fs::write(&stub, program(NX_COMPAT | DYNAMIC_BASE, 0x6000_0020)).unwrap();
        let (kernel, archive) = (dir.join("radix"), dir.join("archive"));
        std::fs::write(&kernel, b"kernel").unwrap();
        std::fs::write(&archive, b"archive").unwrap();
        let boot = Boot {
            manager: dir.join("manager.efi"),
            stub,
            speech: dir.join("speech.dat"),
            speech_name: String::from("speech-0123456789abcdef.dat"),
        };
        let release = Release { version: "1.2.0", date: "2026-12-04" };
        let make = || {
            startup_image(
                &boot,
                Kind::Slot,
                release,
                "",
                Part { name: "radix", from: Source::File(&kernel) },
                &[("bootfs", Part { name: "archive", from: Source::File(&archive) })],
            )
            .unwrap()
        };
        let image = make();
        assert_eq!(image, make());
        let sections = pe::sections(&image, Layout::File).unwrap();
        let about = about::parse(sections.get(".about").unwrap().data).unwrap();
        assert_eq!(about.kind, Kind::Slot);
        assert_eq!(about.name.as_deref(), Some(SYSTEM_NAME));
        assert_eq!(about.version.as_deref(), Some("1.2.0"));
        assert_eq!(about.date.as_deref(), Some("2026-12-04"));
        let listed = modules::parse(sections.get(".modules").unwrap().data).unwrap();
        let mut digest = hash::Sha256::default();
        digest.update(b"kernel");
        assert_eq!(listed.kernel.sha256, digest.finish());
        assert_eq!(listed.kernel.name, "radix");
        assert_eq!(listed.modules[0].word, "bootfs");
        assert_eq!(listed.modules[0].file.name, "archive");
        assert!(sections.get(".flags").unwrap().data.is_empty());
        let sbat = std::str::from_utf8(sections.get(".sbat").unwrap().data).unwrap();
        assert_eq!(sbat.lines().count(), 2);
        assert!(sbat.starts_with("sbat,1,SBAT Version,"));
        assert!(sbat.contains(&format!(
            "dukovo-stub,{STUB_SBAT_GENERATION},Dukovo,dukovo-stub,{VERSION},"
        )));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_startup_image_of_a_revoked_stub_says_generation_0_and_changes_nothing_else() {
        let dir = scratch("revoked");
        let stub = dir.join("stub.efi");
        std::fs::write(&stub, program(NX_COMPAT | DYNAMIC_BASE, 0x6000_0020)).unwrap();
        let kernel = dir.join("radix");
        std::fs::write(&kernel, b"kernel").unwrap();
        let boot = Boot {
            manager: dir.join("manager.efi"),
            stub,
            speech: dir.join("speech.dat"),
            speech_name: String::from("speech-0123456789abcdef.dat"),
        };
        let release = Release { version: "1.2.0", date: "2026-12-04" };
        let part = || Part { name: "radix", from: Source::File(&kernel) };
        let current = startup_image(&boot, Kind::Slot, release, "", part(), &[]).unwrap();
        let revoked =
            startup_image_of_stub(&boot, Kind::Slot, release, "", part(), &[], 0).unwrap();
        let sbat = |image: &[u8]| {
            let sections = pe::sections(image, Layout::File).unwrap();
            String::from_utf8(sections.get(".sbat").unwrap().data.to_vec()).unwrap()
        };
        assert!(sbat(&revoked).contains(&format!("dukovo-stub,0,Dukovo,dukovo-stub,{VERSION},")));
        let current_line = format!("dukovo-stub,{STUB_SBAT_GENERATION},");
        assert_eq!(sbat(&current).replace(&current_line, "dukovo-stub,0,"), sbat(&revoked));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_release_date_is_written_year_month_day() {
        assert_eq!(date_of(1_796_342_400), "2026-12-04");
    }
}
