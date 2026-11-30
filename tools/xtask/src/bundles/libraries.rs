// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shared libraries a bundle's programs and libraries need, checked
//! before ob packs it (ADR 0900). ld.so finds a library that a file
//! needs (`DT_NEEDED`) in the folders of that file's own run path, of
//! which a bundle may use only those that begin with `$ORIGIN`, the
//! file's folder, as a bundle is installed in `/applications` or a
//! person's own folder; then in `/system/libraries`, of which the image
//! carries only what the ports' `image` lists name. A library in neither
//! fails only on the machine the bundle is installed on, so packing
//! refuses it here, naming the file and the library.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Component, Path, PathBuf};

use crate::elf::{Dynamic, Elf};
use crate::ports::Ports;
use crate::{Context, Error, Result};

/// What ld.so takes for the file's folder at the start of a run path
/// entry: only this spelling, not `${ORIGIN}`.
const ORIGIN: &str = "$ORIGIN";

/// The folder of the image the bundles' libraries may come from.
const SYSTEM_LIBRARIES: &str = "system/libraries/";

/// Something of a bundle's file that ld.so would not find.
#[derive(Debug, PartialEq, Eq)]
pub enum Missing {
    /// `file` needs `library`, which neither a folder of its run path in
    /// the bundle nor `/system/libraries` has.
    Library { file: PathBuf, library: String },
    /// `file`'s run path has `entry`, which names no folder of the
    /// bundle: an absolute or relative folder, `${ORIGIN}`, or one above
    /// the bundle's own.
    RunPath { file: PathBuf, entry: String },
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Library { file, library } => write!(
                f,
                "{} needs {library}, which neither its run path nor /system/libraries has",
                file.display()
            ),
            Self::RunPath { file, entry } => write!(
                f,
                "{}'s run path has {entry:?}, which is no folder of the bundle",
                file.display()
            ),
        }
    }
}

/// The libraries of `/system/libraries` the image carries: the names of
/// the `system/libraries/*.so*` files in the ports' `image` lists.
pub fn system_libraries(ports: &Ports) -> BTreeSet<String> {
    ports
        .ports
        .iter()
        .flat_map(|port| &port.recipe.image)
        .filter_map(|path| path.strip_prefix(SYSTEM_LIBRARIES))
        .filter(|name| name.contains(".so"))
        .map(String::from)
        .collect()
}

/// Reads every ELF file of the bundle folder `bundle` and returns what
/// ld.so would not find for each, with `system` the names of
/// [`system_libraries`].
///
/// # Errors
///
/// A file that cannot be read, or that begins as an ELF file but is not
/// an ELF64 little-endian one with a dynamic section ob can read.
pub fn missing_in(bundle: &Path, system: &BTreeSet<String>) -> Result<Vec<Missing>> {
    let mut files = Vec::new();
    list_files(bundle, Path::new(""), &mut files)?;
    let present: BTreeSet<PathBuf> = files.iter().cloned().collect();
    let mut needs = Vec::new();
    for file in files {
        let path = bundle.join(&file);
        let bytes = std::fs::read(&path).context(|| format!("reading {}", path.display()))?;
        if !bytes.starts_with(b"\x7fELF") {
            continue;
        }
        let dynamic = Elf::parse(&bytes).and_then(|elf| elf.dynamic()).ok_or_else(|| {
            Error::new(format!(
                "{} is not an ELF64 little-endian file whose dynamic section ob can read",
                path.display()
            ))
        })?;
        needs.push((file, dynamic));
    }
    Ok(missing(&needs, &present, system))
}

/// Adds the paths, from `bundle`, of the regular files beneath its folder
/// `folder` to `files`. A bundle holds no links (bundle(1)), so none is
/// followed.
fn list_files(bundle: &Path, folder: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let dir = bundle.join(folder);
    let entries = std::fs::read_dir(&dir).context(|| format!("reading {}", dir.display()))?;
    for entry in entries {
        let entry = entry.context(|| format!("reading {}", dir.display()))?;
        let kind = entry.file_type().context(|| format!("reading {}", dir.display()))?;
        let path = folder.join(entry.file_name());
        if kind.is_dir() {
            list_files(bundle, &path, files)?;
        } else if kind.is_file() {
            files.push(path);
        }
    }
    Ok(())
}

