// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a change of a file is for the app: another program, something the
//! running one reads again, both or nothing.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use app_build::bundle::{self, Bundle};

use crate::inputs::Packages;

/// The folders of a project that go into its bundle as they are.
const FOLDERS: [&str; 3] = ["commands", "i18n", "skills"];

/// What a changed file is for the app. An app's English words are both: the
/// compiler reads them to check the names, and the app to show them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Kind {
    /// The program may be another with it.
    pub(crate) code: bool,
    /// The app reads it when it runs.
    pub(crate) asset: bool,
}

/// Tells the files of one project apart.
#[derive(Debug)]
pub(crate) struct Kinds {
    /// The folder with the app's `bundle.toml`.
    folder: PathBuf,
    /// The files and folders the app reads when it runs.
    assets: BTreeSet<PathBuf>,
    pub(crate) packages: Packages,
    /// The files the last program was built from.
    inputs: BTreeSet<PathBuf>,
    /// Whether [`Self::inputs`] says all: it does not while the code does
    /// not build, which may be for want of a file that nothing names yet.
    known: bool,
}

impl Kinds {
    pub(crate) fn new(folder: &Path, packages: Packages) -> Kinds {
        let folder = folder.to_path_buf();
        let (assets, inputs) = (BTreeSet::new(), BTreeSet::new());
        let mut kinds = Kinds { folder, assets, packages, inputs, known: false };
        kinds.read_bundle();
        kinds
    }

    /// Reads anew what `bundle.toml` names. While it cannot be read, what it
    /// named before holds.
    pub(crate) fn read_bundle(&mut self) {
        let Ok(bundle) = Bundle::read(&self.folder) else {
            if self.assets.is_empty() {
                self.assets = self.named([]);
            }
            return;
        };
        let named = bundle.icon_file().into_iter().chain(bundle.folders.iter().map(String::as_str));
        self.assets = self.named(named);
    }

    fn named<'a>(&self, more: impl IntoIterator<Item = &'a str>) -> BTreeSet<PathBuf> {
        let more = more.into_iter().chain(FOLDERS).chain([bundle::FILE]);
        more.map(|name| crate::inputs::real_path(&self.folder, Path::new(name))).collect()
    }

    /// The program was built from `inputs`. With none, rustc did not say.
    pub(crate) fn built_from(&mut self, inputs: BTreeSet<PathBuf>) {
        self.known = !inputs.is_empty();
        self.inputs = inputs;
    }

    /// The code did not build.
    pub(crate) fn not_built(&mut self) {
        self.known = false;
    }

    /// The code is again what it was built from last.
    pub(crate) fn as_built(&mut self) {
        self.known = !self.inputs.is_empty();
    }

    /// Whether `path` says which crates the app takes.
    pub(crate) fn settles(path: &Path) -> bool {
        is_of_cargo(path) && !path.ends_with("build.rs")
    }

    /// Whether `path` is the app's `bundle.toml`.
    pub(crate) fn is_bundle(&self, path: &Path) -> bool {
        path == self.folder.join(bundle::FILE)
    }

    /// What a change of `path` is.
    pub(crate) fn of(&self, path: &Path) -> Kind {
        let read = self.inputs.contains(path);
        if !read && self.is_scratch(path) {
            return Kind::default();
        }
        let asset = path.ancestors().any(|above| self.assets.contains(above));
        let scripted = || self.packages.scripted.iter().any(|folder| path.starts_with(folder));
        let of_rust = || path.extension().is_some_and(|ending| ending == "rs") || is_of_cargo(path);
        Kind { code: read || !self.known || of_rust() || scripted(), asset }
    }

    /// Whether `path` is what an editor writes beside a file it saves, or in
    /// a folder that a tool keeps its own things in.
    fn is_scratch(&self, path: &Path) -> bool {
        let hidden = |name: &OsStr| name.as_encoded_bytes().starts_with(b".");
        let folders = self.packages.manifests.iter().filter_map(|manifest| manifest.parent());
        let below = folders
            .filter_map(|folder| path.strip_prefix(folder).ok())
            .min_by_key(|below| below.as_os_str().len());
        let of_a_tool = below.is_some_and(|below| {
            below.components().any(
                |part| matches!(part, Component::Normal(name) if hidden(name) && name != ".cargo"),
            )
        });
        let name = path.file_name().unwrap_or_default().as_encoded_bytes();
        // Vim writes `4913` to see whether it may write there.
        of_a_tool || name.starts_with(b"#") || name.ends_with(b"~") || name == b"4913"
    }
}

