// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which scripts a face covers: the blocks of each script DukUI chooses
//! fallback fonts for, and a few common letters of each that a face must
//! mostly have.
//!
//! A code point's script is found by its block, which is close enough
//! for this purpose: a face is only counted for a script once it has most
//! of the script's letters below, so a stray symbol in a block decides
//! nothing.
//!
//! Symbols and emoji are of no script and have a tag of ISO 15924 each. A
//! face is one for symbols (`Zsym`) when it has most of the common signs of
//! one kind: arrows, mathematics, or shapes and marks. The few signs of
//! mathematics that nearly every face has are not among them. It is one for
//! emoji (`Zsye`) when it paints most of the common emoji in colors, and not
//! when it has them as plain letters.

/// The tag of a face for emoji, which it paints in colors.
pub const EMOJI: [u8; 4] = *b"Zsye";

/// The tag of a face for symbols: arrows, signs of mathematics, shapes or
/// marks.
pub const SYMBOLS: [u8; 4] = *b"Zsym";

/// A script the index records: its ISO 15924 tag, the blocks of its
/// letters, and letters common in its writing.
pub(crate) struct Script {
    /// Several entries of [`SCRIPTS`] have the same tag when a face with the
    /// letters of any one of them is one for the script.
    pub(crate) tag: [u8; 4],
    blocks: &'static [(u32, u32)],
    letters: &'static [u32],
}

impl Script {
    /// Whether `has` holds most of the script's letters.
    pub(crate) fn covered(&self, has: impl Fn(u32) -> bool) -> bool {
        has_most(self.letters, has)
    }
}

/// The scripts, in the order of their blocks.
pub(crate) const SCRIPTS: &[Script] = &[
    script(
        *b"Latn",
        &[(0x41, 0x5A), (0x61, 0x7A), (0xC0, 0x24F), (0x1E00, 0x1EFF)],
        &[0x41, 0x45, 0x52, 0x5A, 0x61, 0x65, 0x6E, 0x7A],
    ),
    script(
        *b"Grek",
        &[(0x370, 0x3FF), (0x1F00, 0x1FFF)],
        &[0x391, 0x392, 0x393, 0x3A9, 0x3B1, 0x3B2, 0x3B3, 0x3C9],
    ),
    script(*b"Cyrl", &[(0x400, 0x52F)], &[0x410, 0x411, 0x416, 0x42F, 0x430, 0x431, 0x436, 0x44F]),
    script(*b"Armn", &[(0x531, 0x58F)], &[0x531, 0x532, 0x533, 0x561, 0x562, 0x563]),
    script(*b"Hebr", &[(0x590, 0x5FF)], &[0x5D0, 0x5D1, 0x5D2, 0x5D3, 0x5D4, 0x5E9, 0x5EA]),
    script(
        *b"Arab",
        &[(0x600, 0x6FF), (0x750, 0x77F), (0x8A0, 0x8FF), (0xFB50, 0xFDFF), (0xFE70, 0xFEFF)],
        &[0x627, 0x628, 0x62A, 0x62C, 0x62F, 0x631, 0x633, 0x639, 0x644, 0x645, 0x646, 0x64A],
    ),
    script(*b"Syrc", &[(0x700, 0x74F)], &[0x710, 0x712, 0x713, 0x715]),
    script(*b"Thaa", &[(0x780, 0x7BF)], &[0x780, 0x781, 0x782, 0x783]),
    script(*b"Deva", &[(0x900, 0x97F)], &[0x905, 0x915, 0x917, 0x924, 0x928, 0x92E, 0x930, 0x938]),
    script(*b"Beng", &[(0x980, 0x9FF)], &[0x985, 0x995, 0x997, 0x9A4, 0x9A8, 0x9AE, 0x9B0, 0x9B8]),
    script(*b"Guru", &[(0xA00, 0xA7F)], &[0xA05, 0xA15, 0xA17, 0xA24, 0xA28, 0xA2E, 0xA30, 0xA38]),
    script(*b"Gujr", &[(0xA80, 0xAFF)], &[0xA85, 0xA95, 0xA97, 0xAA4, 0xAA8, 0xAAE, 0xAB0, 0xAB8]),
    script(*b"Orya", &[(0xB00, 0xB7F)], &[0xB05, 0xB15, 0xB17, 0xB24, 0xB28, 0xB2E, 0xB30, 0xB38]),
    script(*b"Taml", &[(0xB80, 0xBFF)], &[0xB85, 0xB95, 0xB99, 0xBA4, 0xBA8, 0xBAE, 0xBB0, 0xBB8]),
    script(*b"Telu", &[(0xC00, 0xC7F)], &[0xC05, 0xC15, 0xC17, 0xC24, 0xC28, 0xC2E, 0xC30, 0xC38]),
    script(*b"Knda", &[(0xC80, 0xCFF)], &[0xC85, 0xC95, 0xC97, 0xCA4, 0xCA8, 0xCAE, 0xCB0, 0xCB8]),
    script(*b"Mlym", &[(0xD00, 0xD7F)], &[0xD05, 0xD15, 0xD17, 0xD24, 0xD28, 0xD2E, 0xD30, 0xD38]),
    script(*b"Sinh", &[(0xD80, 0xDFF)], &[0xD85, 0xD9A, 0xD9C, 0xDAD, 0xDB1, 0xDB8, 0xDBB, 0xDC3]),
    script(*b"Thai", &[(0xE00, 0xE7F)], &[0xE01, 0xE02, 0xE04, 0xE07, 0xE08, 0xE19, 0xE21, 0xE2A]),
    script(*b"Laoo", &[(0xE80, 0xEFF)], &[0xE81, 0xE82, 0xE84, 0xE87, 0xE88, 0xE99, 0xEA1, 0xEAA]),
    script(*b"Tibt", &[(0xF00, 0xFFF)], &[0xF40, 0xF41, 0xF42, 0xF44, 0xF45, 0xF53, 0xF58, 0xF66]),
    script(
        *b"Mymr",
        &[(0x1000, 0x109F)],
        &[0x1000, 0x1001, 0x1002, 0x1004, 0x1005, 0x1014, 0x1019, 0x101E],
    ),
    script(
        *b"Geor",
        &[(0x10A0, 0x10FF), (0x2D00, 0x2D2F)],
        &[0x10D0, 0x10D1, 0x10D2, 0x10D3, 0x10D4, 0x10D5],
    ),
    script(
        *b"Hang",
        &[(0x1100, 0x11FF), (0x3130, 0x318F), (0xAC00, 0xD7AF)],
        &[0xAC00, 0xB098, 0xB2E4, 0xB77C, 0xB9C8, 0xBC14, 0xC0AC, 0xC544],
    ),
    script(
        *b"Ethi",
        &[(0x1200, 0x139F)],
        &[0x1200, 0x1208, 0x1210, 0x1218, 0x1220, 0x1228, 0x1230, 0x1260],
    ),
    script(*b"Cher", &[(0x13A0, 0x13FF)], &[0x13A0, 0x13A1, 0x13A2, 0x13A3]),
    script(
        *b"Khmr",
        &[(0x1780, 0x17FF)],
        &[0x1780, 0x1781, 0x1782, 0x1784, 0x1785, 0x1793, 0x1798, 0x179F],
    ),
    script(*b"Mong", &[(0x1800, 0x18AF)], &[0x1820, 0x1821, 0x1822, 0x1823]),
    script(
        *b"Hira",
        &[(0x3040, 0x309F)],
        &[0x3042, 0x3044, 0x3046, 0x3048, 0x304A, 0x304B, 0x3055, 0x305F],
    ),
    script(
        *b"Kana",
        &[(0x30A0, 0x30FF), (0x31F0, 0x31FF)],
        &[0x30A2, 0x30A4, 0x30A6, 0x30A8, 0x30AA, 0x30AB, 0x30B5, 0x30BF],
    ),
    script(*b"Bopo", &[(0x3100, 0x312F), (0x31A0, 0x31BF)], &[0x3105, 0x3106, 0x3107, 0x3108]),
    script(
        *b"Hani",
        &[(0x3400, 0x4DBF), (0x4E00, 0x9FFF), (0xF900, 0xFAFF), (0x2_0000, 0x3_134F)],
        &[0x4E00, 0x4EBA, 0x5927, 0x4E2D, 0x65E5, 0x672C, 0x56FD, 0x5B57],
    ),
    script(
        SYMBOLS,
        &[(0x2190, 0x21FF), (0x27F0, 0x27FF), (0x2900, 0x297F), (0x2B00, 0x2BFF)],
        &[0x2190, 0x2191, 0x2192, 0x2193, 0x2194, 0x2195, 0x21D2, 0x21D4],
    ),
    script(
        SYMBOLS,
        &[(0x2200, 0x22FF), (0x2A00, 0x2AFF)],
        &[0x2200, 0x2203, 0x2208, 0x2227, 0x2228, 0x2229, 0x222A, 0x2282],
    ),
    script(
        SYMBOLS,
        &[(0x25A0, 0x25FF), (0x2600, 0x26FF), (0x2700, 0x27BF)],
        &[0x25A0, 0x25A1, 0x25B2, 0x25BC, 0x25CB, 0x25CF, 0x2605, 0x2713],
    ),
];

