// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a file is that does something itself, looked at before anything of
//! that happens (ADR 1228): what is in it says so and not its name alone,
//! and its marks say where it came from.

use std::fs::File;
use std::io;
use std::os::unix::fs::OpenOptionsExt;

use dukui::format;
use dukui::prelude::*;
use file_kit::kinds::{self, Kind};
use file_kit::list::What;
use file_kit::names::Name;
use file_types::marks::Origin;
use file_types::{Acts, Look, Opening, TEXT, system};
use file_work::split;

use crate::common::Common;
use crate::words;

/// A file, as it is before it is opened.
#[derive(Clone, Debug, PartialEq)]
pub struct First {
    /// Its path.
    pub path: String,
    /// Its name.
    pub name: Name,
    /// Its kind, by what is in it.
    pub kind: Kind,
    /// Its size in bytes.
    pub size: u64,
    /// Where it came from, if it is marked.
    pub origin: Option<Origin>,
    /// When it came here.
    pub since: DateTime,
    /// What opening it does.
    pub opening: Opening,
    /// The address in it, if it is a link in a file.
    pub link: Option<String>,
}

impl First {
    /// Looks at the file at `path`.
    ///
    /// # Errors
    ///
    /// When it cannot be read.
    pub fn read(path: String) -> io::Result<First> {
        let name = split(&path).map_or(path.as_str(), |(_, name)| name).to_owned();
        // It may be a pipe by now, which keeps whoever opens it waiting.
        let file = File::options().read(true).custom_flags(libc::O_NONBLOCK).open(&path)?;
        let facts = file.metadata()?;
        if !facts.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let look = Look::at(system(), &file, &name)?;
        Ok(First {
            kind: look.kind.map_or_else(|| kinds::of(&name, What::File, None), Kind::Known),
            size: facts.len(),
            // Not every drive keeps when a file was made.
            since: facts.created().or_else(|_| facts.modified())?.into(),
            origin: look.origin,
            opening: look.opening,
            link: look.link,
            name: name.into(),
            path,
        })
    }

    /// Whether it is text, which can be looked at.
    #[must_use]
    pub fn reads(&self) -> bool {
        let Kind::Known(kind) = self.kind else { return false };
        system().opened_as(kind.name()).iter().any(|name| name == TEXT)
    }

    /// Whether it is code that programs load, and no program.
    #[must_use]
    pub fn is_library(&self) -> bool {
        matches!(self.kind, Kind::Known(kind) if kind.acts() == Some(Acts::Library))
    }

    /// Whether the person is asked once more before it runs.
    #[must_use]
    pub fn asks_first(&self) -> bool {
        self.origin.as_ref().is_some_and(Origin::asks_first)
    }

    /// Its kind, its size and where it came from, as sentences.
    #[must_use]
    pub fn says(&self, common: &Common) -> Text {
        let size = format::file_size(self.size);
        let is = t!("atlas-first-is", kind = self.kind.words(), size = size);
        match &self.origin {
            Some(origin) => {
                let from = words::came_from(origin, self.since, dukui::system::now(), common);
                t!("atlas-first-came", is = is, from = from)
            }
            None => is,
        }
    }
}
