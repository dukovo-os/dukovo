// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which languages read from the right: an app mirrors its layout and its
//! arrow keys for them, and windowd counts the arrow keys in desktopd's
//! switcher as that does.

/// Scripts written from the right, by their ISO 15924 codes in lower case.
const RIGHT_TO_LEFT_SCRIPTS: [&str; 10] =
    ["adlm", "arab", "hebr", "mand", "mend", "nkoo", "rohg", "samr", "syrc", "thaa"];

/// Languages written from the right when their tag names no script: those
/// whose likely script, as CLDR gives it, is one of the scripts above.
const RIGHT_TO_LEFT_LANGUAGES: [&str; 25] = [
    "ar", "arc", "bal", "ckb", "dv", "fa", "glk", "he", "iw", "ji", "ks", "lrc", "mzn", "nqo",
    "pnb", "prs", "ps", "rhg", "sd", "sdh", "skr", "syr", "ug", "ur", "yi",
];

/// Languages whose likely script, as CLDR's likely subtags give it, changes
/// with the region to one that reads the other way: Punjabi in Pakistan is
/// written in Arabic letters, Sindhi in India in Devanagari. Each is the
/// language, the region and the script there.
const REGIONAL_SCRIPTS: [(&str, &str, &str); 18] = [
    ("az", "iq", "arab"),
    ("az", "ir", "arab"),
    ("ha", "cm", "arab"),
    ("ha", "sd", "arab"),
    ("kk", "af", "arab"),
    ("kk", "cn", "arab"),
    ("kk", "ir", "arab"),
    ("kk", "mn", "arab"),
    ("ku", "lb", "arab"),
    ("ky", "cn", "arab"),
    ("man", "gn", "nkoo"),
    ("ms", "cc", "arab"),
    ("pa", "pk", "arab"),
    ("sd", "in", "deva"),
    ("tg", "pk", "arab"),
    ("ug", "kz", "cyrl"),
    ("ug", "mn", "cyrl"),
    ("uz", "af", "arab"),
];

/// Whether the language of the BCP 47 tag `tag` reads from the right: its
/// script's way when the tag names a script, the script its language takes in
/// its region when that differs, else its language's.
pub fn reads_from_the_right(tag: &str) -> bool {
    let mut subtags = tag.split(['-', '_']).map(str::to_ascii_lowercase).peekable();
    let language = subtags.next().unwrap_or_default();
    let named = subtags.next_if(|subtag| {
        subtag.len() == 4 && subtag.chars().all(|letter| letter.is_ascii_alphabetic())
    });
    let region = subtags.next_if(|subtag| {
        (subtag.len() == 2 && subtag.chars().all(|letter| letter.is_ascii_alphabetic()))
            || (subtag.len() == 3 && subtag.chars().all(|digit| digit.is_ascii_digit()))
    });
    let regional = region.as_deref().and_then(|region| {
        REGIONAL_SCRIPTS.iter().find(|(known, place, _)| *known == language && *place == region)
    });
    let script = named.as_deref().or(regional.map(|(_, _, script)| *script));
    match script {
        Some(script) => RIGHT_TO_LEFT_SCRIPTS.contains(&script),
        None => RIGHT_TO_LEFT_LANGUAGES.contains(&language.as_str()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_that_is_named_goes_before_the_region_s_and_that_before_the_language_s() {
        for tag in ["ar", "he-IL", "pa-PK", "uz_af", "az-Arab"] {
            assert!(reads_from_the_right(tag), "{tag}");
        }
        for tag in ["", "en-US", "pa", "sd-IN", "pa-Guru-PK", "ks-Deva"] {
            assert!(!reads_from_the_right(tag), "{tag}");
        }
    }
}
