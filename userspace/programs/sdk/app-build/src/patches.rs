// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The crates an app takes changed: those Dukovo needs changed, and those
//! DukUI does.
//!
//! An app is a workspace of its own, so its build names them itself. It
//! names only those its `Cargo.lock` reaches ([`crate::lock`]), since Cargo
//! warns of every patch it does not use. A lock made without them may hold
//! another version of one than there is a change for, which Cargo would
//! take unchanged: [`settle`] moves it to the changed one's.
//!
//! The app's own lock names the crates Dukovo needs changed as crates.io
//! has them, since the app's tests are built from it with `cargo` alone.
//! Did it name the changed ones, which are in no registry, `cargo test`
//! would lock the newest of each in their place.
//!
//! A `[patch]` of the app's own stands: the crate it names is the app's to
//! change, and Dukovo's change of it is not given, since Cargo takes no two
//! patches of one version.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{output, read};
use crate::lock::{self, Package};
use crate::{Error, Result};

/// A changed crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its folder. None for one that the Cargo of the tree's toolchain
    /// gives Cargo itself.
    pub dir: Option<PathBuf>,
}

/// The arguments that give Cargo those of `patches` that have a folder.
/// Each stands in a table of its own name and version, since there may be
/// two versions of one crate.
#[must_use]
pub fn configs(patches: &[Patch]) -> Vec<String> {
    let mut arguments = Vec::new();
    for Patch { name, version, dir } in patches {
        if let Some(dir) = dir {
            let table = format!("patch.crates-io.{name}-{}", version.replace(['.', '+'], "_"));
            arguments.push("--config".to_string());
            arguments.push(format!("{table}.package={name:?}"));
            arguments.push("--config".to_string());
            arguments.push(format!("{table}.path={}", toml_text(&dir.display().to_string())));
        }
    }
    arguments
}

/// `text` as TOML writes it, for a value of `--config`. Rust's own way to
/// quote is another: it writes the accents of a folder's name on macOS, and
/// the vowels of a Thai one, as escapes TOML does not have.
pub(crate) fn toml_text(text: &str) -> String {
    toml::Value::from(text).to_string()
}

/// The crates of crates.io that `manifest`, the text of a workspace's
/// `Cargo.toml`, changes with a `[patch]` of its own.
#[must_use]
pub fn own(manifest: &str) -> BTreeSet<String> {
    let manifest = manifest.parse::<toml::Table>().unwrap_or_default();
    let patches = manifest.get("patch").and_then(toml::Value::as_table).into_iter().flatten();
    let tables = patches.filter(|(source, _)| CRATES_IO.contains(&source.as_str()));
    let crates = tables.filter_map(|(_, table)| table.as_table()).flatten();
    crates
        .map(|(key, patch)| {
            let named = patch.get("package").and_then(toml::Value::as_str);
            named.unwrap_or(key).to_string()
        })
        .collect()
}

/// The names a `[patch]` table has for crates.io.
const CRATES_IO: [&str; 2] = ["crates-io", "https://github.com/rust-lang/crates.io-index"];

/// The part of a version that semver-compatible versions share: the major
/// number, or below 1.0 the numbers up to the first that is not 0.
fn line(version: &str) -> &str {
    let mut end = 0;
    for part in version.split('.') {
        end += part.len();
        if part != "0" {
            break;
        }
        end += 1;
    }
    version.get(..end).unwrap_or(version)
}

/// The version of the crate `name` that an app which asks for none is best
/// given: the newest that `changed` has.
#[must_use]
pub fn best<'p>(changed: &'p [Patch], name: &str) -> Option<&'p str> {
    let numbers = |version: &str| -> Vec<u64> {
        version.split(['.', '-', '+']).map_while(|part| part.parse().ok()).collect()
    };
    let versions = changed.iter().filter(|patch| patch.name == name).map(|p| p.version.as_str());
    versions.max_by_key(|version| numbers(version))
}

