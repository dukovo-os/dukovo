// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The accessibility menu's switches, kept for the sign-in screen
//! (section 4.13 of the design): one line an aid that is on, its word
//! (`screen-reader`, `magnifier`, `high-contrast`, `larger-text`,
//! `sticky-keys`). What is on at a sign-in is told to the new session's
//! window server, and the person's own settings take over after that.

use std::io;
use std::path::Path;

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

#[cfg(test)]
mod tests {
    use super::*;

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
