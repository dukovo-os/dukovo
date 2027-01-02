// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob setup` and `ob doctor`: preparing and checking the build host.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::process::{self, step};
use crate::{Ctx, Error, Result, boot, btrfs, kernel, patched, ports, qemu, tla};

/// mdBook release the handbook is built and tested with.
pub const MDBOOK_VERSION: &str = "0.4.52";

/// Kani release the proof harnesses are checked with (ADR 0019).
pub const KANI_VERSION: &str = "0.68.0";

/// cargo-fuzz release the fuzz targets are run with (ADR 0536).
pub const CARGO_FUZZ_VERSION: &str = "0.13.2";

/// The oldest Node, as major and minor release, that runs the tests of
/// the web console's scripts, ES modules that Node's own test runner
/// (`node --test`) runs, and the build tools of the catalog's ports built
/// with npm: SvelteKit 3 needs 22.17 (ADR 0904).
pub const NODE_MINIMUM: (u32, u32) = (22, 17);

/// Where to get a Node new enough: some distributions' own package is
/// older (Ubuntu 24.04's is 18).
pub const NODE_HINT: &str = "install Node 22.17 or later, from the nodejs package where it is new \
     enough or from https://nodejs.org/, then run ./ob doctor";

/// [`NODE_MINIMUM`] as a release is written: "22.17".
pub fn node_minimum() -> String {
    format!("{}.{}", NODE_MINIMUM.0, NODE_MINIMUM.1)
}

/// What `node --version` says, if Node is installed.
pub fn node_installed() -> Option<String> {
    program_version("node", "--version")
}

/// Whether `version`, as `node --version` writes it ("v22.1.0"), is
/// [`NODE_MINIMUM`] or later.
pub fn node_is_new_enough(version: &str) -> bool {
    let mut parts = version.trim().trim_start_matches('v').split('.');
    let (Some(Ok(major)), Some(Ok(minor))) =
        (parts.next().map(str::parse::<u32>), parts.next().map(str::parse::<u32>))
    else {
        return false;
    };
    (major, minor) >= NODE_MINIMUM
}

/// The installed Kani's version, if any.
pub fn kani_version() -> Option<String> {
    process::find_program("cargo-kani")?;
    let out = Command::new("cargo-kani").arg("--version").output().ok()?;
    // "Kani Rust Verifier 0.68.0 (cargo plugin)"
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace()
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .map(str::to_string)
}

/// How to install the pinned Kani.
pub fn kani_install() -> String {
    format!(
        "install it with `cargo install --locked kani-verifier --version {KANI_VERSION}`, then \
         run `cargo kani setup`"
    )
}

/// The installed cargo-fuzz's version, if any.
pub fn cargo_fuzz_version() -> Option<String> {
    process::find_program("cargo-fuzz")?;
    let out = Command::new("cargo-fuzz").arg("--version").output().ok()?;
    // "cargo-fuzz 0.13.2"
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace()
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .map(str::to_string)
}

/// How to install the pinned cargo-fuzz.
pub fn cargo_fuzz_install() -> String {
    format!("install it with `cargo install --locked cargo-fuzz --version {CARGO_FUZZ_VERSION}`")
}

/// The headers of the libraries that the build machine's own Python is built
/// with, which then builds the ports of Python and its packages (ADR 0915).
const PYTHON_HEADERS: [&str; 5] = ["zlib.h", "openssl/ssl.h", "ffi.h", "bzlib.h", "lzma.h"];

/// Where a distribution puts the headers of its packages: Debian has those
/// that differ between architectures in a folder of their own.
const HEADER_FOLDERS: [&str; 2] = ["/usr/include", "/usr/include/x86_64-linux-gnu"];

/// What [`PYTHON_HEADERS`] are of, if each is in one of `folders`.
fn python_libraries(folders: &[impl AsRef<Path>]) -> Option<String> {
    let is_there = |header| folders.iter().any(|folder| folder.as_ref().join(header).is_file());
    let whole = PYTHON_HEADERS.iter().all(is_there);
    whole.then(|| "zlib, OpenSSL, libffi, bzip2 and liblzma".to_string())
}

/// Package names on the distributions `ob doctor` knows.
#[derive(Clone, Copy)]
struct Packages {
    apt: Option<&'static str>,
    dnf: Option<&'static str>,
    pacman: Option<&'static str>,
}

const fn all(name: &'static str) -> Packages {
    Packages { apt: Some(name), dnf: Some(name), pacman: Some(name) }
}

/// One thing the build needs from the host.
struct Requirement {
    name: &'static str,
    purpose: &'static str,
    found: fn(&Ctx) -> Option<String>,
    packages: Packages,
    /// Install command for when no distribution package exists.
    fallback: Option<String>,
}

/// Where a build host that is Dukovo itself has what ob needs from (ADR
/// 1445).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OnDukovo {
    /// The catalog's bundle of this ID.
    Bundle(&'static str),
    /// Dukovo has it, without a bundle.
    System,
    /// Nowhere: nothing that builds or runs Dukovo needs it, only tests,
    /// which compare Dukovo with Linux or ask Linux's own programs.
    Tests,
}

/// Each thing of [`requirements`] by its name, and where Dukovo has it from.
/// What is not here is not asked for on Dukovo.
const ON_DUKOVO: &[(&str, OnDukovo)] = &[
    ("Rust toolchain", OnDukovo::Bundle(RUST)),
    ("Rust sources", OnDukovo::Bundle(RUST)),
    ("AArch64 target", OnDukovo::Bundle(RUST)),
    ("UEFI target", OnDukovo::Bundle(RUST)),
    ("QEMU", OnDukovo::Bundle(QEMU)),
    ("OVMF", OnDukovo::Bundle(QEMU)),
    ("C compiler", OnDukovo::Bundle(LLVM)),
    ("musl-gcc", OnDukovo::Tests),
    ("flex", OnDukovo::Bundle("io.github.westes.flex")),
    ("gawk", OnDukovo::Bundle("org.gnu.gawk")),
    ("xorriso", OnDukovo::Bundle("org.gnu.xorriso")),
    ("mtools", OnDukovo::Bundle("org.gnu.mtools")),
    ("dosfstools", OnDukovo::Tests),
    ("gdisk", OnDukovo::Tests),
    ("fdisk", OnDukovo::Tests),
    ("btrfs-progs", OnDukovo::Tests),
    ("exfatprogs", OnDukovo::Tests),
    ("e2fsprogs", OnDukovo::Tests),
    ("ntfs-3g", OnDukovo::Tests),
    ("udftools", OnDukovo::Tests),
    ("UDFclient", OnDukovo::Tests),
    ("genisoimage", OnDukovo::Tests),
    ("The Sleuth Kit", OnDukovo::Tests),
    ("dislocker", OnDukovo::Tests),
    ("cryptsetup", OnDukovo::Tests),
    ("swtpm", OnDukovo::Tests),
    ("OpenSSH's server", OnDukovo::Tests),
    ("Samba", OnDukovo::Tests),
    ("Samba's client", OnDukovo::Tests),
    ("libbde", OnDukovo::Tests),
    ("Clang", OnDukovo::Bundle(LLVM)),
    ("compiler-rt", OnDukovo::Bundle(LLVM)),
    ("LLD", OnDukovo::Bundle(LLVM)),
    ("LLVM tools", OnDukovo::Bundle(LLVM)),
    ("Meson", OnDukovo::Bundle("com.mesonbuild.meson")),
    ("Ninja", OnDukovo::Bundle("org.ninja-build.ninja")),
    ("CMake", OnDukovo::Bundle("org.cmake.cmake")),
    ("git", OnDukovo::System),
    ("patch", OnDukovo::System),
    ("curl", OnDukovo::System),
    ("Python 3", OnDukovo::Bundle("org.python.python")),
    ("xz", OnDukovo::System),
    ("pkg-config", OnDukovo::Bundle("io.github.pkgconf.pkgconf")),
    ("Perl", OnDukovo::Bundle("org.perl.perl")),
    ("Bash", OnDukovo::System),
    ("m4", OnDukovo::Bundle("org.gnu.m4")),
    ("Autoconf", OnDukovo::Bundle("org.gnu.autoconf")),
    ("make", OnDukovo::Bundle("org.gnu.make")),
    ("Bison", OnDukovo::Bundle("org.gnu.bison")),
    ("scdoc", OnDukovo::Bundle("site.srht.sircmpwn.scdoc")),
    ("mandoc", OnDukovo::System),
    ("Node.js", OnDukovo::Bundle("org.nodejs.node")),
    ("mdBook", OnDukovo::Bundle("io.github.rust-lang.mdbook")),
];

