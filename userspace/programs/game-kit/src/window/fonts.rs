// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The letters a game writes in: the desktop's fonts.
//!
//! They are the files beneath `/system/resources/fonts`, which every
//! sandbox sees, in the family the built-in theme names, as the desktop
//! writes its own words (ADR 0873). Where they are not installed the
//! game writes in the consoles' letters, which every build has, so that
//! a game is playable without them and a test that compares bytes needs
//! no font.

use std::path::Path;
use std::rc::Rc;

use window_frame::letters::{Fixed, Fonts, Letters};
use window_frame::theme::Source;

/// Where the image keeps its fonts, a directory for each typeface.
pub const FONTS: &str = "/system/resources/fonts";

/// The desktop's fonts, or the consoles' letters when they are not
/// installed, which is said once on standard error.
#[must_use]
pub fn letters() -> Rc<dyn Letters> {
    letters_in(Path::new(FONTS))
}

/// The fonts beneath `folder`, or the consoles' letters.
fn letters_in(folder: &Path) -> Rc<dyn Letters> {
    match Fonts::load(folder, &Source::built_in().fonts()) {
        Ok(fonts) => Rc::new(fonts),
        Err(why) => {
            eprintln!("game-kit: {why}; words are written in the consoles' letters");
            Rc::new(Fixed::new())
        }
    }
}

#[cfg(test)]
mod tests {
    use window_frame::letters::Face;

    use super::*;

    #[test]
    fn a_folder_with_no_fonts_gives_the_consoles_letters() {
        let letters = letters_in(Path::new("/nonexistent/fonts"));
        let face = Face::plain(150);
        // The consoles' letters are eight by sixteen at every size.
        assert_eq!(letters.rows(face), 16);
        assert_eq!(letters.width(face, "Play"), 32);
    }
}
