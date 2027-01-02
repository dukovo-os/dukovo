// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Building the boot images, with the GRUB `ob` builds (ADR 0306).
//!
//! A disk image, for a USB stick or a hard disk, is a GPT that the disk
//! engine makes, as rdisk and mkfs-fat do: GRUB for a BIOS in a BIOS boot
//! partition and the disk's first sector, as rgrub-setup puts it, an EFI
//! system partition the kernel's FAT crate fills, with UEFI's GRUB, and
//! the Dukovo root, with the system on Btrfs (ADR 0137). An ISO, for
//! optical media, is what xorriso makes of the same files, with El
//! Torito's boot images for both firmwares.
//!
//! The stick and the ISO boot the kernel and the whole boot archive from
//! the EFI system partition, as the live system ([`LIVE_CFG`]), which
//! takes no disk's root; both also carry the signed release the
//! installer installs: the stick on its DUKOVO_LIVE partition
//! ([`make_live`], ADR 0308), the ISO in its `release` directory, on a
//! disc labelled DUKOVO_LIVE ([`stage_release`], ADR 0433). An installed
//! system's disk (`ob image --installed`) boots from its root instead:
//! GRUB finds the root by its Btrfs UUID, reads the slot state beside its
//! grub.cfg, and hands over to the menu in the system's slot, which loads
//! the kernel and the startup archive from `@system.a/startup` or
//! `@system.b/startup` (ADRs 0307, 0451 and 0452). When an image will not
//! start, look first at its grub.cfg, made from `image/grub/`, and at
//! what [`stage_system`] put in the slot.

use std::fmt::Write;
use std::io::{Read, Seek, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::account::{self, Account};
use crate::config::{self, Profile};
use crate::process::{self, step};
use crate::secure_boot_cloud;
use disk::blockfile::BlockFile;

use manifest::comes_with::ON_MEDIUM;

use crate::boot::{self, Boot};
use crate::comes_with::Folder;
use crate::grub::{self, Grub};
use crate::identity::Ids;
use crate::sdk::machine;
use crate::userspace::For;
use crate::{
    Context, Ctx, Error, Result, VERSION, kernel, lab, licenses, release, rootfs, userspace,
};

mod uefi;
pub use uefi::{restage_startup, restage_startup_of_stub};

/// The folder of `out` where [`build_release`] puts the files of the image's
/// boot partition together, and which stays as it was for the last image.
pub(crate) const STAGING: &str = "image-root";

/// What goes into an image and where it is written.
pub struct ImageSpec<'a> {
    /// What kind of image it is: one of [`Kind::name`]'s for `ob image`'s
    /// and `ob sdk`'s, a test image's own name for a boot test's. Every
    /// identifier the image carries is made of it, with the version and the
    /// time ([`Ids`], ADR 0535), so that two builds of one kind agree and
    /// two kinds do not.
    pub kind: &'a str,
    /// The version of the system the image starts, which its startup image
    /// names: Spark refuses to start a slot of another.
    pub version: &'a str,
    /// Kernel to boot.
    pub kernel: &'a Path,
    /// GRUB menu timeout in seconds.
    pub timeout: u32,
    /// Kernel command line.
    pub cmdline: &'a str,
    /// Intel updates and AMD containers to load as a boot module, if any.
    pub microcode: Option<Vec<u8>>,
    /// The user programs: the test image and the boot archive, each
    /// loaded as a boot module.
    pub programs: Option<&'a userspace::Programs>,
    /// The serial number of the disk for a disk check entry in the boot
    /// menu, with Linux's side of the check beside it ([`disk_check`]).
    pub disk_check: Option<&'a str>,
    /// A file holding the Dukovo root's filesystem ([`make_root`]), to put
    /// after the image's partitions ([`append_root`]).
    pub root: Option<&'a Path>,
    /// A file holding the install stick's DUKOVO_LIVE filesystem
    /// ([`make_live`]), to put after the image's partitions
    /// ([`append_live`]).
    pub live: Option<&'a Path>,
    /// For an ISO, the signed release's repository ([`stage_release`]),
    /// put in the disc's `release` directory; the disc is then labelled
    /// DUKOVO_LIVE, which the live system looks for (ADR 0433).
    pub release: Option<&'a Path>,
    /// For an installed system, a folder holding Rescue as it goes on the
    /// EFI system partition, `boot/rescue` ([`make_root`] with
    /// [`Extras::rescue`], ADR 0460), copied into the partition.
    pub rescue: Option<&'a Path>,
    /// The boot menu, and so how the image starts the system.
    pub menu: Menu,
    /// Staging directory, recreated on every build.
    pub staging: PathBuf,
    /// Output file.
    pub output: PathBuf,
    /// Whether it is an ISO for optical media, not a disk image.
    pub iso: bool,
}

/// Which boot menu an image has, and so how it starts the system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    /// The boot tests' and the disk check's (`image/grub/grub.cfg.in`):
    /// the whole system from the boot archive, or from the first disk
    /// that holds a Dukovo root.
    Tests,
    /// The install stick's and the ISO's ([`LIVE_CFG`]): the live system,
    /// from the boot archive, which takes no disk's root (ADR 0308), with
    /// [`LIVE_DEFAULT`] started when nobody chooses one.
    Live,
    /// An installed system's ([`INSTALLED_CFG`]): the kernel and the
    /// startup archive from the slot of the root with this Btrfs UUID
    /// (ADR 0307). Its EFI system partition holds GRUB and its menu, and
    /// the microcode, but no kernel or archive.
    Installed([u8; 16]),
}

/// Which image `ob image` makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The install stick: the live system, from the boot archive, and on
    /// its DUKOVO_LIVE partition the signed release the installer
    /// installs (ADR 0308).
    Stick,
    /// An ISO for optical media and virtual machines: the live system,
    /// and in its `release` directory the signed release the installer
    /// installs, on a disc labelled DUKOVO_LIVE (ADR 0433).
    Iso,
    /// The disk of an installed system: the layout dukovo-install leaves,
    /// less the swap, starting from the root's slot (ADR 0307).
    Installed,
    /// An installed system's disk for the Dukovo Lab: the lab's account,
    /// key and sshd beside the system's slot, which is a release's
    /// (ADR 0401). Never a release itself.
    Lab,
    /// A cloud machine's disk: an installed system's, with cloud-setup(8)
    /// and sshd turned on, raw and in the formats of [`CLOUD_FORMATS`]
    /// beside it (ADR 0328).
    Cloud,
    /// The disk of the SDK's test machine, which `ob sdk --machine` makes
    /// (ADR 1243): an installed system's, with what [`machine::stage`] puts
    /// in it. Never a release itself.
    Machine,
}

impl Kind {
    /// Whether the image is an installed system's disk, which boots its
    /// root rather than the live system.
    pub fn installed(self) -> bool {
        matches!(self, Self::Installed | Self::Lab | Self::Cloud | Self::Machine)
    }

    /// The kind's name, which its identifiers are made of ([`Ids`]).
    pub fn name(self) -> &'static str {
        match self {
            Self::Stick => "stick",
            Self::Iso => "iso",
            Self::Installed => "installed",
            Self::Lab => "lab",
            Self::Cloud => "cloud",
            Self::Machine => "machine",
        }
    }
}

/// File name of a release image.
pub fn file_name(kind: Kind) -> String {
    match kind {
        Kind::Stick => format!("dukovo-{VERSION}-x86_64.img"),
        Kind::Iso => format!("dukovo-{VERSION}-x86_64.iso"),
        Kind::Installed => format!("dukovo-{VERSION}-x86_64-installed.img"),
        Kind::Lab => format!("dukovo-{VERSION}-x86_64-lab.img"),
        Kind::Cloud => format!("dukovo-{VERSION}-x86_64-cloud.img"),
        Kind::Machine => format!("dukovo-{VERSION}-x86_64-machine.img"),
    }
}

/// The formats a cloud image is written in beside the raw one, each by
/// the host's `qemu-img` (ADR 0328): its extension, qemu-img's name for
/// it, its options, and what takes it. Azure takes only a fixed VHD
/// (qemu-img's `vpc`) whose size is a whole number of MiB, which
/// [`convert_cloud`] makes it (ADR 0423).
pub const CLOUD_FORMATS: [(&str, &str, &[&str], &str); 4] = [
    ("qcow2", "qcow2", &["-c"], "KVM, Proxmox, OpenStack and DigitalOcean"),
    ("vmdk", "vmdk", &["-o", "subformat=monolithicSparse"], "VMware and VirtualBox"),
    ("vhdx", "vhdx", &["-o", "subformat=dynamic"], "Hyper-V"),
    ("vhd", "vpc", &["-o", "subformat=fixed,force_size=on"], "Azure"),
];

/// What Azure rounds nothing to: a VHD's size must be a multiple of it.
const AZURE_ALIGN: u64 = 1 << 20;

/// Writes the raw cloud image `raw` in each of [`CLOUD_FORMATS`] beside
/// it, with the host's `qemu-img`, which runs on the build machine alone
/// and is never shipped (GPL-2.0). Returns the files written.
///
/// The fixed VHD is made first at the raw image's size rounded up to a
/// whole MiB (`force_size`, so that qemu-img keeps that size rather than
/// rounding it to a disk geometry), and the image is written into it: its
/// last bytes are zeros past the GPT's backup, which the root's growing
/// at boot moves to the disk's end, as it does on any larger disk.
pub fn convert_cloud(raw: &Path) -> Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    for (extension, format, options, _) in CLOUD_FORMATS {
        let output = raw.with_extension(extension);
        step(&format!("Writing the cloud image as {format}: {}", output.display()));
        let _ = std::fs::remove_file(&output);
        let mut convert: Vec<std::ffi::OsString> = vec!["convert".into(), "-q".into()];
        if format == "vpc" {
            let size = std::fs::metadata(raw)
                .map_err(|err| Error::new(format!("reading {}: {err}", raw.display())))?
                .len()
                .next_multiple_of(AZURE_ALIGN);
            let mut create: Vec<std::ffi::OsString> = vec!["create".into(), "-q".into()];
            create.extend(["-f".into(), format.into()]);
            create.extend(options.iter().map(Into::into));
            create.extend([output.clone().into(), size.to_string().into()]);
            qemu_img(&create, &output)?;
            // Into the VHD just made, rather than a new one.
            convert.push("-n".into());
        } else {
            convert.extend(options.iter().map(Into::into));
        }
        convert.extend(["-f".into(), "raw".into(), "-O".into(), format.into()]);
        convert.extend([raw.into(), output.clone().into()]);
        qemu_img(&convert, &output)?;
        written.push(output);
    }
    Ok(written)
}

/// Runs the host's `qemu-img` with `args`, writing `output`.
pub(crate) fn qemu_img(args: &[std::ffi::OsString], output: &Path) -> Result<()> {
    let status = std::process::Command::new("qemu-img").args(args).status().map_err(|err| {
        Error::new(format!(
            "running qemu-img: {err} (install it: qemu-utils on Debian and Ubuntu, qemu-img on \
             Fedora)"
        ))
    })?;
    if !status.success() {
        crate::bail!("qemu-img could not write {}: {status}", output.display());
    }
    Ok(())
}

/// Path of the microcode module inside the image.
pub const MICROCODE_PATH: &str = "/boot/firmware/intel-ucode.bin";

/// What `ob image` and `ob run` put into the image beyond dukovo.toml.
#[derive(Default)]
pub struct Overrides {
    /// Kernel flags instead of `boot.cmdline`.
    pub cmdline: Option<String>,
    /// Microcode file or directory instead of `image.microcode`.
    pub microcode: Option<String>,
    /// The serial number of a disk to add the disk check of (ADR 0122).
    pub disk_check: Option<String>,
    /// Whether the programs that test the system are in it, which no image
    /// for people has (ADR 1361).
    pub tests: bool,
    /// An account to make in the root (ADR 0218).
    pub account: Option<Account>,
    /// The lab key and password a [`Kind::Lab`] image trusts (ADRs 0401
    /// and 0408).
    pub lab: Option<lab::Access>,
    /// The release repository the stick or ISO carries, laid out already:
    /// the project's release as the update server serves it, which
    /// `./ob release images` lays out (ADR 0779). Without it, the image
    /// carries a release this machine signs with its own keys.
    pub release: Option<PathBuf>,
}