/// Whether `path` is a file by whose place and name Cargo knows it.
fn is_of_cargo(path: &Path) -> bool {
    let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
    let in_cargo = path.parent().is_some_and(|folder| folder.ends_with(".cargo"));
    ["Cargo.toml", "Cargo.lock", "build.rs"].contains(&name)
        || (in_cargo && ["config.toml", "config"].contains(&name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;

    const CODE: Kind = Kind { code: true, asset: false };
    const ASSET: Kind = Kind { code: false, asset: true };
    const BOTH: Kind = Kind { code: true, asset: true };
    const NEITHER: Kind = Kind { code: false, asset: false };

    fn project(name: &str) -> (Scratch, Kinds) {
        let folder = Scratch::new(name);
        folder.write(
            "bundle.toml",
            "id = \"org.example.notes\"\nname = \"Notes\"\nicon = \"icon.svg\"\nsdk = \"1.0\"\n\
             kind = \"app\"\n[files]\nfolders = [\"pages\"]\n",
        );
        let packages = Packages {
            manifests: [folder.at("Cargo.toml"), folder.at("store/Cargo.toml")].into(),
            scripted: vec![folder.at("store")],
            ..Packages::default()
        };
        let kinds = Kinds::new(folder.path(), packages);
        (folder, kinds)
    }

    #[test]
    fn a_file_is_what_the_program_was_built_from_or_what_its_bundle_holds() {
        let (folder, mut kinds) = project("kind-known");
        let inputs = ["src/main.rs", "src/logo.png", "i18n/en-US/notes.ftl", "src/.words"];
        kinds.built_from(inputs.map(|name| folder.at(name)).into());
        for (name, kind) in [
            ("src/main.rs", CODE),
            ("src/logo.png", CODE),
            ("src/.words", CODE),
            ("src/new.rs", CODE),
            ("build.rs", CODE),
            ("Cargo.lock", CODE),
            (".cargo/config.toml", CODE),
            ("store/words.txt", CODE),
            ("i18n/en-US/notes.ftl", BOTH),
            ("i18n/de/notes.ftl", ASSET),
            ("bundle.toml", ASSET),
            ("icon.svg", ASSET),
            ("pages/a/index.html", ASSET),
            ("README.md", NEITHER),
            ("other.svg", NEITHER),
            ("src/.main.rs.swp", NEITHER),
            ("src/main.rs~", NEITHER),
            ("src/#main.rs#", NEITHER),
            ("src/4913", NEITHER),
            (".idea/x.rs", NEITHER),
        ] {
            assert_eq!(kinds.of(&folder.at(name)), kind, "{name}");
        }
    }

    #[test]
    fn while_the_code_does_not_build_any_file_may_be_the_one_it_wants() {
        let (folder, mut kinds) = project("kind-unknown");
        assert_eq!(kinds.of(&folder.at("words.txt")), CODE, "nothing was built yet");
        kinds.built_from([folder.at("src/main.rs")].into());
        assert_eq!(kinds.of(&folder.at("words.txt")), NEITHER);
        kinds.not_built();
        assert_eq!(kinds.of(&folder.at("words.txt")), CODE);
        assert_eq!(kinds.of(&folder.at("icon.svg")), BOTH);
        assert_eq!(kinds.of(&folder.at("src/.main.rs.swp")), NEITHER);
        kinds.as_built();
        assert_eq!(kinds.of(&folder.at("words.txt")), NEITHER);
    }

    #[test]
    fn what_the_bundle_named_holds_while_it_cannot_be_read() {
        let (folder, mut kinds) = project("kind-bundle");
        kinds.built_from([folder.at("src/main.rs")].into());
        folder.write("bundle.toml", "id = ");
        kinds.read_bundle();
        assert_eq!(kinds.of(&folder.at("pages/index.html")), ASSET);
        assert!(kinds.is_bundle(&folder.at("bundle.toml")));
        folder.write(
            "bundle.toml",
            "id = \"org.example.notes\"\nname = \"Notes\"\nicon = \"x\"\n\
                                     sdk = \"1.0\"\nkind = \"app\"\n",
        );
        kinds.read_bundle();
        assert_eq!(kinds.of(&folder.at("pages/index.html")), NEITHER);
        assert_eq!(kinds.of(&folder.at("i18n/de/notes.ftl")), ASSET);
    }

    #[test]
    fn the_files_that_say_which_crates_there_are_settle_them() {
        for (name, settles) in [
            ("a/Cargo.toml", true),
            ("a/Cargo.lock", true),
            ("a/.cargo/config.toml", true),
            ("a/.cargo/config", true),
            ("a/build.rs", false),
            ("a/config.toml", false),
        ] {
            assert_eq!(Kinds::settles(Path::new(name)), settles, "{name}");
        }
    }
}
