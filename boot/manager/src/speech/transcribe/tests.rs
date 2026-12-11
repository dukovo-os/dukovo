// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use alloc::format;
use alloc::vec::Vec;

use super::*;
use crate::words::{self, Fixed, Hint, Spoken};

/// What `text` says, as the texts of its clips, with `|` for a stop.
fn says(text: &str) -> Vec<&'static str> {
    transcribe(text)
        .into_iter()
        .map(|said| match said {
            Said::Word(clip) => clip.text(),
            Said::Stop => "|",
        })
        .collect()
}

#[test]
fn every_sentence_of_the_screen_and_of_speech_is_said_without_spelling_a_word() {
    for sentence in words::all().iter().chain(&words::spoken_all()) {
        assert_eq!(unrecorded(sentence), Vec::<&str>::new(), "{sentence}");
    }
}

#[test]
fn every_entry_is_used_by_a_sentence_or_is_a_letter_a_number_a_month_or_a_name() {
    let mut used = alloc::vec![false; VOCABULARY.len()];
    for sentence in words::all().iter().chain(&words::spoken_all()) {
        for said in transcribe(sentence) {
            if let Said::Word(clip) = said {
                used[clip.index()] = true;
            }
        }
    }
    // The entries that a name, a digit, a date or a typed character is
    // said with, whatever the samples.
    for clip in (0..100).map(number) {
        used[clip.index()] = true;
    }
    for month in 0..12 {
        used[JANUARY.index() + month] = true;
    }
    for letter in 0..26 {
        used[LETTER_A.index() + letter] = true;
    }
    for (_, clip) in CHARACTERS {
        used[clip.index()] = true;
    }
    let unused: Vec<&str> =
        VOCABULARY.iter().zip(&used).filter(|(_, used)| !**used).map(|(entry, _)| *entry).collect();
    assert_eq!(unused, Vec::<&str>::new(), "no sentence says these");
}

#[test]
fn each_fixed_sentence_and_each_spoken_one_is_one_clip() {
    let mut sentences: Vec<&str> = Fixed::ALL.iter().map(|fixed| fixed.text()).collect();
    sentences.extend(Spoken::ALL.iter().map(|spoken| spoken.text()));
    sentences.extend(
        [Hint::Menu, Hint::Troubleshooting, Hint::StartTrouble, Hint::Stick, Hint::Edit]
            .map(Hint::spoken),
    );
    for choice in
        [slots::once::Choice::Previous, slots::once::Choice::Rescue, slots::once::Choice::Windows]
    {
        sentences.push(words::not_here(choice));
    }
    for sentence in sentences {
        let said = says(sentence);
        let ends_the_sentence = said.len() == 2 && said[1] == "|";
        assert!(said.len() == 1 || ends_the_sentence, "{sentence}: {said:?}");
        assert!(sentence.starts_with(said[0].trim_end_matches(['.', ':'])), "{sentence}: {said:?}");
    }
}

#[test]
fn the_longest_entry_wins_over_a_shorter_one_that_starts_it() {
    assert_eq!(says("Dukovo Server"), ["Dukovo Server"]);
    assert_eq!(says("Dukovo Desktop"), ["Dukovo", "Desktop"]);
    assert_eq!(says("Dukovo Deskto"), ["Dukovo", "D", "E", "S", "K", "T", "O"]);
    assert_eq!(says("previous version"), ["previous version"]);
    assert_eq!(says("the previous version"), ["the", "previous version"]);
    assert_eq!(says("Start the previous version"), ["Start the previous version"]);
    assert_eq!(
        says("Start the previous"),
        ["Start", "the", "P", "R", "E", "V", "I", "O", "U", "S"]
    );
    assert_eq!(says("Go back to the previous version"), ["Go back to the previous version"]);
    assert_eq!(says("Start only the essentials"), ["Start only the essentials"]);
    assert_eq!(
        says("Start only the essentials (no added apps or services)"),
        ["Start only the essentials (no added apps or services)", "|"]
    );
    // Of two entries as long, the earlier one in the vocabulary.
    assert_eq!(says("Start normally"), ["Start normally"]);
}

#[test]
fn case_and_punctuation_that_is_not_spoken_do_not_matter() {
    assert_eq!(says("DUKOVO server"), ["Dukovo Server"]);
    assert_eq!(says("boot, menu!"), ["Boot menu", "|"]);
    assert_eq!(says("  Boot   menu "), ["Boot menu"]);
    assert_eq!(says("first-try"), ["first try"]);
    assert_eq!(says("\u{2191} \u{2193} \u{b7} \u{2026}"), Vec::<&str>::new());
}

#[test]
fn the_end_of_a_sentence_and_a_parenthesis_are_stops() {
    assert_eq!(says("Speech on. Speech off."), ["Speech on.", "|", "Speech off.", "|"]);
    assert_eq!(says("Dukovo (first try)"), ["Dukovo", "|", "first try", "|"]);
    assert_eq!(says("Dukovo (first try)."), ["Dukovo", "|", "first try", "|"]);
    assert_eq!(says(". . Dukovo"), ["Dukovo"], "nothing is said before a stop at the start");
    assert_eq!(says("boot.efi"), ["B", "O", "O", "T", "E", "F", "I"], "a dot inside is no stop");
}

