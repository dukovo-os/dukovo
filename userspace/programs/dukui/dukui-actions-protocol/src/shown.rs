// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a card says of a command or a query, in the app's words, and the
//! digest that ties the person's yes to it.

use consent::Act;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{Line, Piece};

/// What an app's card is to say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shown {
    /// The sentence that names what would happen, in the person's
    /// language.
    pub says: Vec<Piece>,
    /// Each argument the sentence did not place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Line>,
    /// The app's own question, for a command it asks the person about too.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub question: String,
    /// The items the sentence and the lines name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
    /// A digest of what the command acts on beyond its arguments, such as
    /// the draft's text, when the app gave it (`acts_on`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acts_on: Option<Digest>,
    /// What these arguments make of the call, where that is stricter than
    /// what the manifest says of every call of the action.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stricter: Option<Stricter>,
    /// What the desktop is to do, in the order it does it. Only the
    /// desktop's own app has any: the card says these in the place of the
    /// words above.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acts: Vec<Act>,
    /// Whether the system's trusted prompt asks about it in the card's place:
    /// all that the command changes is a plan that an administrator is asked
    /// to allow, and it runs once that is done. It is taken from a program of
    /// the sealed image alone, for an action that uses `system.elevate`; for
    /// any other the card asks as ever.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_prompt: bool,
}

/// How strictly the person is asked about one call because of its
/// arguments, or of how things stand: turning the sound off is a change,
/// and is asked about each time while the screen reader speaks. The later
/// is the stricter. An app can only add to what its manifest says, so there
/// is no word for less.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stricter {
    /// It reads what is the person's own.
    Reads,
    /// It changes something.
    Changes,
    /// It is asked about each time, and nobody can choose that it is not.
    AlwaysAsked,
}

/// An item a card names, by which actionsd finds in its log what clients
/// did to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    /// The type of its ID, one of the manifest's `ids`.
    pub kind: String,
    /// Its ID, as arguments and answers have it.
    pub id: String,
    /// Its name.
    pub name: String,
}

impl Shown {
    /// The digest of all of it. Two are the same exactly when a person
    /// reads the same words about the same items, and what the command
    /// acts on is the same.
    pub fn digest(&self) -> Digest {
        let mut hash = Sha256::new();
        // Each text goes in with its length, so no two of them run
        // together into what another card says.
        let mut text = |kind: u8, text: &str| {
            hash.update([kind]);
            hash.update((text.len() as u64).to_le_bytes());
            hash.update(text.as_bytes());
        };
        for piece in &self.says {
            match piece {
                Piece::Words(words) => text(b'w', words),
                Piece::Name(name) => text(b'n', name),
            }
        }
        for line in &self.lines {
            text(b'l', &line.label);
            text(b'v', &line.value);
        }
        text(b'q', &self.question);
        for item in &self.items {
            text(b'k', &item.kind);
            text(b'i', &item.id);
            text(b'm', &item.name);
        }
        text(b'a', self.acts_on.as_ref().map_or("", |digest| &digest.0));
        // A yes that may be given for good is none to a call that is asked
        // about each time.
        if let Some(stricter) = self.stricter {
            text(b's', &format!("{stricter:?}"));
        }
        for act in &self.acts {
            text(b'd', &format!("{act:?}"));
        }
        // A yes to a card is none to what the prompt was to ask, nor the
        // other way round.
        if self.by_prompt {
            text(b'p', "");
        }
        Digest::of(hash)
    }
}

/// A SHA-256, in lowercase hex.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Digest(String);

impl Digest {
    /// The digest that a yes to open `address` carries
    /// ([`Held::Link`](crate::Held::Link)), whose card the app makes no
    /// words for.
    pub fn of_link(address: &str) -> Digest {
        Digest::of_pieces(vec![Piece::Name(address.into())])
    }

    /// The digest that a yes to work of the app's own carries
    /// ([`Held::Marked`](crate::Held::Marked)): of the address it would
    /// open, if any, and of each mark's number and the name of its item, in
    /// the order of the numbers.
    pub fn of_marks<'a>(
        address: Option<&str>,
        marks: impl IntoIterator<Item = (u64, &'a str)>,
    ) -> Digest {
        let pieces = marks.into_iter().flat_map(|(number, item)| {
            [Piece::Words(number.to_string()), Piece::Name(item.into())]
        });
        let address = address.map(|address| Piece::Name(address.into()));
        Digest::of_pieces(address.into_iter().chain(pieces).collect())
    }

    fn of_pieces(says: Vec<Piece>) -> Digest {
        let shown = Shown {
            says,
            lines: Vec::new(),
            question: String::new(),
            items: Vec::new(),
            acts_on: None,
            stricter: None,
            acts: Vec::new(),
            by_prompt: false,
        };
        shown.digest()
    }

    /// The digest of what `hash` took in.
    pub fn of(hash: Sha256) -> Digest {
        use std::fmt::Write as _;
        let mut hex = String::with_capacity(64);
        for byte in hash.finalize() {
            // A String takes whatever is written to it.
            let _ = write!(hex, "{byte:02x}");
        }
        Digest(hex)
    }
}
