// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The groups of a font field's list: one for each script that the index of
//! fonts tells of, with its name and its first letters, which show a font
//! that does not write the person's own language.

use dukui_text::Family;

/// A script: its ISO 15924 tag, the message with its name, and its first
/// letters. Japanese is one group, though it has two scripts of its own.
struct Script {
    tag: [u8; 4],
    name: &'static str,
    letters: &'static str,
}

const fn script(tag: [u8; 4], name: &'static str, letters: &'static str) -> Script {
    Script { tag, name, letters }
}

/// The scripts of `font-index`, in its order.
const SCRIPTS: &[Script] = &[
    script(*b"Latn", "dukui-script-latin", "Aa Bb Cc Dd Ee"),
    script(*b"Grek", "dukui-script-greek", "Αα Ββ Γγ Δδ Εε"),
    script(*b"Cyrl", "dukui-script-cyrillic", "Аа Бб Вв Гг Дд"),
    script(*b"Armn", "dukui-script-armenian", "Աա Բբ Գգ Դդ Եե"),
    script(*b"Hebr", "dukui-script-hebrew", "א ב ג ד ה ו ז"),
    script(*b"Arab", "dukui-script-arabic", "ا ب ت ث ج ح خ"),
    script(*b"Syrc", "dukui-script-syriac", "ܐ ܒ ܓ ܕ ܗ"),
    script(*b"Thaa", "dukui-script-thaana", "ހ ށ ނ ރ ބ"),
    script(*b"Deva", "dukui-script-devanagari", "अ आ इ क ख ग"),
    script(*b"Beng", "dukui-script-bengali", "অ আ ই ক খ গ"),
    script(*b"Guru", "dukui-script-gurmukhi", "ਅ ਆ ਇ ਕ ਖ ਗ"),
    script(*b"Gujr", "dukui-script-gujarati", "અ આ ઇ ક ખ ગ"),
    script(*b"Orya", "dukui-script-odia", "ଅ ଆ ଇ କ ଖ ଗ"),
    script(*b"Taml", "dukui-script-tamil", "அ ஆ இ க ங ச"),
    script(*b"Telu", "dukui-script-telugu", "అ ఆ ఇ క ఖ గ"),
    script(*b"Knda", "dukui-script-kannada", "ಅ ಆ ಇ ಕ ಖ ಗ"),
    script(*b"Mlym", "dukui-script-malayalam", "അ ആ ഇ ക ഖ ഗ"),
    script(*b"Sinh", "dukui-script-sinhala", "අ ආ ඉ ක ඛ ග"),
    script(*b"Thai", "dukui-script-thai", "ก ข ค ง จ ฉ"),
    script(*b"Laoo", "dukui-script-lao", "ກ ຂ ຄ ງ ຈ ສ"),
    script(*b"Tibt", "dukui-script-tibetan", "ཀ ཁ ག ང ཅ ཆ"),
    script(*b"Mymr", "dukui-script-burmese", "က ခ ဂ ဃ င စ"),
    script(*b"Geor", "dukui-script-georgian", "ა ბ გ დ ე ვ"),
    script(*b"Hang", "dukui-script-korean", "가 나 다 라 마 바"),
    script(*b"Ethi", "dukui-script-ethiopic", "ሀ ለ ሐ መ ሠ ረ"),
    script(*b"Cher", "dukui-script-cherokee", "Ꭰ Ꭱ Ꭲ Ꭳ Ꭴ"),
    script(*b"Khmr", "dukui-script-khmer", "ក ខ គ ឃ ង ច"),
    script(*b"Mong", "dukui-script-mongolian", "ᠠ ᠡ ᠢ ᠣ ᠤ"),
    script(*b"Hira", "dukui-script-japanese", "あ い う え お"),
    script(*b"Kana", "dukui-script-japanese", "ア イ ウ エ オ"),
    script(*b"Bopo", "dukui-script-chinese", "ㄅ ㄆ ㄇ ㄈ"),
    script(*b"Hani", "dukui-script-chinese", "一 人 大 中 日 本"),
];

/// The group of `family` and what shows it: that of `own`, a text in the
/// person's language, where the family writes it, and else that of the first
/// of its scripts with that script's letters. None for a family that writes
/// nothing, as one of signs does.
pub(super) fn of(family: &Family, own: &str) -> Option<(&'static str, String)> {
    let named = |tag: &[u8; 4]| SCRIPTS.iter().find(|script| script.tag == *tag);
    if family.writes(own)
        && let Some(script) = dukui_text::scripts(own).iter().find_map(named)
    {
        return Some((script.name, own.to_owned()));
    }
    let script = family.scripts.iter().find_map(named)?;
    Some((script.name, script.letters.to_owned()))
}

/// The group that a family which writes `own` is in.
pub(super) fn own_group(own: &str) -> Option<&'static str> {
    let scripts = dukui_text::scripts(own);
    SCRIPTS.iter().find(|script| scripts.first() == Some(&script.tag)).map(|script| script.name)
}

#[cfg(test)]
mod tests {
    use super::SCRIPTS;

    #[test]
    fn a_scripts_letters_are_of_that_script() {
        for script in SCRIPTS {
            assert_eq!(dukui_text::scripts(script.letters), [script.tag], "{}", script.name);
        }
    }
}
