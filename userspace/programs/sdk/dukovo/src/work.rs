// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app at hand, and the SDK it is built with.
//!
//! An app is a Cargo package with a `bundle.toml` beside its `Cargo.toml`.
//! The one at hand is in the folder the command was typed in or the
//! nearest above it, or the one `--package` names in a workspace. Its
//! `bundle.toml` says which SDK it wants; [`ready`] fetches what is missing
//! of it and makes its toolchain, so that every command that builds starts
//! from the same place.

use std::path::{Path, PathBuf};
use std::process::Command;

use app_build::bundle::{self, Bundle};
use app_build::cargo::{Cargo, Package, Profile};
use app_build::kit::Kit;
use app_build::{Context, Error, Result, toolchain};
use serde_json::Value;

use crate::Env;
use crate::cli::{Command as Typed, Given, flag};
use crate::packages::{self, Part};

/// `dukovo build`.
pub const BUILD: Typed = Typed {
    name: "build",
    group: None,
    operands: "",
    brief: "build it for Dukovo",
    help: "Builds the app for Dukovo and prints where its program is. `run` and `pack`\n\
           do this by themselves.",
    flags: &[flag("release", None, "build what `pack` packs, and not what `run` runs")],
    words: &[],
    run: Some(build),
};

/// The toolchain of an SDK, which rustup knows by its name.
#[derive(Debug)]
pub struct Toolchain {
    /// The SDK's package for Rust.
    pub kit: Kit,
    /// The toolchain's folder.
    pub folder: PathBuf,
    /// Its name, `dukovo-1.1`.
    pub name: String,
    /// This program, which rustc is run through.
    me: PathBuf,
}

/// The toolchain of the SDK `sdk`, after fetching what is missing of the SDK
/// and making it, so that Cargo and an editor work at once.
///
/// # Errors
///
/// If something is missing and cannot be fetched or made.
pub fn toolchain(env: &Env, sdk: &str) -> Result<Toolchain> {
    let me = std::env::current_exe().context(|| "finding this program".to_string())?;
    let folder = packages::need(env, sdk, &[Part::Rust])?;
    let kit = Kit::open(&folder.join(Part::Rust.name()))?;
    let name = toolchain::name(sdk);
    let made = env.home.toolchains().join(&name);
    let rustup = Path::new("rustup");
    if !toolchain::is_made(&kit, &me, &made) {
        let rust = toolchain::folder_of(rustup, &kit.about.rust)?
            .ok_or_else(|| Error::new(format!("Rust {} is not installed", kit.about.rust)))?;
        toolchain::make(&kit, &rust, &me, &made)?;
    }
    if toolchain::folder_of(rustup, &name)?.is_none() {
        toolchain::tell_rustup(rustup, &name, &made)?;
    }
    Ok(Toolchain { kit, folder: made, name, me })
}

/// The app at hand, ready to be built.
#[derive(Debug)]
pub struct Ready {
    /// Its `bundle.toml`.
    pub bundle: Bundle,
    /// The SDK's package for Rust.
    pub kit: Kit,
    /// The folder of its toolchain.
    pub toolchain: PathBuf,
    /// This program, which rustc is run through.
    me: PathBuf,
    /// The app's package.
    pub package: Package,
}

impl Ready {
    /// Cargo for the app.
    #[must_use]
    pub fn cargo(&self) -> Cargo<'_> {
        Cargo {
            kit: &self.kit,
            toolchain: &self.toolchain,
            wrapper: &self.me,
            package: &self.package,
        }
    }
}

fn build(env: &Env, given: &Given) -> Result<()> {
    let ready = ready(env)?;
    let profile = if given.has("release") { Profile::Release } else { Profile::Run };
    let began = std::time::Instant::now();
    let program = ready.cargo().build(profile, &|news| env.say.done("moved", news))?;
    let took = began.elapsed().as_secs_f32();
    env.say.done("built", &format!("{} in {took:.1} s", ready.package.name));
    env.say.lines(&program.display().to_string());
    Ok(())
}

/// The folder of the app at hand.
///
/// # Errors
///
/// If there is none, or several and none is named.
pub fn app_folder(env: &Env) -> Result<PathBuf> {
    if let Some(folder) = env.here.ancestors().find(|folder| folder.join(bundle::FILE).is_file()) {
        return Ok(folder.to_path_buf());
    }
    Err(Error::new(format!("there is no app here: no {} in this folder or above it", bundle::FILE))
        .hint("`dukovo new NAME` writes one, and `dukovo init` makes one of a project you have."))
}

/// The app at hand, with its SDK and toolchain on this computer.
///
/// # Errors
///
/// If something is missing and cannot be fetched, or Cargo cannot read the
/// app.
pub fn ready(env: &Env) -> Result<Ready> {
    let folder = app_folder(env)?;
    let bundle = Bundle::read(&folder)?;
    let Toolchain { kit, folder: made, name, me } = toolchain(env, &bundle.sdk)?;
    let package = package(&name, &folder)?;
    Ok(Ready { bundle, kit, toolchain: made, me, package })
}

/// The package in `folder` as Cargo has it.
fn package(toolchain: &str, folder: &Path) -> Result<Package> {
    let manifest = folder.join("Cargo.toml");
    let mut cmd = Command::new("cargo");
    cmd.args(["metadata", "--no-deps", "--format-version", "1", "--manifest-path"])
        .arg(&manifest)
        .env("RUSTUP_TOOLCHAIN", toolchain);
    let said = cmd.output().context(|| "running cargo".to_string())?;
    if !said.status.success() {
        let why = String::from_utf8_lossy(&said.stderr);
        return Err(Error::new(format!("Cargo cannot read the app:\n{}", why.trim_end())));
    }
    let metadata: Value = serde_json::from_slice(&said.stdout)
        .context(|| "reading what `cargo metadata` wrote".to_string())?;
    package_of(&metadata, &manifest).ok_or_else(|| {
        Error::new(format!("{} has no package with a program", manifest.display()))
            .hint("An app is a package with a `src/main.rs`, or a `[[bin]]` of its own.")
    })
}

/// The package of `manifest` in what `cargo metadata` wrote.
fn package_of(metadata: &Value, manifest: &Path) -> Option<Package> {
    let path = |value: &Value| value.as_str().map(PathBuf::from);
    let package =
        metadata.get("packages")?.as_array()?.iter().find(|package| {
            package.get("manifest_path").and_then(path).as_deref() == Some(manifest)
        })?;
    let name = package.get("name")?.as_str()?.to_string();
    let programs: Vec<&str> = package
        .get("targets")?
        .as_array()?
        .iter()
        .filter(|target| {
            let kinds = target.get("kind").and_then(Value::as_array);
            kinds.is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
        })
        .filter_map(|target| target.get("name")?.as_str())
        .collect();
    let named = package.get("default_run").and_then(Value::as_str);
    let program = named.or_else(|| programs.iter().copied().find(|program| *program == name));
    Some(Package {
        manifest: manifest.to_path_buf(),
        program: program.or_else(|| programs.first().copied())?.to_string(),
        name,
        workspace: path(metadata.get("workspace_root")?)?,
        target: path(metadata.get("target_directory")?)?,
    })
}
