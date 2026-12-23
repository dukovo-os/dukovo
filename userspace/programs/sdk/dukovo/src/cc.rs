// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The C compiler for Dukovo, for C code inside a Rust app.
//!
//! A crate that holds C is built by its own build script, which asks for a
//! compiler by the target's name. It finds this program in the SDK's
//! toolchain and starts it as it would start Clang. What it starts is the
//! developer's own Clang, with the target's description and the C library's
//! headers from the SDK in front of the crate's arguments.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use app_build::TARGET;

/// The oldest Clang that knows what the SDK's headers and libraries were
/// built with.
pub const OLDEST: u32 = 20;

/// Names Clang goes by, the plainest first.
const NAMES: [&str; 4] = ["clang", "clang-22", "clang-21", "clang-20"];

/// The variable that names another Clang.
pub const OTHER: &str = "DUKOVO_CLANG";

/// Compiles as `arguments` say, for Dukovo.
pub fn run(arguments: &[OsString]) -> ExitCode {
    let compile = || -> Result<ExitCode, String> {
        let me = std::env::current_exe().map_err(|why| format!("finding the SDK: {why}"))?;
        let toolchain = me.parent().and_then(Path::parent).unwrap_or(Path::new(""));
        let clang = find()?;
        let headers = toolchain.join("lib").join("rustlib").join(TARGET).join("include");
        let status = Command::new(&clang)
            .args(flags(&headers))
            .args(arguments.iter().filter(|argument| !names_a_target(argument)))
            .status()
            .map_err(|why| format!("running {}: {why}", clang.display()))?;
        let code = status.code().and_then(|code| u8::try_from(code).ok());
        Ok(code.map_or(ExitCode::FAILURE, ExitCode::from))
    };
    compile().unwrap_or_else(|why| {
        eprintln!("dukovo: compiling C for Dukovo: {why}");
        ExitCode::FAILURE
    })
}

/// What makes Clang compile for Dukovo: the processor and the format it
/// has in common with Linux, and in the place of Linux's own headers and
/// macros Dukovo's.
fn flags(headers: &Path) -> Vec<OsString> {
    let mut flags: Vec<OsString> = [
        "--target=x86_64-unknown-linux-musl",
        "-nostdlibinc",
        "-U__linux__",
        "-U__linux",
        "-Ulinux",
        "-U__gnu_linux__",
        "-D__radix__",
        "-D__dukovo__",
        "-fPIE",
        "-ffunction-sections",
        "-fdata-sections",
        "-isystem",
    ]
    .map(OsString::from)
    .to_vec();
    flags.push(headers.into());
    flags
}

/// Whether `argument` names a target: Rust's name of Dukovo's, which Clang
/// does not know.
fn names_a_target(argument: &OsStr) -> bool {
    argument.as_encoded_bytes().starts_with(b"--target=")
}

/// The first Clang that is new enough.
fn find() -> Result<PathBuf, String> {
    search(std::env::var_os(OTHER), &version).map(|(name, _)| name).map_err(|old| match old {
        Some(version) => {
            format!("Clang {version} is too old, and {OLDEST} or later is needed")
        }
        None => format!(
            "the app has C code in it, which needs Clang {OLDEST} or later, and there is none: \
             `dukovo doctor` says how to install it"
        ),
    })
}

/// The first Clang that is new enough, with its version: the one
/// `DUKOVO_CLANG` names as `other`, or else one by its usual names.
/// `version` gives the version of the Clang of a name.
///
/// # Errors
///
/// The version of a Clang that is too old, if there is one.
pub fn search(
    other: Option<OsString>,
    version: &dyn Fn(&Path) -> Option<u32>,
) -> Result<(PathBuf, u32), Option<u32>> {
    let names: Vec<PathBuf> = match other.filter(|name| !name.is_empty()) {
        Some(name) => vec![name.into()],
        None => NAMES.iter().map(PathBuf::from).collect(),
    };
    let mut old = None;
    for name in names {
        match version(&name) {
            Some(version) if version >= OLDEST => return Ok((name, version)),
            Some(version) => old = Some(version),
            None => {}
        }
    }
    Err(old)
}

/// The first number of the version of the Clang `name`.
fn version(name: &Path) -> Option<u32> {
    let said = Command::new(name).arg("-dumpversion").output().ok()?;
    major(&String::from_utf8_lossy(&said.stdout))
}

/// The first number of what `clang -dumpversion` writes.
#[must_use]
pub fn major(version: &str) -> Option<u32> {
    version.trim().split('.').next()?.parse().ok()
}