/// Whether `patch` is of the crate `package` is, or of a version of it that
/// Cargo takes for the same.
fn is_for(patch: &Patch, package: &Package) -> bool {
    patch.name == package.name && line(&patch.version) == line(&package.version)
}

/// Those of `patches` that `lock`, the text of a workspace's `Cargo.lock`,
/// has.
///
/// # Errors
///
/// If the text is no lock.
pub fn locked(patches: &[Patch], lock: &str) -> Result<Vec<Patch>> {
    let found = lock::all(lock).map_err(Error::new)?;
    let used = patches.iter().filter(|patch| found.iter().any(|p| is_for(patch, p)));
    Ok(used.cloned().collect())
}

/// What an app is built with once its lock is settled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    /// The patches it is built with.
    pub used: Vec<Patch>,
    /// The crates it takes without Dukovo's change, though there is one for
    /// another version, each with those versions: what to look at first when
    /// it does not build.
    pub unchanged: Vec<String>,
}

/// Resolves the lock `file` of the app whose package is `package`, moves
/// each crate of it that is at another version than its patch to the
/// patch's, and gives the patches the app reaches. `cargo` gives Cargo on
/// the app's manifest for a subcommand, with no patch but `given`, those
/// the app is always given; a build is given `changed` besides. `say` is
/// told each move, `rustix from 1.1.6 to 1.1.5 in Cargo.lock` and why.
///
/// # Errors
///
/// If Cargo cannot resolve the app or move a crate, or its lock cannot be
/// read.
pub fn settle(
    file: &Path,
    package_name: &str,
    (given, changed): (&[Patch], &[Patch]),
    say: &dyn Fn(&str),
    cargo: impl Fn(&str) -> Command,
) -> Result<Settled> {
    let patches = [given, changed].concat();
    let reached = || -> Result<BTreeSet<Package>> {
        lock::reached(&read(file)?, package_name)
            .map_err(|why| Error::new(format!("{}: {why}", file.display())))
    };
    // What it prints is every dependency's description.
    output(cargo("metadata").args(["--format-version", "1"]))?;
    // Cargo moves one crate at a time, and refuses while another needs the
    // version it leaves or lacks the one it takes, so a crate it refuses is
    // tried again once others have moved. A round for each patch is more
    // than any order of them needs.
    let mut refused = None;
    for _ in 0..=patches.len() {
        let found = reached()?;
        let drifted = drifted(&found, &patches);
        if drifted.is_empty() {
            // Cargo resolves the other packages of a workspace too, which
            // may take DukUI where this one does not.
            let given = locked(given, &read(file)?)?;
            return Ok(settled(&found, &given, changed));
        }
        let mut moved = false;
        for (package, patch) in &drifted {
            let mut update = cargo("update");
            update.arg("-p").arg(format!("{}@{}", package.name, package.version));
            if let Err(why) = output(update.args(["--precise", &patch.version])) {
                refused = Some(asks_for_another(why, package_name, patch));
                continue;
            }
            moved = true;
            say(&format!(
                "{} from {} to {} in Cargo.lock: the version Dukovo changes",
                package.name, package.version, patch.version
            ));
        }
        if !moved {
            break;
        }
    }
    Err(refused.unwrap_or_else(|| {
        Error::new(format!("{}: Cargo keeps other versions than Dukovo changes", file.display()))
    }))
}

/// The error `why`, by which Cargo refuses the version of `patch`, with what
/// to do: in the `Cargo.toml` of `package`, the app's, if that asks for
/// another one, and with the crate that does so otherwise.
fn asks_for_another(why: Error, package: &str, patch: &Patch) -> Error {
    let Patch { name, version, .. } = patch;
    // Cargo names who asks, and then the folder of one that has one.
    let by_the_app = why.to_string().contains(&format!("required by package `{package} v"));
    why.hint(if by_the_app {
        format!(
            "Dukovo changes {name} {version}, and Cargo.toml asks for another one: \
             `cargo add {name}@{version}` writes the version that runs on Dukovo"
        )
    } else {
        format!(
            "Dukovo changes {name} {version}, and a crate the app needs does not take that \
             version: give the app a version of that crate that takes {name} {version}"
        )
    })
}

