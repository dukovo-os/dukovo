// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cargo as an SDK runs it, for Dukovo and for the developer's own
//! computer (ADR 1241).
//!
//! A developer's `Cargo.toml` says nothing of Dukovo's: `--config`
//! arguments give Cargo the changed crates, the target's flags and the
//! profile that `dukovo run` builds with. A build for Dukovo has a lock and
//! a folder of its own, `target/dukovo/`, so that the app's own lock names
//! the crates crates.io has ([`crate::patches`]) and an editor at work does
//! not wait for it.
//!
//! What a build writes is the same whichever computer it runs on and
//! wherever the project is: rustc runs through `dukovo` itself, which names
//! crates by what they are ([`crate::identity`]), and every folder that is
//! not the same on another computer is written under a name.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::error::{make_folder, not_run};
use crate::identity::Maps;
use crate::kit::{self, Kit};
use crate::patches::{self, Patch};
use crate::toolchain::{self, compiler_name};
use crate::{Context, Error, Result, TARGET};

/// The variable that makes `dukovo` run rustc for Cargo, and holds the
/// [`Maps`] of the build.
pub const MAPS: &str = "DUKOVO_RUSTC_MAPS";
/// The wrapper Cargo would have run rustc through otherwise.
pub const NEXT: &str = "DUKOVO_RUSTC_NEXT_WRAPPER";

/// What the project's folder is called in what a build writes.
pub const APP: &str = "/app";
/// What the SDK's package is called there.
pub const SDK: &str = "/dukovo-sdk";
/// What Cargo's home, with the crates it fetched, is called there.
const CARGO_HOME: &str = "/cargo";
/// What a build folder outside the project is called there.
const BUILD: &str = "/app-target";

/// The variables that would change what a build writes, or say otherwise
/// than what it is given here.
const NOT_THE_CALLERS: [&str; 9] = [
    "CARGO_BUILD_RUSTFLAGS",
    "CARGO_BUILD_TARGET",
    "CARGO_ENCODED_RUSTFLAGS",
    "CARGO_TARGET_DIR",
    "CARGO_TARGET_X86_64_UNKNOWN_RADIX_LINKER",
    "CARGO_TARGET_X86_64_UNKNOWN_RADIX_RUSTFLAGS",
    "RUSTC",
    "RUSTC_BOOTSTRAP",
    "RUSTFLAGS",
];

/// A package of the developer's, where Cargo finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    /// Its `Cargo.toml`.
    pub manifest: PathBuf,
    /// Its name.
    pub name: String,
    /// The program of it that is the app's.
    pub program: String,
    /// The folder of its workspace, its own when it is in none.
    pub workspace: PathBuf,
    /// Where its workspace's builds go.
    pub target: PathBuf,
}

/// What a build is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// Trying the app: built again quickly, with the lines of its code
    /// and the checks of a debug build.
    Run,
    /// A version for others: the project's own release profile.
    Release,
}

impl Profile {
    /// The name of Cargo's profile, and of its folder.
    const fn name(self) -> &'static str {
        match self {
            Profile::Run => "dukovo-run",
            Profile::Release => "release",
        }
    }

    /// The profile's settings, which stand before the project's own.
    fn settings(self) -> &'static [&'static str] {
        match self {
            Profile::Run => &[
                "inherits=\"release\"",
                "opt-level=1",
                "debug=\"line-tables-only\"",
                "strip=\"none\"",
                "debug-assertions=true",
                "overflow-checks=true",
                "lto=\"off\"",
                "codegen-units=256",
                "incremental=true",
                "package.\"*\".opt-level=3",
                "package.\"*\".debug-assertions=false",
            ],
            Profile::Release => &[],
        }
    }
}

/// An SDK's Cargo for one package.
#[derive(Clone, Copy, Debug)]
pub struct Cargo<'a> {
    /// The SDK's package.
    pub kit: &'a Kit,
    /// The SDK's toolchain ([`crate::toolchain::make`]).
    pub toolchain: &'a Path,
    /// This program, which rustc is run through.
    pub wrapper: &'a Path,
    /// What is built.
    pub package: &'a Package,
}

