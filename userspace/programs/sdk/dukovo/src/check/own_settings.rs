// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a developer's own settings of Cargo change in the app.
//!
//! The same code gives the same package on every computer, so that whoever
//! doubts one can make it again. Cargo also reads the `config.toml` in its
//! home, though, over what the project says, and that file is on one
//! computer alone. `dukovo` keeps the variables of that computer out of a
//! package ([`app_build::cargo`]), but Cargo has no way to leave the file
//! out, so what of it would reach the package is said.

use std::path::Path;

use app_build::TARGET;
use app_build::cargo::home;
use toml::{Table, Value};

use super::{Finding, Level};

/// What the settings in Cargo's home change, if anything.
pub fn look() -> Option<Finding> {
    let home = home()?;
    // Cargo reads the older name first, and then not the other.
    ["config", "config.toml"].iter().find_map(|name| {
        let file = home.join(name);
        std::fs::read_to_string(&file).ok().map(|text| of(&file, &text))
    })?
}

/// What `text`, the settings in `file`, changes. Settings that cannot be
/// read are Cargo's to tell of.
fn of(file: &Path, text: &str) -> Option<Finding> {
    let changed = changed(&text.parse().ok()?);
    let (last, others) = changed.split_last()?;
    let (names, change) = match others {
        [] => (last.clone(), "changes"),
        _ => (format!("{} and {last}", others.join(", ")), "change"),
    };
    let message = format!(
        "{names} in {} {change} what is packed, and other computers do not have that file",
        file.display()
    );
    Some(Finding::new(Level::Advice, "own-settings", message).fixed_by(
        "Take it out there. If the app needs it, give it to the project: a profile in its \
         Cargo.toml, and flags in .cargo/config.toml beside it.",
    ))
}

/// The settings that reach a package: those of the release profile, and the
/// flags for every system that Dukovo is one of. Flags for all that is built
/// (`build.rustflags`) give way to those that `dukovo` has for its target.
fn changed(settings: &Table) -> Vec<String> {
    let table = |settings: &Table, name: &str| match settings.get(name) {
        Some(Value::Table(table)) => table.clone(),
        _ => Table::new(),
    };
    let release = table(&table(settings, "profile"), "release");
    let profile = release.keys().map(|name| format!("`profile.release.{name}`"));
    let targets = table(settings, "target");
    let flags = targets
        .iter()
        .filter(|(target, given)| is_of_dukovo(target) && given.get("rustflags").is_some());
    profile.chain(flags.map(|(target, _)| format!("`target.'{target}'.rustflags`"))).collect()
}

/// Whether settings for `target` are for Dukovo too: its own, or those of a
/// condition that names no other system.
fn is_of_dukovo(target: &str) -> bool {
    let names_a_system = ["windows", "target_os", "target_env", "target_vendor"];
    target == TARGET
        || target.starts_with("cfg(") && !names_a_system.iter().any(|name| target.contains(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str) -> Option<String> {
        of(Path::new("/home/ana/.cargo/config.toml"), text).map(|finding| finding.message)
    }

    #[test]
    fn a_profile_or_flags_that_reach_a_package_are_told() {
        assert_eq!(
            message("[profile.release]\nlto = true\n").unwrap(),
            "`profile.release.lto` in /home/ana/.cargo/config.toml changes what is packed, and \
             other computers do not have that file"
        );
        let several = "[profile.release]\ndebug = 1\nstrip = false\n\
                       [target.'cfg(unix)']\nrustflags = [\"-Ctarget-cpu=native\"]\n";
        let told = message(several).unwrap();
        let names = "`profile.release.debug`, `profile.release.strip` and \
                     `target.'cfg(unix)'.rustflags` in ";
        assert!(told.starts_with(names) && told.contains(" change what is packed"), "{told}");
    }

    #[test]
    fn what_stays_on_the_developer_s_own_computer_is_not() {
        for text in [
            "",
            "[build]\njobs = 4\nrustflags = [\"-Ctarget-cpu=native\"]\n",
            "[profile.dev]\ndebug = 0\n",
            "[target.x86_64-unknown-linux-gnu]\nlinker = \"clang\"\nrustflags = [\"-Cx=y\"]\n",
            "[target.'cfg(windows)']\nrustflags = [\"-Cx=y\"]\n",
            "[target.'cfg(unix)']\nrunner = \"sudo\"\n",
            "not = [toml",
        ] {
            assert_eq!(message(text), None, "{text}");
        }
    }
}
