// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A computer with an SDK, an app's project and a stand-in for Cargo, all in
//! one folder.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use dev_pages::{Index, Page};

/// What a file next to the pages holds, which no client may read.
pub const SECRET: &str = "nobody may read this";

/// The folder of a test's computer, which goes with it.
pub struct Computer(pub PathBuf);

impl Computer {
    /// A computer with SDK 1.1, of which only the pages are there, and with
    /// an empty folder `elsewhere`.
    pub fn new() -> Computer {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let name = format!("{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(format!("dukovo-program-{name}"));
        // One of a test that was ended, under a number that came again.
        let _ = std::fs::remove_dir_all(&folder);
        let computer = Computer(folder);
        std::fs::create_dir_all(computer.0.join("elsewhere")).unwrap();
        computer.write_pages();
        computer
    }

    fn write_pages(&self) {
        let page = |title: &str, kind: &str, path: &str| Page {
            title: title.into(),
            kind: kind.into(),
            path: path.into(),
            summary: format!("What {title} is about."),
            ..Page::default()
        };
        let pages = vec![
            page("Write an app", "Start", "index"),
            page("button", "Function", "reference/button"),
            page("menu_button", "Function", "reference/menu_button"),
            page("Files", "Guide", "guides/files"),
        ];
        let package = "home/sdk/1.1/dev";
        self.write(&format!("{package}/.whole"), &"a".repeat(64));
        self.write(&format!("{package}/fonts/index"), "");
        self.write(&format!("{package}/secret.md"), SECRET);
        for page in &pages {
            let text = format!("# {}\n\n{} Then *more*.\n", page.title, page.summary);
            self.write(&format!("{package}/docs/{}.md", page.path), &text);
            self.write(&format!("{package}/docs/{}.html", page.path), "<!DOCTYPE html>");
        }
        self.write(&format!("{package}/docs/{}", dev_pages::FILE), &Index { pages }.write());
    }

    /// Writes `text` to the file at `path`, whose parts stand between `/`.
    pub fn write(&self, path: &str, text: &str) {
        let path = self.at(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// The path of what is at `path`, whose parts stand between `/`.
    pub fn at(&self, path: &str) -> PathBuf {
        path.split('/').fold(self.0.clone(), |path, part| path.join(part))
    }

    /// `dukovo`, typed in the folder `here`, which finds the programs of
    /// `bin` before any other.
    pub fn dukovo(&self, here: &str) -> Command {
        let usual = std::env::var_os("PATH").unwrap_or_default();
        let path = [self.at("bin")].into_iter().chain(std::env::split_paths(&usual));
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_dukovo"));
        cmd.current_dir(self.at(here))
            .env("DUKOVO_HOME", self.at("home"))
            .env("PATH", std::env::join_paths(path).unwrap());
        for name in ["CARGO_TARGET_DIR", "CI", "DUKOVO_SDK_MIRROR", "DUKOVO_SDK_ROOT"] {
            cmd.env_remove(name);
        }
        cmd
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every file below `folder` with what it holds, but for those `left_out`.
#[cfg(unix)]
pub fn files(
    folder: &std::path::Path,
    left_out: &[PathBuf],
) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if left_out.contains(&path) {
                continue;
            }
            if path.is_dir() {
                folders.push(path.clone());
                files.insert(path, Vec::new());
            } else {
                files.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    files
}
