// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stood before a switch of the desktop took its place, so that turning
//! it back gives that again: the theme that high contrast replaces, and the
//! size of bars and words that "Larger text" off leaves. Quick settings and
//! Settings share it, one small file for each below the person's home.
//!
//! Whoever changes one of the two keys says so with [`changed`], which keeps
//! or forgets what there is. A memory is read only while the switch holds the
//! key, so one that is left over does nothing otherwise.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::hours::BY_TIME;
use crate::{read_within, replace};

/// The most bytes read of a memory, which is one word.
const WORD_MOST: u64 = 64;

/// What is remembered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// `look.theme` before high contrast.
    Theme,
    /// `look.size` before "Larger text" was turned off.
    Size,
}

impl Kept {
    /// The key of windowd.json(5) that it is a value of.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Kept::Theme => "look.theme",
            Kept::Size => "look.size",
        }
    }

    /// The word of the key that takes the place of what is kept.
    #[must_use]
    pub fn away(self) -> &'static str {
        match self {
            Kept::Theme => "high-contrast",
            Kept::Size => "normal",
        }
    }

    /// The words that can be kept, the first of which stands for a memory
    /// that there is none of.
    fn words(self) -> &'static [&'static str] {
        match self {
            Kept::Theme => &["dark", "light", BY_TIME],
            Kept::Size => &["larger", "largest"],
        }
    }

    fn file(self, home: &Path) -> PathBuf {
        let name = match self {
            Kept::Theme => "theme-before-contrast",
            Kept::Size => "size-before-normal",
        };
        home.join(".local/state/settings-file").join(name)
    }

    /// What the key is to be once [`Kept::away`] leaves it: what was
    /// remembered below `home`, or the dark theme and the larger size.
    #[must_use]
    pub fn back(self, home: &Path) -> &'static str {
        let kept = read_within(&self.file(home), WORD_MOST).ok().flatten();
        let words = self.words();
        kept.and_then(|kept| words.iter().find(|word| **word == kept)).unwrap_or(&words[0])
    }
}

/// Notes that the key of `kept` goes from `from` to `to`: what
/// [`Kept::away`] takes the place of is remembered below `home`, and the
/// memory is taken away as the key leaves it.
///
/// # Errors
///
/// Why the memory could not be written or removed.
pub fn changed(home: &Path, kept: Kept, from: &str, to: &str) -> io::Result<()> {
    let words = kept.words();
    if to == kept.away() && words.contains(&from) {
        replace(&kept.file(home), from.as_bytes())
    } else if from == kept.away() && words.contains(&to) {
        match fs::remove_file(kept.file(home)) {
            Err(why) if why.kind() != io::ErrorKind::NotFound => Err(why),
            _ => Ok(()),
        }
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_replaced_comes_back_until_the_key_leaves_by_any_way() {
        let home = std::env::temp_dir().join(format!("before-{}", std::process::id()));
        for (kept, was) in [(Kept::Theme, BY_TIME), (Kept::Size, "largest")] {
            changed(&home, kept, was, kept.away()).unwrap();
            assert_eq!(kept.back(&home), was);
            changed(&home, kept, kept.away(), was).unwrap();
            assert_eq!(kept.back(&home), kept.words()[0]);
        }
        fs::write(Kept::Theme.file(&home), "pink").unwrap();
        assert_eq!(Kept::Theme.back(&home), "dark");
        let _ = fs::remove_dir_all(&home);
    }
}
