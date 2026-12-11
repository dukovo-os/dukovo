// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The texts that have a recording (design 4.2): everything the boot menu
//! can say is made of them, and `ob boot speech` records each one, in this
//! order, with eSpeak NG.
//!
//! A [`Clip`] is a place in [`VOCABULARY`], which is also a place in
//! `boot/speech/clips.toml` and in `speech.dat`, so an entry is never
//! moved or removed without recording again (`ob boot speech --check` says
//! so). The list is written by hand, in groups that [`super::transcribe`]
//! relies on:
//!
//! - whole sentences, which [`crate::words`] holds as fixed texts, said
//!   with the prosody of a sentence;
//! - phrases that titles are made of ("previous version", "first try");
//! - single words;
//! - the numbers zero to ninety-nine, the months, the letters A to Z and
//!   the names of the characters the edit line shows, which a name, a
//!   version, a date or a character is spoken with;
//! - the firmware's reasons, as `r_efi` words them.
//!
//! A text is matched ignoring case, and its punctuation only where it ends
//! a sentence or closes a parenthesis; see [`super::transcribe`]. When a
//! sentence of [`crate::words`] is changed, the tests of this module say
//! which entry no longer matches it.

/// A recording: a place in [`VOCABULARY`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clip(pub(super) u16);

impl Clip {
    /// The clip's place in [`VOCABULARY`].
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// The text that was recorded.
    #[must_use]
    pub const fn text(self) -> &'static str {
        VOCABULARY[self.index()]
    }
}

/// The clip of the entry that is exactly `text`, found when the program
/// is built: a text the vocabulary lacks stops the build.
pub(super) const fn clip_of(text: &str) -> Clip {
    let wanted = text.as_bytes();
    let mut at = 0;
    while at < VOCABULARY.len() {
        if same(VOCABULARY[at].as_bytes(), wanted) {
            // The vocabulary has a few hundred entries, checked by a test.
            return Clip(at as u16);
        }
        at += 1;
    }
    panic!("the vocabulary has no such entry");
}

const fn same(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut at = 0;
    while at < left.len() {
        if left[at] != right[at] {
            return false;
        }
        at += 1;
    }
    true
}

/// The firmware's reasons, which `{}` prints of each error status
/// (`r_efi::base::Status`), the could-not-start screen's last line.
pub const REASONS: &[&str] = VOCABULARY.split_at(clip_of("Load Error").index()).1;