/// The requirements that Dukovo does without: its Rust is a bundle, and the
/// ports build the libraries that the build machine's Python is made with.
#[cfg(test)]
const LINUX_ALONE: &[&str] = &["rustup", "C libraries"];

/// The bundles of the compilers and of QEMU.
const RUST: &str = "org.rust-lang.rust";
const LLVM: &str = "org.llvm.llvm";
const QEMU: &str = "org.qemu.qemu";

/// Whether ob runs on Dukovo.
pub fn on_dukovo() -> bool {
    std::env::consts::OS == "radix"
}

/// Package managers, in the order the report prints them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Distro {
    Apt,
    Dnf,
    Pacman,
}

impl Distro {
    fn label(self) -> &'static str {
        match self {
            Distro::Apt => "Debian or Ubuntu",
            Distro::Dnf => "Fedora",
            Distro::Pacman => "Arch Linux",
        }
    }

    fn install_command(self, packages: &[&str]) -> String {
        let list = packages.join(" ");
        match self {
            Distro::Apt => format!("sudo apt install {list}"),
            Distro::Dnf => format!("sudo dnf install {list}"),
            Distro::Pacman => format!("sudo pacman -S --needed {list}"),
        }
    }

    fn package(self, packages: Packages) -> Option<&'static str> {
        match self {
            Distro::Apt => packages.apt,
            Distro::Dnf => packages.dnf,
            Distro::Pacman => packages.pacman,
        }
    }
}

/// Reads /etc/os-release to pick the package manager.
fn detect_distro() -> Option<Distro> {
    let text = std::fs::read_to_string("/etc/os-release").ok()?;
    distro_from_os_release(&text)
}

fn distro_from_os_release(text: &str) -> Option<Distro> {
    let mut ids = Vec::new();
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("ID=").or_else(|| line.strip_prefix("ID_LIKE=")) {
            ids.extend(value.trim_matches('"').split_whitespace().map(str::to_string));
        }
    }
    ids.iter().find_map(|id| match id.as_str() {
        "debian" | "ubuntu" => Some(Distro::Apt),
        "fedora" | "rhel" | "centos" => Some(Distro::Dnf),
        "arch" | "archlinux" => Some(Distro::Pacman),
        _ => None,
    })
}

/// The version pkg-config gives for the library or the data `module`,
/// if this machine has its development files.
fn library_version(module: &str) -> Option<String> {
    let output = Command::new("pkg-config").args(["--modversion", module]).output().ok()?;
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !version.is_empty()).then_some(version)
}

/// What windowd's unit tests link and read on this machine, as
/// pkg-config names each, with its Debian package: the library windowd
/// draws with, the one it reads keyboard layouts with, and the layouts.
const WINDOW_TEST_LIBRARIES: &[(&str, &str)] = &[
    ("pixman-1", "libpixman-1-dev"),
    ("xkbcommon", "libxkbcommon-dev"),
    ("xkeyboard-config", "xkb-data"),
];

/// Those of [`WINDOW_TEST_LIBRARIES`] this machine lacks. Only `ob test
/// unit` needs them, so a host that builds and boots the image may go
/// without.
pub fn window_test_libraries_absent() -> Vec<&'static str> {
    let absent =
        WINDOW_TEST_LIBRARIES.iter().filter(|(module, _)| library_version(module).is_none());
    absent.map(|(module, _)| *module).collect()
}

/// How to install [`WINDOW_TEST_LIBRARIES`].
pub fn window_test_libraries_install() -> String {
    let packages: Vec<&str> = WINDOW_TEST_LIBRARIES.iter().map(|(_, package)| *package).collect();
    format!("packages {}", packages.join(", "))
}

fn program_version(program: &str, flag: &str) -> Option<String> {
    let path = process::find_program(program)?;
    let version = Command::new(&path)
        .arg(flag)
        .output()
        .ok()
        .map(|out| {
            let text = if out.stdout.is_empty() { out.stderr } else { out.stdout };
            String::from_utf8_lossy(&text).lines().next().unwrap_or_default().trim().to_string()
        })
        .filter(|line| !line.is_empty());
    Some(version.unwrap_or_else(|| path.display().to_string()))
}

pub fn toolchain_channel(ctx: &Ctx) -> Result<String> {
    let path = ctx.root.join("rust-toolchain.toml");
    let text = std::fs::read_to_string(&path)
        .map_err(|err| Error::new(format!("reading {}: {err}", path.display())))?;
    let table: toml::Table =
        text.parse().map_err(|err| Error::new(format!("{}: {err}", path.display())))?;
    table
        .get("toolchain")
        .and_then(|t| t.get("channel"))
        .and_then(|c| c.as_str())
        .map(str::to_string)
        .ok_or_else(|| Error::new(format!("{} has no toolchain.channel", path.display())))
}

/// The pinned toolchain's channel, if this machine has the toolchain.
fn pinned_toolchain(ctx: &Ctx) -> Option<String> {
    let channel = toolchain_channel(ctx).ok()?;
    if on_dukovo() {
        // No rustup: one version of the bundle is installed, and its
        // manifest, in the folder rustc calls its own, says which.
        let manifest = std::fs::read_to_string(rustc_sysroot()?.join("manifest.json")).ok()?;
        return is_nightly_of(&manifest, &channel).then_some(channel);
    }
    let out = Command::new("rustup").args(["toolchain", "list"]).output().ok()?;
    let listed = String::from_utf8_lossy(&out.stdout).lines().any(|line| {
        line.starts_with(&format!("{channel}-")) || line.split_whitespace().next() == Some(&channel)
    });
    listed.then_some(channel)
}

