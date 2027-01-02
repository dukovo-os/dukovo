// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob test unit` on Dukovo itself (ADR 1445). The machine that runs the
//! tests is there the system that the programs are for, so the tests are
//! built as the image's programs are: by the ports' Cargo, with the crates
//! that know Dukovo and the libraries of the image, which a Linux machine
//! has from its packages. Left out is what needs another system: the tests
//! of the filesystems, which Linux's programs make and check disks for, the
//! tools that are programs for Linux, and DukUI's windows of the developer's
//! own desktop.

use std::path::Path;
use std::process::Command;

use super::KERNEL_LIBRARIES;
use crate::process::{self, step};
use crate::{Ctx, Result, bail, boot, kernel, patched, ports, rustc_wrapper, userspace};

/// The kernel libraries whose tests have Linux's programs make the disks
/// they read and check the ones they wrote.
const CHECKED_BY_LINUX: &[&str] = &[
    "radix-bitlocker",
    "radix-btrfs",
    "radix-exfat",
    "radix-ext4",
    "radix-fat",
    "radix-iso9660",
    "radix-ntfs",
    "radix-udf",
];

/// The tools beside `ob` that are programs for Linux, which `ob bench`, the
/// lab and the comparison of toolkits start on a Linux machine.
const LINUX_TOOLS: &[&str] = &["lab-writer", "linux-bench", "twin-drive"];

/// The programs that are for the developer's own computer, which DukUI does
/// not build for Dukovo.
const NOT_FOR_DUKOVO: &[&str] = &["dukui-examples"];

/// The features of DukUI's previews there.
const PREVIEW_FEATURES: &[&str] = &["preview", "window"];

/// What the tests of the kernel's and the boot libraries are built with of
/// debug information, as the programs' are by their workspace: what a
/// backtrace names lines with. The rest is for a debugger, which Dukovo has
/// none of, and would take many gigabytes of the disk.
const DEBUG: (&str, &str) = ("CARGO_PROFILE_DEV_DEBUG", "line-tables-only");

/// Runs the unit tests that Dukovo can run of its own build, the ports
/// built first if they changed. A test that fails keeps none of the others
/// from running: all of them take hours there.
///
/// # Errors
///
/// If something does not build, or a test fails.
pub fn unit_tests(ctx: &Ctx) -> Result<()> {
    let ports = ports::build_all(ctx, &[])?;
    let toolchain = &ports.toolchain;
    let mut failures = Failures::default();

    step("Running the script tests of the web console's pages");
    failures.note(userspace::test_admin_scripts(ctx));

    step(&format!("Running unit tests for the build tool, without {}", LINUX_TOOLS.join(", ")));
    let mut cmd = process::cargo(ctx);
    // The crates that the wrapper changed before it built ob.
    cmd.args(["test", "--no-fail-fast", "--workspace", "--config"]);
    cmd.arg(ctx.target.join("on-dukovo/cargo.toml"));
    for tool in LINUX_TOOLS {
        cmd.args(["--exclude", tool]);
    }
    failures.note(process::run(ctx, &mut cmd));

    step(&format!(
        "Running unit tests for the kernel libraries, without {}: they need Linux's programs",
        CHECKED_BY_LINUX.join(", ")
    ));
    patched::ensure(ctx, &patched::KERNEL)?;
    let mut cmd = cargo(ctx, toolchain, "kernel")?;
    kernel::name_clang(&mut cmd);
    for library in KERNEL_LIBRARIES.iter().filter(|library| !CHECKED_BY_LINUX.contains(library)) {
        cmd.args(["-p", library]);
    }
    failures.note(process::run(ctx, &mut cmd));

    step("Running unit tests for the boot libraries");
    let commands = [cargo(ctx, toolchain, "boot")?, cargo(ctx, toolchain, "boot")?];
    for mut cmd in boot::tests_with(ctx, commands) {
        failures.note(process::run(ctx, &mut cmd));
    }

    step(&format!(
        "Running unit tests for the programs on Rust's standard library, without {}",
        [NOT_FOR_DUKOVO, userspace::HOST_TESTED_APART].concat().join(", ")
    ));
    let mut packages = userspace::HOST_TESTED.to_vec();
    packages.retain(|name| !NOT_FOR_DUKOVO.contains(name));
    let mut cmd = userspace::host_cargo_of(ctx, "test", &packages)?;
    failures.note(process::run(ctx, cmd.arg("--no-fail-fast")));
    for (package, features) in features() {
        step(&format!("Running {package}'s unit tests with the features {features}"));
        let mut cmd = userspace::host_cargo_of(ctx, "test", &[package])?;
        cmd.args(["--no-fail-fast", "--features", &features]);
        failures.note(process::run(ctx, &mut cmd));
    }
    failures.end()
}