/// Every text that has a recording, in the order of the recordings.
pub const VOCABULARY: &[&str] = &[
    // Whole sentences: each `words::Fixed`, in its order.
    "Dukovo start menu",
    "Troubleshooting",
    "Start with all of the kernel's messages",
    "Start only the essentials (no added apps or services)",
    "Start without the desktop (text consoles only)",
    "Test the memory (memtest86+)",
    "Windows Boot Manager",
    "UEFI firmware settings",
    "Boot from first disk",
    "Start normally",
    "Start only the essentials",
    "Rescue: repair, restore or reinstall",
    "More choices",
    "Show the menu",
    "Nothing has been changed. Pick what to try:",
    "The update did not finish starting, so Start normally goes back to the version before it. Pick what to try:",
    "The firmware update did not finish starting, so Start normally goes back to the firmware before it. Pick what to try:",
    "Start options",
    "Install stick",
    "release flags: none",
    "Start options cannot be changed while Secure Boot is on",
    "Check that its disk is connected, or start Rescue or Try Dukovo from an install stick.",
    "Rescue starts, to repair the system or copy data off.",
    "Dukovo did not finish starting three times in a row: Rescue starts, to repair it.",
    "This computer's start settings are missing: Repair startup on an install stick puts them back",
    "No disk but the stick has an EFI system partition with EFI/BOOT/BOOTX64.EFI.",
    "The firmware gave no reason.",
    "The start chosen by reboot --into is not taken: it could not be cleared.",
    "revoked: this version's startup image has a known flaw",
    "refused: this startup image's .sbat section cannot be read, which Secure Boot needs",
    "refused by Secure Boot: its signature is not one this computer trusts, or the file was changed",
    // What `words::not_here` says of each start that is not here.
    "There is no previous version to start, so the menu shows.",
    "Rescue is not on this computer, so the menu shows.",
    "Windows is not on this computer, so the menu shows.",
    // The start-trouble screen's title for one start, which the first of
    // the others (`words::did_not_finish`) counts.
    "Dukovo did not finish starting last time",
    // What only speech says (`words::Spoken`), and the hints as they are
    // said (`words::Hint::spoken`).
    "Speech on.",
    "Speech off.",
    "Speech stays on at each start.",
    "Boot menu",
    "Edit line",
    "Starting",
    "Up and down choose. Enter starts. E edits.",
    "Up and down choose. Enter starts. Escape goes back.",
    "Up and down choose. Enter starts.",
    "Up and down choose. Enter starts. S, R or M start at once.",
    "Left and right move. Enter starts once. Escape goes back.",
    // The fixed parts of titles that hold a name.
    "Repair startup of an installed Dukovo",
    "for this start only. Nothing is saved.",
    // Phrases that titles are made of.
    "Dukovo cannot find its system on the root",
    "Dukovo did not finish starting the last",
    "Dukovo Server",
    "previous version",
    "Go back to the previous version",
    "Start the previous version",
    "Start with the previous firmware",
    "Startup trouble",
    "could not start",
    "first try",
    "second try",
    "last try",
    "firmware update",
    "changes bisect",
    "without the update",
    "with speech",
    "live console",
    "serial console",
    "Starts in",
    "Starts normally in",
    // Single words.
    "the",
    "update",
    "to",
    "failed",
    "times",
    "try",
    "Install",
    "Rescue",
    "Dukovo",
    "Radix",
    "Start",
    "now",
    "of",
    "second",
    "seconds",
    "point",
    "alpha",
    "beta",
    "choose",
    "Enter",
    "edit",
    "Esc",
    "back",
    "or",
    "at",
    "once",
    "move",
    // The numbers zero to ninety-nine, which a count, a version, a day and
    // a typed digit are said with.
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
    "twenty-one",
    "twenty-two",
    "twenty-three",
    "twenty-four",
    "twenty-five",
    "twenty-six",
    "twenty-seven",
    "twenty-eight",
    "twenty-nine",
    "thirty",
    "thirty-one",
    "thirty-two",
    "thirty-three",
    "thirty-four",
    "thirty-five",
    "thirty-six",
    "thirty-seven",
    "thirty-eight",
    "thirty-nine",
    "forty",
    "forty-one",
    "forty-two",
    "forty-three",
    "forty-four",
    "forty-five",
    "forty-six",
    "forty-seven",
    "forty-eight",
    "forty-nine",
    "fifty",
    "fifty-one",
    "fifty-two",
    "fifty-three",
    "fifty-four",
    "fifty-five",
    "fifty-six",
    "fifty-seven",
    "fifty-eight",
    "fifty-nine",
    "sixty",
    "sixty-one",
    "sixty-two",
    "sixty-three",
    "sixty-four",
    "sixty-five",
    "sixty-six",
    "sixty-seven",
    "sixty-eight",
    "sixty-nine",
    "seventy",
    "seventy-one",
    "seventy-two",
    "seventy-three",
    "seventy-four",
    "seventy-five",
    "seventy-six",
    "seventy-seven",
    "seventy-eight",
    "seventy-nine",
    "eighty",
    "eighty-one",
    "eighty-two",
    "eighty-three",
    "eighty-four",
    "eighty-five",
    "eighty-six",
    "eighty-seven",
    "eighty-eight",
    "eighty-nine",
    "ninety",
    "ninety-one",
    "ninety-two",
    "ninety-three",
    "ninety-four",
    "ninety-five",
    "ninety-six",
    "ninety-seven",
    "ninety-eight",
    "ninety-nine",
    // The months.
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
    // The letters, which a name no entry matches is spelled with, and a
    // key is said by.
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    // The names of the characters the edit line shows, besides letters and
    // digits.
    "equals",
    "dot",
    "dash",
    "underscore",
    "comma",
    "colon",
    "slash",
    "space",
    // The install stick's editions (ADR 1063).
    "Desktop",
    // The firmware's reasons: the description of each error status.
    "Load Error",
    "Invalid Parameter",
    "Unsupported",
    "Bad Buffer Size",
    "Buffer Too Small",
    "Not Ready",
    "Device Error",
    "Write Protected",
    "Out of Resources",
    "Volume Corrupt",
    "Volume Full",
    "No Media",
    "Media Changed",
    "Not Found",
    "Access Denied",
    "No Response",
    "No Mapping",
    "Timeout",
    "Not Started",
    "Already Started",
    "Aborted",
    "ICMP Error",
    "TFTP Error",
    "Protocol Error",
    "Incompatible Version",
    "Security Violation",
    "CRC Error",
    "End of Media",
    "End of File",
    "Invalid Language",
    "Compromised Data",
    "IP Address Conflict",
    "HTTP Error",
    "Network Unreachable",
    "Host Unreachable",
    "Protocol Unreachable",
    "Port Unreachable",
    "Connection FIN",
    "Connection Reset",
    "Connection Refused",
];

