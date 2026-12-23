// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Marks in files (sections 8.4, 21.1 and 21.3 of the design): a stored
//! model's are beside its value and a window's beside what its component
//! keeps, so a change a client made is still the client's after the app
//! starts again.
//!
//! What a file says of a mark only ever holds a chain back. A mark that
//! cannot be read, and an identifier this build does not know, are read as
//! ones that allow nothing.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use toml::Value;

use super::terms::guarded_uses;
use super::{Mark, Number, add_mark};
use crate::{DateTime, Origin, Url};

/// Whom the marks name that no one can tell: those on a stored file that
/// another program wrote, and one that cannot be read.
pub(super) const ANOTHER_PROGRAM: &str = "Another program";

impl Mark {
    /// Whether no one can tell who made the change.
    pub(super) fn is_another_program_s(&self) -> bool {
        self.origin == Origin::client(ANOTHER_PROGRAM)
    }
}

/// One mark as a file holds it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct SavedMark {
    /// The client that left it, or else the page.
    #[serde(skip_serializing_if = "Option::is_none")]
    client: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<String>,
    first: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    uses: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<DateTime>,
    command: String,
    /// The text of the key it is on, or none for one on a whole model or
    /// component.
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    allowed: Vec<String>,
    /// Its number. A file of an earlier version of DukUI's has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<u64>,
}

/// The identifiers of `names` that this build knows.
fn known(names: &[String]) -> Vec<&'static str> {
    guarded_uses().filter(|&known| names.iter().any(|name| name == known)).collect()
}

impl SavedMark {
    /// `mark`, on the key whose text is `key`.
    pub(crate) fn of(mark: &Mark, key: Option<&str>) -> SavedMark {
        let texts = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
        let (client, page) = match &mark.origin {
            Origin::Client(name) => (Some(name.name().to_owned()), None),
            Origin::Page(url) => (None, Some(url.as_str().to_owned())),
            // Neither leaves a mark.
            Origin::Person | Origin::App => (None, None),
        };
        SavedMark {
            client,
            page,
            first: mark.first.clone().into_owned(),
            uses: texts(&mark.first_uses),
            at: Some(mark.at),
            command: mark.command.clone().into_owned(),
            key: key.map(str::to_owned),
            allowed: texts(&mark.allowed),
            number: mark.known_by(),
        }
    }

    /// Whether the file has a number for it.
    pub(crate) fn has_number(&self) -> bool {
        self.number.is_some()
    }

    /// The mark of a change to what the file `name` holds that no one can
    /// tell the maker of.
    pub(crate) fn of_another_program(name: &str, at: Option<DateTime>) -> SavedMark {
        SavedMark {
            client: Some(ANOTHER_PROGRAM.to_owned()),
            first: name.to_owned(),
            command: name.to_owned(),
            at,
            ..SavedMark::default()
        }
    }

    /// The mark, and the text of the key it is on.
    pub(crate) fn into_mark(self) -> (Option<String>, Mark) {
        let page = self.page.and_then(|page| Url::parse(&page).ok());
        let origin = match (page, self.client) {
            (Some(page), _) => Origin::page(&page),
            (None, Some(client)) => Origin::client(&client),
            (None, None) => Origin::client(ANOTHER_PROGRAM),
        };
        let mark = Mark {
            chain: 0,
            origin,
            first: Cow::Owned(self.first),
            first_uses: known(&self.uses),
            at: self.at.unwrap_or(DateTime::UNIX_EPOCH),
            command: Cow::Owned(self.command),
            allowed: known(&self.allowed),
            number: self.number.map(Number::kept),
        };
        (self.key, mark)
    }
}

/// The marks that `saved` holds for a whole window, without their keys and
/// as few as [`add_mark`] keeps.
pub(crate) fn window_marks(saved: Vec<SavedMark>) -> Vec<Mark> {
    let mut marks = Vec::new();
    for saved in saved {
        add_mark(&mut marks, saved.into_mark().1);
    }
    marks
}

/// The marks `value` holds, which a file named `name` had among its keys.
pub(crate) fn saved_marks(value: Value, name: &str) -> Vec<SavedMark> {
    let unknown = || SavedMark::of_another_program(name, None);
    match value {
        Value::Array(marks) => {
            marks.into_iter().map(|mark| mark.try_into().unwrap_or_else(|_| unknown())).collect()
        }
        _ => vec![unknown()],
    }
}

#[cfg(test)]
mod tests {
    use toml::Value;

    use super::{SavedMark, saved_marks};
    use crate::chain::Chain;
    use crate::command::uses;
    use crate::{Attributes, Origin, Url};

    #[test]
    fn a_mark_comes_back_as_it_was_but_for_its_chain() {
        let url = Url::parse("https://partner.example/orders?id=4").unwrap();
        for origin in [Origin::client("Terminal"), Origin::page(&url)] {
            let first = Attributes::new().uses(&[uses::MAIL_SEND]);
            let chain = Chain::new(origin.clone(), "mail.set-recipients", &first);
            let mut mark =
                chain.leaves("mail.add", "2026-12-12T11:00:00Z".parse().unwrap())[0].clone();
            mark.allow(uses::SHARE);
            let text = toml::to_string(&SavedMark::of(&mark, Some("3"))).unwrap();
            let (key, back) = toml::from_str::<SavedMark>(&text).unwrap().into_mark();
            assert_eq!(key.as_deref(), Some("3"));
            assert_eq!(back.origin, origin);
            assert_eq!((&*back.first, &*back.command), ("mail.set-recipients", "mail.add"));
            assert_eq!(back.at, mark.at);
            let later = Chain::of_app("timer");
            assert!(!back.holds(uses::MAIL_SEND, &later), "its first command declared it");
            assert!(!back.holds(uses::SHARE, &later), "the person allowed it");
            assert!(back.holds(uses::PRINT, &later));
        }
    }

    #[test]
    fn a_mark_that_cannot_be_read_holds_every_identifier() {
        let damaged: Value = toml::from_str::<toml::Table>(
            "marks = [7, { first = 3 }, { uses = ['network.outbound', 'no.such'], page = 'x' }]",
        )
        .unwrap()
        .remove("marks")
        .unwrap();
        let marks = saved_marks(damaged, "outbox");
        assert_eq!(marks.len(), 3);
        let later = Chain::of_app("timer");
        for (index, mark) in marks.into_iter().enumerate() {
            let (_, mark) = mark.into_mark();
            assert_eq!(mark.origin, Origin::client("Another program"));
            assert!(mark.holds(uses::MAIL_SEND, &later));
            assert_eq!(mark.holds(uses::NETWORK_OUTBOUND, &later), index < 2);
        }
        assert_eq!(saved_marks(Value::Boolean(false), "outbox").len(), 1);
    }
}