/// Builds the kernel and the release image described by dukovo.toml.
pub fn build_release(
    ctx: &Ctx,
    profile: Profile,
    kind: Kind,
    overrides: &Overrides,
) -> Result<PathBuf> {
    let microcode_source = overrides.microcode.as_deref().unwrap_or(&ctx.config.image.microcode);
    let microcode = if microcode_source.is_empty() {
        None
    } else {
        Some(read_microcode(ctx, Path::new(microcode_source))?)
    };
    if overrides.account.is_some() && !kind.installed() {
        crate::bail!(
            "an account goes into an installed system's root, which only --installed makes: \
             the stick and the ISO run the live system, which keeps no accounts"
        );
    }
    // The lab's bits go into the lab image alone, and it needs them all.
    if overrides.lab.is_some() != (kind == Kind::Lab) {
        crate::bail!("the lab key goes into the lab image, and the lab image needs one");
    }
    if overrides.release.is_some() && !matches!(kind, Kind::Stick | Kind::Iso) {
        crate::bail!("a release is carried by the stick and the ISO, which install it");
    }
    let carried = overrides.release.as_deref();
    let comes_with = Folder::configured(ctx)?;
    let kernel = kernel::build(ctx, profile)?;
    // The lab's tests need systools' lab routes, which no other image has.
    let whom = match kind {
        Kind::Lab => For::Lab,
        // The disk check is one of the test programs.
        _ if overrides.tests || overrides.disk_check.is_some() => For::Tests,
        _ => For::People,
    };
    let programs = userspace::build_for(ctx, profile, whom)?;
    let (root, live) = (ctx.out.join("root.btrfs"), ctx.out.join("live.btrfs"));
    let rescue = ctx.out.join("rescue-staging");
    let menu = match kind {
        Kind::Installed | Kind::Lab | Kind::Cloud | Kind::Machine => {
            let staging = ctx.out.join("root-staging");
            let secure_boot = (kind == Kind::Cloud).then(|| ctx.out.join("secure-boot"));
            let extras = Extras {
                account: overrides.account.as_ref(),
                lab: overrides.lab.as_ref(),
                cloud: kind == Kind::Cloud,
                secure_boot: secure_boot.as_deref(),
                machine: kind == Kind::Machine,
                // A test machine that does not start is made anew.
                rescue: (kind != Kind::Machine).then_some(rescue.as_path()),
            };
            Menu::Installed(make_root(ctx, &kernel, &programs, &staging, &root, extras)?)
        }
        Kind::Stick => {
            let staging = ctx.out.join("live-staging");
            make_live(ctx, (&kernel, &programs), comes_with.as_ref(), carried, &staging, &live)?;
            Menu::Live
        }
        Kind::Iso => Menu::Live,
    };
    // The ISO's release, staged where the stick's is.
    let release = match kind {
        Kind::Iso => {
            let staging = ctx.out.join("live-staging");
            Some(stage_release(ctx, (&kernel, &programs), comes_with.as_ref(), carried, &staging)?)
        }
        _ => None,
    };
    // The features' flags go on whichever command line the image boots.
    let cmdline = overrides.cmdline.as_deref().unwrap_or(&ctx.config.boot.cmdline);
    let cmdline = ctx.config.features.cmdline(cmdline);
    let version = if kind == Kind::Machine { machine::version() } else { VERSION.into() };
    let built = build(
        ctx,
        &ImageSpec {
            kind: kind.name(),
            version: &version,
            kernel: &kernel,
            timeout: ctx.config.boot.timeout,
            cmdline: &cmdline,
            microcode,
            programs: Some(&programs),
            disk_check: overrides.disk_check.as_deref(),
            root: kind.installed().then_some(root.as_path()),
            live: (kind == Kind::Stick).then_some(live.as_path()),
            release: release.as_deref(),
            rescue: (kind.installed() && kind != Kind::Machine)
                .then(|| rescue.join("esp"))
                .as_deref(),
            menu,
            staging: ctx.out.join(STAGING),
            output: ctx.out.join(file_name(kind)),
            iso: kind == Kind::Iso,
        },
    );
    let _ = std::fs::remove_file(&root);
    let _ = std::fs::remove_file(&live);
    let _ = std::fs::remove_dir_all(ctx.out.join("live-staging"));
    let _ = std::fs::remove_dir_all(&rescue);
    built?;
    let output = ctx.out.join(file_name(kind));
    // Its budget is the packed disk's ([`machine::package`]).
    if kind == Kind::Machine {
        return Ok(output);
    }
    let mut written = vec![output.clone()];
    if kind == Kind::Cloud {
        written.extend(convert_cloud(&output)?);
    }
    for image in &written {
        check_size(image)?;
    }
    Ok(output)
}

/// The size every image `ob image` writes is held under (ADR 0427):
/// 4 GiB, the most a file on FAT32 can hold, so that an image copies to
/// any stick or drive and downloads in minutes.
pub const IMAGE_BUDGET: u64 = 4 << 30;

/// Fails when the image at `path` is not under [`IMAGE_BUDGET`], and
/// says how much of it the image takes.
fn check_size(path: &Path) -> Result<()> {
    let size = std::fs::metadata(path).context(|| format!("reading {}", path.display()))?.len();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if size >= IMAGE_BUDGET {
        crate::bail!(
            "{name} is {} MiB, not under the {} MiB every image is held to (ADR 0427)",
            size >> 20,
            IMAGE_BUDGET >> 20
        );
    }
    step(&format!(
        "{name}: {} MiB, under the {} GiB budget",
        size.div_ceil(1 << 20),
        IMAGE_BUDGET >> 30
    ));
    Ok(())
}

/// Reads microcode from a file of Intel updates or AMD containers, or
/// from every file in a directory such as `/lib/firmware/intel-ucode` or
/// `/lib/firmware/amd-ucode`, or in the directories one level below one
/// that holds both, and checks that it holds at least one valid piece.
/// The Intel updates come first in the result: each is a multiple of
/// 1 KiB long, which keeps the next one's data 16-byte aligned as the
/// processor wants it, and an AMD container, which has no such size, goes
/// after them.
pub fn read_microcode(ctx: &Ctx, path: &Path) -> Result<Vec<u8>> {
    let mut files = Vec::new();
    if path.is_dir() {
        microcode_files(path, true, &mut files)?;
    } else {
        files.push(path.to_path_buf());
    }
    let (mut intel, mut amd) = (Vec::new(), Vec::new());
    let (mut intel_updates, mut amd_patches, mut invalid) = (0, 0, 0);
    for file in &files {
        let data =
            std::fs::read(file).context(|| format!("reading microcode {}", file.display()))?;
        for piece in radix_microcode::pieces(&data) {
            match piece {
                Ok(radix_microcode::Piece::Intel(update)) => {
                    intel.extend_from_slice(update.bytes());
                    intel_updates += 1;
                }
                Ok(radix_microcode::Piece::Amd(container)) => {
                    amd.extend_from_slice(container.bytes());
                    amd_patches += container.patches().count();
                }
                Err(_) => invalid += 1,
            }
        }
    }
    if intel_updates + amd_patches == 0 {
        return Err(Error::new(format!(
            "{} holds no Intel or AMD microcode updates",
            ctx.display(path)
        ))
        .hint(
            "give the raw update files, such as /lib/firmware/intel-ucode from the \
             intel-microcode package, and /lib/firmware/amd-ucode from the amd64-microcode \
             package or linux-firmware, not an initramfs image",
        ));
    }
    step(&format!(
        "Adding {intel_updates} Intel microcode updates and {amd_patches} AMD patches from {}{}",
        ctx.display(path),
        if invalid > 0 { format!(" (skipped {invalid} damaged ones)") } else { String::new() }
    ));
    intel.extend_from_slice(&amd);
    Ok(intel)
}

/// Adds the files of `dir` to `files` in name order, and those of the
/// directories in it if `recurse`. Signatures that ship beside the files
/// (`*.asc`, `*.md5`) are not microcode.
fn microcode_files(dir: &Path, recurse: bool, files: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir).context(|| format!("reading {}", dir.display()))? {
        entries.push(entry.context(|| format!("reading {}", dir.display()))?.path());
    }
    entries.sort();
    for entry in entries {
        if entry.is_file() {
            let signature = entry.extension().is_some_and(|ext| ext == "asc" || ext == "md5");
            if !signature {
                files.push(entry);
            }
        } else if recurse && entry.is_dir() {
            microcode_files(&entry, false, files)?;
        }
    }
    Ok(())
}

/// Fills `@VERSION@`, `@TIMEOUT@`, `@CMDLINE@`, `@MODULES@` and
/// `@ENTRIES@` in the grub.cfg template. `modules` are (path, command
/// line) pairs, and `entries` more menu entries.
pub fn render_grub_cfg(
    template: &str,
    timeout: u32,
    cmdline: &str,
    modules: &[(&str, &str)],
    entries: &str,
) -> Result<String> {
    config::validate_cmdline(cmdline)?;
    let lines = module_lines(modules);
    let rendered = template
        .replace("@VERSION@", VERSION)
        .replace("@TIMEOUT@", &timeout.to_string())
        .replace("@CMDLINE@", cmdline.trim())
        .replace("@MODULES@", &lines)
        .replace("@ENTRIES@", entries);
    if let Some(name) = find_placeholder(&rendered) {
        crate::bail!("image/grub/grub.cfg.in uses unknown placeholder {name}");
    }
    Ok(rendered)
}

/// A menu entry's `module2` lines for `modules`.
fn module_lines(modules: &[(&str, &str)]) -> String {
    let mut lines = String::new();
    for (path, args) in modules {
        let _ = writeln!(lines, "    module2 {path} {args}");
    }
    lines
}

/// The GRUB configuration of an installed system's EFI system partition,
/// whose `@ROOT_UUID@` the installer fills too (ADR 0307).
pub const INSTALLED_CFG: &str = "image/grub/installed.cfg.in";

/// The GRUB configuration of the install stick and the ISO, which start
/// the live system (ADR 0308).
pub const LIVE_CFG: &str = "image/grub/live.cfg.in";

/// The boot tests' and the disk check's GRUB configuration.
const TESTS_CFG: &str = "image/grub/grub.cfg.in";

/// Where the live menu's theme is, beside its grub.cfg (ADR 0402):
/// [`LIVE_CFG`] loads it from there.
const THEME_DIR: &str = "boot/grub/theme";

/// The boot menu in each slot, beside its kernel, which the installed
/// menu hands over to ([`SLOT_MENU`], ADR 0451).
pub const MENU_CFG: &str = "image/grub/menu.cfg";

/// Rescue's boot menu entry (ADR 0460), which an installed system's EFI
/// system partition holds as `boot/grub/rescue.cfg` beside its menu, and
/// the boot archive beside [`INSTALLER_MENU`] for dukovo-install(8).
pub const RESCUE_CFG: &str = "image/grub/rescue.cfg";

/// Where a slot keeps its start menu's theme (ADR 0505), beside GRUB's
/// images and the installed menu dukovo-install(8) puts on disks: the
/// boot archive's `system/boot/grub/theme`, which the installed menu
/// loads from the default slot when the menu can show. Not in
/// [`SLOT_STARTUP`], which holds only files, as Rescue copies it.
pub const SLOT_THEME: &str = "boot/grub/theme";

/// The installed menu's placeholder for the serial console's flag, which
/// the installer fills with ` console=ttyS0` on a system it installs over
/// the first serial port, and with nothing otherwise (ADR 0318).
const CONSOLE: &str = "@CONSOLE@";

/// [`INSTALLED_CFG`] with the root's UUID in it and no serial console,
/// the other placeholders left for [`render_grub_cfg`].
fn installed_template(ctx: &Ctx, uuid: [u8; 16]) -> Result<String> {
    let path = ctx.root.join(INSTALLED_CFG);
    let template =
        std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
    Ok(template.replace("@ROOT_UUID@", &uuid_text(uuid)).replace(CONSOLE, ""))
}

/// The entry of the live menu that starts when nobody chooses one: Try,
/// on a release's stick and ISO as in the boot tests' image, so that a
/// stick left in a machine installs nothing by itself (ADR 1063). A
/// boot test that tests the installer adds `install` to its own command
/// line, and a lab test chooses an install entry with the keys.
pub const LIVE_DEFAULT: &str = "try";

/// The live menu's template with [`LIVE_DEFAULT`] as its default.
fn live_template(template: &str) -> String {
    template.replace("@DEFAULT@", LIVE_DEFAULT)
}

/// The installed system's menu in the system's GRUB folder, which
/// dukovo-install(8) writes on the EFI system partition of the disk it
/// installs, with the root's UUID in it (ADR 0309).
pub const INSTALLER_MENU: &str = "installed.cfg";

/// Writes [`INSTALLER_MENU`] into `dir`: [`INSTALLED_CFG`] with this
/// build's timeout and command line, and `@ROOT_UUID@` and `@CONSOLE@`
/// left for the installer. Gives its path.
pub fn installer_menu(ctx: &Ctx, dir: &Path) -> Result<PathBuf> {
    let path = ctx.root.join(INSTALLED_CFG);
    let template =
        std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
    let boot = &ctx.config.boot;
    let menu = installer_menu_text(&template, boot.timeout, &boot.cmdline)?;
    process::create_dir(dir)?;
    let out = dir.join(INSTALLER_MENU);
    std::fs::write(&out, menu).context(|| format!("writing {}", out.display()))?;
    Ok(out)
}

/// The text of [`INSTALLER_MENU`]: [`render_grub_cfg`] refuses a
/// placeholder it does not fill, so the installer's are held out of its
/// sight and put back after.
fn installer_menu_text(template: &str, timeout: u32, cmdline: &str) -> Result<String> {
    const HELD_ROOT: &str = "\u{1}ROOT_UUID\u{1}";
    const HELD_CONSOLE: &str = "\u{1}CONSOLE\u{1}";
    let held = template.replace("@ROOT_UUID@", HELD_ROOT).replace(CONSOLE, HELD_CONSOLE);
    Ok(render_grub_cfg(&held, timeout, cmdline, &[], "")?
        .replace(HELD_ROOT, "@ROOT_UUID@")
        .replace(HELD_CONSOLE, CONSOLE))
}

/// A UUID as GRUB's `search --fs-uuid`, Linux's `blkid` and the kernel's
/// command line write it: lowercase, in groups of 8, 4, 4, 4 and 12
/// digits.
pub fn uuid_text(uuid: [u8; 16]) -> String {
    let mut text = String::with_capacity(36);
    for (i, byte) in uuid.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// Where the disk check's program is in the boot archive.
const DISK_CHECK_PROGRAM: &str = "/system/tests/posix/disktest";

/// Where the POSIX benchmarks are in the boot archive.
const BENCH_PROGRAM: &str = "/system/tests/posix/bench";

/// The boot menu entry of the disk check of the disk with serial number
/// `serial` (ADR 0122), which runs the kernel's benchmarks and then its
/// program under Spark, with no disk mounted, which also runs the POSIX
/// benchmarks (ADR 0124);
/// and Linux's side of the check in the image's `crosscheck` directory:
/// the program built for Linux, linked against the live system's C
/// library so that the image carries none of it, the benchmarks built
/// for Linux as static programs, and `run.sh`.
fn disk_check(
    ctx: &Ctx,
    spec: &ImageSpec<'_>,
    serial: &str,
    modules: &[(&str, &str)],
) -> Result<String> {
    let valid = !serial.is_empty()
        && serial.len() <= 40
        && serial.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if !valid {
        crate::bail!(
            "--disk-check takes a disk's serial number, of up to 40 letters, digits, dots, \
             dashes and underscores, not `{serial}`"
        );
    }
    if spec.cmdline.split_whitespace().any(|word| word == "--") {
        crate::bail!(
            "--disk-check runs a program of its own under Spark, so the kernel command line \
             cannot have a `--` part"
        );
    }
    if spec.cmdline.split_whitespace().any(|word| word.starts_with("selftest=")) {
        crate::bail!(
            "--disk-check runs the kernel's benchmarks, so the kernel command line cannot \
             name another self-test"
        );
    }
    step(&format!("Adding the disk check of the disk with serial number {serial}"));
    let dir = spec.staging.join("crosscheck");
    process::create_dir(&dir)?;
    let compiler = crate::ports::find_clang()
        .map(|(clang, _)| clang)
        .or_else(|| process::find_program("cc"))
        .ok_or_else(|| {
            Error::new("no C compiler is installed, for Linux's side of the disk check")
                .hint("run `./ob doctor`")
        })?;
    let mut cmd = Command::new(compiler);
    cmd.args(["-std=c11", "-D_GNU_SOURCE", "-O2", "-Wall", "-o"])
        .arg(dir.join("disktest"))
        .arg(ctx.root.join("userspace/posix/disktest.c"));
    process::run(ctx, &mut cmd)?;
    crate::bench::posix_for_linux(ctx, &dir)?;
    process::copy(&crate::bench::linux_bench_static(ctx)?, &dir.join("linux-bench"))?;
    let template = ctx.root.join("image/crosscheck/run.sh.in");
    let script =
        std::fs::read_to_string(&template).context(|| format!("reading {}", template.display()))?;
    let run = dir.join("run.sh");
    std::fs::write(&run, script.replace("@SERIAL@", serial))
        .context(|| format!("writing {}", run.display()))?;
    let cmdline = spec.cmdline.trim();
    let space = if cmdline.is_empty() { "" } else { " " };
    Ok(format!(
        "\nmenuentry \"{}\" {{\n    multiboot2 /boot/radix {cmdline}{space}{}\n{}    boot\n}}\n",
        uefi::disk_check_title(serial),
        uefi::disk_check_flags(serial),
        module_lines(modules)
    ))
}

/// Returns the first `@NAME@` left in `text`.
fn find_placeholder(text: &str) -> Option<&str> {
    let mut rest = text;
    while let Some(start) = rest.find('@') {
        let after = &rest[start + 1..];
        if let Some(len) = after.find('@') {
            let name = &after[..len];
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_uppercase() || c == '_') {
                return Some(&rest[start..start + len + 2]);
            }
        }
        rest = after;
    }
    None
}

