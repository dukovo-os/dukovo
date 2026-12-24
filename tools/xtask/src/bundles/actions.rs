// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A bundle's `actions` (manifest.json(5), ADR 1044) in the tree, and the
//! record of a release that the next build is compared with.
//!
//! `ob app` and the packing of a port's bundle hold an app to the same rules
//! as `dukovo` does, through [`app_build::stage`]. Each finding is a line on
//! standard error that begins with `error`, `warning` or `note` and the
//! rule's name.

use std::path::{Path, PathBuf};

use dkv::actions::{COMMANDS, Declared, RELEASED, RELEASED_VERSION};

use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result};

/// `manifest`, the text of a bundle's, with the `actions` that the folder
/// `app` gives it. `declared` is the app's own `[actions]` table, and
/// `programs` are the bundle's programs as they were built.
///
/// # Errors
///
/// If the app breaks a rule, after a line for each, or a file of it cannot
/// be read.
pub(crate) fn add(
    app: &Path,
    manifest: &str,
    declared: &Declared,
    programs: &[PathBuf],
) -> Result<String> {
    let added = app_build::stage::add_actions(app, manifest, declared, programs)?;
    for finding in &added.findings {
        eprintln!("{finding}");
    }
    let id = dkv::signed::parse_manifest(manifest.as_bytes()).map_err(Error::new)?.id.0;
    match app_build::stage::refusal(&id, &added.findings) {
        Some(error) => Err(error.into()),
        None => Ok(added.manifest),
    }
}

/// Copies the commands folder of the app in `folder` to `.released` in it,
/// as that of the released `version`, which the next build is compared
/// with.
///
/// # Errors
///
/// If the app has no commands folder, or a file cannot be written.
pub(crate) fn release(ctx: &Ctx, folder: &Path, version: &str) -> Result<()> {
    let commands = folder.join(COMMANDS);
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&commands).context(|| {
        format!("{} has no folder {COMMANDS}, which holds what a release is", folder.display())
    })? {
        let path = entry.context(|| format!("reading {}", commands.display()))?.path();
        if path.extension().is_some_and(|extension| extension == "toml") {
            files.push(path);
        }
    }
    let released = commands.join(RELEASED);
    if released.exists() {
        std::fs::remove_dir_all(&released)
            .context(|| format!("removing {}", released.display()))?;
    }
    process::create_dir(&released)?;
    for file in &files {
        if let Some(name) = file.file_name() {
            process::copy(file, &released.join(name))?;
        }
    }
    let path = released.join(RELEASED_VERSION);
    std::fs::write(&path, format!("{version}\n"))
        .context(|| format!("writing {}", path.display()))?;
    step(&format!(
        "Wrote {}, the commands of version {version}: commit it with the release",
        ctx.display(&released)
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "prefix = \"note\"\nowner = \"model\"\n\n[commands.new]\ndescription = \
                        \"Makes a note.\"\n";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ob-actions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(COMMANDS)).unwrap();
        dir
    }

    fn template() -> String {
        manifest::bundle::template("org.example.notes", "Notes", "Example", "MIT")
    }

    #[test]
    fn a_manifest_gets_its_actions_and_is_version_2() {
        let app = scratch("add");
        assert_eq!(add(&app, &template(), &Declared::default(), &[]).unwrap(), template());
        std::fs::write(app.join(COMMANDS).join("note.toml"), NOTE).unwrap();
        let declared = Declared { kinds: vec!["notes".into()], ..Declared::default() };
        let text = add(&app, &template(), &declared, &[]).unwrap();
        let read = manifest::bundle::from_json(&text).unwrap();
        let actions = read.actions.as_ref().unwrap();
        assert_eq!(actions.list[0].id, *"note.new");
        assert_eq!(actions.kinds.len(), 1);
        assert_eq!(read.name, *"Notes", "the rest is as it was");
        let _ = std::fs::remove_dir_all(&app);
    }

    #[test]
    fn a_broken_rule_stops_the_build_and_says_where_the_rules_are() {
        let app = scratch("refused");
        let text = format!("{NOTE}uses = [\"network\"]\nflags = [\"asks\"]\n");
        std::fs::write(app.join(COMMANDS).join("note.toml"), text).unwrap();
        let said = add(&app, &template(), &Declared::default(), &[]).unwrap_err().to_string();
        assert!(said.contains("org.example.notes breaks 2 of the rules"), "{said}");
        let _ = std::fs::remove_dir_all(&app);
    }

    #[test]
    fn a_release_is_what_the_next_build_is_compared_with() {
        let app = scratch("release");
        let ctx = Ctx {
            root: app.clone(),
            out: app.join("out"),
            target: app.join("target"),
            config: crate::config::Config::default(),
            verbose: false,
        };
        let note = app.join(COMMANDS).join("note.toml");
        std::fs::write(&note, NOTE).unwrap();
        std::fs::create_dir_all(app.join("commands/.released")).unwrap();
        std::fs::write(app.join("commands/.released/old.toml"), "").unwrap();
        release(&ctx, &app, "0.1.0").unwrap();
        assert!(!app.join("commands/.released/old.toml").exists());
        add(&app, &template(), &Declared::default(), &[]).unwrap();
        std::fs::write(&note, NOTE.replace("new", "make")).unwrap();
        let said = add(&app, &template(), &Declared::default(), &[]).unwrap_err().to_string();
        assert!(said.contains("breaks 1 of the rules"), "{said}");
        std::fs::remove_dir_all(app.join(COMMANDS)).unwrap();
        assert!(release(&ctx, &app, "0.1.0").unwrap_err().to_string().contains("no folder"));
        let _ = std::fs::remove_dir_all(&app);
    }
}
