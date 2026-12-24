// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Follows the files of an app's project, builds the app when they change
//! and says what came of it (ADR 1247). `dukovo preview` shows the programs
//! it gives on the developer's own computer, and `dukovo run --watch` runs
//! them on a Dukovo.
//!
//! What counts as a change is what a file holds, and what a change means
//! follows from what the last program was built from: a picture in the code
//! is code, a page the app reads when it runs is not, and a `README` is
//! neither ([`News`] says which). A save during a build is built when that
//! ends, files saved within 50 ms are one change, and files that are again
//! what the running program was built from stop the build.
//!
//! What the built programs show is asked for here too: the previews
//! ([`previews`]) and their golden pictures ([`pictures`]).
#![forbid(unsafe_code)]

pub mod alive;
mod files;
mod inputs;
mod job;
mod kept;
mod kind;
mod notices;
mod once;
pub mod pictures;
pub mod previews;
mod problem;
mod steps;
#[cfg(test)]
mod testing;
mod turn;
mod variants;
mod watch;

use std::io;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use app_build::cargo::{Cargo, Package};
use app_build::kit::Kit;
use serde::{Deserialize, Serialize};

pub use once::{Built, build_once};
pub use problem::{Level, Problem};
pub use variants::variants;
pub use watch::Watch;

/// An app, and the SDK it is built with. `dukovo preview` says it to the
/// program of its window as JSON, in [`Opening`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// The folder with the app's `bundle.toml`.
    pub folder: PathBuf,
    /// The SDK's package.
    pub kit: Kit,
    /// The folder of the SDK's toolchain.
    pub toolchain: PathBuf,
    /// The program rustc is run through, which is `dukovo`.
    pub wrapper: PathBuf,
    /// The app's package.
    pub package: Package,
}

impl Project {
    /// Cargo for the app.
    #[must_use]
    pub fn cargo(&self) -> Cargo<'_> {
        Cargo {
            kit: &self.kit,
            toolchain: &self.toolchain,
            wrapper: &self.wrapper,
            package: &self.package,
        }
    }
}

/// What `dukovo preview` gives the program of its window, as its one
/// argument.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opening {
    /// The app.
    pub project: Project,
    /// The folder with Dukovo's fonts, icons and time zones.
    pub resources: PathBuf,
    /// Where the window keeps what the person chose in it.
    pub data: PathBuf,
    /// The preview to show first, by its name.
    pub preview: Option<String>,
}

impl Opening {
    /// It as an argument.
    ///
    /// # Errors
    ///
    /// When the path of a file has letters that are no Unicode.
    pub fn argument(&self) -> io::Result<String> {
        Ok(serde_json::to_string(self)?)
    }

    /// The one that `argument` is.
    ///
    /// # Errors
    ///
    /// When it is none.
    pub fn of_argument(argument: &str) -> io::Result<Opening> {
        Ok(serde_json::from_str(argument)?)
    }
}

/// What is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// The app's test programs for this computer, which hold its previews.
    Previews,
    /// The app's own program, for this computer.
    Program,
    /// The app's own program, for a Dukovo.
    ForDukovo,
}

/// What a watch says. Every path in it is whole.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The folder tells nobody of its changes, so it is looked at each
    /// second.
    Polled,
    /// A crate the app takes was moved to the version that Dukovo needs, as
    /// `libc 0.2.180 to 0.2.186`, in the project's `Cargo.lock`.
    Moved(String),
    /// A build begins, for these files; for none when it is the first, or
    /// was asked for.
    Building {
        /// What changed since the last build began.
        files: Vec<PathBuf>,
        /// When the first of them was saved.
        saved: SystemTime,
    },
    /// What Cargo does, as a line of its own: `   Compiling serde v1.0.229`.
    /// The first build compiles every crate, which takes minutes.
    Said(String),
    /// Files changed that the app reads when it runs: words, pictures,
    /// `bundle.toml`. What changed the code too, as English words do, is in
    /// a [`News::Building`] just before this.
    Assets {
        /// The files.
        files: Vec<PathBuf>,
        /// When the first of them was saved.
        saved: SystemTime,
    },
    /// The build ended well.
    Built {
        /// What it built. The files stay as they are until the second build
        /// after this one ends, or the watch does.
        programs: Vec<PathBuf>,
        /// When the first change that it holds was saved.
        saved: SystemTime,
        /// How long it took.
        took: Duration,
        /// What the compiler says to look at, in the developer's own code.
        warnings: Vec<Problem>,
    },
    /// The code does not build, or the project cannot be read.
    Failed {
        /// What is wrong: the errors, then the warnings.
        problems: Vec<Problem>,
        /// When the first change was saved.
        saved: SystemTime,
    },
    /// The last program holds what the files do: they are again as they were
    /// when it was built, or what changed is no part of it.
    Unchanged,
}
