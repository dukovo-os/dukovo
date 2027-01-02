// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The answers of Help to what is asked for in the search box. They are read
//! from the pages that Help itself has, by the same crate, so both find the
//! same ones. A computer whose pages cannot be read has none here, which Help
//! says when it is opened.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use help_pack::{Kind, Pack, Page};

/// How many answers show under the settings that were found: more would push
/// the settings out of sight.
const SHOWN: usize = 3;

/// How many pages are looked at for them, as chapters and man pages are found
/// among the answers.
const LOOKED_AT: usize = 60;

/// The pages of Help, once they were read.
#[derive(Clone, Default)]
pub struct Answers(Option<Arc<Pack>>);

impl Answers {
    /// The pages in the file `path`, for a thread that may wait.
    pub(crate) fn read(path: &Path) -> Answers {
        let pack = std::fs::read(path).map_err(|why| why.to_string());
        let pack = pack.and_then(|bytes| Pack::read(bytes).map_err(|why| why.to_string()));
        if let Err(why) = &pack {
            eprintln!("settings: reading {}: {why}", path.display());
        }
        Answers(pack.ok().map(Arc::new))
    }

    /// The answers to `asked`, the best first.
    pub(crate) fn to(&self, asked: &str) -> Vec<&Page> {
        let found = self.0.iter().flat_map(|pack| pack.search(asked, LOOKED_AT));
        found.filter(|page| page.kind == Kind::Answer).take(SHOWN).collect()
    }
}

/// Two are the same where they were read at once.
impl PartialEq for Answers {
    fn eq(&self, other: &Answers) -> bool {
        match (&self.0, &other.0) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        }
    }
}

impl fmt::Debug for Answers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_some() { "Answers" } else { "no Answers" })
    }
}