#[test]
fn a_number_is_read_as_a_word_or_digit_by_digit() {
    assert_eq!(says("0"), ["zero"]);
    assert_eq!(says("7"), ["seven"]);
    assert_eq!(says("42"), ["forty-two"]);
    assert_eq!(says("99"), ["ninety-nine"]);
    assert_eq!(says("100"), ["one", "zero", "zero"]);
    assert_eq!(says("2026"), ["two", "zero", "two", "six"]);
    assert_eq!(says("05"), ["zero", "five"]);
    assert_eq!(says("00"), ["zero", "zero"]);
    assert_eq!(
        says("12345678901234567890123"),
        says("1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3")
    );
}

#[test]
fn a_version_is_read_with_points_and_a_pre_release_with_its_word() {
    assert_eq!(says("1.2.1"), ["one", "point", "two", "point", "one"]);
    assert_eq!(says("1.2.0"), ["one", "point", "two", "point", "zero"]);
    assert_eq!(says("1.10.25"), ["one", "point", "ten", "point", "twenty-five"]);
    assert_eq!(
        says("1.0.0-alpha.1"),
        ["one", "point", "zero", "point", "zero", "alpha", "one"],
        "the hyphen and the dot after a word are not spoken"
    );
    assert_eq!(says("1.0.0-beta.12"), ["one", "point", "zero", "point", "zero", "beta", "twelve"]);
    assert_eq!(
        says("Dukovo Server 1.2.1"),
        ["Dukovo Server", "one", "point", "two", "point", "one"]
    );
    assert_eq!(says("1.2.1."), ["one", "point", "two", "point", "one", "|"], "a last dot ends");
}

#[test]
fn a_date_is_read_as_the_month_and_the_day() {
    assert_eq!(says("Dec 20"), ["December", "twenty"]);
    assert_eq!(says("dec 5"), ["December", "five"]);
    assert_eq!(says("2026-12-20"), ["December", "twenty"]);
    assert_eq!(says("2026-01-05"), ["January", "five"]);
    assert_eq!(says("December 20"), ["December", "twenty"]);
    assert_eq!(says("May 31"), ["May", "thirty-one"]);
    assert_eq!(
        says("Dukovo Server 1.2.0, previous version (Dec 20)"),
        [
            "Dukovo Server",
            "one",
            "point",
            "two",
            "point",
            "zero",
            "previous version",
            "|",
            "December",
            "twenty",
            "|"
        ]
    );
    // Not a date: a month that is not one, a day that is not one, a
    // year-month.
    assert_eq!(says("2026-13-20")[0], "two");
    assert_eq!(says("Dec 32")[0], "D");
    assert_eq!(says("2026-11"), ["two", "zero", "two", "six", "eleven"]);
}

#[test]
fn a_lone_s_after_a_number_is_seconds() {
    assert_eq!(says("10 s"), ["ten", "seconds"]);
    assert_eq!(says("1 s."), ["one", "second", "|"]);
    assert_eq!(says("starts in 10 s"), ["Starts in", "ten", "seconds"]);
    assert_eq!(says("Starts normally in 1 second."), ["Starts normally in", "one", "second", "|"]);
    assert_eq!(says("S"), ["S"], "a letter by itself is a key's name");
}

#[test]
fn a_name_with_no_recording_is_spelled_and_listed() {
    let title = words::system_name(Some("Zorbax"), Some("1.2.1"));
    assert_eq!(says(&title), ["Z", "O", "R", "B", "A", "X", "one", "point", "two", "point", "one"]);
    assert_eq!(unrecorded(&title), ["Zorbax"]);
    assert_eq!(unrecorded("Dukovo Server 1.2.1"), Vec::<&str>::new());
    assert_eq!(unrecorded("Start Zorbax or O'Neil"), ["Zorbax", "O'Neil"]);
    assert_eq!(says("O'Neil"), ["O", "N", "E", "I", "L"], "an apostrophe is not spoken");
    // A letter outside ASCII has no recording and is left out.
    assert_eq!(says("na\u{ef}ve"), ["N", "A", "V", "E"]);
}

#[test]
fn the_edit_line_names_each_character() {
    let heard = |text: &str| -> Vec<&'static str> {
        spell(text)
            .into_iter()
            .map(|said| match said {
                Said::Word(clip) => clip.text(),
                Said::Stop => "|",
            })
            .collect()
    };
    assert_eq!(heard("ro"), ["R", "O"]);
    assert_eq!(heard("Quiet"), ["Q", "U", "I", "E", "T"]);
    assert_eq!(heard("a=1.5"), ["A", "equals", "one", "dot", "five"]);
    assert_eq!(
        heard("x-y_z,a:b/c d"),
        [
            "X",
            "dash",
            "Y",
            "underscore",
            "Z",
            "comma",
            "A",
            "colon",
            "B",
            "slash",
            "C",
            "space",
            "D"
        ]
    );
    assert_eq!(heard("09"), ["zero", "nine"]);
    assert_eq!(heard("~\u{e9}?"), Vec::<&str>::new(), "a character with no name is skipped");
    assert_eq!(heard(""), Vec::<&str>::new());
}

#[test]
fn a_sentence_with_a_firmware_reason_ends_in_its_clip() {
    let stopped = words::could_not_start("Dukovo Server 1.2.1");
    for reason in crate::speech::vocabulary::REASONS {
        let said = says(&format!("{stopped}. {reason}"));
        let last = said.last().copied();
        assert_eq!(last, Some(*reason), "{reason}");
        assert_eq!(said[..1], ["Dukovo Server"]);
    }
    // A status the table has no word for is its number: hexadecimal.
    assert_eq!(says("8000000A"), ["eight", "zero", "zero", "zero", "zero", "zero", "zero", "A"]);
}