impl Cargo<'_> {
    /// Cargo for the developer's own computer, as the app's tests need it:
    /// `subcommand` on the app's package, given DukUI.
    #[must_use]
    pub fn host(&self, subcommand: &str) -> Command {
        let mut given = self.kit.given();
        // Before the first build the app has no lock to say which it needs.
        if let Ok(lock) = std::fs::read_to_string(self.package.workspace.join(kit::LOCK)) {
            given = patches::reached(&given, &lock, &self.package.name).unwrap_or(given);
        }
        let mut cmd = self.plain(subcommand);
        cmd.args(patches::configs(&given));
        cmd
    }

    /// Builds the app's program for Dukovo and gives its file. `say` is
    /// told of each crate that is moved to the version Dukovo changes.
    ///
    /// # Errors
    ///
    /// If the app's crates cannot be settled, or it does not build. Cargo
    /// has then said why.
    pub fn build(&self, profile: Profile, say: &dyn Fn(&str)) -> Result<PathBuf> {
        let (used, lock) = self.settle(say)?;
        let mut cmd = self.radix("build", profile, &used, &lock);
        cmd.args(["--bin", &self.package.program]);
        let status = cmd
            .stdin(Stdio::null())
            .status()
            .map_err(|err| not_run("cargo", &err).hint("Rust comes from https://rustup.rs"))?;
        if !status.success() {
            return Err(Error::new(format!("{} does not build for Dukovo", self.package.name)));
        }
        let program = &self.package.program;
        Ok(self.cargo_folder().join(TARGET).join(profile.name()).join(program))
    }

    /// Builds the app's test programs for Dukovo, as `cargo test` makes
    /// them, and gives their files. `say` is as for [`Self::build`].
    ///
    /// # Errors
    ///
    /// As for [`Self::build`].
    pub fn test_programs(&self, profile: Profile, say: &dyn Fn(&str)) -> Result<Vec<PathBuf>> {
        let (used, lock) = self.settle(say)?;
        let mut cmd = self.radix("test", profile, &used, &lock);
        cmd.args(["--no-run", "--message-format", "json-render-diagnostics"]);
        let built = cmd
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .output()
            .map_err(|err| not_run("cargo", &err).hint("Rust comes from https://rustup.rs"))?;
        if !built.status.success() {
            return Err(Error::new(format!(
                "the tests of {} do not build for Dukovo",
                self.package.name
            )));
        }
        Ok(test_programs_of(&String::from_utf8_lossy(&built.stdout)))
    }

    /// Settles which crates the app takes and writes the lock of its builds
    /// for Dukovo. Gives the changed crates that are used, and that lock.
    fn settle(&self, say: &dyn Fn(&str)) -> Result<(Vec<Patch>, PathBuf)> {
        let lock = self.package.workspace.join(kit::LOCK);
        if !lock.exists() {
            // Cargo keeps the entries the app uses, adds its own and drops
            // the rest.
            let ours = self.kit.folder.join(kit::LOCK);
            std::fs::copy(&ours, &lock).context(|| format!("writing {}", lock.display()))?;
        }
        let mut all = self.kit.given();
        let given = patches::configs(&all);
        all.extend(self.kit.changed());
        let used = patches::settle(&lock, &self.package.name, &all, say, |subcommand| {
            let mut cmd = self.plain(subcommand);
            cmd.args(&given);
            cmd
        })?;
        let folder = self.folder();
        make_folder(&folder)?;
        let own_lock = folder.join(kit::LOCK);
        std::fs::copy(&lock, &own_lock).context(|| format!("writing {}", own_lock.display()))?;
        Ok((used, own_lock))
    }

    /// Where the builds for Dukovo and what `dukovo` makes of them go.
    #[must_use]
    pub fn folder(&self) -> PathBuf {
        self.package.target.join("dukovo")
    }

    /// Cargo's own part of [`Self::folder`].
    fn cargo_folder(&self) -> PathBuf {
        self.folder().join("cargo")
    }

    /// Cargo for Dukovo's target, given the crates `used`, with the lock
    /// `lock`.
    fn radix(&self, subcommand: &str, profile: Profile, used: &[Patch], lock: &Path) -> Command {
        let mut cmd = self.plain(subcommand);
        cmd.args(["--target", TARGET, "--profile", profile.name()])
            .arg("--target-dir")
            .arg(self.cargo_folder());
        let mut config = |line: String| {
            cmd.arg("--config").arg(line);
        };
        for setting in profile.settings() {
            config(format!("profile.{}.{setting}", profile.name()));
        }
        config(format!("resolver.lockfile-path={:?}", lock.display().to_string()));
        config(format!("target.{TARGET}.rustflags={:?}", self.flags()));
        cmd.args(patches::configs(used));
        let compiler = self.toolchain.join("bin").join(compiler_name());
        let variable = TARGET.replace('-', "_");
        cmd.env(format!("CC_{variable}"), compiler);
        cmd
    }

    /// Cargo with the SDK's toolchain on the app's package, and rustc run
    /// through this program.
    fn plain(&self, subcommand: &str) -> Command {
        let mut cmd = Command::new("cargo");
        cmd.arg(subcommand).arg("--manifest-path").arg(&self.package.manifest);
        if let Some(next) = std::env::var_os("RUSTC_WRAPPER").filter(|next| !next.is_empty()) {
            cmd.env(NEXT, next);
        }
        for variable in NOT_THE_CALLERS {
            cmd.env_remove(variable);
        }
        cmd.env("RUSTUP_TOOLCHAIN", toolchain::name(&self.kit.about.sdk))
            .env("RUSTC_WRAPPER", self.wrapper)
            .env(MAPS, self.maps().encode());
        cmd
    }

    /// rustc's flags for Dukovo's target. rustc takes a target that is not
    /// its own only among unstable options. A crate that names the C
    /// library itself finds it in the target's folder.
    fn flags(&self) -> Vec<String> {
        let libraries = self.toolchain.join("lib").join("rustlib").join(TARGET).join("lib");
        let mut flags =
            vec!["-Zunstable-options".to_string(), format!("-Lnative={}", libraries.display())];
        flags.extend(self.maps().flags());
        flags
    }

    /// The folders that are not the same on another computer, by name.
    fn maps(&self) -> Maps {
        let mut named = vec![
            (self.package.workspace.clone(), APP),
            (self.kit.folder.clone(), SDK),
            (self.folder(), BUILD),
        ];
        if let Some(home) = cargo_home() {
            named.push((home, CARGO_HOME));
        }
        // Cargo names a folder that is reached through a link by either
        // path.
        let real = |folder: &Path| folder.canonicalize().ok();
        let also: Vec<(PathBuf, &str)> = named
            .iter()
            .filter_map(|(folder, name)| {
                real(folder).filter(|real| real != folder).map(|r| (r, *name))
            })
            .collect();
        Maps::new(
            named
                .into_iter()
                .chain(also)
                .map(|(folder, name)| (folder.display().to_string(), name.to_string())),
        )
    }
}

/// The test programs among the messages `cargo` wrote as it built them.
fn test_programs_of(messages: &str) -> Vec<PathBuf> {
    messages
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| {
            message["reason"] == "compiler-artifact" && message["profile"]["test"] == true
        })
        .filter_map(|message| message["executable"].as_str().map(PathBuf::from))
        .collect()
}

/// Cargo's home: `$CARGO_HOME`, or `.cargo` in the home folder.
fn cargo_home() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".cargo")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_programs_of_tests_are_taken_from_what_cargo_built() {
        let artifact = |test: bool, executable: &str| {
            format!(
                "{{\"reason\":\"compiler-artifact\",\"profile\":{{\"test\":{test}}},\
                 \"executable\":{executable}}}"
            )
        };
        let messages = [
            artifact(false, "\"/t/notes\""),
            artifact(true, "null"),
            artifact(true, "\"/t/deps/notes-1f\""),
            "{\"reason\":\"build-finished\",\"success\":true}".to_string(),
            "not JSON".to_string(),
        ];
        let found = test_programs_of(&messages.join("\n"));
        assert_eq!(found, [PathBuf::from("/t/deps/notes-1f")]);
    }
}