/// Builds an image from `spec`: a disk image (a USB stick's), or an ISO
/// for optical media when [`ImageSpec::iso`] says so, each booting with
/// the GRUB `./ob` builds ([`grub::build`]) under a PC's BIOS and UEFI.
pub fn build(ctx: &Ctx, spec: &ImageSpec<'_>) -> Result<()> {
    if spec.iso && process::find_program("xorriso").is_none() {
        return Err(Error::new("xorriso is needed to write the ISO but is not installed")
            .hint("run `./ob doctor` to see what is missing"));
    }
    let grub = grub::build(ctx)?;
    let memtest = crate::memtest::build(ctx)?;
    let boot = boot::build(ctx)?;

    step(&format!("Assembling the boot image {}", ctx.display(&spec.output)));
    for dir in [&spec.staging, &grub_work(spec)] {
        if dir.exists() {
            std::fs::remove_dir_all(dir).context(|| format!("removing {}", dir.display()))?;
        }
    }
    let installed = matches!(spec.menu, Menu::Installed(_));
    if installed && (spec.iso || spec.disk_check.is_some()) {
        crate::bail!(
            "an installed system's disk is neither an ISO nor a disk check's image: those boot \
             the system from memory"
        );
    }
    // An installed system's kernel is in its slot, with its startup
    // archive and the memory test.
    if !installed {
        kernel::copy_for_image(ctx, spec.kernel, &spec.staging.join("boot/radix"))?;
        process::copy(&memtest.program, &spec.staging.join(LIVE_MEMTEST))?;
    }
    let manifest = licenses::install(
        ctx,
        &spec.staging,
        &licenses::Extras {
            grub: &grub,
            memtest: &memtest,
            microcode: licenses::Microcode::of(spec.microcode.as_deref()),
            programs: spec.programs.map(|programs| &programs.ports),
        },
    )?;
    let mut modules = Vec::new();
    if let Some(programs) = spec.programs.filter(|_| !installed) {
        // The kernel finds each module by the word on its command line.
        for (from, path, word) in [
            (&programs.usertests, userspace::USERTESTS_PATH, userspace::USERTESTS_WORD),
            (&programs.bootfs, userspace::BOOTFS_PATH, userspace::BOOTFS_WORD),
        ] {
            process::copy(from, &spec.staging.join(path.trim_start_matches('/')))?;
            modules.push((path, word));
        }
    }
    if let Some(microcode) = &spec.microcode {
        let path = spec.staging.join(MICROCODE_PATH.trim_start_matches('/'));
        process::create_dir(path.parent().expect("the microcode path has a parent"))?;
        std::fs::write(&path, microcode).context(|| format!("writing {}", path.display()))?;
        // The kernel recognises the module by this word on its command line.
        modules.push((MICROCODE_PATH, "microcode"));
    }
    let read = |name: &str| {
        let path = ctx.root.join(name);
        std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))
    };
    let template = match spec.menu {
        Menu::Installed(uuid) => installed_template(ctx, uuid)?,
        Menu::Live => live_template(&read(LIVE_CFG)?),
        Menu::Tests => read(TESTS_CFG)?,
    };
    let entries = match spec.disk_check {
        Some(serial) => disk_check(ctx, spec, serial, &modules)?,
        None => String::new(),
    };
    let grub_cfg = render_grub_cfg(&template, spec.timeout, spec.cmdline, &modules, &entries)?;
    let cfg_path = spec.staging.join("boot/grub/grub.cfg");
    process::create_dir(cfg_path.parent().expect("grub.cfg has a parent"))?;
    // The live menu is drawn in Dukovo's colours, its box as tall as its
    // entries (ADR 0402).
    if let Menu::Live = spec.menu {
        let entries = grub_cfg.lines().filter(|l| l.trim_start().starts_with("menuentry ")).count();
        crate::grub_theme::write(
            &spec.staging.join(THEME_DIR),
            VERSION,
            entries,
            crate::grub_theme::Place::Stick,
        )?;
    }
    std::fs::write(&cfg_path, grub_cfg).context(|| format!("writing {}", cfg_path.display()))?;
    // UEFI starts every image but an installed system's through its startup
    // image, which names the files the staging holds now.
    let start = match spec.menu {
        Menu::Installed(_) => None,
        _ => Some(uefi::start_files(ctx, spec, &boot, &modules)?),
    };
    if let (Some(start), false) = (&start, spec.iso) {
        uefi::write_start_files(&boot, start, &spec.staging)?;
    }
    // An installed system's slot state, beside its menu, in both copies:
    // slot A, the only one, as dukovo-install(8) leaves it (ADR 0452).
    if installed {
        write_slot_state(&spec.staging)?;
        write_rescue_entry(ctx, &spec.staging)?;
    }
    if let Menu::Installed(uuid) = spec.menu {
        uefi::write_installed_start(ctx, spec, &boot, uuid, &spec.staging)?;
    }
    if let Some(rescue) = spec.rescue {
        copy_tree(rescue, &spec.staging)?;
    }
    if let Some(parent) = spec.output.parent() {
        process::create_dir(parent)?;
    }

    let time = image_time(ctx);
    let ids = Ids::new(VERSION, time, spec.kind);
    process::create_dir(&grub_work(spec))?;
    if spec.iso {
        let start = start.as_ref().expect("an ISO starts the live system");
        make_iso(ctx, spec, &grub, &ids, (&boot, start))?;
    } else {
        make_stick(ctx, spec, &grub, &ids)?;
    }
    let _ = std::fs::remove_dir_all(grub_work(spec));
    if let Some(root) = spec.root {
        step("Adding the Dukovo root partition");
        append_root(&spec.output, root)?;
    }
    if let Some(live) = spec.live {
        step("Adding the DUKOVO_LIVE partition, with the signed release");
        append_live(&spec.output, live)?;
    }
    // A copy of the manifest next to the image, for release pages and CI.
    let sidecar = spec.output.with_extension("spdx");
    std::fs::write(&sidecar, manifest).context(|| format!("writing {}", sidecar.display()))?;
    Ok(())
}

/// Writes both copies of the slot state an install leaves into the EFI
/// system partition staged in `esp`.
fn write_slot_state(esp: &Path) -> Result<()> {
    let block = slots::State::installed().encode();
    for name in slots::state::COPIES {
        let path = esp.join(name);
        process::create_dir(path.parent().expect("a copy is in a folder"))?;
        std::fs::write(&path, block).context(|| format!("writing {}", path.display()))?;
    }
    Ok(())
}

/// Writes Rescue's menu entry, [`RESCUE_CFG`], and its count of starts
/// not seen through, at 0, beside the menu in the EFI system partition
/// staged in `esp`, as dukovo-install(8) leaves them (ADR 0460). The
/// entry is on the menu only where Rescue's files are too.
fn write_rescue_entry(ctx: &Ctx, esp: &Path) -> Result<()> {
    let grub = esp.join("boot/grub");
    process::create_dir(&grub)?;
    process::copy(&ctx.root.join(RESCUE_CFG), &grub.join("rescue.cfg"))?;
    let count = esp.join(slots::rescue::COUNT);
    std::fs::write(&count, slots::rescue::encode(0))
        .context(|| format!("writing {}", count.display()))
}

/// Copies the files of the tree at `from` into `to`, folders and all.
pub fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    process::create_dir(to)?;
    let entries = std::fs::read_dir(from).context(|| format!("reading {}", from.display()))?;
    for entry in entries {
        let entry = entry.context(|| format!("reading {}", from.display()))?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if source.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            process::copy(&source, &target)?;
        }
    }
    Ok(())
}

/// Where the GRUB images an image is made with are made: beside its
/// staging directory.
fn grub_work(spec: &ImageSpec<'_>) -> PathBuf {
    spec.staging.with_extension("grub")
}

/// When an image is made, in seconds since 1970: [`source_date_epoch`],
/// or now.
pub fn image_time(ctx: &Ctx) -> u64 {
    source_date_epoch(ctx).and_then(|epoch| epoch.parse().ok()).unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    })
}

/// The size of a disk image's BIOS boot partition, which GRUB's
/// `core.img` is in for a PC's BIOS, in sectors: a MiB.
const BIOS_BOOT_SECTORS: u64 = 2048;

/// The label of an image's EFI system partition.
const ESP_LABEL: &str = "DUKOVO";

/// The EFI system partition of an installed system's test image: the
/// installer's (`EFI_BYTES`, installer/src/plan.rs).
const INSTALLED_ESP_BYTES: u64 = 512 << 20;

/// The most Rescue may take of an EFI system partition of
/// [`INSTALLED_ESP_BYTES`], the size every machine was installed with
/// (ADR 0939): beside it are the startup files of two slots, the boot
/// managers and what those grow by from release to release.
const RESCUE_MAX_BYTES: u64 = 400 << 20;

/// Refuses a Rescue, staged in `esp`, that would not fit on an installed
/// system's EFI system partition: a machine that updates itself could not
/// write it, and would keep an older release's (UPD-102).
fn check_rescue_fits(esp: &Path) -> Result<()> {
    let bytes = tree_bytes(&esp.join(system_release::rescue::DIR))?;
    step(&format!(
        "Rescue takes {} MiB of the {} MiB it may",
        bytes.div_ceil(1 << 20),
        RESCUE_MAX_BYTES >> 20
    ));
    if bytes > RESCUE_MAX_BYTES {
        return Err(Error::new(format!(
            "Rescue is {} MiB, more than the {} MiB an installed system's EFI system partition \
             has room for, so no machine could update its own: make the release smaller (ADR 0939)",
            bytes.div_ceil(1 << 20),
            RESCUE_MAX_BYTES >> 20
        )));
    }
    Ok(())
}

/// Makes the disk image `spec.output` from the staging directory (ADR
/// 0306): a GPT with GRUB's `core.img` in its first partition, a BIOS
/// boot partition, and an EFI system partition second, FAT32, holding
/// the staging tree and UEFI's GRUB as `EFI/BOOT/BOOTX64.EFI`, with
/// GRUB's `boot.img` in the disk's first sector for a PC's BIOS, which
/// rgrub-setup(8) puts there on Dukovo. A protective MBR covers the
/// disk, as the UEFI specification asks, so the image boots from a USB
/// stick or a disk under either firmware.
fn make_stick(ctx: &Ctx, spec: &ImageSpec<'_>, grub: &Grub, ids: &Ids) -> Result<()> {
    let images = grub.disk_images(ctx, &grub_work(spec))?;
    let read = |path: &Path| std::fs::read(path).context(|| format!("reading {}", path.display()));
    let (boot, core) = (read(&images.boot)?, read(&images.core)?);

    // Room for what the staging tree holds, a little more, and a
    // filesystem of at least 64 MiB, which FAT32's clusters need. An
    // installed system's is the installer's 512 MiB, which Rescue is
    // written to as each update proves itself (ADR 0543).
    let content = tree_bytes(&spec.staging)?;
    let least =
        if matches!(spec.menu, Menu::Installed(_)) { INSTALLED_ESP_BYTES } else { 64 << 20 };
    let esp_bytes = (content + content / 8 + (16 << 20)).max(least).next_multiple_of(1 << 20);
    let esp_sectors = esp_bytes / SECTOR as u64;
    // The table and a MiB's gap before the partitions, and a MiB after
    // them, which the backup table is at the end of.
    let sectors = 2048 + BIOS_BOOT_SECTORS + esp_sectors + 2048;
    let shown = spec.output.display().to_string();
    let disk = new_disk(&spec.output, sectors)?;
    let table = stick_table(ids, sectors, esp_sectors)
        .map_err(|err| Error::new(format!("{shown}: {}", err.0)))?;
    let writes = disk::plan(&disk, &table).context(|| format!("partitioning {shown}"))?;
    disk::apply(&disk, &writes).context(|| format!("partitioning {shown}"))?;
    let part = table.get(2).expect("the EFI system partition was added");
    let esp = disk.part(part.first, part.sectors()).context(|| format!("opening {shown}"))?;
    make_esp(esp, part.first, &spec.staging, ids, &shown)?;
    disk::grub::setup_bios(&disk, &boot, &core)
        .map_err(|why| Error::new(format!("{shown}: putting GRUB on it for a BIOS: {why}")))?;
    Ok(())
}

/// Gives every file and folder under `dir`, and `dir`, that is dated after
/// `time` (seconds since 1970) that time, as `SOURCE_DATE_EPOCH` asks of
/// what a build writes: the files `ob` wrote a moment ago are dated as
/// those it copied, so the same build makes the same image whenever it
/// runs. Links keep their dates, which no tool of the images reads.
fn clamp_times(dir: &Path, time: u64) -> Result<()> {
    let limit = std::time::UNIX_EPOCH + std::time::Duration::from_secs(time);
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let mut paths = vec![dir.clone()];
        for entry in std::fs::read_dir(&dir).context(|| format!("reading {}", dir.display()))? {
            let entry = entry.context(|| format!("reading {}", dir.display()))?;
            let kind = entry.file_type().context(|| format!("reading {}", dir.display()))?;
            if kind.is_dir() {
                dirs.push(entry.path());
            } else if kind.is_file() {
                paths.push(entry.path());
            }
        }
        for path in paths {
            let file =
                std::fs::File::open(&path).context(|| format!("reading {}", path.display()))?;
            let modified = file.metadata().and_then(|meta| meta.modified());
            if modified.is_ok_and(|modified| modified > limit) {
                file.set_modified(limit).context(|| format!("dating {}", path.display()))?;
            }
        }
    }
    Ok(())
}

