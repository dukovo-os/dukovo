// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The AI client that a service is told asked it for a change, so that Settings
//! can say who made it. It is the word of whoever asks the service: a program
//! of the person's can name any client, so nothing is allowed by it.

use manifest::unseen::shown_as_is;
use serde::{Deserialize, Serialize};

/// An AI client, as the desktop that let it ask names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Said")]
pub struct Asker {
    key: String,
    name: String,
}

/// A client as it is read, before its size was looked at.
#[derive(Deserialize)]
struct Said {
    key: String,
    name: String,
}

impl Asker {
    /// The most bytes of a key, which are more than any of actionsd(8) has,
    /// and of a name: the line of a request to sessiond(8) has 256 for all.
    const MOST: [usize; 2] = [64, 128];

    /// The client of the key `key` and the name `name`, of which it keeps what
    /// a person sees and there is room for: a letter that turns the direction
    /// of a line would have it say something else.
    #[must_use]
    pub fn new(key: &str, name: &str) -> Asker {
        let name: String = name.chars().filter(|letter| shown_as_is(*letter)).collect();
        let name = name[..name.floor_char_boundary(Asker::MOST[1])].to_owned();
        Asker { key: key.to_owned(), name }
    }

    /// What actionsd(8) tells it from every other by.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// What it is called.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The client that the words `KEY NAME` say, as [`Asker::words`] writes
    /// them, if they do.
    #[must_use]
    pub fn of(words: &str) -> Option<Asker> {
        let (key, name) = words.split_once(' ')?;
        Asker::try_from(Said { key: key.to_owned(), name: name.to_owned() }).ok()
    }

    /// Its key and its name, for a line of a request.
    #[must_use]
    pub fn words(&self) -> String {
        format!("{} {}", self.key, self.name)
    }
}

impl TryFrom<Said> for Asker {
    type Error = &'static str;

    fn try_from(Said { key, name }: Said) -> Result<Asker, &'static str> {
        let fits =
            |word: &str, most| (1..=most).contains(&word.len()) && word.chars().all(shown_as_is);
        if !fits(&key, Asker::MOST[0]) || key.contains(' ') || !fits(&name, Asker::MOST[1]) {
            return Err("a client is a key and a name, each of them short");
        }
        Ok(Asker { key, name })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_is_its_key_and_the_whole_of_its_name() {
        let client = Asker::new("0f", "Terminal’s client");
        assert_eq!(client.words(), "0f Terminal’s client");
        assert_eq!(Asker::of(&client.words()), Some(client.clone()));
        let line = serde_json::to_string(&client).unwrap();
        assert_eq!(line, r#"{"key":"0f","name":"Terminal’s client"}"#);
        assert_eq!(serde_json::from_str::<Asker>(&line).unwrap(), client);
    }

    #[test]
    fn a_name_has_only_letters_that_a_person_sees() {
        for name in ["He\u{202e}lper", "Helper\u{200b}", "\u{2067}Helper\n"] {
            assert_eq!(Asker::new("0f", name).name(), "Helper");
            assert_eq!(Asker::of(&format!("0f {name}")), None, "{name:?}");
        }
    }

    #[test]
    fn what_is_too_long_is_cut_by_who_says_it_and_refused_by_who_hears_it() {
        let fits = Asker::new("0f", &format!("a\n{}", "é".repeat(200)));
        assert_eq!(fits.name(), format!("a{}", "é".repeat(63)));
        assert_eq!(Asker::of(&fits.words()), Some(fits));
        let long = "a".repeat(129);
        for wrong in ["", "0f", "0f ", " name", "0f a\nb", &format!("0f {long}")] {
            assert_eq!(Asker::of(wrong), None, "{wrong:?}");
        }
        let line = format!(r#"{{"key":"{long}","name":"a"}}"#);
        assert!(serde_json::from_str::<Asker>(&line).is_err());
    }
}
