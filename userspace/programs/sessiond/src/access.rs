// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The accessibility menu's switches, kept for the sign-in screen
//! (section 4.13 of the design): one line an aid that is on, its word
//! (`screen-reader`, `magnifier`, `high-contrast`, `larger-text`,
//! `sticky-keys`). What is on at a sign-in is told to the new session's
//! window server, and the person's own settings take over after that. Who
//! reads the screens is told whenever it changes ([`crate::link`]): the
//! screen reader is the computer's, not the account's.

use std::io;
use std::path::Path;

use display::loan::Ask;
use session_screens::view::Aid;

/// The file, in sessiond's state folder.
pub const FILE: &str = "/system/state/sessiond/access";

/// Which aids are on, in [`Aid::ALL`]'s order.
pub type Aids = [bool; 5];

/// The aids `text` says are on. A word not known is passed over.
pub fn parse(text: &str) -> Aids {
    let mut aids = [false; 5];
    for aid in text.lines().filter_map(|line| Aid::of(line.trim())) {
        aids[aid.index()] = true;
    }
    aids
}

/// The text of `aids`.
pub fn text(aids: Aids) -> String {
    let on = Aid::ALL.into_iter().filter(|aid| aids[aid.index()]);
    on.map(|aid| [aid.word(), "\n"].concat()).collect()
}

/// The aids the file at `path` says are on; none without it.
pub fn read(path: &Path) -> Aids {
    std::fs::read_to_string(path).map_or_default(|text| parse(&text))
}

/// Writes `aids` to the file at `path`, whole or not at all.
///
/// # Errors
///
/// What writing the file and renaming it fail with.
pub fn write(path: &Path, aids: Aids) -> io::Result<()> {
    let new = path.with_extension("new");
    std::fs::write(&new, text(aids))?;
    std::fs::rename(&new, path)
}

/// What consoled(8) is still to be told of the screen reader's service,
/// which it starts and stops for sessiond. consoled is away for a moment when
/// it is started again, and sessiond starts with what the file has.
#[derive(Debug, Default)]
pub struct Voice {
    asked: Option<bool>,
}

impl Voice {
    /// The service is to run, or not.
    pub fn ask(&mut self, on: bool) {
        self.asked = Some(on);
    }

    /// Tells consoled what was asked last, by `tell`, which says whether
    /// consoled was there to hear it.
    pub fn settle(&mut self, tell: impl FnOnce(&Ask) -> bool) {
        if self.asked.is_some_and(|on| tell(&Ask::Reader(on))) {
            self.asked = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consoled_is_told_the_reader_s_last_change_once_when_it_is_there() {
        let mut voice = Voice::default();
        voice.settle(|_| panic!("nothing was asked"));
        voice.ask(true);
        voice.settle(|_| false);
        voice.ask(false);
        let mut told = Vec::new();
        for _ in 0..2 {
            voice.settle(|ask| {
                told.push(ask.clone());
                true
            });
        }
        assert_eq!(told, [Ask::Reader(false)]);
    }

    #[test]
    fn the_aids_on_are_kept_and_read_back() {
        let mut aids = [false; 5];
        aids[Aid::Magnifier.index()] = true;
        aids[Aid::StickyKeys.index()] = true;
        assert_eq!(text(aids), "magnifier\nsticky-keys\n");
        assert_eq!(parse(&text(aids)), aids);
        assert_eq!(parse("zoom\n screen-reader \n"), {
            let mut only = [false; 5];
            only[Aid::ScreenReader.index()] = true;
            only
        });
        let folder = std::env::temp_dir().join(format!("sessiond-access-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("access");
        assert_eq!(read(&file), [false; 5]);
        write(&file, aids).unwrap();
        assert_eq!(read(&file), aids);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