/// The partition table of a disk image of `sectors`: a BIOS boot
/// partition and an EFI system partition of `esp_sectors`, with the
/// disk's and the partitions' GUIDs made of `ids` and nothing random
/// (ADR 0535).
fn stick_table(
    ids: &Ids,
    sectors: u64,
    esp_sectors: u64,
) -> std::result::Result<disk::Table, disk::table::Error> {
    // The generator is there for the calls that take one, and is seeded
    // from the image too: each GUID is set below.
    let mut rng = ids.rng("gpt-unused");
    let mut table = disk::Table::new(disk::Scheme::Gpt, SECTOR as u32, sectors, &mut rng)?;
    table.disk_guid = ids.guid("gpt-disk");
    let kind = |name| disk::types::parse(name, disk::Scheme::Gpt).expect("a known type");
    for (number, (name, kind, end)) in [
        ("BIOS boot", kind("bios-boot"), disk::End::Sectors(BIOS_BOOT_SECTORS)),
        ("EFI system", kind("efi"), disk::End::Sectors(esp_sectors)),
    ]
    .into_iter()
    .enumerate()
    {
        let guid = Some(ids.guid(&format!("gpt-part-{}", number + 1)));
        let new = disk::New { name: name.into(), guid, ..disk::New::of(kind, end) };
        table.add(new, &mut rng)?;
    }
    Ok(table)
}

/// Formats `esp`, the EFI system partition of a disk image whose first
/// sector it starts at `hidden`, as FAT32, and writes the staging tree
/// into it, dated as the image is, with a volume serial number of `ids`.
fn make_esp(esp: disk::Device, hidden: u64, staging: &Path, ids: &Ids, shown: &str) -> Result<()> {
    let time = ids.epoch();
    let options = disk::fat::Options {
        bits: Some(32),
        label: Some(ESP_LABEL.into()),
        hidden: Some(hidden),
        now: Some(time),
        volume_id: Some(ids.serial("fat-serial:esp")),
        ..disk::fat::Options::default()
    };
    disk::fat::format(&esp, &options, &mut ids.rng("fat-unused"))
        .map_err(|why| Error::new(format!("{shown}: making its EFI system partition: {why}")))?;
    fill_fat(esp, staging, time, shown)
}

/// A new file of `sectors` at `path`, as a disk.
fn new_disk(path: &Path, sectors: u64) -> Result<disk::Device> {
    let _ = std::fs::remove_file(path);
    let bytes = sectors * SECTOR as u64;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|file| file.set_len(bytes).map(|()| file))
        .context(|| format!("making {}", path.display()))?;
    Ok(disk::Device::whole(file, bytes, SECTOR as u32))
}

/// Makes the file `path` a FAT32 disk of `kib` KiB labelled `label`,
/// with the tree `from` in it, dated `time` (seconds since 1970), as
/// Radix's FAT crate writes one: a disk of files a machine in QEMU reads
/// (`ob app`). The same files and time make the same disk.
pub fn make_fat_disk(path: &Path, kib: u64, label: &str, from: &Path, time: u64) -> Result<()> {
    let ids = Ids::new(VERSION, time, "fat-disk");
    let shown = path.display().to_string();
    let device = new_disk(path, kib * 1024 / SECTOR as u64)?;
    let options = disk::fat::Options {
        bits: Some(32),
        label: Some(label.into()),
        now: Some(time),
        volume_id: Some(ids.serial("fat-serial:disk")),
        ..disk::fat::Options::default()
    };
    disk::fat::format(&device, &options, &mut ids.rng("fat-unused"))
        .map_err(|why| Error::new(format!("{shown}: making its filesystem: {why}")))?;
    fill_fat(device, from, time, &shown)
}

/// Writes the tree `from` into the FAT on `device` with the kernel's FAT
/// crate, as Radix writes one.
fn fill_fat(device: disk::Device, from: &Path, time: u64, shown: &str) -> Result<()> {
    rootfs::host_clock(time);
    let fs = radix_fat::FatFs::mount(BlockFile::new(device, false).into_ref(), false)
        .map_err(|err| rootfs::failed(shown, err))?;
    let root = radix_vfs::FileSystem::root(&*fs);
    rootfs::copy(from, &root)?;
    radix_vfs::FileSystem::sync(&*fs).map_err(|err| rootfs::failed(shown, err))
}

/// The bytes the files under `dir` take, in 4 KiB blocks, and a block
/// for each directory.
fn tree_bytes(dir: &Path) -> Result<u64> {
    let mut total = 4096;
    for entry in std::fs::read_dir(dir).context(|| format!("reading {}", dir.display()))? {
        let entry = entry.context(|| format!("reading {}", dir.display()))?;
        let meta = entry.metadata().context(|| format!("reading {}", entry.path().display()))?;
        total += if meta.is_dir() {
            tree_bytes(&entry.path())?
        } else {
            meta.len().next_multiple_of(4096)
        };
    }
    Ok(total)
}

/// Makes the ISO `spec.output` of the staging directory with xorriso
/// (ADR 0306), for optical media, which El Torito boots: GRUB's
/// `cdboot.img` and a `core.img` for a CD under a PC's BIOS, and under
/// UEFI a FAT image holding the boot manager, the live system's startup
/// image, its kernel and archives, and `start.env`: firmware reads no
/// ISO 9660, so the files the boot manager starts are in the image too.
fn make_iso(
    ctx: &Ctx,
    spec: &ImageSpec<'_>,
    grub: &Grub,
    ids: &Ids,
    (boot, start): (&Boot, &uefi::StartFiles),
) -> Result<()> {
    let time = ids.epoch();
    let work = grub_work(spec);
    let (date, _) = iso_date(time);
    // grub-mkimage puts `cdboot.img` before `core.img` for a CD.
    let eltorito = spec.staging.join(ELTORITO);
    process::create_dir(eltorito.parent().expect("the El Torito image has a parent"))?;
    grub.mkimage(ctx, "i386-pc-eltorito", "/boot/grub", None, &eltorito)?;

    let tree = work.join("efi");
    uefi::write_start_files(boot, start, &tree)?;
    for name in uefi::ISO_BOOT_FILES {
        let from = spec.staging.join(name);
        if from.exists() {
            let to = tree.join(name);
            process::create_dir(to.parent().expect("a file of the image has a folder"))?;
            process::copy(&from, &to)?;
        }
    }
    let content = tree_bytes(&tree)?;
    let efi_img = spec.staging.join(EFI_IMAGE);
    let sectors = (content + content / 8 + (4 << 20)).next_multiple_of(1 << 20) / SECTOR as u64;
    let device = new_disk(&efi_img, sectors)?;
    let shown = efi_img.display().to_string();
    let options = disk::fat::Options {
        label: Some(ESP_LABEL.into()),
        now: Some(time),
        volume_id: Some(ids.serial("fat-serial:efi-img")),
        ..disk::fat::Options::default()
    };
    disk::fat::format(&device, &options, &mut ids.rng("fat-unused"))
        .map_err(|why| Error::new(format!("{shown}: {why}")))?;
    fill_fat(device, &tree, time, &shown)?;

    // xorriso keeps each file's own times, so no file is dated after the
    // image: the staging's files were written a moment ago.
    clamp_times(&spec.staging, time)?;
    if let Some(release) = spec.release {
        clamp_times(release, time)?;
    }
    // A disc that carries the release is the install DVD, which the live
    // system finds by its label (ADR 0433).
    let label = if spec.release.is_some() { LIVE_LABEL.to_string() } else { volume_id() };
    let mut cmd = Command::new("xorriso");
    cmd.args(["-as", "mkisofs", "-quiet", "-R", "-V", &label])
        .arg(format!("--modification-date={date}"))
        .args(["-b", ELTORITO, "-no-emul-boot", "-boot-load-size", "4", "-boot-info-table"])
        .args(["-eltorito-alt-boot", "-e", EFI_IMAGE, "-no-emul-boot"])
        .arg("-o")
        .arg(&spec.output);
    match spec.release {
        // The repository goes in as it is, without a copy: Rock Ridge
        // keeps its files' names and modes.
        Some(release) => {
            let mut graft = std::ffi::OsString::from(format!("/{}=", release::SUBVOLUME));
            graft.push(release);
            cmd.arg("-graft-points").arg(&spec.staging).arg(graft);
            // And what comes with it, which was staged beside it.
            let bundles = release.with_file_name(ON_MEDIUM);
            if bundles.is_dir() {
                let mut graft = std::ffi::OsString::from(format!("/{ON_MEDIUM}="));
                graft.push(bundles);
                cmd.arg(graft);
            }
            &mut cmd
        }
        None => cmd.arg(&spec.staging),
    }
    .env("SOURCE_DATE_EPOCH", time.to_string());
    let output = process::output(ctx, &mut cmd)?;
    if ctx.verbose {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    Ok(())
}

/// Where an ISO's El Torito image for a PC's BIOS is.
const ELTORITO: &str = "boot/grub/i386-pc/eltorito.img";

/// Where an ISO's El Torito image for UEFI is, a FAT holding GRUB.
const EFI_IMAGE: &str = "boot/grub/efi.img";

/// The ISO's time of making for xorriso's `--modification-date`
/// (`YYYYMMDDhhmmss00`), and the UUID GRUB reads from it
/// (`YYYY-MM-DD-hh-mm-ss-00`), for `time` seconds since 1970 (UTC).
fn iso_date(time: u64) -> (String, String) {
    let days = time / 86_400;
    let secs = time % 86_400;
    let (year, month, day) = civil(days);
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    (
        format!("{year:04}{month:02}{day:02}{h:02}{m:02}{s:02}00"),
        format!("{year:04}-{month:02}-{day:02}-{h:02}-{m:02}-{s:02}-00"),
    )
}

/// The year, month and day of `days` since 1970-01-01, by Howard
/// Hinnant's `civil_from_days`.
pub(crate) fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// The size of the Dukovo root partition of an image (ADR 0137).
pub const ROOT_BYTES: u64 = 512 << 20;

/// The Dukovo root partition's GPT type, 90C9A303-3954-4174-8F8B-EE75A92A9EB0
/// (minted by ADR 0137), in its mixed-endian byte order.
pub const ROOT_TYPE: [u8; 16] = [
    0x03, 0xa3, 0xc9, 0x90, 0x54, 0x39, 0x74, 0x41, 0x8f, 0x8b, 0xee, 0x75, 0xa9, 0x2a, 0x9e, 0xb0,
];

/// The Dukovo root partition's GPT name.
const ROOT_NAME: &str = "Dukovo root";

/// The install stick's DUKOVO_LIVE partition's GPT type, "Dukovo live",
/// 5894C662-AF90-4B47-BAAF-2E3396443B25 (minted by ADR 0308), in its
/// mixed-endian byte order. Spark mounts a partition of this type
/// read-only and never takes a root from it.
pub const LIVE_TYPE: [u8; 16] = [
    0x62, 0xc6, 0x94, 0x58, 0x90, 0xaf, 0x47, 0x4b, 0xba, 0xaf, 0x2e, 0x33, 0x96, 0x44, 0x3b, 0x25,
];

/// The DUKOVO_LIVE partition's GPT name.
const LIVE_NAME: &str = "Dukovo live";

/// The DUKOVO_LIVE partition's Btrfs label.
pub const LIVE_LABEL: &str = "DUKOVO_LIVE";

/// The Dukovo root's Btrfs label.
pub const ROOT_LABEL: &str = "dukovo-root";

/// The subvolumes of the Dukovo root, the first read-only: those Spark
/// mounts (spark(8)), and `@snapshots`.
const SUBVOLUMES: [&str; 7] =
    ["@system.a", "@settings", "@state", "@applications", "@users", "@shared", "@snapshots"];

/// The folder of the system, in its slot, that holds what GRUB starts an
/// installed system with: the kernel, [`SLOT_KERNEL`], and the startup
/// archive, [`SLOT_ARCHIVE`] (ADR 0307), and the memory test,
/// [`SLOT_MEMTEST`] (ADR 0488). It is not under `/system/boot`,
/// where the EFI system partition is mounted.
pub const SLOT_STARTUP: &str = "startup";

/// The kernel's name in [`SLOT_STARTUP`].
pub const SLOT_KERNEL: &str = "radix";

/// The startup archive's name in [`SLOT_STARTUP`].
pub const SLOT_ARCHIVE: &str = "archive";

/// The slot's boot menu's name in [`SLOT_STARTUP`], made from
/// [`MENU_CFG`]: the installed menu on the EFI system partition reads the
/// slot state and hands over to the default slot's (ADR 0451).
pub const SLOT_MENU: &str = "menu.cfg";

/// The memory test's name in [`SLOT_STARTUP`]: memtest86+, which the
/// start menu's Troubleshooting starts (ADR 0488).
pub const SLOT_MEMTEST: &str = "memtest";

/// Where the install stick and the ISO keep the memory test, beside the
/// live system's kernel.
const LIVE_MEMTEST: &str = "boot/memtest";

/// The name in [`SLOT_STARTUP`] of what the slot says of itself, its
/// version and the kernel flags it always starts with
/// ([`slots::about`]).
pub const SLOT_ABOUT: &str = "slot.env";

/// What [`make_root`] adds to an installed system's root beside its slot.
#[derive(Clone, Copy, Default)]
pub struct Extras<'a> {
    /// An account to make (`ob image --user`, ADR 0218).
    pub account: Option<&'a Account>,
    /// The lab's account, home and sshd, trusting this key and password
    /// (ADRs 0401 and 0408).
    pub lab: Option<&'a lab::Access>,
    /// cloud-setup(8) and sshd turned on, as a cloud image has them (ADR
    /// 0328).
    pub cloud: bool,
    /// The folder to write a cloud image's Secure Boot files in, from the
    /// system as it is staged ([`secure_boot_cloud`]); used with
    /// [`Extras::cloud`].
    pub secure_boot: Option<&'a Path>,
    /// What makes the system the SDK's test machine ([`machine::stage`],
    /// ADR 1243), on a disk of the size it needs.
    pub machine: bool,
    /// A folder to put Rescue of the slot's release in, as it goes on the
    /// EFI system partition (ADR 0460): the slot signed with this
    /// machine's release keys, its repository in `repo`, and Rescue in
    /// `esp/boot/rescue`, which [`ImageSpec::rescue`] then takes.
    pub rescue: Option<&'a Path>,
}

