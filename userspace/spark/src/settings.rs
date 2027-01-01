// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The settings an older release left, brought up to date at the first
//! start of a new one, before Spark reads a service file (ADR 1362).
//! `manifest::update` decides and says in which order; this reads and
//! writes the files, and says what was done.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use libradix::abi::capability::Rights;
use libradix::abi::directory::FileKind;
use libradix::abi::errors::File as FileError;
use manifest::update::{self, Files};
use radix_rt::fs::Dir;
use radix_rt::println;

use crate::services;

/// The files beneath Spark's root.
struct Root<'a>(&'a Dir);

impl Root<'_> {
    /// Makes the folder that `path` is in.
    fn folder_of(&self, path: &str) -> Result<(), String> {
        path.rsplit_once('/').map_or(Ok(()), |(folder, _)| services::make_dirs(self.0, folder))
    }
}

impl Files for Root<'_> {
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        if self.0.stat_link(path).is_ok_and(|stat| stat.kind == FileKind::Symlink) {
            return Ok(None);
        }
        match self.0.read_file(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.is(FileError::NotFound) => Ok(None),
            Err(err) => Err(format!("cannot read /{path}: {err}")),
        }
    }

    fn names(&self, path: &str) -> Result<Vec<(String, bool)>, String> {
        let path = path.trim_end_matches('/');
        let listed = match self.0.open_dir(path, Rights::READ) {
            Err(err) if err.is(FileError::NotFound) => return Ok(Vec::new()),
            opened => opened.and_then(|dir| dir.entries()),
        };
        let entries = listed.map_err(|err| format!("cannot list /{path}: {err}"))?;
        // A link's target is another program's file, which follows by itself.
        Ok(entries
            .into_iter()
            .filter(|entry| matches!(entry.kind, FileKind::File | FileKind::Directory))
            .map(|entry| (entry.name, entry.kind == FileKind::Directory))
            .collect())
    }

    fn write(&mut self, path: &str, bytes: &[u8], like: &str) -> Result<(), String> {
        self.folder_of(path)?;
        services::write_bytes_like(self.0, path, bytes, like)
    }

    fn write_soon(&mut self, path: &str, bytes: &[u8], like: &str) -> Result<(), String> {
        self.folder_of(path)?;
        self.0
            .write_file(path, bytes)
            .and_then(|()| services::give_access(self.0, path, like))
            .map_err(|err| format!("cannot write /{path}: {err}"))
    }

    fn remove(&mut self, path: &str) -> Result<(), String> {
        match self.0.remove(path) {
            Err(err) if !err.is(FileError::NotFound) => {
                Err(format!("cannot remove /{path}: {err}"))
            }
            _ => Ok(()),
        }
    }

    fn sync(&mut self) -> Result<(), String> {
        let folder = self.0.open_dir(update::SETTINGS, Rights::READ.union(Rights::WRITE));
        folder.and_then(|dir| dir.sync()).map_err(|err| format!("cannot sync the settings: {err}"))
    }
}

/// Brings the settings beneath `root` up to date with this release, unless
/// they are, and says what it did.
pub fn bring_up_to_date(root: &Dir) {
    match update::bring_up_to_date(&mut Root(root)) {
        Ok(None) => {}
        Ok(Some(done)) => {
            println!(
                "spark: brought the settings up to date with this release: {} changed; \
                 edited ones to look at: {}",
                done.updated,
                done.told.len()
            );
            for line in &done.told {
                println!("spark: {line}");
            }
            for line in &done.failed {
                println!("spark: cannot bring a setting up to date: {line}");
            }
        }
        Err(why) => println!("spark: cannot bring the settings up to date: {why}"),
    }
}