/// Whether [`settle`] would leave `lock`, the text of the app's
/// `Cargo.lock`, as it is: it names `package`, and every crate there is a
/// change for at the version of one of `patches`.
#[must_use]
pub fn is_settled(lock: &str, package: &str, patches: &[Patch]) -> bool {
    lock::reached(lock, package).is_ok_and(|found| drifted(&found, patches).is_empty())
}

/// What an app that takes `found` is built with, in a workspace that is
/// `given` crates. A crate of a change's name that is in no registry is one
/// the app changes itself, unless it is given.
fn settled(found: &BTreeSet<Package>, given: &[Patch], changed: &[Patch]) -> Settled {
    let changed_here =
        changed.iter().filter(|patch| found.iter().any(|p| p.from_registry && is_for(patch, p)));
    let used: Vec<Patch> = given.iter().chain(changed_here).cloned().collect();
    let as_they_came = |package: &&Package| {
        !used.iter().any(|patch| patch.name == package.name && patch.version == package.version)
    };
    let unchanged = found.iter().filter(as_they_came).filter_map(|package| {
        let of_it = changed.iter().filter(|patch| patch.name == package.name);
        let versions: Vec<&str> = of_it.map(|patch| patch.version.as_str()).collect();
        let own = if package.from_registry { "" } else { ", a change of the app's own" };
        (!versions.is_empty()).then(|| {
            format!("{} {}{own} (Dukovo's: {})", package.name, package.version, versions.join(", "))
        })
    });
    Settled { unchanged: unchanged.collect(), used }
}

