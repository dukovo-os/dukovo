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
use toml_edit::DocumentMut;

use crate::Env;
use crate::cli::{Command as Typed, Given, flag, nearest};
use crate::outside;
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
    let me = packages::program().context(|| "finding this program".to_string())?;
    let folder = packages::need(env, sdk, &[Part::Rust])?;
    let kit = Kit::open(&folder.join(Part::Rust.name()))?;
    let made = packages::make_toolchain(env, Path::new("rustup"), &kit, &me)?;
    Ok(Toolchain { kit, folder: made, name: toolchain::name(sdk), me })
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

    /// The app, to follow its files.
    #[must_use]
    pub fn followed(&self) -> app_watch::Project {
        app_watch::Project {
            folder: self.package.manifest.parent().unwrap_or(&self.package.workspace).to_path_buf(),
            kit: self.kit.clone(),
            toolchain: self.toolchain.clone(),
            wrapper: self.me.clone(),
            package: self.package.clone(),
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
    let above = env.here.ancestors().find(|folder| folder.join(bundle::FILE).is_file());
    if env.package.is_none()
        && let Some(folder) = above
    {
        return Ok(folder.to_path_buf());
    }
    let workspace = outside::workspace_of(&env.here);
    let root = workspace.as_deref().or(above);
    let mut apps = root.map_or_default(apps_below);
    let names = apps.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ");
    if let Some(name) = &env.package {
        if let Some(at) = apps.iter().position(|(known, _)| known == name) {
            return Ok(apps.swap_remove(at).1);
        }
        let error = Error::new(format!("there is no app `{name}` here"));
        if !apps.is_empty() {
            let near = nearest(name, apps.iter().map(|(known, _)| known.as_str()));
            let near = near.map_or_default(|near| format!("Is it `{near}`? "));
            return Err(error.hint(format!("{near}The apps of this workspace: {names}.")));
        }
        return Err(error.hint(format!(
            "An app is a package with a {} beside its Cargo.toml, in this workspace.",
            bundle::FILE
        )));
    }
    match apps.len() {
        1 => Ok(apps.swap_remove(0).1),
        0 => Err(Error::new(format!(
            "there is no app here: no {} in this folder or above it",
            bundle::FILE
        ))
        .hint("`dukovo new NAME` writes one, and `dukovo init` makes one of a project you have.")),
        _ => Err(Error::new(format!("this workspace has several apps: {names}")).hint(format!(
            "Say which, such as `--package {}`, or type it in its folder.",
            apps[0].0
        ))),
    }
}

/// A workspace has fewer folders than this, those of its builds aside, so a
/// walk of it ends here.
const FOLDERS_LOOKED_AT_MOST: usize = 10_000;

/// The apps in `root` and below it, each with its package's name and its
/// folder, by name. No link is followed, and neither what a build leaves
/// nor a hidden folder is looked into.
fn apps_below(root: &Path) -> Vec<(String, PathBuf)> {
    let mut apps = packages_below(root);
    apps.retain(|(_, folder)| folder.join(bundle::FILE).is_file());
    apps
}

/// The packages in `root` and below it, as [`apps_below`] finds apps.
pub(crate) fn packages_below(root: &Path) -> Vec<(String, PathBuf)> {
    let mut packages = Vec::new();
    let mut next = vec![root.to_path_buf()];
    let mut looked = 0;
    while let Some(folder) = next.pop() {
        looked += 1;
        if looked > FOLDERS_LOOKED_AT_MOST {
            break;
        }
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let skipped = name == "target" || name.to_string_lossy().starts_with('.');
            if !skipped && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                next.push(entry.path());
            }
        }
        if let Some(name) = package_name(&folder) {
            packages.push((name, folder));
        }
    }
    packages.sort();
    packages
}

