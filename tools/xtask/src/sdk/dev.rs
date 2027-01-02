// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The SDK's `dev` package, what the developer's own computer shows and
//! reads with: the system's icons, the fonts the desktop's words are set
//! in, the time zones, the manual pages and the pages of
//! developer.dukovo.org; and the license files of the packages. An app that
//! is seen on that computer finds the first three there as it does in
//! `/system/resources` on a Dukovo. `dukovo docs` and `dukovo mcp` read the
//! developer pages.

use std::path::{Path, PathBuf};

use app_build::kit::{About, Crate};

use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result, developer, image, licenses, ports, userspace};

/// The ports whose fonts the desktop's look needs, each in the folder of
/// its name below the system's fonts.
const FONTS: [&str; 6] = [
    "jetbrains-mono",
    "noto-color-emoji",
    "noto-sans",
    "noto-sans-math",
    "noto-sans-symbols",
    "noto-sans-symbols-2",
];

/// The port of the time zones.
const ZONES: &str = "tzdata";

/// The ports whose code the `rust` package holds a build of.
const LINKED: [&str; 3] = ["libxkbcommon", "llvm-runtimes", "mlibc"];

/// The project's own licenses, which go with all that it wrote.
pub(super) const OURS: [&str; 2] = ["LICENSE-APACHE", "LICENSE-MIT"];

/// The folder of a package that holds its license files.
const FOLDER: &str = "licenses";

/// Writes the `dev` package into `folder`, which is made anew.
///
/// # Errors
///
/// If a font, a time zone or a page is not there, or cannot be copied, or
/// the developer pages cannot be made.
pub fn package(ctx: &Ctx, ports: &ports::Ports, folder: &Path) -> Result<()> {
    step("Making the SDK's package for the developer's computer");
    if folder.exists() {
        std::fs::remove_dir_all(folder).context(|| format!("removing {}", folder.display()))?;
    }
    image::copy_tree(&ctx.root.join(userspace::ICONS), &folder.join("icons"))?;
    let resources = ctx.out.join("sysroot/system/resources");
    let fonts = folder.join("fonts");
    for name in FONTS {
        image::copy_tree(&resources.join("fonts").join(name), &fonts.join(name))?;
    }
    let index = userspace::font_index_of(&fonts)?;
    std::fs::write(fonts.join("index"), index)
        .context(|| format!("writing the index of {}", fonts.display()))?;
    // A link to a zone becomes a copy of it, which Windows can have too.
    image::copy_tree(&resources.join("zoneinfo"), &folder.join("zoneinfo"))?;
    pages(&ctx.root.join("docs/man"), &folder.join("man"))?;
    developer::package(ctx, &folder.join(dev_pages::FOLDER))?;
    ours(ctx, folder)?;
    of_ports(ports, &[&FONTS[..], &[ZONES]].concat(), folder)
}

/// Copies the manual pages' sources, which read as they are.
fn pages(from: &Path, to: &Path) -> Result<()> {
    let entries = std::fs::read_dir(from).context(|| format!("reading {}", from.display()))?;
    for entry in entries {
        let path = entry.context(|| format!("reading {}", from.display()))?.path();
        if path.extension().is_some_and(|extension| extension == "scd") {
            let name = path.file_name().unwrap_or_default();
            process::copy(&path, &to.join(name))?;
        }
    }
    Ok(())
}

/// Puts the license files of what the `rust` package in `folder` holds into
/// it: the project's, the C library's and the linked libraries', those of
/// Rust's standard library from the toolchain it was built with, and each
/// changed crate's.
///
/// # Errors
///
/// If a part has none, or one cannot be copied.
pub fn rust_licenses(ctx: &Ctx, ports: &ports::Ports, about: &About, folder: &Path) -> Result<()> {
    ours(ctx, folder)?;
    of_ports(ports, &LINKED, folder)?;
    let mut rustc = std::process::Command::new("rustc");
    rustc.args(["--print", "sysroot"]).env("RUSTUP_TOOLCHAIN", &about.rust);
    let sysroot = process::output(ctx, &mut rustc)?;
    let documents =
        PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim_end()).join("share/doc/rust");
    let to = folder.join(FOLDER).join("rust");
    process::copy(&documents.join("COPYRIGHT-library.html"), &to.join("COPYRIGHT-library.html"))?;
    image::copy_tree(&documents.join("licenses"), &to.join("licenses"))?;
    crates(about.given.iter().chain(&about.changed), folder)
}

/// Copies the project's own licenses into a package.
pub(super) fn ours(ctx: &Ctx, folder: &Path) -> Result<()> {
    for name in OURS {
        process::copy(&ctx.root.join(name), &folder.join(FOLDER).join(name))?;
    }
    Ok(())
}

/// Copies the notice files of the ports named.
fn of_ports(ports: &ports::Ports, names: &[&str], folder: &Path) -> Result<()> {
    for name in names {
        let found = ports.ports.iter().find(|port| port.recipe.name == *name);
        let files = found.and_then(|port| {
            let source = port.source.as_deref()?;
            Some(licenses::port_notices(&port.recipe, source, &port.dir))
        });
        let files = files.filter(|files| !files.is_empty()).ok_or_else(|| {
            Error::new(format!("the port {name} has no license file to put in the SDK"))
        })?;
        notices(&files, &folder.join(FOLDER).join(name))?;
    }
    Ok(())
}

/// Copies the notice files at the top of each crate's folder in the
/// package. A crate with none is one of the tree's, under the project's
/// licenses.
fn crates<'a>(crates: impl Iterator<Item = &'a Crate>, folder: &Path) -> Result<()> {
    for krate in crates {
        let files = licenses::notice_files(&folder.join(&krate.folder));
        if !files.is_empty() {
            let name = format!("{}-{}", krate.name, krate.version);
            notices(&files, &folder.join(FOLDER).join(name))?;
        }
    }
    Ok(())
}

fn notices(files: &[PathBuf], to: &Path) -> Result<()> {
    for (file, name) in files.iter().zip(licenses::notice_names(files)) {
        process::copy(file, &to.join(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crates_license_files_go_beside_its_name() {
        let folder = std::env::temp_dir().join(format!("xtask-sdk-crates-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        for (file, text) in [("crates/mio-1.0.0/LICENSE", "mio's"), ("crates/own-1.0.0/lib.rs", "")]
        {
            let path = folder.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let krate = |name: &str| Crate {
            name: name.into(),
            version: "1.0.0".into(),
            folder: format!("crates/{name}-1.0.0"),
        };
        crates([krate("mio"), krate("own")].iter(), &folder).unwrap();
        let text = std::fs::read_to_string(folder.join("licenses/mio-1.0.0/LICENSE")).unwrap();
        assert_eq!(text, "mio's");
        assert!(!folder.join("licenses/own-1.0.0").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
