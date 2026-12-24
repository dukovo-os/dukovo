// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which files a program is built from.
//!
//! `cargo metadata` names the packages of the developer's own that the app
//! takes, the app's among them: their folders are followed. The files rustc
//! writes beside what it builds, with the ending `.d`, name each file it
//! read, a picture that `include_bytes!` takes among them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use app_build::cargo::Package;
use app_build::{Error, Result};
use serde_json::Value;

use crate::files::Followed;

/// The longest file of rustc's that names what it read: more than a program
/// of [`crate::files`]'s most files has.
const DEPENDS_MOST: u64 = 16 << 20;

/// The packages of the developer's own that an app is built from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Packages {
    /// Their `Cargo.toml`s.
    pub(crate) manifests: BTreeSet<PathBuf>,
    /// The folders of those with a build script, which may read any file of
    /// its package.
    pub(crate) scripted: Vec<PathBuf>,
    /// The folders of the workspace's packages that the app does not take.
    pub(crate) others: Vec<PathBuf>,
    /// Whether the app's package has a library beside its program.
    pub(crate) library: bool,
}

impl Packages {
    /// The packages `app` is built from, by what `cargo metadata` wrote,
    /// without those of the SDK's in `kit`.
    pub(crate) fn of(metadata: &Value, app: &Package, kit: &Path) -> Result<Packages> {
        let unread = || Error::new("cannot read what `cargo metadata` wrote");
        let list = |value: Option<&'_ Value>| value.and_then(Value::as_array).cloned();
        let packages = list(metadata.get("packages")).ok_or_else(unread)?;
        let nodes = list(metadata.pointer("/resolve/nodes")).ok_or_else(unread)?;
        let id = |value: &Value| value.get("id").and_then(Value::as_str).map(str::to_string);
        let manifest = |package: &Value| {
            package.get("manifest_path").and_then(Value::as_str).map(PathBuf::from)
        };
        // Those in folders, by their ID.
        let local: BTreeMap<String, &Value> = packages
            .iter()
            .filter(|package| package.get("source").is_none_or(Value::is_null))
            .filter(|package| manifest(package).is_some_and(|path| !path.starts_with(kit)))
            .filter_map(|package| Some((id(package)?, package)))
            .collect();
        let takes: BTreeMap<String, Vec<String>> = nodes
            .iter()
            .filter_map(|node| {
                let ids = node.get("dependencies")?.as_array()?;
                let ids = ids.iter().filter_map(Value::as_str).map(str::to_string);
                Some((id(node)?, ids.filter(|id| local.contains_key(id)).collect()))
            })
            .collect();
        let of_app = local
            .iter()
            .find(|(_, package)| manifest(package).as_ref() == Some(&app.manifest))
            .map(|(id, _)| id.clone())
            .ok_or_else(|| Error::new(format!("Cargo has no package {}", app.name)))?;

        let mut found = Packages::default();
        let mut reached = BTreeSet::new();
        let mut next = vec![of_app.clone()];
        while let Some(id) = next.pop() {
            if reached.insert(id.clone()) {
                next.extend(takes.get(&id).into_iter().flatten().cloned());
            }
        }
        for (id, package) in &local {
            let Some(path) = manifest(package) else { continue };
            let folder = path.parent().unwrap_or(&path).to_path_buf();
            if !reached.contains(id) {
                found.others.push(folder);
                continue;
            }
            if has_target(package, &["custom-build"]) {
                found.scripted.push(folder);
            }
            if *id == of_app {
                let kinds = ["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"];
                found.library = has_target(package, &kinds);
            }
            found.manifests.insert(path);
        }
        Ok(found)
    }

    /// The packages before Cargo was asked: the app's alone.
    pub(crate) fn alone(app: &Package) -> Packages {
        Packages { manifests: [app.manifest.clone()].into(), ..Packages::default() }
    }