/// The name of the package whose `Cargo.toml` is in `folder`.
fn package_name(folder: &Path) -> Option<String> {
    let text = outside::read(&folder.join("Cargo.toml"), outside::CARGO_TOML_MOST).ok()?;
    let cargo: DocumentMut = text.parse().ok()?;
    cargo.get("package")?.get("name")?.as_str().map(str::to_string)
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
    let ready = Ready { bundle, kit, toolchain: made, me, package };
    if env.confined.is_some() && !ready.cargo().keeps_the_lock() {
        return Err(Error::new(
            "a build would change the app's Cargo.lock, and a client changes nothing of the app",
        )
        .hint("Type `dukovo build` in the app's folder, which settles it."));
    }
    Ok(ready)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::Home;
    use crate::outside::Scratch;
    use crate::say::{Form, Say};

    /// A workspace with the apps `notes` and `list` and a library, and what
    /// a walk must not take for an app.
    fn workspace(name: &str) -> Scratch {
        let all = Scratch::new(name);
        all.write("Cargo.toml", "[workspace]\nmembers = [\"apps/*\", \"store\"]\n");
        for app in ["notes", "list"] {
            all.write(&format!("apps/{app}/Cargo.toml"), &format!("[package]\nname = \"{app}\"\n"));
            all.write(&format!("apps/{app}/bundle.toml"), "");
        }
        all.write("store/Cargo.toml", "[package]\nname = \"store\"\n");
        all.write("target/package/old/Cargo.toml", "[package]\nname = \"old\"\n");
        all.write("target/package/old/bundle.toml", "");
        all.write(".git/x/Cargo.toml", "[package]\nname = \"x\"\n");
        all.write(".git/x/bundle.toml", "");
        all
    }

    fn at(all: &Scratch, here: &str, package: Option<&str>) -> Result<String> {
        let env = Env {
            say: Say::uncolored(Form::Quiet),
            home: Home::in_folder(&all.0),
            here: here.split('/').fold(all.0.clone(), |path, part| path.join(part)),
            package: package.map(str::to_string),
            confined: None,
        };
        let folder = app_folder(&env)?;
        Ok(folder.strip_prefix(&all.0).unwrap().to_string_lossy().replace('\\', "/"))
    }

    #[test]
    fn package_names_the_app_wherever_in_the_workspace_it_is_typed() {
        let all = workspace("work-package");
        for here in ["store", "apps", "apps/list", "apps/notes"] {
            assert_eq!(at(&all, here, Some("notes")).unwrap(), "apps/notes", "typed in {here}");
        }
        assert_eq!(at(&all, "apps/list", None).unwrap(), "apps/list");
        let why = at(&all, "store", Some("note")).unwrap_err();
        assert_eq!(why.message, "there is no app `note` here");
        assert_eq!(why.hint.unwrap(), "Is it `notes`? The apps of this workspace: list, notes.");
        assert!(at(&all, "store", Some("old")).is_err(), "what a build left is no app");
    }

    #[test]
    fn an_app_that_is_alone_in_its_workspace_needs_no_name_and_of_several_one_is_asked_for() {
        let all = workspace("work-several");
        let why = at(&all, "store", None).unwrap_err();
        assert_eq!(why.message, "this workspace has several apps: list, notes");
        assert!(why.hint.unwrap().starts_with("Say which, such as `--package list`"));
        std::fs::remove_file(all.0.join("apps/list/bundle.toml")).unwrap();
        assert_eq!(at(&all, "store", None).unwrap(), "apps/notes");
    }

    #[test]
    fn a_folder_without_an_app_says_how_one_begins() {
        let all = Scratch::new("work-none");
        all.write("below/bundle.toml", "");
        all.write("below/Cargo.toml", "[package]\nname = \"below\"\n");
        let why = at(&all, "", None).unwrap_err();
        assert!(why.message.starts_with("there is no app here"), "{why}");
        assert!(why.hint.unwrap().contains("dukovo new NAME"));
        assert!(at(&all, "", Some("below")).is_err(), "only a workspace is looked through");
        assert_eq!(at(&all, "below", Some("below")).unwrap(), "below");
    }
}
