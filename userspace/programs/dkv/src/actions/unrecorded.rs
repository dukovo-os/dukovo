// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that has commands and a commands folder with no file of them
//! (`commands-not-recorded`, dukui-commands(5)).
//!
//! The files are written by the tests `#[derive(Commands)]` generates, so
//! an app built before its first `dukovo test` would offer AI clients and
//! scripts nothing, with no sign of why. Its Rust sources are the one other
//! place that says it has commands.

use std::path::{Path, PathBuf};

use super::folder::entries;
use super::{Finding, Findings};

/// The folder of a Rust package's sources.
const SOURCES: &str = "src";

/// Warns of the app in `app`, whose commands folder is `commands`, shown as
/// `shown`, if the folder holds no file and a source derives `Commands`.
///
/// # Errors
///
/// If a folder cannot be listed or a source read.
pub(super) fn check(
    app: &Path,
    commands: &Path,
    shown: &str,
    findings: &mut Findings,
) -> Result<bool, String> {
    let recorded = entries(commands)?
        .iter()
        .any(|(_, path)| path.extension().is_some_and(|extension| extension == "toml"));
    if recorded {
        return Ok(false);
    }
    let Some(source) = deriving_source(&app.join(SOURCES))? else {
        return Ok(false);
    };
    let source = source.strip_prefix(app).unwrap_or(&source).display();
    findings.push(Finding::warns(
        "commands-not-recorded",
        format!(
            "{source} derives `Commands` and {shown}/ has no file of them, so the bundle offers \
             no command to scripts or AI clients. Run `dukovo test` in the app's folder, which \
             writes the files (`DUKUI_BLESS=1 dukovo test` where `CI` is set), and build again."
        ),
    ));
    Ok(true)
}

/// The first `.rs` file in `dir` or below it that derives `Commands`.
fn deriving_source(dir: &Path) -> Result<Option<PathBuf>, String> {
    for (_, path) in entries(dir)? {
        // A link to a folder is not followed, as one may lead back up.
        let is_folder = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir());
        if is_folder {
            if let Some(found) = deriving_source(&path)? {
                return Ok(Some(found));
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let text = std::fs::read(&path)
                .map_err(|err| format!("{} cannot be read: {err}", path.display()))?;
            if derives_commands(&String::from_utf8_lossy(&text)) {
                return Ok(Some(path));
            }
        }
    }
    Ok(None)
}

/// Whether a `derive(..)` outside a line comment names `Commands`.
fn derives_commands(source: &str) -> bool {
    let code: String = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    code.split("derive(").skip(1).any(|rest| {
        let names = rest.split(')').next().unwrap_or_default();
        names.split(',').any(|name| name.trim().rsplit("::").next() == Some("Commands"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_derive_of_commands_is_told_from_other_words() {
        for source in [
            "#[derive(Commands)]\nenum C {}",
            "#[derive(Clone, dukui::Commands)]",
            "#[derive(\n    Debug,\n    Commands,\n)]",
        ] {
            assert!(derives_commands(source), "{source}");
        }
        for source in [
            "",
            "// #[derive(Commands)]",
            "/// `#[derive(Commands)]` on an enum",
            "#[derive(SubCommands, CommandsOf)]",
            "use dukui::Commands;",
        ] {
            assert!(!derives_commands(source), "{source}");
        }
    }
}