/// Those of `found` that are at another version than their patch, each with
/// it.
fn drifted(found: &BTreeSet<Package>, patches: &[Patch]) -> Vec<(Package, Patch)> {
    let mut drifted = Vec::new();
    for package in found.iter().filter(|package| package.from_registry) {
        let mut of_it = patches.iter().filter(|patch| is_for(patch, package)).peekable();
        let Some(first) = of_it.peek().copied() else { continue };
        if of_it.all(|patch| patch.version != package.version) {
            drifted.push((package.clone(), first.clone()));
        }
    }
    drifted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(name: &str, version: &str, dir: Option<&str>) -> Patch {
        Patch { name: name.into(), version: version.into(), dir: dir.map(PathBuf::from) }
    }

    #[test]
    fn versions_of_one_line_are_those_cargo_takes_for_each_other() {
        for (version, expected) in
            [("1.2.3", "1"), ("0.3.14", "0.3"), ("0.0.7", "0.0.7"), ("10.0.0", "10")]
        {
            assert_eq!(line(version), expected, "{version}");
        }
    }

    #[test]
    fn each_patch_with_a_folder_is_given_in_a_table_of_its_own() {
        let patches = [
            patch("random", "0.3.4", Some("/t/r3")),
            patch("random", "0.4.3", Some("/t/r4")),
            patch("libc", "0.2.191", None),
        ];
        assert_eq!(
            configs(&patches),
            [
                "--config",
                "patch.crates-io.random-0_3_4.package=\"random\"",
                "--config",
                "patch.crates-io.random-0_3_4.path=\"/t/r3\"",
                "--config",
                "patch.crates-io.random-0_4_3.package=\"random\"",
                "--config",
                "patch.crates-io.random-0_4_3.path=\"/t/r4\"",
            ]
        );
    }

    /// A folder's name may hold marks that Rust's quotes escape as TOML does
    /// not, and Windows' backslashes.
    #[test]
    fn a_folder_of_any_name_is_given_as_toml_reads_it() {
        for dir in [
            "/u/Re\u{301}my/app",
            "/u/\u{e42}\u{e04}\u{e23}\u{e07}\u{e01}\u{e32}\u{e23}\u{e17}\u{e35}\u{e48}/a",
            r"C:\u\it's",
        ] {
            let arguments = configs(&[patch("mio", "1.2.4", Some(dir))]);
            let table: toml::Table = arguments[3].parse().unwrap();
            let read = &table["patch"]["crates-io"]["mio-1_2_4"]["path"];
            assert_eq!(read.as_str(), Some(dir), "{arguments:?}");
        }
    }

    #[test]
    fn a_change_of_the_apps_own_stands_and_what_stays_unchanged_is_said() {
        let of = |name: &str, version: &str, from_registry| Package {
            name: name.into(),
            version: version.into(),
            from_registry,
        };
        let found = BTreeSet::from([
            of("dukui", "1.0.0", false),
            of("errno", "0.3.14", false),
            of("libc", "0.2.191", true),
            of("rustix", "0.38.44", true),
            of("serde", "1.0.0", true),
        ]);
        let given = [patch("dukui", "1.0.0", Some("/t/d"))];
        let changed = ["errno 0.3.14", "libc 0.2.191", "rustix 1.1.5"].map(|text| {
            let (name, version) = text.split_once(' ').unwrap();
            patch(name, version, None)
        });
        let settled = settled(&found, &given, &changed);
        let used: Vec<&str> = settled.used.iter().map(|patch| patch.name.as_str()).collect();
        assert_eq!(used, ["dukui", "libc"]);
        assert_eq!(
            settled.unchanged,
            [
                "errno 0.3.14, a change of the app's own (Dukovo's: 0.3.14)",
                "rustix 0.38.44 (Dukovo's: 1.1.5)",
            ]
        );
    }

    #[test]
    fn the_crates_a_workspace_changes_itself_are_read_by_their_own_names() {
        let manifest = "[patch.crates-io]\nmio = { path = \"mio\" }\n\
                        old = { package = \"errno\", path = \"e\" }\n\
                        [patch.\"https://example.org/index\"]\nother = { path = \"o\" }\n";
        assert_eq!(own(manifest), BTreeSet::from(["errno".to_string(), "mio".to_string()]));
        assert!(own("[package]\nname = \"a\"\n").is_empty());
    }

    /// A lock of an app whose `libc` and `rustix`, which needs that `libc`,
    /// are newer than the patches, and which has one line of `random` and
    /// none of the other patched one.
    const LOCK: &str = r#"
[[package]]
name = "counter"
version = "0.2.0"
dependencies = ["libc", "random", "rustix"]

[[package]]
name = "libc"
version = "0.2.192"
source = "registry+https://example.org/index"

[[package]]
name = "rustix"
version = "1.1.7"
source = "registry+https://example.org/index"
dependencies = ["libc"]

[[package]]
name = "random"
version = "0.4.3"
source = "registry+https://example.org/index"
"#;

    /// A folder with [`LOCK`] as its lock, and a stand-in for Cargo.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let name = format!("app-build-patches-{name}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("Cargo.lock"), LOCK).unwrap();
            Self(dir)
        }

        /// What settling with a Cargo gives that records what it is asked.
        /// Asked to update, it writes the version into the lock, unless
        /// `refuses`, a shell's test, holds.
        fn settle(&self, refuses: &str) -> Result<Settled> {
            let given = [patch("vello_cpu", "0.5.0", Some("/t/v"))];
            let changed = [
                patch("libc", "0.2.191", None),
                patch("random", "0.3.4", None),
                patch("random", "0.4.3", None),
                patch("rustix", "1.1.5", None),
            ];
            let script = format!(
                "echo \"$@\" >>asked; [ $1 = update ] || exit 0\n\
                 if {refuses}; then echo 'libc is needed' >&2; exit 101; fi\n\
                 sed -i \"s/\\\"${{3#*@}}\\\"/\\\"$5\\\"/\" Cargo.lock"
            );
            let lock = self.0.join("Cargo.lock");
            settle(&lock, "counter", (&given, &changed), &|_| (), |subcommand| {
                let mut cmd = Command::new("sh");
                cmd.current_dir(&self.0).args(["-c", &script, "sh", subcommand]);
                cmd
            })
        }

        /// What Cargo was asked since the last time.
        fn asked(&self) -> String {
            let path = self.0.join("asked");
            let asked = std::fs::read_to_string(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            asked
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_lock_is_settled_when_no_crate_of_it_would_be_moved() {
        let lock = |version: &str| {
            format!(
                "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n\
                 dependencies = [\n \"mio\",\n]\n\n[[package]]\nname = \"mio\"\n\
                 version = \"{version}\"\n\
                 source = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
            )
        };
        let patches = [patch("mio", "1.2.4", None)];
        assert!(is_settled(&lock("1.2.4"), "app", &patches));
        assert!(!is_settled(&lock("1.3.0"), "app", &patches));
        assert!(!is_settled(&lock("1.2.4"), "other", &patches), "it is not the app's lock yet");
        assert!(!is_settled("not a lock [", "app", &patches));
    }

    #[test]
    fn crates_that_drifted_are_moved_once_none_needs_the_version_they_leave() {
        let scratch = Scratch::new("moved");
        let settled =
            scratch.settle("[ ${3%@*} = libc ] && grep -q '\"1.1.7\"' Cargo.lock").unwrap();
        let used = settled.used;
        let names: Vec<String> = used.iter().map(|p| format!("{}-{}", p.name, p.version)).collect();
        assert_eq!(names, ["libc-0.2.191", "random-0.4.3", "rustix-1.1.5"]);
        assert_eq!(
            scratch.asked(),
            "metadata --format-version 1\n\
             update -p libc@0.2.192 --precise 0.2.191\n\
             update -p rustix@1.1.7 --precise 1.1.5\n\
             update -p libc@0.2.192 --precise 0.2.191\n"
        );
        // A lock at the patched versions is left as it is.
        scratch.settle("true").unwrap();
        assert_eq!(scratch.asked(), "metadata --format-version 1\n");
    }

    #[test]
    fn a_crate_that_must_stay_newer_than_its_patch_is_refused_with_what_needs_it() {
        let scratch = Scratch::new("refused");
        let why = scratch.settle("[ ${3%@*} = libc ]").unwrap_err();
        assert!(why.to_string().contains("libc is needed"), "{why}");
        let hint = why.hint.unwrap();
        assert!(hint.starts_with("Dukovo changes libc 0.2.191, and a crate"), "{hint}");
        let updates = scratch.asked().matches("update").count();
        assert_eq!(updates, 3, "it ends once a round has moved nothing");
    }

    #[test]
    fn a_version_the_app_itself_asks_for_is_put_right_in_its_cargo_toml() {
        let patch = patch("tokio", "1.54.1", None);
        let refused = |by: &str| {
            let why = format!("failed to select a version\nrequired by package `{by}`");
            asks_for_another(Error::new(why), "notes", &patch).hint.unwrap()
        };
        assert!(refused("notes v0.1.0 (/home/ada/notes)").contains("`cargo add tokio@1.54.1`"));
        for other in ["notes-kit v0.1.0 (/home/ada/notes-kit)", "hyper v1.9.0"] {
            assert!(refused(other).contains("a crate the app needs"), "{other}");
        }
    }

    #[test]
    fn the_newest_of_a_crate_s_changed_versions_is_the_best() {
        let of = |name: &str, version: &str| patch(name, version, None);
        let changed = [of("random", "0.4.3"), of("random", "0.10.1"), of("mio", "1.2.4")];
        assert_eq!(best(&changed, "random"), Some("0.10.1"));
        assert_eq!(best(&changed, "mio"), Some("1.2.4"));
        assert_eq!(best(&changed, "serde"), None);
    }
}
