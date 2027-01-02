// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the picker in the 12 variants, as the controls' are (see
//! `controls::golden`), with emoji that the test font has.

use super::layer::{Glyph, ListLine, overlay};
use crate::controls::golden::sheets;
use crate::element::Element;
use crate::layout::Size;
use crate::{IntoElement, Text, text};

#[test]
fn the_picker_shows_emoji_in_colors() {
    let glyph = |text: &str, chosen: bool| Glyph {
        text: text.to_owned(),
        name: text.to_owned(),
        description: None,
        chosen,
    };
    let cells = |all: &[&str]| all.iter().map(|text| glyph(text, *text == "🎉")).collect();
    let flags = ["🇩🇪", "🇯🇵", "🏳\u{FE0F}\u{200D}🌈", "🚀", "🔥", "\u{2764}\u{FE0F}"];
    let lines = vec![
        ListLine::Title("People".to_owned()),
        ListLine::Cells(cells(&[
            "😀",
            "😂",
            "😍",
            "👋",
            "👍\u{1F3FD}",
            "🎉",
            "👨\u{200D}👩\u{200D}👧",
        ])),
        ListLine::Title("Flags and more".to_owned()),
        ListLine::Cells(cells(&flags)),
        ListLine::Title("Arrows".to_owned()),
        ListLine::Cells(cells(&["←", "→", "⇒", "∀", "■", "★"])),
    ];
    let tones = vec![glyph("👋", true), glyph("👋\u{1F3FD}", false)];
    let names = ("Emoji".to_owned(), "Skin".to_owned());
    let field: Element<()> = text(Text::verbatim("Find an emoji")).into_element();
    let node = overlay(330.0, names, field, tones, lines);
    sheets("emoji-picker", Size::new(330.0, 270.0), &Element::<()>::from_rc(node));
}
