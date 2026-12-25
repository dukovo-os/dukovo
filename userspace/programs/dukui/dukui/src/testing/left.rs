// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a test leaves what its developer looks at when it fails
//! (`dukui_render::kept`): in `dukovo` in Cargo's `target`, whether `dukovo
//! test` or `cargo test` runs it.

use std::path::{Path, PathBuf};
use std::{env, thread};

use dukui_render::kept::{FOLDER, Kind};

/// The files of Cargo by which its `target` is known. It writes the first
/// only into a `target` that it made itself, and the second at each build.
const MARKS: [&str; 2] = ["CACHEDIR.TAG", ".rustc_info.json"];

/// The folder for what is left of `kind`.
pub(super) fn folder(kind: Kind) -> PathBuf {
    // Cargo names the crate to each test that it runs.
    let package = env::var("CARGO_PKG_NAME").unwrap_or_else(|_| "app".to_owned());
    kind.folder(&all(), &package)
}

/// The folder that all of it is below.
fn all() -> PathBuf {
    if let Some(folder) = env::var_os(FOLDER) {
        return folder.into();
    }
    let program = env::current_exe().unwrap_or_default();
    let target = target_of(&program).map_or_else(env::temp_dir, Path::to_path_buf);
    target.join("dukovo")
}

/// Cargo's `target`, which `program` is in.
fn target_of(program: &Path) -> Option<&Path> {
    let is_target = |folder: &&Path| MARKS.iter().any(|mark| folder.join(mark).is_file());
    program.ancestors().skip(1).find(is_target)
}

/// The name of the test that runs, with its modules before it.
pub(super) fn test() -> String {
    // The harness gives each test a thread of its name.
    thread::current().name().unwrap_or("a test").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_test_leaves_is_in_cargos_target_by_its_crate() {
        let program = env::current_exe().unwrap();
        let target = target_of(&program).expect("Cargo marks its target");
        let folder = folder(Kind::Recordings);
        assert_eq!(folder, target.join("dukovo").join("recordings").join("dukui"));
        assert_eq!(target_of(Path::new("/bin/app")), None);
        // Somebody else made this one before Cargo built into it.
        let made = env::temp_dir().join(format!("dukui-left-{}", std::process::id()));
        std::fs::create_dir_all(&made).unwrap();
        std::fs::write(made.join(MARKS[1]), "{}").unwrap();
        assert_eq!(target_of(&made.join("debug/deps/app")), Some(made.as_path()));
        std::fs::remove_dir_all(&made).unwrap();
        assert!(test().ends_with("what_a_test_leaves_is_in_cargos_target_by_its_crate"));
    }
}
