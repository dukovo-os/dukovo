// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a card says of a command or a query, in the app's words, and the
//! digest that ties the person's yes to it.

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
        let (lines, question, items) = (Vec::new(), String::new(), Vec::new());
        Shown { says, lines, question, items, acts_on: None }.digest()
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
