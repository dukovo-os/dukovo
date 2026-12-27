// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the editor asks of the system about a file (design sections 6.3 and
//! 8): what Dukovo knows of it as one of its own.
//!
//! The table of files is `known.toml` in the system's resources
//! ([`Table`]). DukUI has the program check a text and an administrator save
//! it, as [`Content`](crate::content::Content) says. When a file of the
//! system's is treated as any other, look for its path in the table.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dukui::prelude::*;
use file_kit::reach::Reach;
use text_checks::{KNOWN_PATH, Known as Table, KnownFile, ProgramCheck};

use crate::checks::said;
use crate::kinds::Kind;
use crate::sizes;

/// What Dukovo knows of a file of its own.
#[derive(Clone, Debug)]
pub struct Known {
    /// What kind it is.
    pub kind: Kind,
    /// What it is held to, as the foot names it: `service`.
    pub name: Option<Text>,
    /// Where its schema is.
    pub schema: Option<PathBuf>,
    /// The check of the program that reads it.
    pub check: Option<FileCheck>,
    /// Its manual page: `service.toml(5)`.
    pub manual: String,
    /// That it is saved, and what is still to do, in a sentence.
    pub after: Text,
    /// The command that does it.
    pub command: Option<String>,
}

impl Known {
    fn of(file: &KnownFile, path: &str) -> Known {
        let stem = Path::new(path).file_stem().map_or_default(|stem| stem.to_string_lossy());
        let schema = file.schema.as_deref().map(Text::data);
        Known {
            kind: Kind::of_checked(file.kind),
            name: match file.check {
                Some(ProgramCheck::Sshd) => Some(t!("text-known-ssh")),
                _ => schema,
            },
            schema: file.schema_path().map(PathBuf::from),
            check: file.check.map(|check| match check {
                ProgramCheck::Service => FileCheck::Service(stem.into_owned()),
                ProgramCheck::Sshd => FileCheck::Sshd,
            }),
            manual: file.manual.clone(),
            after: said(file.after.id(), Vec::new()),
            command: file.command(path),
        }
    }
}

/// The answers of the system.
#[derive(Clone, Debug)]
pub struct System {
    /// The bytes of memory that programs can still have.
    pub free_memory: fn() -> Option<u64>,
    /// Whether AI clients reach the file at a path, as Atlas has it.
    pub reached: fn(&Path) -> bool,
    /// The files that Dukovo knows, if the system has a table of them.
    pub files: Option<Arc<Table>>,
}

impl System {
    /// The system this runs on.
    #[must_use]
    pub fn of_computer() -> System {
        System {
            free_memory: sizes::free_memory,
            reached: |path| {
                // Where the links lead is what counts.
                let path = path.canonicalize().ok();
                let path = path.as_deref().and_then(Path::to_str);
                path.zip(home()).is_some_and(|(path, home)| Reach::new(home).file(path).is_ok())
            },
            files: table(),
        }
    }

    /// What Dukovo knows of the file at `path`.
    #[must_use]
    pub fn known(&self, path: &Path) -> Option<Known> {
        let path = path.to_str()?;
        let file = self.files.as_ref()?.find(path, home().as_deref())?;
        Some(Known::of(file, path))
    }
}

fn home() -> Option<String> {
    std::env::home_dir()?.into_os_string().into_string().ok()
}

/// The system's table. The tests of `text-checks` read it too, so one that
/// cannot be used is in no release.
fn table() -> Option<Arc<Table>> {
    let text = std::fs::read_to_string(KNOWN_PATH).ok()?;
    match Table::from_toml(&text) {
        Ok(known) => Some(Arc::new(known)),
        Err(why) => {
            eprintln!("text-editor: {KNOWN_PATH}: {why}");
            None
        }
    }
}
