// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One start's choice, for `reboot --into` (design 1.2 step 1a, 3.10): a
//! GRUB environment block of its own beside the slot state, which the
//! system writes just before it restarts and the boot manager reads at the
//! next start, writes back empty and only then acts on, so a choice that
//! fails to start is never tried again at the power-on after.
//!
//! `once_serial` counts the choices the system has written, so that the
//! log can tell a stale block from a new one; the boot manager only reads
//! `once_entry`.

use alloc::string::String;
use core::fmt;

use crate::envblock::{self, BLOCK};

/// Where the block is on each EFI system partition, beside the slot state.
pub const FILE: &str = "boot/grub/once";

/// The variable that names the choice.
pub const ENTRY: &str = "once_entry";

/// The variable that numbers it.
pub const SERIAL: &str = "once_serial";

/// What the next start is to be, once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// The previous version: the "(previous version)" entry, chosen.
    Previous,
    /// Rescue.
    Rescue,
    /// Windows Boot Manager, without changing the entry remembered.
    Windows,
}

impl Choice {
    /// Every choice, in the order `reboot --into` lists them.
    pub const ALL: [Choice; 3] = [Choice::Previous, Choice::Rescue, Choice::Windows];

    /// The word the block and `reboot --into` use.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Choice::Previous => "previous",
            Choice::Rescue => "rescue",
            Choice::Windows => "windows",
        }
    }

    /// The choice `word` names.
    #[must_use]
    pub fn named(word: &str) -> Option<Choice> {
        Choice::ALL.into_iter().find(|choice| choice.word() == word)
    }
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

/// What a block holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Once {
    /// The choice, or none: the usual start.
    pub choice: Option<Choice>,
    /// How many choices the system has written into this block.
    pub serial: u32,
}

const COMMENT: &str = "# One start's choice, for reboot --into; written back empty when read";

/// The block for `once`, whole.
#[must_use]
pub fn encode(once: Once) -> [u8; BLOCK] {
    let serial = alloc::format!("{}", once.serial);
    let entry = once.choice.map_or("", Choice::word);
    // Two short variables always fit a block, and their names are GRUB's
    // kind: `write` gives `None` for neither, and an empty block is the
    // usual start if it ever did.
    envblock::write(&[COMMENT], &[(ENTRY, entry), (SERIAL, &serial)])
        .unwrap_or_else(|| envblock::write(&[], &[]).unwrap_or([b'#'; BLOCK]))
}

/// The empty block of `serial`: what the boot manager writes back before
/// it acts on a choice, and what `boot-setup` makes.
#[must_use]
pub fn cleared(serial: u32) -> [u8; BLOCK] {
    encode(Once { choice: None, serial })
}

/// What `block` holds. A word this crate does not know is no choice, as an
/// older boot manager reads a newer system's block. `None` if the block is
/// not GRUB's.
#[must_use]
pub fn decode(block: &[u8]) -> Option<Once> {
    let variables = envblock::parse(block)?;
    let choice = envblock::get(&variables, ENTRY).and_then(Choice::named);
    let serial = envblock::get(&variables, SERIAL).and_then(|text| text.parse().ok()).unwrap_or(0);
    Some(Once { choice, serial })
}

/// The words of every choice, for messages: "previous, rescue or windows".
#[must_use]
pub fn words() -> String {
    let mut text = String::new();
    for (index, choice) in Choice::ALL.iter().enumerate() {
        if index > 0 {
            text.push_str(if index + 1 == Choice::ALL.len() { " or " } else { ", " });
        }
        text.push_str(choice.word());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_choice_reads_back() {
        for choice in Choice::ALL {
            let once = Once { choice: Some(choice), serial: 7 };
            assert_eq!(decode(&encode(once)), Some(once));
        }
    }

    #[test]
    fn a_cleared_block_is_the_usual_start_and_keeps_its_serial() {
        assert_eq!(decode(&cleared(12)), Some(Once { choice: None, serial: 12 }));
        assert_eq!(cleared(0).len(), BLOCK);
    }

    #[test]
    fn a_word_this_crate_does_not_know_is_no_choice() {
        let block = envblock::write(&[], &[(ENTRY, "firmware"), (SERIAL, "3")]).unwrap();
        assert_eq!(decode(&block), Some(Once { choice: None, serial: 3 }));
        let empty = envblock::write(&[], &[]).unwrap();
        assert_eq!(decode(&empty), Some(Once { choice: None, serial: 0 }));
        assert_eq!(decode(b"not a block"), None);
    }

    #[test]
    fn words_list_every_choice() {
        assert_eq!(words(), "previous, rescue or windows");
    }
}
