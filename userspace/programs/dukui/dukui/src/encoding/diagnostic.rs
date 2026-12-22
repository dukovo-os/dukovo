// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Encoded values as a developer reads them, in the notation of RFC 8949,
//! section 8: `{"note": 7, "pinned": true}`.

use std::fmt;

use serde::de::{DeserializeSeed, Deserializer, Error as _, MapAccess, SeqAccess, Visitor};

use super::read::{DecodeError, read_with};

/// The bytes of one value, to show.
pub(crate) struct Diagnostic<'a>(pub(crate) &'a [u8]);

impl fmt::Display for Diagnostic<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match read_with(self.0, |from| Show(f).deserialize(from)) {
            Ok(()) => Ok(()),
            Err(why) => write!(f, " ({why})"),
        }
    }
}

/// Writes each value as it is read.
struct Show<'f, 'a>(&'f mut fmt::Formatter<'a>);

impl Show<'_, '_> {
    fn put(self, value: fmt::Arguments<'_>) -> Result<(), DecodeError> {
        self.0.write_fmt(value).map_err(DecodeError::custom)
    }
}

impl<'de> DeserializeSeed<'de> for Show<'_, '_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, from: D) -> Result<(), D::Error> {
        from.deserialize_any(self)
    }
}

/// Declares a visit method for each kind of value that `format!` writes.
macro_rules! shown {
    ($($method:ident($kind:ty) => $form:literal;)*) => {$(
        fn $method<E: serde::de::Error>(self, value: $kind) -> Result<(), E> {
            self.put(format_args!($form, value)).map_err(E::custom)
        }
    )*};
}

impl<'de> Visitor<'de> for Show<'_, '_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a value")
    }

    shown! {
        visit_bool(bool) => "{}";
        visit_i64(i64) => "{}";
        visit_i128(i128) => "{}";
        visit_u64(u64) => "{}";
        visit_u128(u128) => "{}";
        visit_f64(f64) => "{:?}";
        visit_str(&str) => "{:?}";
        visit_bytes(&[u8]) => "{:02x?}";
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<(), E> {
        self.put(format_args!("null")).map_err(E::custom)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
        let custom = A::Error::custom;
        self.0.write_str("[").map_err(custom)?;
        let mut between = "";
        loop {
            // The separator goes before an item, so it waits to see one.
            let item = Between { show: Show(&mut *self.0), before: between };
            if items.next_element_seed(item)?.is_none() {
                return self.0.write_str("]").map_err(custom);
            }
            between = ", ";
        }
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<(), A::Error> {
        let custom = A::Error::custom;
        self.0.write_str("{").map_err(custom)?;
        let mut between = "";
        loop {
            let key = Between { show: Show(&mut *self.0), before: between };
            if fields.next_key_seed(key)?.is_none() {
                return self.0.write_str("}").map_err(custom);
            }
            self.0.write_str(": ").map_err(custom)?;
            fields.next_value_seed(Show(&mut *self.0))?;
            between = ", ";
        }
    }
}

/// An item of a list, after what parts it from the one before.
struct Between<'f, 'a> {
    show: Show<'f, 'a>,
    before: &'static str,
}

impl<'de> DeserializeSeed<'de> for Between<'_, '_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, from: D) -> Result<(), D::Error> {
        self.show.0.write_str(self.before).map_err(D::Error::custom)?;
        self.show.deserialize(from)
    }
}
