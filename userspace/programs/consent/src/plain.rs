// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a program chose, made fit to stand among the system's words.

/// `text` on one line, as a card shows it: a line break or a tab is a
/// space, any other control character is written as the escape a
/// programmer reads (`\u{1b}`), and a character that only formats is left
/// out, so no name reorders, hides or imitates the card's own words.
pub fn plain(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for character in text.chars() {
        if shown_as_is(character) {
            shown.push(character);
        } else if character.is_whitespace() {
            shown.push(' ');
        } else if character.is_control() {
            shown.extend(character.escape_unicode());
        }
    }
    shown
}

/// Whether `character` of a program's words shows as it is: not a
/// control, a line or paragraph separator, nor a character that formats,
/// as the marks that turn the direction of text or join or part letters
/// unseen do.
pub fn shown_as_is(character: char) -> bool {
    // Unicode's characters of the general category Cf, Format, and the
    // separators of lines and paragraphs.
    let unseen = matches!(
        u32::from(character),
        0xAD | 0x600..=0x605
            | 0x61C
            | 0x6DD
            | 0x70F
            | 0x890..=0x891
            | 0x8E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x2028..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    );
    !character.is_control() && !unseen
}