    /// What is followed for them: their folders, and of the workspace what
    /// every build of it reads.
    pub(crate) fn followed(&self, app: &Package) -> Followed {
        let folders: BTreeSet<&Path> =
            self.manifests.iter().filter_map(|manifest| manifest.parent()).collect();
        // One in the folder of another is gone through with it.
        let top =
            |folder: &&&Path| !folder.ancestors().skip(1).any(|above| folders.contains(above));
        let holds = |other: &PathBuf| !folders.iter().any(|folder| folder.starts_with(other));
        let mut tops: Vec<PathBuf> =
            folders.iter().filter(top).map(|folder| folder.to_path_buf()).collect();
        // The one with the app comes first.
        tops.sort_by_key(|folder| !app.manifest.starts_with(folder));
        let of_the_workspace = ["Cargo.toml", "Cargo.lock", ".cargo/config.toml"];
        let of_the_workspace =
            of_the_workspace.map(|name| real_path(&app.workspace, Path::new(name)));
        // Cargo reads each member's, and builds nothing if one is wrong.
        let of_the_others = self.others.iter().map(|other| other.join("Cargo.toml"));
        Followed {
            folders: tops,
            files: of_the_workspace.into_iter().chain(of_the_others).collect(),
            not: [app.target.clone()]
                .into_iter()
                .chain(self.others.iter().filter(|other| holds(other)).cloned())
                .collect(),
        }
    }
}

fn has_target(package: &Value, kinds: &[&str]) -> bool {
    let targets = package.get("targets").and_then(Value::as_array).into_iter().flatten();
    targets
        .filter_map(|target| target.get("kind")?.as_array())
        .flatten()
        .any(|kind| kind.as_str().is_some_and(|kind| kinds.contains(&kind)))
}

/// The files that `built`, a file that Cargo built, was built from, as far
/// as rustc or Cargo wrote them down, in the workspace `workspace`.
pub(crate) fn read_for(built: &Path, workspace: &Path) -> BTreeSet<PathBuf> {
    let Some(name) = built.file_name().and_then(|name| name.to_str()) else {
        return BTreeSet::new();
    };
    // `libnotes-1f.rlib` and `notes-1f.exe` have `notes-1f.d` beside them.
    // The name of a program may have a dot of its own.
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let names = [name, stem, stem.strip_prefix("lib").unwrap_or(stem)];
    names
        .iter()
        .map(|name| built.with_file_name(format!("{name}.d")))
        .find(|path| std::fs::metadata(path).is_ok_and(|meta| meta.len() <= DEPENDS_MOST))
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map_or_default(|text| named_in(&text, workspace))
}

/// The files that `text`, rules as `make` has them, says something is made
/// of: `built: src/main.rs src/a\ b.rs`.
fn named_in(text: &str, workspace: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        // A drive of Windows has a colon, and no space after it.
        let Some((_, files)) = line.split_once(": ") else { continue };
        let mut name = String::new();
        let mut parts = files.chars().peekable();
        while let Some(part) = parts.next() {
            match part {
                '\\' if parts.peek() == Some(&' ') => {
                    parts.next();
                    name.push(' ');
                }
                ' ' => {
                    found.insert(real_path(workspace, Path::new(&std::mem::take(&mut name))));
                }
                part => name.push(part),
            }
        }
        found.insert(real_path(workspace, Path::new(&name)));
    }
    found.remove(workspace);
    found
}

