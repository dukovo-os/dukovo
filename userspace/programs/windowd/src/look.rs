// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What windowd draws its own things with (windowd(1), LOOKS).

use std::path::Path;
use std::rc::Rc;

use window_frame::Theme;
use window_frame::letters::{Fixed, Fonts, Letters};
use window_frame::theme::Source;

/// Where the desktop's fonts are.
const FONTS: &str = "/system/resources/fonts";

/// The theme as the settings have it, and the letters the words of
/// frames, panels and banners are written in.
#[derive(Clone, Debug)]
pub struct Dress {
    /// The sizes and the colours.
    pub theme: Theme,
    /// The letters.
    pub letters: Rc<dyn Letters>,
}

impl Default for Dress {
    /// The theme that is built in, as it is designed, with the
    /// consoles' letters.
    fn default() -> Dress {
        Dress { theme: Theme::basic(), letters: Rc::new(Fixed::new()) }
    }
}

impl Dress {
    /// The theme that is built in, with the letters of the fonts the
    /// system has: the family the theme names, or the consoles'
    /// letters, with a line that says why, where it is not installed.
    pub fn installed() -> Dress {
        let named = Source::built_in().fonts();
        let letters: Rc<dyn Letters> = match Fonts::load(Path::new(FONTS), &named) {
            Ok(fonts) => Rc::new(fonts),
            Err(why) => {
                eprintln!("desktop: {why}; words are written in the consoles' letters");
                Rc::new(Fixed::new())
            }
        };
        Dress { theme: Theme::basic(), letters }
    }
}