/// Whether the Rust bundle whose manifest is `manifest` is the toolchain
/// `channel`: its version ends in the nightly's date (ports/rust).
fn is_nightly_of(manifest: &str, channel: &str) -> bool {
    let Ok(manifest) = serde_json::from_str::<serde_json::Value>(manifest) else { return false };
    let version = manifest["version"].as_str().unwrap_or_default();
    let date = channel.strip_prefix("nightly-").unwrap_or_default().replace('-', "");
    !date.is_empty() && version.rsplit('.').next() == Some(&date)
}

/// The folder that the installed `rustc` takes for its toolchain's.
fn rustc_sysroot() -> Option<PathBuf> {
    let out = Command::new("rustc").args(["--print", "sysroot"]).output().ok()?;
    out.status.success().then(|| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

/// The pinned toolchain's sysroot.
pub fn sysroot(ctx: &Ctx) -> Option<PathBuf> {
    if on_dukovo() {
        return pinned_toolchain(ctx).and_then(|_| rustc_sysroot());
    }
    // Ask the pinned toolchain directly; `rustup run` never installs anything.
    let channel = pinned_toolchain(ctx)?;
    let out = Command::new("rustup")
        .args(["run", &channel, "rustc", "--print", "sysroot"])
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    Some(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

fn rust_sources(ctx: &Ctx) -> Option<String> {
    let core = sysroot(ctx)?.join("lib/rustlib/src/rust/library/core");
    core.is_dir().then(|| "rust-src".to_string())
}

fn aarch64_target(ctx: &Ctx) -> Option<String> {
    let dir = sysroot(ctx)?.join("lib/rustlib").join(kernel::AARCH64_TARGET);
    dir.is_dir().then(|| kernel::AARCH64_TARGET.to_string())
}

fn uefi_target(ctx: &Ctx) -> Option<String> {
    let dir = sysroot(ctx)?.join("lib/rustlib").join(boot::TARGET);
    dir.is_dir().then(|| boot::TARGET.to_string())
}

fn requirements() -> Vec<Requirement> {
    vec![
        Requirement {
            name: "rustup",
            purpose: "installs the pinned Rust toolchain",
            found: |_| program_version("rustup", "--version"),
            packages: all("rustup"),
            fallback: Some("curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh".into()),
        },
        Requirement {
            name: "Rust toolchain",
            purpose: "the nightly pinned in rust-toolchain.toml",
            found: pinned_toolchain,
            packages: Packages { apt: None, dnf: None, pacman: None },
            fallback: Some("./ob setup".into()),
        },
        Requirement {
            name: "Rust sources",
            purpose: "rust-src, from which the kernel builds `core` for its own target",
            found: rust_sources,
            packages: Packages { apt: None, dnf: None, pacman: None },
            fallback: Some("./ob setup".into()),
        },
        Requirement {
            name: "AArch64 target",
            purpose: "Rust's aarch64-unknown-none library, for checking the HAL stubs",
            found: aarch64_target,
            packages: Packages { apt: None, dnf: None, pacman: None },
            fallback: Some("./ob setup".into()),
        },
        Requirement {
            name: "UEFI target",
            purpose: "Rust's x86_64-unknown-uefi library, for the boot manager and its stub",
            found: uefi_target,
            packages: Packages { apt: None, dnf: None, pacman: None },
            fallback: Some("./ob setup".into()),
        },
        Requirement {
            name: "QEMU",
            purpose: "runs and tests the image",
            found: |_| program_version("qemu-system-x86_64", "--version"),
            packages: all("qemu-system-x86"),
            fallback: None,
        },
        Requirement {
            name: "OVMF",
            purpose: "UEFI firmware for QEMU",
            found: |_| qemu::find_ovmf().map(|(code, _)| code.display().to_string()),
            packages: Packages {
                apt: Some("ovmf"),
                dnf: Some("edk2-ovmf"),
                pacman: Some("edk2-ovmf"),
            },
            fallback: None,
        },
        Requirement {
            name: "C compiler",
            purpose: "links ob itself, and builds what the ports' builds run on the way",
            found: |_| program_version("cc", "--version"),
            packages: Packages { apt: Some("gcc"), dnf: Some("gcc"), pacman: Some("gcc") },
            fallback: None,
        },
        Requirement {
            name: "musl-gcc",
            purpose: "builds the static Linux test programs the linux-programs boot test runs",
            found: |_| process::find_program("musl-gcc").map(|path| path.display().to_string()),
            packages: Packages {
                apt: Some("musl-tools"),
                dnf: Some("musl-gcc"),
                pacman: Some("musl"),
            },
            fallback: None,
        },
        Requirement {
            name: "flex",
            purpose: "builds GRUB's lexer",
            found: |_| program_version("flex", "--version"),
            packages: all("flex"),
            fallback: None,
        },
        Requirement {
            name: "gawk",
            purpose: "lists GRUB's modules as GRUB builds them",
            found: |_| program_version("gawk", "--version"),
            packages: all("gawk"),
            fallback: None,
        },
        Requirement {
            name: "xorriso",
            purpose: "writes the ISO image, and the discs the ISO 9660 tests read",
            found: |_| program_version("xorriso", "-version"),
            packages: Packages {
                apt: Some("xorriso"),
                dnf: Some("xorriso"),
                pacman: Some("libisoburn"),
            },
            fallback: None,
        },
        Requirement {
            name: "mtools",
            purpose: "reads and writes the FAT test disks",
            found: |_| program_version("mformat", "--version"),
            packages: all("mtools"),
            fallback: None,
        },
        Requirement {
            name: "dosfstools",
            purpose: "makes and checks the FAT disks of the storage boot tests",
            // In /usr/sbin, which a user's PATH may leave out.
            found: |_| {
                ["/usr/sbin/mkfs.fat", "/sbin/mkfs.fat"]
                    .iter()
                    .map(PathBuf::from)
                    .find(|path| path.exists())
                    .or_else(|| process::find_program("mkfs.fat"))
                    .map(|path| path.display().to_string())
            },
            packages: all("dosfstools"),
            fallback: None,
        },
        Requirement {
            name: "gdisk",
            purpose: "checks the GPTs rdisk writes, in the disk tests and the rdisk boot test",
            // `sgdisk` in /usr/sbin, as dosfstools is.
            found: |_| {
                ["/usr/sbin/sgdisk", "/sbin/sgdisk"]
                    .iter()
                    .map(PathBuf::from)
                    .find(|path| path.exists())
                    .or_else(|| process::find_program("sgdisk"))
                    .map(|path| path.display().to_string())
            },
            packages: Packages { apt: Some("gdisk"), dnf: Some("gdisk"), pacman: Some("gptfdisk") },
            fallback: None,
        },
        Requirement {
            name: "fdisk",
            purpose: "reads the tables rdisk writes, and writes tables it reads, in the disk tests",
            // `sfdisk` in /sbin; Debian and Ubuntu have it apart from the
            // rest of util-linux.
            found: |_| {
                ["/usr/sbin/sfdisk", "/sbin/sfdisk"]
                    .iter()
                    .map(PathBuf::from)
                    .find(|path| path.exists())
                    .or_else(|| process::find_program("sfdisk"))
                    .map(|path| path.display().to_string())
            },
            packages: Packages {
                apt: Some("fdisk"),
                dnf: Some("util-linux"),
                pacman: Some("util-linux"),
            },
            fallback: None,
        },
        Requirement {
            name: "btrfs-progs",
            purpose: "makes and checks the Btrfs filesystems of the Btrfs tests, as Linux would",
            // In /usr/sbin too; `ob test` fetches a newer copy when this
            // one is too old (`btrfs.rs`). The image's Dukovo root is made
            // with the kernel's own Btrfs crate (ADR 0304).
            found: |_| btrfs::system_mkfs().map(|path| path.display().to_string()),
            packages: all("btrfs-progs"),
            fallback: None,
        },
        Requirement {
            name: "exfatprogs",
            purpose: "makes and checks the exFAT disks of the exFAT tests",
            // In /usr/sbin, as dosfstools is.
            found: |_| {
                ["/usr/sbin/mkfs.exfat", "/sbin/mkfs.exfat"]
                    .iter()
                    .map(PathBuf::from)
                    .find(|path| path.exists())
                    .or_else(|| process::find_program("mkfs.exfat"))
                    .map(|path| path.display().to_string())
            },
            packages: all("exfatprogs"),
            fallback: None,
        },
        Requirement {
            name: "e2fsprogs",
            purpose: "makes, checks and reads back the ext4 disks of the ext4 tests",
            // In /usr/sbin, as dosfstools is.
            found: |_| {
                ["/usr/sbin/mkfs.ext4", "/sbin/mkfs.ext4"]
                    .iter()
                    .map(PathBuf::from)
                    .find(|path| path.exists())
                    .or_else(|| process::find_program("mkfs.ext4"))
                    .map(|path| path.display().to_string())
            },
            packages: all("e2fsprogs"),
            fallback: None,
        },
        Requirement {
            name: "ntfs-3g",
            purpose: "makes the NTFS disks of the NTFS tests and reads back what they hold",
            // `mkntfs` in /usr/sbin, as dosfstools is; Fedora has the tools
            // apart from the FUSE driver, as ntfsprogs.
            found: |_| {
                ["/usr/sbin/mkntfs", "/sbin/mkntfs"]
                    .iter()
                    .map(PathBuf::from)
                    .find(|path| path.exists())
                    .or_else(|| process::find_program("mkntfs"))
                    .map(|path| path.display().to_string())
            },
            packages: Packages {
                apt: Some("ntfs-3g"),
                dnf: Some("ntfsprogs"),
                pacman: Some("ntfs-3g"),
            },
            fallback: None,
        },
        Requirement {
            name: "udftools",
            purpose: "makes the UDF volumes of each kind of partition the UDF tests read",
            // `mkudffs` in /usr/sbin, as dosfstools is.
            found: |_| {
                ["/usr/sbin/mkudffs", "/sbin/mkudffs"]
                    .iter()
                    .map(PathBuf::from)
                    .find(|path| path.exists())
                    .or_else(|| process::find_program("mkudffs"))
                    .map(|path| path.display().to_string())
            },
            packages: all("udftools"),
            fallback: None,
        },
        Requirement {
            name: "UDFclient",
            purpose: "writes files into the UDF volumes the UDF tests read",
            found: |_| process::find_program("udfclient").map(|path| path.display().to_string()),
            packages: Packages { apt: Some("udfclient"), dnf: None, pacman: None },
            fallback: Some("build it from https://www.13thmonkey.org/udfclient/".into()),
        },
        Requirement {
            name: "genisoimage",
            purpose: "makes the UDF disc with an ISO 9660 bridge the UDF tests and the discs boot test read",
            found: |_| process::find_program("genisoimage").map(|path| path.display().to_string()),
            packages: Packages { apt: Some("genisoimage"), dnf: Some("genisoimage"), pacman: None },
            fallback: None,
        },
        Requirement {
            name: "The Sleuth Kit",
            purpose: "reads back what the exFAT tests wrote, as an exFAT reader of its own",
            found: |_| program_version("fls", "-V"),
            packages: all("sleuthkit"),
            fallback: None,
        },
        Requirement {
            name: "dislocker",
            purpose: "decrypts, as it decrypts what Windows encrypts, the BitLocker volumes of the BitLocker tests",
            found: |_| program_version("dislocker-file", "-h"),
            // Arch has it only in the AUR.
            packages: Packages { apt: Some("dislocker"), dnf: Some("dislocker"), pacman: None },
            fallback: None,
        },
        Requirement {
            name: "cryptsetup",
            purpose: "Linux's LUKS tool, beside which the luks crate's tests make and open volumes",
            found: |_| program_version("/usr/sbin/cryptsetup", "--version"),
            packages: Packages {
                apt: Some("cryptsetup-bin"),
                dnf: Some("cryptsetup"),
                pacman: Some("cryptsetup"),
            },
            fallback: None,
        },
        Requirement {
            name: "swtpm",
            purpose: "a TPM 2.0 in software, for the tpm2 crate's tests and the boot test tpm",
            found: |_| program_version("/usr/bin/swtpm", "--version"),
            packages: Packages { apt: Some("swtpm"), dnf: Some("swtpm"), pacman: Some("swtpm") },
            fallback: None,
        },
        Requirement {
            name: "OpenSSH's server",
            purpose: "answers the ssh test's client, through QEMU's network, as the computer it signs in to",
            found: |_| program_version("/usr/sbin/sshd", "-V"),
            packages: Packages {
                apt: Some("openssh-server"),
                dnf: Some("openssh-server"),
                pacman: Some("openssh"),
            },
            fallback: None,
        },
        Requirement {
            name: "Samba",
            purpose: "serves the smb test's share, through QEMU's network, as a Windows network's server",
            found: |_| program_version("/usr/sbin/smbd", "-V"),
            packages: all("samba"),
            fallback: None,
        },
        Requirement {
            name: "Samba's client",
            purpose: "smbclient and smbcacls, the smbd test's PC: they list Dukovo's shares, copy files to and from them and set their access lists over SMB 3, through QEMU's network",
            found: |_| program_version("smbclient", "--version"),
            packages: Packages {
                apt: Some("smbclient"),
                dnf: Some("samba-client"),
                pacman: Some("smbclient"),
            },
            fallback: None,
        },
        Requirement {
            name: "libbde",
            purpose: "bdeinfo, which unlocks the BitLocker volumes of radix-bitlocker's tests as Windows' are unlocked",
            found: |_| program_version("bdeinfo", "-V"),
            packages: Packages { apt: Some("libbde-utils"), dnf: None, pacman: None },
            fallback: None,
        },
        Requirement {
            name: "Clang",
            purpose: "compiles the kernel's AML interpreter, the C library and the ports (version 20 or later)",
            found: |_| ports::find_clang().map(|(_, version)| version),
            packages: Packages { apt: Some("clang-20"), dnf: Some("clang"), pacman: Some("clang") },
            fallback: None,
        },
        Requirement {
            name: "compiler-rt",
            purpose: "Clang's builtins, which every C program links",
            found: |_| {
                let (clang, _) = ports::find_clang()?;
                ports::find_builtins(&clang).map(|(_, builtins)| builtins.display().to_string())
            },
            packages: Packages {
                apt: Some("libclang-rt-20-dev"),
                dnf: Some("compiler-rt"),
                pacman: Some("compiler-rt"),
            },
            fallback: None,
        },
        Requirement {
            name: "LLD",
            purpose: "links the C library and the ports (Clang's own version, as CI's builds are linked)",
            found: |_| ports::find_clangs_tool("ld.lld").map(|path| path.display().to_string()),
            packages: Packages { apt: Some("lld-20"), dnf: Some("lld"), pacman: Some("lld") },
            fallback: None,
        },
        Requirement {
            name: "LLVM tools",
            purpose: "llvm-ar, which archives the kernel's AML interpreter, llvm-nm and the other tools the ports' toolchain wraps (Clang's own version)",
            found: |_| {
                let mut found =
                    ports::TOOLS.iter().map(|(_, program)| ports::find_clangs_tool(program));
                let first = found.next()??;
                found.all(|path| path.is_some()).then(|| first.display().to_string())
            },
            packages: Packages { apt: Some("llvm-20"), dnf: Some("llvm"), pacman: Some("llvm") },
            fallback: None,
        },
        Requirement {
            name: "Meson",
            purpose: "builds the C library (version 1.3 or later)",
            found: |_| {
                let version = program_version("meson", "--version")?;
                let mut parts = version.split('.').map(|part| part.parse::<u32>().unwrap_or(0));
                let (major, minor) = (parts.next()?, parts.next().unwrap_or(0));
                ((major, minor) >= (1, 3)).then_some(version)
            },
            packages: all("meson"),
            fallback: None,
        },
        Requirement {
            name: "Ninja",
            purpose: "runs Meson's builds",
            found: |_| program_version("ninja", "--version"),
            packages: Packages {
                apt: Some("ninja-build"),
                dnf: Some("ninja-build"),
                pacman: Some("ninja"),
            },
            fallback: None,
        },
        Requirement {
            name: "CMake",
            purpose: "builds the ports that build with CMake, such as LLVM's C++ library \
                      (version 3.28 or later)",
            found: |_| {
                let version = program_version("cmake", "--version")?;
                let number = version.rsplit(' ').next()?;
                let mut parts = number.split('.').map(|part| part.parse::<u32>().unwrap_or(0));
                let (major, minor) = (parts.next()?, parts.next().unwrap_or(0));
                ((major, minor) >= (3, 28)).then_some(version)
            },
            packages: all("cmake"),
            fallback: None,
        },
        Requirement {
            name: "git",
            purpose: "fetches the ports' sources",
            found: |_| program_version("git", "--version"),
            packages: all("git"),
            fallback: None,
        },
        Requirement {
            name: "patch",
            purpose: "applies the patches of the ports and of the kernel's crates",
            found: |_| program_version("patch", "--version"),
            packages: all("patch"),
            fallback: None,
        },
        Requirement {
            name: "curl",
            purpose: "fetches the ports' release archives and crates, and the kernel's crates",
            found: |_| program_version("curl", "--version"),
            packages: all("curl"),
            fallback: None,
        },
        Requirement {
            name: "Python 3",
            purpose: "runs the WebSocket client that the web console's boot tests use",
            found: |_| program_version("python3", "--version"),
            packages: all("python3"),
            fallback: None,
        },
        Requirement {
            name: "C libraries",
            purpose: "zlib, OpenSSL, libffi, bzip2 and liblzma with their headers, for the Python \
                      that builds Python's port and its packages",
            found: |_| python_libraries(&HEADER_FOLDERS),
            // One of them seldom comes alone, and a package that is there
            // already is left as it is.
            packages: Packages {
                apt: Some("zlib1g-dev libssl-dev libffi-dev libbz2-dev liblzma-dev"),
                dnf: Some("zlib-devel openssl-devel libffi-devel bzip2-devel xz-devel"),
                pacman: Some("zlib openssl libffi bzip2 xz"),
            },
            fallback: None,
        },
        Requirement {
            name: "xz",
            purpose: "unpacks the ports' .tar.xz release archives",
            found: |_| program_version("xz", "--version"),
            packages: Packages { apt: Some("xz-utils"), dnf: Some("xz"), pacman: Some("xz") },
            fallback: None,
        },
        Requirement {
            name: "pkg-config",
            purpose: "finds the libraries of the sysroot the ports build against, such as \
                      rustls-ffi for curl's port",
            found: |_| program_version("pkg-config", "--version"),
            packages: Packages {
                apt: Some("pkgconf"),
                dnf: Some("pkgconf-pkg-config"),
                pacman: Some("pkgconf"),
            },
            fallback: None,
        },
        Requirement {
            name: "Perl",
            purpose: "runs the builds of OpenSSL and PostgreSQL, and Autoconf",
            // The first line of what --version says is empty.
            found: |_| program_version("perl", "-eprint qq(Perl $^V)"),
            packages: all("perl"),
            fallback: None,
        },
        Requirement {
            name: "Bash",
            purpose: "runs the builds of Go and of ports whose scripts are for it",
            found: |_| program_version("bash", "--version"),
            packages: all("bash"),
            fallback: None,
        },
        Requirement {
            name: "m4",
            purpose: "writes out the macros of Autoconf, Bison and flex",
            found: |_| program_version("m4", "--version"),
            packages: all("m4"),
            fallback: None,
        },
        Requirement {
            name: "Autoconf",
            purpose: "makes OpenSSH's configure script from the release's commit",
            found: |_| program_version("autoconf", "--version"),
            packages: all("autoconf"),
            fallback: None,
        },
        Requirement {
            name: "make",
            purpose: "runs the ports' and GRUB's makefiles",
            found: |_| program_version("make", "--version"),
            packages: all("make"),
            fallback: None,
        },
        Requirement {
            name: "Bison",
            purpose: "compiles the grammars of the One True Awk's port and of GRUB",
            found: |_| program_version("bison", "--version"),
            packages: all("bison"),
            fallback: None,
        },
        Requirement {
            name: "scdoc",
            purpose: "compiles the man pages, for the docs and the image",
            found: |_| process::find_program("scdoc").map(|p| p.display().to_string()),
            packages: all("scdoc"),
            fallback: None,
        },
        Requirement {
            name: "mandoc",
            purpose: "checks the man pages, and indexes the image's (makewhatis)",
            found: |_| process::find_program("mandoc").map(|p| p.display().to_string()),
            packages: all("mandoc"),
            fallback: None,
        },
        Requirement {
            name: "Node.js",
            purpose: "runs the tests of the web console's scripts, and npm for the ports built \
                      with it (version 22.17 or later)",
            found: |_| node_installed().filter(|version| node_is_new_enough(version)),
            packages: all("nodejs"),
            fallback: Some(format!(
                "install Node {} or later from https://nodejs.org/",
                node_minimum()
            )),
        },
        Requirement {
            name: "mdBook",
            purpose: "builds the handbook",
            found: |_| program_version("mdbook", "--version"),
            packages: Packages { apt: None, dnf: Some("mdbook"), pacman: Some("mdbook") },
            fallback: Some(format!("cargo install mdbook --version {MDBOOK_VERSION} --locked")),
        },
    ]
}

/// `ob doctor`.
pub fn doctor(ctx: &Ctx) -> Result<()> {
    if !(on_dukovo() || cfg!(target_os = "linux")) || std::env::consts::ARCH != "x86_64" {
        return Err(Error::new("ob builds Dukovo on Linux and on Dukovo itself, on x86-64")
            .hint("on macOS or Windows, use `./ob --container <command>` with Podman or Docker"));
    }
    println!("Checking the build host for Dukovo {}\n", crate::VERSION);
    let mut missing = Vec::new();
    for req in requirements() {
        let from = where_on_dukovo(req.name);
        if on_dukovo() && from.is_none() {
            continue;
        }
        match (req.found)(ctx) {
            Some(detail) => println!("  ok       {:<15} {detail}", req.name),
            None if on_dukovo() && from == Some(OnDukovo::Tests) => println!(
                "  note     {:<15} not on Dukovo; only the tests that use it need it",
                req.name
            ),
            None => {
                println!("  MISSING  {:<15} {}", req.name, req.purpose);
                missing.push(req);
            }
        }
    }
    if on_dukovo() {
        println!(
            "  note     {:<15} `./ob run --gdb`, `./ob lab` and `./ob test` with kani, fuzz, tla, \
             corpus or riscv",
            "Linux alone"
        );
        println!(
            "  note     {:<15} not on Dukovo; QEMU emulates the processor, which takes many times \
             as long",
            "KVM"
        );
    } else {
        print_notes();
    }
    println!();

    if missing.is_empty() {
        println!("Everything is installed. Next: ./ob run");
        return Ok(());
    }
    if on_dukovo() {
        print_fix_on_dukovo(&missing);
    } else {
        print_fixes(&missing, detect_distro());
    }
    Err(Error::new(format!("{} requirement(s) missing", missing.len()))
        .hint("install them with the commands above, then run ./ob doctor again"))
}

/// Prints the tools that only some of ob's commands and tests need, each as
/// found or as a note that says how to install it on Linux.
fn print_notes() {
    match program_version("gdb", "--version") {
        Some(version) => println!("  ok       {:<15} {version}", "GDB"),
        None => println!(
            "  note     {:<15} not installed; only `./ob run --gdb` needs it (package gdb)",
            "GDB"
        ),
    }
    match kani_version() {
        Some(version) if version == KANI_VERSION => {
            println!("  ok       {:<15} {version}", "Kani");
        }
        Some(version) => println!(
            "  note     {:<15} {version} installed; `./ob test kani` needs {KANI_VERSION}",
            "Kani"
        ),
        None => println!(
            "  note     {:<15} not installed; only `./ob test kani` needs it (cargo install \
             --locked kani-verifier --version {KANI_VERSION})",
            "Kani"
        ),
    }
    match cargo_fuzz_version() {
        Some(version) if version == CARGO_FUZZ_VERSION => {
            println!("  ok       {:<15} {version}", "cargo-fuzz");
        }
        Some(version) => println!(
            "  note     {:<15} {version} installed; `./ob test fuzz` needs {CARGO_FUZZ_VERSION}",
            "cargo-fuzz"
        ),
        None => println!(
            "  note     {:<15} not installed; only `./ob test fuzz` needs it (cargo install \
             --locked cargo-fuzz --version {CARGO_FUZZ_VERSION})",
            "cargo-fuzz"
        ),
    }
    match program_version("java", "--version") {
        Some(version) => println!("  ok       {:<15} {version}", "Java"),
        None => println!(
            "  note     {:<15} not installed; only `./ob test tla` needs it (package \
             default-jre-headless; ob downloads the TLA+ tools {} itself)",
            "Java",
            tla::TLA_VERSION
        ),
    }
    let corpus = ["dash", "bash", "unshare", "prlimit", "setpriv"];
    let absent: Vec<&str> =
        corpus.into_iter().filter(|tool| process::find_program(tool).is_none()).collect();
    if absent.is_empty() {
        println!("  ok       {:<15} dash, bash, unshare, prlimit and setpriv", "Shell corpus");
    } else {
        println!(
            "  note     {:<15} {} not installed; only `./ob test corpus` needs them \
             (packages dash, bash and util-linux)",
            "Shell corpus",
            absent.join(", ")
        );
    }
    let absent = window_test_libraries_absent();
    if absent.is_empty() {
        println!("  ok       {:<15} pixman, libxkbcommon and xkeyboard-config", "Window tests");
    } else {
        println!(
            "  note     {:<15} {} not installed; only `./ob test unit` needs them ({})",
            "Window tests",
            absent.join(", "),
            window_test_libraries_install()
        );
    }
    match program_version(crate::riscv::QEMU, "--version") {
        Some(version) => println!("  ok       {:<15} {version}", "RISC-V QEMU"),
        None => println!(
            "  note     {:<15} not installed; only `./ob test riscv` needs it (package \
             qemu-system-misc, which brings OpenSBI)",
            "RISC-V QEMU"
        ),
    }
    // Only two boot tests use Kerberos on the host, and CI's boot jobs
    // install it, so a host without it still builds and tests the rest.
    let kdc = ["/usr/sbin/krb5kdc", "/usr/sbin/kdb5_util", "/usr/sbin/kadmin.local"];
    note_programs(
        "MIT Kerberos",
        &kdc,
        "the kerberos and nfs-kerberos boot tests",
        "krb5-kdc and krb5-admin-server",
    );
    let nfs = ["/usr/bin/kinit", "/usr/sbin/rpc.gssd", "/usr/sbin/rpc.svcgssd"];
    note_programs(
        "Kerberos NFS",
        &nfs,
        "the nfs-kerberos boot test, which checks only the guest's part without them",
        "krb5-user and nfs-common",
    );
    // Only the restic-backup boot test reads its repositories with
    // Linux's restic, and leaves that part out without it; CI's boot jobs
    // install it.
    note_programs("restic", &["restic"], "the restic-backup boot test's last steps", "restic");
    // The authenticode crate's tests compare its signatures with what these
    // read and write; off CI they leave the comparison out without them.
    let secure_boot = ["sbverify", "osslsigncode", "sign-efi-sig-list", "cert-to-efi-sig-list"];
    note_programs(
        "Secure Boot tools",
        &secure_boot,
        "the authenticode tests' comparisons",
        "sbsigntool, osslsigncode and efitools",
    );
    // The YubiKey helper's tests of Secure Boot's keys make and read real
    // certificates with it; off CI they leave those out without it.
    let cryptography = Command::new("python3")
        .args(["-I", "-c", "import cryptography"])
        .output()
        .is_ok_and(|out| out.status.success());
    if cryptography {
        println!("  ok       {:<15} cryptography", "Python");
    } else {
        println!(
            "  note     {:<15} cryptography not installed; only the YubiKey helper's tests of \
             Secure Boot's keys need it (package python3-cryptography)",
            "Python"
        );
    }
    // Only the linux-node boot test runs Node.js on the build machine
    // under strace, to list the Linux calls it makes; CI's boot jobs
    // install it.
    note_programs(
        "strace",
        &["strace"],
        "the linux-node boot test's runs of Node.js on the build machine",
        "strace",
    );
    match crate::lab::tool_found() {
        Some(path) => println!("  ok       {:<15} {}", "dukovo-lab", path.display()),
        None => println!(
            "  note     {:<15} not installed; only `./ob lab` needs it: {}",
            "dukovo-lab",
            crate::lab::DOCTOR_NOTE
        ),
    }
    if qemu::kvm_available() {
        println!("  ok       {:<15} /dev/kvm is usable", "KVM");
    } else {
        println!(
            "  note     {:<15} /dev/kvm is not usable; QEMU will run, but slowly; {}",
            "KVM",
            qemu::kvm_fix()
        );
    }
}

/// Prints `programs` as found, or as a note naming the absent ones:
/// only `needed_by` uses them, so a host may go without.
fn note_programs(name: &str, programs: &[&str], needed_by: &str, packages: &str) {
    let absent: Vec<&str> = programs
        .iter()
        .copied()
        .filter(|program| process::find_program(program).is_none())
        .collect();
    if absent.is_empty() {
        println!("  ok       {name:<15} {}", programs[0]);
    } else {
        println!(
            "  note     {name:<15} {} not installed; only {needed_by} need them (packages {packages})",
            absent.join(", ")
        );
    }
}

/// Where Dukovo has the requirement `name` from; none for what a build on
/// Dukovo does without.
fn where_on_dukovo(name: &str) -> Option<OnDukovo> {
    ON_DUKOVO.iter().find(|(named, _)| *named == name).map(|(_, from)| *from)
}

/// Every bundle that a build on Dukovo is made with, each once.
pub fn bundles_on_dukovo() -> Vec<&'static str> {
    let names: Vec<&str> = ON_DUKOVO.iter().map(|(name, _)| *name).collect();
    bundles_of(&names)
}

/// The bundles that have what is missing, each once.
fn bundles_of(missing: &[&str]) -> Vec<&'static str> {
    let mut bundles = Vec::new();
    for name in missing {
        if let Some(OnDukovo::Bundle(id)) = where_on_dukovo(name)
            && !bundles.contains(&id)
        {
            bundles.push(id);
        }
    }
    bundles
}

fn print_fix_on_dukovo(missing: &[Requirement]) {
    let names: Vec<&str> = missing.iter().map(|req| req.name).collect();
    let bundles = bundles_of(&names);
    if bundles.contains(&RUST) && rustc_sysroot().is_some() {
        println!(
            "The installed Rust is not the one of rust-toolchain.toml: update the bundle, or\n\
             check out the commit that it was made for.\n"
        );
    }
    if !bundles.is_empty() {
        println!("Install the missing bundles with:");
        for id in bundles {
            println!("  bundle install {id}");
        }
        println!();
    }
}

fn print_fixes(missing: &[Requirement], distro: Option<Distro>) {
    let distros = match distro {
        Some(distro) => vec![distro],
        None => vec![Distro::Apt, Distro::Dnf, Distro::Pacman],
    };
    for distro in distros {
        let mut packages: Vec<&str> = Vec::new();
        for req in missing {
            if let Some(name) = distro.package(req.packages)
                && !packages.contains(&name)
            {
                packages.push(name);
            }
        }
        if !packages.is_empty() {
            println!("On {}, install the missing packages with:", distro.label());
            println!("  {}\n", distro.install_command(&packages));
        }
    }
    let mut extra: Vec<&str> = Vec::new();
    for req in missing {
        let packaged = distro.is_some_and(|d| d.package(req.packages).is_some());
        if let (false, Some(fallback)) = (packaged, req.fallback.as_deref())
            && !extra.contains(&fallback)
        {
            extra.push(fallback);
        }
    }
    if !extra.is_empty() {
        println!("Then run:");
        for command in extra {
            println!("  {command}");
        }
        println!();
    }
}

/// `ob setup`.
pub fn setup(ctx: &Ctx) -> Result<()> {
    if on_dukovo() {
        // The toolchain is a bundle, which its person installs.
        doctor(ctx)?;
        return patched::ensure_all(ctx);
    }
    if process::find_program("rustup").is_none() {
        return Err(Error::new("rustup is not installed").hint(
            "install rustup from your distribution or https://rustup.rs, then run ./ob setup again",
        ));
    }
    let channel = toolchain_channel(ctx)?;
    step(&format!("Installing the pinned Rust toolchain {channel}"));
    let mut cmd = Command::new("rustup");
    cmd.args(["toolchain", "install", &channel, "--profile", "minimal"])
        .args(["--component", "rustfmt,clippy,rust-src,llvm-tools"])
        .args(["--target", &format!("{},{}", kernel::AARCH64_TARGET, boot::TARGET)])
        .current_dir(&ctx.root);
    process::run(ctx, &mut cmd)?;
    step("Checking host tools");
    doctor(ctx)?;
    patched::ensure_all(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A requirement added for Linux has to say where Dukovo has it from, or
    /// be one of the few that Dukovo does without.
    #[test]
    fn each_requirement_says_where_dukovo_has_it() {
        let asked: Vec<&str> = requirements().iter().map(|req| req.name).collect();
        let mut left_out = asked.clone();
        left_out.retain(|name| where_on_dukovo(name).is_none());
        assert_eq!(left_out, LINUX_ALONE, "asked for on Linux and not in ON_DUKOVO");
        for (at, (name, _)) in ON_DUKOVO.iter().enumerate() {
            assert!(asked.contains(name), "{name} is in ON_DUKOVO and asked for nowhere");
            assert!(!ON_DUKOVO[..at].iter().any(|(n, _)| n == name), "{name} is there twice");
        }
    }

    /// On Dukovo `ob` is built with the patched copy of each of its crates
    /// that the ports patch (tools/xtask/on-dukovo.sh), which passes over a
    /// patch for another version than the one locked: such a crate would
    /// stop `ob` from building there.
    #[test]
    fn each_crate_of_obs_that_the_ports_patch_is_at_a_patched_version() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut patched: Vec<(String, String)> = Vec::new();
        for patch in std::fs::read_dir(root.join("ports/rust-crates/patches")).unwrap() {
            let file = patch.unwrap().file_name().into_string().unwrap();
            let crate_ = file.strip_suffix(".patch").unwrap();
            let (name, version) = crate_.rsplit_once('-').unwrap();
            patched.push((name.to_string(), version.to_string()));
        }
        let of_libc = root.join("ports/rust-std/patches/0004-libc-radix.patch");
        let of_libc = std::fs::read_to_string(of_libc).unwrap();
        let (_, version) = of_libc.split_once("+++ b/vendor/libc-").unwrap();
        patched.push(("libc".to_string(), version.split('/').next().unwrap().to_string()));

        let lock = std::fs::read_to_string(root.join("Cargo.lock")).unwrap();
        let lock: toml::Value = toml::from_str(&lock).unwrap();
        let mut found = 0;
        for package in lock["package"].as_array().unwrap() {
            let (name, version) =
                (package["name"].as_str().unwrap(), package["version"].as_str().unwrap());
            if patched.iter().any(|(n, _)| n == name) {
                found += 1;
                assert!(
                    patched.iter().any(|(n, v)| n == name && v == version),
                    "{name} {version} has no patch of its version: lock the patched one"
                );
            }
        }
        assert!(found > 5, "only {found} of ob's crates are patched");
    }

    #[test]
    fn the_bundles_to_install_are_named_once() {
        assert_eq!(bundles_of(&["Clang", "QEMU", "LLD", "git", "gdisk", "OVMF"]), [LLVM, QEMU]);
    }

    #[test]
    fn detects_distributions() {
        let ubuntu = "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n";
        assert_eq!(distro_from_os_release(ubuntu), Some(Distro::Apt));
        assert_eq!(distro_from_os_release("ID=fedora\n"), Some(Distro::Dnf));
        assert_eq!(distro_from_os_release("ID=endeavouros\nID_LIKE=arch\n"), Some(Distro::Pacman));
        assert_eq!(distro_from_os_release("ID=\"opensuse-tumbleweed\"\n"), None);
    }

    #[test]
    fn install_commands() {
        assert_eq!(
            Distro::Apt.install_command(&["ovmf", "mtools"]),
            "sudo apt install ovmf mtools"
        );
        assert_eq!(Distro::Pacman.install_command(&["grub"]), "sudo pacman -S --needed grub");
    }

    #[test]
    fn a_host_that_lacks_one_library_of_pythons_is_told() {
        let folder = std::env::temp_dir().join(format!("ob-headers-{}", std::process::id()));
        let (common, own) = (folder.join("common"), folder.join("own"));
        std::fs::create_dir_all(common.join("openssl")).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        for header in ["zlib.h", "openssl/ssl.h", "bzlib.h", "lzma.h"] {
            std::fs::write(common.join(header), "").unwrap();
        }
        let folders = [common, own.clone()];
        assert_eq!(python_libraries(&folders), None, "ffi.h is missing");
        std::fs::write(own.join("ffi.h"), "").unwrap();
        assert!(python_libraries(&folders).is_some());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// CI's jobs, the container, the port's own message and the handbook name
    /// the packages too.
    #[test]
    fn pythons_libraries_are_the_same_packages_everywhere() {
        let requirements = requirements();
        let libraries = requirements.iter().find(|need| need.name == "C libraries").unwrap();
        let handbook = include_str!("../../../docs/handbook/src/building.md");
        for (distro, first) in
            [(Distro::Apt, "| Debian"), (Distro::Dnf, "| Fedora"), (Distro::Pacman, "| Arch")]
        {
            let line = handbook.lines().find(|line| line.starts_with(first)).unwrap();
            let named = distro.package(libraries.packages).unwrap();
            assert!(line.contains(named), "building.md's line \"{first}\" lacks {named}");
        }
        let apt = libraries.packages.apt.unwrap();
        for (file, text) in [
            ("Containerfile", include_str!("../../container/Containerfile")),
            ("python's build.sh", include_str!("../../../ports/python/build.sh")),
        ] {
            assert!(text.contains(apt), "{file} lacks {apt}");
        }
        // `ob setup` ends with `ob doctor`, so a job that runs it installs them.
        for (file, text) in [
            ("ci.yml", include_str!("../../../.github/workflows/ci.yml")),
            ("update-matrix.yml", include_str!("../../../.github/workflows/update-matrix.yml")),
        ] {
            let with_setup: Vec<&str> = text
                .split("\n    runs-on:")
                .filter(|job| job.contains("run: ./ob setup"))
                .collect();
            assert!(!with_setup.is_empty(), "no job of {file} runs ob setup");
            for job in with_setup {
                assert!(job.contains(apt), "a job of {file} that runs ob setup lacks {apt}");
            }
        }
    }

    #[test]
    fn node_must_be_version_22_17_or_later() {
        assert!(node_is_new_enough("v22.17.0"));
        assert!(node_is_new_enough("v22.23.4\n"));
        assert!(node_is_new_enough("v24.1.0"));
        assert!(!node_is_new_enough("v22.12.0"));
        assert!(!node_is_new_enough("v20.19.5"));
        assert!(!node_is_new_enough("v18.19.1"));
        assert!(!node_is_new_enough("v9.11.2"));
        // What `program_version` falls back to when node prints nothing.
        assert!(!node_is_new_enough("/usr/bin/node"));
        assert!(!node_is_new_enough(""));
    }

    #[test]
    fn container_and_ci_pin_the_same_mdbook() {
        let pin = format!("MDBOOK_VERSION={MDBOOK_VERSION}");
        let containerfile = include_str!("../../container/Containerfile");
        assert!(containerfile.contains(&pin), "tools/container/Containerfile pins another mdBook");
        let ci = include_str!("../../../.github/workflows/ci.yml").replace(": ", "=");
        assert!(ci.contains(&pin), ".github/workflows/ci.yml pins another mdBook");
    }

    #[test]
    fn the_containers_node_is_new_enough() {
        let containerfile = include_str!("../../container/Containerfile");
        let pin = containerfile
            .lines()
            .find_map(|line| line.strip_prefix("ARG NODE_VERSION="))
            .expect("tools/container/Containerfile pins no Node");
        assert!(
            node_is_new_enough(pin),
            "the container's Node {pin} is older than {}",
            node_minimum()
        );
    }

    #[test]
    fn container_and_ci_pin_the_same_node() {
        let containerfile = include_str!("../../container/Containerfile");
        let pin = containerfile
            .lines()
            .find_map(|line| line.strip_prefix("ARG NODE_VERSION="))
            .expect("tools/container/Containerfile pins no Node");
        for (name, workflow) in [
            ("ci.yml", include_str!("../../../.github/workflows/ci.yml")),
            ("ports.yml", include_str!("../../../.github/workflows/ports.yml")),
        ] {
            assert!(
                workflow.replace(": ", "=").contains(&format!("NODE_VERSION={pin}\n")),
                ".github/workflows/{name} pins another Node than the container's {pin}"
            );
        }
    }

    #[test]
    fn ci_pins_the_same_kani() {
        let ci = include_str!("../../../.github/workflows/ci.yml").replace(": ", "=");
        let pin = format!("KANI_VERSION={KANI_VERSION}");
        assert!(ci.contains(&pin), ".github/workflows/ci.yml pins another Kani");
    }

    #[test]
    fn the_update_matrix_pins_the_same_cargo_fuzz() {
        let matrix =
            include_str!("../../../.github/workflows/update-matrix.yml").replace(": ", "=");
        let pin = format!("CARGO_FUZZ_VERSION={CARGO_FUZZ_VERSION}");
        assert!(
            matrix.contains(&pin),
            ".github/workflows/update-matrix.yml pins another cargo-fuzz"
        );
    }
}