/// Makes the Dukovo root's Btrfs in the file `output`, of [`ROOT_BYTES`]
/// or the test machine's [`machine::ROOT_BYTES`], with the kernel's own
/// Btrfs crate ([`rootfs::make`], ADR 0304): `@system.a` holds the system's
/// slot as [`stage_system`] stages it in `staging` first; the other
/// [`SUBVOLUMES`] are empty but for what `extras` adds. Data is compressed
/// with zstd, and every file is root's but those in the homes of the lab's
/// account and the test machine's. Returns the Btrfs's UUID.
pub fn make_root(
    ctx: &Ctx,
    kernel: &Path,
    programs: &userspace::Programs,
    staging: &Path,
    output: &Path,
    extras: Extras<'_>,
) -> Result<[u8; 16]> {
    step(&format!("Making the Dukovo root's Btrfs {}", ctx.display(output)));
    fresh_dir(staging)?;
    for name in SUBVOLUMES {
        process::create_dir(&staging.join(name))?;
        set_mode(&staging.join(name), 0o755)?;
    }
    let system = staging.join(SUBVOLUMES[0]);
    stage_system(ctx, kernel, programs, Folder::configured(ctx)?.as_ref(), &system)?;
    if let Some(dir) = extras.rescue {
        step("Making Rescue of the slot's release, for the EFI system partition");
        fresh_dir(dir)?;
        let repo = dir.join("repo");
        release::make(ctx, &system, &repo)?;
        release::rescue(ctx, &repo, &dir.join("esp"))?;
        check_rescue_fits(&dir.join("esp"))?;
        std::fs::remove_dir_all(&repo).context(|| format!("removing {}", repo.display()))?;
    }
    let subvolume = |name: &str| staging.join(name);
    if let Some(account) = extras.account {
        account::add(&system, &subvolume(SUBVOLUMES[1]), &subvolume(SUBVOLUMES[2]), account)?;
    }
    // The lab's account comes after the one asked for, so that one keeps
    // the first user's number, as on a disk without the lab's.
    let mut owned = Vec::new();
    if let Some(access) = extras.lab {
        step("Adding the Dukovo Lab's account, key and sshd (a test image)");
        owned.push(lab::stage(staging, &system, access)?);
    }
    if extras.cloud {
        step("Turning on cloud-setup and sshd (a cloud image)");
        stage_cloud(&subvolume(SUBVOLUMES[1]))?;
        if let Some(folder) = extras.secure_boot {
            let written = secure_boot_cloud::write(&system, folder, &file_name(Kind::Cloud))?;
            secure_boot_cloud::report(&written, folder);
        }
    }
    if extras.machine {
        step("Adding what makes this the SDK's test machine");
        owned.push(machine::stage(ctx, staging, &system)?);
    }
    let kind = match (extras.lab, extras.cloud, extras.machine) {
        (Some(_), ..) => Kind::Lab,
        (None, true, _) => Kind::Cloud,
        (None, false, true) => Kind::Machine,
        (None, false, false) => Kind::Installed,
    };
    let bytes = if extras.machine { machine::ROOT_BYTES } else { ROOT_BYTES };
    let ids = Ids::new(VERSION, image_time(ctx), kind.name());
    let made = rootfs::make(staging, output, bytes, ROOT_LABEL, &SUBVOLUMES, &ids, &owned);
    let _ = std::fs::remove_dir_all(staging);
    made
}

/// The server preset's files, which the installer writes into a Server or
/// Cloud install too, from the same files (userspace/programs/installer/
/// preset/): a cloud image has the Cloud profile's settings without going
/// through the installer.
const PRESET_JOBS: &str = include_str!("../../../userspace/programs/installer/preset/jobs.toml");
const PRESET_TUNE: &str = include_str!("../../../userspace/programs/installer/preset/tune.toml");
const PRESET_UPDATES: &str =
    include_str!("../../../userspace/programs/installer/preset/updates.toml");
const PRESET_CHECK: &str =
    include_str!("../../../userspace/programs/installer/preset/dukovo-check.toml");

/// Turns cloud-setup(8) and sshd(8) on in `settings`, a root's
/// `@settings`, with override files, as `service NAME enable` does,
/// without changing the system's files (ADR 0328), and gives it the
/// server preset's settings (ADR 0317), with the performance profile of a
/// virtual machine: a cloud image runs in one.
fn stage_cloud(settings: &Path) -> Result<()> {
    let overrides = settings.join("spark/services/settings.d");
    process::create_dir(&overrides)?;
    for dir in ["spark", "spark/services", "spark/services/settings.d"] {
        set_mode(&settings.join(dir), 0o755)?;
    }
    for name in ["cloud-setup", "sshd"] {
        let path = overrides.join(format!("{name}.toml"));
        let text = "# A cloud image: cloud-setup sets the machine up, and its owner signs in
                    # over SSH with the keys the cloud gives (ADR 0328).
enabled = true
";
        std::fs::write(&path, text).context(|| format!("writing {}", path.display()))?;
        set_mode(&path, 0o644)?;
    }
    process::create_dir(&settings.join("sysupdate"))?;
    set_mode(&settings.join("sysupdate"), 0o755)?;
    let vm_guest = PRESET_TUNE.replace("@PROFILE@", "vm-guest");
    for (name, text) in [
        ("jobs.toml", PRESET_JOBS),
        ("tune.toml", vm_guest.as_str()),
        ("sysupdate/updates.toml", PRESET_UPDATES),
        ("spark/services/settings.d/dukovo-check.toml", PRESET_CHECK),
    ] {
        let path = settings.join(name);
        std::fs::write(&path, text).context(|| format!("writing {}", path.display()))?;
        set_mode(&path, 0o644)?;
    }
    Ok(())
}

/// Makes the install stick's DUKOVO_LIVE filesystem in the file `output`
/// (ADR 0308): a Btrfs labelled [`LIVE_LABEL`] whose read-only subvolume
/// [`release::SUBVOLUME`] holds the signed release of the system's slot,
/// or the repository `carried`, staged in `staging` first, as the update
/// server will serve it ([`stage_release`]). The installer installs from
/// it, after checking it against the root the live system trusts. The
/// bundles of `comes_with` are in a subvolume beside it (ADR 1407).
pub fn make_live(
    ctx: &Ctx,
    built: (&Path, &userspace::Programs),
    comes_with: Option<&Folder>,
    carried: Option<&Path>,
    staging: &Path,
    output: &Path,
) -> Result<()> {
    stage_release(ctx, built, comes_with, carried, staging)?;
    let filesystem = staging.join("filesystem");
    step(&format!("Making the DUKOVO_LIVE Btrfs {}", ctx.display(output)));
    // Room for the release a quarter over, before zstd shrinks it, and
    // what Btrfs keeps for itself.
    let bytes = (tree_bytes(&filesystem)? * 5 / 4 + (64 << 20)).next_multiple_of(1 << 20);
    let made = rootfs::make(
        &filesystem,
        output,
        bytes,
        LIVE_LABEL,
        if comes_with.is_some() { &[release::SUBVOLUME, ON_MEDIUM] } else { &[release::SUBVOLUME] },
        &Ids::new(VERSION, image_time(ctx), "live"),
        &[],
    );
    let _ = std::fs::remove_dir_all(staging);
    made.map(|_| ())
}

/// Stages the signed release of the system's slot of `kernel` and
/// `programs` in `staging`, made afresh, as the update server will serve
/// it: the slot in `staging/system`, and the release's repository, which
/// it returns, in `staging/filesystem/release`. The stick's DUKOVO_LIVE
/// is a Btrfs of `staging/filesystem` ([`make_live`]); an ISO carries
/// the repository in its `release` directory (ADR 0433). With
/// `carried`, a repository laid out already, the project's release as the
/// server serves it (ADR 0779), that is copied in, and nothing is signed.
/// The files of the bundles of `comes_with` go beside the repository, and
/// their list into the slot, which a carried release has already.
pub fn stage_release(
    ctx: &Ctx,
    (kernel, programs): (&Path, &userspace::Programs),
    comes_with: Option<&Folder>,
    carried: Option<&Path>,
    staging: &Path,
) -> Result<PathBuf> {
    fresh_dir(staging)?;
    let filesystem = staging.join("filesystem");
    let repository = filesystem.join(release::SUBVOLUME);
    if let Some(folder) = comes_with {
        step("Copying the bundles that come with the system onto the image");
        folder.put_files(&filesystem)?;
    }
    if let Some(carried) = carried {
        step(&format!("Copying the release in {} onto the image", ctx.display(carried)));
        copy_tree(carried, &repository)?;
        return Ok(repository);
    }
    let system = staging.join("system");
    stage_system(ctx, kernel, programs, comes_with, &system)?;
    release::make(ctx, &system, &repository)?;
    Ok(repository)
}

/// Stages the system's slot in `system`, a new directory: what the boot
/// archive of `programs` has in its `system` directory, with each file's
/// mode and time, and in [`SLOT_STARTUP`] the kernel at `kernel` and the
/// startup archive, which an installed system starts from (ADR 0307),
/// and the memory test (ADR 0488). The boot programs of
/// `system_release::secure_boot::SIGNED_BOOT_FILES` are signed with the
/// test key: the boot archive's boot manager and the memory test come
/// signed, and the startup images are signed as they are made
/// ([`crate::secure_boot`]). The same tree is a root's `@system.a` and the
/// stick's release. It lists the bundles of `comes_with` as those that come
/// with it.
pub fn stage_system(
    ctx: &Ctx,
    kernel: &Path,
    programs: &userspace::Programs,
    comes_with: Option<&Folder>,
    system: &Path,
) -> Result<()> {
    let bootfs = &programs.bootfs;
    let bytes = std::fs::read(bootfs).context(|| format!("reading {}", bootfs.display()))?;
    let archive = radix_bootfs::open(&bytes)
        .map_err(|err| Error::new(format!("reading {}: {err:?}", bootfs.display())))?;
    fresh_dir(system)?;
    set_mode(system, 0o755)?;
    for entry in archive.entries() {
        let mut names = entry.path().components();
        if names.next() != Some("system") {
            continue;
        }
        let path = names.fold(system.to_path_buf(), |path, name| path.join(name));
        if entry.kind == radix_bootfs::Kind::Directory {
            process::create_dir(&path)?;
            set_mode(&path, entry.mode)?;
            continue;
        }
        process::create_dir(path.parent().expect("an entry is inside the system"))?;
        if entry.kind == radix_bootfs::Kind::Symlink {
            let target = std::str::from_utf8(entry.data)
                .map_err(|_| Error::new(format!("the link {} is not UTF-8", path.display())))?;
            std::os::unix::fs::symlink(target, &path)
                .context(|| format!("linking {}", path.display()))?;
            continue;
        }
        // Only Rescue's archive has packed files, and no slot is made of it.
        if entry.kind != radix_bootfs::Kind::File {
            return Err(Error::new(format!("{} is packed in the boot archive", entry.path())));
        }
        let mut file =
            std::fs::File::create(&path).context(|| format!("writing {}", path.display()))?;
        file.write_all(entry.data)
            .and_then(|()| {
                use std::os::unix::fs::PermissionsExt as _;
                file.set_permissions(std::fs::Permissions::from_mode(entry.mode & 0o7777))
            })
            .and_then(|()| {
                file.set_modified(
                    std::time::UNIX_EPOCH + std::time::Duration::from_secs(entry.mtime),
                )
            })
            .context(|| format!("writing {}", path.display()))?;
    }
    if let Some(folder) = comes_with {
        folder.put_list(system, image_time(ctx))?;
    }
    add_startup(ctx, kernel, &programs.startup, &system.join(SLOT_STARTUP), image_time(ctx))?;
    // After the slot's other files: the images name the kernel and the
    // archive by hash, and Rescue's archive by the files of the whole tree.
    // They are signed as they are made.
    restage_startup(ctx, system, VERSION, "")
}

/// Writes `bytes` to `path`, a file of a slot's startup folder: mode 0644,
/// dated `time` (seconds since 1970) as the folder's other files are.
fn write_startup_file(path: &Path, bytes: &[u8], time: u64) -> Result<()> {
    write_dated(path, bytes, 0o644, time)
}

/// Writes `bytes` to `path` with the mode `mode`, dated `time` (seconds
/// since 1970).
pub(crate) fn write_dated(path: &Path, bytes: &[u8], mode: u32, time: u64) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(path, bytes).context(|| format!("writing {}", path.display()))?;
    std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| {
            file.set_permissions(std::fs::Permissions::from_mode(mode))?;
            file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(time))
        })
        .context(|| format!("dating {}", path.display()))
}

/// Removes `dir` if it is there, and makes it again, empty.
pub(crate) fn fresh_dir(dir: &Path) -> Result<()> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).context(|| format!("removing {}", dir.display()))?;
    }
    process::create_dir(dir)
}

/// Gives `path` the mode `mode`, whatever the umask ob runs with: a
/// user's is often 002.
pub(crate) fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o7777))
        .context(|| format!("setting the mode of {}", path.display()))
}

/// Puts the kernel at `kernel`, without its debug information, and the
/// startup archive at `archive` into the slot's folder `dir`, with the
/// slot's boot menu, [`SLOT_MENU`], and what the slot says of itself,
/// [`SLOT_ABOUT`]: this version, with no flags of its own. Each has mode
/// 0644 and is dated `time` (seconds since 1970), as the boot archive's
/// files are, so the same build makes the same slot.
fn add_startup(ctx: &Ctx, kernel: &Path, archive: &Path, dir: &Path, time: u64) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    process::create_dir(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755))
        .context(|| format!("setting the mode of {}", dir.display()))?;
    let (to_kernel, to_archive) = (dir.join(SLOT_KERNEL), dir.join(SLOT_ARCHIVE));
    kernel::copy_for_image(ctx, kernel, &to_kernel)?;
    process::copy(archive, &to_archive)?;
    let to_menu = dir.join(SLOT_MENU);
    process::copy(&ctx.root.join(MENU_CFG), &to_menu)?;
    let to_about = dir.join(SLOT_ABOUT);
    let about = slots::about::About { version: VERSION.into(), flags: String::new() };
    std::fs::write(&to_about, about.encode())
        .context(|| format!("writing {}", to_about.display()))?;
    let to_memtest = dir.join(SLOT_MEMTEST);
    process::copy(&crate::memtest::build(ctx)?.program, &to_memtest)?;
    let date = std::time::UNIX_EPOCH + std::time::Duration::from_secs(time);
    for path in [&to_kernel, &to_archive, &to_menu, &to_about, &to_memtest] {
        std::fs::File::options()
            .write(true)
            .open(path)
            .and_then(|file| {
                file.set_permissions(std::fs::Permissions::from_mode(0o644))?;
                file.set_modified(date)
            })
            .context(|| format!("dating {}", path.display()))?;
    }
    Ok(())
}

