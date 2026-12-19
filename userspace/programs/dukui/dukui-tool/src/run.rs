// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui run`: builds the app in the current folder for Dukovo, packs its
//! bundle and opens it.
//!
//! Dukovo cannot build Rust apps on itself yet, so the tree's own build
//! does the work: `ob app` (tools/xtask/src/app.rs) builds the folder for
//! Dukovo the way the tree builds its programs, packs the bundle the way
//! the tree packs its own, prints the bundle's path and, unless told not
//! to, boots the tree's image in QEMU with the bundle on a disk. This
//! module finds the tree and the command, so that what would run can be
//! checked without running it ([`plan`]).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// The file that marks the root of a Dukovo tree.
const TREE_MARK: &str = "ob";

/// The files an app's folder must have for `ob app` to build and pack it.
const APP_FILES: [&str; 2] = ["Cargo.toml", "bundle.toml"];

/// The folder above `from`, or `from` itself, that holds the tree's `ob`.
pub fn tree_root(from: &Path) -> Option<PathBuf> {
    from.ancestors().find(|dir| dir.join(TREE_MARK).is_file()).map(Path::to_path_buf)
}

/// What `dukui run` runs: one `ob` command, in the tree.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    /// The tree's `ob`.
    pub program: PathBuf,
    /// The arguments after it.
    pub arguments: Vec<OsString>,
    /// The folder it runs in: the tree's root.
    pub directory: PathBuf,
}

impl Plan {
    /// The command as a person would type it, for `--dry-run`.
    fn line(&self) -> String {
        let mut words = vec![self.program.display().to_string()];
        words.extend(self.arguments.iter().map(|word| word.to_string_lossy().into_owned()));
        words.join(" ")
    }
}

/// The command that builds, bundles and, with `open`, opens the app in
/// `folder`, or why there is none: `folder` is no app, or is in no tree.
pub fn plan(folder: &Path, open: bool) -> Result<Plan, String> {
    let bundle = folder.join("bundle.toml");
    for file in APP_FILES {
        if !folder.join(file).is_file() {
            return Err(format!(
                "{} has no {file}: run `dukui run` in the app's own folder, one `dukui new` wrote",
                folder.display()
            ));
        }
    }
    let text = std::fs::read_to_string(&bundle)
        .map_err(|err| format!("cannot read {}: {err}", bundle.display()))?;
    let table: toml::Table =
        text.parse().map_err(|err| format!("{} is not valid: {err}", bundle.display()))?;
    for key in ["id", "name"] {
        if table.get(key).and_then(toml::Value::as_str).is_none() {
            return Err(format!("{} has no `{key}` line with text", bundle.display()));
        }
    }
    let Some(tree) = tree_root(folder) else {
        return Err(format!(
            "{} is in no Dukovo tree: Dukovo cannot build Rust apps on itself yet, so `dukui run` \
             works in a folder below the tree's root, the folder that holds `ob`",
            folder.display()
        ));
    };
    let mut arguments: Vec<OsString> = vec!["app".into(), folder.into()];
    if !open {
        arguments.push("--no-open".into());
    }
    Ok(Plan { program: tree.join(TREE_MARK), arguments, directory: tree })
}

/// Runs `dukui run` in `here`, and gives the status to end with.
pub fn command(here: &Path, open: bool, dry_run: bool) -> ExitCode {
    let plan = match plan(here, open) {
        Ok(plan) => plan,
        Err(message) => {
            eprintln!("dukui: {message}");
            return ExitCode::FAILURE;
        }
    };
    if dry_run {
        println!("{}", plan.line());
        return ExitCode::SUCCESS;
    }
    let status =
        Command::new(&plan.program).args(&plan.arguments).current_dir(&plan.directory).status();
    match status {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => {
            // `ob` has said what failed; its status is the tool's.
            ExitCode::from(status.code().and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
        }
        Err(err) => {
            eprintln!("dukui: cannot run {}: {err}", plan.program.display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dukui-run-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn app_in(parent: &Path) -> PathBuf {
        let app = parent.join("counter");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("Cargo.toml"), "[package]\nname = \"counter\"\n").unwrap();
        std::fs::write(
            app.join("bundle.toml"),
            "id = \"org.example.counter\"\nname = \"Counter\"\nicon = \"accessories-calculator\"\n",
        )
        .unwrap();
        app
    }

    #[test]
    fn the_tree_is_the_nearest_folder_above_that_holds_ob() {
        let tree = scratch("lookup");
        std::fs::write(tree.join("ob"), "#!/bin/sh\n").unwrap();
        let deep = tree.join("a/b/c");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(tree_root(&deep), Some(tree.clone()));
        assert_eq!(tree_root(&tree), Some(tree.clone()));
        let _ = std::fs::remove_dir_all(&tree);
    }

    #[test]
    fn a_folder_that_is_a_directory_named_ob_is_not_a_tree() {
        let dir = scratch("not-a-tree");
        std::fs::create_dir_all(dir.join("ob")).unwrap();
        let inside = dir.join("work");
        std::fs::create_dir_all(&inside).unwrap();
        // A tree above the scratch folder would be found; the folder
        // itself is not one.
        assert_ne!(tree_root(&inside), Some(dir.clone()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_asks_the_trees_ob_to_build_and_open_the_app() {
        let tree = scratch("plan");
        std::fs::write(tree.join("ob"), "#!/bin/sh\n").unwrap();
        let app = app_in(&tree.join("apps"));
        let plan = plan(&app, true).unwrap();
        assert_eq!(plan.program, tree.join("ob"));
        assert_eq!(plan.directory, tree);
        assert_eq!(plan.arguments, [OsString::from("app"), app.clone().into_os_string()]);
        assert_eq!(plan.line(), format!("{} app {}", tree.join("ob").display(), app.display()));
        let _ = std::fs::remove_dir_all(&tree);
    }

    #[test]
    fn no_open_stops_at_the_bundle() {
        let tree = scratch("no-open");
        std::fs::write(tree.join("ob"), "#!/bin/sh\n").unwrap();
        let app = app_in(&tree);
        let plan = plan(&app, false).unwrap();
        assert_eq!(plan.arguments.last(), Some(&OsString::from("--no-open")));
        assert!(!super::plan(&app, true).unwrap().arguments.contains(&"--no-open".into()));
        let _ = std::fs::remove_dir_all(&tree);
    }

    #[test]
    fn a_folder_outside_a_tree_is_refused_with_why() {
        let dir = scratch("outside");
        let app = app_in(&dir);
        // The scratch folder is in the system's temporary folder, in no
        // tree, unless the machine keeps an `ob` above it.
        if tree_root(&dir).is_none() {
            let said = plan(&app, true).unwrap_err();
            assert!(said.contains("no Dukovo tree") && said.contains("holds `ob`"), "{said}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_that_is_no_app_is_refused() {
        let tree = scratch("no-app");
        std::fs::write(tree.join("ob"), "#!/bin/sh\n").unwrap();
        let said = plan(&tree, true).unwrap_err();
        assert!(said.contains("Cargo.toml"), "{said}");
        let app = app_in(&tree);
        std::fs::write(app.join("bundle.toml"), "name = \"Counter\"\n").unwrap();
        let said = plan(&app, true).unwrap_err();
        assert!(said.contains("`id`"), "{said}");
        std::fs::write(app.join("bundle.toml"), "id = [").unwrap();
        assert!(plan(&app, true).unwrap_err().contains("not valid"));
        let _ = std::fs::remove_dir_all(&tree);
    }
}