/// Common emoji, most of which a face for emoji paints in colors.
const COMMON_EMOJI: &[u32] =
    &[0x2764, 0x1_F389, 0x1_F44D, 0x1_F525, 0x1_F600, 0x1_F602, 0x1_F60D, 0x1_F680];

/// Whether a face is one for emoji ([`EMOJI`]), where `paints` says whether it
/// paints a letter in colors.
pub(crate) fn is_for_emoji(paints: impl Fn(u32) -> bool) -> bool {
    has_most(COMMON_EMOJI, paints)
}

fn has_most(letters: &[u32], has: impl Fn(u32) -> bool) -> bool {
    letters.iter().filter(|&&letter| has(letter)).count() * 2 > letters.len()
}

const fn script(tag: [u8; 4], blocks: &'static [(u32, u32)], letters: &'static [u32]) -> Script {
    Script { tag, blocks, letters }
}

/// The place in [`SCRIPTS`] of the script whose blocks hold `code_point`,
/// if it is one the index records.
pub(crate) fn script_of(code_point: u32) -> Option<usize> {
    SCRIPTS.iter().position(|script| {
        script.blocks.iter().any(|&(first, last)| (first..=last).contains(&code_point))
    })
}

#[cfg(test)]
mod tests {
    use super::{SCRIPTS, script_of};

    #[test]
    fn every_letter_lies_in_its_scripts_blocks() {
        for script in SCRIPTS {
            for &letter in script.letters {
                let found = script_of(letter).map(|place| SCRIPTS[place].tag);
                assert_eq!(found, Some(script.tag), "U+{letter:04X}");
            }
        }
    }

    #[test]
    fn digits_and_punctuation_belong_to_no_script() {
        for code_point in ['0', ' ', '.', '\u{2026}'] {
            assert!(script_of(u32::from(code_point)).is_none(), "{code_point:?}");
        }
    }
}
