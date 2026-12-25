// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a developer's computer has Dukovo's own fonts, icons and time
//! zones: in the SDK's package `dev`. A preview is shown with them and an
//! app's tests read the time zones there, since the computer may have none
//! (Windows) or those of another year.

use std::fs;
use std::path::{Path, PathBuf};

/// The folder that has what `/system/resources` has on a Dukovo: the one
/// `dukovo` names for a preview, or that of the SDK whose Cargo runs the
/// app or its tests. None without an SDK, as in Dukovo's own tree.
pub(crate) fn resources() -> Option<PathBuf> {
    #[cfg(feature = "preview")]
    if let Some(named) = std::env::var_os(dukui_host::report::RESOURCES) {
        return Some(PathBuf::from(named));
    }
    of_toolchain(Path::new(&std::env::var_os("CARGO")?))
}

/// The folder with the resources of the SDK whose toolchain has the program
/// `cargo`: `dukovo.toml` in the toolchain names the SDK's package, which
/// the one that has them is beside. None for a toolchain of Rust's own.
fn of_toolchain(cargo: &Path) -> Option<PathBuf> {
    let made_of = cargo.parent()?.with_file_name("dukovo.toml");
    let made_of: toml::Table = fs::read_to_string(made_of).ok()?.parse().ok()?;
    let package = Path::new(made_of.get("package")?.as_str()?);
    Some(package.with_file_name("dev")).filter(|folder| folder.join("fonts/index").is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_that_the_sdk_s_cargo_runs_finds_its_files() {
        let home = std::env::temp_dir().join(format!("dukui-toolchain-{}", std::process::id()));
        let (tools, dev) = (home.join("toolchain"), home.join("sdk/dev"));
        fs::create_dir_all(dev.join("fonts")).unwrap();
        fs::create_dir_all(tools.join("bin")).unwrap();
        let cargo = tools.join("bin/cargo");
        assert_eq!(of_toolchain(&cargo), None, "it is Rust's own");
        let made_of = toml::Table::from_iter([(
            "package".to_owned(),
            home.join("sdk/rust").to_str().unwrap().into(),
        )]);
        fs::write(tools.join("dukovo.toml"), made_of.to_string()).unwrap();
        assert_eq!(of_toolchain(&cargo), None, "it has no fonts");
        fs::write(dev.join("fonts/index"), "").unwrap();
        assert_eq!(of_toolchain(&cargo), Some(dev));
        fs::remove_dir_all(home).unwrap();
    }
}
