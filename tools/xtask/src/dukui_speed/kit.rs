// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The programs the speed of DukUI's apps is measured with, built and laid
//! out as `dukui-speed` expects them beside itself: the window server with
//! test input, the apps as they ship, and the apps of the measuring build.
//!
//! The two sorts of apps are built apart, each in a folder of its own:
//! Cargo gives every program of one build the same features, and an app
//! that ships must not have the measuring's.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::test::fat_tool;
use crate::{Context, Ctx, Result, process, shared_dukui, userspace};

/// Below the tree's build folder: where each sort of program is built. The
/// window server's is the one the DukUI boot tests build theirs in.
const SHIPPED_TARGET: &str = "programs-test-input";
const MEASURED_TARGET: &str = "programs-measured";

/// The package of the program that measures, and of its apps.
const PACKAGE: &str = "dukui-speed";

/// The programs of the system that some rows have, in both sorts: Atlas with
/// the docd and the findd it works with, and the desktop. They have the parts of DukUI that
/// only a desktop uses, so they are built after the apps, which are not to
/// carry them. The two that show windows share DukUI, as the system's do, and
/// the apps have it in themselves, as a person's do (ADR 1360).
const OF_THE_DESKTOP: [&str; 4] = ["speed-atlas", "speed-desktop", "speed-docd", "speed-findd"];
const SHARE_DUKUI: [&str; 2] = ["speed-atlas", "speed-desktop"];
const THEIR_FEATURES: &str = "dukui-speed/atlas,dukui-speed/desktop";
const MEASURE: &str = "dukui-speed/measure";

/// The apps, in both sorts.
const APPS: [&str; 10] = [
    "speed-canvas",
    "speed-clock",
    "speed-counter",
    "speed-editor",
    "speed-game",
    "speed-motion",
    "speed-notes",
    "speed-pictures",
    "speed-redraw",
    "speed-window",
];

/// The folders the program finds its apps in.
const SHIPPED: &str = "shipped";
const MEASURED: &str = "measured";

/// The system's services that run beside the desktop: those it takes to show
/// windows, start apps and hear a person. The others would be counted in the
/// machine's time of every row, some of them looking for a network the
/// machine does not have.
const SERVICES: [&str; 6] =
    ["authd.toml", "bundled.toml", "consoled.toml", "inputd.toml", "notifyd.toml", "sessiond.toml"];

/// Where the system's services are described, in the tree.
const SERVICES_FROM: &str = "userspace/defaults/spark/services";

/// The folder of the services in the layout.
pub const SERVICES_FOLDER: &str = "services";

/// Builds the programs and lays them out anew in `dir`, with the services
/// that run beside them.
///
/// # Errors
///
/// If a program does not build, or a file cannot be copied.
pub fn lay_out(ctx: &Ctx, dir: &Path) -> Result<()> {
    let apps = ["-p", "windowd", "-p", PACKAGE];
    let shipped = build(ctx, SHIPPED_TARGET, &apps, "windowd/test-input", false)?;
    build(ctx, SHIPPED_TARGET, &bins(&OF_THE_DESKTOP), THEIR_FEATURES, false)?;
    build(ctx, SHIPPED_TARGET, &bins(&SHARE_DUKUI), THEIR_FEATURES, true)?;
    let measured = build(ctx, MEASURED_TARGET, &["-p", PACKAGE], MEASURE, false)?;
    build(ctx, MEASURED_TARGET, &bins(&SHARE_DUKUI), MEASURE, true)?;
    if dir.exists() {
        std::fs::remove_dir_all(dir).context(|| format!("removing {}", dir.display()))?;
    }
    for folder in [SHIPPED, MEASURED, SERVICES_FOLDER] {
        let folder = dir.join(folder);
        std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
    }
    copy(&shipped.join("windowd"), &dir.join("windowd"))?;
    copy(&measured.join(PACKAGE), &dir.join(PACKAGE))?;
    for app in APPS.into_iter().chain(OF_THE_DESKTOP) {
        copy(&shipped.join(app), &dir.join(SHIPPED).join(app))?;
        copy(&measured.join(app), &dir.join(MEASURED).join(app))?;
    }
    // Each folder's programs load the library that was built with them.
    let library = shared_dukui::FILE;
    copy(&shipped.join(library), &dir.join(SHIPPED).join(library))?;
    copy(&measured.join(library), &dir.join(MEASURED).join(library))?;
    let services = ctx.root.join(SERVICES_FROM);
    for service in SERVICES {
        copy(&services.join(service), &dir.join(SERVICES_FOLDER).join(service))?;
    }
    Ok(())
}

/// Cargo's words for `programs` of the package.
fn bins<'a>(programs: &[&'a str]) -> Vec<&'a str> {
    let mut words = vec!["-p", PACKAGE];
    words.extend(programs.iter().flat_map(|program| ["--bin", program]));
    words
}

/// Builds the programs that cargo's words `which` name for Radix with
/// `features` in the folder `target` of the tree's build folder, to load
/// DukUI's library from beside them if they `share` it. Returns where they
/// are.
fn build(ctx: &Ctx, target: &str, which: &[&str], features: &str, share: bool) -> Result<PathBuf> {
    let toolchain = crate::ports::find_toolchain(ctx)?;
    let target = ctx.target.join(target);
    userspace::forget_stale_programs_in(ctx, &toolchain, &target)?;
    let mut cmd = userspace::std_cargo(ctx, "build", &toolchain)?;
    if share {
        shared_dukui::beside(&mut cmd, PACKAGE);
    }
    cmd.env("CARGO_TARGET_DIR", &target).args(["--release", "--features", features]).args(which);
    process::run(ctx, &mut cmd)?;
    Ok(target.join(userspace::STD_TARGET_NAME).join("release"))
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    std::fs::copy(from, to)
        .map(drop)
        .context(|| format!("copying {} to {}", from.display(), to.display()))
}

/// Makes `image` a disk with one FAT32 filesystem that holds what the
/// folder `dir` does.
///
/// # Errors
///
/// If a tool of dosfstools or mtools fails.
pub fn disk(ctx: &Ctx, dir: &Path, image: &Path) -> Result<()> {
    if image.exists() {
        std::fs::remove_file(image).context(|| format!("removing {}", image.display()))?;
    }
    let mut mkfs = Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", "SPEED", "-i", "4f525448", "-C"]).arg(image);
    process::run(ctx, mkfs.arg(disk_kib(dir)?.to_string()))?;
    let mut mcopy = Command::new("mcopy");
    mcopy.args(["-s", "-i"]).arg(image);
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .and_then(|entries| entries.map(|entry| entry.map(|entry| entry.path())).collect())
        .context(|| format!("reading {}", dir.display()))?;
    entries.sort();
    process::run(ctx, mcopy.args(entries).arg("::/"))
}

/// The size of a disk for the files of the folder `dir`: a twentieth more
/// than they are, and 64 MiB, for what the filesystem keeps of its own.
fn disk_kib(dir: &Path) -> Result<u64> {
    Ok(bytes(dir).context(|| format!("reading {}", dir.display()))? / 1024 * 21 / 20 + 64 * 1024)
}

/// The bytes of the files in the folder `dir` and in the folders in it.
fn bytes(dir: &Path) -> std::io::Result<u64> {
    let mut sum = 0;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        sum += if meta.is_dir() { bytes(&entry.path())? } else { meta.len() };
    }
    Ok(sum)
}