/// `path` as a followed file is called: whole, from `folder` if it was not,
/// and with no `.` or `..` in it, which `include_str!("../words")` leaves.
pub(crate) fn real_path(folder: &Path, path: &Path) -> PathBuf {
    let mut real = PathBuf::new();
    for part in folder.join(path).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                real.pop();
            }
            part => real.push(part),
        }
    }
    real
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::Scratch;

    /// What Cargo says of a workspace with the app `notes`, which takes
    /// `store`, which takes a crate of crates.io's and DukUI, and with
    /// `other`, which nothing takes.
    fn metadata(folder: &Path) -> Value {
        let package = |name: &str, below: &str, source: Value, kinds: &[&str]| {
            json!({
                "id": name, "name": name, "source": source,
                "manifest_path": folder.join(below).join("Cargo.toml"),
                "targets": kinds.iter().map(|kind| json!({ "kind": [kind] })).collect::<Vec<_>>(),
            })
        };
        let node = |id: &str, takes: &[&str]| json!({ "id": id, "dependencies": takes });
        json!({
            "packages": [
                package("notes", "app", json!(null), &["bin", "lib"]),
                package("store", "app/store", json!(null), &["lib", "custom-build"]),
                package("shared", "shared", json!(null), &["lib"]),
                package("other", "app/other", json!(null), &["bin", "custom-build"]),
                package("serde", "serde", json!("registry+https://x"), &["lib"]),
                package("dukui", "kit/dukui", json!(null), &["lib"]),
            ],
            "resolve": { "nodes": [
                node("notes", &["store", "dukui"]),
                node("store", &["serde", "shared"]),
                node("shared", &[]),
                node("other", &["serde"]),
                node("serde", &[]),
                node("dukui", &["serde"]),
            ]},
        })
    }

    fn app(folder: &Path) -> Package {
        Package {
            manifest: folder.join("app").join("Cargo.toml"),
            name: "notes".into(),
            program: "notes".into(),
            workspace: folder.to_path_buf(),
            target: folder.join("target"),
        }
    }

    #[test]
    fn the_developers_own_packages_that_the_app_takes_are_followed() {
        let folder = std::env::temp_dir().join("app-watch-packages");
        let app = app(&folder);
        let packages = Packages::of(&metadata(&folder), &app, &folder.join("kit")).unwrap();
        let names: Vec<_> = packages.manifests.iter().map(|path| path.parent().unwrap()).collect();
        let below = |name: &str| real_path(&folder, Path::new(name));
        assert_eq!(names, [below("app"), below("app/store"), below("shared")]);
        assert_eq!(packages.scripted, [below("app/store")]);
        assert!(packages.library);
        let followed = packages.followed(&app);
        assert_eq!(followed.folders, [below("app"), below("shared")], "each folder once");
        let library = Package { manifest: below("shared/Cargo.toml"), ..app.clone() };
        assert_eq!(packages.followed(&library).folders[0], below("shared"), "its own is first");
        assert_eq!(followed.not, [below("target"), below("app/other")]);
        assert_eq!(followed.files[1], below("Cargo.lock"));
        assert!(followed.files.contains(&below("app/other/Cargo.toml")), "Cargo reads it");
    }

    #[test]
    fn an_app_cargo_does_not_have_is_an_error() {
        let folder = std::env::temp_dir().join("app-watch-packages");
        let other = Package { manifest: folder.join("Cargo.toml"), ..app(&folder) };
        let why = Packages::of(&metadata(&folder), &other, &folder.join("kit")).unwrap_err();
        assert_eq!(why.message, "Cargo has no package notes");
        assert!(Packages::of(&json!({}), &other, &folder).is_err());
    }

    #[test]
    fn what_rustc_read_is_found_beside_a_library_and_a_program() {
        let folder = Scratch::new("inputs-beside");
        folder.write("deps/notes-1f.d", "/t/notes: src/main.rs\n");
        folder.write("deps/my.app.d", "/t/my.app: src/app.rs\n");
        for (built, input) in [
            ("libnotes-1f.rlib", "src/main.rs"),
            ("notes-1f.exe", "src/main.rs"),
            ("notes-1f", "src/main.rs"),
            ("my.app", "src/app.rs"),
        ] {
            let built = folder.at("deps").join(built);
            assert_eq!(read_for(&built, folder.path()), [folder.at(input)].into(), "{built:?}");
        }
        assert!(read_for(&folder.at("deps/none"), folder.path()).is_empty());
    }

    #[test]
    fn the_names_of_files_are_read_with_their_spaces_and_made_whole() {
        let folder = std::env::temp_dir().join("app");
        let text = "/t/notes-1f: src/main.rs src/a\\ b.rs src/../i18n/en-US/notes.ftl\n\n\
                    src/main.rs:\nsrc/a\\ b.rs:\n# env-dep:CARGO=/x: y\n/t/empty: \n";
        let names = ["i18n/en-US/notes.ftl", "src/a b.rs", "src/main.rs"];
        let found: Vec<_> = named_in(text, &folder).into_iter().collect();
        assert_eq!(found, names.map(|name| real_path(&folder, Path::new(name))));
    }
}
