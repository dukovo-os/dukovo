// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A screen of cells, as large as the terminal, which the pages are drawn
//! on and the terminal is then made to show.

use std::fmt;

/// How a cell looks, in the terminal's own colors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Paint {
    /// The terminal's text.
    #[default]
    Plain,
    /// A heading or a chosen word.
    Bold,
    /// What cannot be chosen, and the dark.
    Dim,
    /// The button that Enter presses.
    Button,
    /// Leaf, and what grows.
    Leaf,
    /// River and water.
    River,
    /// The berry.
    Berry,
    /// The golden berry and the gates.
    Gold,
    /// A snake's head.
    Head,
}

/// One cell. Every character drawn is one column wide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    /// What stands there.
    pub letter: char,
    /// How it looks.
    pub paint: Paint,
}

const BLANK: Glyph = Glyph { letter: ' ', paint: Paint::Plain };

/// The cells of a terminal, row by row. Shown as text, it is its letters
/// without their paint, each row without the spaces at its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    width: u16,
    height: u16,
    glyphs: Vec<Glyph>,
}

impl Screen {
    /// An empty screen.
    #[must_use]
    pub fn new(width: u16, height: u16) -> Screen {
        let glyphs = vec![BLANK; usize::from(width) * usize::from(height)];
        Screen { width, height, glyphs }
    }

    /// The columns and rows.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    /// The cell at column `x` of row `y`, blank outside the screen.
    #[must_use]
    pub fn glyph(&self, x: u16, y: u16) -> Glyph {
        self.index(x, y).map_or(BLANK, |at| self.glyphs[at])
    }

    fn index(&self, x: u16, y: u16) -> Option<usize> {
        (x < self.width && y < self.height)
            .then(|| usize::from(y) * usize::from(self.width) + usize::from(x))
    }

    /// Writes `text` from column `x` of row `y`, cut at the screen's edge,
    /// and returns the column after it.
    pub(super) fn write(&mut self, x: u16, y: u16, text: &str, paint: Paint) -> u16 {
        let mut x = x;
        for letter in text.chars().filter(|letter| !letter.is_control()) {
            if let Some(at) = self.index(x, y) {
                self.glyphs[at] = Glyph { letter, paint };
            }
            x = x.saturating_add(1);
        }
        x
    }
}

impl fmt::Display for Screen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for row in self.glyphs.chunks(usize::from(self.width.max(1))) {
            let row: String = row.iter().map(|glyph| glyph.letter).collect();
            writeln!(f, "{}", row.trim_end())?;
        }
        Ok(())
    }
}

/// `text` as lines of at most `width` letters, broken between words.
pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}
