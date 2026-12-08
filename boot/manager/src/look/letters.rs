// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words set in a face: measured, cut to fit a room, broken into lines and
//! drawn.
//!
//! The pen moves by each glyph's advance and the face's kerning for the
//! pair, in 64ths of a pixel; each glyph is drawn at the whole pixel
//! nearest to its pen, as `ob` drew it. A character the face lacks is
//! drawn as `?`.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use radix_look::Rgb;

use super::shapes::Canvas;
use crate::sheet::{Face, Glyph};

/// What stands in the place of a character the face lacks.
const MISSING: char = '?';

/// What ends a line that is cut short.
const CUT: &str = "\u{2026}";

/// What every face holds, whatever its words: the stand-in for a character
/// it lacks and the cut.
pub const ALWAYS: [char; 2] = [MISSING, '\u{2026}'];

/// Calls `each` with the glyph of each character of `words` and where its
/// pen stands in 64ths of a pixel from the start; gives the width.
fn walk<'a>(face: &Face<'a>, words: &str, mut each: impl FnMut(&Glyph<'a>, i32)) -> i32 {
    let mut pen = 0;
    let mut before = None;
    for character in words.chars() {
        let shown = if face.glyph(character).is_some() { character } else { MISSING };
        let Some(glyph) = face.glyph(shown) else { continue };
        if let Some(before) = before {
            pen += i32::from(face.kern(before, shown));
        }
        each(glyph, pen);
        pen += i32::from(glyph.advance);
        before = Some(shown);
    }
    pen
}

/// How wide `words` are, in 64ths of a pixel.
pub fn width(face: &Face<'_>, words: &str) -> i32 {
    walk(face, words, |_, _| {})
}

/// Draws `words` with the left end of their pen at `x` (in 64ths of a
/// pixel) on the line at `baseline`, only in `columns`.
pub fn draw(
    canvas: &mut Canvas<'_>,
    face: &Face<'_>,
    (x, baseline): (i32, i32),
    words: &str,
    color: Rgb,
    columns: &Range<i32>,
) {
    walk(face, words, |glyph, pen| {
        let left = ((x + pen + 32) >> 6) + i32::from(glyph.left);
        canvas.mask(&glyph.mask, left, baseline - i32::from(glyph.top), color, columns);
    });
}

/// `words` as they fit in `room` 64ths of a pixel: whole, or the most of
/// their start that leaves room for the cut, which is `…`.
pub fn fit<'t>(face: &Face<'_>, words: &'t str, room: i32) -> Cow<'t, str> {
    if width(face, words) <= room {
        return Cow::Borrowed(words);
    }
    let cut = width(face, CUT);
    let mut kept = 0;
    for (at, character) in words.char_indices() {
        let end = at + character.len_utf8();
        if width(face, &words[..end]) + cut > room {
            break;
        }
        kept = end;
    }
    if kept == 0 && cut > room {
        return Cow::Borrowed("");
    }
    Cow::Owned(String::from(words[..kept].trim_end()) + CUT)
}

/// `words` broken between words into lines no wider than `room` 64ths of
/// a pixel. A word wider than that is cut.
pub fn wrap(face: &Face<'_>, words: &str, room: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in words.split_whitespace() {
        let word = fit(face, word, room);
        let joined =
            if line.is_empty() { String::from(&*word) } else { line.clone() + " " + &word };
        if !line.is_empty() && width(face, &joined) > room {
            lines.push(core::mem::replace(&mut line, String::from(&*word)));
        } else {
            line = joined;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}