/// The suites that failed, each as the error that it ended with.
#[derive(Default)]
struct Failures(Vec<String>);

impl Failures {
    /// Notes how a suite ended, and shows at once why one failed.
    fn note(&mut self, ended: Result<()>) {
        if let Err(why) = ended {
            eprintln!("ob: {why}");
            self.0.push(why.to_string());
        }
    }

    /// How the run ended: with all that failed, once more.
    fn end(self) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        bail!("unit tests failed:\n{}", self.0.join("\n"))
    }
}

/// [`userspace::TEST_FEATURES`] without those of the previews.
fn features() -> Vec<(&'static str, String)> {
    let without = |features: &'static str| {
        let kept: Vec<&str> =
            features.split(',').filter(|feature| !PREVIEW_FEATURES.contains(feature)).collect();
        kept.join(",")
    };
    let all = userspace::TEST_FEATURES.iter().map(|&(package, list)| (package, without(list)));
    all.filter(|(_, features)| !features.is_empty()).collect()
}

/// The ports' Cargo, testing the workspace in the folder `workspace` of the
/// tree. It has a `Cargo.lock` of its own beside what it builds, which
/// names the crates that know Dukovo, so that the tree's stays as it is.
fn cargo(ctx: &Ctx, toolchain: &ports::Toolchain, workspace: &str) -> Result<Command> {
    let target = ctx.target.join("on-dukovo").join(workspace);
    let (tree, own) = (ctx.root.join(workspace).join("Cargo.lock"), target.join("Cargo.lock"));
    process::create_dir(&target)?;
    if changed(&own).is_none_or(|own| changed(&tree).is_some_and(|tree| tree >= own)) {
        process::copy(&tree, &own)?;
    }
    let mut cmd = Command::new(toolchain.cargo());
    cmd.current_dir(&ctx.root)
        .args([
            "test",
            "--no-fail-fast",
            "--manifest-path",
            &format!("{workspace}/Cargo.toml"),
            "--config",
        ])
        .arg(format!(r#"resolver.lockfile-path="{}""#, own.display()))
        .env("CARGO_TARGET_DIR", &target)
        .env(DEBUG.0, DEBUG.1);
    rustc_wrapper::configure(ctx, &mut cmd);
    Ok(cmd)
}

/// When `path` was last changed, if it is there.
fn changed(path: &Path) -> Option<std::time::SystemTime> {
    path.metadata().and_then(|meta| meta.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    #[test]
    fn a_run_goes_on_after_a_failure_and_ends_with_all_of_them() {
        let mut failures = Failures::default();
        failures.note(Ok(()));
        assert!(Failures::default().end().is_ok());
        failures.note(Err(Error::new("one failed")));
        failures.note(Ok(()));
        failures.note(Err(Error::new("another failed")));
        let why = failures.end().unwrap_err().to_string();
        assert_eq!(why, "unit tests failed:\none failed\nanother failed");
    }

    /// Every tool that calls Linux through `sysapi` is left out by its name,
    /// and no other.
    #[test]
    fn the_tools_for_linux_are_those_that_call_it() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |folder: &str| -> toml::Table {
            std::fs::read_to_string(root.join(folder).join("Cargo.toml")).unwrap().parse().unwrap()
        };
        let workspace = read(".");
        let members = workspace["workspace"]["members"].as_array().unwrap();
        let tools = members.iter().map(|member| read(member.as_str().unwrap()));
        let mut linux: Vec<String> = tools
            .filter(|tool| tool.get("dependencies").is_some_and(|all| all.get("sysapi").is_some()))
            .map(|tool| tool["package"]["name"].as_str().unwrap().to_owned())
            .collect();
        linux.sort();
        assert_eq!(linux, LINUX_TOOLS);
    }

    /// A library or program that is no longer tested, or has another name,
    /// must not stay in the lists of what is left out.
    #[test]
    fn what_is_left_out_is_tested_on_linux() {
        for library in CHECKED_BY_LINUX {
            assert!(KERNEL_LIBRARIES.contains(library), "{library}");
        }
        for program in NOT_FOR_DUKOVO {
            assert!(userspace::HOST_TESTED.contains(program), "{program}");
        }
        assert!(
            features()
                .iter()
                .any(|(package, list)| *package == "dukui" && list.contains("testing"))
        );
        assert!(features().iter().all(|(package, _)| *package != "dukui-host"));
    }
}
