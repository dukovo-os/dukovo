// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A family of fonts by its name, as a command carries one and an app keeps
//! one.

use std::fmt;

use dukui_text::{MONO_FAMILY, UI_FAMILY};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::arg::CommandArg;
use crate::encoding::Value;
use crate::folder::{FolderType, TypeRef, Types};
use crate::widget::Probe;

/// A family of fonts, such as Noto Sans, by the name its files give it. It
/// may be one that is not on this computer: text that names it is then set
/// in the system's own font.
///
/// ```
/// use dukui::FontFamily;
///
/// let family = FontFamily::new("JetBrains Mono");
/// assert_eq!(family.name(), "JetBrains Mono");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontFamily(String);

impl FontFamily {
    /// The family called `name`, letter for letter.
    #[must_use]
    pub fn new(name: impl Into<String>) -> FontFamily {
        FontFamily(name.into())
    }

    /// The system's font whose letters are all as wide, for code and for a
    /// terminal.
    #[must_use]
    pub fn mono() -> FontFamily {
        FontFamily::new(MONO_FAMILY)
    }

    /// Its name, for [`TextStyle::font`](crate::TextStyle::font) and for a
    /// document that names its fonts.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.0
    }
}

/// The font that the system writes in.
impl Default for FontFamily {
    fn default() -> FontFamily {
        FontFamily::new(UI_FAMILY)
    }
}

impl fmt::Display for FontFamily {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for FontFamily {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for FontFamily {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<FontFamily, D::Error> {
        String::deserialize(deserializer).map(FontFamily)
    }
}

impl FolderType for FontFamily {
    fn folder_type(_types: &mut Types) -> TypeRef {
        TypeRef::Builtin("font-family")
    }
}

impl CommandArg for FontFamily {}

/// Its name is its encoding, as of any string.
impl Value for FontFamily {
    fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.serialize(to)
    }

    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<FontFamily, D::Error> {
        FontFamily::deserialize(from)
    }
}

impl Probe for FontFamily {
    fn other(&self) -> Option<FontFamily> {
        Some(FontFamily(format!("{}+", self.0)))
    }
}