/// Puts the Dukovo root partition, holding the filesystem in the file
/// `root`, after the partitions of the GPT disk image at `image` (ADR
/// 0137), as [`append_partition`] does. Returns its first sector.
pub fn append_root(image: &Path, root: &Path) -> Result<u64> {
    append_partition(image, root, ROOT_TYPE, ROOT_NAME)
}

/// Puts the install stick's DUKOVO_LIVE partition, holding the filesystem
/// in the file `live`, after the partitions of the GPT disk image at
/// `image` (ADR 0308), as [`append_partition`] does. Returns its first
/// sector.
pub fn append_live(image: &Path, live: &Path) -> Result<u64> {
    append_partition(image, live, LIVE_TYPE, LIVE_NAME)
}

/// Puts a partition of the type `kind` named `name`, holding the
/// filesystem in the file `filesystem`, after the partitions of the GPT
/// disk image at `image`, from the next whole MiB, in the table's first
/// empty entry. The backup table moves to the new end, both headers are
/// written again, and the protective MBR covers the disk. The
/// filesystem's zeros are left as holes. Returns the partition's first
/// sector.
fn append_partition(image: &Path, filesystem: &Path, kind: [u8; 16], name: &str) -> Result<u64> {
    let failed = |what: &str| {
        let what = what.to_string();
        move |err: std::io::Error| Error::new(format!("{what} {}: {err}", image.display()))
    };
    let mut disk = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(image)
        .map_err(failed("opening"))?;
    let mut head = vec![0u8; 2 * SECTOR];
    disk.read_exact(&mut head).map_err(failed("reading"))?;
    let word = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().expect("4 bytes"));
    let long = |at: usize| u64::from_le_bytes(head[at..at + 8].try_into().expect("8 bytes"));
    if &head[SECTOR..SECTOR + 8] != b"EFI PART"
        || word(SECTOR + 12) != 92
        || word(SECTOR + 84) != 128
    {
        crate::bail!("{} has no GPT of 128-byte entries", image.display());
    }
    let (old_backup, entries_at) = (long(SECTOR + 32), long(SECTOR + 72));
    let count = word(SECTOR + 80) as usize;
    let entry_sectors = (count * 128).div_ceil(SECTOR) as u64;
    let mut entries = vec![0u8; entry_sectors as usize * SECTOR];
    disk.seek(SeekFrom::Start(entries_at * SECTOR as u64))
        .and_then(|_| disk.read_exact(&mut entries))
        .map_err(failed("reading the GPT entries of"))?;
    let entry = |i: usize| &entries[i * 128..(i + 1) * 128];
    let free = (0..count)
        .find(|&i| entry(i)[..16] == [0; 16])
        .ok_or_else(|| Error::new(format!("the GPT of {} has no empty entry", image.display())))?;
    let used = (0..count)
        .filter(|&i| entry(i)[..16] != [0; 16])
        .map(|i| u64::from_le_bytes(entry(i)[40..48].try_into().expect("8 bytes")))
        .max()
        .unwrap_or(0)
        .max(old_backup);
    let size = std::fs::metadata(filesystem).map_err(failed("reading the filesystem for"))?.len();
    let first = (used + 1).div_ceil(2048) * 2048;
    let last = first + size / SECTOR as u64 - 1;
    let (backup_entries, backup) = (last + 1, last + 1 + entry_sectors);

    // The partition's GUID is made of the disk's, its place and its name,
    // as every identifier of an image is made (ADR 0535): a random one
    // would make two builds of one image differ.
    let unique = Ids::of_disk(&head[SECTOR + 56..SECTOR + 72])
        .guid(&format!("gpt-part-{}:{name}", free + 1))
        .0;
    let new = &mut entries[free * 128..(free + 1) * 128];
    new.fill(0);
    new[..16].copy_from_slice(&kind);
    new[16..32].copy_from_slice(&unique);
    new[32..40].copy_from_slice(&first.to_le_bytes());
    new[40..48].copy_from_slice(&last.to_le_bytes());
    for (i, c) in name.encode_utf16().enumerate() {
        new[56 + 2 * i..58 + 2 * i].copy_from_slice(&c.to_le_bytes());
    }
    let table = crc32(&entries[..count * 128]);
    let header = |at: u64, alternate: u64, entries_at: u64| {
        let mut h = head[SECTOR..2 * SECTOR].to_vec();
        h[16..20].fill(0);
        h[24..32].copy_from_slice(&at.to_le_bytes());
        h[32..40].copy_from_slice(&alternate.to_le_bytes());
        h[48..56].copy_from_slice(&last.to_le_bytes());
        h[72..80].copy_from_slice(&entries_at.to_le_bytes());
        h[88..92].copy_from_slice(&table.to_le_bytes());
        let crc = crc32(&h[..92]);
        h[16..20].copy_from_slice(&crc.to_le_bytes());
        h
    };
    // The protective MBR's one partition, from sector 1 to the end, with
    // the CHS of an end past what CHS can say.
    let mut mbr = head[..SECTOR].to_vec();
    if mbr[446 + 4] != 0xee {
        crate::bail!("{} has no protective MBR", image.display());
    }
    mbr[446 + 5..446 + 8].fill(0xff);
    let sectors = u32::try_from(backup).unwrap_or(u32::MAX);
    mbr[446 + 12..446 + 16].copy_from_slice(&sectors.to_le_bytes());

    let mut from = std::fs::File::open(filesystem).map_err(failed("opening the filesystem for"))?;
    copy_sparse(&mut from, 0, &mut disk, first * SECTOR as u64, size)
        .map_err(failed("writing the filesystem to"))?;
    let at = |sector: u64| SeekFrom::Start(sector * SECTOR as u64);
    let zeros = vec![0u8; (entry_sectors as usize + 1) * SECTOR];
    (|| {
        // The old backup table, in the gap before the partition.
        disk.seek(at(old_backup - entry_sectors))?;
        disk.write_all(&zeros)?;
        disk.seek(at(backup_entries))?;
        disk.write_all(&entries)?;
        disk.write_all(&header(backup, 1, backup_entries))?;
        disk.seek(at(0))?;
        disk.write_all(&mbr)?;
        disk.write_all(&header(1, backup, entries_at))?;
        disk.seek(at(entries_at))?;
        disk.write_all(&entries)?;
        disk.set_len((backup + 1) * SECTOR as u64)?;
        disk.sync_all()
    })()
    .map_err(failed("writing the partition table of"))?;
    Ok(first)
}

/// Copies `len` bytes from `from` at `from_at` to `to` at `to_at`,
/// skipping the pieces that are all zeros, which a file just made or
/// extended reads as anyway.
pub fn copy_sparse(
    from: &mut std::fs::File,
    from_at: u64,
    to: &mut std::fs::File,
    to_at: u64,
    len: u64,
) -> std::io::Result<()> {
    let mut piece = vec![0u8; 1 << 20];
    let mut done = 0;
    while done < len {
        let n = piece.len().min(usize::try_from(len - done).unwrap_or(usize::MAX));
        from.seek(SeekFrom::Start(from_at + done))?;
        from.read_exact(&mut piece[..n])?;
        if piece[..n].iter().any(|&b| b != 0) {
            to.seek(SeekFrom::Start(to_at + done))?;
            to.write_all(&piece[..n])?;
        }
        done += n as u64;
    }
    Ok(())
}

/// The CRC-32 of `bytes` that GPT uses (IEEE 802.3, reflected).
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// The size of a sector, which an image's GPT counts in.
const SECTOR: usize = 512;

/// ISO 9660 volume label, such as `DUKOVO_0_0_1`.
pub fn volume_id() -> String {
    format!("DUKOVO_{}", VERSION.replace(['.', '-'], "_")).to_ascii_uppercase()
}