/// What ld.so would not find for each of `needs`, a file of the bundle
/// by its path from the bundle's folder and what it asks for, where
/// `present` are the bundle's files and `system` the libraries of
/// `/system/libraries`.
fn missing(
    needs: &[(PathBuf, Dynamic)],
    present: &BTreeSet<PathBuf>,
    system: &BTreeSet<String>,
) -> Vec<Missing> {
    let mut missing = Vec::new();
    for (file, dynamic) in needs {
        let folder = file.parent().unwrap_or(Path::new(""));
        let mut searched = Vec::new();
        for entry in &dynamic.run_path {
            match origin_folder(folder, entry) {
                Some(path) => searched.push(path),
                None => missing.push(Missing::RunPath { file: file.clone(), entry: entry.clone() }),
            }
        }
        for library in &dynamic.needed {
            // A name with a slash is opened as a path from the current
            // folder, which no bundle can rely on.
            let found = !library.contains('/')
                && (system.contains(library)
                    || searched.iter().any(|path| present.contains(&path.join(library))));
            if !found {
                missing.push(Missing::Library { file: file.clone(), library: library.clone() });
            }
        }
    }
    missing
}

/// The folder of the bundle that the run path entry `entry` of a file in
/// its folder `folder` names, or `None` for an entry that does not begin
/// with [`ORIGIN`] or that leaves the bundle.
fn origin_folder(folder: &Path, entry: &str) -> Option<PathBuf> {
    let rest = entry.strip_prefix(ORIGIN)?;
    if !rest.is_empty() && !rest.starts_with('/') {
        return None;
    }
    let mut path = folder.to_path_buf();
    for component in Path::new(rest.trim_start_matches('/')).components() {
        match component {
            Component::Normal(name) => path.push(name),
            Component::CurDir => {}
            Component::ParentDir if path.pop() => {}
            _ => return None,
        }
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn needs(file: &str, needed: &[&str], run_path: &[&str]) -> (PathBuf, Dynamic) {
        let dynamic = Dynamic {
            needed: needed.iter().map(|s| (*s).to_string()).collect(),
            run_path: run_path.iter().map(|s| (*s).to_string()).collect(),
        };
        (PathBuf::from(file), dynamic)
    }

    fn set<T: From<&'static str> + Ord>(items: &[&'static str]) -> BTreeSet<T> {
        items.iter().map(|s| T::from(s)).collect()
    }

    fn system() -> BTreeSet<String> {
        set(&["ld.so", "libc.so"])
    }

    #[test]
    fn a_library_beside_the_file_is_found_through_origin() {
        let present = set(&["lib/ollama/llama-server", "lib/ollama/libc++.so.1"]);
        let needs = [needs("lib/ollama/llama-server", &["libc++.so.1", "libc.so"], &["$ORIGIN"])];
        assert_eq!(missing(&needs, &present, &system()), []);
    }

    #[test]
    fn a_library_in_the_folder_above_is_found_through_origin_and_two_dots() {
        let present = set(&["lib/libpq.so.5", "lib/postgresql/dblink.so"]);
        let needs = [needs("lib/postgresql/dblink.so", &["libpq.so.5"], &["$ORIGIN/.."])];
        assert_eq!(missing(&needs, &present, &system()), []);
    }

    #[test]
    fn a_system_library_needs_nothing_in_the_bundle() {
        let needs = [needs("bin/ollama", &["libc.so"], &[])];
        assert_eq!(missing(&needs, &set(&["bin/ollama"]), &system()), []);
    }

    #[test]
    fn a_library_in_neither_place_is_missing() {
        let present = set(&["lib/ollama/libggml.so.1"]);
        let needs = [needs("lib/ollama/libggml.so.1", &["libc++.so.1", "libm.so"], &["$ORIGIN"])];
        let file = PathBuf::from("lib/ollama/libggml.so.1");
        assert_eq!(
            missing(&needs, &present, &system()),
            [
                Missing::Library { file: file.clone(), library: "libc++.so.1".to_string() },
                Missing::Library { file, library: "libm.so".to_string() },
            ]
        );
    }

    #[test]
    fn a_library_of_another_folder_is_not_found_without_a_run_path_to_it() {
        let present = set(&["bin/tool", "lib/libtool.so.1"]);
        let needs = [needs("bin/tool", &["libtool.so.1"], &["$ORIGIN"])];
        assert_eq!(missing(&needs, &present, &system()).len(), 1);
    }

    #[test]
    fn a_run_path_outside_the_bundle_is_refused() {
        let file = PathBuf::from("lib/ollama/llama-server");
        let present = set(&["lib/ollama/llama-server"]);
        for entry in ["/home/build/llama/bin", "lib", "${ORIGIN}", "$ORIGINAL", "$ORIGIN/../../.."]
        {
            let needs = [needs("lib/ollama/llama-server", &["libc.so"], &[entry])];
            assert_eq!(
                missing(&needs, &present, &system()),
                [Missing::RunPath { file: file.clone(), entry: entry.to_string() }],
                "{entry}"
            );
        }
    }

    #[test]
    fn a_needed_path_is_missing_even_when_the_file_is_there() {
        let present = set(&["bin/tool", "lib/libtool.so"]);
        let needs = [needs("bin/tool", &["lib/libtool.so"], &["$ORIGIN/.."])];
        assert_eq!(missing(&needs, &present, &system()).len(), 1);
    }
}
