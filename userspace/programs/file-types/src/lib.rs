// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What kind of file a file is, and what may be done with it.
//!
//! The kinds are the system's own list, the folder [`DIR`] (types(5)). Each
//! has a media type for its name, words for a person, an icon, the endings
//! of its files and how they begin (ADR 0760). [`system`] reads the list
//! once for a program:
//!
//! ```no_run
//! let kinds = file_types::system();
//! let kind = kinds.by_name("Holiday.JPG").expect("the list has pictures");
//! assert_eq!((kind.name(), kind.words()), ("image/jpeg", "JPEG picture"));
//! assert_eq!(kinds.class_of("Holiday.JPG").word(), "picture");
//! ```
//!
//! **The name decides first.** The bytes a file begins with are asked where
//! its name says nothing, and to say truly of a script what it would run.
//! Of an open file its first [`HEAD`] bytes are compared at fixed places,
//! and parsed by nothing.
//!
//! [`opening`] says what a double press on a file does. No answer of it is
//! that something starts. [`marks`] has the mark of a file that came from
//! elsewhere (ADR 1228), and [`Look`] all of this for an open file.

mod first_bytes;
mod kinds;
mod look;
pub mod marks;
mod opening;

use std::path::Path;
use std::sync::OnceLock;

pub use first_bytes::HEAD;
pub use kinds::{Acts, Class, Kind, Kinds};
pub use look::Look;
pub use opening::{Opening, opening};

/// Where the system's list is, in the sealed image.
pub const DIR: &str = "/system/resources/types";

/// The type of plain text, which every text is a kind of.
pub const TEXT: &str = "text/plain";

/// The type of a script that no kind of the list runs.
pub const SCRIPT: &str = "text/x-script";

/// The type of any file: what is opened by who opens everything.
pub const ANYTHING: &str = "application/octet-stream";

/// The system's list, read at the first call.
///
/// A list that does not read is said on standard error and is empty: no
/// file has a kind then, and [`opening`] starts and installs nothing.
#[must_use]
pub fn system() -> &'static Kinds {
    static SYSTEM: OnceLock<Kinds> = OnceLock::new();
    // Tests on another system read the list the image is made from.
    #[cfg(target_os = "radix")]
    let folder = Path::new(DIR);
    #[cfg(not(target_os = "radix"))]
    let folder = &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../types");
    SYSTEM.get_or_init(|| {
        Kinds::read(folder).unwrap_or_else(|why| {
            eprintln!("the list of kinds of files: {why}");
            Kinds::default()
        })
    })
}