const _: () = assert!(VOCABULARY.len() <= u16::MAX as usize);

#[cfg(test)]
mod tests {
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;

    use super::*;

    /// The words of the number `value`, as the vocabulary has them.
    fn number_words(value: usize) -> String {
        const ONES: [&str; 20] = [
            "zero",
            "one",
            "two",
            "three",
            "four",
            "five",
            "six",
            "seven",
            "eight",
            "nine",
            "ten",
            "eleven",
            "twelve",
            "thirteen",
            "fourteen",
            "fifteen",
            "sixteen",
            "seventeen",
            "eighteen",
            "nineteen",
        ];
        const TENS: [&str; 8] =
            ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
        if value < 20 {
            return String::from(ONES[value]);
        }
        match value % 10 {
            0 => String::from(TENS[value / 10 - 2]),
            ones => format!("{}-{}", TENS[value / 10 - 2], ONES[ones]),
        }
    }

    #[test]
    fn no_text_is_there_twice() {
        let mut seen: Vec<String> = Vec::new();
        for entry in VOCABULARY {
            let lowered = entry.to_ascii_lowercase();
            assert!(!seen.contains(&lowered), "{entry} is in the vocabulary twice");
            seen.push(lowered);
        }
    }

    #[test]
    fn an_entry_says_something_and_is_trimmed() {
        for entry in VOCABULARY {
            assert!(!entry.is_empty() && *entry == entry.trim(), "{entry:?}");
        }
    }

    #[test]
    fn the_numbers_the_months_and_the_letters_are_in_order() {
        let at = clip_of("zero").index();
        for value in 0..100 {
            assert_eq!(VOCABULARY[at + value], number_words(value));
        }
        let months = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let at = clip_of("January").index();
        assert_eq!(&VOCABULARY[at..at + 12], months);
        let at = clip_of("A").index();
        for (offset, letter) in ('A'..='Z').enumerate() {
            assert_eq!(VOCABULARY[at + offset], letter.to_string());
        }
    }

    #[test]
    fn the_reasons_end_the_list_and_are_the_firmwares_error_descriptions() {
        assert_eq!(REASONS.len(), 40);
        assert_eq!(REASONS[0], "Load Error");
        assert_eq!(REASONS.last(), Some(&"Connection Refused"));
        assert!(core::ptr::eq(REASONS.as_ptr_range().end, VOCABULARY.as_ptr_range().end));
        // The descriptions r_efi gives start each word with a capital,
        // except the small ones.
        for reason in REASONS {
            assert!(reason.chars().next().is_some_and(char::is_uppercase), "{reason}");
        }
    }

    #[test]
    fn a_clip_is_its_entry() {
        let clip = clip_of("Dukovo Server");
        assert_eq!(clip.text(), "Dukovo Server");
        assert_eq!(VOCABULARY[clip.index()], "Dukovo Server");
        assert!(VOCABULARY.len() < 1000, "{}", VOCABULARY.len());
    }
}