/// Commit time of HEAD, which an image's files and filesystems have
/// instead of the clock. An existing `SOURCE_DATE_EPOCH` wins. It is also
/// one of the inputs the image's identifiers are made of ([`Ids`], ADR
/// 0535), so that it is the only thing besides the commit that a build's
/// bytes depend on.
pub fn source_date_epoch(ctx: &Ctx) -> Option<String> {
    if let Ok(epoch) = std::env::var("SOURCE_DATE_EPOCH") {
        return Some(epoch);
    }
    let output = Command::new("git")
        .args(["log", "-1", "--format=%ct"])
        .current_dir(&ctx.root)
        .output()
        .ok()?;
    let epoch = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (output.status.success() && !epoch.is_empty()).then_some(epoch)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPLATE: &str = include_str!("../../../image/grub/grub.cfg.in");

    #[test]
    fn the_signed_list_names_each_boot_program_where_the_slot_has_it() {
        // The release list names files from the slot's top, and the slot
        // holds what the boot archive has under `system/` without it.
        let manager = userspace::BOOT_MANAGER_PATH.strip_prefix("system/").unwrap();
        let mut staged = [
            manager.to_string(),
            format!("{SLOT_STARTUP}/{}", uefi::SLOT_IMAGE),
            format!("{SLOT_STARTUP}/{}", uefi::LIVE_IMAGE),
            format!("{SLOT_STARTUP}/{SLOT_MEMTEST}"),
        ];
        let mut listed = system_release::secure_boot::SIGNED_BOOT_FILES.map(String::from);
        staged.sort();
        listed.sort();
        assert_eq!(staged, listed);
    }

    /// Whether a line of `cfg` appends GRUB's plain `serial` terminal,
    /// which follows the last port configured, so that a port with a
    /// terminal of its own prints everything twice (ADR 0481).
    fn appends_the_plain_serial_terminal(cfg: &str) -> bool {
        cfg.lines().any(|line| {
            matches!(
                line.trim(),
                "terminal_input --append serial" | "terminal_output --append serial"
            )
        })
    }

    #[test]
    fn renders_the_repository_template() {
        let cfg = render_grub_cfg(TEMPLATE, 0, "qemu-exit", &[], "").unwrap();
        assert!(cfg.contains("set timeout=0"));
        assert!(cfg.contains("multiboot2 /boot/radix qemu-exit\n    boot\n"));
        assert!(cfg.contains(&format!("Dukovo Server {VERSION}: startup trouble")));
        assert!(cfg.contains("multiboot2 /boot/radix startup-trouble qemu-exit\n    boot\n"));
        assert!(cfg.contains(&format!("Dukovo Server {VERSION} (Radix)")));
        assert!(cfg.contains("set gfxpayload=keep"));
        assert!(!cfg.contains("@VERSION@"));
        assert!(!cfg.contains("module2"));
    }

    #[test]
    fn an_image_of_4_gib_is_over_the_budget() {
        // Sparse files, so that the test writes nothing.
        let path = std::env::temp_dir().join(format!("ob-image-size-{}", std::process::id()));
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(IMAGE_BUDGET - 1).unwrap();
        assert!(check_size(&path).is_ok());
        file.set_len(IMAGE_BUDGET).unwrap();
        let err = check_size(&path).unwrap_err().to_string();
        assert!(err.contains("4096 MiB, not under the 4096 MiB"), "{err}");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_cloud_image_has_the_server_preset_for_a_virtual_machine() {
        let settings = std::env::temp_dir().join(format!("ob-cloud-preset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&settings);
        std::fs::create_dir_all(&settings).unwrap();
        stage_cloud(&settings).unwrap();
        let read = |name: &str| -> toml::Table {
            toml::from_str(&std::fs::read_to_string(settings.join(name)).unwrap()).unwrap()
        };
        assert_eq!(read("jobs.toml")["keep_running"].as_bool(), Some(true));
        assert_eq!(read("tune.toml")["profile"].as_str(), Some("vm-guest"));
        let updates = read("sysupdate/updates.toml");
        assert_eq!(updates["unattended"].as_bool(), Some(true));
        assert_eq!(updates["restart"].as_str(), Some("03:30"));
        let check = read("spark/services/settings.d/dukovo-check.toml");
        assert_eq!(check["enabled"].as_bool(), Some(true));
        // The overrides it already made are still there.
        for name in ["cloud-setup", "sshd"] {
            let file = format!("spark/services/settings.d/{name}.toml");
            assert_eq!(read(&file)["enabled"].as_bool(), Some(true));
        }
        std::fs::remove_dir_all(&settings).unwrap();
    }

    #[test]
    fn renders_modules() {
        let cfg = render_grub_cfg(TEMPLATE, 0, "", &[(MICROCODE_PATH, "microcode")], "").unwrap();
        assert!(cfg.contains(&format!("    module2 {MICROCODE_PATH} microcode\n    boot\n")));
    }

    #[test]
    fn rejects_unknown_placeholders_and_bad_cmdlines() {
        assert!(render_grub_cfg("set x=@NOPE@", 0, "", &[], "").is_err());
        assert!(render_grub_cfg(TEMPLATE, 0, "a; reboot", &[], "").is_err());
    }

    #[test]
    fn writes_uuids_as_grub_and_the_command_line_do() {
        let uuid = [
            0x90, 0xc9, 0xa3, 0x03, 0x39, 0x54, 0x41, 0x74, 0x8f, 0x8b, 0xee, 0x75, 0xa9, 0x2a,
            0x9e, 0xb0,
        ];
        assert_eq!(uuid_text(uuid), "90c9a303-3954-4174-8f8b-ee75a92a9eb0");
    }

    #[test]
    fn the_installed_menu_finds_the_root_and_hands_over_to_its_slot() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../", "image/grub/installed.cfg.in");
        let template = std::fs::read_to_string(path).unwrap();
        let uuid = "90c9a303-3954-4174-8f8b-ee75a92a9eb0";
        let filled = template.replace("@ROOT_UUID@", uuid).replace(CONSOLE, "");
        let modules = [(MICROCODE_PATH, "microcode")];
        let cfg = render_grub_cfg(&filled, 0, "lockdep", &modules, "").unwrap();
        // The root, the console and the machine's flags, once each, for
        // the slot's menu to start the kernel with.
        assert!(cfg.contains(&format!(
            "search --no-floppy --fs-uuid --set=system {uuid}\nset dukovo_root={uuid}\n\
             set dukovo_console=\"\"\nset dukovo_cmdline=\"lockdep\"\n"
        )));
        assert_eq!(cfg.matches("lockdep").count(), 1, "{cfg}");
        assert!(cfg.contains(&format!(
            "function dukovo_modules {{\n    set dukovo_modules=done\n    module2 \
             {MICROCODE_PATH} microcode\n}}\n"
        )));
        // The menu hidden for a second, or none with a zero timeout as
        // here, and shown when Shift is held (ADR 0426).
        let hidden = cfg.find("set timeout_style=hidden\nset timeout=1\n").unwrap();
        let none = cfg.find("if [ 0 -eq 0 ]; then\n    set timeout=0\nfi\n").unwrap();
        let shift = cfg
            .find("if keystatus --shift; then\n    set timeout_style=menu\n    set timeout=0\n")
            .unwrap();
        assert!(hidden < none && none < shift, "{cfg}");
        // Both copies of the slot state, by the names and variables the
        // system writes them with (ADR 0452), the first read first.
        let variables = slots::state::VARIABLES.join(" ");
        assert!(cfg.contains(&format!("load_env --file \"$1\" {variables}; then\n")), "{cfg}");
        let mut read = Vec::new();
        for copy in slots::state::COPIES {
            let name = copy.strip_prefix("boot/grub/").expect("a copy is beside grub.cfg");
            read.push(cfg.find(&format!("slot_read \"${{prefix}}/{name}\"\n")).unwrap());
        }
        assert!(read[0] < read[1]);
        // The check as the slots crate writes it.
        let check = "\"${slot_gen}:${slot_default}:${slot_previous}:${slot_try}:${slot_tries}:${slot_boot}\"";
        assert!(cfg.contains(&format!("if [ \"${{slot_check}}\" = {check} ]; then")));
        // The menu writes while either copy is whole; with neither, it
        // offers both slots.
        let both = cfg
            .find("if [ \"${first_ok}\" = 1 -o \"${second_ok}\" = 1 ]; then\n    set slot_ok=1\n")
            .unwrap();
        // Then the default slot's menu, or the other's, as the default.
        let default = cfg
            .find(&format!(
                "    source \"($system)/@system.${{slot_default}}/{SLOT_STARTUP}/{SLOT_MENU}\"\n"
            ))
            .unwrap();
        let other = cfg
            .find(&format!(
                "elif [ -f \"($system)/@system.${{slot_other}}/{SLOT_STARTUP}/{SLOT_MENU}\" ]; \
                 then\n    set slot_default=\"${{slot_other}}\"\n"
            ))
            .unwrap();
        assert!(shift < read[0] && read[1] < both && both < default && default < other, "{cfg}");
        // The partition's own entries last, the firmware's settings at the
        // end.
        assert!(cfg.find("source \"${prefix}/rescue.cfg\"").unwrap() > other);
        let firmware = cfg.find("fwsetup\n        }\n    fi\nfi\n").unwrap();
        // The theme of the slot whose menu is read (ADR 0505), from where
        // the slot keeps it, loaded after every entry is made, and only
        // when the menu can show, with the serial port's menu kept.
        assert_eq!(format!("system/{SLOT_THEME}"), format!("{}/theme", crate::grub::SYSTEM_DIR));
        let theme = format!(
            "    set dukovo_theme=\"($system)/@system.${{slot_default}}/{SLOT_THEME}\"\n\
             \x20   source \"($system)/@system.${{slot_default}}/{SLOT_STARTUP}/{SLOT_MENU}\"\n"
        );
        assert_eq!(cfg.matches(&theme).count(), 2, "{cfg}");
        let shows =
            cfg.find("if [ \"${timeout}\" != 0 -o \"${timeout_style}\" = menu ]; then\n").unwrap();
        assert!(firmware < shows, "{cfg}");
        let loads = &cfg[shows..];
        assert!(loads.contains("    if loadfont \"${dukovo_theme}/spleen-24.pf2\"; then\n"));
        // The serial terminals are appended again after gfxterm replaced
        // the outputs, as the words of the list (ADR 0481).
        assert!(loads.contains(
            "            if [ -n \"${dukovo_serial}\" ]; then\n                terminal_output \
             --append ${dukovo_serial}\n            fi\n            \
             set theme=\"${dukovo_theme}/theme.txt\"\n"
        ));
        assert_eq!(cfg.matches("terminal_output --append ${dukovo_serial}").count(), 1);
        // The serial console's settings, read from the file beside the menu
        // with the variables the slots crate writes, after the flags they
        // replace and before the slot state is read; a system without the
        // file shows the menu on COM1 and then on Intel AMT's
        // Serial-over-LAN port, each at 115200 baud (ADR 0371).
        let variables = slots::serial::VARIABLES.join(" ");
        let file = slots::serial::PATH.replace("boot/grub/", "");
        let load = format!(
            "if [ -f \"${{prefix}}/{file}\" ]; then\n    load_env --file \"${{prefix}}/{file}\" \
             {variables}\n"
        );
        let loaded = cfg.find(&load).expect(&cfg);
        let console =
            cfg.find("set dukovo_console=\"\"\nset dukovo_cmdline=\"lockdep\"\n").unwrap();
        assert!(shift < console && console < loaded && loaded < read[0], "{cfg}");
        for slot in 0..slots::serial::MENU_PORTS {
            let menu =
                format!("    serial_menu \"${{serial_{slot}}}\" \"${{serial_{slot}_speed}}\"\n");
            assert_eq!(cfg.matches(&menu).count(), 1, "{cfg}");
        }
        let fallback =
            "else\n    serial_menu com0 115200\n    serial_menu pci,00:16.3 115200\nfi\n";
        assert!(cfg.find(fallback).is_some_and(|at| loaded < at), "{cfg}");
        // The function's definition, the four slots and the fallback's two
        // ports.
        assert_eq!(cfg.matches("serial_menu ").count(), 1 + 4 + 2, "{cfg}");
        assert_eq!(cfg.matches("terminal_output --append \"serial_$1\"").count(), 1);
        assert!(!appends_the_plain_serial_terminal(&cfg), "{cfg}");
        assert!(cfg.contains("    set gfxpayload=keep\n    set gfxmode=auto\n"), "{cfg}");
    }

    #[test]
    fn the_slot_menu_starts_the_slot_the_state_names() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../", "image/grub/menu.cfg");
        let menu = std::fs::read_to_string(path).unwrap();
        // The kernel and the startup archive from the slot, which Spark
        // mounts by its `slot=`; quiet, with the slot's own flags before
        // the machine's (ADR 0426). The console's flag is a word of its
        // own: GRUB drops the space its value starts with, and `$3` joined
        // to it started the kernel with `quietconsole=ttyS0`. A try of
        // changes bisect gives all of the options after the menu's own
        // words (ADR 0475).
        let kernel = format!(
            "    if [ \"$5\" = given ]; then\n        multiboot2 \
             ($system)/@system.$1/{SLOT_STARTUP}/{SLOT_KERNEL} $2 root=UUID=${{dukovo_root}} \
             slot=$1 panic=10 $3\n    else\n        multiboot2 \
             ($system)/@system.$1/{SLOT_STARTUP}/{SLOT_KERNEL} $2 root=UUID=${{dukovo_root}} \
             slot=$1 panic=10 $3 ${{dukovo_console}} ${{slot_flags}} ${{dukovo_cmdline}}\n    fi\n"
        );
        let archive = format!(
            "    module2 ($system)/@system.$1/{SLOT_STARTUP}/{SLOT_ARCHIVE} {}\n",
            userspace::BOOTFS_WORD
        );
        // The microcode of the firmware set the slot names, from the
        // root's store, or else the partition's modules (ADR 0468).
        let firmware = slots::firmware::PATH;
        let store = slots::firmware::STORE;
        // A fourth argument names another slot whose set to load, as the
        // Troubleshooting menu's previous firmware does (ADR 0501).
        let modules = format!(
            "    unset firmware_microcode\n    set firmware_slot=\"$1\"\n    if [ -n \"$4\" ]; \
             then\n        set firmware_slot=\"$4\"\n    fi\n    if [ -f \
             \"($system)/@system.${{firmware_slot}}/{firmware}\" ]; then\n        load_env --file \
             \"($system)/@system.${{firmware_slot}}/{firmware}\" firmware_microcode\n    fi\n    \
             if [ -n \"${{firmware_microcode}}\" ]; then\n        module2 \
             ($system)/{store}/files/${{firmware_microcode}} microcode\n    else\n        \
             dukovo_modules\n    fi\n    boot\n"
        );
        assert!(menu.contains(&format!("{kernel}{archive}{modules}")));
        assert!(slots::firmware::VARIABLES.contains(&"firmware_microcode"));
        assert!(slots::firmware::VARIABLES.contains(&"firmware_set"));
        // What each slot says of itself, where the build puts it.
        assert_eq!(slots::about::PATH, format!("{SLOT_STARTUP}/{SLOT_ABOUT}"));
        let about = slots::about::VARIABLES.join(" ");
        let path = slots::about::PATH;
        assert!(
            menu.contains(&format!("load_env --file \"($system)/@system.$1/{path}\" {about}\n"))
        );
        // Every write is of every variable, with the check, over the
        // older copy alone (SlotState.tla); a try that cannot be counted
        // is not started.
        let variables = slots::state::VARIABLES.join(" ");
        assert_eq!(menu.matches(&format!(" {variables}")).count(), 1, "{menu}");
        assert!(menu.contains(&format!("save_env --file \"${{slot_older}}\" {variables}")));
        assert!(menu.contains(
            "    if [ \"${slot_written}\" != 1 ]; then\n        set slot_start=\"${slot_default}\"\n"
        ));
        let check = "\"${slot_gen}:${slot_default}:${slot_previous}:${slot_try}:${slot_tries}:${slot_boot}\"";
        assert!(menu.contains(&format!("set slot_check={check}\n")));
        // The Dukovo entry counts the try and starts quietly, told of a
        // fallback as Spark reads one; the others start without a try.
        let dukovo = menu.find("menuentry \"${slot_title}\" --id dukovo {").unwrap();
        assert!(menu[dukovo..].contains(
            "    slot_started\n    dukovo_start \"${slot_start}\" \"${slot_fallback}\" quiet\n"
        ));
        assert!(menu.contains("set slot_fallback=\"fallback=${slot_try}\"\n"));
        // A try of changes bisect (ADR 0475), where no update is being
        // tried: read whole by its check, taken before it starts and read
        // back taken, then started as a start chosen by hand, with its
        // number first and its options in place of the slot's own.
        assert_eq!(slots::trial::PATH, "boot/grub/trial");
        let trial = slots::trial::VARIABLES.join(" ");
        assert!(menu.contains(&format!("load_env --file \"${{prefix}}/trial\" {trial}; then\n")));
        assert!(
            menu.contains(
                "\"${trial_check}\" = \"${trial_number}:${trial_slot}:${trial_options}\""
            )
        );
        assert_eq!(slots::trial::VARIABLES[4], "trial_taken");
        assert_eq!(menu.matches("save_env --file \"${prefix}/trial\"").count(), 1);
        assert!(menu.contains("save_env --file \"${prefix}/trial\" trial_taken; then\n"));
        assert!(
            menu.contains(
                "if [ \"${slot_ok}\" = 1 -a -z \"${slot_try}\" ]; then\n    trial_read\n"
            )
        );
        assert!(menu[dukovo..].contains(
            "    if [ \"${trial_pending}\" = 1 ]; then\n        trial_take\n    fi\n    if [ \
             \"${trial_took}\" = 1 ]; then\n        slot_chose \"${trial_slot}\"\n        \
             dukovo_start \"${trial_slot}\" \"trial=${trial_number}\" \"${trial_options}\" \"\" \
             given\n    fi\n    slot_started\n"
        ));
        // The two entries above, the five of Troubleshooting (ADRs 0501
        // and 0891), each chosen once, and a try.
        assert_eq!(menu.matches("        slot_chose ").count(), 8);
        let troubleshooting = "submenu \"Troubleshooting\" --id troubleshooting {";
        let troubleshooting = menu.find(troubleshooting).unwrap();
        // The start without the desktop is the default slot's, with its
        // flag first, as desktop(1) reads it.
        assert!(menu[troubleshooting..].contains(
            "    menuentry \"Start without the desktop (text consoles only)\" --id no-desktop \
             {\n        slot_chose \"${slot_default}\"\n        dukovo_start \"${slot_default}\" \
             no-desktop quiet\n    }\n"
        ));
        // Windows after the Dukovo entries, remembered as Dukovo is (ADR
        // 0314), and startup trouble last, with its flag first and the
        // kernel's log.
        let windows = menu.find("menuentry \"Windows Boot Manager\" --id windows {").unwrap();
        assert!(dukovo < windows);
        assert!(menu.contains("chainloader ($windows)/EFI/Microsoft/Boot/bootmgfw.efi"));
        assert_eq!(menu.matches("save_env saved_entry").count(), 2);
        let trouble = menu.find("startup trouble\" --id startup-trouble {").unwrap();
        assert!(windows < trouble);
        assert!(
            menu[trouble..].contains("dukovo_start \"${slot_default}\" startup-trouble \"\"\n")
        );
    }

    #[test]
    fn the_installers_menu_leaves_the_root_to_the_installer() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../", "image/grub/installed.cfg.in");
        let template = std::fs::read_to_string(path).unwrap();
        let menu = installer_menu_text(&template, 5, "lockdep").unwrap();
        assert!(
            menu.contains(
                "search --no-floppy --fs-uuid --set=system @ROOT_UUID@\nset dukovo_root=@ROOT_UUID@\n"
            ),
            "{menu}"
        );
        // The serial console's flag, once, for every entry (ADR 0318).
        assert!(
            menu.contains("set dukovo_console=\"@CONSOLE@\"\nset dukovo_cmdline=\"lockdep\"\n")
        );
        assert_eq!(menu.matches(CONSOLE).count(), 1);
        assert!(!menu.contains("@VERSION@") && !menu.contains("@CMDLINE@"));
        assert!(!menu.contains('\u{1}'));
    }

    #[test]
    fn an_installed_disk_starts_with_both_copies_of_slot_a() {
        let dir = std::env::temp_dir().join(format!("ob-slot-state-{}", std::process::id()));
        write_slot_state(&dir).unwrap();
        for name in slots::state::COPIES {
            let block = std::fs::read(dir.join(name)).unwrap();
            assert_eq!(slots::State::decode(&block), Some(slots::State::installed()));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_live_menu_starts_the_live_system_or_the_first_disk() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../", "image/grub/live.cfg.in");
        let template = std::fs::read_to_string(path).unwrap();
        let modules = [("/boot/bootfs", userspace::BOOTFS_WORD)];
        let live = live_template(&template);
        let cfg = render_grub_cfg(&live, 5, "quiet", &modules, "").unwrap();
        // A release starts Try unless another entry is chosen (ADR 1063).
        assert!(cfg.contains("set default=try\n"), "{cfg}");
        // Each edition has its entry, Desktop's first (ADR 1063).
        assert!(
            cfg.contains(&format!(
                "menuentry \"Install Dukovo Desktop {VERSION}\" --id install {{"
            ))
        );
        assert!(cfg.contains(&format!(
            "menuentry \"Install Dukovo Server {VERSION}\" --id install-server {{"
        )));
        for edition in ["desktop", "server"] {
            let install = format!(
                "    multiboot2 /boot/radix live install edition={edition} console-sign-in=off quiet\n    module2 /boot/bootfs {}\n    boot\n",
                userspace::BOOTFS_WORD
            );
            assert!(cfg.contains(&install), "{cfg}");
        }
        // The installer on the first serial port instead, its flags first
        // too (ADR 0318).
        assert!(cfg.contains(&format!(
            "menuentry \"Install Dukovo {VERSION} (serial console)\" --id install-serial {{"
        )));
        let serial = format!(
            "    multiboot2 /boot/radix live install serial-console=any console-sign-in=off quiet\n    module2 /boot/bootfs {}\n    boot\n",
            userspace::BOOTFS_WORD
        );
        assert!(cfg.contains(&serial), "{cfg}");
        // The installer with the screen reader, on the key S, after a tune
        // the menu plays first (ADR 0324).
        assert!(cfg.contains(&format!(
            "menuentry \"Install Dukovo {VERSION} with speech\" --id install-speech --hotkey=s {{"
        )));
        let speech = format!(
            "    multiboot2 /boot/radix live install speech console-sign-in=off quiet\n    module2 /boot/bootfs {}\n    boot\n",
            userspace::BOOTFS_WORD
        );
        assert!(cfg.contains(&speech), "{cfg}");
        let tune = cfg.find("\nplay 480 ").expect("the tune");
        assert!(tune < cfg.find("menuentry ").unwrap());
        assert!(crate::grub::MODULES.contains(&"play"));
        assert!(
            cfg.contains(&format!("Try Dukovo {VERSION} (live console)\" --id try {{")),
            "{cfg}"
        );
        // Spark's flag comes first, so that a --cmdline of the user's
        // cannot push it past a `--`.
        let entry = format!(
            "    multiboot2 /boot/radix live console-sign-in=off quiet\n    module2 /boot/bootfs {}\n    boot\n",
            userspace::BOOTFS_WORD
        );
        assert!(cfg.contains(&entry), "{cfg}");
        // Boot from first disk works under both firmwares, and is where
        // the boot tests that start it from the stick look for it.
        let entries: Vec<&str> =
            cfg.lines().filter(|line| line.starts_with("menuentry ")).collect();
        assert!(
            entries[crate::test::FIRST_DISK_ENTRY]
                .contains("\"Boot from first disk\" --id first-disk"),
            "{cfg}"
        );
        // Repair startup (ADR 0503), on the hotkey R.
        assert!(cfg.contains("--id repair-startup --hotkey=r {"), "{cfg}");
        // The partition is the root first, as the chainloader tells the
        // loader it starts it was loaded from the root.
        assert!(cfg.contains(
            "set root=\"${part}\"\n                    chainloader /EFI/BOOT/BOOTX64.EFI"
        ));
        assert!(
            cfg.contains("! -f \"${part}/boot/radix\""),
            "the stick's own EFI system partition is passed over"
        );
        assert!(cfg.contains("drivemap -s (hd0) (hd1)"));
        assert!(cfg.contains("chainloader +1"));
        // The modules those need are built into GRUB.
        assert!(crate::grub::MODULES.contains(&"chain"));
        assert!(crate::grub::PC_MODULES.contains(&"drivemap"));
        // The screen's menu is themed, from where the image writes the
        // theme; the serial port's is not.
        let theme = format!(
            "set theme=${{prefix}}/{}/theme.txt",
            THEME_DIR.trim_start_matches("boot/grub/")
        );
        assert!(cfg.contains(&theme), "{cfg}");
        assert!(cfg.contains("loadfont ${prefix}/theme/spleen-24.pf2"), "{cfg}");
        assert!(crate::grub::MODULES.contains(&"gfxmenu") && crate::grub::MODULES.contains(&"png"));
        let gfxterm = cfg.find("terminal_output gfxterm").unwrap();
        assert!(gfxterm < cfg.find("terminal_output --append \"serial_$1\"").unwrap());
        // The serial ports the stick's menu shows on (ADR 0481): COM1 to
        // COM4 and Intel AMT's Serial-over-LAN port at 115200 baud, then
        // the firmware's console port at the firmware's speed, whose
        // terminal is among them, and no line for the plain `serial`
        // terminal, which would send everything twice.
        let ports = ["com0", "com1", "com2", "com3", "pci,00:16.3"];
        let mut at = gfxterm;
        for port in ports {
            let line = format!("serial_menu {port} 115200\n");
            assert_eq!(cfg.matches(&line).count(), 1, "{cfg}");
            let found = cfg.find(&line).unwrap();
            assert!(found > at, "{cfg}");
            at = found;
        }
        let auto =
            cfg.find("if serial auto; then\n    set dukovo_serial_auto=1\nfi\n").expect(&cfg);
        assert!(at < auto, "{cfg}");
        // The function's definition and the five ports.
        assert_eq!(cfg.matches("serial_menu ").count(), 1 + 5, "{cfg}");
        assert!(!appends_the_plain_serial_terminal(&cfg), "{cfg}");
        // The boot tests' live image tries the system instead.
        let tests = live_template(&template);
        let cfg = render_grub_cfg(&tests, 0, "quiet", &modules, "").unwrap();
        assert!(cfg.contains("set default=try\n"), "{cfg}");
    }

    #[test]
    fn names_follow_the_version() {
        assert_eq!(file_name(Kind::Stick), format!("dukovo-{VERSION}-x86_64.img"));
        assert_eq!(file_name(Kind::Iso), format!("dukovo-{VERSION}-x86_64.iso"));
        assert_eq!(file_name(Kind::Installed), format!("dukovo-{VERSION}-x86_64-installed.img"));
        assert_eq!(file_name(Kind::Lab), format!("dukovo-{VERSION}-x86_64-lab.img"));
        let label = volume_id();
        assert!(label.len() <= 32);
        assert!(label.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'));
    }

    /// A staging tree whose files are dated `seconds` and which has a
    /// subfolder.
    fn staging(dir: &Path, seconds: u64) {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir.join("boot/grub")).unwrap();
        for (name, text) in [("boot/radix", "kernel\n"), ("boot/grub/grub.cfg", "menu\n")] {
            let path = dir.join(name);
            std::fs::write(&path, text.repeat(3000)).unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds))
                .unwrap();
        }
    }

    /// A disk image of a stick's table and EFI system partition, made as
    /// [`make_stick`] makes them but for GRUB's files, which come from a
    /// build of GRUB.
    fn small_stick(dir: &Path, name: &str, ids: &Ids) -> Vec<u8> {
        let path = dir.join(name);
        let esp_sectors = (64 << 20) / SECTOR as u64;
        let sectors = 2048 + BIOS_BOOT_SECTORS + esp_sectors + 2048;
        let disk = new_disk(&path, sectors).unwrap();
        let table = stick_table(ids, sectors, esp_sectors).unwrap();
        let writes = disk::plan(&disk, &table).unwrap();
        disk::apply(&disk, &writes).unwrap();
        let part = table.get(2).unwrap();
        let esp = disk.part(part.first, part.sectors()).unwrap();
        make_esp(esp, part.first, &dir.join("staging"), ids, name).unwrap();
        std::fs::read(&path).unwrap()
    }

    #[test]
    fn a_disk_image_made_twice_is_the_same_image_and_a_kind_of_its_own_is_not() {
        let dir = std::env::temp_dir().join(format!("ob-image-same-{}", std::process::id()));
        let epoch = 1_793_592_777;
        // The staging was written after the commit's time, as it is in a
        // build, and a day later in the second.
        staging(&dir.join("staging"), epoch + 30);
        let ids = Ids::new(VERSION, epoch, "stick");
        let first = small_stick(&dir, "first.img", &ids);
        staging(&dir.join("staging"), epoch + 86_400);
        let second = small_stick(&dir, "second.img", &ids);
        assert!(first == second, "the image differs between two builds");
        let installed = small_stick(&dir, "installed.img", &Ids::new(VERSION, epoch, "installed"));
        assert!(first != installed, "two kinds of image have the same identifiers");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_disk_images_guids_are_version_4_and_variant_1_in_the_order_a_gpt_writes_them() {
        let ids = Ids::new(VERSION, 1_793_592_777, "stick");
        let table = stick_table(&ids, 300_000, 100_000).unwrap();
        let guids = [table.disk_guid, table.get(1).unwrap().guid, table.get(2).unwrap().guid];
        assert_eq!(guids[0], ids.guid("gpt-disk"));
        for (n, guid) in guids.iter().enumerate() {
            assert_eq!(guid.0[7] >> 4, 4, "version of GUID {n}");
            assert_eq!(guid.0[8] >> 6, 0b10, "variant of GUID {n}");
            assert!(guids.iter().enumerate().all(|(m, other)| m == n || other != guid));
        }
    }

    #[test]
    fn a_root_added_to_a_disk_image_gets_the_same_guid_each_time() {
        let dir = std::env::temp_dir().join(format!("ob-image-append-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ids = Ids::new(VERSION, 1_793_592_777, "installed");
        let root = dir.join("root.btrfs");
        std::fs::write(&root, vec![7u8; 4 << 20]).unwrap();
        let made = |name: &str, ids: &Ids| {
            let image = dir.join(name);
            std::fs::write(&image, small_stick(&dir, "base.img", ids)).unwrap();
            append_root(&image, &root).unwrap();
            std::fs::read(&image).unwrap()
        };
        staging(&dir.join("staging"), 1_793_592_800);
        let (one, two) = (made("one.img", &ids), made("two.img", &ids));
        assert!(one == two, "the disk differs between two builds");
        let other = made("other.img", &Ids::new(VERSION, 1_793_592_777, "lab"));
        // The third entry of the table, which starts at sector 2, is the
        // root's.
        let guid = |image: &[u8]| image[1024 + 2 * 128 + 16..1024 + 2 * 128 + 32].to_vec();
        assert_ne!(guid(&one[..]), guid(&other[..]));
        assert_eq!(guid(&one[..])[7] >> 4, 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_written_after_the_image_is_dated_as_the_image_is() {
        let dir = std::env::temp_dir().join(format!("ob-image-clamp-{}", std::process::id()));
        staging(&dir, 2_000_000_000);
        let old = dir.join("boot/old");
        std::fs::write(&old, "old").unwrap();
        let file = std::fs::File::options().write(true).open(&old).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
            .unwrap();
        clamp_times(&dir, 1_500_000_000).unwrap();
        let seconds = |path: &str| {
            let modified = std::fs::metadata(dir.join(path)).unwrap().modified().unwrap();
            modified.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
        };
        assert_eq!(seconds("boot/radix"), 1_500_000_000);
        assert_eq!(seconds("boot/grub/grub.cfg"), 1_500_000_000);
        assert_eq!(seconds("boot/grub"), 1_500_000_000);
        assert_eq!(seconds("boot/old"), 1_000_000_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn microcode_of_both_vendors_is_kept_from_a_directory_that_holds_each() {
        let dir = std::env::temp_dir().join(format!("ob-microcode-both-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("intel-ucode")).unwrap();
        std::fs::create_dir_all(dir.join("amd-ucode")).unwrap();
        let mut update = vec![0; 2048];
        let update_len = radix_microcode::build::update(0x20, 0x806ea, 0xc0, 16, &[], &mut update);
        update.truncate(update_len);
        let mut container = vec![0; 8192];
        let container_len = radix_microcode::build::amd_container(
            &[(0x00a00f11, 0xa010)],
            &[(0x30, 0xa010, 1001)],
            &mut container,
        );
        container.truncate(container_len);
        std::fs::write(dir.join("intel-ucode/06-8e-0a"), &update).unwrap();
        std::fs::write(dir.join("intel-ucode/06-8e-0a.asc"), b"signature").unwrap();
        std::fs::write(dir.join("amd-ucode/microcode_amd_fam19h.bin"), &container).unwrap();
        std::fs::write(dir.join("amd-ucode/microcode_amd_fam19h.bin.md5"), b"sum").unwrap();
        let ctx = Ctx {
            out: dir.join("out"),
            target: dir.join("target"),
            root: dir.clone(),
            config: crate::config::Config::default(),
            verbose: false,
        };

        let bytes = read_microcode(&ctx, &dir).unwrap();
        // The Intel update comes first, whatever the order of the names.
        assert_eq!(bytes, [update.as_slice(), container.as_slice()].concat());
        assert_eq!(radix_microcode::pieces(&bytes).flatten().count(), 2);

        let both = read_microcode(&ctx, &dir.join("amd-ucode/microcode_amd_fam19h.bin")).unwrap();
        assert_eq!(both, container);
        // The manifest lists each maker's microcode under its own license.
        let makers = |intel, amd| licenses::Microcode { intel, amd };
        assert_eq!(licenses::Microcode::of(Some(&bytes)), makers(true, true));
        assert_eq!(licenses::Microcode::of(Some(&container)), makers(false, true));
        assert_eq!(licenses::Microcode::of(Some(&update)), makers(true, false));
        assert_eq!(licenses::Microcode::of(None), makers(false, false));

        let empty = dir.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let error = read_microcode(&ctx, &empty).unwrap_err().to_string();
        assert!(error.contains("no Intel or AMD microcode"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
