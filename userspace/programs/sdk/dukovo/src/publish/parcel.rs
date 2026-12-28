// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bundle of a version that is published, before it is signed: one that
//! another job of CI built, taken apart and held to the project, or one
//! made a test version.
//!
//! A job that has the developer's key runs nothing of the app's own: no
//! build script, no test and no crate's code. It gets the package from a
//! job that did, and takes from it only what the project itself says is in
//! it. A checkout can vouch for all but the program, an icon of the system's
//! set, the licenses and the list of what it is made of. An install shuts the
//! program into the permissions of the manifest, which one can vouch for.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use app_build::project::Project;
use app_build::stage::{self, LICENSES};
use app_build::{Context, Error, Result};
use dkv::sbom::SBOM;
use dkv::signed::FolderTarget;
use dkv::sums::{LIST, SIGNATURE};

use crate::check;

/// Unpacks the one package in `built`, a folder a job left or the package
/// itself, into `folder`, which is made afresh, and holds it to `project`.
///
/// # Errors
///
/// If there is not one package, it does not read, or it is not of the
/// project as it is here.
pub fn open(built: &Path, project: &Project, folder: &Path) -> Result<()> {
    let package = package_in(built)?;
    if folder.exists() {
        std::fs::remove_dir_all(folder).context(|| format!("removing {}", folder.display()))?;
    }
    std::fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
    let reading = || format!("reading {}", package.display());
    let file = std::fs::File::open(&package).context(reading)?;
    dkv::signed::unpack(&file, Some(&mut FolderTarget(folder)))
        .map_err(|why| Error::new(format!("{}: {why}", package.display())))?;
    hold_to(project, folder).map_err(|why| {
        Error::new(format!("{} {why}", package.display()))
            .hint("Build the package from the commit that is checked out here, with `dukovo pack`.")
    })
}

/// The package in `built`.
fn package_in(built: &Path) -> Result<PathBuf> {
    let is_package = |path: &Path| path.extension().is_some_and(|found| found == dkv::EXTENSION);
    if built.is_file() {
        return Ok(built.to_path_buf());
    }
    let entries = std::fs::read_dir(built).context(|| format!("reading {}", built.display()))?;
    let mut packages: Vec<PathBuf> =
        entries.flatten().map(|entry| entry.path()).filter(|path| is_package(path)).collect();
    match (packages.pop(), packages.is_empty()) {
        (Some(package), true) => Ok(package),
        (None, _) => Err(Error::new(format!("{} has no package", built.display()))),
        (Some(_), false) => {
            Err(Error::new(format!("{} has more than one package", built.display()))
                .hint("Name the one to publish."))
        }
    }
}

/// Checks that the bundle in `folder` is `project`'s: its manifest and each
/// file the project gives it are as the project has them, and there is no
/// other but its program, an icon of the system's set and the licenses of
/// what it is made of.
///
/// # Errors
///
/// What is not so, in words that follow the bundle's name.
pub fn hold_to(project: &Project, folder: &Path) -> std::result::Result<(), String> {
    let read =
        |path: PathBuf| std::fs::read(&path).map_err(|why| format!("{}: {why}", path.display()));
    let wanted = manifest_of(project).map_err(|error| error.message)?;
    if read(folder.join(dkv::MANIFEST))? != wanted.as_bytes() {
        return Err("has another manifest than the project makes".into());
    }
    let own = stage::own_files(project).map_err(|wrong| wrong.error(&project.folder).message)?;
    for (to, from) in &own {
        let found = folder.join(to);
        if !found.is_file() || read(found)? != read(project.folder.join(from))? {
            return Err(format!("does not have {to} as the project has it"));
        }
    }
    let program = format!("bin/{}", project.program());
    let icon = project.icon_path();
    let others: BTreeSet<&str> = [dkv::MANIFEST, SBOM, LIST, SIGNATURE, LICENSES, program.as_str()]
        .into_iter()
        .chain(icon.as_deref())
        .collect();
    for (path, _, _) in dkv::signed::folder_files(folder)? {
        if !own.contains_key(&path) && !others.contains(path.as_str()) {
            return Err(format!("has {path}, which the project does not"));
        }
    }
    Ok(())
}

/// The manifest of `project`, made of its files alone.
fn manifest_of(project: &Project) -> Result<String> {
    stage::manifest(project, &check::defaults(), None, &|_| {})
}

/// Makes the bundle in `folder` one of `project` as it is by now, such as
/// under another version, for [`crate::pack::sign_and_pack`] to sign.
///
/// # Errors
///
/// If a file cannot be written.
pub fn make_of(project: &Project, folder: &Path) -> Result<()> {
    let manifest = manifest_of(project)?;
    // Signing makes the list, the signature and the SBOM of what it finds.
    for name in [SBOM, LIST, SIGNATURE] {
        let path = folder.join(name);
        if path.exists() {
            std::fs::remove_file(&path).context(|| format!("removing {}", path.display()))?;
        }
    }
    let path = folder.join(dkv::MANIFEST);
    std::fs::write(&path, manifest).context(|| format!("writing {}", path.display()))
}
