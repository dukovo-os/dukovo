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
use app_build::cargo::{MAPS, SDK};
use app_build::identity::{Maps, OUT_DIR_NAME};

/// The oldest Clang that knows what the SDK's headers and libraries were
/// built with.
pub const OLDEST: u32 = 20;

/// Names Clang goes by, the plainest first, then where Homebrew keeps the one
/// it does not put on the path.
const NAMES: [&str; 6] = [
    "clang",
    "clang-22",
    "clang-21",
    "clang-20",
    "/opt/homebrew/opt/llvm/bin/clang",
    "/usr/local/opt/llvm/bin/clang",
];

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
            .args(names(&headers, &|name| std::env::var(name).ok()))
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
        // Which Clang it was is not written into the program.
        "-fno-ident",
        "-isystem",
    ]
    .map(OsString::from)
    .to_vec();
    flags.push(headers.into());
    flags
}

/// What makes Clang write the folders that are not the same on another
/// computer under the names rustc writes them under: those of the build,
/// which `variable` gives, the headers', and the one a build script writes
/// into, whose name Cargo makes of where the project is.
fn names(headers: &Path, variable: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let build = variable(MAPS).map_or_default(|maps| Maps::decode(&maps));
    let mut named = vec![(headers.display().to_string(), format!("{SDK}/include"))];
    if let Some(out) = variable("OUT_DIR") {
        let package = variable("CARGO_PKG_NAME").unwrap_or_default();
        named.push((out, format!("{OUT_DIR_NAME}/{package}")));
    }
    build.and(named).flags("-ffile-prefix-map")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_of_this_computer_is_written_into_c_code_under_its_name() {
        let maps = Maps::new([
            ("/home/alex/app/target/dukovo".to_string(), "/app-target".to_string()),
            ("/home/alex/.cargo".to_string(), "/cargo".to_string()),
        ]);
        let out = "/home/alex/app/target/dukovo/cargo/build/sqlite-0a1b/out";
        let variable = |name: &str| match name {
            MAPS => Some(maps.encode()),
            "OUT_DIR" => Some(out.to_string()),
            "CARGO_PKG_NAME" => Some("sqlite".to_string()),
            _ => None,
        };
        let flags = names(Path::new("/t/include"), &variable);
        // Clang takes the last that matches, so the build script's own folder
        // stands after the one it is in.
        assert_eq!(
            flags,
            [
                "-ffile-prefix-map=/t/include=/dukovo-sdk/include".to_string(),
                "-ffile-prefix-map=/home/alex/.cargo=/cargo".to_string(),
                "-ffile-prefix-map=/home/alex/app/target/dukovo=/app-target".to_string(),
                format!("-ffile-prefix-map={out}=/dukovo-out/sqlite"),
            ]
        );
        let alone = names(Path::new("/t/include"), &|_| None);
        assert_eq!(alone.len(), 1, "it compiles outside a build too");
    }

    #[test]
    fn a_clang_that_is_new_enough_is_taken_before_an_older_one_with_a_plainer_name() {
        let version = |name: &Path| match name.to_str() {
            Some("clang") => Some(18),
            Some("clang-21") => Some(21),
            _ => None,
        };
        assert_eq!(search(None, &version), Ok(("clang-21".into(), 21)));
        assert_eq!(search(Some("clang".into()), &version), Err(Some(18)));
        assert_eq!(search(None, &|_| None), Err(None));
    }
}
