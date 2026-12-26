// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The question for the key of a locked drive (ADR 1223): its password, or
//! the 48 digits of its recovery key, and whether the person's keyring
//! keeps it. authd says which drive, and tries the key.

use accounts::request::DriveLock;
use session_screens::Secret;
use session_screens::secret::{RECOVERY_KEY_GROUP, RECOVERY_KEY_GROUPS};
use session_screens::view::{Button, DriveKey, Field};

/// How many digits a recovery key has.
const DIGITS: usize = RECOVERY_KEY_GROUP * RECOVERY_KEY_GROUPS;

/// A locked drive, as authd asks for its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// Whose session it is.
    pub person: String,
    /// Whether what they typed before did not open it.
    pub again: bool,
    /// What opens it.
    pub lock: DriveLock,
    /// Whether their keyring can keep the key.
    pub keeps: bool,
    /// What the drive is called.
    pub name: String,
    /// Its size, and what locked it.
    pub about: String,
}

/// How the person answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    /// Whether they type the recovery key, not the password.
    recovery: bool,
    /// Whether the key is kept once it opened the drive.
    keep: bool,
}

impl Way {
    /// How it starts for a drive with this `lock`.
    pub fn new(lock: DriveLock) -> Way {
        Way { recovery: lock == DriveLock::RecoveryKey, keep: true }
    }

    /// Whether the key is to be kept for `drive`.
    pub fn keeps(self, drive: &Drive) -> bool {
        self.keep && drive.keeps
    }

    /// The tick box was chosen.
    pub fn tick(&mut self) {
        self.keep = !self.keep;
    }

    /// The other key is typed from now on.
    pub fn change(&mut self) {
        self.recovery = !self.recovery;
    }

    /// The field it is typed into.
    pub fn field(self) -> Field {
        if self.recovery { Field::RecoveryKey } else { Field::DrivePassword }
    }

    /// Whether `typed` goes into the field after what `key` has: a recovery
    /// key takes digits alone, as its groups part themselves.
    pub fn takes(self, typed: char, key: &Secret) -> bool {
        !self.recovery || typed.is_ascii_digit() && key.chars() < DIGITS
    }

    /// What stands under the field for `drive`.
    pub fn under(self, drive: &Drive) -> DriveKey {
        let other = if self.recovery { Button::UsePassword } else { Button::UseRecoveryKey };
        DriveKey {
            keep: drive.keeps.then_some(self.keep),
            instead: (drive.lock == DriveLock::Either).then_some(other),
        }
    }

    /// What is wrong with `key` as far as it is typed.
    pub fn wrong(self, key: &Secret) -> Option<String> {
        let group = key.wrong_group().filter(|_| self.recovery)?;
        Some(format!("Group {group} is not right. Check its {RECOVERY_KEY_GROUP} digits."))
    }

    /// Why `key` is not tried yet; `Some("")` where the empty field says it.
    pub fn unready(self, key: &Secret) -> Option<String> {
        match key.chars() {
            0 => Some(String::new()),
            typed if self.recovery && typed < DIGITS => {
                Some(format!("A recovery key has {DIGITS} digits. These are {typed}."))
            }
            _ => self.wrong(key),
        }
    }

    /// What to say after a key of this kind did not open the drive.
    pub fn refusal(self) -> &'static str {
        if self.recovery {
            "That recovery key does not open this drive."
        } else {
            "That password does not open this drive."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(way: Way, text: &str) -> Secret {
        let mut key = Secret::new();
        text.chars().filter(|&c| way.takes(c, &key) && key.push(c)).for_each(drop);
        key
    }

    #[test]
    fn a_recovery_key_takes_its_digits_alone_and_is_tried_whole() {
        let mut way = Way::new(DriveLock::Either);
        assert_eq!(way.field(), Field::DrivePassword);
        assert_eq!(typed(way, "a-1 ü").chars(), 5);
        way.change();
        assert_eq!(way.field(), Field::RecoveryKey);
        let some = typed(way, "660000-720885 x");
        assert_eq!((some.chars(), way.wrong(&some)), (12, None));
        assert!(way.unready(&some).unwrap().ends_with("These are 12."));
        let whole = typed(way, &"660000-".repeat(9));
        assert_eq!((whole.chars(), way.unready(&whole)), (48, None));
        let off = typed(way, "660000660001");
        assert!(way.wrong(&off).unwrap().starts_with("Group 2 "));
        assert_eq!(way.unready(&Secret::new()), Some(String::new()));
        assert_eq!(Way::new(DriveLock::Password).unready(&typed(way, "1")), None);
    }

    #[test]
    fn only_what_there_is_to_choose_is_offered() {
        let mut drive = Drive {
            person: "ana".into(),
            again: false,
            lock: DriveLock::RecoveryKey,
            keeps: false,
            name: "Old laptop".into(),
            about: String::new(),
        };
        let mut way = Way::new(drive.lock);
        assert_eq!(way.field(), Field::RecoveryKey);
        assert_eq!(way.under(&drive), DriveKey { keep: None, instead: None });
        assert!(!way.keeps(&drive));
        (drive.lock, drive.keeps) = (DriveLock::Either, true);
        assert_eq!(way.under(&drive).instead, Some(Button::UsePassword));
        assert!(way.keeps(&drive));
        way.tick();
        assert_eq!(way.under(&drive).keep, Some(false));
        assert!(!way.keeps(&drive));
    }
}
