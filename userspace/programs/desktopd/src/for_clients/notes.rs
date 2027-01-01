// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which notifications an AI client may see ([`may_tell`]). Left out whole
//! are those of the programs that keep the person's secrets and permissions,
//! those that name the person's managers, and those with a code to sign in
//! or pay with: a number of four to eight digits in a text that has a word
//! such as "code".

use notifications::Notification;

/// The programs and apps whose notifications no client sees.
const NEVER: [&str; 5] = ["passwords", "org.dukovo.passwords", "authd", "actionsd", "bundled"];

/// The senders' name under which managers speak.
const FAMILY: &str = "family";

/// Words that a code stands beside, as parts of a word, in each language of
/// the system, and in some more that mail and messages come in.
const CODE_PARTS: [&str; 9] = [
    // en, fr, nl, and the German compounds.
    "code", "passcode", "password", // de
    "kennzahl", "kennwort", "passwort", // es, pt, it
    "código", "codigo", "codice",
];
/// Such words that are short, as whole words.
const CODE_WORDS: [&str; 4] = ["pin", "otp", "tan", "2fa"];
/// Words by which a text names managers, as the starts of words.
const MANAGER_WORDS: [&str; 3] = ["manage", "verwalt", "administrator"];

/// Whether a client may see `note`.
#[must_use]
pub fn may_tell(note: &Notification) -> bool {
    let senders = [Some(note.name.as_str()), note.app.as_deref(), note.bundle.as_deref()];
    let mut senders = senders.into_iter().flatten().map(str::to_lowercase);
    if senders.any(|sender| NEVER.contains(&sender.as_str()) || sender == FAMILY) {
        return false;
    }
    let buttons = note.actions.iter().map(|action| action.label.as_str());
    let texts = [note.title.as_str(), note.body.as_str()];
    let text = texts.into_iter().chain(buttons).collect::<Vec<_>>().join("\n").to_lowercase();
    !names_managers(&text) && !has_code(&text)
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty())
}

fn names_managers(text: &str) -> bool {
    words(text).any(|word| MANAGER_WORDS.iter().any(|start| word.starts_with(start)))
}

/// Whether `text`, in lower case, has a code.
fn has_code(text: &str) -> bool {
    let named = words(text).any(|word| {
        CODE_WORDS.contains(&word) || CODE_PARTS.iter().any(|part| word.contains(part))
    });
    named && has_number(text)
}

/// Whether `text` has a number of four to eight digits, of any script, also
/// one with a space or a hyphen between its digits. Digits that stand together
/// count by themselves too, as another number, such as a date, may stand beside
/// them.
fn has_number(text: &str) -> bool {
    let fits = |digits| (4..=8).contains(&digits);
    let (mut together, mut digits, mut between) = (0usize, 0usize, false);
    for c in text.chars().chain(['\n']) {
        if c.is_numeric() {
            (together, digits, between) = (together + 1, digits + 1, false);
            continue;
        }
        if fits(together) {
            return true;
        }
        together = 0;
        if digits > 0 && !between && matches!(c, ' ' | '-' | '\u{a0}' | '\u{2011}') {
            between = true;
        } else {
            if fits(digits) {
                return true;
            }
            (digits, between) = (0, false);
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(name: &str, title: &str, body: &str) -> Notification {
        let json = serde_json::json!({
            "id": 1, "time": "2026-12-29T10:00:00Z", "process": 7, "name": name,
            "urgency": "normal", "title": title, "body": body, "seconds": 5, "banner": true,
        });
        serde_json::from_value(json).expect("a notification")
    }

    #[test]
    fn a_code_is_left_out_however_it_is_written() {
        for body in [
            "Your code is 4829",
            "Code: 123 456",
            "123-456 is your passcode",
            "Ihr Bestätigungscode: 90312345",
            "PIN ٤٨٢٩٠",
            "verification code １２３４５６",
            "TAN 5521",
            "Your code is 4829 2026-12-29 10:00",
            "2026-12-29 482913 is your code",
            "Code 482913-0800 555 1234",
            "code 12 34 56 78 90 or 4829",
        ] {
            assert!(!may_tell(&note("mail", "Bank", body)), "{body}");
        }
    }

    #[test]
    fn a_number_without_such_a_word_and_a_word_without_a_number_are_told() {
        for body in [
            "Meeting at 14 in room 4829",
            "The code review is done",
            "Code: call +49 30 123456789",
            "Code 123 of 2",
            "Code 12 345 678 901",
            "Spinning 4829",
        ] {
            assert!(may_tell(&note("mail", "Note", body)), "{body}");
        }
    }

    #[test]
    fn secrets_permissions_and_managers_are_never_told() {
        for name in ["passwords", "authd", "actionsd", "bundled", "Family"] {
            assert!(!may_tell(&note(name, "Hello", "there")), "{name}");
        }
        for body in ["Your manager changed a rule", "This computer is managed", "Verwalter"] {
            assert!(!may_tell(&note("mail", "Note", body)), "{body}");
        }
    }
}
